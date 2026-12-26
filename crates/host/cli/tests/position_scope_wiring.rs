//! T35 formal Host wiring and simulation context tests.
//!
//! Uses only offline scripted transports and checked in-process facts. The
//! production adapter calls Q's single final batch, K's describe/plan entries,
//! the Scope decode plugin task and C's single decision machine. Negative
//! cases include wrong descriptors, decode failures, stale/old confirmation
//! attempts and T>B slot floors before positive simulation evidence.

mod position_support;

#[path = "../src/position_cli.rs"]
mod position_cli;

use std::collections::BTreeMap;

use base64::Engine as _;
use kamino_agent_component_task_contract::contracts::{
    DecodeScopePricesTask as DecodeScopeContract, DescribePositionOraclesTask, PositionPlannerTask,
    PreviewStoreTask, ReadPositionBatchTask, ReadPositionSnapshotTask,
    SimulatePositionTransactionTask, TaskContract, TaskKind,
};
use kamino_agent_data::contracts::OutputMode;
use kamino_agent_data::oracle::{OracleDecodeAnswer, OraclePlanEvidence, OracleWork};
use kamino_agent_data::position::{
    ObservedAccountEntry, ObservedBatch, PlannedPosition, PositionAccountSnapshot, PositionAction,
    PositionBatchInput, PositionError, PositionMode, PositionPlan, PositionPlanUsage,
    PositionPlanningInput, PositionReadInput, PositionRequest, PositionSnapshot, PositionStatus,
    PositionTaskResult,
};
use kamino_agent_data::shapes::{
    AccountId, ChainAccount, Network, RequestId, Scope, Slot, Timestamp, WalletAddress,
};
use kamino_agent_data::write::{ConfirmationDigest, WriteErrorCode};
use kamino_agent_host::{
    HostPositionSession, HostRetryPolicy, HostStatus, PositionHostOutcome, PositionHostRequest,
    PositionNonceSource, PositionPlannerPort, RealTaskRunner,
};
use kamino_agent_plugin_klend::{
    KlendBatchSource, PositionPlannerTask as KlendPlannerTask, SimulationEvidence,
};
use kamino_agent_plugin_rpc::PositionReadEndpoint;
use kamino_agent_plugin_scope::DecodeScopePricesTask as ScopeDecodePricesTask;
use position_cli::{
    CliTerminal, KlendPlannerAdapter, ProductionHostDependencies, hosted_exit_code,
    run_production_with,
};
use position_support::rpc::{
    FixtureKlendSource, convert_lookup_to_scope, fixture_post_accounts, observed_position_fixture,
};
use position_support::*;
use serde_json::{Value, json};

const ENDPOINT: &str = "https://rpc.position-scope-wiring.invalid/rpc";
const FIXTURE_NONCE: &str = "nonce_01-AbC";
const COMMON_FIXTURE: &str = "klend/position/common.json";
const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const OBLIGATION: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const TARGET_RESERVE: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const SCOPE_FEED: &str = "3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH";

struct FixedNonce {
    calls: usize,
}

impl PositionNonceSource for FixedNonce {
    fn next_nonce(&mut self, _now: Timestamp) -> String {
        self.calls += 1;
        FIXTURE_NONCE.to_string()
    }
}

struct InMemoryBatchSource {
    lookup: BTreeMap<String, Option<ChainAccount>>,
    lamports: BTreeMap<String, u64>,
    slot: u64,
}

impl KlendBatchSource for InMemoryBatchSource {
    fn read_batch(&mut self, input: PositionBatchInput) -> PositionTaskResult<ObservedBatch> {
        let mut entries = Vec::with_capacity(input.demand().addresses().len());
        for address in input.demand().addresses() {
            let Some(entry) = self.lookup.get(address.as_str()) else {
                panic!("missing fixture batch account {}", address.as_str());
            };
            match entry {
                Some(account) => {
                    let lamports = self
                        .lamports
                        .get(address.as_str())
                        .copied()
                        .unwrap_or(1_000_000);
                    let executable = address.as_str() == token_program();
                    let snapshot = PositionAccountSnapshot::with_executable(
                        address.clone(),
                        account.owner.clone(),
                        lamports,
                        executable,
                        account.data.clone(),
                    )
                    .unwrap();
                    entries.push(ObservedAccountEntry::present(snapshot).unwrap());
                }
                None => entries.push(ObservedAccountEntry::absent(address.clone()).unwrap()),
            }
        }
        let batch = ObservedBatch::new(
            input.demand().clone(),
            input.scan().scan_slot(),
            input.exploration_high_slot(),
            Slot(self.slot),
            input.min_context_slot(),
            entries,
        )
        .unwrap();
        PositionTaskResult::Completed(batch)
    }
}

struct PlanBundle {
    request: PositionRequest,
    snapshot: PositionSnapshot,
    planned: PlannedPosition,
    planning: PositionPlanningInput,
    evidence: SimulationEvidence,
    required: Vec<PositionAccountSnapshot>,
    decode_input: Option<kamino_agent_data::oracle::OracleDecodeInput>,
}

fn scope_request(mode: PositionMode, obligation: Option<&str>) -> PositionRequest {
    PositionRequest::new(
        Scope::new("default", Network::MainnetBeta),
        Some(WalletAddress::parse(WALLET).unwrap()),
        AccountId::new(MARKET),
        obligation.map(AccountId::new),
        AccountId::new(TARGET_RESERVE),
        PositionAction::deposit(1_000).unwrap(),
        mode,
    )
    .unwrap()
}

fn pyth_lookup(target_amount: u64) -> (BTreeMap<String, Option<ChainAccount>>, Vec<ChainAccount>) {
    let (lookup, program_accounts, _present) = observed_position_fixture(
        COMMON_FIXTURE,
        TARGET_RESERVE,
        Some(WALLET),
        Some(target_amount),
    );
    (lookup, program_accounts)
}

fn scope_lookup_pair(
    exploration_amount: u64,
    batch_amount: u64,
) -> (
    BTreeMap<String, Option<ChainAccount>>,
    BTreeMap<String, Option<ChainAccount>>,
    Vec<ChainAccount>,
) {
    let (mut exploration, program_accounts) = pyth_lookup(batch_amount);
    convert_lookup_to_scope(
        &mut exploration,
        SCOPE_FEED,
        FIXED_SLOT,
        FIXED_NOW_MILLIS / 1000,
    );
    let mut batch = exploration.clone();
    let ata = derive_ata(&WalletAddress::parse(WALLET).unwrap(), USDC_MINT);
    if let Some(Some(account)) = exploration.get_mut(&ata) {
        account.data[64..72].copy_from_slice(&exploration_amount.to_le_bytes());
    }
    if let Some(Some(account)) = batch.get_mut(&ata) {
        account.data[64..72].copy_from_slice(&batch_amount.to_le_bytes());
    }
    (exploration, batch, program_accounts)
}

fn compute_bundle(
    lookup: &BTreeMap<String, Option<ChainAccount>>,
    program_accounts: &[ChainAccount],
    request: &PositionRequest,
    lamports: &BTreeMap<String, u64>,
) -> PlanBundle {
    let input = PositionReadInput::new(request.clone(), None).unwrap();
    let mut source = FixtureKlendSource::new(lookup.clone(), program_accounts.to_vec(), FIXED_SLOT);
    let mut batch = InMemoryBatchSource {
        lookup: lookup.clone(),
        lamports: lamports.clone(),
        slot: FIXED_SLOT,
    };
    let snapshot = match KlendPlannerTask.read_position_snapshot(
        &mut source,
        &mut batch,
        input,
        AccountId::new(FIXED_GENESIS_HASH),
        Timestamp::from_millis(FIXED_NOW_MILLIS),
    ) {
        PositionTaskResult::Completed(snapshot) => snapshot,
        PositionTaskResult::Failed(failure) => panic!("scope fixture read failed: {failure:?}"),
    };
    let work = match KlendPlannerTask.describe_position_oracles(request, &snapshot) {
        PositionTaskResult::Completed(work) => work,
        PositionTaskResult::Failed(failure) => panic!("describe failed: {failure:?}"),
    };
    let (decode_input, evidence) = match work {
        OracleWork::NoExternalDecode => (None, OraclePlanEvidence::NoExternalDecode),
        OracleWork::DecodeScopePrices(decode_input) => {
            let answer = ScopeDecodePricesTask.run(&decode_input);
            (
                Some(decode_input),
                OraclePlanEvidence::DecodeScopePrices(answer),
            )
        }
    };
    let planning = PositionPlanningInput::new(request.clone(), snapshot.clone(), evidence).unwrap();
    let planned = match KlendPlannerTask.plan_position_input(planning.clone()) {
        PositionTaskResult::Completed(planned) => planned,
        PositionTaskResult::Failed(failure) => panic!("scope fixture plan failed: {failure:?}"),
    };
    let evidence = match KlendPlannerTask.build_simulation_evidence(
        planned.plan(),
        &snapshot,
        snapshot.selection_review_slot(),
        Slot(FIXED_SLOT),
    ) {
        PositionTaskResult::Completed(evidence) => evidence,
        PositionTaskResult::Failed(failure) => panic!("scope fixture evidence failed: {failure:?}"),
    };
    let required = match evidence.required_post_accounts() {
        PositionTaskResult::Completed(required) => required,
        PositionTaskResult::Failed(failure) => panic!("scope fixture required failed: {failure:?}"),
    };
    PlanBundle {
        request: request.clone(),
        snapshot,
        planned,
        planning,
        evidence,
        required,
        decode_input,
    }
}

fn push_simulate_script(
    rpc: &ScriptedRpc,
    plan: &PositionPlan,
    required: &[PositionAccountSnapshot],
    blockhash_slot: u64,
    simulate_slot: u64,
) {
    rpc.push_http_json("getGenesisHash", 200, json!(FIXED_GENESIS_HASH));
    rpc.push_http_json(
        "getLatestBlockhash",
        200,
        json!({
            "context": {"slot": blockhash_slot},
            "value": {
                "blockhash": FIXED_BLOCKHASH,
                "lastValidBlockHeight": FIXED_LAST_VALID_BLOCK_HEIGHT,
            },
        }),
    );
    rpc.push_http_json(
        "getFeeForMessage",
        200,
        json!({"context": {"slot": blockhash_slot}, "value": 5_000u64}),
    );
    for _ in plan.rent() {
        rpc.push_http_json(
            "getMinimumBalanceForRentExemption",
            200,
            json!({"context": {"slot": blockhash_slot}, "value": 2_000_000u64}),
        );
    }
    rpc.push_http_json(
        "simulateTransaction",
        200,
        json!({
            "context": {"slot": simulate_slot},
            "value": {
                "err": null,
                "logs": [],
                "unitsConsumed": 12345u64,
                "accounts": fixture_post_accounts(plan, required, simulate_slot),
            },
        }),
    );
}

fn run_host(
    root: &TempRoot,
    rpc: &ScriptedRpc,
    request: PositionRequest,
    signer_socket: Option<&kamino_agent_data::write::SignerSocketPath>,
) -> (PositionHostOutcome, ScriptedHostIo, FixedNonce) {
    let endpoint = PositionReadEndpoint::parse(ENDPOINT).unwrap();
    let clock = TestClock::standard();
    let mut io = ScriptedHostIo::new();
    let mut tasks = RealTaskRunner::production_d1_b(
        root.store(),
        endpoint.clone(),
        Box::new(rpc.tx_transport()),
        signer_socket.cloned(),
    );
    let mut planner = KlendPlannerAdapter;
    let mut nonce = FixedNonce { calls: 0 };
    let outcome = {
        let mut session = HostPositionSession::new(
            &mut tasks,
            &clock,
            &mut io,
            endpoint,
            Box::new(rpc.read_transport()),
            Box::new(rpc.tx_transport()),
            HostRetryPolicy::standard(),
            Box::new(RecordingSleeper::new()),
            root.store(),
            &mut planner,
            &mut nonce,
        );
        session.run(PositionHostRequest {
            request_id: RequestId(FIXED_REQUEST_ID.to_string()),
            request,
            output_mode: OutputMode::Json,
        })
    };
    (outcome, io, nonce)
}

fn write_token_amount(lookup: &mut BTreeMap<String, Option<ChainAccount>>, amount: u64) {
    let ata = derive_ata(&WalletAddress::parse(WALLET).unwrap(), USDC_MINT);
    let entry = lookup.get_mut(&ata).expect("target ATA account");
    if let Some(account) = entry {
        account.data[64..72].copy_from_slice(&amount.to_le_bytes());
    }
}

#[test]
fn scope_wiring_uses_one_batch_b_values_shared_feed_decode_and_simulation_only() {
    let request = scope_request(PositionMode::Simulate, Some(OBLIGATION));
    let (exploration, batch_lookup, program_accounts) = scope_lookup_pair(1, 10_000_000_000);
    let ata = derive_ata(&WalletAddress::parse(WALLET).unwrap(), USDC_MINT);
    // Ensure the exploration account is actually low while B carries enough.
    let mut exploration = exploration;
    write_token_amount(&mut exploration, 1);
    let mut batch_lookup = batch_lookup;
    write_token_amount(&mut batch_lookup, 10_000_000_000);
    let mut lamports = BTreeMap::new();
    lamports.insert(TARGET_RESERVE.to_string(), 9_876_543u64);
    lamports.insert(ata.clone(), 7_654_321u64);
    let bundle = compute_bundle(&batch_lookup, &program_accounts, &request, &lamports);
    assert_eq!(bundle.planned.usage(), PositionPlanUsage::SimulationOnly);
    assert!(bundle.decode_input.is_some());

    let rpc = ScriptedRpc::empty(ENDPOINT);
    rpc.set_account_lookup(exploration, program_accounts.clone());
    rpc.set_batch_lookup(batch_lookup);
    rpc.set_batch_lamports(lamports);
    push_simulate_script(
        &rpc,
        bundle.planned.plan(),
        &bundle.required,
        FIXED_SLOT,
        FIXED_SLOT,
    );
    let root = TempRoot::new("t35-scope-sim");
    let (outcome, io, nonce) = run_host(&root, &rpc, request, None);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert!(outcome.output_written);
    assert_eq!(io.outputs.len(), 1);
    io.assert_no_prompts();
    let report = outcome.report.as_ref().expect("scope report");
    assert_eq!(report.status(), PositionStatus::Simulated);
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.confirmation_digest().is_none());
    assert!(report.expires_at().is_none());
    assert!(report.warnings().iter().any(|w| w == "SimulationOnly"));
    assert!(nonce.calls >= 1);
    assert!(
        root.snapshot_files().is_empty(),
        "Scope plan never stores a preview"
    );

    assert_eq!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::ReadPositionSnapshot)
            .count(),
        1
    );
    assert_eq!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::ReadPositionBatch)
            .count(),
        1
    );
    assert_eq!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::DescribePositionOracles)
            .count(),
        1
    );
    assert_eq!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::DecodeScopePrices)
            .count(),
        1
    );
    assert_eq!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::PlanPosition)
            .count(),
        1
    );
    assert!(
        outcome
            .task_order
            .contains(&TaskKind::SimulatePositionTransaction)
    );
    let methods = rpc.methods();
    assert!(
        !methods
            .iter()
            .any(|method| method == "getSlot" || method == "getBlockTime")
    );
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "getMultipleAccounts")
            .count(),
        1
    );
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "simulateTransaction")
            .count(),
        1
    );
    assert!(
        !methods
            .iter()
            .any(|method| matches!(method.as_str(), "sendTransaction" | "getSignatureStatuses"))
    );
    rpc.assert_single_endpoint(ENDPOINT);
    let trace = rpc.trace();
    let batch_call = trace
        .iter()
        .find(|entry| entry.method == "getMultipleAccounts")
        .unwrap();
    let addresses = batch_call.params[0].as_array().unwrap();
    assert_eq!(
        addresses
            .iter()
            .filter(|address| address.as_str() == Some(SCOPE_FEED))
            .count(),
        1,
        "the shared feed is requested once in the final batch"
    );
    assert_eq!(
        addresses
            .iter()
            .filter(|address| address.as_str() == Some(TARGET_RESERVE))
            .count(),
        1
    );
    let sim = trace
        .iter()
        .find(|entry| entry.method == "simulateTransaction")
        .unwrap();
    assert_eq!(sim.params[1]["minContextSlot"], FIXED_SLOT);
    // The report contains the B source balance, not the exploration amount.
    let output = &io.outputs[0].content;
    let document: Value = serde_json::from_str(output).unwrap();
    let text = document.to_string();
    assert!(
        text.contains("10000000000"),
        "B source balance must reach the report: {text}"
    );
    assert!(!text.contains("\"sourceBalanceBefore\":\"1\""));
}

#[test]
fn pyth_path_records_describe_but_never_decodes_scope() {
    let request = scope_request(PositionMode::Simulate, Some(OBLIGATION));
    let (lookup, program_accounts) = pyth_lookup(10_000_000_000);
    let lamports = BTreeMap::new();
    let bundle = compute_bundle(&lookup, &program_accounts, &request, &lamports);
    assert_eq!(bundle.planned.usage(), PositionPlanUsage::ExecuteAllowed);
    assert!(bundle.decode_input.is_none());
    let rpc = ScriptedRpc::empty(ENDPOINT);
    rpc.set_account_lookup(lookup, program_accounts);
    push_simulate_script(
        &rpc,
        bundle.planned.plan(),
        &bundle.required,
        FIXED_SLOT,
        FIXED_SLOT,
    );
    let root = TempRoot::new("t35-pyth-nodecode");
    let (outcome, io, _nonce) = run_host(&root, &rpc, request, None);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("pyth report");
    assert_eq!(report.status(), PositionStatus::Simulated);
    assert!(report.confirmation_digest().is_some());
    assert_eq!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::DescribePositionOracles)
            .count(),
        1
    );
    assert!(
        !outcome
            .task_order
            .iter()
            .any(|kind| *kind == TaskKind::DecodeScopePrices),
        "Pyth-only position must not call the Scope decode task"
    );
    let methods = rpc.methods();
    assert!(
        !methods
            .iter()
            .any(|method| method == "getSlot" || method == "getBlockTime")
    );
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "getMultipleAccounts")
            .count(),
        1
    );
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "simulateTransaction")
            .count(),
        1
    );
    rpc.assert_single_endpoint(ENDPOINT);
}

fn program_accounts_body(accounts: &[ChainAccount], slot: u64) -> String {
    let value: Vec<Value> = accounts
        .iter()
        .map(|account| {
            json!({
                "pubkey": account.address.as_str(),
                "account": {
                    "lamports": 1_000_000u64,
                    "owner": account.owner.as_str(),
                    "data": [
                        base64::engine::general_purpose::STANDARD.encode(&account.data),
                        "base64",
                    ],
                    "executable": account.address.as_str() == token_program(),
                    "rentEpoch": 0u64,
                },
            })
        })
        .collect();
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": {"context": {"slot": slot}, "value": value},
    })
    .to_string()
}

#[test]
fn t_greater_than_b_and_blockhash_floor_are_applied_to_compile_fee_and_simulation() {
    let scan_slot = FIXED_SLOT - 5;
    let review_slot = FIXED_SLOT + 3;
    let blockhash_slot = review_slot + 10;
    let request = scope_request(PositionMode::Simulate, None);
    let (lookup, program_accounts) = pyth_lookup(10_000_000_000);
    let lamports = BTreeMap::new();
    let bundle = compute_bundle(&lookup, &program_accounts, &request, &lamports);
    assert_eq!(bundle.planned.usage(), PositionPlanUsage::ExecuteAllowed);

    let root = TempRoot::new("t35-t-floor-newer");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    rpc.set_account_lookup(lookup.clone(), program_accounts.clone());
    rpc.push_http_body(
        "getProgramAccounts",
        200,
        program_accounts_body(&program_accounts, scan_slot),
    );
    rpc.push_http_body(
        "getProgramAccounts",
        200,
        program_accounts_body(&program_accounts, review_slot),
    );
    push_simulate_script(
        &rpc,
        bundle.planned.plan(),
        &bundle.required,
        blockhash_slot,
        blockhash_slot,
    );
    let (outcome, io, _nonce) = run_host(&root, &rpc, request.clone(), None);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("T>B report");
    assert_eq!(
        report.status(),
        PositionStatus::Simulated,
        "{:?}",
        report.error()
    );
    assert!(report.confirmation_digest().is_some());
    let trace = rpc.trace();
    let scans: Vec<&RpcTraceEntry> = trace
        .iter()
        .filter(|entry| entry.method == "getProgramAccounts")
        .collect();
    assert_eq!(scans.len(), 2, "initial scan S and automatic review scan T");
    let blockhash = trace
        .iter()
        .find(|entry| entry.method == "getLatestBlockhash")
        .unwrap();
    assert_eq!(blockhash.params[0]["minContextSlot"], review_slot);
    let fee = trace
        .iter()
        .find(|entry| entry.method == "getFeeForMessage")
        .unwrap();
    assert_eq!(fee.params[1]["minContextSlot"], blockhash_slot);
    let sim = trace
        .iter()
        .find(|entry| entry.method == "simulateTransaction")
        .unwrap();
    assert_eq!(sim.params[1]["minContextSlot"], blockhash_slot);
    assert_eq!(
        trace
            .iter()
            .filter(|entry| entry.method == "getMultipleAccounts")
            .count(),
        1
    );
    assert!(
        !trace
            .iter()
            .any(|entry| entry.method == "getSlot" || entry.method == "getBlockTime")
    );
    rpc.assert_single_endpoint(ENDPOINT);

    // Older blockhash response than T is rejected at the compile floor, with
    // zero simulation, signer, send, status or preview effects.
    let older_root = TempRoot::new("t35-t-floor-older");
    let older_rpc = ScriptedRpc::empty(ENDPOINT);
    older_rpc.set_account_lookup(lookup, program_accounts.clone());
    older_rpc.push_http_body(
        "getProgramAccounts",
        200,
        program_accounts_body(&program_accounts, scan_slot),
    );
    older_rpc.push_http_body(
        "getProgramAccounts",
        200,
        program_accounts_body(&program_accounts, review_slot),
    );
    push_simulate_script(
        &older_rpc,
        bundle.planned.plan(),
        &bundle.required,
        review_slot - 1,
        review_slot - 1,
    );
    let (outcome, io, nonce) = run_host(&older_root, &older_rpc, request, None);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("older blockhash report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.simulation().is_none());
    assert_eq!(nonce.calls, 0);
    let methods = older_rpc.methods();
    assert!(!methods.iter().any(|method| matches!(
        method.as_str(),
        "simulateTransaction" | "sendTransaction" | "getSignatureStatuses"
    )));
    let blockhash = older_rpc
        .trace()
        .into_iter()
        .find(|entry| entry.method == "getLatestBlockhash")
        .unwrap();
    assert_eq!(blockhash.params[0]["minContextSlot"], review_slot);
    assert!(older_root.snapshot_files().is_empty());
    older_rpc.assert_single_endpoint(ENDPOINT);
}

fn assert_contract_failure<T: std::fmt::Debug>(result: PositionTaskResult<T>, label: &str) {
    match result {
        PositionTaskResult::Failed(failure) => assert_eq!(
            failure.error(),
            PositionError::Write {
                code: WriteErrorCode::ContractViolation
            },
            "{label}"
        ),
        other => panic!("{label}: expected contract violation, got {other:?}"),
    }
}

#[test]
fn each_formal_adapter_boundary_checks_its_exact_task_descriptor() {
    let request = scope_request(PositionMode::Simulate, Some(OBLIGATION));
    let (exploration, batch_lookup, program_accounts) =
        scope_lookup_pair(10_000_000_000, 10_000_000_000);
    let lamports = BTreeMap::new();
    let bundle = compute_bundle(&batch_lookup, &program_accounts, &request, &lamports);
    let wrong = PreviewStoreTask::descriptor();
    let mut adapter = KlendPlannerAdapter;
    let mut source =
        FixtureKlendSource::new(batch_lookup.clone(), program_accounts.clone(), FIXED_SLOT);
    let mut batch_source = InMemoryBatchSource {
        lookup: batch_lookup.clone(),
        lamports: BTreeMap::new(),
        slot: FIXED_SLOT,
    };
    let read_input = PositionReadInput::new(request.clone(), None).unwrap();
    assert_contract_failure(
        adapter.plan_position_input(wrong, bundle.planning.clone()),
        "plan descriptor",
    );
    assert_contract_failure(
        adapter.describe_oracles(wrong, &bundle.request, &bundle.snapshot),
        "describe descriptor",
    );
    assert_contract_failure(
        adapter.decode_scope_prices(wrong, bundle.decode_input.clone().unwrap()),
        "decode descriptor",
    );
    assert_contract_failure(
        adapter.read_position_snapshot(
            wrong,
            ReadPositionBatchTask::descriptor(),
            &mut source,
            &mut batch_source,
            read_input.clone(),
            AccountId::new(FIXED_GENESIS_HASH),
            Timestamp::from_millis(FIXED_NOW_MILLIS),
        ),
        "read descriptor",
    );
    assert_contract_failure(
        adapter.read_position_snapshot(
            ReadPositionSnapshotTask::descriptor(),
            wrong,
            &mut source,
            &mut batch_source,
            read_input.clone(),
            AccountId::new(FIXED_GENESIS_HASH),
            Timestamp::from_millis(FIXED_NOW_MILLIS),
        ),
        "batch descriptor",
    );
    assert_contract_failure(
        adapter.simulation_post_accounts(
            wrong,
            bundle.planned.plan(),
            &bundle.snapshot,
            bundle.snapshot.selection_review_slot(),
            Slot(FIXED_SLOT),
        ),
        "simulation post descriptor",
    );

    // Correct descriptors succeed through the same formal adapter boundary.
    let work = match adapter.describe_oracles(
        DescribePositionOraclesTask::descriptor(),
        &bundle.request,
        &bundle.snapshot,
    ) {
        PositionTaskResult::Completed(work) => work,
        PositionTaskResult::Failed(failure) => panic!("describe failed: {failure:?}"),
    };
    let decode_input = match work {
        OracleWork::DecodeScopePrices(input) => input,
        OracleWork::NoExternalDecode => panic!("expected Scope work"),
    };
    let answer = match adapter.decode_scope_prices(DecodeScopeContract::descriptor(), decode_input)
    {
        PositionTaskResult::Completed(answer) => answer,
        PositionTaskResult::Failed(failure) => panic!("decode failed: {failure:?}"),
    };
    assert!(matches!(answer, OracleDecodeAnswer::Decoded(_)));
    let planned = match adapter
        .plan_position_input(PositionPlannerTask::descriptor(), bundle.planning.clone())
    {
        PositionTaskResult::Completed(planned) => planned,
        PositionTaskResult::Failed(failure) => panic!("plan failed: {failure:?}"),
    };
    assert_eq!(planned.usage(), PositionPlanUsage::SimulationOnly);
    match adapter.simulation_post_accounts(
        SimulatePositionTransactionTask::descriptor(),
        bundle.planned.plan(),
        &bundle.snapshot,
        bundle.snapshot.selection_review_slot(),
        Slot(FIXED_SLOT),
    ) {
        PositionTaskResult::Completed((minimum, accounts)) => {
            assert_eq!(minimum, bundle.evidence.minimum_slot());
            assert!(minimum.get() >= FIXED_SLOT);
            assert_eq!(accounts.len(), bundle.required.len());
        }
        PositionTaskResult::Failed(failure) => panic!("post accounts failed: {failure:?}"),
    }

    // Validate descriptor: obtain one real receipt through the Host, then the
    // wrong descriptor is rejected before any evidence comparison.
    let rpc = ScriptedRpc::empty(ENDPOINT);
    rpc.set_account_lookup(exploration, program_accounts);
    rpc.set_batch_lookup(batch_lookup);
    push_simulate_script(
        &rpc,
        bundle.planned.plan(),
        &bundle.required,
        FIXED_SLOT,
        FIXED_SLOT,
    );
    let root = TempRoot::new("t35-descriptor-receipt");
    let (outcome, _io, _nonce) = run_host(&root, &rpc, request, None);
    let receipt = outcome
        .report
        .as_ref()
        .and_then(|report| report.simulation().cloned())
        .expect("simulation receipt");
    assert_contract_failure(
        adapter.validate_simulation(
            wrong,
            bundle.planned.plan(),
            &bundle.snapshot,
            bundle.snapshot.selection_review_slot(),
            Slot(FIXED_SLOT),
            &receipt,
        ),
        "validate descriptor",
    );
}

#[test]
fn scope_decode_failure_converges_to_one_refused_report_with_zero_effects() {
    let request = scope_request(PositionMode::Simulate, Some(OBLIGATION));
    let (exploration, mut batch_lookup, program_accounts) =
        scope_lookup_pair(10_000_000_000, 10_000_000_000);
    // Corrupt the feed discriminator; the batch account is present and the
    // read completes, but the Scope decode task must fail.
    if let Some(Some(feed)) = batch_lookup.get_mut(SCOPE_FEED) {
        feed.data[..8].fill(0);
    }
    let rpc = ScriptedRpc::empty(ENDPOINT);
    rpc.set_account_lookup(exploration, program_accounts);
    rpc.set_batch_lookup(batch_lookup);
    rpc.push_http_json("getGenesisHash", 200, json!(FIXED_GENESIS_HASH));
    let root = TempRoot::new("t35-decode-fail");
    let (outcome, io, nonce) = run_host(&root, &rpc, request, None);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("decode failure report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert!(report.error().is_some());
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.simulation().is_none());
    assert_eq!(nonce.calls, 0);
    assert!(root.snapshot_files().is_empty());
    assert_eq!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::DecodeScopePrices)
            .count(),
        1
    );
    assert_eq!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::PlanPosition)
            .count(),
        1
    );
    let methods = rpc.methods();
    assert!(!methods.iter().any(|method| matches!(
        method.as_str(),
        "simulateTransaction" | "sendTransaction" | "getSignatureStatuses"
    )));
    rpc.assert_single_endpoint(ENDPOINT);
}

#[test]
fn old_valid_confirmation_replanned_with_scope_is_refused_with_zero_effects() {
    let root = TempRoot::new("t35-scope-old-confirm");
    let key = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
    let simulate_request = scope_request(PositionMode::Simulate, Some(OBLIGATION));
    let (pyth_lookup, program_accounts) = pyth_lookup(10_000_000_000);
    let lamports = BTreeMap::new();
    let pyth_bundle = compute_bundle(
        &pyth_lookup,
        &program_accounts,
        &simulate_request,
        &lamports,
    );
    let preview_rpc = ScriptedRpc::empty(ENDPOINT);
    preview_rpc.set_account_lookup(pyth_lookup, program_accounts.clone());
    push_simulate_script(
        &preview_rpc,
        pyth_bundle.planned.plan(),
        &pyth_bundle.required,
        FIXED_SLOT,
        FIXED_SLOT,
    );
    let (preview_outcome, _io, _nonce) = run_host(&root, &preview_rpc, simulate_request, None);
    assert_eq!(
        preview_outcome.status,
        HostStatus::Reported,
        "{:?}",
        preview_outcome.errors
    );
    let report = preview_outcome.report.as_ref().expect("preview report");
    assert_eq!(report.status(), PositionStatus::Simulated);
    let digest: ConfirmationDigest = report.confirmation_digest().expect("preview digest");
    let files_before = root.snapshot_files();
    assert!(!files_before.is_empty());

    let (exploration, batch_lookup, program_accounts) =
        scope_lookup_pair(10_000_000_000, 10_000_000_000);
    let execute_rpc = ScriptedRpc::empty(ENDPOINT);
    execute_rpc.set_account_lookup(exploration, program_accounts);
    execute_rpc.set_batch_lookup(batch_lookup);
    execute_rpc.push_http_json("getGenesisHash", 200, json!(FIXED_GENESIS_HASH));
    let execute_request = scope_request(PositionMode::Execute(digest), Some(OBLIGATION));
    let socket = signer.socket_path();
    let (execute_outcome, io, nonce) =
        run_host(&root, &execute_rpc, execute_request, Some(&socket));
    assert_eq!(
        execute_outcome.status,
        HostStatus::Reported,
        "{:?}",
        execute_outcome.errors
    );
    assert_eq!(io.outputs.len(), 1);
    let report = execute_outcome.report.as_ref().expect("execute report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.error(), Some(PositionError::ExecutionDisabled));
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.simulation().is_none());
    assert_eq!(nonce.calls, 0);
    assert_eq!(root.snapshot_files().len(), files_before.len());
    signer.assert_zero_contact();
    assert!(signer.requests().is_empty());
    let methods = execute_rpc.methods();
    assert!(!methods.iter().any(|method| matches!(
        method.as_str(),
        "simulateTransaction" | "sendTransaction" | "getSignatureStatuses" | "getLatestBlockhash"
    )));
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "getMultipleAccounts")
            .count(),
        1
    );
    execute_rpc.assert_single_endpoint(ENDPOINT);
}

#[test]
fn batch_transient_failures_retry_same_endpoint_but_refusals_do_not() {
    let request = scope_request(PositionMode::Simulate, Some(OBLIGATION));
    let (lookup, program_accounts) = pyth_lookup(10_000_000_000);
    let lamports = BTreeMap::new();
    let bundle = compute_bundle(&lookup, &program_accounts, &request, &lamports);
    let root = TempRoot::new("t35-batch-retry");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    rpc.set_account_lookup(lookup.clone(), program_accounts.clone());
    rpc.push_http_body("getMultipleAccounts", 429, "{}");
    push_simulate_script(
        &rpc,
        bundle.planned.plan(),
        &bundle.required,
        FIXED_SLOT,
        FIXED_SLOT,
    );
    let (outcome, _io, _nonce) = run_host(&root, &rpc, request.clone(), None);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(
        outcome.report.as_ref().map(|report| report.status()),
        Some(PositionStatus::Simulated)
    );
    let methods = rpc.methods();
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "getMultipleAccounts")
            .count(),
        2
    );
    rpc.assert_single_endpoint(ENDPOINT);

    let refused_root = TempRoot::new("t35-batch-refused");
    let refused_rpc = ScriptedRpc::empty(ENDPOINT);
    refused_rpc.set_account_lookup(lookup, program_accounts);
    refused_rpc.push_http_body("getMultipleAccounts", 400, "{}");
    refused_rpc.push_http_json("getGenesisHash", 200, json!(FIXED_GENESIS_HASH));
    let (outcome, _io, nonce) = run_host(&refused_root, &refused_rpc, request, None);
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.as_ref().expect("refused batch report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.submitted(), Some(false));
    assert!(report.simulation().is_none());
    assert_eq!(nonce.calls, 0);
    let methods = refused_rpc.methods();
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "getMultipleAccounts")
            .count(),
        1
    );
    assert!(!methods.iter().any(|method| matches!(
        method.as_str(),
        "simulateTransaction" | "sendTransaction" | "getSignatureStatuses"
    )));
    assert!(refused_root.snapshot_files().is_empty());
    refused_rpc.assert_single_endpoint(ENDPOINT);
}

#[test]
fn production_cli_entry_scope_default_and_simulate_only_exit_zero_without_preview() {
    let (exploration, batch_lookup, program_accounts) =
        scope_lookup_pair(10_000_000_000, 10_000_000_000);
    let request = scope_request(PositionMode::Simulate, Some(OBLIGATION));
    let lamports = BTreeMap::new();
    let bundle = compute_bundle(&batch_lookup, &program_accounts, &request, &lamports);
    for simulate_only in [false, true] {
        let root = TempRoot::new(if simulate_only {
            "t35-cli-scope-simonly"
        } else {
            "t35-cli-scope-default"
        });
        let rpc = ScriptedRpc::empty(ENDPOINT);
        rpc.set_account_lookup(exploration.clone(), program_accounts.clone());
        rpc.set_batch_lookup(batch_lookup.clone());
        push_simulate_script(
            &rpc,
            bundle.planned.plan(),
            &bundle.required,
            FIXED_SLOT,
            FIXED_SLOT,
        );
        let mut argv = vec![
            "deposit-collateral".to_string(),
            "--market".to_string(),
            MARKET.to_string(),
            "--reserve".to_string(),
            TARGET_RESERVE.to_string(),
            "--obligation".to_string(),
            OBLIGATION.to_string(),
            "--wallet".to_string(),
            WALLET.to_string(),
            "--liquidity-base-units".to_string(),
            "1000".to_string(),
            "--rpc-url".to_string(),
            ENDPOINT.to_string(),
            "--json".to_string(),
        ];
        if simulate_only {
            argv.push("--simulate-only".to_string());
        }
        let clock = TestClock::standard();
        let mut io = ScriptedHostIo::new();
        let terminal = run_production_with(
            &argv,
            None,
            None,
            ProductionHostDependencies {
                clock: &clock,
                io: &mut io,
                read_transport: Box::new(rpc.read_transport()),
                tx_transport: Box::new(rpc.tx_transport()),
                execution_write_transport: Box::new(rpc.tx_transport()),
                retry_policy: HostRetryPolicy::standard(),
                sleeper: Box::new(RecordingSleeper::new()),
                store: root.store(),
            },
        );
        let outcome = match terminal {
            CliTerminal::Hosted(outcome) => outcome,
            CliTerminal::Exit {
                code,
                stdout,
                stderr,
            } => panic!("expected hosted outcome, got exit {code} stdout={stdout} stderr={stderr}"),
        };
        assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
        assert_eq!(hosted_exit_code(&outcome), 0);
        assert_eq!(io.outputs.len(), 1);
        io.assert_no_prompts();
        let report = outcome.report.as_ref().expect("scope cli report");
        assert_eq!(report.status(), PositionStatus::Simulated);
        assert_eq!(report.submitted(), Some(false));
        assert!(report.signature().is_none());
        assert!(report.confirmation_digest().is_none());
        assert!(report.expires_at().is_none());
        assert!(report.warnings().iter().any(|w| w == "SimulationOnly"));
        assert!(root.snapshot_files().is_empty());
        let methods = rpc.methods();
        assert_eq!(
            methods
                .iter()
                .filter(|method| method.as_str() == "simulateTransaction")
                .count(),
            1
        );
        assert_eq!(
            methods
                .iter()
                .filter(|method| method.as_str() == "getMultipleAccounts")
                .count(),
            1
        );
        assert!(
            !methods.iter().any(|method| matches!(
                method.as_str(),
                "sendTransaction" | "getSignatureStatuses"
            ))
        );
        rpc.assert_single_endpoint(ENDPOINT);
    }
}
