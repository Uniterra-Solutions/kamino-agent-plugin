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
        assert!(
            !source.contains("pub(crate)") && !source.contains("pub(super)"),
            "{relative} must keep internals private instead of crate-visible"
        );
        for line in strip_comments(&source).lines() {
            let trimmed = line.trim();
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
    assert!(
        files.iter().any(|file| file.ends_with("src/lib.rs")),
        "scanner must include lib.rs"
    );
    assert!(
        files.iter().any(|file| file.ends_with("src/task.rs")),
        "scanner must include task.rs"
    );
    assert!(
        files.iter().any(|file| file.ends_with("src/exchange.rs")),
        "scanner must include exchange.rs"
    );
    assert!(
        files
            .iter()
            .any(|file| file.ends_with("src/position_read.rs")),
        "scanner must include position_read.rs"
    );

    let expected: Vec<(String, String)> = [
        ("exchange.rs", "pub account: Option<ChainAccount>,"),
        ("exchange.rs", "pub accounts: Vec<ScanAccount>,"),
        ("exchange.rs", "pub batch: Option<ObservedBatch>,"),
        ("exchange.rs", "pub context_slot: Option<Slot>,"),
        ("exchange.rs", "pub context_slot: Option<Slot>,"),
        ("exchange.rs", "pub context_slot: Option<Slot>,"),
        ("exchange.rs", "pub error: Option<CheckNetworkError>,"),
        ("exchange.rs", "pub error: Option<ReadAccountError>,"),
        ("exchange.rs", "pub error: Option<ReadBatchError>,"),
        ("exchange.rs", "pub error: Option<ReadTransactionError>,"),
        ("exchange.rs", "pub error: Option<ScanAccountsError>,"),
        (
            "exchange.rs",
            "pub fn new(transport: &'a dyn RpcTransport) -> Self {",
        ),
        (
            "exchange.rs",
            "pub fn new(transport: &'a dyn RpcTransport) -> Self {",
        ),
        (
            "exchange.rs",
            "pub fn new(transport: &'a dyn RpcTransport) -> Self {",
        ),
        (
            "exchange.rs",
            "pub fn new(transport: &'a dyn RpcTransport) -> Self {",
        ),
        (
            "exchange.rs",
            "pub fn new(transport: &'a dyn RpcTransport) -> Self {",
        ),
        (
            "exchange.rs",
            "pub fn run(&self, request: &CheckNetworkRequest) -> CheckNetworkOutcome {",
        ),
        (
            "exchange.rs",
            "pub fn run(&self, request: &ReadAccountRequest) -> ReadAccountOutcome {",
        ),
        (
            "exchange.rs",
            "pub fn run(&self, request: &ReadBatchRequest) -> ReadBatchOutcome {",
        ),
        (
            "exchange.rs",
            "pub fn run(&self, request: &ReadTransactionRequest) -> ReadTransactionOutcome {",
        ),
        (
            "exchange.rs",
            "pub fn run(&self, request: &ScanAccountsRequest) -> ScanAccountsOutcome {",
        ),
        (
            "exchange.rs",
            "pub fn task_result(&self) -> PositionTaskResult<ObservedBatch> {",
        ),
        ("exchange.rs", "pub genesis_hash: Option<AccountId>,"),
        ("exchange.rs", "pub min_context_slot: Option<Slot>,"),
        ("exchange.rs", "pub min_context_slot: Slot,"),
        ("exchange.rs", "pub next_cursor: Option<String>,"),
        ("exchange.rs", "pub result_class: CheckNetworkResultClass,"),
        ("exchange.rs", "pub result_class: ReadAccountResultClass,"),
        ("exchange.rs", "pub result_class: ReadBatchResultClass,"),
        (
            "exchange.rs",
            "pub result_class: ReadTransactionResultClass,",
        ),
        ("exchange.rs", "pub result_class: ScanAccountsResultClass,"),
        ("exchange.rs", "pub stop_reason: Option<StopReason>,"),
        ("exchange.rs", "pub stop_reason: Option<StopReason>,"),
        ("exchange.rs", "pub stop_reason: Option<StopReason>,"),
        ("exchange.rs", "pub stop_reason: Option<StopReason>,"),
        ("exchange.rs", "pub stop_reason: Option<StopReason>,"),
        ("exchange.rs", "pub struct CheckNetworkOutcome {"),
        ("exchange.rs", "pub struct CheckNetworkTask<'a> {"),
        ("exchange.rs", "pub struct ReadAccountOutcome {"),
        ("exchange.rs", "pub struct ReadAccountTask<'a> {"),
        ("exchange.rs", "pub struct ReadBatchOutcome {"),
        ("exchange.rs", "pub struct ReadBatchTask<'a> {"),
        ("exchange.rs", "pub struct ReadTransactionOutcome {"),
        ("exchange.rs", "pub struct ReadTransactionTask<'a> {"),
        ("exchange.rs", "pub struct ScanAccountsOutcome {"),
        ("exchange.rs", "pub struct ScanAccountsTask<'a> {"),
        ("exchange.rs", "pub terminal: check_network_flow::State,"),
        ("exchange.rs", "pub terminal: read_account_flow::State,"),
        ("exchange.rs", "pub terminal: read_batch_flow::State,"),
        ("exchange.rs", "pub terminal: read_transaction_flow::State,"),
        ("exchange.rs", "pub terminal: scan_accounts_flow::State,"),
        ("exchange.rs", "pub transaction: Option<ReadTransaction>,"),
        ("lib.rs", "pub account_keys: Vec<String>,"),
        ("lib.rs", "pub accounts: Vec<Option<u64>>,"),
        ("lib.rs", "pub address: AccountId,"),
        ("lib.rs", "pub address: AccountId,"),
        ("lib.rs", "pub body: String,"),
        ("lib.rs", "pub body: String,"),
        ("lib.rs", "pub confirmed: bool,"),
        ("lib.rs", "pub confirmed: bool,"),
        ("lib.rs", "pub cursor: Option<String>,"),
        ("lib.rs", "pub data: Vec<u8>,"),
        ("lib.rs", "pub data_slice: Option<DataSlice>,"),
        ("lib.rs", "pub enum CheckNetworkError {"),
        ("lib.rs", "pub enum ReadAccountError {"),
        ("lib.rs", "pub enum ReadBatchError {"),
        ("lib.rs", "pub enum ReadTransactionError {"),
        ("lib.rs", "pub enum RpcTransportError {"),
        ("lib.rs", "pub enum ScanAccountsError {"),
        ("lib.rs", "pub executable: bool,"),
        ("lib.rs", "pub failed: bool,"),
        ("lib.rs", "pub filters: Vec<AccountFilter>,"),
        ("lib.rs", "pub input: PositionBatchInput,"),
        (
            "lib.rs",
            "pub instructions: Vec<ReadTransactionInstruction>,",
        ),
        ("lib.rs", "pub lamports: u64,"),
        ("lib.rs", "pub length: u64,"),
        ("lib.rs", "pub min_context_slot: Option<Slot>,"),
        ("lib.rs", "pub mod task;"),
        ("lib.rs", "pub offset: u64,"),
        ("lib.rs", "pub owner: AccountId,"),
        ("lib.rs", "pub program_id: AccountId,"),
        ("lib.rs", "pub program_id_index: u64,"),
        ("lib.rs", "pub signature: SignatureBytes,"),
        ("lib.rs", "pub slot: Option<Slot>,"),
        ("lib.rs", "pub slot: Option<Slot>,"),
        ("lib.rs", "pub status: u16,"),
        ("lib.rs", "pub struct CheckNetworkRequest {"),
        ("lib.rs", "pub struct DataSlice {"),
        ("lib.rs", "pub struct ReadAccountRequest {"),
        ("lib.rs", "pub struct ReadBatchRequest {"),
        ("lib.rs", "pub struct ReadTransaction {"),
        ("lib.rs", "pub struct ReadTransactionInstruction {"),
        ("lib.rs", "pub struct ReadTransactionRequest {"),
        ("lib.rs", "pub struct RpcHttpRequest {"),
        ("lib.rs", "pub struct RpcHttpResponse {"),
        ("lib.rs", "pub struct ScanAccount {"),
        ("lib.rs", "pub struct ScanAccountsRequest {"),
        ("lib.rs", "pub trait RpcTransport {"),
        ("lib.rs", "pub url: String,"),
        ("lib.rs", "pub url: String,"),
        ("lib.rs", "pub url: String,"),
        ("lib.rs", "pub url: String,"),
        ("lib.rs", "pub url: String,"),
        ("lib.rs", "pub url: String,"),
        ("lib.rs", "pub use exchange::{"),
        ("lib.rs", "pub use position_read::{"),
        ("lib.rs", "pub use task::{"),
        ("position_read.rs", "pub account: Option<ScanAccount>,"),
        ("position_read.rs", "pub address: AccountId,"),
        (
            "position_read.rs",
            "pub batch_accounts: Vec<PositionReadBatchEntry>,",
        ),
        ("position_read.rs", "pub context_slot: Option<Slot>,"),
        ("position_read.rs", "pub enum PositionReadError {"),
        ("position_read.rs", "pub error: Option<PositionReadError>,"),
        ("position_read.rs", "pub fn as_str(&self) -> &str {"),
        (
            "position_read.rs",
            "pub fn batch_addresses(&self) -> &[AccountId] {",
        ),
        (
            "position_read.rs",
            "pub fn endpoint(&self) -> &PositionReadEndpoint {",
        ),
        ("position_read.rs", "pub fn market(&self) -> &AccountId {"),
        (
            "position_read.rs",
            "pub fn min_context_slot(&self) -> Option<Slot> {",
        ),
        ("position_read.rs", "pub fn network(&self) -> Network {"),
        ("position_read.rs", "pub fn new("),
        (
            "position_read.rs",
            "pub fn new(transport: &'a dyn RpcTransport) -> Self {",
        ),
        (
            "position_read.rs",
            "pub fn owner(&self) -> &WalletAddress {",
        ),
        (
            "position_read.rs",
            "pub fn parse(raw: &str) -> Result<Self, PositionReadError> {",
        ),
        (
            "position_read.rs",
            "pub fn run(&self, request: &PositionReadRequest) -> PositionReadOutcome {",
        ),
        ("position_read.rs", "pub genesis_hash: Option<AccountId>,"),
        ("position_read.rs", "pub min_context_slot: Option<Slot>,"),
        (
            "position_read.rs",
            "pub result_class: PositionReadResultClass,",
        ),
        ("position_read.rs", "pub scan_pages: u32,"),
        (
            "position_read.rs",
            "pub scanned_accounts: Vec<ScanAccount>,",
        ),
        ("position_read.rs", "pub stop_reason: Option<StopReason>,"),
        ("position_read.rs", "pub struct PositionReadBatchEntry {"),
        ("position_read.rs", "pub struct PositionReadEndpoint {"),
        ("position_read.rs", "pub struct PositionReadOutcome {"),
        ("position_read.rs", "pub struct PositionReadRequest {"),
        ("position_read.rs", "pub struct PositionReadTask<'a> {"),
        (
            "position_read.rs",
            "pub terminal: position_read_flow::State,",
        ),
        ("task.rs", "pub check_network_flow {"),
        ("task.rs", "pub enum CheckNetworkResultClass {"),
        ("task.rs", "pub enum PositionReadResultClass {"),
        ("task.rs", "pub enum ReadAccountResultClass {"),
        ("task.rs", "pub enum ReadBatchResultClass {"),
        ("task.rs", "pub enum ReadTransactionResultClass {"),
        ("task.rs", "pub enum ScanAccountsResultClass {"),
        (
            "task.rs",
            "pub fn from_terminal(state: check_network_flow::State) -> Option<Self> {",
        ),
        (
            "task.rs",
            "pub fn from_terminal(state: position_read_flow::State) -> Option<Self> {",
        ),
        (
            "task.rs",
            "pub fn from_terminal(state: read_account_flow::State) -> Option<Self> {",
        ),
        (
            "task.rs",
            "pub fn from_terminal(state: read_batch_flow::State) -> Option<Self> {",
        ),
        (
            "task.rs",
            "pub fn from_terminal(state: read_transaction_flow::State) -> Option<Self> {",
        ),
        (
            "task.rs",
            "pub fn from_terminal(state: scan_accounts_flow::State) -> Option<Self> {",
        ),
        (
            "task.rs",
            "pub fn terminal_state(self) -> check_network_flow::State {",
        ),
        (
            "task.rs",
            "pub fn terminal_state(self) -> position_read_flow::State {",
        ),
        (
            "task.rs",
            "pub fn terminal_state(self) -> read_account_flow::State {",
        ),
        (
            "task.rs",
            "pub fn terminal_state(self) -> read_batch_flow::State {",
        ),
        (
            "task.rs",
            "pub fn terminal_state(self) -> read_transaction_flow::State {",
        ),
        (
            "task.rs",
            "pub fn terminal_state(self) -> scan_accounts_flow::State {",
        ),
        ("task.rs", "pub position_read_flow {"),
        ("task.rs", "pub read_account_flow {"),
        ("task.rs", "pub read_batch_flow {"),
        ("task.rs", "pub read_transaction_flow {"),
        ("task.rs", "pub scan_accounts_flow {"),
    ]
    .into_iter()
    .map(|(file, text)| (file.to_string(), text.to_string()))
    .collect();
    let mut expected = expected;
    expected.sort();

    assert_eq!(
        public_declarations(&source_root, &files),
        expected,
        "only the frozen RPC task contract may be public"
    );

    let lib = fs::read_to_string(source_root.join("lib.rs")).expect("read lib.rs");
    let public_modules: Vec<&str> = lib
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("pub mod "))
        .collect();
    assert_eq!(public_modules, vec!["pub mod task;"]);
}

#[test]
fn layer_dependencies_and_third_party_boundary_are_allowlisted() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cargo = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    let allowed = ["uniclaviger-data", "uniclaviger-kernel"];
    for line in cargo.lines().map(str::trim) {
        if !line.starts_with("uniclaviger-") {
            continue;
        }
        assert!(
            allowed
                .iter()
                .any(|allowed| line.starts_with(&format!("{allowed}.workspace"))),
            "forbidden dependency edge: {line}"
        );
    }
    for forbidden in ["ureq", "reqwest", "hyper", "rustls"] {
        assert!(
            !cargo.contains(forbidden),
            "RPC plugin must not depend on HTTP client crate {forbidden}"
        );
    }
}
