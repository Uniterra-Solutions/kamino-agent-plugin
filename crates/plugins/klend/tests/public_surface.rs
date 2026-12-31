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
        files.iter().any(|file| file.ends_with("src/rpc.rs")),
        "scanner must include rpc.rs"
    );

    let expected: Vec<(String, String)> = [
        ("lib.rs", "pub use position::PositionPlannerTask;"),
        ("lib.rs", "pub fn describe_post_accounts("),
        ("lib.rs", "pub fn validate_simulation("),
        ("lib.rs", "pub fn minimum_slot(&self) -> Slot {"),
        ("lib.rs", "pub fn describe_plan_admission("),
        ("lib.rs", "pub use position_oracle::PlanAdmissionEvidence;"),
        ("lib.rs", "pub fn describe_prices("),
        ("lib.rs", "pub fn plan_position_input("),
        ("lib.rs", "pub enum ReadSnapshotStep {"),
        ("lib.rs", "pub fn accept_batch("),
        ("lib.rs", "pub fn new() -> Self {"),
        ("lib.rs", "pub fn start("),
        ("lib.rs", "pub struct DescribePostAccountsTask;"),
        ("lib.rs", "pub struct DescribePricesTask;"),
        ("lib.rs", "pub struct PostAccountsDemand {"),
        ("lib.rs", "pub struct ReadSnapshotTask {"),
        ("lib.rs", "pub struct ValidateSimulationTask;"),
        (
            "lib.rs",
            "pub fn required_post_accounts(&self) -> PositionTaskResult<Vec<PositionAccountSnapshot>> {",
        ),
        ("lib.rs", "pub use read::KlendTask;"),
        (
            "lib.rs",
            "pub use rpc::{AccountReadQuery, AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};",
        ),
        ("position.rs", "pub fn plan("),
        ("position.rs", "pub struct PositionPlannerTask;"),
        ("position_oracle.rs", "pub struct PlanAdmissionEvidence {"),
        ("position_oracle.rs", "pub source_evidence_present: bool,"),
        ("position_oracle.rs", "pub scope_decode_present: bool,"),
        ("position_oracle.rs", "pub source_usage: PositionPlanUsage,"),
        ("position_oracle.rs", "pub selection_existing: bool,"),
        ("position_oracle.rs", "pub position_reserve_count: usize,"),
        ("position_oracle.rs", "pub scope_role_count: usize,"),
        ("position_oracle.rs", "pub scope_role_reserve: Option<AccountId>,"),
        ("position_oracle.rs", "pub scope_role_feed: Option<AccountId>,"),
        ("position_oracle.rs", "pub scope_role_spot_index: Option<u16>,"),
        ("position_oracle.rs", "pub scope_role_twap_index: Option<u16>,"),
        ("position_oracle.rs", "pub position_reserve_address: Option<AccountId>,"),
        ("position_oracle.rs", "pub reserve_lending_market: Option<AccountId>,"),
        ("position_oracle.rs", "pub reserve_scope_prices: Option<AccountId>,"),
        ("position_oracle.rs", "pub reserve_scope_price_chain: Option<[u16; 4]>,"),
        ("position_oracle.rs", "pub reserve_max_twap_divergence_bps: Option<u64>,"),
        ("position_oracle.rs", "pub reserve_has_pyth_oracle: bool,"),
        ("position_oracle.rs", "pub reserve_has_switchboard_price_oracle: bool,"),
        ("position_oracle.rs", "pub reserve_has_switchboard_twap_oracle: bool,"),
        ("position_oracle.rs", "pub stale_refresh_active: bool,"),
        ("position_oracle.rs", "pub farm_active: bool,"),
        ("position_oracle.rs", "pub feed_account_address: Option<AccountId>,"),
        ("position_oracle.rs", "pub feed_account_owner: Option<AccountId>,"),
        ("position_oracle.rs", "pub feed_account_executable: Option<bool>,"),
        ("position_oracle.rs", "pub feed_account_data_len: Option<usize>,"),
        ("position_oracle.rs", "pub feed_account_discriminator: Option<[u8; 8]>,"),
        ("read.rs", "pub fn new() -> Self {"),
        (
            "read.rs",
            "pub fn start(&mut self, request: &KlendReadRequest) -> AccountScanQuery {",
        ),
        (
            "read.rs",
            "pub fn accept_scan_page(&mut self, page: ScanPage) -> Option<AccountScanQuery> {",
        ),
        (
            "read.rs",
            "pub fn next_account_query(&mut self) -> Option<AccountReadQuery> {",
        ),
        (
            "read.rs",
            "pub fn accept_account(&mut self, response: AccountResponse) {",
        ),
        ("read.rs", "pub fn finish(mut self) -> ExternalEvidence {"),
        ("read.rs", "pub struct KlendTask {"),
        ("rpc.rs", "pub address: AccountId,"),
        ("rpc.rs", "pub cursor: Option<String>,"),
        ("rpc.rs", "pub enum AccountResponse {"),
        ("rpc.rs", "pub enum ScanPage {"),
        ("rpc.rs", "pub filters: Vec<AccountFilter>,"),
        ("rpc.rs", "pub program_id: AccountId,"),
        ("rpc.rs", "pub struct AccountReadQuery {"),
        ("rpc.rs", "pub struct AccountScanQuery {"),
        ("rpc.rs", "pub trait KlendAccountSource {"),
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
}

fn minimal_registry_inputs(
    action: uniclaviger_data::position::PositionAction,
) -> (
    uniclaviger_data::position::PositionRequest,
    uniclaviger_data::position::PositionSnapshot,
) {
    use solana_pubkey::Pubkey;
    use uniclaviger_data::position::{
        PositionAccountSnapshot, PositionChainContext, PositionCompletenessEvidence, PositionMode,
        PositionRequest, PositionSnapshot,
    };
    use uniclaviger_data::shapes::{AccountId, Network, Scope, Slot, Timestamp, WalletAddress};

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
    use uniclaviger_data::position::PositionAction;
    use uniclaviger_klend::PositionPlannerTask;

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
    use uniclaviger_data::oracle::{OracleDecodeAnswer, OraclePlanEvidence, PriceDemand};
    use uniclaviger_data::position::{
        ObservedBatch, PlannedPosition, PositionBatchInput, PositionPlanUsage,
        PositionPlanningInput, PositionReadInput, PositionSnapshot, PositionTaskResult,
    };
    use uniclaviger_data::shapes::{AccountId, Timestamp};
    use uniclaviger_klend::{
        DescribePostAccountsTask, DescribePricesTask, KlendAccountSource, PositionPlannerTask,
        PostAccountsDemand, ReadSnapshotStep, ReadSnapshotTask, ValidateSimulationTask,
    };

    let _: fn(
        &mut ReadSnapshotTask,
        &mut dyn KlendAccountSource,
        PositionReadInput,
        AccountId,
        Timestamp,
    ) -> ReadSnapshotStep = ReadSnapshotTask::start;
    let _: fn(
        &mut ReadSnapshotTask,
        &mut dyn KlendAccountSource,
        PositionTaskResult<ObservedBatch>,
    ) -> ReadSnapshotStep = ReadSnapshotTask::accept_batch;
    let _: fn(
        &DescribePricesTask,
        &uniclaviger_data::position::PositionRequest,
        &PositionSnapshot,
    ) -> PositionTaskResult<PriceDemand> = DescribePricesTask::describe_prices;
    let _: fn(
        &DescribePostAccountsTask,
        &uniclaviger_data::position::PositionPlan,
        &PositionSnapshot,
        Option<uniclaviger_data::shapes::Slot>,
        uniclaviger_data::shapes::Slot,
    ) -> PositionTaskResult<PostAccountsDemand> = DescribePostAccountsTask::describe_post_accounts;
    let _: fn(
        &ValidateSimulationTask,
        &uniclaviger_data::position::PositionPlan,
        &PositionSnapshot,
        Option<uniclaviger_data::shapes::Slot>,
        uniclaviger_data::shapes::Slot,
        &uniclaviger_data::position::SimulationReceipt,
    ) -> PositionTaskResult<uniclaviger_data::position::SimulationReceipt> =
        ValidateSimulationTask::validate_simulation;
    let _: fn(&PositionPlannerTask, PositionPlanningInput) -> PositionTaskResult<PlannedPosition> =
        PositionPlannerTask::plan_position_input;
    // The forwarded batch event retains the frozen batch input/answer shapes.
    let _: Option<PositionBatchInput> = None;
    let _: Option<OracleDecodeAnswer> = None;
    let _: Option<OraclePlanEvidence> = None;
    let _: Option<PositionPlanUsage> = None;
}
