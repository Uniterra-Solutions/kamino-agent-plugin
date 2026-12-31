//! End-to-end tests of the independent `uniclaviger-signer` binary with dynamically
//! generated encrypted test keys in private temporary directories.

mod support;

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::Duration;

use support::{DynamicEvmKey, DynamicKey, TempDir, write_key_file};
use uniclaviger_data::shapes::{Network, RequestId};
use uniclaviger_data::signer::{
    EvmAddress, EvmPublicKey, SignMessageRequestV2, SignatureScheme, SignerCapability, SignerChain,
    SignerConnectionConfig, SignerKeySlot, SignerProtocolError, SignerProvider, SignerRequestV2,
    SignerResponseV2, SignerSlotPublicIdentity, SignerState,
};
use uniclaviger_data::write::{MessageDigest, SignerSocketPath, WriteErrorCode};
use uniclaviger_host_signer::{CONTROL_MAX_FRAME_BYTES, status_slot_command};
use uniclaviger_openssl_signer::{verify_evm_digest, verify_message};
use uniclaviger_signer_client::{
    PrepareRequestInput, PrepareRequestOutcome, PrepareRequestTask, SignerClient, SignerClientError,
};

unsafe extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
}

const SIGTERM: i32 = 15;
const BIN: &str = env!("CARGO_BIN_EXE_uniclaviger-signer");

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

    fn spawn_evm(
        dir: &TempDir,
        key_path: &Path,
        public_key: &str,
        evm_key_path: &Path,
        evm_public_key: &str,
        evm_address: &str,
        args: &[&str],
    ) -> (Self, String) {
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
            .arg("--evm-key")
            .arg(evm_key_path)
            .arg("--evm-public-key")
            .arg(evm_public_key)
            .arg("--evm-address")
            .arg(evm_address)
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

fn status_slot_json(control_socket: &Path, slot: &str) -> serde_json::Value {
    let output = run_control_command(
        &[
            "status",
            "--control-socket",
            control_socket.to_str().unwrap(),
            "--slot",
            slot,
        ],
        None,
    );
    assert!(
        output.status.success(),
        "slot status failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn unlock_slot_with_password(control_socket: &Path, slot: &str, passphrase: &[u8]) -> Output {
    let mut input = passphrase.to_vec();
    input.push(b'\n');
    run_control_command(
        &[
            "unlock",
            "--control-socket",
            control_socket.to_str().unwrap(),
            "--slot",
            slot,
            "--passphrase-fd",
            "0",
        ],
        Some(&input),
    )
}

fn lock_slot(control_socket: &Path, slot: &str) -> Output {
    run_control_command(
        &[
            "lock",
            "--control-socket",
            control_socket.to_str().unwrap(),
            "--slot",
            slot,
        ],
        None,
    )
}

fn evm_v2_request(
    public_key: EvmPublicKey,
    address: EvmAddress,
    chain: SignerChain,
    message: &[u8],
    digest: [u8; 32],
) -> SignMessageRequestV2 {
    SignMessageRequestV2::new(
        2,
        RequestId("req-e2e-evm".to_string()),
        message.to_vec(),
        MessageDigest::from_bytes(digest),
        chain,
        SignerKeySlot::EvmEcdsa,
        SignatureScheme::EvmEcdsa,
        SignerCapability::EvmEcdsa,
        SignerSlotPublicIdentity::evm_ecdsa(public_key, address),
        "bridge-burn",
    )
    .unwrap()
}

fn solana_v2_request(
    public_key: &uniclaviger_data::write::SignerPublicKey,
    message: &[u8],
) -> SignMessageRequestV2 {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(message);
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&digest);
    SignMessageRequestV2::new(
        2,
        RequestId("req-e2e-sol".to_string()),
        message.to_vec(),
        MessageDigest::from_bytes(bytes),
        SignerChain::SolanaMainnetBeta,
        SignerKeySlot::SolanaEd25519,
        SignatureScheme::Ed25519,
        SignerCapability::SolanaEd25519,
        SignerSlotPublicIdentity::solana_ed25519(public_key.clone()),
        "bridge-burn",
    )
    .unwrap()
}

fn v1_request(message: &[u8]) -> uniclaviger_data::signer::SignMessageRequest {
    match PrepareRequestTask::new().prepare(PrepareRequestInput::Message {
        request_id: RequestId("req-e2e-v1".to_string()),
        message_bytes: message.to_vec(),
        context: "deposit-collateral".to_string(),
    }) {
        PrepareRequestOutcome::BoundRequest(bound) => bound.into_request(),
        other => panic!("prepare request operation failed: {other:?}"),
    }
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
    let request = match PrepareRequestTask::new().prepare(PrepareRequestInput::Message {
        request_id: RequestId("req-e2e-1".to_string()),
        message_bytes: message.to_vec(),
        context: "deposit-collateral".to_string(),
    }) {
        PrepareRequestOutcome::BoundRequest(bound) => bound.into_request(),
        other => panic!("prepare request operation failed: {other:?}"),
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

    // A control-socket bind failure releases the already-bound sign socket in
    // reverse registration order and never starts serving.
    let sign_socket = dir.path().join("s.sock");
    let control_socket = dir.path().join("c.sock");
    fs::write(&control_socket, b"occupied").unwrap();
    let output = Command::new(BIN)
        .arg("serve")
        .arg("--socket")
        .arg(&sign_socket)
        .arg("--control-socket")
        .arg(&control_socket)
        .arg("--key")
        .arg(&key_path)
        .arg("--public-key")
        .arg(key.public_key.as_str())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("SignerUnavailable"));
    assert!(!sign_socket.exists());
    assert!(!String::from_utf8_lossy(&output.stdout).contains("ready"));
}

#[test]
fn version_flag_and_rejection_of_passphrase_arguments() {
    let output = Command::new(BIN).arg("--version").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("uniclaviger-signer"));
    assert!(stdout.contains(env!("CARGO_PKG_VERSION")));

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
    assert!(!manifest.contains("uniclaviger-host "));
    assert!(!manifest.contains("uniclaviger-host.workspace"));
    assert!(manifest.contains("uniclaviger-openssl-signer.workspace = true"));
    let (runtime, dev) = manifest
        .split_once("[dev-dependencies]")
        .expect("Signer Host has dev-dependencies section");
    assert!(
        runtime.contains("uniclaviger-signer-client.workspace = true"),
        "Signer Host must formally depend on the control-free signer-client sign codec"
    );
    assert!(
        !dev.contains("uniclaviger-signer-client"),
        "signer-client must not remain a dev-only Signer Host dependency"
    );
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

fn raw_v2_sign(sign_socket: &Path, envelope: &serde_json::Value) -> SignerResponseV2 {
    let body = serde_json::to_vec(envelope).unwrap();
    let (version, kind, response_body) = raw_roundtrip(sign_socket, 2, 2, &body);
    assert_eq!(version, 2);
    assert_eq!(kind, 3);
    serde_json::from_slice(&response_body).unwrap()
}

#[test]
fn dual_slot_cli_v2_client_legacy_isolation_and_audit() {
    let dir = TempDir::new("i07e2e");
    let sol_key = DynamicKey::generate();
    let evm_key = DynamicEvmKey::generate();
    let other_evm = DynamicEvmKey::generate();
    let sol_path = dir.path().join("sol.pem");
    let evm_path = dir.path().join("evm.pem");
    let sol_pass = b"e2e solana super secret passphrase";
    let evm_pass = b"e2e evm super secret passphrase";
    write_key_file(&sol_path, &sol_key.pem(sol_pass), 0o600);
    write_key_file(&evm_path, &evm_key.pem(evm_pass), 0o600);
    let sign_socket = dir.path().join("s.sock");
    let control_socket = dir.path().join("c.sock");
    let (mut signer, ready) = RunningSigner::spawn_evm(
        &dir,
        &sol_path,
        sol_key.public_key.as_str(),
        &evm_path,
        evm_key.public_key.as_str(),
        evm_key.address.as_str(),
        &[],
    );
    assert!(ready.contains("ready"));

    // Legacy status sees the Solana slot only; v2 slot status returns public
    // identity, scheme, chains, capability and locked state without secrets.
    assert_eq!(status_text(&control_socket), "locked");
    let sol_status = status_slot_json(&control_socket, "solana_ed25519");
    assert_eq!(sol_status["slot"], "solana_ed25519");
    assert_eq!(sol_status["scheme"], "ed25519");
    assert_eq!(sol_status["capability"], "solana_ed25519");
    assert_eq!(
        sol_status["chains"],
        serde_json::json!(["solana_mainnet_beta"])
    );
    assert_eq!(
        sol_status["public_identity"]["solana_ed25519"]["public_key"],
        sol_key.public_key.as_str()
    );
    assert_eq!(sol_status["unlock_state"], "locked");
    let evm_status = status_slot_json(&control_socket, "evm_ecdsa");
    assert_eq!(evm_status["slot"], "evm_ecdsa");
    assert_eq!(evm_status["scheme"], "evm_ecdsa");
    assert_eq!(evm_status["capability"], "evm_ecdsa");
    assert_eq!(
        evm_status["chains"],
        serde_json::json!(["ethereum_mainnet", "arbitrum_one"])
    );
    assert_eq!(
        evm_status["public_identity"]["evm_ecdsa"]["public_key"],
        evm_key.public_key.as_str()
    );
    assert_eq!(
        evm_status["public_identity"]["evm_ecdsa"]["address"],
        evm_key.address.as_str()
    );
    assert_eq!(evm_status["unlock_state"], "locked");
    let status_text_all = format!(
        "{} {}",
        serde_json::to_string(&sol_status).unwrap(),
        serde_json::to_string(&evm_status).unwrap()
    );
    for forbidden in [
        "private",
        "passphrase",
        "PRIVATE KEY",
        sol_path.to_str().unwrap(),
        evm_path.to_str().unwrap(),
    ] {
        assert!(
            !status_text_all
                .to_lowercase()
                .contains(&forbidden.to_lowercase())
        );
    }

    let config = SignerConnectionConfig::new(
        SignerSocketPath::parse(sign_socket.to_str().unwrap()).unwrap(),
        65_536,
    )
    .unwrap();
    let client = SignerClient::new(config);
    assert_eq!(
        client
            .get_slot_identity(SignerKeySlot::EvmEcdsa)
            .unwrap()
            .unlock_state(),
        SignerState::Locked
    );
    assert_eq!(
        client
            .get_slot_identity(SignerKeySlot::SolanaEd25519)
            .unwrap()
            .unlock_state(),
        SignerState::Locked
    );
    let evm_request = evm_v2_request(
        evm_key.public_key.clone(),
        evm_key.address.clone(),
        SignerChain::EthereumMainnet,
        b"e2e evm unsigned transaction",
        [0x51u8; 32],
    );
    assert_eq!(
        client.sign_message_v2(&evm_request).unwrap_err(),
        SignerClientError::Protocol(SignerProtocolError::SignerLocked)
    );

    // Legacy unlock is Solana-only. v1 GetIdentity/SignMessage keep working
    // against the Solana slot while v2 EVM remains locked.
    let sol_unlock = unlock_with_password(&control_socket, sol_pass);
    assert!(sol_unlock.status.success());
    assert_eq!(
        String::from_utf8_lossy(&sol_unlock.stdout).trim(),
        "unlocked"
    );
    assert_eq!(status_text(&control_socket), "unlocked");
    assert_eq!(
        status_slot_json(&control_socket, "solana_ed25519")["unlock_state"],
        "unlocked"
    );
    assert_eq!(
        status_slot_json(&control_socket, "evm_ecdsa")["unlock_state"],
        "locked"
    );
    let v1_identity = client.get_identity().unwrap();
    assert_eq!(v1_identity.protocol_version(), 1);
    assert_eq!(v1_identity.signer_public_key(), &sol_key.public_key);
    assert_eq!(v1_identity.state(), SignerState::Unlocked);
    let legacy_request = v1_request(b"e2e legacy v1 message");
    let legacy_signed = client
        .sign_message_expecting(&sol_key.public_key, &legacy_request)
        .unwrap();
    verify_message(
        &sol_key.public_key,
        b"e2e legacy v1 message",
        &legacy_signed.signature(),
    )
    .unwrap();
    assert_eq!(
        client.sign_message_v2(&evm_request).unwrap_err(),
        SignerClientError::Protocol(SignerProtocolError::SignerLocked)
    );

    // Unlock EVM explicitly through the slot control command; only then does
    // the EVM slot sign while Solana keeps its own capability.
    let evm_unlock = unlock_slot_with_password(&control_socket, "evm_ecdsa", evm_pass);
    assert!(
        evm_unlock.status.success(),
        "evm slot unlock failed: {}",
        String::from_utf8_lossy(&evm_unlock.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&evm_unlock.stdout).trim(),
        "unlocked"
    );
    assert_eq!(
        status_slot_json(&control_socket, "evm_ecdsa")["unlock_state"],
        "unlocked"
    );
    let signed_evm = client.sign_message_v2(&evm_request).unwrap();
    assert_eq!(signed_evm.request_id(), evm_request.request_id());
    assert_eq!(signed_evm.chain(), SignerChain::EthereumMainnet);
    assert_eq!(signed_evm.slot(), SignerKeySlot::EvmEcdsa);
    let uniclaviger_data::signer::SignerSignature::EvmEcdsa(signature) = signed_evm.signature()
    else {
        panic!("expected EVM signature");
    };
    verify_evm_digest(
        &evm_key.public_key,
        &evm_key.address,
        &MessageDigest::from_bytes([0x51u8; 32]),
        signature,
    )
    .unwrap();
    let sol_request = solana_v2_request(&sol_key.public_key, b"e2e solana v2 message");
    let signed_sol = client.sign_message_v2(&sol_request).unwrap();
    assert_eq!(signed_sol.request_id(), sol_request.request_id());
    let uniclaviger_data::signer::SignerSignature::Ed25519(ed_signature) = signed_sol.signature()
    else {
        panic!("expected Ed25519 signature");
    };
    verify_message(&sol_key.public_key, b"e2e solana v2 message", ed_signature).unwrap();

    // Legacy lock remains Solana-only: EVM keeps signing, Solana refuses.
    let legacy_lock = lock_signer(&control_socket);
    assert!(legacy_lock.status.success());
    assert_eq!(status_text(&control_socket), "locked");
    assert_eq!(
        status_slot_json(&control_socket, "solana_ed25519")["unlock_state"],
        "locked"
    );
    assert_eq!(
        status_slot_json(&control_socket, "evm_ecdsa")["unlock_state"],
        "unlocked"
    );
    assert!(client.sign_message_v2(&evm_request).is_ok());
    assert_eq!(
        client.sign_message(&legacy_request).unwrap_err(),
        WriteErrorCode::SignerLocked
    );
    assert_eq!(
        client.sign_message_v2(&sol_request).unwrap_err(),
        SignerClientError::Protocol(SignerProtocolError::SignerLocked)
    );
    let evm_lock = lock_slot(&control_socket, "evm_ecdsa");
    assert!(evm_lock.status.success());
    assert_eq!(String::from_utf8_lossy(&evm_lock.stdout).trim(), "locked");
    assert_eq!(
        status_slot_json(&control_socket, "evm_ecdsa")["unlock_state"],
        "locked"
    );
    assert_eq!(
        client.sign_message_v2(&evm_request).unwrap_err(),
        SignerClientError::Protocol(SignerProtocolError::SignerLocked)
    );

    // Unlock EVM again and verify wrong expected identity and raw binding
    // mismatches fail with the structured protocol errors.
    let evm_unlock = unlock_slot_with_password(&control_socket, "evm_ecdsa", evm_pass);
    assert!(evm_unlock.status.success());
    let wrong_identity_request = evm_v2_request(
        other_evm.public_key.clone(),
        other_evm.address.clone(),
        SignerChain::EthereumMainnet,
        b"wrong identity",
        [0x52u8; 32],
    );
    assert_eq!(
        client.sign_message_v2(&wrong_identity_request).unwrap_err(),
        SignerClientError::Protocol(SignerProtocolError::ExpectedIdentityMismatch)
    );

    let original = serde_json::to_value(SignerRequestV2::SignMessage(evm_request.clone())).unwrap();
    let mut bad = original.clone();
    bad["sign_message"]["protocol_version"] = serde_json::json!(1);
    assert_eq!(
        raw_v2_sign(&sign_socket, &bad),
        SignerResponseV2::Error(SignerProtocolError::UnsupportedProtocolVersion)
    );
    let mut bad = original.clone();
    bad["sign_message"]["scheme"] = serde_json::json!("ed25519");
    assert_eq!(
        raw_v2_sign(&sign_socket, &bad),
        SignerResponseV2::Error(SignerProtocolError::SchemeMismatch)
    );
    let mut bad = original.clone();
    bad["sign_message"]["chain"] = serde_json::json!("solana_mainnet_beta");
    assert_eq!(
        raw_v2_sign(&sign_socket, &bad),
        SignerResponseV2::Error(SignerProtocolError::ChainMismatch)
    );
    let mut bad = original.clone();
    bad["sign_message"]["capability"] = serde_json::json!("solana_ed25519");
    assert_eq!(
        raw_v2_sign(&sign_socket, &bad),
        SignerResponseV2::Error(SignerProtocolError::UnsupportedCapability)
    );
    let mut bad = original.clone();
    bad["sign_message"]["slot"] = serde_json::json!("solana_ed25519");
    assert_eq!(
        raw_v2_sign(&sign_socket, &bad),
        SignerResponseV2::Error(SignerProtocolError::SchemeMismatch)
    );
    let mut bad = original.clone();
    bad["sign_message"]["expected_public_identity"] =
        serde_json::to_value(SignerSlotPublicIdentity::evm_ecdsa(
            other_evm.public_key.clone(),
            other_evm.address.clone(),
        ))
        .unwrap();
    assert_eq!(
        raw_v2_sign(&sign_socket, &bad),
        SignerResponseV2::Error(SignerProtocolError::ExpectedIdentityMismatch)
    );
    let bad_get_identity = serde_json::json!({
        "get_identity": {
            "protocol_version": 2,
            "slot": "evm_ecdsa",
            "capability": "solana_ed25519"
        }
    });
    let body = serde_json::to_vec(&bad_get_identity).unwrap();
    let (version, kind, response_body) = raw_roundtrip(&sign_socket, 2, 1, &body);
    assert_eq!(version, 2);
    assert_eq!(kind, 3);
    assert_eq!(
        serde_json::from_slice::<SignerResponseV2>(&response_body).unwrap(),
        SignerResponseV2::Error(SignerProtocolError::UnsupportedCapability)
    );

    signer.send_sigterm();
    let status = signer.wait();
    assert!(status.success());
    let stderr = signer.stderr_text();
    assert!(stderr.contains("audit"));
    assert!(stderr.contains("slot=evm_ecdsa"));
    assert!(stderr.contains("slot=solana_ed25519"));
    assert!(stderr.contains("request_id=req-e2e-evm "));
    assert!(stderr.contains("request_id=req-e2e-sol "));
    let sol_secret = std::str::from_utf8(sol_pass).unwrap();
    let evm_secret = std::str::from_utf8(evm_pass).unwrap();
    for secret in [sol_secret, evm_secret] {
        assert!(!stderr.contains(secret));
        assert!(!String::from_utf8_lossy(&sol_unlock.stdout).contains(secret));
        assert!(!String::from_utf8_lossy(&evm_unlock.stdout).contains(secret));
    }
    assert!(!stderr.contains("PRIVATE KEY"));
    assert!(!stderr.contains(sol_path.to_str().unwrap()));
    assert!(!stderr.contains(evm_path.to_str().unwrap()));
}

#[test]
fn legacy_only_signer_rejects_evm_slot_and_v1_only_fails_explicitly() {
    let dir = TempDir::new("i07legacy");
    let sol_key = DynamicKey::generate();
    let sol_path = dir.path().join("sol.pem");
    let sol_pass = b"legacy solana passphrase";
    write_key_file(&sol_path, &sol_key.pem(sol_pass), 0o600);
    let sign_socket = dir.path().join("s.sock");
    let control_socket = dir.path().join("c.sock");
    let (mut signer, ready) =
        RunningSigner::spawn(&dir, &sol_path, sol_key.public_key.as_str(), &[]);
    assert!(ready.contains("ready"));

    // Missing EVM slot on a legacy single-key startup is rejected explicitly
    // and never guessed as the Solana slot.
    let bad_status = run_control_command(
        &[
            "status",
            "--control-socket",
            control_socket.to_str().unwrap(),
            "--slot",
            "evm_ecdsa",
        ],
        None,
    );
    assert!(!bad_status.status.success());
    assert!(String::from_utf8_lossy(&bad_status.stderr).contains("UnsupportedCapability"));
    let bad_unlock = unlock_slot_with_password(&control_socket, "evm_ecdsa", sol_pass);
    assert!(!bad_unlock.status.success());
    assert!(String::from_utf8_lossy(&bad_unlock.stderr).contains("UnsupportedCapability"));
    assert_eq!(status_text(&control_socket), "locked");
    assert_eq!(
        status_slot_json(&control_socket, "solana_ed25519")["unlock_state"],
        "locked"
    );

    let config = SignerConnectionConfig::new(
        SignerSocketPath::parse(sign_socket.to_str().unwrap()).unwrap(),
        65_536,
    )
    .unwrap();
    let client = SignerClient::new(config);
    assert_eq!(
        client
            .get_slot_identity(SignerKeySlot::EvmEcdsa)
            .unwrap_err(),
        SignerClientError::Protocol(SignerProtocolError::UnsupportedCapability)
    );
    let evm_request = evm_v2_request(
        EvmPublicKey::from_bytes([0x77u8; 64]).unwrap(),
        EvmAddress::from_bytes([0x88u8; 20]).unwrap(),
        SignerChain::EthereumMainnet,
        b"no evm slot",
        [0x53u8; 32],
    );
    assert_eq!(
        client.sign_message_v2(&evm_request).unwrap_err(),
        SignerClientError::Protocol(SignerProtocolError::UnsupportedCapability)
    );

    // The same legacy-only signer still offers its one Solana slot over v2.
    let sol_unlock = unlock_with_password(&control_socket, sol_pass);
    assert!(sol_unlock.status.success());
    assert_eq!(
        client
            .get_slot_identity(SignerKeySlot::SolanaEd25519)
            .unwrap()
            .unlock_state(),
        SignerState::Unlocked
    );
    let sol_request = solana_v2_request(&sol_key.public_key, b"legacy-only v2 solana");
    let signed = client.sign_message_v2(&sol_request).unwrap();
    let uniclaviger_data::signer::SignerSignature::Ed25519(signature) = signed.signature() else {
        panic!("expected Ed25519 signature");
    };
    verify_message(&sol_key.public_key, b"legacy-only v2 solana", signature).unwrap();
    signer.send_sigterm();
    assert!(signer.wait().success());

    // A v2 client talking to a v1-only responder gets an explicit
    // protocol-version refusal and never downgrades to v1 framing.
    let fake_dir = TempDir::new("i07v1only");
    let fake_socket = fake_dir.path().join("s.sock");
    let listener = UnixListener::bind(&fake_socket).unwrap();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut length_bytes = [0u8; 4];
        stream.read_exact(&mut length_bytes).unwrap();
        let payload_len = u32::from_be_bytes(length_bytes) as usize;
        let mut payload = vec![0u8; payload_len];
        stream.read_exact(&mut payload).unwrap();
        assert_eq!(u16::from_be_bytes([payload[0], payload[1]]), 2);
        assert_eq!(payload[2], 1);
        let body = serde_json::to_vec(&WriteErrorCode::ContractViolation).unwrap();
        let response_len = (3 + body.len()) as u32;
        stream.write_all(&response_len.to_be_bytes()).unwrap();
        stream.write_all(&1u16.to_be_bytes()).unwrap();
        stream.write_all(&[3]).unwrap();
        stream.write_all(&body).unwrap();
        stream.flush().unwrap();
    });
    let fake_config = SignerConnectionConfig::new(
        SignerSocketPath::parse(fake_socket.to_str().unwrap()).unwrap(),
        65_536,
    )
    .unwrap();
    let fake_client = SignerClient::new(fake_config);
    assert_eq!(
        fake_client
            .get_slot_identity(SignerKeySlot::EvmEcdsa)
            .unwrap_err(),
        SignerClientError::Protocol(SignerProtocolError::UnsupportedProtocolVersion)
    );
    handle.join().unwrap();

    // Offline signer and offline control socket fail closed as unavailable.
    let offline_dir = TempDir::new("i07offline");
    let offline_socket = offline_dir.path().join("missing.sock");
    let offline_path = SignerSocketPath::parse(offline_socket.to_str().unwrap()).unwrap();
    let offline_config = SignerConnectionConfig::new(offline_path.clone(), 65_536).unwrap();
    let offline_client = SignerClient::new(offline_config);
    assert_eq!(
        offline_client
            .get_slot_identity(SignerKeySlot::EvmEcdsa)
            .unwrap_err(),
        SignerClientError::Write(WriteErrorCode::SignerUnavailable)
    );
    assert_eq!(
        offline_client.sign_message_v2(&evm_request).unwrap_err(),
        SignerClientError::Write(WriteErrorCode::SignerUnavailable)
    );
    assert_eq!(
        status_slot_command(&offline_path, SignerKeySlot::EvmEcdsa),
        Err(WriteErrorCode::SignerUnavailable)
    );
}

#[test]
fn event_account_v2_socket_capability_is_one_time_audited_and_invisible_to_v1() {
    let dir = TempDir::new("evente2e");
    let sol_key = DynamicKey::generate();
    let sol_path = dir.path().join("sol.pem");
    let sol_pass = b"e2e event account passphrase";
    write_key_file(&sol_path, &sol_key.pem(sol_pass), 0o600);
    let sign_socket = dir.path().join("s.sock");
    let _control_socket = dir.path().join("c.sock");
    let (mut signer, ready) =
        RunningSigner::spawn(&dir, &sol_path, sol_key.public_key.as_str(), &[]);
    assert!(ready.contains("ready"));

    let config = SignerConnectionConfig::new(
        SignerSocketPath::parse(sign_socket.to_str().unwrap()).unwrap(),
        65_536,
    )
    .unwrap();
    let client = SignerClient::new(config);
    let transfer_id =
        uniclaviger_data::bridge::BridgeTransferId::parse("bridge-event-e2e-1").unwrap();
    let allocate_request = uniclaviger_data::signer::SignerAllocateEventAccountRequest::new(
        uniclaviger_data::signer::SIGNER_PROTOCOL_VERSION_V2,
        transfer_id.clone(),
        uniclaviger_data::bridge::BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        uniclaviger_data::signer::SignerEventAccountCapability::SolanaBurnEventEd25519,
    )
    .unwrap();
    // Main slot is locked, yet the controlled event capability is independent.
    let allocation = client.allocate_event_account(&allocate_request).unwrap();
    assert_eq!(allocation.transfer_id(), &transfer_id);
    assert_eq!(
        allocation.step(),
        uniclaviger_data::bridge::BridgeWriteStep::Burn
    );
    assert_eq!(allocation.chain(), SignerChain::SolanaMainnetBeta);
    assert!(allocation.capability_expires_at_ms() > 0);
    assert_eq!(
        client
            .get_slot_identity(SignerKeySlot::SolanaEd25519)
            .unwrap()
            .unlock_state(),
        SignerState::Locked
    );

    let message = b"e2e frozen burn unsigned message bytes";
    let digest = {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(message);
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(&hash);
        MessageDigest::from_bytes(bytes)
    };
    let sign_request = uniclaviger_data::signer::SignerSignEventAccountRequest::new(
        uniclaviger_data::signer::SIGNER_PROTOCOL_VERSION_V2,
        RequestId("req-event-e2e-1".to_string()),
        allocation.handle().clone(),
        transfer_id.clone(),
        uniclaviger_data::bridge::BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        uniclaviger_data::signer::SignerEventAccountCapability::SolanaBurnEventEd25519,
        allocation.event_public_key().clone(),
        message.to_vec(),
        digest,
    )
    .unwrap();
    let signed = client.sign_event_account_digest(&sign_request).unwrap();
    assert_eq!(signed.request_id(), sign_request.request_id());
    assert_eq!(signed.validate_against_request(&sign_request), Ok(()));
    verify_message(allocation.event_public_key(), message, &signed.signature()).unwrap();
    // One-time capability: a second sign request is refused.
    assert_eq!(
        client.sign_event_account_digest(&sign_request).unwrap_err(),
        SignerClientError::Protocol(SignerProtocolError::EventAccountUnavailable)
    );
    // Main slot remains locked; event sign did not unlock it.
    assert_eq!(
        client
            .get_slot_identity(SignerKeySlot::SolanaEd25519)
            .unwrap()
            .unlock_state(),
        SignerState::Locked
    );

    // A second allocation can be retired before use and never signs.
    let second_request = uniclaviger_data::signer::SignerAllocateEventAccountRequest::new(
        uniclaviger_data::signer::SIGNER_PROTOCOL_VERSION_V2,
        uniclaviger_data::bridge::BridgeTransferId::parse("bridge-event-e2e-2").unwrap(),
        uniclaviger_data::bridge::BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        uniclaviger_data::signer::SignerEventAccountCapability::SolanaBurnEventEd25519,
    )
    .unwrap();
    let second = client.allocate_event_account(&second_request).unwrap();
    let retire_request = uniclaviger_data::signer::SignerRetireEventAccountRequest::new(
        uniclaviger_data::signer::SIGNER_PROTOCOL_VERSION_V2,
        second.handle().clone(),
        second.transfer_id().clone(),
        second.step(),
        second.chain(),
        second.capability(),
        second.event_public_key().clone(),
    )
    .unwrap();
    assert!(
        client
            .retire_event_account(&retire_request)
            .unwrap()
            .retired()
    );
    let second_sign = uniclaviger_data::signer::SignerSignEventAccountRequest::new(
        uniclaviger_data::signer::SIGNER_PROTOCOL_VERSION_V2,
        RequestId("req-event-e2e-2".to_string()),
        second.handle().clone(),
        second.transfer_id().clone(),
        second.step(),
        second.chain(),
        second.capability(),
        second.event_public_key().clone(),
        message.to_vec(),
        digest,
    )
    .unwrap();
    assert_eq!(
        client.sign_event_account_digest(&second_sign).unwrap_err(),
        SignerClientError::Protocol(SignerProtocolError::EventAccountUnavailable)
    );

    // A v1 client frame cannot request event-account allocation.
    let body = serde_json::to_vec(
        &uniclaviger_data::signer::SignerRequestV2::AllocateEventAccount(allocate_request),
    )
    .unwrap();
    let (version, kind, response_body) = raw_roundtrip(&sign_socket, 1, 3, &body);
    assert_eq!(version, 1);
    assert_eq!(kind, 3);
    assert_eq!(
        serde_json::from_slice::<WriteErrorCode>(&response_body).unwrap(),
        WriteErrorCode::ContractViolation
    );

    signer.send_sigterm();
    assert!(signer.wait().success());
    let stderr = signer.stderr_text();
    assert!(stderr.contains("capability=event_account"));
    assert!(stderr.contains("event_account_allocate"));
    assert!(stderr.contains("event_account_sign"));
    assert!(stderr.contains("event_account_wipe"));
    assert!(stderr.contains("event_account_retire"));
    assert!(!stderr.contains("e2e event account passphrase"));
    assert!(!stderr.contains("PRIVATE KEY"));
    assert!(!stderr.contains(sol_path.to_str().unwrap()));
}
