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
        ("host/machine.rs", "pub host_query_flow {"),
        ("host/machine.rs", "pub host_output_flow {"),
        ("host/machine.rs", "pub host_lifecycle_flow {"),
        // Declared Host actor, lifecycle handle, task runner and input/output
        // type contract.
        ("host/mod.rs", "pub mod bridge;"),
        ("host/mod.rs", "pub mod machine;"),
        ("host/mod.rs", "pub use lifecycle::HostLifecycle;"),
        ("host/mod.rs", "pub use position::{"),
        ("host/mod.rs", "pub use tasks::RealTaskRunner;"),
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
        ("host/position.rs", "pub task_order: Vec<&'static str>,"),
        (
            "host/position.rs",
            "pub type PositionPlannerOperation = &'static str;",
        ),
        (
            "host/position.rs",
            "pub const PLANNER_OPERATION_PLAN: PositionPlannerOperation = \"position_plan\";",
        ),
        (
            "host/position.rs",
            "pub const PLANNER_OPERATION_READ_SNAPSHOT: PositionPlannerOperation = \"position_read_snapshot\";",
        ),
        (
            "host/position.rs",
            "pub const PLANNER_OPERATION_DESCRIBE_PRICES: PositionPlannerOperation = \"position_describe_prices\";",
        ),
        (
            "host/position.rs",
            "pub const PLANNER_OPERATION_DECODE_SCOPE: PositionPlannerOperation = \"position_decode_scope\";",
        ),
        (
            "host/position.rs",
            "pub const PLANNER_OPERATION_DESCRIBE_POST: PositionPlannerOperation = \"position_describe_post\";",
        ),
        (
            "host/position.rs",
            "pub const PLANNER_OPERATION_VALIDATE_SIMULATION: PositionPlannerOperation =",
        ),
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
        (
            "host/mod.rs",
            "pub fn with_cli_endpoint_candidates(",
        ),
        (
            "host/mod.rs",
            "pub fn resolve_position_rpc_endpoint(",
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
        ("host/mod.rs", "pub struct RuntimeNow<'a> {"),
        ("host/mod.rs", "pub fn new(clock: &'a dyn HostClock) -> Self {"),
        ("host/mod.rs", "pub fn system() -> RuntimeNow<'static> {"),
        ("host/mod.rs", "pub fn now(&self) -> Timestamp {"),
        ("host/mod.rs", "pub fn request_id(&self) -> RequestId {"),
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
        ("host/mod.rs", "pub task_order: Vec<&'static str>,"),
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
        // Bridge host assembly public surface: endpoint binding, injected
        // dependency ports, run config, signer port and sealed outcome/report
        // projection. These explicit entries freeze the I09 bridge surface
        // without relaxing any legacy Host declaration.
        ("host/bridge.rs", "pub use super::endpoint::BridgeEndpoints;"),
        ("host/bridge.rs", "pub enum BridgeEndpointsError {"),
        ("host/bridge.rs", "pub struct BridgeHostOutcome {"),
        ("host/bridge.rs", "pub report: BridgeReport,"),
        ("host/bridge.rs", "pub rendered: uniclaviger_data::contracts::RenderedOutput,"),
        ("host/bridge.rs", "pub exit_code: u8,"),
        ("host/bridge.rs", "pub trait BridgeSignerPort {"),
        ("host/bridge.rs", "pub struct UnavailableSignerPort;"),
        ("host/bridge.rs", "pub fn new() -> Self {"),
        ("host/bridge.rs", "pub struct BridgeRunConfig {"),
        ("host/bridge.rs", "pub retry_policy: HostRetryPolicy,"),
        ("host/bridge.rs", "pub iris_max_wait_ms: i64,"),
        ("host/bridge.rs", "pub iris_poll_interval: Duration,"),
        ("host/bridge.rs", "pub status_max_attempts: usize,"),
        ("host/bridge.rs", "pub status_poll_interval: Duration,"),
        ("host/bridge.rs", "pub fn immediate() -> Self {"),
        ("host/bridge.rs", "pub struct BridgeDependencies<'a> {"),
        ("host/bridge.rs", "pub clock: &'a dyn HostClock,"),
        ("host/bridge.rs", "pub sleeper: &'a dyn HostSleeper,"),
        ("host/bridge.rs", "pub endpoints: BridgeEndpoints,"),
        (
            "host/bridge.rs",
            "pub solana_transport: &'a dyn uniclaviger_tx_submit::SolanaRpcTransport,",
        ),
        (
            "host/bridge.rs",
            "pub solana_read_transport: &'a dyn uniclaviger_rpc::RpcTransport,",
        ),
        (
            "host/bridge.rs",
            "pub ethereum_transport: &'a dyn uniclaviger_evm::EvmRpcTransport,",
        ),
        (
            "host/bridge.rs",
            "pub arbitrum_transport: &'a dyn uniclaviger_evm::EvmRpcTransport,",
        ),
        (
            "host/bridge.rs",
            "pub iris_transport: &'a dyn uniclaviger_cctp::IrisHttpTransport,",
        ),
        ("host/bridge.rs", "pub store: LocalStore,"),
        ("host/bridge.rs", "pub signer: &'a mut dyn BridgeSignerPort,"),
        ("host/bridge.rs", "pub config: BridgeRunConfig,"),
        ("host/bridge.rs", "pub solana_rpc_url: String,"),
        ("host/bridge.rs", "pub command: BridgeCommand,"),
        ("host/bridge.rs", "pub step_result: BridgeStepResult,"),
        ("host/bridge.rs", "pub submitted: SubmittedState,"),
        ("host/bridge.rs", "pub transfer_status: BridgeTransferStatus,"),
        ("host/bridge.rs", "pub transfer_id: Option<BridgeTransferId>,"),
        ("host/bridge.rs", "pub route: Option<BridgeRoute>,"),
        ("host/bridge.rs", "pub mode: Option<BridgeMode>,"),
        ("host/bridge.rs", "pub amount: Option<UsdcAmount>,"),
        ("host/bridge.rs", "pub quote: Option<BridgeQuote>,"),
        ("host/bridge.rs", "pub source_tx: Option<BridgeTransactionIdentity>,"),
        ("host/bridge.rs", "pub destination_tx: Option<BridgeTransactionIdentity>,"),
        ("host/bridge.rs", "pub message_id: Option<MessageId>,"),
        ("host/bridge.rs", "pub attestation: Option<IrisAttestation>,"),
        ("host/bridge.rs", "pub confirmation_digest: Option<BridgeDigest>,"),
        ("host/bridge.rs", "pub expires_at: Option<Timestamp>,"),
        ("host/bridge.rs", "pub next_step: Option<BridgeNextStep>,"),
        ("host/bridge.rs", "pub error: Option<BridgeError>,"),
        ("host/bridge.rs", "pub warnings: Vec<String>,"),
        ("host/bridge.rs", "pub missing: Vec<(&'static str, &'static str)>,"),
        ("host/bridge.rs", "pub observed_at: Timestamp,"),
        ("host/bridge.rs", "pub fn run_bridge_command("),
        ("host/bridge.rs", "pub fn project_bridge_outcome("),
        ("host/bridge_read.rs", "pub state: SourceEvidenceState,"),
        ("host/bridge_read.rs", "pub block_number: Option<u64>,"),
        ("host/bridge_read.rs", "pub message: Option<Vec<u8>>,"),
        ("host/bridge_read.rs", "pub message_id: Option<MessageId>,"),
        ("host/bridge_read.rs", "pub verified: Option<VerifiedTransferFacts>,"),
        ("host/bridge_read.rs", "pub receipt_error: Option<BridgeError>,"),
        ("host/endpoint.rs", "pub struct BridgeEndpoints {"),
        ("host/endpoint.rs", "pub fn from_parsed("),
        (
            "host/endpoint.rs",
            "pub fn evm(&self, chain: BridgeChain) -> Result<&ResolvedEndpoint, BridgeError> {",
        ),
        ("host/endpoint.rs", "pub fn iris(&self) -> &IrisConfig {"),
        ("host/endpoint.rs", "pub fn solana_rpc_url(&self) -> &str {"),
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

    // Bridge internal helper modules share crate-internal error/report/read
    // helpers with each other inside the Host bridge assembly. Their outward
    // public declarations are still enumerated exactly above; all other Host
    // sources must keep using true private visibility.
    let bridge_internal_helper_files = [
        "host/bridge.rs",
        "host/bridge_read.rs",
        "host/bridge_write.rs",
    ];
    for helper in bridge_internal_helper_files {
        assert!(
            files.iter().any(|file| file.ends_with(helper)),
            "source scan must cover bridge helper {helper}"
        );
    }
    for file in &files {
        let text = fs::read_to_string(file).unwrap_or_else(|error| {
            panic!("read {}: {error}", file.display());
        });
        let relative = file
            .strip_prefix(&source_root)
            .expect("source under src")
            .to_string_lossy()
            .replace('\\', "/");
        if bridge_internal_helper_files.contains(&relative.as_str()) {
            continue;
        }
        assert!(
            !strip_comments(&text).contains("pub(crate)"),
            "{} must use true private visibility instead of pub(crate) helpers",
            file.display()
        );
    }
    // I20d removed the legacy v1 HostTasks/RealTaskRunner pass-through
    // entries while keeping the separated Host binding/preview/record/signer/
    // broadcast capability surface.
    let tasks_source = fs::read_to_string(source_root.join("host/tasks.rs")).unwrap();
    for forbidden in [
        "fn signer_identity(",
        "fn sign_message(",
        "fn assemble_signed_transaction(",
        "fn submit_transaction(",
        "fn resend_transaction(",
        "fn signature_status(",
        "fn freeze_target(",
        "UnsupportedOperation",
    ] {
        assert!(
            !tasks_source.contains(forbidden),
            "RealTaskRunner must not keep legacy empty/pass-through entry {forbidden}"
        );
    }
    let host_mod = fs::read_to_string(source_root.join("host/mod.rs")).unwrap();
    for forbidden in [
        "fn signer_identity(",
        "fn sign_message(",
        "fn assemble_signed_transaction(",
        "fn submit_transaction(",
        "fn resend_transaction(",
        "fn signature_status(",
    ] {
        assert!(
            !host_mod.contains(forbidden),
            "HostTasks must not keep legacy v1 pass-through entry {forbidden}"
        );
    }
    for required in [
        "fn binding_task(&mut self, input: BindingTaskInput) -> BindingTaskOutcome;",
        "fn view_binding(&mut self, input: ViewBindingInput) -> ViewBindingOutcome;",
        "fn unbind_binding(&mut self, input: UnbindBindingInput) -> UnbindBindingOutcome;",
        "fn position_execution_authority(&self) -> PositionExecutionAuthority",
        "fn position_load_preview(",
        "fn position_claim_preview(",
        "fn position_signer_identity(",
        "fn position_signer_request(",
        "fn position_sign_message(",
        "fn position_assemble_signed(",
        "fn position_record_signature(",
        "fn position_broadcast(",
        "fn position_delivery(",
    ] {
        assert!(
            host_mod.contains(required),
            "HostTasks must keep separated Host capability {required}"
        );
    }
}
