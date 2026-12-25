//! Dependency-free allowlist test for this crate's frozen public surface.

use std::fs;
use std::path::{Path, PathBuf};

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
        .map(|entry| entry.expect("read directory entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// Remove line and block comments while preserving code and string/char literals.
fn strip_comments(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut block_depth = 0usize;
    let mut in_string = false;
    let mut in_char = false;

    while index < bytes.len() {
        let byte = bytes[index];
        if block_depth > 0 {
            if index + 1 < bytes.len() && byte == b'/' && bytes[index + 1] == b'*' {
                block_depth += 1;
                index += 2;
            } else if index + 1 < bytes.len() && byte == b'*' && bytes[index + 1] == b'/' {
                block_depth -= 1;
                index += 2;
            } else {
                if byte == b'\n' {
                    out.push(b'\n');
                }
                index += 1;
            }
            continue;
        }
        if in_string {
            out.push(byte);
            if byte == b'\\' && index + 1 < bytes.len() {
                out.push(bytes[index + 1]);
                index += 2;
                continue;
            }
            if byte == b'"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if in_char {
            out.push(byte);
            if byte == b'\\' && index + 1 < bytes.len() {
                out.push(bytes[index + 1]);
                index += 2;
                continue;
            }
            if byte == b'\'' {
                in_char = false;
            }
            index += 1;
            continue;
        }
        if byte == b'"' {
            in_string = true;
            out.push(byte);
            index += 1;
            continue;
        }
        if byte == b'\'' {
            let is_char_literal = (index + 2 < bytes.len() && bytes[index + 2] == b'\'')
                || (index + 1 < bytes.len()
                    && bytes[index + 1] == b'\\'
                    && bytes[index + 2..].iter().take(6).any(|byte| *byte == b'\''));
            if is_char_literal {
                in_char = true;
            }
            out.push(byte);
            index += 1;
            continue;
        }
        if index + 1 < bytes.len() && byte == b'/' && bytes[index + 1] == b'/' {
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
            continue;
        }
        if index + 1 < bytes.len() && byte == b'/' && bytes[index + 1] == b'*' {
            block_depth = 1;
            index += 2;
            continue;
        }
        out.push(byte);
        index += 1;
    }
    String::from_utf8(out).expect("comment stripping preserves UTF-8")
}

fn public_declarations(source_root: &Path, files: &[PathBuf]) -> Vec<(String, String)> {
    let mut declarations = Vec::new();
    for file in files {
        let relative = file
            .strip_prefix(source_root)
            .expect("source under src")
            .to_string_lossy()
            .replace('\\', "/");
        let source = fs::read_to_string(file)
            .unwrap_or_else(|error| panic!("read {}: {error}", file.display()));
        for line in strip_comments(&source).lines() {
            let trimmed = line.trim();
            // Only bare `pub` is part of the outward surface. `pub(crate)`,
            // `pub(super)` and private items stay crate-internal.
            if trimmed.split_whitespace().any(|token| token == "pub") {
                declarations.push((relative.clone(), trimmed.to_string()));
            }
        }
    }
    declarations.sort();
    declarations
}

#[test]
fn public_surface_scans_all_sources_against_frozen_allowlist() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source_root = manifest_dir.join("src");
    let mut files = Vec::new();
    collect_rs(&source_root, &mut files);
    for required in [
        "src/lib.rs",
        "src/main.rs",
        "src/host/mod.rs",
        "src/host/machine.rs",
        "src/host/lifecycle.rs",
        "src/host/position.rs",
        "src/host/position_io.rs",
        "src/host/tasks.rs",
        "src/host/tests.rs",
    ] {
        assert!(
            files.iter().any(|file| file.ends_with(required)),
            "source scan must cover {required}"
        );
    }

    let expected: Vec<(String, String)> = [
        // Crate root: only the public host module and its frozen re-exports.
        ("lib.rs", "pub mod host;"),
        ("lib.rs", "pub use host::*;"),
        // Declared Host actor state machines.
        ("host/machine.rs", "pub host_command_flow {"),
        ("host/machine.rs", "pub host_binding_flow {"),
        ("host/machine.rs", "pub host_query_flow {"),
        ("host/machine.rs", "pub host_output_flow {"),
        ("host/machine.rs", "pub host_lifecycle_flow {"),
        // Declared Host actor, lifecycle handle, task runner and input/output
        // type contract.
        ("host/mod.rs", "pub mod machine;"),
        ("host/mod.rs", "pub use lifecycle::HostLifecycle;"),
        ("host/mod.rs", "pub use position::{"),
        ("host/mod.rs", "pub use tasks::RealTaskRunner;"),
        (
            "host/mod.rs",
            "pub use write::{WriteHostOutcome, WriteHostRequest};",
        ),
        // v2 position simulation session and injected planner/nonce ports.
        ("host/position.rs", "pub acquired_resources: Vec<String>,"),
        ("host/position.rs", "pub contract_errors: Vec<SafeError>,"),
        ("host/position.rs", "pub errors: Vec<PositionError>,"),
        ("host/position.rs", "pub fn new("),
        (
            "host/position.rs",
            "pub fn run(&mut self, input: PositionHostRequest) -> PositionHostOutcome {",
        ),
        ("host/position.rs", "pub output_mode: OutputMode,"),
        ("host/position.rs", "pub output_written: bool,"),
        ("host/position.rs", "pub released_resources: Vec<String>,"),
        ("host/position.rs", "pub rendered: Option<RenderedOutput>,"),
        ("host/position.rs", "pub report: Option<PositionReport>,"),
        ("host/position.rs", "pub request: PositionRequest,"),
        ("host/position.rs", "pub request_id: RequestId,"),
        ("host/position.rs", "pub status: HostStatus,"),
        ("host/position.rs", "pub struct HostPositionSession<'a> {"),
        ("host/position.rs", "pub struct PositionHostOutcome {"),
        ("host/position.rs", "pub struct PositionHostRequest {"),
        ("host/position.rs", "pub task_order: Vec<TaskKind>,"),
        ("host/position.rs", "pub trait PositionNonceSource {"),
        ("host/position.rs", "pub trait PositionPlannerPort {"),
        (
            "host/mod.rs",
            "pub const KLEND_PROGRAM_ID: &str = \"KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD\";",
        ),
        (
            "host/mod.rs",
            "pub const DEFAULT_CONFIG_ID: &str = \"default\";",
        ),
        (
            "host/mod.rs",
            "pub const DEFAULT_MAINNET_RPC_URL: &str = \"https://api.mainnet-beta.solana.com\";",
        ),
        ("host/mod.rs", "pub struct HostConfig {"),
        ("host/mod.rs", "pub fn standard() -> Self {"),
        (
            "host/mod.rs",
            "pub fn with_query_plan(mut self, query_plan: QueryPlan) -> Self {",
        ),
        (
            "host/mod.rs",
            "pub fn with_page_version(mut self, page_version: PageVersion) -> Self {",
        ),
        (
            "host/mod.rs",
            "pub fn with_rpc_url(mut self, rpc_url: impl Into<String>) -> Self {",
        ),
        (
            "host/mod.rs",
            "pub fn with_portfolio_url(mut self, url: impl Into<String>) -> Self {",
        ),
        (
            "host/mod.rs",
            "pub fn with_metrics_url(mut self, url: impl Into<String>) -> Self {",
        ),
        (
            "host/mod.rs",
            "pub fn with_rpc_timeout(mut self, timeout: Duration) -> Self {",
        ),
        (
            "host/mod.rs",
            "pub fn with_retry_policy(mut self, retry_policy: HostRetryPolicy) -> Self {",
        ),
        (
            "host/mod.rs",
            "pub fn with_signer_socket(mut self, signer_socket: SignerSocketPath) -> Self {",
        ),
        (
            "host/mod.rs",
            "pub fn with_write_attempts(mut self, status_attempts: usize, resend_attempts: usize) -> Self {",
        ),
        (
            "host/mod.rs",
            "pub fn with_write_confirmation_ttl(mut self, ttl: Duration) -> Self {",
        ),
        // Host-owned bounded retry/backoff policy and injected sleeper.
        ("host/mod.rs", "pub struct HostRetryPolicy {"),
        ("host/mod.rs", "pub fn standard() -> Self {"),
        (
            "host/mod.rs",
            "pub fn new(max_attempts: usize, initial_backoff: Duration, max_backoff: Duration) -> Self {",
        ),
        (
            "host/mod.rs",
            "pub fn max_attempts(&self) -> usize {",
        ),
        (
            "host/mod.rs",
            "pub fn initial_backoff(&self) -> Duration {",
        ),
        (
            "host/mod.rs",
            "pub fn max_backoff(&self) -> Duration {",
        ),
        ("host/mod.rs", "pub trait HostSleeper {"),
        ("host/mod.rs", "pub enum HostCommand {"),
        ("host/mod.rs", "pub struct HostRequest {"),
        ("host/mod.rs", "pub request_id: RequestId,"),
        ("host/mod.rs", "pub scope: Scope,"),
        ("host/mod.rs", "pub command: HostCommand,"),
        ("host/mod.rs", "pub mode: OutputMode,"),
        ("host/mod.rs", "pub trait HostClock {"),
        ("host/mod.rs", "pub struct SystemClock;"),
        ("host/mod.rs", "pub struct FixedClock {"),
        ("host/mod.rs", "pub fn new(timestamp: Timestamp) -> Self {"),
        ("host/mod.rs", "pub trait HostIo {"),
        ("host/mod.rs", "pub struct TerminalHostIo<T: TerminalIo> {"),
        ("host/mod.rs", "pub fn new(terminal: T) -> Self {"),
        ("host/mod.rs", "pub trait HostTasks {"),
        ("host/mod.rs", "pub enum HostStatus {"),
        ("host/mod.rs", "pub struct HostOutcome {"),
        ("host/mod.rs", "pub status: HostStatus,"),
        ("host/mod.rs", "pub report: Option<Report>,"),
        ("host/mod.rs", "pub rendered: Option<RenderedOutput>,"),
        ("host/mod.rs", "pub output_written: bool,"),
        ("host/mod.rs", "pub contract_errors: Vec<SafeError>,"),
        ("host/mod.rs", "pub task_order: Vec<TaskKind>,"),
        ("host/mod.rs", "pub acquired_resources: Vec<String>,"),
        ("host/mod.rs", "pub released_resources: Vec<String>,"),
        ("host/mod.rs", "pub store_write: Option<StoreWriteResult>,"),
        ("host/mod.rs", "pub struct Host<'a> {"),
        ("host/mod.rs", "pub fn new("),
        ("host/mod.rs", "pub fn new_with_sleeper("),
        (
            "host/mod.rs",
            "pub fn run(&mut self, request: HostRequest) -> HostOutcome {",
        ),
        // Declared lifecycle handle for host_lifecycle_flow.
        ("host/lifecycle.rs", "pub struct HostLifecycle {"),
        ("host/lifecycle.rs", "pub fn new() -> Self {"),
        (
            "host/lifecycle.rs",
            "pub fn state(&self) -> host_lifecycle_flow::State {",
        ),
        ("host/lifecycle.rs", "pub fn acquired(&self) -> &[String] {"),
        ("host/lifecycle.rs", "pub fn released(&self) -> &[String] {"),
        ("host/lifecycle.rs", "pub fn failed(&self) -> bool {"),
        ("host/lifecycle.rs", "pub fn active_len(&self) -> usize {"),
        (
            "host/lifecycle.rs",
            "pub fn acquire(&mut self, resource: &str) {",
        ),
        ("host/lifecycle.rs", "pub fn release_one(&mut self) {"),
        ("host/lifecycle.rs", "pub fn shutdown(&mut self) -> bool {"),
        (
            "host/lifecycle.rs",
            "pub fn shutdown_with_failure(&mut self, fail_at: Option<usize>) -> bool {",
        ),
        (
            "host/lifecycle.rs",
            "pub fn fail_start(&mut self) -> bool {",
        ),
        ("host/lifecycle.rs", "pub fn interrupt(&mut self) -> bool {"),
        // Declared concrete task runner handle.
        ("host/tasks.rs", "pub struct RealTaskRunner {"),
        ("host/write.rs", "pub acquired_resources: Vec<String>,"),
        ("host/write.rs", "pub amount: AmountSpec,"),
        ("host/write.rs", "pub confirm_digest: Option<ConfirmationDigest>,"),
        ("host/write.rs", "pub contract_errors: Vec<SafeError>,"),
        (
            "host/write.rs",
            "pub fn run_write(&mut self, request: WriteHostRequest) -> WriteHostOutcome {",
        ),
        ("host/write.rs", "pub market: AccountId,"),
        ("host/write.rs", "pub mode: OutputMode,"),
        ("host/write.rs", "pub obligation: Option<AccountId>,"),
        ("host/write.rs", "pub operation: WriteOperation,"),
        ("host/write.rs", "pub output_written: bool,"),
        ("host/write.rs", "pub preview: Option<Preview>,"),
        ("host/write.rs", "pub released_resources: Vec<String>,"),
        ("host/write.rs", "pub rendered: Option<RenderedOutput>,"),
        ("host/write.rs", "pub report: Option<WriteReport>,"),
        ("host/write.rs", "pub request_id: RequestId,"),
        ("host/write.rs", "pub reserve: AccountId,"),
        ("host/write.rs", "pub scope: Scope,"),
        ("host/write.rs", "pub status: HostStatus,"),
        ("host/write.rs", "pub struct WriteHostOutcome {"),
        ("host/write.rs", "pub struct WriteHostRequest {"),
        ("host/write.rs", "pub task_order: Vec<TaskKind>,"),
        ("host/write.rs", "pub wallet: Option<WalletAddress>,"),
        (
            "host/tasks.rs",
            "pub fn offline(store: LocalStore) -> Self {",
        ),
        (
            "host/tasks.rs",
            "pub fn live(store: LocalStore, config: &HostConfig) -> Self {",
        ),
        ("host/tasks.rs", "pub fn live_with("),
        ("host/tasks.rs", "pub fn live_with_sources("),
        ("host/tasks.rs", "pub fn production_d1_b("),
        ("host/tasks.rs", "pub fn new("),
        (
            "host/tasks.rs",
            "pub fn with_signer_socket(mut self, signer_socket: SignerSocketPath) -> Self {",
        ),
        (
            "host/tasks.rs",
            "pub fn with_write_rpc_url(mut self, url: impl Into<String>) -> Self {",
        ),
        (
            "host/tasks.rs",
            "pub fn with_write_transport(mut self, transport: Box<dyn SolanaRpcTransport>) -> Self {",
        ),
    ]
    .into_iter()
    .map(|(file, text)| (file.to_string(), text.to_string()))
    .collect();
    let mut expected = expected;
    expected.sort();

    assert_eq!(
        public_declarations(&source_root, &files),
        expected,
        "only the frozen Host contract may be public"
    );

    // The crate root exposes the host module; lifecycle/tasks helper modules
    // and wiring-only test modules stay private.
    let lib = fs::read_to_string(source_root.join("lib.rs")).expect("read lib.rs");
    let public_modules: Vec<&str> = lib
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("pub mod "))
        .collect();
    assert_eq!(public_modules, vec!["pub mod host;"]);
    let host_mod = fs::read_to_string(source_root.join("host/mod.rs")).expect("read host/mod.rs");
    assert!(host_mod.contains("\nmod lifecycle;"));
    assert!(host_mod.contains("\nmod position;"));
    assert!(host_mod.contains("\nmod position_io;"));
    assert!(host_mod.contains("\nmod tasks;"));
    assert!(host_mod.contains("#[cfg(test)]\nmod tests;"));
    assert!(!host_mod.contains("pub mod lifecycle;"));
    assert!(!host_mod.contains("pub mod position;"));
    assert!(!host_mod.contains("pub mod position_io;"));
    assert!(!host_mod.contains("pub mod tasks;"));
    assert!(!host_mod.contains("pub mod tests;"));

    for file in &files {
        let text = fs::read_to_string(file).unwrap_or_else(|error| {
            panic!("read {}: {error}", file.display());
        });
        assert!(
            !strip_comments(&text).contains("pub(crate)"),
            "{} must use true private visibility instead of pub(crate) helpers",
            file.display()
        );
    }
}
