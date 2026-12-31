//! Dependency-free allowlist test for this crate's frozen public surface.
//!
//! Only the task handles, task state machines and declared input/answer types
//! may be public; protocol constants, quote arithmetic, message decoding and
//! Iris parsing stay crate-private, and no transaction building, signing,
//! private-key handling, direct network or direct clock access is allowed.

use std::fs;
use std::path::{Path, PathBuf};

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
        .map(|entry| entry.expect("directory entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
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
        for line in source.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            if trimmed.split_whitespace().any(|token| token == "pub") {
                declarations.push((format!("src/{relative}"), trimmed.to_string()));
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
    let relative: Vec<String> = files
        .iter()
        .map(|file| {
            file.strip_prefix(&source_root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    assert_eq!(
        relative,
        vec![
            "constants.rs",
            "iris.rs",
            "lib.rs",
            "message.rs",
            "quote.rs",
            "task.rs"
        ],
        "only the frozen CCTP plugin source files exist"
    );
    for file in ["constants.rs", "iris.rs", "message.rs", "quote.rs"] {
        let source = fs::read_to_string(source_root.join(file)).unwrap();
        for line in source.lines() {
            let trimmed = line.trim();
            assert!(
                !trimmed.split_whitespace().any(|token| token == "pub"),
                "{file} must keep its internals crate-private: {trimmed}"
            );
        }
    }

    let expected: Vec<(String, String)> = [
        ("src/lib.rs", "pub mod task;"),
        ("src/lib.rs", "pub use task::{"),
        ("src/task.rs", "pub accepted: bool,"),
        ("src/task.rs", "pub actual_finality_threshold_executed: u32,"),
        ("src/task.rs", "pub actual_finality_threshold_executed: u32,"),
        ("src/task.rs", "pub actual_mode: BridgeMode,"),
        ("src/task.rs", "pub actual_mode: BridgeMode,"),
        ("src/task.rs", "pub allowance: Option<CctpUsdcAllowance>,"),
        ("src/task.rs", "pub amount: UsdcAmount,"),
        ("src/task.rs", "pub amount: UsdcAmount,"),
        ("src/task.rs", "pub amount: UsdcAmount,"),
        ("src/task.rs", "pub amount: UsdcAmount,"),
        ("src/task.rs", "pub amount: UsdcAmount,"),
        ("src/task.rs", "pub amount: UsdcAmount,"),
        ("src/task.rs", "pub asset: NativeUsdcAsset,"),
        ("src/task.rs", "pub asset: NativeUsdcAsset,"),
        ("src/task.rs", "pub asset: NativeUsdcAsset,"),
        ("src/task.rs", "pub attestation: &'a [u8],"),
        ("src/task.rs", "pub attestation: Option<IrisAttestation>,"),
        ("src/task.rs", "pub base_url: String,"),
        ("src/task.rs", "pub bind_message_flow {"),
        ("src/task.rs", "pub body: String,"),
        ("src/task.rs", "pub category: IrisFailureCategory,"),
        ("src/task.rs", "pub cctp_quote_flow {"),
        ("src/task.rs", "pub const IRIS_ACCEPT_HEADER: &str = \"application/json\";"),
        ("src/task.rs", "pub const IRIS_USER_AGENT: &str = concat!(\"uniclaviger/\", env!(\"CARGO_PKG_VERSION\"));"),
        ("src/task.rs", "pub const fn as_str(self) -> &'static str {"),
        ("src/task.rs", "pub const fn as_str(self) -> &'static str {"),
        ("src/task.rs", "pub const fn base_units(self) -> u64 {"),
        ("src/task.rs", "pub const fn from_base_units(units: u64) -> Self {"),
        ("src/task.rs", "pub content_type: Option<String>,"),
        ("src/task.rs", "pub destination_domain: CctpDomain,"),
        ("src/task.rs", "pub diagnostic: Option<IrisDiagnostic>,"),
        ("src/task.rs", "pub diagnostic: Option<IrisDiagnostic>,"),
        ("src/task.rs", "pub diagnostic: Option<IrisDiagnostic>,"),
        ("src/task.rs", "pub enum BindMessageInput<'a> {"),
        ("src/task.rs", "pub enum BindMessageResultClass {"),
        ("src/task.rs", "pub enum CctpErrorCode {"),
        ("src/task.rs", "pub enum IrisAttestationResultClass {"),
        ("src/task.rs", "pub enum IrisFailureCategory {"),
        ("src/task.rs", "pub enum IrisTransportError {"),
        ("src/task.rs", "pub enum ResolveEndpointOutcome {"),
        ("src/task.rs", "pub error_code: Option<CctpErrorCode>,"),
        ("src/task.rs", "pub error_code: Option<CctpErrorCode>,"),
        ("src/task.rs", "pub error_code: Option<CctpErrorCode>,"),
        ("src/task.rs", "pub error_code: Option<CctpErrorCode>,"),
        ("src/task.rs", "pub error_code: Option<CctpErrorCode>,"),
        ("src/task.rs", "pub error_code: Option<CctpErrorCode>,"),
        ("src/task.rs", "pub expected_message_id: MessageId,"),
        ("src/task.rs", "pub expected_message_id: Option<MessageId>,"),
        ("src/task.rs", "pub expected_message_id: Option<MessageId>,"),
        ("src/task.rs", "pub expected_payer: Option<uniclaviger_data::bridge::ChainAccountAddress>,"),
        ("src/task.rs", "pub expiration_block: u64,"),
        ("src/task.rs", "pub expiration_block: u64,"),
        ("src/task.rs", "pub extra_fee_charged: bool,"),
        ("src/task.rs", "pub fast_fee_bps: CctpFeeBps,"),
        ("src/task.rs", "pub fee_bps: Fact<CctpFeeBps>,"),
        ("src/task.rs", "pub fee_bps: Option<CctpFeeBps>,"),
        ("src/task.rs", "pub fee_executed: UsdcFee,"),
        ("src/task.rs", "pub fee_executed: UsdcFee,"),
        ("src/task.rs", "pub fee_executed: UsdcFee,"),
        ("src/task.rs", "pub fee_executed: UsdcFee,"),
        ("src/task.rs", "pub fn as_str(&self) -> &str {"),
        ("src/task.rs", "pub fn base_url(&self) -> &str {"),
        ("src/task.rs", "pub fn bridge_diagnostics(&self) -> Option<BridgeSimulationDiagnostics> {"),
        ("src/task.rs", "pub fn from_terminal(state: bind_message_flow::State) -> Option<Self> {"),
        ("src/task.rs", "pub fn get(url: impl Into<String>) -> Self {"),
        ("src/task.rs", "pub fn header(&self, name: &str) -> Option<&str> {"),
        ("src/task.rs", "pub fn mode_result(&self, input: &CctpModeInput) -> CctpModeOutcome {"),
        ("src/task.rs", "pub fn native_usdc(&self, chain: BridgeChain) -> NativeUsdcAsset {"),
        ("src/task.rs", "pub fn new() -> Self {"),
        ("src/task.rs", "pub fn new() -> Self {"),
        ("src/task.rs", "pub fn new() -> Self {"),
        ("src/task.rs", "pub fn new() -> Self {"),
        ("src/task.rs", "pub fn new() -> Self {"),
        ("src/task.rs", "pub fn new(status: u16, body: impl Into<String>) -> Self {"),
        ("src/task.rs", "pub fn new(transport: &'a dyn IrisHttpTransport, config: IrisConfig) -> Self {"),
        ("src/task.rs", "pub fn new(transport: &'a dyn IrisHttpTransport, config: IrisConfig) -> Self {"),
        ("src/task.rs", "pub fn new(transport: &'a dyn IrisHttpTransport, config: IrisConfig) -> Self {"),
        ("src/task.rs", "pub fn parse(text: &str) -> Result<Self, SafeError> {"),
        ("src/task.rs", "pub fn parse_decimal(text: &str) -> Result<Self, SafeError> {"),
        ("src/task.rs", "pub fn quote(&self, input: &CctpQuoteInput) -> CctpQuoteOutcome {"),
        ("src/task.rs", "pub fn run("),
        ("src/task.rs", "pub fn run(&self) -> IrisAllowanceOutcome {"),
        ("src/task.rs", "pub fn run(&self, input: BindMessageInput<'_>) -> BindMessageOutcome {"),
        ("src/task.rs", "pub fn run(&self, input: ResolveEndpointInput) -> ResolveEndpointOutcome {"),
        ("src/task.rs", "pub fn run(&self, input: VerifyProofInput<'_>) -> ProofOutcome {"),
        ("src/task.rs", "pub fn run(&self, route: BridgeRoute) -> IrisFeeOutcome {"),
        ("src/task.rs", "pub fn terminal_state(&self) -> resolve_endpoint_flow::State {"),
        ("src/task.rs", "pub fn terminal_state(self) -> bind_message_flow::State {"),
        ("src/task.rs", "pub fn with_content_type(mut self, content_type: impl Into<String>) -> Self {"),
        ("src/task.rs", "pub fn with_retry_after(mut self, seconds: u64) -> Self {"),
        ("src/task.rs", "pub headers: Vec<(String, String)>,"),
        ("src/task.rs", "pub http_status: Option<u16>,"),
        ("src/task.rs", "pub max_fee: UsdcFee,"),
        ("src/task.rs", "pub max_fee: UsdcFee,"),
        ("src/task.rs", "pub message: Option<DecodedBurnMessage>,"),
        ("src/task.rs", "pub message: Option<String>,"),
        ("src/task.rs", "pub message_id: MessageId,"),
        ("src/task.rs", "pub message_id: MessageId,"),
        ("src/task.rs", "pub message_id: MessageId,"),
        ("src/task.rs", "pub message_id: Option<MessageId>,"),
        ("src/task.rs", "pub min_received: UsdcAmount,"),
        ("src/task.rs", "pub mint_recipient: [u8; 32],"),
        ("src/task.rs", "pub mint_recipient: [u8; 32],"),
        ("src/task.rs", "pub mismatch_code: Option<CctpErrorCode>,"),
        ("src/task.rs", "pub mode_mismatch: bool,"),
        ("src/task.rs", "pub mode_result: CctpModeResult,"),
        ("src/task.rs", "pub mode_result: Option<CctpModeResult>,"),
        ("src/task.rs", "pub must_report_both_modes: bool,"),
        ("src/task.rs", "pub next_action: Option<String>,"),
        ("src/task.rs", "pub no_reburn: bool,"),
        ("src/task.rs", "pub observed: Option<ObservedMessage>,"),
        ("src/task.rs", "pub payer: uniclaviger_data::bridge::ChainAccountAddress,"),
        ("src/task.rs", "pub payer: uniclaviger_data::bridge::ChainAccountAddress,"),
        ("src/task.rs", "pub preserve_progress: bool,"),
        ("src/task.rs", "pub proof: Option<Vec<u8>>,"),
        ("src/task.rs", "pub protocol_fee: Fact<UsdcFee>,"),
        ("src/task.rs", "pub protocol_fee: UsdcFee,"),
        ("src/task.rs", "pub protocol_fee: UsdcFee,"),
        ("src/task.rs", "pub protocol_fee_base_units: Option<u64>,"),
        ("src/task.rs", "pub raw_message: &'a [u8],"),
        ("src/task.rs", "pub raw_message: Option<Vec<u8>>,"),
        ("src/task.rs", "pub re_burn_allowed: bool,"),
        ("src/task.rs", "pub read_attestation_flow {"),
        ("src/task.rs", "pub read_fast_allowance_flow {"),
        ("src/task.rs", "pub read_fees_flow {"),
        ("src/task.rs", "pub reason: Option<String>,"),
        ("src/task.rs", "pub reason: Option<UnknownReason>,"),
        ("src/task.rs", "pub reason: Option<UnknownReason>,"),
        ("src/task.rs", "pub reason: Option<UnknownReason>,"),
        ("src/task.rs", "pub reattest_allowed: bool,"),
        ("src/task.rs", "pub recipient: uniclaviger_data::bridge::BridgeRecipient,"),
        ("src/task.rs", "pub recipient: uniclaviger_data::bridge::BridgeRecipient,"),
        ("src/task.rs", "pub requested_finality_threshold: u32,"),
        ("src/task.rs", "pub requested_finality_threshold: u32,"),
        ("src/task.rs", "pub requested_mode: BridgeMode,"),
        ("src/task.rs", "pub requested_mode: BridgeMode,"),
        ("src/task.rs", "pub requested_mode: BridgeMode,"),
        ("src/task.rs", "pub requested_mode: BridgeMode,"),
        ("src/task.rs", "pub resolve_endpoint_flow {"),
        ("src/task.rs", "pub result_class: BindMessageResultClass,"),
        ("src/task.rs", "pub result_class: IrisAttestationResultClass,"),
        ("src/task.rs", "pub retry_after_seconds: Option<u64>,"),
        ("src/task.rs", "pub retry_after_seconds: Option<u64>,"),
        ("src/task.rs", "pub retry_after_seconds: Option<u64>,"),
        ("src/task.rs", "pub retry_after_seconds: Option<u64>,"),
        ("src/task.rs", "pub route: BridgeRoute,"),
        ("src/task.rs", "pub route: BridgeRoute,"),
        ("src/task.rs", "pub schedule: Option<IrisFeeSchedule>,"),
        ("src/task.rs", "pub source_domain: CctpDomain,"),
        ("src/task.rs", "pub source_domain: CctpDomain,"),
        ("src/task.rs", "pub standard_fee_bps: CctpFeeBps,"),
        ("src/task.rs", "pub status: u16,"),
        ("src/task.rs", "pub struct BindMessageOutcome {"),
        ("src/task.rs", "pub struct BindMessageTask;"),
        ("src/task.rs", "pub struct BurnMessageExpectation {"),
        ("src/task.rs", "pub struct CctpFeeBps(String, u64);"),
        ("src/task.rs", "pub struct CctpModeInput {"),
        ("src/task.rs", "pub struct CctpModeOutcome {"),
        ("src/task.rs", "pub struct CctpModeResult {"),
        ("src/task.rs", "pub struct CctpProtocolTask;"),
        ("src/task.rs", "pub struct CctpQuoteInput {"),
        ("src/task.rs", "pub struct CctpQuoteOutcome {"),
        ("src/task.rs", "pub struct CctpQuoteTask;"),
        ("src/task.rs", "pub struct CctpUsdcAllowance(u64);"),
        ("src/task.rs", "pub struct DecodedBurnMessage {"),
        ("src/task.rs", "pub struct IrisAllowanceOutcome {"),
        ("src/task.rs", "pub struct IrisAttestationOutcome {"),
        ("src/task.rs", "pub struct IrisAttestationRequest {"),
        ("src/task.rs", "pub struct IrisConfig {"),
        ("src/task.rs", "pub struct IrisDiagnostic {"),
        ("src/task.rs", "pub struct IrisFeeOutcome {"),
        ("src/task.rs", "pub struct IrisFeeSchedule {"),
        ("src/task.rs", "pub struct IrisHttpRequest {"),
        ("src/task.rs", "pub struct IrisHttpResponse {"),
        ("src/task.rs", "pub struct ObservedMessage {"),
        ("src/task.rs", "pub struct ProofOutcome {"),
        ("src/task.rs", "pub struct ReadAttestationTask<'a> {"),
        ("src/task.rs", "pub struct ReadFastAllowanceTask<'a> {"),
        ("src/task.rs", "pub struct ReadFeesTask<'a> {"),
        ("src/task.rs", "pub struct ResolveEndpointInput {"),
        ("src/task.rs", "pub struct ResolveEndpointTask;"),
        ("src/task.rs", "pub struct VerifyProofInput<'a> {"),
        ("src/task.rs", "pub struct VerifyProofTask;"),
        ("src/task.rs", "pub terminal: bind_message_flow::State,"),
        ("src/task.rs", "pub terminal: cctp_quote_flow::State,"),
        ("src/task.rs", "pub terminal: read_attestation_flow::State,"),
        ("src/task.rs", "pub terminal: read_fast_allowance_flow::State,"),
        ("src/task.rs", "pub terminal: read_fees_flow::State,"),
        ("src/task.rs", "pub terminal: verify_proof_flow::State,"),
        ("src/task.rs", "pub trait IrisHttpTransport {"),
        ("src/task.rs", "pub transaction_hash: String,"),
        ("src/task.rs", "pub url: String,"),
        ("src/task.rs", "pub verify_proof_flow {"),
    ]
    .into_iter()
    .map(|(file, text)| (file.to_string(), text.to_string()))
    .collect();
    let mut expected = expected;
    expected.sort();
    assert_eq!(
        public_declarations(&source_root, &files),
        expected,
        "only the task handles, machines and declared types may be public"
    );

    let lib = fs::read_to_string(source_root.join("lib.rs")).expect("read lib.rs");
    assert!(lib.contains("mod constants;"));
    assert!(lib.contains("mod iris;"));
    assert!(lib.contains("mod message;"));
    assert!(lib.contains("mod quote;"));
    assert!(lib.contains("pub mod task;"));
    assert!(!lib.contains("pub mod constants;"));
    assert!(!lib.contains("pub mod iris;"));
    assert!(!lib.contains("pub mod message;"));
    assert!(!lib.contains("pub mod quote;"));
    for forbidden in [
        "ureq",
        "reqwest",
        "hyper",
        "tokio",
        "openssl",
        "uniclaviger_evm",
        "uniclaviger_solana_cctp",
        "uniclaviger_klend",
        "uniclaviger_portfolio",
        "uniclaviger_rpc",
        "uniclaviger_tx_submit",
        "uniclaviger_store",
        "uniclaviger_terminal",
        "uniclaviger_signer_client",
        "uniclaviger_openssl_signer",
        "uniclaviger_host",
    ] {
        assert!(
            !lib.contains(forbidden),
            "lib.rs names forbidden token {forbidden}"
        );
    }

    let export_block = lib
        .split_once("pub use task::{")
        .expect("crate root re-exports task items")
        .1
        .split_once("};")
        .expect("closed task re-export block")
        .0;
    let mut exports: Vec<&str> = export_block
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    exports.sort_unstable();
    assert_eq!(
        exports,
        vec![
            "BindMessageInput",
            "BindMessageOutcome",
            "BindMessageResultClass",
            "BindMessageTask",
            "BurnMessageExpectation",
            "CctpErrorCode",
            "CctpFeeBps",
            "CctpModeInput",
            "CctpModeOutcome",
            "CctpModeResult",
            "CctpProtocolTask",
            "CctpQuoteInput",
            "CctpQuoteOutcome",
            "CctpQuoteTask",
            "CctpUsdcAllowance",
            "DecodedBurnMessage",
            "IRIS_ACCEPT_HEADER",
            "IRIS_USER_AGENT",
            "IrisAllowanceOutcome",
            "IrisAttestationOutcome",
            "IrisAttestationRequest",
            "IrisAttestationResultClass",
            "IrisConfig",
            "IrisDiagnostic",
            "IrisFailureCategory",
            "IrisFeeOutcome",
            "IrisFeeSchedule",
            "IrisHttpRequest",
            "IrisHttpResponse",
            "IrisHttpTransport",
            "IrisTransportError",
            "ObservedMessage",
            "ProofOutcome",
            "ReadAttestationTask",
            "ReadFastAllowanceTask",
            "ReadFeesTask",
            "ResolveEndpointInput",
            "ResolveEndpointOutcome",
            "ResolveEndpointTask",
            "VerifyProofInput",
            "VerifyProofTask",
            "bind_message_flow",
            "cctp_quote_flow",
            "read_attestation_flow",
            "read_fast_allowance_flow",
            "read_fees_flow",
            "resolve_endpoint_flow",
            "verify_proof_flow",
        ]
    );
}

#[test]
fn source_has_no_direct_network_clock_signing_key_or_plugin_dependency() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source_root = manifest_dir.join("src");
    let mut files = Vec::new();
    collect_rs(&source_root, &mut files);
    for file in files {
        let relative = file.file_name().unwrap().to_string_lossy();
        let source = fs::read_to_string(&file).unwrap();
        for forbidden in [
            "ureq",
            "reqwest",
            "openssl",
            "std::fs",
            "std::net",
            "std::process",
            "std::time",
            "SystemTime",
            "Instant::now",
            "UNIX_EPOCH",
            "TcpStream",
            "UdpSocket",
            "tokio",
            "thread_rng",
            "rand::",
            "uniclaviger_evm",
            "uniclaviger_solana_cctp",
            "uniclaviger_klend",
            "uniclaviger_portfolio",
            "uniclaviger_rpc",
            "uniclaviger_tx_submit",
            "uniclaviger_store",
            "uniclaviger_terminal",
            "uniclaviger_host",
            "sendTransaction",
            "SignMessage",
            "private_key",
            "secret_key",
            "passphrase",
            "mnemonic",
            "sleep(",
            "retry(",
            "std::thread::sleep",
        ] {
            assert!(
                !source.contains(forbidden),
                "{relative} must not contain forbidden token {forbidden:?}"
            );
        }
    }

    let cargo = fs::read_to_string(manifest_dir.join("Cargo.toml")).expect("read Cargo.toml");
    for forbidden in [
        "ureq",
        "reqwest",
        "openssl",
        "sha3",
        "uniclaviger-evm",
        "uniclaviger-solana-cctp",
        "uniclaviger-klend",
        "uniclaviger-portfolio",
        "uniclaviger-rpc",
        "uniclaviger-tx-submit",
        "uniclaviger-store",
        "uniclaviger-terminal",
        "uniclaviger-host",
        "uniclaviger-signer-client",
        "uniclaviger-openssl-signer",
    ] {
        assert!(
            !cargo.contains(forbidden),
            "manifest names forbidden dependency {forbidden}"
        );
    }
    for required in [
        "uniclaviger-data.workspace = true",
        "uniclaviger-kernel.workspace = true",
        "uniclaviger-component-task-contract.workspace = true",
    ] {
        assert!(cargo.contains(required), "manifest missing {required}");
    }
}

#[test]
fn layer_dependencies_are_allowlisted() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cargo = fs::read_to_string(manifest_dir.join("Cargo.toml")).expect("read Cargo.toml");
    let allowed_uniclaviger = [
        "uniclaviger-data",
        "uniclaviger-kernel",
        "uniclaviger-component-task-contract",
    ];
    for line in cargo.lines().map(str::trim) {
        if !line.starts_with("uniclaviger-") {
            continue;
        }
        assert!(
            allowed_uniclaviger
                .iter()
                .any(|allowed| line.starts_with(&format!("{allowed}.workspace"))),
            "forbidden dependency edge: {line}"
        );
    }
    // The plugin exposes no transaction building or signing symbols.
    let lib = fs::read_to_string(manifest_dir.join("src/lib.rs")).unwrap();
    for forbidden in [
        "build_transaction",
        "sign_transaction",
        "broadcast_transaction",
        "send_transaction",
    ] {
        assert!(!lib.contains(forbidden), "lib.rs names {forbidden}");
    }
}
