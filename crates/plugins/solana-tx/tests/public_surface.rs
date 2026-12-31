//! Dependency and source-boundary checks for the solana-tx plugin.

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
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

#[test]
fn dependency_edges_are_allowlisted_and_no_network_or_key_crates_are_used() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cargo = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    for line in cargo.lines().map(str::trim) {
        if line.starts_with("uniclaviger-") {
            let allowed = ["uniclaviger-data", "uniclaviger-kernel"];
            assert!(
                allowed
                    .iter()
                    .any(|allowed| line.starts_with(&format!("{allowed}.workspace"))),
                "forbidden dependency edge: {line}"
            );
        }
    }
    for forbidden in [
        "ureq",
        "reqwest",
        "hyper",
        "rustls",
        "openssl",
        "uniclaviger-klend",
        "uniclaviger-tx-submit",
        "uniclaviger-host",
    ] {
        assert!(
            !cargo.contains(forbidden),
            "solana-tx must not depend on {forbidden}"
        );
    }
}

#[test]
fn private_modules_hold_no_public_declarations() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for module in [
        "codec.rs",
        "compile.rs",
        "decode.rs",
        "position.rs",
        "sign.rs",
    ] {
        let source = fs::read_to_string(root.join(module)).expect("read private module");
        for line in source.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") || trimmed.starts_with('*') {
                continue;
            }
            let tokens: Vec<&str> = trimmed.split_whitespace().collect();
            assert!(
                !tokens.contains(&"pub"),
                "private module {module} must not expose raw pub declarations: {trimmed}"
            );
        }
    }
    let mut files = Vec::new();
    rust_sources(&root, &mut files);
    assert!(files.iter().any(|file| file.ends_with("src/lib.rs")));
}

/// Every externally visible declaration in `src/` is allowlisted below.
/// New v2 paths and signatures must be added deliberately here.
const ALLOWED_PUBLIC_DECLARATIONS: &[&str] = &[
    "pub account_keys: Vec<AccountId>,",
    "pub accounts: Vec<AccountId>,",
    "pub addresses: Vec<AccountId>,",
    "pub bytes: Vec<u8>,",
    "pub compile_position_flow {",
    "pub const fn as_str(self) -> &'static str {",
    "pub const fn is_too_large(self) -> bool {",
    "pub const fn write_error_code(self) -> WriteErrorCode {",
    "pub data: Vec<u8>,",
    "pub decode_message_flow {",
    "pub decode_transaction_flow {",
    "pub decoded: Option<DecodedMessage>,",
    "pub decoded: Option<DecodedTransaction>,",
    "pub enum CompilePositionInput {",
    "pub enum CompileResultClass {",
    "pub enum DecodeMessageResultClass {",
    "pub enum DecodeTransactionInput {",
    "pub enum DecodeTransactionResultClass {",
    "pub enum MessageVersion {",
    "pub enum TransactionError {",
    "pub enum VerifyFrozenInput {",
    "pub enum VerifyFrozenResultClass {",
    "pub error: Option<TransactionError>,",
    "pub error: Option<TransactionError>,",
    "pub error: Option<TransactionError>,",
    "pub error: Option<TransactionError>,",
    "pub execution: Option<PositionExecution>,",
    "pub expected_fee_payer: AccountId,",
    "pub fee_payer: AccountId,",
    "pub fee_payer: AccountId,",
    "pub fn compile(&self, input: &CompilePositionInput) -> CompilePositionOutcome {",
    "pub fn decode_message(&self, request: &DecodeRequest) -> DecodeMessageOutcome {",
    "pub fn decode_transaction(&self, input: &DecodeTransactionInput) -> DecodeTransactionOutcome {",
    "pub fn from_terminal(state: compile_position_flow::State) -> Option<Self> {",
    "pub fn from_terminal(state: decode_message_flow::State) -> Option<Self> {",
    "pub fn from_terminal(state: decode_transaction_flow::State) -> Option<Self> {",
    "pub fn from_terminal(state: verify_frozen_flow::State) -> Option<Self> {",
    "pub fn into_message_process_result(self) -> ProcessResult<UnsignedMessage> {",
    "pub fn into_message_result(self) -> Result<UnsignedMessage, TransactionError> {",
    "pub fn into_position_result(self) -> Result<PositionExecution, TransactionError> {",
    "pub fn into_result(self) -> Result<DecodedMessage, TransactionError> {",
    "pub fn into_result(self) -> Result<DecodedTransaction, TransactionError> {",
    "pub fn into_result(self) -> Result<SignedTransaction, TransactionError> {",
    "pub fn new() -> Self {",
    "pub fn new() -> Self {",
    "pub fn new() -> Self {",
    "pub fn new() -> Self {",
    "pub fn terminal_state(self) -> compile_position_flow::State {",
    "pub fn terminal_state(self) -> decode_message_flow::State {",
    "pub fn terminal_state(self) -> decode_transaction_flow::State {",
    "pub fn terminal_state(self) -> verify_frozen_flow::State {",
    "pub fn verify(&self, input: &VerifyFrozenInput) -> VerifyFrozenOutcome {",
    "pub instructions: Vec<DecodedInstruction>,",
    "pub key: AccountId,",
    "pub loaded_readonly: Vec<AccountId>,",
    "pub loaded_writable: Vec<AccountId>,",
    "pub lookup_tables: Vec<DecodedLookupTable>,",
    "pub lookup_tables: Vec<LookupTable>,",
    "pub lookup_tables: Vec<LookupTable>,",
    "pub message: DecodedMessage,",
    "pub message: Option<UnsignedMessage>,",
    "pub message_digest: MessageDigest,",
    "pub message_digest: Option<MessageDigest>,",
    "pub mod task;",
    "pub num_readonly_signed_accounts: u8,",
    "pub num_readonly_unsigned_accounts: u8,",
    "pub num_required_signatures: u8,",
    "pub plan: TransactionPlan,",
    "pub program_id: AccountId,",
    "pub readonly_indexes: Vec<u8>,",
    "pub recent_blockhash: String,",
    "pub recent_blockhash: String,",
    "pub required_signers: Vec<AccountId>,",
    "pub result_class: CompileResultClass,",
    "pub result_class: DecodeMessageResultClass,",
    "pub result_class: DecodeTransactionResultClass,",
    "pub result_class: VerifyFrozenResultClass,",
    "pub signature: SignatureBytes,",
    "pub signatures: Vec<SignatureBytes>,",
    "pub signed_transaction: Option<SignedTransaction>,",
    "pub signer_public_key: SignerPublicKey,",
    "pub struct AssembleRequest {",
    "pub struct CompilePositionOutcome {",
    "pub struct CompilePositionTask;",
    "pub struct CompileRequest {",
    "pub struct DecodeMessageOutcome {",
    "pub struct DecodeMessageTask;",
    "pub struct DecodeRequest {",
    "pub struct DecodeTransactionOutcome {",
    "pub struct DecodeTransactionTask;",
    "pub struct DecodedInstruction {",
    "pub struct DecodedLookupTable {",
    "pub struct DecodedMessage {",
    "pub struct DecodedTransaction {",
    "pub struct LookupTable {",
    "pub struct VerifyFrozenOutcome {",
    "pub struct VerifyFrozenTask;",
    "pub table: AccountId,",
    "pub terminal: compile_position_flow::State,",
    "pub terminal: decode_message_flow::State,",
    "pub terminal: decode_transaction_flow::State,",
    "pub terminal: verify_frozen_flow::State,",
    "pub unsigned_message: UnsignedMessage,",
    "pub use task::{",
    "pub verify_frozen_flow {",
    "pub version: MessageVersion,",
    "pub writable_indexes: Vec<u8>,",
];

#[test]
fn public_surface_declarations_and_v2_exports_are_allowlisted() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = root.join("src");
    let mut files = Vec::new();
    rust_sources(&src, &mut files);
    let mut actual = Vec::new();
    for path in &files {
        let text = fs::read_to_string(path).expect("read source file");
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            if trimmed.starts_with("pub ") {
                actual.push(trimmed.to_string());
            }
        }
    }
    actual.sort();
    let mut expected: Vec<String> = ALLOWED_PUBLIC_DECLARATIONS
        .iter()
        .map(|declaration| declaration.to_string())
        .collect();
    expected.sort();
    assert_eq!(
        actual, expected,
        "public declarations must exactly match the frozen allowlist"
    );

    let lib = fs::read_to_string(root.join("src/lib.rs")).expect("read lib.rs");
    let public_modules: Vec<&str> = lib
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("pub mod "))
        .collect();
    assert_eq!(public_modules, vec!["pub mod task;"]);

    let start = lib.find("pub use task::{").expect("task re-export block");
    let end = lib[start..].find("};").expect("task re-export terminator") + start;
    let block = &lib[start + "pub use task::{".len()..end];
    let mut exports: Vec<String> = block
        .replace('\n', " ")
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect();
    exports.sort();
    let mut expected_exports: Vec<String> = EXPECTED_TASK_EXPORTS
        .iter()
        .map(|name| name.to_string())
        .collect();
    expected_exports.sort();
    assert_eq!(
        exports, expected_exports,
        "crate-root re-exports must match the declared task surface"
    );

    // Negative compile_fail docs retain every private path including the new
    // v2 position module helper.
    for compile_fail in [
        "use uniclaviger_solana_tx::compile::compile_message;",
        "use uniclaviger_solana_tx::decode::decode_transaction;",
        "use uniclaviger_solana_tx::codec::encode_message;",
        "use uniclaviger_solana_tx::sign::verify_signature;",
        "use uniclaviger_solana_tx::task::CompilePositionTask;",
        "use uniclaviger_solana_tx::task::VerifyFrozenTask;",
        "use uniclaviger_solana_tx::position::compile_position_plan;",
        "use uniclaviger_solana_tx::{TransactionAssembler, TransactionDecoder};",
    ] {
        assert!(
            lib.contains(compile_fail),
            "compile_fail negative example missing: {compile_fail}"
        );
    }
    assert!(lib.contains("```compile_fail"));

    // Bridge instructions and programs must never enter the KLend-only
    // compile allowlist or its source modules.
    for bridge_program in [
        "CCTPV2vPZJS2u2BBsUoscuikbYjnpFmbFsvVuJdgUMQe",
        "CCTPV2Sm4AdWt5296sk4P66VBZ7bEhcARwFaaS9YPbeC",
    ] {
        for path in &files {
            let text = fs::read_to_string(path).expect("read source file");
            assert!(
                !text.contains(bridge_program),
                "bridge program leaked into solana-tx source {}",
                path.display()
            );
        }
    }
}

const EXPECTED_TASK_EXPORTS: &[&str] = &[
    "AssembleRequest",
    "CompilePositionInput",
    "CompilePositionOutcome",
    "CompilePositionTask",
    "CompileRequest",
    "CompileResultClass",
    "DecodeMessageOutcome",
    "DecodeMessageResultClass",
    "DecodeMessageTask",
    "DecodeRequest",
    "DecodeTransactionInput",
    "DecodeTransactionOutcome",
    "DecodeTransactionResultClass",
    "DecodeTransactionTask",
    "DecodedInstruction",
    "DecodedLookupTable",
    "DecodedMessage",
    "DecodedTransaction",
    "LookupTable",
    "MessageVersion",
    "TransactionError",
    "VerifyFrozenInput",
    "VerifyFrozenOutcome",
    "VerifyFrozenResultClass",
    "VerifyFrozenTask",
    "compile_position_flow",
    "decode_message_flow",
    "decode_transaction_flow",
    "verify_frozen_flow",
];
