//! Dependency-free allowlist test for this crate's frozen public surface.

use std::fs;
use std::path::{Path, PathBuf};

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
        .map(|entry| entry.expect("read directory entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// Remove line/block comments while preserving code and string/char literals.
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
    rust_sources(&source_root, &mut files);
    assert!(
        files.iter().any(|file| file.ends_with("src/lib.rs")),
        "scanner must include lib.rs"
    );
    assert!(
        files.iter().any(|file| file.ends_with("src/task.rs")),
        "scanner must include task.rs"
    );
    assert!(
        files.iter().any(|file| file.ends_with("src/rpc.rs")),
        "scanner must include rpc.rs"
    );

    let expected: Vec<(String, String)> = [
        ("collateral.rs", "pub ata_rent: Option<RentEstimate>,"),
        ("collateral.rs", "pub context: CollateralPlanContext,"),
        ("collateral.rs", "pub context: CollateralPlanContext,"),
        ("collateral.rs", "pub current_timestamp: Option<u64>,"),
        ("collateral.rs", "pub error: Option<String>,"),
        (
            "collateral.rs",
            "pub fn classify(failure: &SimulationFailure) -> WriteErrorCode {",
        ),
        ("collateral.rs", "pub fn discover_obligations("),
        (
            "collateral.rs",
            "pub fn new(source: &'a mut dyn KlendAccountSource) -> Self {",
        ),
        ("collateral.rs", "pub fn plan_deposit("),
        ("collateral.rs", "pub fn plan_withdraw("),
        ("collateral.rs", "pub fn read_obligation_target("),
        ("collateral.rs", "pub fn read_reserve_target("),
        ("collateral.rs", "pub intent: WriteIntent,"),
        ("collateral.rs", "pub intent: WriteIntent,"),
        ("collateral.rs", "pub logs: Vec<String>,"),
        (
            "collateral.rs",
            "pub lookup_table_accounts: Vec<AccountId>,",
        ),
        (
            "collateral.rs",
            "pub lookup_table_addresses: Vec<AccountId>,",
        ),
        ("collateral.rs", "pub market: AccountId,"),
        ("collateral.rs", "pub market: AccountId,"),
        ("collateral.rs", "pub market: AccountId,"),
        ("collateral.rs", "pub obligation: AccountId,"),
        (
            "collateral.rs",
            "pub obligation_rent: Option<RentEstimate>,",
        ),
        ("collateral.rs", "pub operation: WriteOperation,"),
        ("collateral.rs", "pub program_id: AccountId,"),
        ("collateral.rs", "pub program_id: AccountId,"),
        ("collateral.rs", "pub program_id: AccountId,"),
        ("collateral.rs", "pub program_id: AccountId,"),
        (
            "collateral.rs",
            "pub requested_obligation: Option<AccountId>,",
        ),
        ("collateral.rs", "pub reserve: AccountId,"),
        ("collateral.rs", "pub struct CollateralPlanContext {"),
        ("collateral.rs", "pub struct DepositPlanRequest {"),
        ("collateral.rs", "pub struct KlendCollateralTask<'a> {"),
        ("collateral.rs", "pub struct KlendSimulationClassifier;"),
        ("collateral.rs", "pub struct ObligationDiscoveryRequest {"),
        ("collateral.rs", "pub struct ObligationTargetRequest {"),
        ("collateral.rs", "pub struct ReserveTargetRequest {"),
        ("collateral.rs", "pub struct SimulationFailure {"),
        ("collateral.rs", "pub struct WithdrawPlanRequest {"),
        (
            "collateral.rs",
            "pub user_metadata_rent: Option<RentEstimate>,",
        ),
        ("collateral.rs", "pub wallet: WalletAddress,"),
        ("collateral.rs", "pub wallet: WalletAddress,"),
        ("collateral.rs", "pub wallet_sol_balance: Option<u64>,"),
        ("lib.rs", "pub mod task;"),
        ("lib.rs", "pub use collateral::{"),
        ("lib.rs", "pub use read::KlendTask;"),
        (
            "lib.rs",
            "pub use rpc::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};",
        ),
        (
            "lib.rs",
            "pub use task::{KlendResultClass, KlendTaskOutcome, klend_read_flow};",
        ),
        (
            "read.rs",
            "pub fn new(source: &'a mut dyn KlendAccountSource) -> Self {",
        ),
        (
            "read.rs",
            "pub fn run(&mut self, request: &KlendReadRequest) -> KlendTaskOutcome {",
        ),
        ("read.rs", "pub struct KlendTask<'a> {"),
        ("rpc.rs", "pub cursor: Option<String>,"),
        ("rpc.rs", "pub enum AccountResponse {"),
        ("rpc.rs", "pub enum ScanPage {"),
        ("rpc.rs", "pub filters: Vec<AccountFilter>,"),
        ("rpc.rs", "pub program_id: AccountId,"),
        ("rpc.rs", "pub struct AccountScanQuery {"),
        ("rpc.rs", "pub trait KlendAccountSource {"),
        ("task.rs", "pub enum KlendResultClass {"),
        ("task.rs", "pub evidence: ExternalEvidence,"),
        (
            "task.rs",
            "pub fn from_terminal(state: klend_read_flow::State) -> Option<Self> {",
        ),
        (
            "task.rs",
            "pub fn new(terminal: klend_read_flow::State, evidence: ExternalEvidence) -> Self {",
        ),
        (
            "task.rs",
            "pub fn terminal_state(self) -> klend_read_flow::State {",
        ),
        ("task.rs", "pub klend_read_flow {"),
        ("task.rs", "pub result_class: KlendResultClass,"),
        ("task.rs", "pub struct KlendTaskOutcome {"),
        ("task.rs", "pub terminal: klend_read_flow::State,"),
    ]
    .into_iter()
    .map(|(file, text)| (file.to_string(), text.to_string()))
    .collect();
    let mut expected = expected;
    expected.sort();

    assert_eq!(
        public_declarations(&source_root, &files),
        expected,
        "only the frozen task-machine contract may be public"
    );
}

#[test]
fn layer_dependencies_are_allowlisted() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cargo = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    let allowed = ["kamino-agent-data", "kamino-agent-kernel"];
    for line in cargo.lines().map(str::trim) {
        if !line.starts_with("kamino-agent-") {
            continue;
        }
        assert!(
            allowed
                .iter()
                .any(|allowed| line.starts_with(&format!("{allowed}.workspace"))),
            "forbidden dependency edge: {line}"
        );
    }
}
