//! T18 original-preview replay, field tamper, expiry boundary and cross-process
//! revalidation/claim competition tests.
//!
//! The execute flow mounts the production T10 confirmation machine through the
//! Host session and the path-included authorization/execution modules. Two OS
//! processes share one real temp root: both load and revalidate the same
//! original record, then race the single CAS claim; exactly one wins, signs
//! once and broadcasts once, while the loser produces no signature or bytes.

mod position_support;

#[path = "position_cases/scope.rs"]
mod scope;

#[path = "../src/host/tasks/authorization.rs"]
mod authorization;

#[path = "../src/host/tasks/execution.rs"]
mod execution;

use std::cell::Cell;
use std::fs;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::str::FromStr;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use uniclaviger_component_task_contract::contracts::{
    CheckPositionSignatureStatusTask, PrepareSignRequestTask, PreviewStoreTask, SignMessageTask,
    SubmitTransactionTask, TaskContract, TaskDescriptor,
};
use uniclaviger_component_wallet_binding::binding_task::{
    BindingTaskInput, BindingTaskOutcome, UnbindBindingInput, UnbindBindingOutcome,
    ViewBindingInput, ViewBindingOutcome,
};
use uniclaviger_component_wallet_binding::{ValidateAddressInput, ValidateAddressOutcome};
use uniclaviger_data::contracts::{
    ConditionalWriteProposal, ConfirmationOutcome, ExternalEvidence, KlendReadRequest,
    MetricsReadRequest, OutputMode, OutputRequest, PortfolioReadRequest, ProcessResult,
    RebindConfirmation, RenderedOutput,
};
use uniclaviger_data::oracle::{
    OracleDecodeAnswer, OracleDecodeInput, OracleFeedView, OraclePlanEvidence, OraclePriceIndex,
};
use uniclaviger_data::position::{
    AccountDemand, PositionAction, PositionBatchInput, PositionChainContext, PositionPlanningInput,
    PositionTaskResult as SharedTaskResult, ScanEvidence,
};
use uniclaviger_data::position::{
    PlannedPosition, PositionError, PositionMode, PositionPlan, PositionPlanUsage, PositionRequest,
    PositionSnapshot, PositionStatus, PositionTaskResult, PreviewRecord, PreviewState,
};
use uniclaviger_data::shapes::{AccountId, RequestId, Revision, Scope, Timestamp, WalletAddress};
use uniclaviger_data::shapes::{Network, Slot};
use uniclaviger_data::signer::{SignMessageRequest, SignedMessage};
use uniclaviger_data::write::{
    ConfirmationDigest, SignatureBytes, SignedTransaction, SignerPublicKey, SignerSocketPath,
    UnsignedMessage,
};
use uniclaviger_host::{
    HostPositionSession, HostRetryPolicy, HostStatus, HostTasks, PositionHostOutcome,
    PositionHostRequest, PositionNonceSource, PositionPlannerPort, RealTaskRunner,
};
use uniclaviger_klend::{DescribePricesTask, PositionPlannerTask as KlendPlannerTask};
use uniclaviger_rpc::{
    PositionReadEndpoint, ReadBatchRequest, ReadBatchResultClass, ReadBatchTask, RpcHttpRequest,
    RpcHttpResponse, RpcTransport, RpcTransportError,
};
use uniclaviger_scope::DecodeScopePricesTask as ScopeDecodePricesTask;
use uniclaviger_store::{LocalStore, PreviewStoreTask as StorePreviewTask, StoreTaskOutcome};
use uniclaviger_tx_submit::SendOutcome;

use position_support::rpc::{scripted_observed_snapshot, scripted_post_accounts};
use position_support::wire::{WireHeader, WireInstruction, WireMessage, WireVersion};
use position_support::*;

const ENDPOINT: &str = "https://rpc.position-replay.invalid/rpc";
const FIXTURE_NONCE: &str = "nonce_01-AbC";

fn fixture_vector() -> Value {
    let path = fixture_path("transactions/position-digest.json");
    let root: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    root["vectors"][0].clone()
}

fn replace_strings(value: &mut Value, from: &str, to: &str) {
    match value {
        Value::String(text) => {
            if text == from {
                *text = to.to_string();
            }
        }
        Value::Array(items) => {
            for item in items {
                replace_strings(item, from, to);
            }
        }
        Value::Object(map) => {
            for item in map.values_mut() {
                replace_strings(item, from, to);
            }
        }
        _ => {}
    }
}

fn plan_for_wallet(wallet: &WalletAddress) -> PositionPlan {
    let vector = fixture_vector();
    let old_wallet = vector["plan"]["wallet"].as_str().unwrap().to_string();
    let mut value = vector["plan"].clone();
    replace_strings(&mut value, &old_wallet, wallet.as_str());
    let wallet_text = value["wallet"].clone();
    let market = value["market"].clone();
    let obligation = value["obligation"].clone();
    let reserve = value["reserve"].clone();
    let mint = value["liquidityMint"].clone();
    let compute_budget_program = format!("ComputeBudget{}", "1".repeat(30));
    value["instructions"] = json!([
        {
            "kind": "compute_budget",
            "program_id": compute_budget_program,
            "accounts": [],
            "data": [2, 64, 66, 15, 0],
        },
        {
            "kind": "repay_v2",
            "program_id": KLEND_PROGRAM_ID,
            "accounts": [
                {"address": wallet_text, "is_signer": true, "is_writable": true},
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

fn request_for(plan: &PositionPlan, mode: PositionMode) -> PositionRequest {
    PositionRequest::new(
        plan.scope().clone(),
        Some(plan.wallet().clone()),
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

fn accounts_json(plan: &PositionPlan, lamports_base: u64, data: &str) -> Vec<Value> {
    batch_addresses(plan)
        .iter()
        .enumerate()
        .map(|(index, _)| {
            json!({
                "lamports": lamports_base + index as u64,
                "owner": KLEND_PROGRAM_ID,
                "data": [data, "base64"],
                "executable": false,
                "rentEpoch": 0u64,
            })
        })
        .collect()
}

fn push_read(rpc: &ScriptedRpc, _plan: &PositionPlan) {
    rpc.push_http_json("getGenesisHash", 200, json!(FIXED_GENESIS_HASH));
    rpc.push_http_json("getSlot", 200, json!(FIXED_SLOT));
    rpc.push_http_json("getBlockTime", 200, json!(1_700_000_000));
}

fn push_compile_and_sim(rpc: &ScriptedRpc, plan: &PositionPlan, blockhash: &str) {
    rpc.push_http_json(
        "getLatestBlockhash",
        200,
        json!({
            "context": {"slot": FIXED_SLOT},
            "value": {"blockhash": blockhash, "lastValidBlockHeight": FIXED_LAST_VALID_BLOCK_HEIGHT},
        }),
    );
    rpc.push_http_json(
        "getFeeForMessage",
        200,
        json!({"context": {"slot": FIXED_SLOT}, "value": 5_000}),
    );
    for _ in plan.rent() {
        rpc.push_http_json("getMinimumBalanceForRentExemption", 200, json!(2_000_000));
    }
    rpc.push_http_json(
        "simulateTransaction",
        200,
        json!({
            "context": {"slot": FIXED_SLOT},
            "value": {
                "err": null,
                "logs": [],
                "unitsConsumed": 12345u64,
                "accounts": accounts_json(plan, 8_000, "Ag=="),
            },
        }),
    );
}

fn push_happy_execute(rpc: &ScriptedRpc, plan: &PositionPlan) {
    push_read(rpc, plan);
    push_compile_and_sim(rpc, plan, FIXED_BLOCKHASH);
    rpc.push_http_json("getBlockHeight", 200, json!(FIXED_BLOCK_HEIGHT));
    rpc.push_response(
        "sendTransaction",
        ScriptResponse::EchoSubmittedSignature { status: 200 },
    );
    rpc.push_http_json(
        "getSignatureStatuses",
        200,
        json!({
            "context": {"slot": FIXED_SLOT},
            "value": [{"slot": FIXED_SLOT, "confirmations": 1, "err": null, "confirmationStatus": "confirmed"}],
        }),
    );
}

struct ScriptedPlanner {
    plan: PositionPlan,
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
        _task: TaskDescriptor,
        input: PositionPlanningInput,
    ) -> PositionTaskResult<PlannedPosition> {
        let usage = match input.oracle() {
            OraclePlanEvidence::NoExternalDecode => PositionPlanUsage::ExecuteAllowed,
            OraclePlanEvidence::DecodeScopePrices(_) => PositionPlanUsage::SimulationOnly,
        };
        PositionTaskResult::Completed(planned_repay(self.plan.clone(), usage))
    }

    fn read_position_snapshot(
        &mut self,
        _task: TaskDescriptor,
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
        _task: TaskDescriptor,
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
        _task: TaskDescriptor,
        _plan: &PositionPlan,
        _snapshot: &PositionSnapshot,
        _selection_review_slot: Option<uniclaviger_data::shapes::Slot>,
        _blockhash_context_slot: uniclaviger_data::shapes::Slot,
        receipt: &uniclaviger_data::position::SimulationReceipt,
    ) -> PositionTaskResult<uniclaviger_data::position::SimulationReceipt> {
        PositionTaskResult::Completed(receipt.clone())
    }
}

struct FixedNonce;

impl PositionNonceSource for FixedNonce {
    fn next_nonce(&mut self, _now: Timestamp) -> String {
        FIXTURE_NONCE.to_string()
    }
}

struct AuthorizedTasks {
    store: LocalStore,
    transport: ScriptedTxTransport,
    endpoint: String,
    socket: SignerSocketPath,
    wiring: authorization::FormalExecutionWiring,
    engine: execution::PositionExecutionState,
}

impl AuthorizedTasks {
    fn new(root: &TempRoot, rpc: &ScriptedRpc, socket: SignerSocketPath) -> Self {
        Self {
            store: root.store(),
            transport: rpc.tx_transport(),
            endpoint: rpc.endpoint().to_string(),
            socket,
            wiring: authorization::FormalExecutionWiring::reviewed_d1_b(),
            engine: execution::PositionExecutionState::new(),
        }
    }
    fn enabled(&self) -> bool {
        self.wiring.authority()
            == uniclaviger_component_write_transaction::PositionExecutionAuthority::ExplicitlyAuthorized
    }
}

impl HostTasks for AuthorizedTasks {
    fn binding_task(&mut self, _: BindingTaskInput) -> BindingTaskOutcome {
        unimplemented!("position harness never dispatches binding tasks")
    }
    fn view_binding(&mut self, _: ViewBindingInput) -> ViewBindingOutcome {
        unimplemented!("position harness never dispatches view binding tasks")
    }
    fn unbind_binding(&mut self, _: UnbindBindingInput) -> UnbindBindingOutcome {
        unimplemented!("position harness never dispatches unbind binding tasks")
    }
    fn query_task(
        &mut self,
        _: TaskDescriptor,
        _: uniclaviger_component_positions_query::query_task::QueryTaskInput,
    ) -> uniclaviger_component_positions_query::query_task::QueryTaskOutcome {
        unimplemented!("position harness never dispatches query tasks")
    }
    fn validate_address(&mut self, _: ValidateAddressInput) -> ValidateAddressOutcome {
        unimplemented!("position harness never validates addresses")
    }
    fn read_binding(&mut self, _: Scope) -> uniclaviger_store::StoreReadOutcome {
        unimplemented!("position harness uses explicit wallet")
    }
    fn confirm_rebind(&mut self, _: RebindConfirmation) -> ProcessResult<ConfirmationOutcome> {
        unimplemented!("position harness never confirms rebind")
    }
    fn store_binding(&mut self, _: ConditionalWriteProposal) -> StoreTaskOutcome {
        unimplemented!("position harness never stores binding")
    }
    fn collect_portfolio(&mut self, _: PortfolioReadRequest) -> ExternalEvidence {
        unimplemented!("position harness never collects portfolio")
    }
    fn collect_klend(&mut self, _: TaskDescriptor, _: KlendReadRequest) -> ExternalEvidence {
        unimplemented!("position harness never collects legacy klend")
    }
    fn collect_metrics(&mut self, _: MetricsReadRequest) -> ExternalEvidence {
        unimplemented!("position harness never collects metrics")
    }
    fn project_output(
        &mut self,
        _: TaskDescriptor,
        _: OutputRequest,
    ) -> ProcessResult<RenderedOutput> {
        unimplemented!("position harness uses report projection task")
    }
    fn position_execution_authority(
        &mut self,
    ) -> uniclaviger_component_write_transaction::PositionExecutionAuthority {
        self.wiring.authority()
    }
    fn position_load_preview(
        &mut self,
        task: TaskDescriptor,
        digest: ConfirmationDigest,
        now: Timestamp,
    ) -> Result<PreviewRecord, PositionError> {
        if !self.enabled() {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::load_preview(&self.store, task, digest, now, &mut self.engine)
    }
    fn position_claim_preview(
        &mut self,
        task: TaskDescriptor,
        digest: ConfirmationDigest,
        expected_revision: Revision,
        now: Timestamp,
    ) -> Result<PreviewRecord, PositionError> {
        if !self.enabled() {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::claim_preview(
            &self.store,
            task,
            digest,
            expected_revision,
            now,
            &mut self.engine,
        )
    }
    fn position_signer_identity(
        &mut self,
        task: TaskDescriptor,
    ) -> Result<SignerPublicKey, PositionError> {
        if !self.enabled() {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::signer_identity(task, Some(&self.socket))
    }
    fn position_signer_request(
        &mut self,
        task: TaskDescriptor,
        input: (UnsignedMessage, RequestId, String),
    ) -> Result<SignMessageRequest, PositionError> {
        if !self.enabled() {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::prepare_signer_request(task, input)
    }
    fn position_sign_message(
        &mut self,
        task: TaskDescriptor,
        request: SignMessageRequest,
        expected_signer: &SignerPublicKey,
    ) -> Result<SignedMessage, PositionError> {
        if !self.enabled() {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::sign_message(task, Some(&self.socket), request, expected_signer)
    }
    fn position_assemble_signed(
        &mut self,
        task: TaskDescriptor,
        message: &UnsignedMessage,
        signed: &SignedMessage,
    ) -> Result<SignedTransaction, PositionError> {
        if !self.enabled() {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::assemble_signed(task, message, signed, &mut self.engine)
    }
    fn position_record_signature(
        &mut self,
        task: TaskDescriptor,
        digest: ConfirmationDigest,
        expected_revision: Revision,
        signature: SignatureBytes,
        stage: uniclaviger_store::PreviewSignatureStage,
        now: Timestamp,
    ) -> Result<PreviewRecord, PositionError> {
        if !self.enabled() {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::record_signature(
            &self.store,
            task,
            digest,
            expected_revision,
            signature,
            stage,
            now,
            &mut self.engine,
        )
    }
    fn position_broadcast(
        &mut self,
        task: TaskDescriptor,
        signed: &SignedTransaction,
    ) -> Result<SendOutcome, PositionError> {
        if !self.enabled() {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::broadcast(
            &mut self.engine,
            &self.store,
            task,
            signed,
            &self.transport,
            Some(&self.endpoint),
        )
    }
    fn position_resend(
        &mut self,
        task: TaskDescriptor,
        signed: &SignedTransaction,
    ) -> Result<SendOutcome, PositionError> {
        if !self.enabled() {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::resend(
            &mut self.engine,
            task,
            signed,
            &self.transport,
            Some(&self.endpoint),
        )
    }
    fn position_signature_status(
        &mut self,
        task: TaskDescriptor,
        signature: &SignatureBytes,
    ) -> Result<PositionStatus, PositionError> {
        if !self.enabled() {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::signature_status(
            &mut self.engine,
            &self.store,
            task,
            signature,
            &self.transport,
            Some(&self.endpoint),
        )
    }
    fn position_block_height(&mut self, task: TaskDescriptor) -> Result<u64, PositionError> {
        if !self.enabled() {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::block_height(task, &self.transport, Some(&self.endpoint))
    }
}

struct Harness {
    root: TempRoot,
    signer: FakeSignerServer,
    plan: PositionPlan,
    digest: ConfirmationDigest,
}

fn prepare(prefix: &str) -> Harness {
    let root = TempRoot::new(prefix);
    let key = RuntimeKey::generate();
    let plan = plan_for_wallet(&key.wallet());
    let signer = FakeSignerServer::start(root.path(), key.clone(), SignerMode::Normal);
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_read(&rpc, &plan);
    push_compile_and_sim(&rpc, &plan, FIXED_BLOCKHASH);
    let request = request_for(&plan, PositionMode::Simulate);
    let clock = TestClock::fixed(FIXED_NOW_MILLIS);
    let mut io = ScriptedHostIo::new();
    let mut tasks = RealTaskRunner::offline(root.store());
    let mut planner = ScriptedPlanner { plan: plan.clone() };
    let mut nonce = FixedNonce;
    let endpoint = PositionReadEndpoint::parse(ENDPOINT).unwrap();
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
            request,
            request_id: RequestId(FIXED_REQUEST_ID.to_string()),
            output_mode: OutputMode::Json,
        })
    };
    assert_eq!(outcome.status, HostStatus::Reported);
    let digest = outcome
        .report
        .as_ref()
        .unwrap()
        .confirmation_digest()
        .expect("preview digest");
    let _ = &key;
    Harness {
        root,
        signer,
        plan,
        digest,
    }
}

fn run_execute(
    harness: &Harness,
    rpc: &ScriptedRpc,
    clock_millis: i64,
) -> (PositionHostOutcome, ScriptedHostIo) {
    let clock = TestClock::fixed(clock_millis);
    let mut io = ScriptedHostIo::new();
    let mut tasks = AuthorizedTasks::new(&harness.root, rpc, harness.signer.socket_path());
    let mut planner = ScriptedPlanner {
        plan: harness.plan.clone(),
    };
    let mut nonce = FixedNonce;
    let endpoint = PositionReadEndpoint::parse(rpc.endpoint()).unwrap();
    let request = request_for(&harness.plan, PositionMode::Execute(harness.digest));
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
            harness.root.store(),
            &mut planner,
            &mut nonce,
        );
        session.run(PositionHostRequest {
            request,
            request_id: RequestId(FIXED_REQUEST_ID.to_string()),
            output_mode: OutputMode::Json,
        })
    };
    (outcome, io)
}

fn preview_path(root: &TempRoot, digest: ConfirmationDigest) -> std::path::PathBuf {
    root.path()
        .join("position-previews/v2")
        .join(format!("{}.json", digest.to_hex()))
}

fn mutate_preview(root: &TempRoot, digest: ConfirmationDigest, mutate: impl FnOnce(&mut Value)) {
    let path = preview_path(root, digest);
    let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    mutate(&mut value);
    let bytes = serde_json::to_vec(&value).unwrap();
    fs::write(&path, bytes).unwrap();
}

// ------------------------------ negative cases first ----------------------

#[test]
fn exact_ttl_expiry_and_backwards_clock_are_refused_with_zero_effects() {
    let harness = prepare("replay-expiry");
    // Exactly 300000 ms after issue is expired.
    let rpc = ScriptedRpc::empty(ENDPOINT);
    let (outcome, io) = run_execute(&harness, &rpc, FIXED_NOW_MILLIS + PREVIEW_TTL_MILLIS);
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("needs-preview report");
    assert_eq!(
        report.status(),
        PositionStatus::Refused,
        "errors={:?} error={:?}",
        outcome.errors,
        report.error()
    );
    assert!(
        outcome.errors.iter().any(|error| *error
            == PositionError::Write {
                code: uniclaviger_data::write::WriteErrorCode::ConfirmationExpired
            }),
        "expected ConfirmationExpired, got {:?}",
        outcome.errors
    );
    harness.signer.assert_zero_contact();
    rpc.assert_no_calls();
    io.assert_no_prompts();

    // Backwards clock before issue is also refused.
    let harness = prepare("replay-backwards");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    let (outcome, io) = run_execute(&harness, &rpc, FIXED_NOW_MILLIS - 1);
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(io.outputs.len(), 1);
    assert_eq!(
        outcome.report.as_ref().expect("report").status(),
        PositionStatus::Refused
    );
    assert!(!outcome.errors.is_empty());
    harness.signer.assert_zero_contact();
    rpc.assert_no_calls();
}

#[test]
fn one_ms_before_original_expiry_execute_succeeds() {
    let harness = prepare("replay-299999");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_happy_execute(&rpc, &harness.plan);
    let (outcome, io) = run_execute(&harness, &rpc, FIXED_NOW_MILLIS + PREVIEW_TTL_MILLIS - 1);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    let report = outcome.report.as_ref().unwrap();
    assert_eq!(report.status(), PositionStatus::Confirmed);
    assert_eq!(harness.signer.sign_calls(), 1);
    assert_eq!(rpc.sent_transaction_bytes().len(), 1);
    assert_eq!(io.outputs.len(), 1);
}

#[test]
fn tampered_preview_fields_are_rejected_before_signing_and_sending() {
    let mutations: Vec<(&str, fn(&mut Value))> = vec![
        ("canonical_payload", |value| {
            let payload = value["canonicalPayload"].as_array_mut().unwrap();
            let last = payload.last_mut().unwrap();
            *last = Value::from(last.as_u64().unwrap() ^ 0x01);
        }),
        ("digest", |value| {
            value["digest"] = Value::from("ab".repeat(32));
        }),
        ("nonce", |value| {
            value["nonce"] = Value::from("tampered_nonce_1");
        }),
        ("issued_at_shifted_with_expiry", |value| {
            value["issuedAt"] = Value::from(FIXED_NOW_MILLIS + 1_000);
            value["expiresAt"] = Value::from(FIXED_NOW_MILLIS + PREVIEW_TTL_MILLIS + 1_000);
        }),
        ("state_consumed", |value| {
            value["state"] = json!({"claimed": {"claimed_at": FIXED_NOW_MILLIS}});
        }),
        ("unknown_schema_version", |value| {
            value["schemaVersion"] = Value::from("position-preview/v1");
        }),
    ];
    for (name, mutate) in mutations {
        let harness = prepare("replay-tamper");
        mutate_preview(&harness.root, harness.digest, mutate);
        let rpc = ScriptedRpc::empty(ENDPOINT);
        push_happy_execute(&rpc, &harness.plan);
        let (outcome, _io) = run_execute(&harness, &rpc, FIXED_NOW_MILLIS);
        let rejected = outcome.report.as_ref().is_some_and(|report| {
            matches!(
                report.status(),
                PositionStatus::NeedsPreview | PositionStatus::Refused
            )
        }) || !outcome.errors.is_empty();
        assert!(rejected, "tampered field {name} must be rejected");
        harness.signer.assert_zero_contact();
        assert!(
            rpc.sent_transaction_bytes().is_empty(),
            "tampered field {name} must not send bytes"
        );
        assert!(
            !rpc.methods()
                .iter()
                .any(|method| method == "sendTransaction"),
            "tampered field {name} must not broadcast"
        );
        assert!(
            !rpc.methods()
                .iter()
                .any(|method| method == "getSignatureStatuses"),
            "tampered field {name} must not query status"
        );
    }
}

#[test]
fn consumed_preview_replay_is_refused_without_second_sign_or_send() {
    let harness = prepare("replay-consumed");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_happy_execute(&rpc, &harness.plan);
    let (first, _io) = run_execute(&harness, &rpc, FIXED_NOW_MILLIS);
    assert_eq!(first.status, HostStatus::Reported, "{:?}", first.errors);
    assert_eq!(
        first.report.as_ref().unwrap().status(),
        PositionStatus::Confirmed
    );
    assert_eq!(harness.signer.identity_calls(), 1);
    assert_eq!(harness.signer.sign_calls(), 1);
    assert_eq!(rpc.sent_transaction_bytes().len(), 1);
    let trace_len = rpc.trace().len();

    // Replaying the same digest hits the consumed preview before identity,
    // signer, send or status effects.
    let (second, io) = run_execute(&harness, &rpc, FIXED_NOW_MILLIS);
    assert_eq!(second.status, HostStatus::Reported, "{:?}", second.errors);
    let report = second.report.as_ref().expect("needs preview report");
    assert_eq!(report.status(), PositionStatus::NeedsPreview);
    assert_eq!(report.error(), Some(PositionError::PreviewConsumed));
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert_eq!(harness.signer.identity_calls(), 1);
    assert_eq!(harness.signer.sign_calls(), 1);
    assert_eq!(rpc.sent_transaction_bytes().len(), 1);
    assert_eq!(rpc.trace().len(), trace_len, "no new RPC on replay");
    assert_eq!(io.outputs.len(), 1);
}

// ------------------------------ cross-process race -------------------------

fn wire_message_for_wallet(wallet: WalletAddress) -> UnsignedMessage {
    let message = WireMessage {
        version: WireVersion::V0,
        header: WireHeader {
            num_required_signatures: 1,
            num_readonly_signed_accounts: 0,
            num_readonly_unsigned_accounts: 0,
        },
        account_keys: vec![
            wallet.bytes(),
            solana_pubkey::Pubkey::from_str(KLEND_PROGRAM_ID)
                .unwrap()
                .to_bytes(),
        ],
        recent_blockhash: [0x11u8; 32],
        instructions: vec![WireInstruction {
            program_id_index: 1,
            accounts: vec![],
            data: vec![2, 64, 66, 15, 0],
        }],
        lookups: vec![],
    };
    UnsignedMessage::new(message.encode().expect("wire message")).unwrap()
}

#[test]
#[ignore = "spawned by two_processes_on_same_temp_root_both_revalidate_and_only_one_claims_signs_sends"]
fn cross_process_execute_child() {
    let root_path = std::env::var("UNICLAVIGER_T18_REPLAY_ROOT").expect("root env");
    let digest_text = std::env::var("UNICLAVIGER_T18_REPLAY_DIGEST").expect("digest env");
    let wallet_text = std::env::var("UNICLAVIGER_T18_REPLAY_WALLET").expect("wallet env");
    let socket_text = std::env::var("UNICLAVIGER_T18_REPLAY_SOCKET").expect("socket env");
    let ready_path = std::env::var("UNICLAVIGER_T18_REPLAY_READY").expect("ready env");
    let go_path = std::env::var("UNICLAVIGER_T18_REPLAY_GO").expect("go env");

    let root = TempRoot::open_shared(&root_path);
    let store = root.store();
    let digest = ConfirmationDigest::parse_hex(&digest_text).unwrap();
    let wallet = WalletAddress::parse(&wallet_text).unwrap();
    let socket = SignerSocketPath::parse(&socket_text).unwrap();
    let now = Timestamp::from_millis(FIXED_NOW_MILLIS);

    let mut state = execution::PositionExecutionState::new();
    // Both processes successfully load and revalidate the same original record
    // before the barrier.
    let loaded = execution::load_preview(
        &store,
        PreviewStoreTask::descriptor(),
        digest,
        now,
        &mut state,
    )
    .expect("original preview must load and revalidate in both processes");
    assert_eq!(loaded.digest(), digest);
    assert_eq!(loaded.revision(), Revision::INITIAL);
    assert!(matches!(loaded.state(), PreviewState::Available));
    assert!(now.as_millis() < loaded.expires_at().as_millis());
    assert_eq!(
        loaded.expires_at().as_millis(),
        loaded.issued_at().as_millis() + PREVIEW_TTL_MILLIS
    );

    fs::write(&ready_path, b"ready").unwrap();
    let mut started = false;
    for _ in 0..3_000 {
        if std::path::Path::new(&go_path).exists() {
            started = true;
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(started, "race barrier was not released");

    match execution::claim_preview(
        &store,
        PreviewStoreTask::descriptor(),
        digest,
        loaded.revision(),
        now,
        &mut state,
    ) {
        Ok(claimed) => {
            let claimed_fixed = claimed;
            let identity =
                execution::signer_identity(SignMessageTask::descriptor(), Some(&socket)).unwrap();
            let public_key = SignerPublicKey::from_bytes(wallet.bytes());
            assert_eq!(identity, public_key);
            let message = wire_message_for_wallet(wallet);
            let request = execution::prepare_signer_request(
                PrepareSignRequestTask::descriptor(),
                (
                    message.clone(),
                    RequestId(FIXED_REQUEST_ID.to_string()),
                    "kamino-position-v2".to_string(),
                ),
            )
            .unwrap();
            let signed_message = execution::sign_message(
                SignMessageTask::descriptor(),
                Some(&socket),
                request,
                &public_key,
            )
            .unwrap();
            let signed = execution::assemble_signed(
                SignMessageTask::descriptor(),
                &message,
                &signed_message,
                &mut state,
            )
            .unwrap();
            let verified = execution::record_signature(
                &store,
                PreviewStoreTask::descriptor(),
                digest,
                claimed_fixed.revision(),
                signed.signature(),
                uniclaviger_store::PreviewSignatureStage::SignedVerified,
                now,
                &mut state,
            )
            .unwrap();
            let frozen = execution::record_signature(
                &store,
                PreviewStoreTask::descriptor(),
                digest,
                verified.revision(),
                signed.signature(),
                uniclaviger_store::PreviewSignatureStage::Frozen,
                now,
                &mut state,
            )
            .unwrap();
            assert!(matches!(frozen.state(), PreviewState::Frozen { .. }));
            let rpc = ScriptedRpc::empty(ENDPOINT);
            rpc.push_response(
                "sendTransaction",
                ScriptResponse::EchoSubmittedSignature { status: 200 },
            );
            rpc.push_http_json(
                "getSignatureStatuses",
                200,
                json!({
                    "context": {"slot": FIXED_SLOT},
                    "value": [{"slot": FIXED_SLOT, "confirmations": 1, "err": null, "confirmationStatus": "confirmed"}],
                }),
            );
            let transport = rpc.tx_transport();
            let broadcast = execution::broadcast(
                &mut state,
                &store,
                SubmitTransactionTask::descriptor(),
                &signed,
                &transport,
                Some(ENDPOINT),
            )
            .unwrap();
            assert!(matches!(broadcast, SendOutcome::Accepted { .. }));
            let status = execution::signature_status(
                &mut state,
                &store,
                CheckPositionSignatureStatusTask::descriptor(),
                &signed.signature(),
                &transport,
                Some(ENDPOINT),
            )
            .unwrap();
            assert_eq!(status, PositionStatus::Confirmed);
            assert_eq!(rpc.sent_transaction_bytes().len(), 1);
            assert_eq!(rpc.sent_transaction_bytes()[0], signed.bytes().to_vec());
            println!("T18_CHILD_ROLE=WIN sig={} bytes=1", signed.signature());
        }
        Err(error) => {
            assert!(
                matches!(
                    error,
                    PositionError::PreviewConsumed
                        | PositionError::Write {
                            code: uniclaviger_data::write::WriteErrorCode::ConfirmationExpired
                        }
                ),
                "loser must be refused at claim, got {error:?}"
            );
            println!("T18_CHILD_ROLE=LOSE error={}", error.code());
        }
    }
}

#[test]
fn two_processes_on_same_temp_root_both_revalidate_and_only_one_claims_signs_sends() {
    let root = TempRoot::new("replay-race");
    let key = RuntimeKey::generate();
    let wallet = key.wallet();
    let signer = FakeSignerServer::start(root.path(), key.clone(), SignerMode::Normal);
    let digest = ConfirmationDigest::from_bytes([0x66; 32]);
    let now = Timestamp::from_millis(FIXED_NOW_MILLIS);
    let expires = Timestamp::from_millis(FIXED_NOW_MILLIS + PREVIEW_TTL_MILLIS);
    let record = PreviewRecord::new(
        digest,
        b"cross-process-canonical-payload".to_vec(),
        "nonce_race_1",
        now,
        expires,
        Revision::INITIAL,
        PreviewState::Available,
    )
    .unwrap();
    match StorePreviewTask::new(&root.store()).create(&record, Revision::INITIAL, now) {
        ProcessResult::Completed(_) => {}
        other => panic!("preview create failed: {other:?}"),
    }
    let ready_one = root.path().join("ready-one");
    let ready_two = root.path().join("ready-two");
    let go = root.path().join("go");
    let exe = std::env::current_exe().unwrap();
    let spawn = |ready: &std::path::Path| {
        Command::new(&exe)
            .arg("--ignored")
            .arg("--exact")
            .arg("cross_process_execute_child")
            .arg("--nocapture")
            .env("UNICLAVIGER_T18_REPLAY_ROOT", root.path())
            .env("UNICLAVIGER_T18_REPLAY_DIGEST", digest.to_hex())
            .env("UNICLAVIGER_T18_REPLAY_WALLET", wallet.as_str())
            .env(
                "UNICLAVIGER_T18_REPLAY_SOCKET",
                signer.path().to_str().unwrap(),
            )
            .env("UNICLAVIGER_T18_REPLAY_READY", ready)
            .env("UNICLAVIGER_T18_REPLAY_GO", &go)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let first = spawn(&ready_one);
    let second = spawn(&ready_two);
    let mut both_ready = false;
    for _ in 0..3_000 {
        if ready_one.exists() && ready_two.exists() {
            both_ready = true;
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(
        both_ready,
        "both child processes must revalidate before the barrier"
    );
    fs::write(&go, b"go").unwrap();
    let first = first.wait_with_output().unwrap();
    let second = second.wait_with_output().unwrap();
    assert!(
        first.status.success(),
        "first child failed: {}\n{}",
        String::from_utf8_lossy(&first.stdout),
        String::from_utf8_lossy(&first.stderr)
    );
    assert!(
        second.status.success(),
        "second child failed: {}\n{}",
        String::from_utf8_lossy(&second.stdout),
        String::from_utf8_lossy(&second.stderr)
    );
    let first_out = String::from_utf8_lossy(&first.stdout);
    let second_out = String::from_utf8_lossy(&second.stdout);
    let wins = [first_out.as_ref(), second_out.as_ref()]
        .into_iter()
        .filter(|text| text.contains("T18_CHILD_ROLE=WIN"))
        .count();
    let losses = [first_out.as_ref(), second_out.as_ref()]
        .into_iter()
        .filter(|text| text.contains("T18_CHILD_ROLE=LOSE"))
        .count();
    assert_eq!(
        wins, 1,
        "exactly one process must win: {first_out} | {second_out}"
    );
    assert_eq!(
        losses, 1,
        "exactly one process must lose: {first_out} | {second_out}"
    );
    assert_eq!(signer.identity_calls(), 1, "only winner reads identity");
    assert_eq!(signer.sign_calls(), 1, "only winner signs once");

    let stored = match StorePreviewTask::new(&root.store())
        .load(digest, Timestamp::from_millis(FIXED_NOW_MILLIS + 1))
    {
        ProcessResult::Completed(record) => record,
        other => panic!("winner record must persist: {other:?}"),
    };
    assert!(matches!(
        stored.state(),
        PreviewState::Confirmed { signature: _, .. }
    ));
    assert!(stored.revision().get() > Revision::INITIAL.get());
    // Duplicate claim after the race is refused.
    match StorePreviewTask::new(&root.store()).claim(digest, stored.revision(), now) {
        ProcessResult::Refused(_) | ProcessResult::Unavailable(_) | ProcessResult::Failed(_) => {}
        ProcessResult::Completed(_) => panic!("duplicate claim must not succeed"),
    }
}

#[test]
fn duplicate_claim_on_same_revision_has_exactly_one_winner() {
    let root = TempRoot::new("replay-dup-claim");
    let now = Timestamp::from_millis(FIXED_NOW_MILLIS);
    let digest = ConfirmationDigest::from_bytes([0x67; 32]);
    let record = PreviewRecord::new(
        digest,
        b"duplicate-claim-payload".to_vec(),
        "nonce_dup_1",
        now,
        Timestamp::from_millis(FIXED_NOW_MILLIS + PREVIEW_TTL_MILLIS),
        Revision::INITIAL,
        PreviewState::Available,
    )
    .unwrap();
    assert!(matches!(
        StorePreviewTask::new(&root.store()).create(&record, Revision::INITIAL, now),
        ProcessResult::Completed(_)
    ));
    let store = root.store();
    let task = StorePreviewTask::new(&store);
    let mut state_a = execution::PositionExecutionState::new();
    let mut state_b = execution::PositionExecutionState::new();
    let first = execution::claim_preview(
        &store,
        PreviewStoreTask::descriptor(),
        digest,
        Revision::INITIAL,
        now,
        &mut state_a,
    );
    assert!(first.is_ok());
    let second = execution::claim_preview(
        &store,
        PreviewStoreTask::descriptor(),
        digest,
        Revision::INITIAL,
        now,
        &mut state_b,
    );
    assert!(second.is_err());
    assert!(matches!(
        task.claim(digest, Revision::INITIAL, now),
        ProcessResult::Refused(_)
    ));
}

struct CaptureBatchTransport {
    endpoint: String,
    expected_params: Value,
    response: Value,
    calls: Rc<Cell<usize>>,
}

impl RpcTransport for CaptureBatchTransport {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        assert_eq!(request.url, self.endpoint);
        let body: Value = serde_json::from_str(&request.body).expect("batch request JSON");
        assert_eq!(body["method"], "getMultipleAccounts");
        assert_eq!(body["params"], self.expected_params);
        self.calls.set(self.calls.get() + 1);
        Ok(RpcHttpResponse {
            status: 200,
            body: self.response.to_string(),
        })
    }
}

#[test]
fn t29_layered_final_gma_replays_q_o_k_without_splicing_old_cli() {
    use scope::{T29_CAPTURE, T29_EXPECTED, load_json};
    let capture = load_json(T29_CAPTURE);
    let expected = load_json(T29_EXPECTED);
    let endpoint = capture["endpoint"].as_str().expect("capture endpoint");
    let genesis = capture["genesisHash"].as_str().expect("capture genesis");
    let scan_slot = capture["slots"]["scanSlot"].as_u64().unwrap();
    let f_slot = capture["slots"]["F"].as_u64().unwrap();
    let b_slot = capture["slots"]["B"].as_u64().unwrap();
    assert_eq!(scan_slot, 485_943_884);
    assert_eq!(f_slot, 485_943_898);
    assert_eq!(b_slot, 485_943_898);
    assert_eq!(
        capture["publicVector"]["wallet"],
        expected["publicVector"]["wallet"]
    );
    assert_eq!(expected["slots"]["B"], b_slot);
    assert_eq!(expected["slots"]["F"], f_slot);

    let requested_order: Vec<AccountId> = capture["batch"]["requestedOrder"]
        .as_array()
        .expect("requestedOrder")
        .iter()
        .map(|address| AccountId::new(address.as_str().unwrap()))
        .collect();
    assert_eq!(requested_order.len(), 21);
    let obligation = AccountId::new(scope::PUBLIC_OBLIGATION);
    let scan = ScanEvidence::new(
        AccountId::new(KLEND_PROGRAM_ID),
        Slot(scan_slot),
        vec![Slot(scan_slot)],
        vec![obligation.clone()],
        Vec::new(),
        true,
        true,
    )
    .expect("T29 scan evidence");
    let demand = AccountDemand::new(None, requested_order.clone()).expect("T29 demand");
    let batch_input = PositionBatchInput::new(scan.clone(), Some(Slot(f_slot)), None, demand)
        .expect("T29 batch input");
    assert_eq!(batch_input.min_context_slot(), Slot(f_slot));
    assert_eq!(batch_input.scan().scan_slot(), Slot(scan_slot));

    // Layer Q: replay the one original final getMultipleAccounts response.
    let exchanges = capture["exchanges"].as_array().expect("exchanges");
    assert_eq!(exchanges.len(), 25);
    let gma = &exchanges[24];
    assert_eq!(gma["method"], "getMultipleAccounts");
    assert_eq!(gma["params"][0], capture["batch"]["requestedOrder"]);
    assert_eq!(gma["params"][1]["commitment"], "confirmed");
    assert_eq!(gma["params"][1]["encoding"], "base64");
    assert_eq!(gma["params"][1]["minContextSlot"], f_slot);
    let calls = Rc::new(Cell::new(0usize));
    let mut captured_response = gma["response"].clone();
    captured_response["id"] = json!(1);
    let transport = CaptureBatchTransport {
        endpoint: endpoint.to_string(),
        expected_params: gma["params"].clone(),
        response: captured_response,
        calls: Rc::clone(&calls),
    };
    let q_endpoint = PositionReadEndpoint::parse(endpoint).expect("Q endpoint");
    let q_request = ReadBatchRequest {
        url: q_endpoint.as_str().to_string(),
        input: batch_input.clone(),
    };
    let q_outcome = ReadBatchTask::new(&transport).run(&q_request);
    assert_eq!(q_outcome.result_class, ReadBatchResultClass::Complete);
    assert_eq!(
        q_outcome.terminal,
        uniclaviger_rpc::read_batch_flow::State::Complete
    );
    assert_eq!(calls.get(), 1);
    let batch = match q_outcome.task_result() {
        SharedTaskResult::Completed(batch) => batch,
        SharedTaskResult::Failed(failure) => panic!("Q batch replay failed: {failure:?}"),
    };
    assert_eq!(batch.slot(), Slot(b_slot));
    assert_eq!(batch.scan_slot(), Slot(scan_slot));
    assert_eq!(batch.min_context_slot(), Slot(f_slot));
    assert_eq!(batch.demand(), batch_input.demand());
    assert_eq!(batch.entries().len(), 21);
    for (entry, expected_address) in batch.entries().iter().zip(&requested_order) {
        assert_eq!(entry.address(), expected_address);
        assert!(entry.account().is_some(), "T29 batch has no null accounts");
    }

    // Layer O: decode the Scope feed from the same final batch B and compare
    // every raw value/exp/slot/timestamp against expected-corrected.json.
    let feed_address = AccountId::new(scope::PUBLIC_SCOPE_FEED);
    let feed = batch
        .entry(&feed_address)
        .and_then(|entry| entry.account())
        .expect("T29 feed account");
    assert_eq!(feed.data().len(), 28_712);
    let indices: Vec<OraclePriceIndex> = [13u16, 456, 175, 462]
        .into_iter()
        .map(|index| OraclePriceIndex::new(index).unwrap())
        .collect();
    let feed_view = OracleFeedView::new(
        feed_address.clone(),
        feed.address().clone(),
        feed.owner().clone(),
        feed.executable(),
        feed.data().to_vec(),
        indices,
    )
    .unwrap();
    let decode_input =
        OracleDecodeInput::new(Network::MainnetBeta, batch.slot(), vec![feed_view]).unwrap();
    let answer = ScopeDecodePricesTask.run(&decode_input);
    let facts = match answer {
        OracleDecodeAnswer::Decoded(facts) => facts,
        OracleDecodeAnswer::Failed(failure) => panic!("O T29 decode failed: {failure:?}"),
    };
    assert_eq!(facts.batch_slot(), Slot(b_slot));
    assert_eq!(
        facts.usage(),
        uniclaviger_data::position::PositionPlanUsage::SimulationOnly
    );
    assert_eq!(facts.facts().len(), 4);
    for expected_price in expected["scopeFeed"]["prices"].as_array().unwrap() {
        let position = expected_price["position"].as_u64().unwrap() as u16;
        let fact = facts
            .facts()
            .iter()
            .find(|fact| fact.index().get() == position)
            .unwrap_or_else(|| panic!("missing decoded T29 position {position}"));
        assert_eq!(
            fact.value().to_string(),
            expected_price["value"].as_str().unwrap()
        );
        assert_eq!(fact.exponent(), expected_price["exp"].as_u64().unwrap());
        assert_eq!(
            fact.last_updated_slot().get(),
            expected_price["lastUpdatedSlot"].as_u64().unwrap()
        );
        assert_eq!(
            fact.unix_timestamp(),
            expected_price["unixTimestamp"].as_u64().unwrap()
        );
    }

    // Layer K: feed the exact T29 batch into K's planning boundary. The raw
    // original obligation is stale (expected-corrected staleByte=1), so K must
    // fail with its preserved business refusal, not bypass stale/Farm checks.
    let chain = PositionChainContext::new(
        Network::MainnetBeta,
        AccountId::new(genesis),
        batch.slot(),
        None,
        None,
        Timestamp::from_millis(1_798_233_425_000),
    )
    .unwrap();
    let snapshot = PositionSnapshot::with_observed(
        Scope::new("default", Network::MainnetBeta),
        chain,
        scan,
        batch.clone(),
        WalletAddress::parse(scope::PUBLIC_WALLET).unwrap(),
        AccountId::new(scope::PUBLIC_MARKET),
        Some(obligation),
        AccountId::new(scope::PUBLIC_RESERVE),
    )
    .unwrap();
    let request = PositionRequest::new(
        Scope::new("default", Network::MainnetBeta),
        Some(WalletAddress::parse(scope::PUBLIC_WALLET).unwrap()),
        AccountId::new(scope::PUBLIC_MARKET),
        Some(AccountId::new(scope::PUBLIC_OBLIGATION)),
        AccountId::new(scope::PUBLIC_RESERVE),
        PositionAction::deposit(1_000).unwrap(),
        PositionMode::Simulate,
    )
    .unwrap();
    let k_work = DescribePricesTask.describe_prices(&request, &snapshot);
    let failure = match k_work {
        SharedTaskResult::Failed(failure) => failure,
        SharedTaskResult::Completed(work) => panic!("T29 K must refuse stale original: {work:?}"),
    };
    assert_eq!(failure.error().code(), "ObligationStale");
    let planning = PositionPlanningInput::new(
        request,
        snapshot,
        OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(facts)),
    )
    .unwrap();
    let k_planned = KlendPlannerTask.plan_position_input(planning);
    match k_planned {
        SharedTaskResult::Failed(failure) => {
            assert_eq!(failure.error().code(), "ObligationStale");
        }
        SharedTaskResult::Completed(_) => panic!("T29 K must not accept stale original"),
    }
    // Layered boundaries are explicit: Q used the final GMA only, O decoded
    // the shared feed from that same B, and K consumed that same batch; the
    // capture's independent exploration order is not spliced into old T28 CLI.
}

#[test]
fn t47_t40_true_bytes_and_synthetic_simulation_replay_are_partitioned() {
    let raw_capture: Value = serde_json::from_str(
        &fs::read_to_string(fixture_path(
            "rpc/position-farm-mainnet/raw/farm-batch-capture.json",
        ))
        .expect("read T40 raw capture"),
    )
    .expect("T40 raw JSON");
    let raw_manifest: Value = serde_json::from_str(
        &fs::read_to_string(fixture_path("rpc/position-farm-mainnet/manifest.json"))
            .expect("read T40 manifest"),
    )
    .expect("T40 manifest JSON");
    let raw_sha = raw_manifest["originals"]["raw/farm-batch-capture.json"]["sha256"]
        .as_str()
        .expect("T40 raw capture SHA");
    assert_eq!(
        raw_sha,
        "c2f811650e2d797e7162cc03df8954cec64552ff2fc87bf70353211306483ad6"
    );
    assert_eq!(
        raw_manifest["originals"]["raw/farm-batch-summary.json"]["sha256"],
        "bdd458805a045f0da5a5e5b18fa6624d067bbf0a7c65ae788dea39d578e867b2"
    );
    let raw_exchanges = raw_capture["exchanges"].as_array().expect("raw exchanges");
    let raw_gma = raw_exchanges
        .iter()
        .find(|exchange| exchange["method"] == "getMultipleAccounts")
        .expect("T40 raw gma");
    let raw_addresses = raw_gma["params"][0]
        .as_array()
        .expect("T40 raw gma addresses");
    let raw_values = raw_gma["response"]["result"]["value"]
        .as_array()
        .expect("T40 raw gma values");
    let raw_by_address: std::collections::BTreeMap<String, Value> = raw_addresses
        .iter()
        .zip(raw_values)
        .map(|(address, value)| {
            (
                address.as_str().expect("raw address").to_string(),
                value.clone(),
            )
        })
        .collect();
    let raw_gpa_result = raw_exchanges
        .iter()
        .find(|exchange| exchange["method"] == "getProgramAccounts")
        .expect("T40 raw gpa")["response"]["result"]
        .clone();
    let raw_genesis = raw_exchanges
        .iter()
        .find(|exchange| exchange["method"] == "getGenesisHash")
        .expect("T40 raw genesis")["response"]["result"]
        .clone();

    let manifest: Value = serde_json::from_str(
        &fs::read_to_string(fixture_path("klend/position/scope/farm-cli/manifest.json"))
            .expect("read T47 manifest"),
    )
    .expect("T47 manifest JSON");
    assert_eq!(manifest["synthetic"], Value::Bool(true));
    assert_eq!(manifest["fixtureSet"], "klend/position/scope/farm-cli");
    assert_eq!(manifest["baseCaptureSha256"], raw_sha);
    assert_eq!(
        manifest["history"]["t28OriginalRecordings"],
        "fixtures/rpc/position-mainnet/ preserved unchanged"
    );
    assert!(fixture_path("rpc/position-scope-mainnet/replay/deposit.json").is_file());
    assert!(fixture_path("rpc/position-mainnet/cases/deposit_1000.json").is_file());
    let t37_manifest: Value = serde_json::from_str(
        &fs::read_to_string(fixture_path("klend/position/scope/cli/manifest.json"))
            .expect("read T37 manifest"),
    )
    .expect("T37 manifest JSON");
    assert_eq!(t37_manifest["synthetic"], Value::Bool(true));
    assert_eq!(t37_manifest["cases"].as_array().unwrap().len(), 4);

    let cases = manifest["cases"].as_array().expect("T47 cases");
    assert_eq!(cases.len(), 4);
    for case in cases {
        let fixture_key = case["fixture"].as_str().expect("fixture key");
        let fixture: Value = serde_json::from_str(
            &fs::read_to_string(fixture_path(fixture_key)).expect("read T47 replay fixture"),
        )
        .expect("T47 replay JSON");
        assert_eq!(fixture["synthetic"], Value::Bool(true));
        assert_eq!(fixture["expected"]["status"], "simulated");
        assert_eq!(fixture["expected"]["exitCode"], 0);
        assert_eq!(fixture["expected"]["submitted"], false);
        assert_eq!(fixture["expected"]["previewFiles"], 0);
        assert_eq!(fixture["expected"]["signerContacts"], 0);
        assert_eq!(fixture["expected"]["sendTransactionCalls"], 0);
        assert_eq!(fixture["expected"]["signatureStatusCalls"], 0);
        assert_eq!(fixture["baseCaptureSha256"], raw_sha);
        assert_eq!(fixture["syntheticSimulationResponse"], Value::Bool(true));
        assert_eq!(fixture["explorationResponsesSynthetic"], Value::Bool(true));
        assert!(
            fixture["simulationResponseNote"]
                .as_str()
                .expect("simulation note")
                .contains("synthetic")
        );
        assert!(
            fixture["trueRawBytes"]
                .as_str()
                .expect("true raw note")
                .contains("unchanged T40 raw capture bytes")
        );
        let adjusted: std::collections::BTreeSet<String> = fixture["syntheticAdjustments"]
            .as_array()
            .expect("synthetic adjustments")
            .iter()
            .filter_map(|entry| entry["account"].as_str())
            .map(str::to_string)
            .collect();
        let exchanges = fixture["exchanges"].as_array().expect("replay exchanges");
        let genesis = exchanges
            .iter()
            .find(|exchange| exchange["method"] == "getGenesisHash")
            .expect("replay genesis");
        assert_eq!(genesis["result"], raw_genesis);
        let gpa = exchanges
            .iter()
            .find(|exchange| exchange["method"] == "getProgramAccounts")
            .expect("replay gpa");
        assert_eq!(gpa["result"], raw_gpa_result);
        let mut gma_count = 0usize;
        let mut simulate_count = 0usize;
        for exchange in exchanges {
            let method = exchange["method"].as_str().expect("method");
            assert!(matches!(
                exchange["transport"].as_str(),
                Some("read" | "tx")
            ));
            assert!(!matches!(
                method,
                "sendTransaction" | "getSignatureStatuses" | "getSlot" | "getBlockTime"
            ));
            match method {
                "getAccountInfo" => {
                    let address = exchange["params"][0].as_str().expect("account address");
                    if !adjusted.contains(address) {
                        assert_eq!(
                            exchange["result"]["value"], raw_by_address[address],
                            "exploration account bytes must remain true T40 raw bytes for {address}"
                        );
                    }
                    assert_eq!(
                        exchange["result"]["context"]["slot"],
                        fixture["slots"]["scanSlot"]
                    );
                }
                "getMultipleAccounts" => {
                    gma_count += 1;
                    assert_eq!(
                        exchange["params"][1]["minContextSlot"],
                        fixture["slots"]["F"]
                    );
                    assert_eq!(exchange["result"]["context"]["slot"], fixture["slots"]["B"]);
                    let addresses = exchange["params"][0].as_array().unwrap();
                    let values = exchange["result"]["value"].as_array().unwrap();
                    assert_eq!(addresses.len(), values.len());
                    for (address, value) in addresses.iter().zip(values) {
                        let address = address.as_str().unwrap();
                        if !adjusted.contains(address) {
                            assert_eq!(
                                value, &raw_by_address[address],
                                "final B bytes must remain true T40 raw bytes for {address}"
                            );
                        }
                    }
                }
                "simulateTransaction" => {
                    simulate_count += 1;
                    assert_eq!(exchange["transport"], "tx");
                    assert_eq!(
                        exchange["result"]["context"]["slot"],
                        fixture["slots"]["blockhashContextSlot"]
                    );
                    assert_eq!(exchange["result"]["value"]["err"], Value::Null);
                    assert!(
                        !exchange["result"]["value"]["accounts"]
                            .as_array()
                            .unwrap()
                            .is_empty()
                    );
                }
                _ => {}
            }
        }
        assert_eq!(gma_count, 1, "one final batch per replay case");
        assert_eq!(simulate_count, 1, "one synthetic simulate per replay case");
    }
}
