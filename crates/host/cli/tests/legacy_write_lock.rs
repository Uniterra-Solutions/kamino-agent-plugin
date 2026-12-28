//! T01 legacy write lock: old CLI write flags refuse before any signer read,
//! confirmation prompt, account read or RPC dispatch. All transports are
//! offline doubles.

use std::fs;
use std::net::TcpListener;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

const WALLET: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const RESERVE: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";

struct TempRoot {
    path: PathBuf,
}

impl TempRoot {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "uniclaviger-legacy-lock-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn cli_binary_parse_errors_refuse_before_any_signer_or_rpc_connection() {
    let root = TempRoot::new("binary");
    let config_home = root.path.join("xdg");
    fs::create_dir_all(&config_home).unwrap();
    let signer_socket = root.path.join("sign.sock");
    let unix_listener = UnixListener::bind(&signer_socket).unwrap();
    unix_listener.set_nonblocking(true).unwrap();
    let tcp_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    tcp_listener.set_nonblocking(true).unwrap();
    let rpc_url = format!("http://{}/rpc", tcp_listener.local_addr().unwrap());
    let binary = env!("CARGO_BIN_EXE_uniclaviger");
    let output = Command::new(binary)
        .args([
            "deposit-collateral",
            "--market",
            MARKET,
            "--reserve",
            RESERVE,
            "--liquidity-base-units",
            "1000000",
            "--wallet",
            WALLET,
            "--obligation-id",
            "5",
            "--json",
            "--rpc-url",
            &rpc_url,
        ])
        .env("XDG_CONFIG_HOME", &config_home)
        .env("UNICLAVIGER_SIGNER_SOCKET", &signer_socket)
        .env("UNICLAVIGER_RPC_URL", &rpc_url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run uniclaviger binary");
    let code = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(code, 2, "stderr: {stderr}");
    assert!(stdout.is_empty(), "parse error writes no output document");
    assert!(!stdout.contains("passphrase"));
    assert!(!stderr.contains("passphrase"));
    match unix_listener.accept() {
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
        Ok(_) => panic!("CLI binary connected to the signer socket"),
        Err(error) => panic!("signer listener error: {error}"),
    }
    match tcp_listener.accept() {
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
        Ok(_) => panic!("CLI binary dispatched an RPC connection"),
        Err(error) => panic!("RPC listener error: {error}"),
    }
}
