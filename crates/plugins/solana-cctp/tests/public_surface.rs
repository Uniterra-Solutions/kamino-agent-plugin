//! Dependency, source-boundary and public-surface checks for the solana-cctp plugin.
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
fn dependency_edges_are_allowlisted_and_no_network_signing_or_key_crates_are_used() {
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
        "uniclaviger-solana-tx",
        "uniclaviger-tx-submit",
        "uniclaviger-host",
    ] {
        assert!(
            !cargo.contains(forbidden),
            "solana-cctp must not depend on {forbidden}"
        );
    }
    let src = root.join("src");
    let mut files = Vec::new();
    rust_sources(&src, &mut files);
    for path in files {
        let source = fs::read_to_string(&path).expect("read source");
        for forbidden in [
            "std::net",
            "std::process",
            "std::fs",
            "SigningKey",
            "SecretKey",
            "Keypair",
            "solana_tx",
            "tx_submit",
            "sendTransaction",
            "create_associated_token",
            "CreateIdempotent",
        ] {
            assert!(
                !source.contains(forbidden),
                "source {} must not contain {forbidden}",
                path.display()
            );
        }
    }
}
#[test]
fn private_modules_hold_no_public_declarations() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for module in [
        "ata.rs",
        "event.rs",
        "fee.rs",
        "instruction.rs",
        "message.rs",
        "program.rs",
    ] {
        let source = fs::read_to_string(root.join(module)).expect("read private module");
        for line in source.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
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
    let relative: Vec<String> = files
        .iter()
        .map(|file| {
            file.strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    assert_eq!(
        relative,
        vec![
            "ata.rs",
            "event.rs",
            "fee.rs",
            "instruction.rs",
            "lib.rs",
            "message.rs",
            "program.rs",
            "task.rs",
        ],
        "only the frozen solana-cctp source files exist"
    );
}

const ALLOWED_PUBLIC_DECLARATIONS: &[(&str, &str)] = &[
    ("lib.rs", "pub mod task;"),
    ("lib.rs", "pub use task::{"),
    ("task.rs", "pub account: &'a ObservedSolanaAccount,"),
    ("task.rs", "pub account: WalletAddress,"),
    ("task.rs", "pub account_bytes: u64,"),
    ("task.rs", "pub account_keys: Vec<String>,"),
    ("task.rs", "pub accounts: Vec<CctpAccountMeta>,"),
    ("task.rs", "pub accounts: Vec<Option<u64>>,"),
    ("task.rs", "pub address: WalletAddress,"),
    ("task.rs", "pub address: WalletAddress,"),
    ("task.rs", "pub amount: UsdcAmount,"),
    ("task.rs", "pub amount_base_units: u64,"),
    ("task.rs", "pub assemble_burn_flow {"),
    ("task.rs", "pub assemble_receive_flow {"),
    ("task.rs", "pub assess_fees_flow {"),
    ("task.rs", "pub attestation: Vec<u8>,"),
    ("task.rs", "pub available_lamports: Fact<u64>,"),
    ("task.rs", "pub burn_message_version: u32,"),
    ("task.rs", "pub burn_token: [u8; 32],"),
    ("task.rs", "pub burn_token_account: ObservedSolanaAccount,"),
    ("task.rs", "pub caller: WalletAddress,"),
    ("task.rs", "pub canonical: &'a [u8],"),
    ("task.rs", "pub check_event_account_flow {"),
    ("task.rs", "pub compile_flow {"),
    ("task.rs", "pub created_at: Option<i64>,"),
    ("task.rs", "pub created_at: i64,"),
    ("task.rs", "pub current_slot: Slot,"),
    ("task.rs", "pub data: Option<Vec<u8>>,"),
    ("task.rs", "pub data: Vec<u8>,"),
    ("task.rs", "pub destination_caller: Option<EvmAddress>,"),
    ("task.rs", "pub destination_caller: [u8; 32],"),
    ("task.rs", "pub destination_domain: CctpDomain,"),
    ("task.rs", "pub enum AssembleBurnOutcome {"),
    ("task.rs", "pub enum AssembleReceiveOutcome {"),
    ("task.rs", "pub enum AssessFeesInput<'a> {"),
    ("task.rs", "pub enum AssessFeesOutcome {"),
    ("task.rs", "pub enum CctpPlan {"),
    ("task.rs", "pub enum CheckEventAccountOutcome {"),
    ("task.rs", "pub enum CompileOutcome {"),
    ("task.rs", "pub enum ExtractReceivedOutcome {"),
    ("task.rs", "pub enum ExtractSentInput<'a> {"),
    ("task.rs", "pub enum ExtractSentOutcome {"),
    ("task.rs", "pub enum MatchEventTemplateOutcome {"),
    ("task.rs", "pub enum ParseMessageOutcome {"),
    ("task.rs", "pub enum PlanBurnOutcome {"),
    ("task.rs", "pub enum PlanReceiveOutcome {"),
    ("task.rs", "pub enum ResolveRecipientInput<'a> {"),
    ("task.rs", "pub enum ResolveRecipientOutcome {"),
    ("task.rs", "pub enum SolanaFeeAccount {"),
    ("task.rs", "pub enum VerifyFrozenOutcome {"),
    ("task.rs", "pub enum VerifySignatureOutcome {"),
    ("task.rs", "pub envelope: &'a FrozenSignedBytes,"),
    ("task.rs", "pub error: Option<BridgeError>,"),
    ("task.rs", "pub event: &'a [u8],"),
    ("task.rs", "pub event_account: &'a WalletAddress,"),
    ("task.rs", "pub event_account: WalletAddress,"),
    ("task.rs", "pub event_data: &'a [u8],"),
    ("task.rs", "pub exists: bool,"),
    ("task.rs", "pub exists: bool,"),
    ("task.rs", "pub expected_digest: &'a MessageDigest,"),
    ("task.rs", "pub expected_digest: &'a MessageDigest,"),
    ("task.rs", "pub expected_signer: &'a WalletAddress,"),
    ("task.rs", "pub expected_signers: &'a [WalletAddress],"),
    ("task.rs", "pub expiration_block: u64,"),
    ("task.rs", "pub extract_received_flow {"),
    ("task.rs", "pub extract_sent_flow {"),
    ("task.rs", "pub fee_bound: UsdcFee,"),
    ("task.rs", "pub fee_executed_base_units: u64,"),
    ("task.rs", "pub fee_quote: SolanaFeeQuote,"),
    ("task.rs", "pub fee_quote: SolanaFeeQuote,"),
    ("task.rs", "pub fee_recipient: WalletAddress,"),
    ("task.rs", "pub finality_threshold_executed: u32,"),
    ("task.rs", "pub finality_threshold_executed: u32,"),
    ("task.rs", "pub fn amount(&self) -> UsdcAmount {"),
    ("task.rs", "pub fn amount_base_units(&self) -> u64 {"),
    (
        "task.rs",
        "pub fn burn_token_account(&self) -> &WalletAddress {",
    ),
    (
        "task.rs",
        "pub fn destination_domain(&self) -> CctpDomain {",
    ),
    ("task.rs", "pub fn event_account(&self) -> &WalletAddress {"),
    ("task.rs", "pub fn fee(&self) -> &SolanaFeeAssessment {"),
    ("task.rs", "pub fn fee(&self) -> &SolanaFeeAssessment {"),
    ("task.rs", "pub fn fee_recipient(&self) -> WalletAddress {"),
    (
        "task.rs",
        "pub fn instruction(&self) -> CctpInstructionView {",
    ),
    (
        "task.rs",
        "pub fn instruction(&self) -> CctpInstructionView {",
    ),
    ("task.rs", "pub fn max_fee(&self) -> UsdcFee {"),
    ("task.rs", "pub fn message_digest(&self) -> MessageDigest {"),
    ("task.rs", "pub fn message_digest(&self) -> MessageDigest {"),
    ("task.rs", "pub fn new() -> Self {"),
    ("task.rs", "pub fn new() -> Self {"),
    ("task.rs", "pub fn new() -> Self {"),
    ("task.rs", "pub fn new() -> Self {"),
    ("task.rs", "pub fn new() -> Self {"),
    ("task.rs", "pub fn new() -> Self {"),
    ("task.rs", "pub fn new() -> Self {"),
    ("task.rs", "pub fn new() -> Self {"),
    ("task.rs", "pub fn new() -> Self {"),
    ("task.rs", "pub fn new() -> Self {"),
    ("task.rs", "pub fn new() -> Self {"),
    ("task.rs", "pub fn new() -> Self {"),
    ("task.rs", "pub fn new() -> Self {"),
    ("task.rs", "pub fn new() -> Self {"),
    ("task.rs", "pub fn new() -> Self {"),
    ("task.rs", "pub fn nonce(&self) -> [u8; 32] {"),
    ("task.rs", "pub fn owner(&self) -> &WalletAddress {"),
    ("task.rs", "pub fn payer(&self) -> &WalletAddress {"),
    ("task.rs", "pub fn recent_blockhash(&self) -> &str {"),
    ("task.rs", "pub fn recipient_ata(&self) -> &WalletAddress {"),
    (
        "task.rs",
        "pub fn required_signers(&self) -> &[WalletAddress] {",
    ),
    (
        "task.rs",
        "pub fn required_signers(&self) -> &[WalletAddress] {",
    ),
    (
        "task.rs",
        "pub fn required_signers(&self) -> Vec<WalletAddress> {",
    ),
    (
        "task.rs",
        "pub fn required_signers(&self) -> Vec<WalletAddress> {",
    ),
    (
        "task.rs",
        "pub fn run(&self, input: AssembleBurnInput<'_>) -> AssembleBurnOutcome {",
    ),
    (
        "task.rs",
        "pub fn run(&self, input: AssembleReceiveInput<'_>) -> AssembleReceiveOutcome {",
    ),
    (
        "task.rs",
        "pub fn run(&self, input: AssessFeesInput<'_>) -> AssessFeesOutcome {",
    ),
    (
        "task.rs",
        "pub fn run(&self, input: CheckEventAccountInput<'_>) -> CheckEventAccountOutcome {",
    ),
    (
        "task.rs",
        "pub fn run(&self, input: CompileInput<'_>) -> CompileOutcome {",
    ),
    (
        "task.rs",
        "pub fn run(&self, input: ExtractReceivedInput<'_>) -> ExtractReceivedOutcome {",
    ),
    (
        "task.rs",
        "pub fn run(&self, input: ExtractSentInput<'_>) -> ExtractSentOutcome {",
    ),
    (
        "task.rs",
        "pub fn run(&self, input: MatchEventTemplateInput<'_>) -> MatchEventTemplateOutcome {",
    ),
    (
        "task.rs",
        "pub fn run(&self, input: ParseMessageInput<'_>) -> ParseMessageOutcome {",
    ),
    (
        "task.rs",
        "pub fn run(&self, input: PlanBurnInput<'_>) -> PlanBurnOutcome {",
    ),
    (
        "task.rs",
        "pub fn run(&self, input: PlanReceiveInput<'_>) -> PlanReceiveOutcome {",
    ),
    (
        "task.rs",
        "pub fn run(&self, input: ResolveRecipientInput<'_>) -> ResolveRecipientOutcome {",
    ),
    (
        "task.rs",
        "pub fn run(&self, input: VerifyFrozenInput<'_>) -> VerifyFrozenOutcome {",
    ),
    (
        "task.rs",
        "pub fn run(&self, input: VerifySignatureInput<'_>) -> VerifySignatureOutcome {",
    ),
    (
        "task.rs",
        "pub fn signatures(&self) -> &[CctpSignerSignature] {",
    ),
    ("task.rs", "pub fn source_domain(&self) -> CctpDomain {"),
    (
        "task.rs",
        "pub fn terminal_state(&self) -> assemble_burn_flow::State {",
    ),
    (
        "task.rs",
        "pub fn terminal_state(&self) -> assemble_receive_flow::State {",
    ),
    (
        "task.rs",
        "pub fn terminal_state(&self) -> assess_fees_flow::State {",
    ),
    (
        "task.rs",
        "pub fn terminal_state(&self) -> check_event_account_flow::State {",
    ),
    (
        "task.rs",
        "pub fn terminal_state(&self) -> compile_flow::State {",
    ),
    (
        "task.rs",
        "pub fn terminal_state(&self) -> extract_received_flow::State {",
    ),
    (
        "task.rs",
        "pub fn terminal_state(&self) -> extract_sent_flow::State {",
    ),
    (
        "task.rs",
        "pub fn terminal_state(&self) -> match_event_template_flow::State {",
    ),
    (
        "task.rs",
        "pub fn terminal_state(&self) -> parse_message_flow::State {",
    ),
    (
        "task.rs",
        "pub fn terminal_state(&self) -> plan_burn_flow::State {",
    ),
    (
        "task.rs",
        "pub fn terminal_state(&self) -> plan_receive_flow::State {",
    ),
    (
        "task.rs",
        "pub fn terminal_state(&self) -> resolve_recipient_flow::State {",
    ),
    (
        "task.rs",
        "pub fn terminal_state(&self) -> verify_frozen_flow::State {",
    ),
    (
        "task.rs",
        "pub fn terminal_state(&self) -> verify_signature_flow::State {",
    ),
    (
        "task.rs",
        "pub fn unsigned_message(&self) -> &UnsignedMessage {",
    ),
    (
        "task.rs",
        "pub fn unsigned_message(&self) -> &UnsignedMessage {",
    ),
    ("task.rs", "pub hook_data: Vec<u8>,"),
    (
        "task.rs",
        "pub instructions: Vec<ObservedSolanaInstruction>,",
    ),
    ("task.rs", "pub is_signer: bool,"),
    ("task.rs", "pub is_writable: bool,"),
    ("task.rs", "pub match_event_template_flow {"),
    ("task.rs", "pub max_fee_base_units: u64,"),
    ("task.rs", "pub message: &'a [u8],"),
    ("task.rs", "pub message: Vec<u8>,"),
    ("task.rs", "pub message: Vec<u8>,"),
    ("task.rs", "pub message_account: &'a WalletAddress,"),
    ("task.rs", "pub message_body: Vec<u8>,"),
    ("task.rs", "pub message_present: bool,"),
    ("task.rs", "pub message_sender: [u8; 32],"),
    ("task.rs", "pub min_finality_threshold: u32,"),
    ("task.rs", "pub mint_recipient: EvmAddress,"),
    ("task.rs", "pub mint_recipient: [u8; 32],"),
    ("task.rs", "pub mode: BridgeMode,"),
    ("task.rs", "pub network_fee: Fact<NativeFee>,"),
    ("task.rs", "pub network_fee_lamports: Fact<u64>,"),
    ("task.rs", "pub nonce: [u8; 32],"),
    ("task.rs", "pub nonce: [u8; 32],"),
    ("task.rs", "pub owner: &'a WalletAddress,"),
    ("task.rs", "pub owner: WalletAddress,"),
    ("task.rs", "pub owner_matches_message_transmitter: bool,"),
    ("task.rs", "pub owner_program: Option<WalletAddress>,"),
    ("task.rs", "pub parse_message_flow {"),
    ("task.rs", "pub parsed: ExtractedCctpMessage,"),
    ("task.rs", "pub payer: WalletAddress,"),
    ("task.rs", "pub plan: &'a CctpPlan,"),
    ("task.rs", "pub plan_burn_flow {"),
    ("task.rs", "pub plan_receive_flow {"),
    ("task.rs", "pub program: WalletAddress,"),
    ("task.rs", "pub program_id_index: u64,"),
    ("task.rs", "pub raw: Vec<u8>,"),
    ("task.rs", "pub recent_blockhash: &'a str,"),
    ("task.rs", "pub recipient: SolanaUsdcRecipient,"),
    ("task.rs", "pub recipient: [u8; 32],"),
    (
        "task.rs",
        "pub recipient_token_account: ObservedSolanaAccount,",
    ),
    ("task.rs", "pub reclaim_action_supported: bool,"),
    ("task.rs", "pub reclaim_eligible: bool,"),
    ("task.rs", "pub rent: Fact<SolanaRentEstimate>,"),
    ("task.rs", "pub rent_lamports: Fact<u64>,"),
    ("task.rs", "pub rent_payer: Option<WalletAddress>,"),
    ("task.rs", "pub rent_payer: WalletAddress,"),
    ("task.rs", "pub request: &'a BurnPlanRequest,"),
    ("task.rs", "pub request: &'a ReceivePlanRequest,"),
    ("task.rs", "pub resolve_recipient_flow {"),
    ("task.rs", "pub route: BridgeRoute,"),
    ("task.rs", "pub sender: [u8; 32],"),
    ("task.rs", "pub sender: [u8; 32],"),
    ("task.rs", "pub signature: &'a SignatureBytes,"),
    ("task.rs", "pub signature: SignatureBytes,"),
    ("task.rs", "pub signatures: &'a [CctpSignerSignature],"),
    ("task.rs", "pub signatures: &'a [CctpSignerSignature],"),
    ("task.rs", "pub signer: WalletAddress,"),
    ("task.rs", "pub solana_cctp_flow {"),
    ("task.rs", "pub source_domain: CctpDomain,"),
    ("task.rs", "pub source_domain: CctpDomain,"),
    ("task.rs", "pub struct AssembleBurnInput<'a> {"),
    ("task.rs", "pub struct AssembleBurnTask;"),
    ("task.rs", "pub struct AssembleReceiveInput<'a> {"),
    ("task.rs", "pub struct AssembleReceiveTask;"),
    ("task.rs", "pub struct AssessFeesTask;"),
    ("task.rs", "pub struct BurnPlan {"),
    ("task.rs", "pub struct BurnPlanRequest {"),
    ("task.rs", "pub struct CctpAccountMeta {"),
    ("task.rs", "pub struct CctpInstructionView {"),
    ("task.rs", "pub struct CctpSignerSignature {"),
    ("task.rs", "pub struct CheckEventAccountInput<'a> {"),
    ("task.rs", "pub struct CheckEventAccountTask;"),
    ("task.rs", "pub struct CompileInput<'a> {"),
    ("task.rs", "pub struct CompileTask;"),
    ("task.rs", "pub struct CompiledCctpTransaction {"),
    ("task.rs", "pub struct EventAccountStatus {"),
    ("task.rs", "pub struct ExtractReceivedInput<'a> {"),
    ("task.rs", "pub struct ExtractReceivedTask;"),
    ("task.rs", "pub struct ExtractSentTask;"),
    ("task.rs", "pub struct ExtractedCctpMessage {"),
    ("task.rs", "pub struct MatchEventTemplateInput<'a> {"),
    ("task.rs", "pub struct MatchEventTemplateTask;"),
    ("task.rs", "pub struct MessageReceivedEvent {"),
    ("task.rs", "pub struct MessageSentEvent {"),
    ("task.rs", "pub struct ObservedSolanaAccount {"),
    ("task.rs", "pub struct ObservedSolanaInstruction {"),
    ("task.rs", "pub struct ObservedSolanaTransaction {"),
    ("task.rs", "pub struct ParseMessageInput<'a> {"),
    ("task.rs", "pub struct ParseMessageTask;"),
    ("task.rs", "pub struct PlanBurnInput<'a> {"),
    ("task.rs", "pub struct PlanBurnTask;"),
    ("task.rs", "pub struct PlanReceiveInput<'a> {"),
    ("task.rs", "pub struct PlanReceiveTask;"),
    ("task.rs", "pub struct ReceivePlan {"),
    ("task.rs", "pub struct ReceivePlanRequest {"),
    ("task.rs", "pub struct ResolveRecipientTask;"),
    ("task.rs", "pub struct SolanaCctpTask;"),
    ("task.rs", "pub struct SolanaFeeAssessment {"),
    ("task.rs", "pub struct SolanaFeeQuote {"),
    ("task.rs", "pub struct VerifiedSolanaTransaction {"),
    ("task.rs", "pub struct VerifyFrozenInput<'a> {"),
    ("task.rs", "pub struct VerifyFrozenTask;"),
    ("task.rs", "pub struct VerifySignatureInput<'a> {"),
    ("task.rs", "pub struct VerifySignatureTask;"),
    ("task.rs", "pub sufficient: bool,"),
    ("task.rs", "pub total_lamports: Fact<u64>,"),
    ("task.rs", "pub unsigned_message: &'a UnsignedMessage,"),
    ("task.rs", "pub unsigned_message: &'a UnsignedMessage,"),
    ("task.rs", "pub unsigned_message: &'a UnsignedMessage,"),
    ("task.rs", "pub usdc_mint_account: ObservedSolanaAccount,"),
    ("task.rs", "pub usdc_mint_account: ObservedSolanaAccount,"),
    ("task.rs", "pub verify_frozen_flow {"),
    ("task.rs", "pub verify_signature_flow {"),
    ("task.rs", "pub version: u32,"),
];

#[test]
fn public_surface_declarations_and_task_exports_are_allowlisted() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = root.join("src");
    let mut actual: Vec<(&str, String)> = Vec::new();
    for name in ["lib.rs", "task.rs"] {
        let source = fs::read_to_string(src.join(name)).expect("read source file");
        for line in source.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            if trimmed.starts_with("pub ") {
                actual.push((name, trimmed.to_string()));
            }
        }
    }
    actual.sort();
    let mut expected: Vec<(&str, String)> = ALLOWED_PUBLIC_DECLARATIONS
        .iter()
        .map(|(file, declaration)| (*file, (*declaration).to_string()))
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

    for compile_fail in [
        "use uniclaviger_solana_cctp::program::deposit_for_burn;",
        "use uniclaviger_solana_cctp::ata::derive_associated_token_address;",
        "use uniclaviger_solana_cctp::message::parse_message;",
        "use uniclaviger_solana_cctp::instruction::compile_legacy_message;",
        "use uniclaviger_solana_cctp::event::parse_message_sent_account;",
        "use uniclaviger_solana_cctp::fee::assess_fee_quote;",
        "let _plan = BurnPlan { owner: unreachable!() };",
    ] {
        assert!(
            lib.contains(compile_fail),
            "compile_fail negative example missing: {compile_fail}"
        );
    }
    assert!(lib.contains("```compile_fail"));
}

const EXPECTED_TASK_EXPORTS: &[&str] = &[
    "BurnPlan",
    "BurnPlanRequest",
    "CctpAccountMeta",
    "CctpInstructionView",
    "CctpPlan",
    "CctpSignerSignature",
    "CheckEventAccountInput",
    "CheckEventAccountOutcome",
    "CheckEventAccountTask",
    "CompiledCctpTransaction",
    "EventAccountStatus",
    "ExtractReceivedInput",
    "ExtractReceivedOutcome",
    "ExtractReceivedTask",
    "ExtractSentInput",
    "ExtractSentOutcome",
    "ExtractSentTask",
    "ExtractedCctpMessage",
    "MatchEventTemplateInput",
    "MatchEventTemplateOutcome",
    "MatchEventTemplateTask",
    "MessageReceivedEvent",
    "MessageSentEvent",
    "ObservedSolanaAccount",
    "ObservedSolanaInstruction",
    "ObservedSolanaTransaction",
    "ReceivePlan",
    "ReceivePlanRequest",
    "ResolveRecipientInput",
    "ResolveRecipientOutcome",
    "ResolveRecipientTask",
    "AssessFeesInput",
    "AssessFeesOutcome",
    "AssessFeesTask",
    "AssembleBurnInput",
    "AssembleBurnOutcome",
    "AssembleBurnTask",
    "AssembleReceiveInput",
    "AssembleReceiveOutcome",
    "AssembleReceiveTask",
    "CompileInput",
    "CompileOutcome",
    "CompileTask",
    "PlanBurnInput",
    "PlanBurnOutcome",
    "PlanBurnTask",
    "PlanReceiveInput",
    "PlanReceiveOutcome",
    "PlanReceiveTask",
    "ParseMessageInput",
    "ParseMessageOutcome",
    "ParseMessageTask",
    "SolanaCctpTask",
    "SolanaFeeAccount",
    "SolanaFeeAssessment",
    "SolanaFeeQuote",
    "VerifiedSolanaTransaction",
    "VerifyFrozenInput",
    "VerifyFrozenOutcome",
    "VerifyFrozenTask",
    "VerifySignatureInput",
    "VerifySignatureOutcome",
    "VerifySignatureTask",
    "assess_fees_flow",
    "assemble_burn_flow",
    "assemble_receive_flow",
    "check_event_account_flow",
    "compile_flow",
    "extract_received_flow",
    "extract_sent_flow",
    "match_event_template_flow",
    "parse_message_flow",
    "plan_burn_flow",
    "plan_receive_flow",
    "resolve_recipient_flow",
    "solana_cctp_flow",
    "verify_frozen_flow",
    "verify_signature_flow",
];
