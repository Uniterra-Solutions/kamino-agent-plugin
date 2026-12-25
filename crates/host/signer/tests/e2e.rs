//! End-to-end tests of the independent `kamino-signer` binary with dynamically
//! generated encrypted test keys in private temporary directories.

mod support;

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::Duration;

use kamino_agent_component_task_contract::contracts::{
    PrepareSignRequestTask as PrepareSignRequestContract, TaskContract,
};
use kamino_agent_data::contracts::ProcessResult;
use kamino_agent_data::shapes::{Network, RequestId};
use kamino_agent_data::signer::{SignerConnectionConfig, SignerProvider, SignerState};
use kamino_agent_data::write::{SignerSocketPath, UnsignedMessage, WriteErrorCode};
use kamino_agent_host_signer::CONTROL_MAX_FRAME_BYTES;
use kamino_agent_plugin_openssl_signer::verify_message;
use kamino_agent_plugin_signer_client::{PrepareSignRequestTask, SignerClient};
use support::{DynamicKey, TempDir, write_key_file};

unsafe extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
}

const SIGTERM: i32 = 15;
const BIN: &str = env!("CARGO_BIN_EXE_kamino-signer");

struct RunningSigner {
    child: Option<Child>,
    stderr_path: PathBuf,
}

impl RunningSigner {
    fn spawn(dir: &TempDir, key_path: &Path, public_key: &str, args: &[&str]) -> (Self, String) {
        let sign_socket = dir.path().join("s.sock");
        let control_socket = dir.path().join("c.sock");
        let stderr_path = dir.path().join("stderr.log");
        let stderr_file = File::create(&stderr_path).unwrap();
        let mut command = Command::new(BIN);
        command
            .arg("serve")
            .arg("--socket")
            .arg(sign_socket.to_str().unwrap())
            .arg("--control-socket")
            .arg(control_socket.to_str().unwrap())
            .arg("--key")
            .arg(key_path)
            .arg("--public-key")
            .arg(public_key)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::from(stderr_file));
        let mut child = command.spawn().unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut reader = BufReader::new(stdout);
        let mut ready = String::new();
        reader.read_line(&mut ready).unwrap();
        (
            Self {
                child: Some(child),
                stderr_path,
            },
            ready,
        )
    }

    fn pid(&self) -> i32 {
        self.child.as_ref().unwrap().id() as i32
    }

    fn send_sigterm(&self) {
        let result = unsafe { kill(self.pid(), SIGTERM) };
        assert_eq!(result, 0);
    }

    fn wait(&mut self) -> std::process::ExitStatus {
        let mut child = self.child.take().unwrap();
        child.wait().unwrap()
    }

    fn stderr_text(&self) -> String {
        fs::read_to_string(&self.stderr_path).unwrap_or_default()
    }
}

impl Drop for RunningSigner {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn run_control_command(args: &[&str], stdin_data: Option<&[u8]>) -> Output {
    let mut command = Command::new(BIN);
    command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin_data.is_some() {
        command.stdin(Stdio::piped());
    } else {
        command.stdin(Stdio::null());
    }
    let mut child = command.spawn().unwrap();
    if let Some(data) = stdin_data {
        child.stdin.take().unwrap().write_all(data).unwrap();
    }
    child.wait_with_output().unwrap()
}

fn status_text(control_socket: &Path) -> String {
    let output = run_control_command(
        &[
            "status",
            "--control-socket",
            control_socket.to_str().unwrap(),
        ],
        None,
    );
    assert!(output.status.success(), "status command failed");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn unlock_with_password(control_socket: &Path, passphrase: &[u8]) -> Output {
    let mut input = passphrase.to_vec();
    input.push(b'\n');
    run_control_command(
        &[
            "unlock",
            "--control-socket",
            control_socket.to_str().unwrap(),
            "--passphrase-fd",
            "0",
        ],
        Some(&input),
    )
}

fn lock_signer(control_socket: &Path) -> Output {
    run_control_command(
        &["lock", "--control-socket", control_socket.to_str().unwrap()],
        None,
    )
}

fn raw_roundtrip(socket: &Path, version: u16, kind: u8, body: &[u8]) -> (u16, u8, Vec<u8>) {
    let mut stream = UnixStream::connect(socket).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let length = (3 + body.len()) as u32;
    stream.write_all(&length.to_be_bytes()).unwrap();
    stream.write_all(&version.to_be_bytes()).unwrap();
    stream.write_all(&[kind]).unwrap();
    stream.write_all(body).unwrap();
    stream.flush().unwrap();
    let mut length_bytes = [0u8; 4];
    stream.read_exact(&mut length_bytes).unwrap();
    let response_len = u32::from_be_bytes(length_bytes) as usize;
    let mut payload = vec![0u8; response_len];
    stream.read_exact(&mut payload).unwrap();
    let response_version = u16::from_be_bytes([payload[0], payload[1]]);
    (response_version, payload[2], payload[3..].to_vec())
}

#[test]
fn serve_unlock_sign_lock_key_change_and_sigterm() {
    let dir = TempDir::new("khe2e");
    let key = DynamicKey::generate();
    let original_pass = b"original super-secret-passphrase";
    let rotated_pass = b"rotated super-secret-passphrase";
    let key_path = dir.path().join("key.pem");
    write_key_file(&key_path, &key.pem(original_pass), 0o600);
    let sign_socket = dir.path().join("s.sock");
    let control_socket = dir.path().join("c.sock");
    let (mut signer, ready) = RunningSigner::spawn(&dir, &key_path, key.public_key.as_str(), &[]);
    assert!(ready.contains("ready"));

    // Socket file and directory permissions.
    assert_eq!(
        fs::symlink_metadata(&sign_socket).unwrap().mode() & 0o777,
        0o600
    );
    assert_eq!(
        fs::symlink_metadata(&control_socket).unwrap().mode() & 0o777,
        0o600
    );
    assert_eq!(fs::metadata(dir.path()).unwrap().mode() & 0o777, 0o700);

    let config = SignerConnectionConfig::new(
        SignerSocketPath::parse(sign_socket.to_str().unwrap()).unwrap(),
        65_536,
    )
    .unwrap();
    let client = SignerClient::new(config);

    // Startup is Locked; GetIdentity works but SignMessage returns SignerLocked.
    let identity = client.get_identity().unwrap();
    assert_eq!(identity.state(), SignerState::Locked);
    assert_eq!(identity.provider(), SignerProvider::OpenSsl);
    assert_eq!(identity.signer_public_key(), &key.public_key);
    assert_eq!(identity.network_supported(), &[Network::MainnetBeta]);
    let message = b"complete unsigned message bytes";
    let request = match PrepareSignRequestTask::new().prepare_sign_request(
        PrepareSignRequestContract::descriptor(),
        (
            UnsignedMessage::new(message.to_vec()).unwrap(),
            RequestId("req-e2e-1".to_string()),
            "deposit-collateral".to_string(),
        ),
    ) {
        ProcessResult::Completed(request) => request,
        other => panic!("prepare sign request task failed: {other:?}"),
    };
    assert_eq!(
        client.sign_message(&request).unwrap_err(),
        WriteErrorCode::SignerLocked
    );
    assert_eq!(status_text(&control_socket), "locked");

    // Wrong passphrase fails closed without echoing the passphrase.
    let wrong_output = unlock_with_password(&control_socket, b"not-the-passphrase");
    assert!(!wrong_output.status.success());
    let wrong_text = format!(
        "{}{}",
        String::from_utf8_lossy(&wrong_output.stdout),
        String::from_utf8_lossy(&wrong_output.stderr)
    );
    assert!(wrong_text.contains("WrongPassphrase"));
    assert!(!wrong_text.contains("not-the-passphrase"));
    assert_eq!(status_text(&control_socket), "locked");

    // Correct unlock via inherited fd, then sign and verify independently.
    let unlock_output = unlock_with_password(&control_socket, original_pass);
    assert!(unlock_output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&unlock_output.stdout).trim(),
        "unlocked"
    );
    let unlock_text = format!(
        "{}{}",
        String::from_utf8_lossy(&unlock_output.stdout),
        String::from_utf8_lossy(&unlock_output.stderr)
    );
    assert!(!unlock_text.contains(std::str::from_utf8(original_pass).unwrap()));
    assert_eq!(status_text(&control_socket), "unlocked");

    let signed = client
        .sign_message_expecting(&key.public_key, &request)
        .unwrap();
    assert_eq!(signed.request_id(), request.request_id());
    assert_eq!(signed.signer_public_key(), &key.public_key);
    verify_message(&key.public_key, message, &signed.signature()).unwrap();

    // The sign socket rejects control-protocol frames and vice versa.
    let (version, kind, body) = raw_roundtrip(&sign_socket, 1, 0x81, b"control-not-allowed");
    assert_eq!(version, 1);
    assert_eq!(kind, 3);
    let body_text = String::from_utf8_lossy(&body);
    assert!(body_text.contains("contract_violation"));
    assert!(!body_text.contains("control-not-allowed"));
    let (version, kind, body) = raw_roundtrip(&control_socket, 1, 1, b"");
    assert_eq!(version, 1);
    assert_eq!(kind, 0x84);
    assert!(String::from_utf8_lossy(&body).contains("contract_violation"));

    // Oversized control frame is rejected without reading the body.
    {
        let mut stream = UnixStream::connect(&control_socket).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        stream
            .write_all(&(CONTROL_MAX_FRAME_BYTES + 1).to_be_bytes())
            .unwrap();
        stream.flush().unwrap();
        let mut length_bytes = [0u8; 4];
        stream.read_exact(&mut length_bytes).unwrap();
        let mut payload = vec![0u8; u32::from_be_bytes(length_bytes) as usize];
        stream.read_exact(&mut payload).unwrap();
        assert_eq!(payload[2], 0x84);
    }

    // Explicit lock clears the cache.
    let lock_output = lock_signer(&control_socket);
    assert!(lock_output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&lock_output.stdout).trim(),
        "locked"
    );
    assert_eq!(status_text(&control_socket), "locked");
    assert_eq!(
        client.sign_message(&request).unwrap_err(),
        WriteErrorCode::SignerLocked
    );

    // Key file change while unlocked locks the cache before the next signature.
    let unlock_output = unlock_with_password(&control_socket, original_pass);
    assert!(unlock_output.status.success());
    write_key_file(&key_path, &key.pem(rotated_pass), 0o600);
    assert_eq!(
        client.sign_message(&request).unwrap_err(),
        WriteErrorCode::SignerLocked
    );
    assert_eq!(status_text(&control_socket), "locked");
    let old_pass_attempt = unlock_with_password(&control_socket, original_pass);
    assert!(!old_pass_attempt.status.success());
    let rotated_unlock = unlock_with_password(&control_socket, rotated_pass);
    assert!(rotated_unlock.status.success());
    assert_eq!(status_text(&control_socket), "unlocked");
    let signed_rotated = client
        .sign_message_expecting(&key.public_key, &request)
        .unwrap();
    verify_message(&key.public_key, message, &signed_rotated.signature()).unwrap();

    // SIGTERM locks and removes both sockets.
    signer.send_sigterm();
    let status = signer.wait();
    assert!(status.success());
    assert!(!sign_socket.exists());
    assert!(!control_socket.exists());
    assert_eq!(
        client.get_identity().unwrap_err(),
        WriteErrorCode::SignerUnavailable
    );

    // Audit and error output contain no passphrase material.
    let stderr = signer.stderr_text();
    assert!(stderr.contains("audit"));
    let original = std::str::from_utf8(original_pass).unwrap();
    let rotated = std::str::from_utf8(rotated_pass).unwrap();
    assert!(!stderr.contains(original));
    assert!(!stderr.contains(rotated));
}

#[test]
fn serve_fails_closed_for_bad_key_permissions_and_reserved_provider() {
    let dir = TempDir::new("khbad");
    let key = DynamicKey::generate();
    let key_path = dir.path().join("key.pem");
    write_key_file(&key_path, &key.pem(b"passphrase"), 0o644);
    let output = Command::new(BIN)
        .arg("serve")
        .arg("--socket")
        .arg(dir.path().join("s.sock"))
        .arg("--control-socket")
        .arg(dir.path().join("c.sock"))
        .arg("--key")
        .arg(&key_path)
        .arg("--public-key")
        .arg(key.public_key.as_str())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("KeyPermissionRejected"));
    assert!(!stderr.contains("passphrase"));

    write_key_file(&key_path, &key.pem(b"passphrase"), 0o600);
    let output = Command::new(BIN)
        .arg("serve")
        .arg("--socket")
        .arg(dir.path().join("s.sock"))
        .arg("--control-socket")
        .arg(dir.path().join("c.sock"))
        .arg("--key")
        .arg(&key_path)
        .arg("--public-key")
        .arg(key.public_key.as_str())
        .arg("--provider")
        .arg("hardware")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("HardwareSignerUnavailable"));
}

#[test]
fn version_flag_and_rejection_of_passphrase_arguments() {
    let output = Command::new(BIN).arg("--version").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("kamino-signer"));
    assert!(stdout.contains("0.1.0"));

    // A passphrase-string flag is rejected as an unknown argument.
    let dir = TempDir::new("kharg");
    let output = run_control_command(
        &[
            "unlock",
            "--control-socket",
            dir.path().join("c.sock").to_str().unwrap(),
            "--passphrase",
            "should-not-be-accepted",
        ],
        None,
    );
    assert!(!output.status.success());
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(text.contains("ContractViolation"));
    assert!(!text.contains("should-not-be-accepted"));
}

#[test]
fn signer_host_manifest_does_not_depend_on_cli_host() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = fs::read_to_string(manifest_dir.join("Cargo.toml")).unwrap();
    assert!(!manifest.contains("kamino-agent-host "));
    assert!(!manifest.contains("kamino-agent-host.workspace"));
    assert!(manifest.contains("kamino-agent-plugin-openssl-signer.workspace = true"));
    let cli_manifest = fs::read_to_string(
        manifest_dir
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("crates/host/cli/Cargo.toml"),
    )
    .unwrap();
    assert!(!cli_manifest.contains("openssl"));
    assert!(!cli_manifest.contains("host-signer"));
}
