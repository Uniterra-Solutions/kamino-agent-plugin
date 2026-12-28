//! Offline end-to-end tests for the optional macOS Keychain unlock helper.
//!
//! Every test uses a dynamically generated encrypted test key, a throwaway
//! test passphrase, a fake `security` shim placed first on PATH, and temporary
//! sockets in a private temporary directory. No real key file, real keychain
//! item, real `security` invocation, or real signer is touched, and all
//! temporary files are removed when the test finishes.

#![cfg(target_os = "macos")]

mod support;

use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use support::{DynamicKey, TempDir, write_key_file};

const BIN: &str = env!("CARGO_BIN_EXE_uniclaviger-signer");

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("host layer")
        .parent()
        .expect("crates")
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

fn helper_path() -> PathBuf {
    workspace_root().join("skills/uniclaviger-signer/scripts/keychain-unlock.py")
}

fn python_bin() -> String {
    let output = Command::new("python3")
        .arg("-c")
        .arg("import sys; print(sys.executable)")
        .output()
        .expect("python3 must be available for the Keychain helper tests");
    assert!(output.status.success(), "python3 executable lookup failed");
    String::from_utf8(output.stdout)
        .expect("python3 path is UTF-8")
        .trim()
        .to_string()
}

fn test_passphrase(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("kc-{tag}-{}-{nanos}", std::process::id())
}

struct RunningSigner {
    child: Child,
}

impl RunningSigner {
    fn spawn(dir: &Path, key_path: &Path, public_key: &str) -> (Self, String) {
        let sign_socket = dir.join("s.sock");
        let control_socket = dir.join("c.sock");
        let mut child = Command::new(BIN)
            .arg("serve")
            .arg("--socket")
            .arg(&sign_socket)
            .arg("--control-socket")
            .arg(&control_socket)
            .arg("--key")
            .arg(key_path)
            .arg("--public-key")
            .arg(public_key)
            .arg("--idle-timeout")
            .arg("120")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn uniclaviger-signer serve");
        let stdout = child.stdout.take().unwrap();
        let mut reader = BufReader::new(stdout);
        let mut ready = String::new();
        reader.read_line(&mut ready).unwrap();
        (Self { child }, ready)
    }
}

impl Drop for RunningSigner {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn control_command(control_socket: &Path, subcommand: &str) -> Output {
    Command::new(BIN)
        .arg(subcommand)
        .arg("--control-socket")
        .arg(control_socket)
        .stdin(Stdio::null())
        .output()
        .expect("run uniclaviger-signer control subcommand")
}

fn status(control_socket: &Path) -> String {
    let output = control_command(control_socket, "status");
    assert!(
        output.status.success(),
        "status failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn lock(control_socket: &Path) {
    let output = control_command(control_socket, "lock");
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "locked");
}

fn fake_security_dir(dir: &Path, name: &str, script_body: &str) -> PathBuf {
    let bin_dir = dir.join(name);
    fs::create_dir(&bin_dir).unwrap();
    fs::set_permissions(&bin_dir, fs::Permissions::from_mode(0o700)).unwrap();
    let script = bin_dir.join("security");
    fs::write(&script, format!("#!/bin/sh\n{script_body}\n")).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    bin_dir
}

fn path_with_dir(bin_dir: &Path) -> String {
    let existing = std::env::var("PATH").unwrap_or_else(|_| "/usr/bin:/bin".to_string());
    format!("{}:{existing}", bin_dir.display())
}

fn run_helper(bin_dir: &Path, args: &[&str], timeout_secs: Option<u32>) -> Output {
    let mut command = Command::new(python_bin());
    command.arg(helper_path());
    command.args(args);
    if let Some(seconds) = timeout_secs {
        command.arg("--timeout-secs").arg(seconds.to_string());
    }
    command
        .env("PATH", path_with_dir(bin_dir))
        .stdin(Stdio::null())
        .output()
        .expect("run Keychain unlock helper")
}

fn combined_output(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn assert_no_secret(output: &Output, secret: &str) {
    let text = combined_output(output);
    assert!(
        !text.contains(secret),
        "helper output leaked the test passphrase: {text:?}"
    );
}

#[test]
fn keychain_helper_unlocks_locks_and_fails_closed_without_leaking() {
    let dir = TempDir::new("khkc");
    let passphrase = test_passphrase("ok");
    let wrong_passphrase = test_passphrase("wrong");
    let key = DynamicKey::generate();
    let key_path = dir.path().join("key.pem");
    write_key_file(&key_path, &key.pem(passphrase.as_bytes()), 0o600);
    let control_socket = dir.path().join("c.sock");
    let (_signer, ready) = RunningSigner::spawn(dir.path(), &key_path, key.public_key.as_str());
    assert!(ready.contains("ready"));
    assert_eq!(status(&control_socket), "locked");

    // Fake `security` shim logs argv/env (never the passphrase as an argument)
    // and returns the test passphrase once on stdout.
    let log_path = dir.path().join("security.log");
    let ok_body = format!(
        "log='{}'\n{{\n  printf 'argv=%s\\n' \"$*\"\n  env\n}} >> \"$log\"\nprintf '%s\\n' '{}'",
        log_path.display(),
        passphrase
    );
    let ok_bin = fake_security_dir(dir.path(), "ok-bin", &ok_body);
    let output = run_helper(
        &ok_bin,
        &[
            "--control-socket",
            control_socket.to_str().unwrap(),
            "--signer-bin",
            BIN,
        ],
        None,
    );
    assert!(
        output.status.success(),
        "helper failed: {}",
        combined_output(&output)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "unlocked\n");
    assert!(output.stderr.is_empty());
    assert_no_secret(&output, &passphrase);
    assert_eq!(status(&control_socket), "unlocked");

    let log = fs::read_to_string(&log_path).unwrap();
    assert!(log.contains(
        "argv=find-generic-password -s uniclaviger-signer-unlock -a signer-key-passphrase -w"
    ));
    assert!(
        !log.contains(&passphrase),
        "passphrase leaked into shim log"
    );
    let argv_lines = log.lines().filter(|line| line.starts_with("argv=")).count();
    assert_eq!(argv_lines, 1, "helper must invoke security exactly once");

    // Explicit lock works after helper unlock; helper itself never locks.
    lock(&control_socket);
    assert_eq!(status(&control_socket), "locked");

    // Wrong passphrase from Keychain: fail closed, one attempt only, no echo.
    let wrong_body = format!(
        "log='{}'\necho 'argv=wrong' >> \"$log\"\nprintf '%s\\n' '{}'",
        log_path.display(),
        wrong_passphrase
    );
    let wrong_bin = fake_security_dir(dir.path(), "wrong-bin", &wrong_body);
    let wrong_output = run_helper(
        &wrong_bin,
        &[
            "--control-socket",
            control_socket.to_str().unwrap(),
            "--signer-bin",
            BIN,
        ],
        None,
    );
    assert!(!wrong_output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&wrong_output.stderr).trim(),
        "keychain-unlock: unlock_failed"
    );
    assert_no_secret(&wrong_output, &wrong_passphrase);
    assert_no_secret(&wrong_output, &passphrase);
    assert_eq!(status(&control_socket), "locked");
    let log = fs::read_to_string(&log_path).unwrap();
    assert_eq!(
        log.lines().filter(|line| line.starts_with("argv=")).count(),
        argv_lines + 1,
        "wrong passphrase helper must run security exactly once"
    );

    // Missing Keychain item: raw security stdout/stderr must not leak, and the
    // helper must fail non-zero without unlocking or calling lock.
    let marker = test_passphrase("raw-marker");
    let missing_body = format!(
        "printf '%s\\n' '{}'\nprintf 'stderr-%s\\n' '{}' >&2\nexit 44",
        marker, marker
    );
    let missing_bin = fake_security_dir(dir.path(), "missing-bin", &missing_body);
    let missing_output = run_helper(
        &missing_bin,
        &[
            "--control-socket",
            control_socket.to_str().unwrap(),
            "--signer-bin",
            BIN,
        ],
        None,
    );
    assert!(!missing_output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&missing_output.stderr).trim(),
        "keychain-unlock: keychain_read_failed"
    );
    assert_no_secret(&missing_output, &marker);
    assert_eq!(status(&control_socket), "locked");

    // Invalid Keychain value (embedded newline) is rejected without leaking.
    let invalid_body = format!(
        "printf '%s\\n%s\\n' '{}' '{}'",
        test_passphrase("line1"),
        test_passphrase("line2")
    );
    let invalid_bin = fake_security_dir(dir.path(), "invalid-bin", &invalid_body);
    let invalid_output = run_helper(
        &invalid_bin,
        &[
            "--control-socket",
            control_socket.to_str().unwrap(),
            "--signer-bin",
            BIN,
        ],
        None,
    );
    assert!(!invalid_output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&invalid_output.stderr).trim(),
        "keychain-unlock: keychain_value_invalid"
    );
    assert_eq!(status(&control_socket), "locked");

    // Missing socket fails before touching `security`.
    let short_bin = fake_security_dir(
        dir.path(),
        "short-bin",
        &format!(
            "touch '{}'\nprintf '%s\\n' '{}'",
            dir.path().join("security-was-called").display(),
            passphrase
        ),
    );
    let missing_socket = dir.path().join("does-not-exist.sock");
    let socket_output = run_helper(
        &short_bin,
        &[
            "--control-socket",
            missing_socket.to_str().unwrap(),
            "--signer-bin",
            BIN,
        ],
        None,
    );
    assert!(!socket_output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&socket_output.stderr).trim(),
        "keychain-unlock: control_socket_unavailable"
    );
    assert!(!dir.path().join("security-was-called").exists());
    assert_no_secret(&socket_output, &passphrase);

    // `security` timeout is bounded and leaves the signer locked.
    let slow_bin = fake_security_dir(dir.path(), "slow-bin", "exec sleep 30");
    let started = Instant::now();
    let timeout_output = run_helper(
        &slow_bin,
        &[
            "--control-socket",
            control_socket.to_str().unwrap(),
            "--signer-bin",
            BIN,
        ],
        Some(1),
    );
    assert!(started.elapsed() < Duration::from_secs(8));
    assert!(!timeout_output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&timeout_output.stderr).trim(),
        "keychain-unlock: keychain_timeout"
    );
    assert_eq!(status(&control_socket), "locked");

    // Signer unlock timeout is also bounded and does not leak the passphrase.
    let slow_signer = dir.path().join("slow-signer");
    fs::write(&slow_signer, "#!/bin/sh\nexec sleep 30\n").unwrap();
    fs::set_permissions(&slow_signer, fs::Permissions::from_mode(0o755)).unwrap();
    let fast_bin = fake_security_dir(
        dir.path(),
        "fast-bin",
        &format!("printf '%s\\n' '{}'", passphrase),
    );
    let started = Instant::now();
    let signer_timeout_output = run_helper(
        &fast_bin,
        &[
            "--control-socket",
            control_socket.to_str().unwrap(),
            "--signer-bin",
            slow_signer.to_str().unwrap(),
        ],
        Some(1),
    );
    assert!(started.elapsed() < Duration::from_secs(8));
    assert!(!signer_timeout_output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&signer_timeout_output.stderr).trim(),
        "keychain-unlock: unlock_timeout"
    );
    assert_no_secret(&signer_timeout_output, &passphrase);
    assert_eq!(status(&control_socket), "locked");

    // Passphrase arguments are rejected as usage errors, never accepted.
    let usage_output = run_helper(
        &ok_bin,
        &[
            "--control-socket",
            control_socket.to_str().unwrap(),
            "--passphrase",
            "must-not-be-accepted",
        ],
        None,
    );
    assert_eq!(usage_output.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&usage_output.stderr).trim(),
        "keychain-unlock: invalid_arguments"
    );
    assert!(!combined_output(&usage_output).contains("must-not-be-accepted"));
}
