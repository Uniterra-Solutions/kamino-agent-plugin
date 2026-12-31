//! T12 Host v2 position simulation flow and effect isolation tests.
//!
//! Counterexamples come first: the default HostTasks execution port refuses,
//! an unauthorized execute request stops before compile/sign/send, a planner
//! failure or mismatched plan halts advancement, an over-limit fee stops
//! before simulation, a broken preview store yields no usable digest, and the
//! legacy read path never activates position tasks. Positive evidence then
//! runs one scripted planner end to end through the injected read/transaction
//! transports, clock, nonce, store and planner, checks one output, the exact
//! RPC request shapes and the persisted preview record.

mod position_support;

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use base64::Engine as _;
use serde_json::{Value, json};
use uniclaviger_component_task_contract::contracts::{
    PositionPlannerTask, PreviewStoreTask, TaskContract, TaskDescriptor, TaskKind,
};
use uniclaviger_component_write_transaction::PositionExecutionAuthority;
use uniclaviger_data::contracts::{OutputMode, ProcessResult};
use uniclaviger_data::position::{
    PlannedPosition, PositionError, PositionFailure, PositionPlan, PositionPlanUsage,
    PositionPlanningInput, PositionRequest, PositionSnapshot, PositionStatus, PositionTaskResult,
    PreviewState,
};
use uniclaviger_data::shapes::{AccountId, RequestId, Revision, Scope, Timestamp, WalletAddress};
use uniclaviger_data::signer::{SignMessageRequest, SignedMessage};
use uniclaviger_data::write::{
    ConfirmationDigest, MessageDigest, SignatureBytes, SignedTransaction, SignerPublicKey,
    UnsignedMessage,
};
use uniclaviger_host::{
    Host, HostCommand, HostConfig, HostPositionSession, HostRequest, HostRetryPolicy, HostStatus,
    HostTasks, PositionHostRequest, PositionNonceSource, PositionPlannerPort, RealTaskRunner,
};
use uniclaviger_rpc::{PositionReadEndpoint, PositionReadResultClass, PositionReadTask};
use uniclaviger_store::PreviewStoreTask as StorePreviewTask;
use uniclaviger_terminal::PositionReportProjectionTask;

use position_support::rpc::{scripted_observed_snapshot, scripted_post_accounts};
use position_support::*;

const ENDPOINT: &str = "https://rpc.position-harness.invalid/rpc";
const FIXTURE_NONCE: &str = "nonce_01-AbC";

fn fixture_vector() -> Value {
    let path = fixture_path("transactions/position-digest.json");
    let root: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    root["vectors"][0].clone()
}

fn fixture_plan() -> PositionPlan {
    serde_json::from_value(fixture_vector()["plan"].clone()).unwrap()
}

/// Digest-vector plan is a canonical payload fixture; for compile/simulate
/// tests use the same addresses, quote, risk and policy with a compile-valid
/// single-instruction skeleton (unique signer flags per account).
fn compilable_plan() -> PositionPlan {
    let vector = fixture_vector();
    let mut value = vector["plan"].clone();
    let wallet = value["wallet"].clone();
    let market = value["market"].clone();
    let obligation = value["obligation"].clone();
    let reserve = value["reserve"].clone();
    let mint = value["liquidityMint"].clone();
    value["instructions"] = json!([
        {
            "kind": "compute_budget",
            "program_id": "ComputeBudget111111111111111111111111111111",
            "accounts": [],
            "data": [2, 64, 66, 15, 0],
        },
        {
            "kind": "repay_v2",
            "program_id": KLEND_PROGRAM_ID,
            "accounts": [
                {"address": wallet, "is_signer": true, "is_writable": true},
                {"address": obligation, "is_signer": false, "is_writable": true},
                {"address": market, "is_signer": false, "is_writable": false},
                {"address": reserve, "is_signer": false, "is_writable": true},
                {"address": mint, "is_signer": false, "is_writable": false},
            ],
            "data": [116, 174, 213, 76, 180, 53, 210, 144, 40, 0, 0, 0, 0, 0, 0, 0],
        },
    ]);
    serde_json::from_value(value).unwrap()
}

fn request_for(
    plan: &PositionPlan,
    wallet: Option<WalletAddress>,
    mode: uniclaviger_data::position::PositionMode,
) -> PositionRequest {
    PositionRequest::new(
        plan.scope().clone(),
        wallet,
        plan.market().clone(),
        plan.obligation().cloned(),
        plan.reserve().clone(),
        plan.action(),
        mode,
    )
    .unwrap()
}

fn batch_addresses(plan: &PositionPlan) -> Vec<AccountId> {
    let mut out = Vec::new();
    for address in [
        plan.market().clone(),
        plan.reserve().clone(),
        plan.obligation().cloned().unwrap(),
    ] {
        if !out.contains(&address) {
            out.push(address);
        }
    }
    out
}

fn before_account_json(plan: &PositionPlan) -> Vec<Value> {
    batch_addresses(plan)
        .iter()
        .enumerate()
        .map(|(index, _)| {
            json!({
                "lamports": 7_000u64 + index as u64,
                "owner": KLEND_PROGRAM_ID,
                "data": ["AQ==", "base64"],
                "executable": false,
                "rentEpoch": 0u64,
            })
        })
        .collect()
}

fn after_account_json(plan: &PositionPlan) -> Vec<Value> {
    batch_addresses(plan)
        .iter()
        .enumerate()
        .map(|(index, _)| {
            json!({
                "lamports": 8_000u64 + index as u64,
                "owner": KLEND_PROGRAM_ID,
                "data": ["Ag==", "base64"],
                "executable": false,
                "rentEpoch": 0u64,
            })
        })
        .collect()
}

fn push_read_responses(rpc: &ScriptedRpc, _plan: &PositionPlan) {
    rpc.push_http_json("getGenesisHash", 200, json!(FIXED_GENESIS_HASH));
}

fn push_full_happy_script(rpc: &ScriptedRpc, plan: &PositionPlan, fee: u64, rent: u64) {
    push_read_responses(rpc, plan);
    rpc.push_http_json(
        "getLatestBlockhash",
        200,
        json!({
            "context": {"slot": FIXED_SLOT},
            "value": {
                "blockhash": FIXED_BLOCKHASH,
                "lastValidBlockHeight": FIXED_LAST_VALID_BLOCK_HEIGHT,
            },
        }),
    );
    rpc.push_http_json(
        "getFeeForMessage",
        200,
        json!({"context": {"slot": FIXED_SLOT}, "value": fee}),
    );
    rpc.push_http_json("getMinimumBalanceForRentExemption", 200, json!(rent));
    rpc.push_http_json(
        "simulateTransaction",
        200,
        json!({
            "context": {"slot": FIXED_SLOT},
            "value": {
                "err": null,
                "logs": [],
                "unitsConsumed": 12345u64,
                "accounts": after_account_json(plan),
            },
        }),
    );
}

#[derive(Default)]
struct PlannerLog {
    descriptors: Vec<uniclaviger_component_task_contract::contracts::TaskDescriptor>,
    requests: Vec<PositionRequest>,
    snapshots: Vec<PositionSnapshot>,
}

struct ScriptedPlanner {
    plan: PositionPlan,
    failure: Option<PositionError>,
    log: Rc<RefCell<PlannerLog>>,
}

impl ScriptedPlanner {
    fn new(plan: PositionPlan) -> Self {
        Self {
            plan,
            failure: None,
            log: Rc::new(RefCell::new(PlannerLog::default())),
        }
    }

    fn failing(plan: PositionPlan) -> Self {
        Self {
            plan,
            failure: Some(PositionError::Write {
                code: uniclaviger_data::write::WriteErrorCode::ContractViolation,
            }),
            log: Rc::new(RefCell::new(PlannerLog::default())),
        }
    }

    fn log(&self) -> Rc<RefCell<PlannerLog>> {
        Rc::clone(&self.log)
    }
}

impl PositionPlannerPort for ScriptedPlanner {
    fn describe_prices(
        &mut self,
        task: TaskDescriptor,
        request: &PositionRequest,
        snapshot: &PositionSnapshot,
    ) -> PositionTaskResult<uniclaviger_data::oracle::PriceDemand> {
        scripted_describe_prices(task, request, snapshot)
    }

    fn decode_scope_prices(
        &mut self,
        task: TaskDescriptor,
        input: uniclaviger_data::oracle::OracleDecodeInput,
    ) -> PositionTaskResult<uniclaviger_data::oracle::OracleDecodeAnswer> {
        scripted_decode_scope_prices(task, input)
    }
    fn plan_position_input(
        &mut self,
        task: TaskDescriptor,
        input: PositionPlanningInput,
    ) -> PositionTaskResult<PlannedPosition> {
        assert_eq!(task, PositionPlannerTask::descriptor());
        {
            let mut log = self.log.borrow_mut();
            log.descriptors.push(task);
            log.requests.push(input.request().clone());
            log.snapshots.push(input.snapshot().clone());
        }
        if let Some(error) = self.failure {
            return PositionTaskResult::Failed(PositionFailure::new(error));
        }
        PositionTaskResult::Completed(PlannedPosition::new(
            self.plan.clone(),
            PositionPlanUsage::ExecuteAllowed,
        ))
    }

    fn read_position_snapshot(
        &mut self,
        _task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
        _source: &mut dyn uniclaviger_klend::KlendAccountSource,
        _batch: &mut dyn FnMut(
            uniclaviger_data::position::PositionBatchInput,
        )
            -> PositionTaskResult<uniclaviger_data::position::ObservedBatch>,
        _input: uniclaviger_data::position::PositionReadInput,
        genesis_hash: AccountId,
        observed_at: Timestamp,
    ) -> PositionTaskResult<PositionSnapshot> {
        PositionTaskResult::Completed(scripted_observed_snapshot(
            &self.plan,
            genesis_hash,
            None,
            observed_at,
        ))
    }

    fn simulation_post_accounts(
        &mut self,
        _task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
        _plan: &PositionPlan,
        snapshot: &PositionSnapshot,
        _selection_review_slot: Option<uniclaviger_data::shapes::Slot>,
        _blockhash_context_slot: uniclaviger_data::shapes::Slot,
    ) -> PositionTaskResult<(
        uniclaviger_data::shapes::Slot,
        Vec<uniclaviger_data::position::PositionAccountSnapshot>,
    )> {
        PositionTaskResult::Completed(scripted_post_accounts(snapshot))
    }

    fn validate_simulation(
        &mut self,
        _task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
        _plan: &PositionPlan,
        _snapshot: &PositionSnapshot,
        _selection_review_slot: Option<uniclaviger_data::shapes::Slot>,
        _blockhash_context_slot: uniclaviger_data::shapes::Slot,
        receipt: &uniclaviger_data::position::SimulationReceipt,
    ) -> PositionTaskResult<uniclaviger_data::position::SimulationReceipt> {
        PositionTaskResult::Completed(receipt.clone())
    }
}

struct FixedNonce {
    value: String,
    calls: usize,
}

impl FixedNonce {
    fn fixture() -> Self {
        Self {
            value: FIXTURE_NONCE.to_string(),
            calls: 0,
        }
    }
}

impl PositionNonceSource for FixedNonce {
    fn next_nonce(&mut self, now: Timestamp) -> String {
        assert_eq!(now.as_millis(), FIXED_NOW_MILLIS);
        self.calls += 1;
        self.value.clone()
    }
}

fn run_session(
    root: &TempRoot,
    rpc: ScriptedRpc,
    request: PositionRequest,
    output_mode: OutputMode,
    planner: &mut ScriptedPlanner,
) -> (
    uniclaviger_host::PositionHostOutcome,
    ScriptedHostIo,
    FixedNonce,
) {
    let clock = TestClock::standard();
    run_session_with_clock(root, rpc, request, output_mode, planner, &clock)
}

fn run_session_with_clock(
    root: &TempRoot,
    rpc: ScriptedRpc,
    request: PositionRequest,
    output_mode: OutputMode,
    planner: &mut ScriptedPlanner,
    clock: &TestClock,
) -> (
    uniclaviger_host::PositionHostOutcome,
    ScriptedHostIo,
    FixedNonce,
) {
    let endpoint = PositionReadEndpoint::parse(rpc.endpoint()).unwrap();
    let mut io = ScriptedHostIo::new();
    let mut tasks = RealTaskRunner::offline(root.store());
    let mut nonce = FixedNonce::fixture();
    let outcome = {
        let mut session = HostPositionSession::new(
            &mut tasks,
            clock,
            &mut io,
            endpoint,
            Box::new(rpc.read_transport()),
            Box::new(rpc.tx_transport()),
            HostRetryPolicy::standard(),
            Box::new(RecordingSleeper::new()),
            root.store(),
            planner,
            &mut nonce,
        );
        session.run(PositionHostRequest {
            request,
            request_id: RequestId(FIXED_REQUEST_ID.to_string()),
            output_mode,
        })
    };
    (outcome, io, nonce)
}

// ------------------------------ negative cases first ----------------------

#[test]
fn default_host_tasks_execution_port_refuses_every_effect() {
    let root = TempRoot::new("pos-default-deny");
    let mut tasks = RealTaskRunner::offline(root.store());
    assert_eq!(
        HostTasks::position_execution_authority(&mut tasks),
        PositionExecutionAuthority::Disabled
    );
    let digest = ConfirmationDigest::from_bytes([0x11; 32]);
    let now = Timestamp::from_millis(FIXED_NOW_MILLIS);
    let message = UnsignedMessage::new(vec![0x80, 1, 2, 3]).unwrap();
    let signature = SignatureBytes::from_bytes([0x22; 64]);
    let key = SignerPublicKey::from_bytes([0x33; 32]);
    let signer_request = SignMessageRequest::new(
        RequestId(FIXED_REQUEST_ID.to_string()),
        message.bytes().to_vec(),
        MessageDigest::from_bytes([0x44; 32]),
        uniclaviger_data::shapes::Network::MainnetBeta,
        "context",
    )
    .unwrap();
    let signed_message = SignedMessage::new(
        RequestId(FIXED_REQUEST_ID.to_string()),
        signature,
        key.clone(),
    )
    .unwrap();
    let signed = SignedTransaction::new(
        vec![1u8; 100],
        signature,
        MessageDigest::from_bytes([0x44; 32]),
    )
    .unwrap();
    assert_eq!(
        HostTasks::position_load_preview(&mut tasks, PreviewStoreTask::descriptor(), digest, now,)
            .unwrap_err(),
        PositionError::ExecutionDisabled
    );
    assert_eq!(
        HostTasks::position_claim_preview(
            &mut tasks,
            PreviewStoreTask::descriptor(),
            digest,
            Revision::INITIAL,
            now,
        )
        .unwrap_err(),
        PositionError::ExecutionDisabled
    );
    assert_eq!(
        HostTasks::position_signer_identity(&mut tasks, SignMessageTaskDescriptor::get())
            .unwrap_err(),
        PositionError::ExecutionDisabled
    );
    assert_eq!(
        HostTasks::position_signer_request(
            &mut tasks,
            SignMessageTaskDescriptor::get(),
            (
                message.clone(),
                RequestId(FIXED_REQUEST_ID.to_string()),
                "context".to_string(),
            )
        )
        .unwrap_err(),
        PositionError::ExecutionDisabled
    );
    assert_eq!(
        HostTasks::position_sign_message(
            &mut tasks,
            SignMessageTaskDescriptor::get(),
            signer_request,
            &key,
        )
        .unwrap_err(),
        PositionError::ExecutionDisabled
    );
    assert_eq!(
        HostTasks::position_assemble_signed(
            &mut tasks,
            SignMessageTaskDescriptor::get(),
            &message,
            &signed_message,
        )
        .unwrap_err(),
        PositionError::ExecutionDisabled
    );
    assert_eq!(
        HostTasks::position_record_signature(
            &mut tasks,
            PreviewStoreTask::descriptor(),
            digest,
            Revision::INITIAL,
            signature,
            uniclaviger_store::PreviewSignatureStage::SignedVerified,
            now,
        )
        .unwrap_err(),
        PositionError::ExecutionDisabled
    );
    assert_eq!(
        HostTasks::position_broadcast(&mut tasks, SignMessageTaskDescriptor::get(), &signed)
            .unwrap_err(),
        PositionError::ExecutionDisabled
    );
    assert_eq!(
        HostTasks::position_resend(&mut tasks, SignMessageTaskDescriptor::get(), &signed)
            .unwrap_err(),
        PositionError::ExecutionDisabled
    );
    assert_eq!(
        HostTasks::position_signature_status(
            &mut tasks,
            SignMessageTaskDescriptor::get(),
            &signature
        )
        .unwrap_err(),
        PositionError::ExecutionDisabled
    );
    assert_eq!(
        HostTasks::position_block_height(&mut tasks, SignMessageTaskDescriptor::get()).unwrap_err(),
        PositionError::ExecutionDisabled
    );
    assert!(
        root.snapshot_files().is_empty(),
        "default refusal wrote nothing"
    );
}

// Small helper alias so the test names the declared descriptor kind without
// exposing any extra production surface.
struct SignMessageTaskDescriptor;
impl SignMessageTaskDescriptor {
    fn get() -> uniclaviger_component_task_contract::contracts::TaskDescriptor {
        uniclaviger_component_task_contract::contracts::SignMessageTask::descriptor()
    }
}

#[test]
fn unauthorized_execute_stops_before_compile_sign_store_and_outputs_once() {
    let root = TempRoot::new("pos-execute-denied");
    let plan = fixture_plan();
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_read_responses(&rpc, &plan);
    let request = request_for(
        &plan,
        Some(plan.wallet().clone()),
        uniclaviger_data::position::PositionMode::Execute(ConfirmationDigest::from_bytes(
            [0x5a; 32],
        )),
    );
    let mut planner = ScriptedPlanner::new(plan.clone());
    let (outcome, io, nonce) =
        run_session(&root, rpc.clone(), request, OutputMode::Json, &mut planner);
    assert_eq!(outcome.status, HostStatus::Reported);
    assert!(outcome.output_written);
    assert_eq!(io.outputs.len(), 1);
    io.assert_no_prompts();
    let report = outcome.report.as_ref().expect("refusal report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.error(), Some(PositionError::ExecutionDisabled));
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.confirmation_digest().is_none());
    assert_eq!(nonce.calls, 0);
    assert_eq!(outcome.task_order, vec![TaskKind::ProjectPositionOutput]);
    assert!(
        rpc.methods().is_empty(),
        "policy early refusal reads no chain"
    );
    rpc.assert_single_endpoint(ENDPOINT);
    assert!(rpc.sent_transaction_bytes().is_empty());
    assert!(
        root.snapshot_files()
            .iter()
            .all(|entry| !entry.relative_path.contains("position-previews")),
        "denied execute must not create a preview record"
    );
}

#[test]
fn planner_failure_stops_before_tx_transport_or_store() {
    let root = TempRoot::new("pos-planner-fail");
    let plan = fixture_plan();
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_read_responses(&rpc, &plan);
    let request = request_for(
        &plan,
        Some(plan.wallet().clone()),
        uniclaviger_data::position::PositionMode::Simulate,
    );
    let mut planner = ScriptedPlanner::failing(plan.clone());
    let (outcome, io, nonce) =
        run_session(&root, rpc.clone(), request, OutputMode::Json, &mut planner);
    assert_eq!(outcome.status, HostStatus::Reported);
    assert!(outcome.output_written);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("sealed refusal report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(
        report.error(),
        Some(PositionError::Write {
            code: uniclaviger_data::write::WriteErrorCode::ContractViolation
        })
    );
    assert_eq!(nonce.calls, 0);
    assert!(!outcome.errors.is_empty());
    assert_eq!(
        outcome.task_order,
        vec![
            TaskKind::ReadPositionSnapshot,
            TaskKind::DescribePrices,
            TaskKind::PlanPosition,
            TaskKind::ProjectPositionOutput,
        ]
    );
    assert_eq!(rpc.methods(), vec!["getGenesisHash"]);
    rpc.assert_single_endpoint(ENDPOINT);
    assert!(rpc.sent_transaction_bytes().is_empty());
    assert!(root.snapshot_files().is_empty());
}

#[test]
fn mismatched_plan_action_fails_through_the_decision_machine_with_zero_tx_calls() {
    let root = TempRoot::new("pos-plan-mismatch");
    let plan = compilable_plan();
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_read_responses(&rpc, &plan);
    let request = PositionRequest::new(
        plan.scope().clone(),
        Some(plan.wallet().clone()),
        plan.market().clone(),
        plan.obligation().cloned(),
        plan.reserve().clone(),
        uniclaviger_data::position::PositionAction::repay(41).unwrap(),
        uniclaviger_data::position::PositionMode::Simulate,
    )
    .unwrap();
    let mut planner = ScriptedPlanner::new(plan.clone());
    let (outcome, io, nonce) =
        run_session(&root, rpc.clone(), request, OutputMode::Json, &mut planner);
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().unwrap();
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert_eq!(nonce.calls, 0);
    assert_eq!(
        outcome.task_order,
        vec![
            TaskKind::ReadPositionSnapshot,
            TaskKind::DescribePrices,
            TaskKind::PlanPosition,
            TaskKind::ProjectPositionOutput,
        ]
    );
    assert_eq!(rpc.methods(), vec!["getGenesisHash"]);
    assert!(root.snapshot_files().is_empty());
}

#[test]
fn fee_above_limit_stops_before_rent_simulation_and_store() {
    let root = TempRoot::new("pos-fee-fail");
    let plan = compilable_plan();
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_read_responses(&rpc, &plan);
    rpc.push_http_json(
        "getLatestBlockhash",
        200,
        json!({
            "context": {"slot": FIXED_SLOT},
            "value": {
                "blockhash": FIXED_BLOCKHASH,
                "lastValidBlockHeight": FIXED_LAST_VALID_BLOCK_HEIGHT,
            },
        }),
    );
    rpc.push_http_json(
        "getFeeForMessage",
        200,
        json!({"context": {"slot": FIXED_SLOT}, "value": 5_001u64}),
    );
    let request = request_for(
        &plan,
        Some(plan.wallet().clone()),
        uniclaviger_data::position::PositionMode::Simulate,
    );
    let mut planner = ScriptedPlanner::new(plan.clone());
    let (outcome, io, nonce) =
        run_session(&root, rpc.clone(), request, OutputMode::Json, &mut planner);
    assert_eq!(outcome.status, HostStatus::Reported);
    assert!(outcome.output_written);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("sealed refusal report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.error(), Some(PositionError::FeeExceeded));
    assert_eq!(nonce.calls, 0);
    assert_eq!(
        outcome.task_order,
        vec![
            TaskKind::ReadPositionSnapshot,
            TaskKind::DescribePrices,
            TaskKind::PlanPosition,
            TaskKind::CompilePositionPlan,
            TaskKind::QuotePositionFee,
            TaskKind::ProjectPositionOutput,
        ]
    );
    assert_eq!(
        rpc.methods(),
        vec!["getGenesisHash", "getLatestBlockhash", "getFeeForMessage",]
    );
    rpc.assert_single_endpoint(ENDPOINT);
    assert!(root.snapshot_files().is_empty());
}

#[test]
fn preview_store_failure_reports_simulated_with_no_usable_digest() {
    let root = TempRoot::new("pos-store-fail");
    // A regular file where the preview namespace directory belongs makes the
    // exclusive store fail without creating any digest-addressed record.
    root.write_file("position-previews", b"blocked");
    let plan = compilable_plan();
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_full_happy_script(&rpc, &plan, 5_000, 2_000_000);
    let request = request_for(
        &plan,
        Some(plan.wallet().clone()),
        uniclaviger_data::position::PositionMode::Simulate,
    );
    let mut planner = ScriptedPlanner::new(plan.clone());
    let (outcome, io, _nonce) =
        run_session(&root, rpc.clone(), request, OutputMode::Text, &mut planner);
    assert_eq!(outcome.status, HostStatus::Reported);
    assert!(outcome.output_written);
    assert_eq!(io.outputs.len(), 1);
    assert_eq!(io.outputs[0].mode, OutputMode::Text);
    let report = outcome.report.as_ref().unwrap();
    assert_eq!(report.status(), PositionStatus::Simulated);
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.confirmation_digest().is_none());
    assert!(report.expires_at().is_none());
    assert!(report.simulation().is_some());
    assert!(
        report
            .warnings()
            .iter()
            .any(|warning| warning == "PreviewUnavailable")
    );
    assert!(
        report
            .next_action()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .contains("storage")
    );
    assert!(outcome.task_order.contains(&TaskKind::PreviewStore));
    assert!(
        outcome
            .task_order
            .contains(&TaskKind::ProjectPositionOutput)
    );
    let files = root.snapshot_files();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].relative_path, "position-previews");
    assert!(
        files
            .iter()
            .all(|entry| !entry.relative_path.ends_with(".json")),
        "store failure must not leave a digest record"
    );
}

#[test]
fn read_path_never_activates_position_tasks() {
    let root = TempRoot::new("pos-read-path");
    let mut tasks = RealTaskRunner::offline(root.store());
    let clock = TestClock::scripted([FIXED_NOW_MILLIS]);
    let mut io = ScriptedHostIo::new();
    let request = HostRequest {
        request_id: RequestId("req-read-path".to_string()),
        scope: Scope::new("default", uniclaviger_data::shapes::Network::MainnetBeta),
        command: HostCommand::View,
        mode: OutputMode::Json,
    };
    let outcome = {
        let mut host = Host::new(&mut tasks, &clock, &mut io, HostConfig::standard());
        host.run(request)
    };
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(io.outputs.len(), 1);
    assert_eq!(clock.reads(), 1, "one logical Host event reads now once");
    let forbidden = [
        TaskKind::ReadPositionSnapshot,
        TaskKind::DescribePrices,
        TaskKind::PlanPosition,
        TaskKind::CompilePositionPlan,
        TaskKind::SimulatePositionTransaction,
        TaskKind::QuotePositionFee,
        TaskKind::QuotePositionRent,
        TaskKind::ReadPositionBlockHeight,
        TaskKind::PreviewStore,
        TaskKind::ConfirmPositionIntent,
        TaskKind::PrepareSignRequest,
        TaskKind::CheckPositionSignatureStatus,
        TaskKind::ProjectPositionOutput,
    ];
    for kind in &outcome.task_order {
        assert!(
            !forbidden.contains(kind),
            "read path activated position task {kind:?}"
        );
    }
}

// ------------------------------ positive evidence -------------------------

#[test]
fn position_session_reads_runtime_now_once_and_uses_same_value_everywhere() {
    let root = TempRoot::new("pos-single-now");
    let plan = fixture_plan();
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_read_responses(&rpc, &plan);
    let request = request_for(
        &plan,
        Some(plan.wallet().clone()),
        uniclaviger_data::position::PositionMode::Simulate,
    );
    let mut planner = ScriptedPlanner::failing(plan.clone());
    let log = planner.log();
    let clock = TestClock::scripted([FIXED_NOW_MILLIS]);
    let (outcome, io, _nonce) =
        run_session_with_clock(&root, rpc, request, OutputMode::Json, &mut planner, &clock);
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(io.outputs.len(), 1);
    assert_eq!(
        clock.reads(),
        1,
        "a position session event reads the runtime clock once"
    );
    let log = log.borrow();
    assert_eq!(
        log.snapshots[0].chain().observed_at(),
        Timestamp::from_millis(FIXED_NOW_MILLIS)
    );
}

#[test]
fn scripted_planner_runs_read_fee_rent_simulation_store_and_single_output() {
    let root = TempRoot::new("pos-flow");
    let plan = compilable_plan();
    let bound_wallet = plan.wallet().clone();
    let scope = plan.scope().clone();
    assert!(matches!(
        bind_wallet(&root, &scope, Revision::INITIAL, &bound_wallet),
        uniclaviger_data::contracts::StoreWriteResult::Applied(_)
    ));
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_full_happy_script(&rpc, &plan, 5_000, 2_000_000);
    // Request has no wallet: the Host must read the binding once and use it.
    let request = request_for(
        &plan,
        None,
        uniclaviger_data::position::PositionMode::Simulate,
    );
    let mut planner = ScriptedPlanner::new(plan.clone());
    let log = planner.log();
    let (outcome, io, nonce) = run_session(
        &root,
        rpc.clone(),
        request.clone(),
        OutputMode::Json,
        &mut planner,
    );

    assert_eq!(outcome.status, HostStatus::Reported);
    assert!(outcome.output_written);
    assert_eq!(io.outputs.len(), 1, "exactly one rendered document");
    assert_eq!(outcome.rendered.as_ref(), Some(&io.outputs[0]));
    io.assert_no_prompts();
    assert_eq!(nonce.calls, 1);
    assert!(outcome.errors.is_empty());
    assert!(outcome.contract_errors.is_empty());
    assert_eq!(
        outcome.acquired_resources.len(),
        outcome.released_resources.len(),
        "every acquired resource must be released before the session exits"
    );
    assert_eq!(
        outcome.acquired_resources.first().map(String::as_str),
        Some("position-session")
    );
    assert_eq!(
        outcome.released_resources.last().map(String::as_str),
        Some("position-session")
    );
    for resource in &outcome.acquired_resources {
        assert!(outcome.released_resources.contains(resource));
    }

    // Planner received the resolved wallet and a complete raw snapshot from
    // the single endpoint.
    {
        let log = log.borrow();
        assert_eq!(log.descriptors, vec![PositionPlannerTask::descriptor()]);
        assert_eq!(log.requests.len(), 1);
        assert_eq!(
            log.requests[0].wallet().map(WalletAddress::as_str),
            Some(bound_wallet.as_str())
        );
        assert_eq!(log.snapshots.len(), 1);
        let snapshot = &log.snapshots[0];
        assert_eq!(snapshot.wallet(), &bound_wallet);
        assert_eq!(snapshot.market(), plan.market());
        assert_eq!(snapshot.obligation(), plan.obligation());
        assert_eq!(snapshot.target_reserve(), plan.reserve());
        assert_eq!(snapshot.accounts().len(), 3);
        assert_eq!(
            snapshot.chain().slot(),
            uniclaviger_data::shapes::Slot(FIXED_SLOT)
        );
        assert_eq!(snapshot.evidence().accounts_read(), 3);
        assert_eq!(snapshot.accounts()[0].lamports(), 7_000);
    }

    let report = outcome.report.as_ref().expect("decision report");
    assert_eq!(report.status(), PositionStatus::Simulated);
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.error().is_none());
    let expected_digest = report.confirmation_digest().expect("preview digest");
    assert_eq!(expected_digest.to_hex().len(), 64);
    assert_eq!(
        report.expires_at(),
        Some(Timestamp::from_millis(
            FIXED_NOW_MILLIS + PREVIEW_TTL_MILLIS
        ))
    );
    assert!(report.simulation().is_some());
    assert_eq!(
        outcome.task_order,
        vec![
            TaskKind::ReadBinding,
            TaskKind::ReadPositionSnapshot,
            TaskKind::DescribePrices,
            TaskKind::PlanPosition,
            TaskKind::CompilePositionPlan,
            TaskKind::QuotePositionFee,
            TaskKind::QuotePositionRent,
            TaskKind::SimulatePositionTransaction,
            TaskKind::PreviewStore,
            TaskKind::ProjectPositionOutput,
        ]
    );

    // The single endpoint carried read and transaction transports in order;
    // no signer, send or status call occurred.
    rpc.assert_methods(&[
        "getGenesisHash",
        "getLatestBlockhash",
        "getFeeForMessage",
        "getMinimumBalanceForRentExemption",
        "simulateTransaction",
    ]);
    rpc.assert_single_endpoint(ENDPOINT);
    assert!(rpc.sent_transaction_bytes().is_empty());
    let trace = rpc.trace();
    assert!(
        trace[..1]
            .iter()
            .all(|entry| entry.transport == TransportKind::Read)
    );
    assert!(
        trace[1..]
            .iter()
            .all(|entry| entry.transport == TransportKind::Tx)
    );

    // Fee query carries the bare v0 message; simulation carries compact-u16
    // one-signature + 64 zero placeholder + the same complete message.
    let message = report.simulation().unwrap().message().bytes().to_vec();
    let fee_encoded = trace[2].params[0].as_str().unwrap();
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(fee_encoded)
            .unwrap(),
        message
    );
    let sim_encoded = trace[4].params[0].as_str().unwrap();
    let envelope = base64::engine::general_purpose::STANDARD
        .decode(sim_encoded)
        .unwrap();
    assert_eq!(envelope[0], 1, "one placeholder signature");
    assert!(envelope[1..65].iter().all(|byte| *byte == 0));
    assert_eq!(&envelope[65..], message.as_slice());
    let sim_config = &trace[4].params[1];
    assert_eq!(sim_config["encoding"], "base64");
    assert_eq!(sim_config["sigVerify"], false);
    assert_eq!(sim_config["replaceRecentBlockhash"], false);
    assert_eq!(sim_config["commitment"], "confirmed");
    assert_eq!(
        sim_config["accounts"]["addresses"]
            .as_array()
            .unwrap()
            .len(),
        3
    );

    // Stored preview record is the canonical digest-addressed file and loads
    // back through the store task.
    let digest = report.confirmation_digest().unwrap();
    let relative = format!("position-previews/v2/{}.json", digest.to_hex());
    let files = root.snapshot_files();
    let saved = files
        .iter()
        .find(|entry| entry.relative_path == relative)
        .expect("preview record file persisted");
    assert!(!saved.bytes.is_empty());
    let now = Timestamp::from_millis(FIXED_NOW_MILLIS);
    match StorePreviewTask::new(&root.store()).load(digest, now) {
        ProcessResult::Completed(record) => {
            assert_eq!(record.digest(), digest);
            assert_eq!(record.nonce(), FIXTURE_NONCE);
            assert_eq!(record.revision(), Revision::INITIAL);
            assert_eq!(record.issued_at(), now);
            assert_eq!(
                record.expires_at(),
                Timestamp::from_millis(FIXED_NOW_MILLIS + PREVIEW_TTL_MILLIS)
            );
            assert!(matches!(record.state(), PreviewState::Available));
            assert!(
                record
                    .canonical_payload()
                    .windows(b"kamino-write-confirmation/v2".len())
                    .any(|window| window == b"kamino-write-confirmation/v2")
            );
        }
        other => panic!("stored preview must load: {other:?}"),
    }

    // One parseable v2 JSON output with simulate-only semantics.
    let rendered = &io.outputs[0];
    assert_eq!(rendered.mode, OutputMode::Json);
    let document: Value = serde_json::from_str(&rendered.content).unwrap();
    assert_eq!(document["schemaVersion"], "tx-output/v2");
    assert_eq!(document["mode"], "simulate");
    assert_eq!(document["status"], "simulated");
    assert_eq!(document["submitted"], false);
    assert!(document["signature"].is_null());
    assert_eq!(document["confirmationDigest"], expected_digest.to_hex());
    assert_eq!(document["wallet"], bound_wallet.as_str());
    assert_eq!(
        document["nextAction"],
        "Confirm with the digest to execute the simulated plan."
    );

    // Direct terminal projection agrees with the Host output.
    let direct = PositionReportProjectionTask::run(report, OutputMode::Json);
    match direct {
        ProcessResult::Completed(output) => assert_eq!(output, io.outputs[0]),
        other => panic!("direct projection failed: {other:?}"),
    }
}

#[test]
fn explicit_wallet_selects_without_reading_or_writing_binding() {
    let root = TempRoot::new("pos-explicit-wallet");
    root.write_file("default/mainnet-beta.json", b"{not-json");
    let before = root
        .snapshot_files()
        .into_iter()
        .find(|file| file.relative_path == "default/mainnet-beta.json")
        .expect("corrupt binding fixture");
    let plan = compilable_plan();
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_full_happy_script(&rpc, &plan, 5_000, 2_000_000);
    let request = request_for(
        &plan,
        Some(plan.wallet().clone()),
        uniclaviger_data::position::PositionMode::Simulate,
    );
    let mut planner = ScriptedPlanner::new(plan.clone());
    let (outcome, _io, _nonce) =
        run_session(&root, rpc.clone(), request, OutputMode::Json, &mut planner);
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.as_ref().expect("decision report");
    assert_eq!(report.status(), PositionStatus::Simulated);
    assert_eq!(report.wallet_opt(), Some(plan.wallet()));
    assert!(
        !outcome.task_order.contains(&TaskKind::ReadBinding),
        "explicit wallet is a pure Select with no binding read"
    );
    let after = root
        .snapshot_files()
        .into_iter()
        .find(|file| file.relative_path == "default/mainnet-beta.json")
        .expect("corrupt binding fixture");
    assert_eq!(after, before, "explicit wallet never rewrites the binding");
}

#[test]
fn unbound_and_unreadable_binding_resolution_keep_original_position_refusal() {
    for corrupt in [false, true] {
        let root = TempRoot::new("pos-unresolved-wallet");
        if corrupt {
            root.write_file("default/mainnet-beta.json", b"{not-json");
        }
        let before = root.snapshot_files();
        let plan = fixture_plan();
        let rpc = ScriptedRpc::empty(ENDPOINT);
        let request = request_for(
            &plan,
            None,
            uniclaviger_data::position::PositionMode::Simulate,
        );
        let mut planner = ScriptedPlanner::failing(plan.clone());
        let (outcome, io, nonce) =
            run_session(&root, rpc.clone(), request, OutputMode::Json, &mut planner);
        assert_eq!(outcome.status, HostStatus::Reported);
        assert!(outcome.output_written);
        assert_eq!(io.outputs.len(), 1);
        let report = outcome.report.as_ref().expect("sealed refusal report");
        assert_eq!(report.status(), PositionStatus::Refused);
        assert_eq!(
            report.error(),
            Some(PositionError::UnsupportedConfiguration)
        );
        assert_eq!(report.submitted(), Some(false));
        assert!(report.signature().is_none());
        assert_eq!(nonce.calls, 0);
        assert!(
            rpc.methods().is_empty(),
            "resolution failure reads no chain"
        );
        assert_eq!(outcome.task_order, vec![TaskKind::ProjectPositionOutput]);
        assert_eq!(root.snapshot_files(), before);
    }
}

#[test]
fn scripted_read_task_compatibility_remains_complete() {
    // Guard that the injected read transport still satisfies the declared
    // complete position read contract used by the Host adapter.
    let rpc = ScriptedRpc::empty(ENDPOINT);
    let plan = fixture_plan();
    rpc.push_http_json("getGenesisHash", 200, json!(FIXED_GENESIS_HASH));
    rpc.push_http_json(
        "getProgramAccounts",
        200,
        json!({"context": {"slot": FIXED_SLOT}, "value": []}),
    );
    rpc.push_http_json(
        "getMultipleAccounts",
        200,
        json!({"context": {"slot": FIXED_SLOT}, "value": before_account_json(&plan)}),
    );
    let request = uniclaviger_rpc::PositionReadRequest::new(
        PositionReadEndpoint::parse(ENDPOINT).unwrap(),
        uniclaviger_data::shapes::Network::MainnetBeta,
        plan.wallet().clone(),
        plan.market().clone(),
        batch_addresses(&plan),
        None,
    )
    .unwrap();
    let read = rpc.read_transport();
    let outcome = PositionReadTask::new(&read).run(&request);
    assert_eq!(outcome.result_class, PositionReadResultClass::Complete);
    assert_eq!(outcome.scanned_accounts.len(), 0);
    assert_eq!(outcome.batch_accounts.len(), 3);
    assert_eq!(
        outcome.context_slot,
        Some(uniclaviger_data::shapes::Slot(FIXED_SLOT))
    );
}
