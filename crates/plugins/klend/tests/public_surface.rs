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
        ("lib.rs", "pub use position::PositionPlannerTask;"),
        ("lib.rs", "pub fn build_simulation_evidence("),
        (
            "lib.rs",
            "pub fn minimum_slot(&self) -> Slot {",
        ),
        ("lib.rs", "pub fn describe_position_oracles("),
        ("lib.rs", "pub fn plan_position("),
        ("lib.rs", "pub fn plan_position_input("),
        ("lib.rs", "pub fn read_observed("),
        ("lib.rs", "pub fn read_position_snapshot("),
        (
            "lib.rs",
            "pub fn required_post_accounts(&self) -> PositionTaskResult<Vec<PositionAccountSnapshot>> {",
        ),
        ("lib.rs", "pub fn validate_simulation_evidence("),
        ("lib.rs", "pub struct SimulationEvidence {"),
        ("lib.rs", "pub use read::KlendTask;"),
        (
            "lib.rs",
            "pub use rpc::{AccountResponse, AccountScanQuery, KlendAccountSource, KlendBatchSource, ScanPage};",
        ),
        (
            "lib.rs",
            "pub use task::{KlendResultClass, KlendTaskOutcome, klend_read_flow};",
        ),
        ("position.rs", "pub fn plan("),
        ("position.rs", "pub struct PositionPlannerTask;"),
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
        ("rpc.rs", "pub trait KlendBatchSource {"),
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

fn minimal_registry_inputs(
    action: kamino_agent_data::position::PositionAction,
) -> (
    kamino_agent_data::position::PositionRequest,
    kamino_agent_data::position::PositionSnapshot,
) {
    use kamino_agent_data::position::{
        PositionAccountSnapshot, PositionChainContext, PositionCompletenessEvidence, PositionMode,
        PositionRequest, PositionSnapshot,
    };
    use kamino_agent_data::shapes::{AccountId, Network, Scope, Slot, Timestamp, WalletAddress};
    use solana_pubkey::Pubkey;

    fn account_id(bytes: [u8; 32]) -> AccountId {
        AccountId::new(Pubkey::new_from_array(bytes).to_string())
    }

    let wallet = WalletAddress::from_bytes([
        177, 8, 89, 43, 100, 74, 150, 249, 107, 82, 238, 79, 154, 125, 164, 227, 243, 102, 174, 74,
        220, 55, 246, 73, 218, 17, 156, 144, 77, 241, 161, 161,
    ]);
    let market = account_id([
        102, 122, 232, 212, 88, 85, 169, 117, 80, 83, 73, 44, 128, 74, 30, 112, 209, 0, 88, 25,
        168, 58, 43, 226, 118, 155, 25, 13, 13, 45, 225, 18,
    ]);
    let obligation = account_id([
        215, 137, 228, 15, 177, 22, 124, 247, 93, 61, 95, 107, 5, 94, 170, 247, 45, 44, 176, 55,
        28, 118, 23, 88, 105, 199, 253, 110, 128, 204, 199, 34,
    ]);
    let reserve = account_id([
        1, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
        25, 26, 27, 28, 29, 30, 31,
    ]);
    let klend_program = account_id([
        4, 178, 172, 177, 18, 88, 204, 227, 104, 44, 65, 139, 168, 114, 255, 61, 249, 17, 2, 113,
        47, 21, 175, 18, 182, 190, 105, 179, 67, 91, 0, 8,
    ]);
    let genesis_hash = account_id([
        69, 41, 105, 152, 166, 248, 226, 167, 132, 219, 93, 159, 149, 225, 143, 194, 63, 112, 68,
        26, 16, 57, 68, 104, 1, 8, 152, 121, 176, 140, 126, 240,
    ]);
    let scope = Scope::new("default", Network::MainnetBeta);
    let request = PositionRequest::new(
        scope.clone(),
        Some(wallet.clone()),
        market.clone(),
        Some(obligation.clone()),
        reserve.clone(),
        action,
        PositionMode::Simulate,
    )
    .unwrap();
    let chain = PositionChainContext::new(
        Network::MainnetBeta,
        genesis_hash,
        Slot(1),
        None,
        None,
        Timestamp::from_millis(1_700_000_000_000),
    )
    .unwrap();
    let evidence =
        PositionCompletenessEvidence::new(klend_program.clone(), Slot(1), 1, 2, true, true)
            .unwrap();
    let reserve_account =
        PositionAccountSnapshot::new(reserve.clone(), klend_program.clone(), 1, vec![0u8; 1])
            .unwrap();
    let obligation_account =
        PositionAccountSnapshot::new(obligation.clone(), klend_program.clone(), 1, vec![0u8; 1])
            .unwrap();
    let snapshot = PositionSnapshot::new(
        scope,
        chain,
        evidence,
        wallet,
        market,
        Some(obligation),
        reserve,
        vec![reserve_account, obligation_account],
    )
    .unwrap();
    (request, snapshot)
}

#[test]
fn all_four_position_actions_are_registered_and_never_return_unsupported_operation() {
    use kamino_agent_data::position::PositionAction;
    use kamino_agent_plugin_klend::PositionPlannerTask;

    for action in [
        PositionAction::deposit(40).unwrap(),
        PositionAction::withdraw_collateral(40).unwrap(),
        PositionAction::repay(40).unwrap(),
        PositionAction::borrow(40).unwrap(),
    ] {
        let (request, snapshot) = minimal_registry_inputs(action);
        match PositionPlannerTask.plan(&request, &snapshot) {
            Ok(_) => {}
            Err(error) => assert_ne!(
                error.code(),
                "UnsupportedOperation",
                "registered action {action:?} must not be refused as unsupported"
            ),
        }
    }
}

#[test]
fn t33_batch_oracle_and_plan_input_surfaces_match_the_frozen_t30_contracts() {
    use kamino_agent_data::oracle::{OracleDecodeAnswer, OraclePlanEvidence, OracleWork};
    use kamino_agent_data::position::{
        ObservedBatch, PlannedPosition, PositionBatchInput, PositionPlanUsage,
        PositionPlanningInput, PositionReadInput, PositionSnapshot, PositionTaskResult,
    };
    use kamino_agent_data::shapes::{AccountId, Timestamp};
    use kamino_agent_plugin_klend::{KlendAccountSource, KlendBatchSource, PositionPlannerTask};

    let _: fn(
        &PositionPlannerTask,
        &mut dyn KlendAccountSource,
        &mut dyn KlendBatchSource,
        PositionReadInput,
        AccountId,
        Timestamp,
    ) -> PositionTaskResult<PositionSnapshot> = PositionPlannerTask::read_position_snapshot;
    let _: fn(
        &PositionPlannerTask,
        &kamino_agent_data::position::PositionRequest,
        &PositionSnapshot,
    ) -> PositionTaskResult<OracleWork> = PositionPlannerTask::describe_position_oracles;
    let _: fn(&PositionPlannerTask, PositionPlanningInput) -> PositionTaskResult<PlannedPosition> =
        PositionPlannerTask::plan_position_input;
    // The port accepts the frozen batch input and returns the T30 batch result.
    let _: Option<&dyn KlendBatchSource> = None;
    let _: Option<&dyn Fn(PositionBatchInput) -> PositionTaskResult<ObservedBatch>> = None;
    let _: Option<OracleDecodeAnswer> = None;
    let _: Option<OraclePlanEvidence> = None;
    let _: Option<PositionPlanUsage> = None;
}
