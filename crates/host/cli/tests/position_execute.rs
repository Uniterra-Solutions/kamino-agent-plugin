//! T18 shared confirmation, signing and broadcast wiring acceptance.
//!
//! Counterexamples come first: the formal configuration stays closed and no
//! URL/environment/test switch/HostConfig value elevates it; unknown previews,
//! wrong signer identities/providers/signatures, fee/rent failures and missing
//! sockets stop before broadcast with exact effect counts. Positive evidence
//! runs the same isolated assembly (path-mounted authorization and execution
//! modules, runtime signer key, temp root store, scripted single endpoint)
//! through simulate -> execute -> claim -> sign once -> local verify -> freeze
//! -> send once -> confirmed, with a fresh blockhash re-simulation. Production
//! shaped CLI tests then mount the reviewed production constructor through the
//! shared position CLI entry with the same scripted endpoint and fake signer.

mod position_support;

#[path = "../src/host/tasks/authorization.rs"]
mod authorization;

#[path = "../src/host/tasks/execution.rs"]
mod execution;

#[path = "../src/position_cli.rs"]
mod position_cli;

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use base64::Engine as _;
use serde_json::{Value, json};
use uniclaviger_component_task_contract::contracts::{
    PreviewStoreTask, SubmitTransactionTask, TaskContract, TaskDescriptor,
};
use uniclaviger_component_wallet_binding::binding_task::{
    BindingTaskInput, BindingTaskOutcome, UnbindBindingInput, UnbindBindingOutcome,
    ViewBindingInput, ViewBindingOutcome,
};
use uniclaviger_component_wallet_binding::{ValidateAddressInput, ValidateAddressOutcome};
use uniclaviger_component_write_transaction::PositionExecutionAuthority;
use uniclaviger_data::contracts::{
    ConditionalWriteProposal, ConfirmationOutcome, ExternalEvidence, KlendReadRequest,
    MetricsReadRequest, OutputMode, OutputRequest, PortfolioReadRequest, ProcessResult,
    RebindConfirmation, RenderedOutput,
};
use uniclaviger_data::position::{
    PlannedPosition, PositionError, PositionMode, PositionPlan, PositionPlanUsage,
    PositionPlanningInput, PositionRequest, PositionSnapshot, PositionStatus, PositionTaskResult,
    PreviewState,
};
use uniclaviger_data::shapes::{
    AccountId, RequestId, RequestId as Rid, Revision, SafeError, Scope, Slot, Timestamp,
    WalletAddress,
};
use uniclaviger_data::signer::{SignMessageRequest, SignedMessage};
use uniclaviger_data::write::{
    ConfirmationDigest, MessageDigest, SignatureBytes, SignedTransaction, SignerPublicKey,
    SignerSocketPath, UnsignedMessage,
};
use uniclaviger_host::{
    HostPositionSession, HostRetryPolicy, HostStatus, HostTasks, PositionHostOutcome,
    PositionHostRequest, PositionNonceSource, PositionPlannerPort, RealTaskRunner,
};
use uniclaviger_rpc::PositionReadEndpoint;
use uniclaviger_store::{LocalStore, PreviewStoreTask as StorePreviewTask, StoreTaskOutcome};
use uniclaviger_tx_submit::SendOutcome;

use position_cli::{
    CliTerminal, ProductionHostDependencies, hosted_exit_code, run_production_with,
};
use position_support::rpc::{
    fixture_plan_evidence, fixture_post_accounts, observed_position_fixture,
    scripted_observed_snapshot, scripted_post_accounts,
};
use position_support::*;

const ENDPOINT: &str = "https://rpc.position-execute.invalid/rpc";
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
}

fn push_compile_and_sim(
    rpc: &ScriptedRpc,
    plan: &PositionPlan,
    blockhash: &str,
    last_valid: u64,
    fee: u64,
    rent: u64,
) {
    rpc.push_http_json(
        "getLatestBlockhash",
        200,
        json!({
            "context": {"slot": FIXED_SLOT},
            "value": {"blockhash": blockhash, "lastValidBlockHeight": last_valid},
        }),
    );
    rpc.push_http_json(
        "getFeeForMessage",
        200,
        json!({"context": {"slot": FIXED_SLOT}, "value": fee}),
    );
    for _ in plan.rent() {
        rpc.push_http_json("getMinimumBalanceForRentExemption", 200, json!(rent));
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

fn push_confirmed_status(rpc: &ScriptedRpc, status: &str) {
    rpc.push_http_json(
        "getSignatureStatuses",
        200,
        json!({
            "context": {"slot": FIXED_SLOT},
            "value": [{
                "slot": FIXED_SLOT,
                "confirmations": if status == "finalized" { Value::Null } else { json!(1) },
                "err": null,
                "confirmationStatus": status,
            }],
        }),
    );
}

struct ScriptedPlanner {
    plan: PositionPlan,
    descriptors: Rc<RefCell<Vec<TaskDescriptor>>>,
}

impl ScriptedPlanner {
    fn new(plan: PositionPlan) -> Self {
        Self {
            plan,
            descriptors: Rc::new(RefCell::new(Vec::new())),
        }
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
        _input: PositionPlanningInput,
    ) -> PositionTaskResult<PlannedPosition> {
        self.descriptors.borrow_mut().push(task);
        PositionTaskResult::Completed(PlannedPosition::new(
            self.plan.clone(),
            PositionPlanUsage::ExecuteAllowed,
        ))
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

struct FixedNonce {
    calls: usize,
}

impl FixedNonce {
    fn new() -> Self {
        Self { calls: 0 }
    }
}

impl PositionNonceSource for FixedNonce {
    fn next_nonce(&mut self, _now: Timestamp) -> String {
        self.calls += 1;
        FIXTURE_NONCE.to_string()
    }
}

/// Isolated test HostTasks assembly: it mounts the path-included production
/// authorization + execution modules, wraps a real store/signer/transport and
/// overrides only the inspected v2 execution port methods. The production
/// `RealTaskRunner` remains default-closed and is used only for simulation.
struct AuthorizedTasks {
    inner: RealTaskRunner,
    store: LocalStore,
    transport: ScriptedTxTransport,
    endpoint: String,
    socket: SignerSocketPath,
    wiring: authorization::FormalExecutionWiring,
    engine: execution::PositionExecutionState,
}

impl AuthorizedTasks {
    fn new(root: &TempRoot, rpc: &ScriptedRpc, socket: SignerSocketPath) -> Self {
        let store = root.store();
        Self {
            inner: RealTaskRunner::offline(store.clone()),
            store,
            transport: rpc.tx_transport(),
            endpoint: rpc.endpoint().to_string(),
            socket,
            wiring: authorization::FormalExecutionWiring::reviewed_d1_b(),
            engine: execution::PositionExecutionState::new(),
        }
    }

    fn enabled(&mut self) -> bool {
        self.wiring.authority() == PositionExecutionAuthority::ExplicitlyAuthorized
    }
}

impl HostTasks for AuthorizedTasks {
    fn binding_task(&mut self, input: BindingTaskInput) -> BindingTaskOutcome {
        self.inner.binding_task(input)
    }
    fn view_binding(&mut self, input: ViewBindingInput) -> ViewBindingOutcome {
        self.inner.view_binding(input)
    }
    fn unbind_binding(&mut self, input: UnbindBindingInput) -> UnbindBindingOutcome {
        self.inner.unbind_binding(input)
    }
    fn query_task(
        &mut self,
        task: TaskDescriptor,
        input: uniclaviger_component_positions_query::query_task::QueryTaskInput,
    ) -> uniclaviger_component_positions_query::query_task::QueryTaskOutcome {
        self.inner.query_task(task, input)
    }
    fn validate_address(&mut self, input: ValidateAddressInput) -> ValidateAddressOutcome {
        self.inner.validate_address(input)
    }
    fn read_binding(&mut self, input: Scope) -> uniclaviger_store::StoreReadOutcome {
        self.inner.read_binding(input)
    }
    fn confirm_rebind(&mut self, input: RebindConfirmation) -> ProcessResult<ConfirmationOutcome> {
        self.inner.confirm_rebind(input)
    }
    fn store_binding(&mut self, input: ConditionalWriteProposal) -> StoreTaskOutcome {
        self.inner.store_binding(input)
    }
    fn collect_portfolio(&mut self, input: PortfolioReadRequest) -> ExternalEvidence {
        self.inner.collect_portfolio(input)
    }
    fn collect_klend(&mut self, task: TaskDescriptor, input: KlendReadRequest) -> ExternalEvidence {
        self.inner.collect_klend(task, input)
    }
    fn collect_metrics(&mut self, input: MetricsReadRequest) -> ExternalEvidence {
        self.inner.collect_metrics(input)
    }
    fn project_output(
        &mut self,
        task: TaskDescriptor,
        input: OutputRequest,
    ) -> ProcessResult<RenderedOutput> {
        self.inner.project_output(task, input)
    }

    fn position_execution_authority(&mut self) -> PositionExecutionAuthority {
        self.wiring.authority()
    }
    fn position_load_preview(
        &mut self,
        task: TaskDescriptor,
        digest: ConfirmationDigest,
        now: Timestamp,
    ) -> Result<uniclaviger_data::position::PreviewRecord, PositionError> {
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
    ) -> Result<uniclaviger_data::position::PreviewRecord, PositionError> {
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
        input: (UnsignedMessage, Rid, String),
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
    ) -> Result<uniclaviger_data::position::PreviewRecord, PositionError> {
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

fn run_position(
    root: &TempRoot,
    rpc: &ScriptedRpc,
    request: PositionRequest,
    clock_millis: i64,
    planner: &mut ScriptedPlanner,
    nonce: &mut FixedNonce,
    authorized: Option<&SignerSocketPath>,
) -> (Option<PositionHostOutcome>, ScriptedHostIo, bool) {
    let endpoint = PositionReadEndpoint::parse(rpc.endpoint()).unwrap();
    let clock = TestClock::fixed(clock_millis);
    let mut io = ScriptedHostIo::new();
    let outcome = match authorized {
        None => {
            let mut tasks = RealTaskRunner::offline(root.store());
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
                planner,
                nonce,
            );
            Some(session.run(PositionHostRequest {
                request,
                request_id: RequestId(FIXED_REQUEST_ID.to_string()),
                output_mode: OutputMode::Json,
            }))
        }
        Some(socket) => {
            let mut tasks = AuthorizedTasks::new(root, rpc, socket.clone());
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
                planner,
                nonce,
            );
            Some(session.run(PositionHostRequest {
                request,
                request_id: RequestId(FIXED_REQUEST_ID.to_string()),
                output_mode: OutputMode::Json,
            }))
        }
    };
    (outcome, io, true)
}

struct ExecuteHarness {
    root: TempRoot,
    key: RuntimeKey,
    signer: FakeSignerServer,
    plan: PositionPlan,
    digest: ConfirmationDigest,
    preview_simulation_message: Vec<u8>,
}

fn create_preview(
    root: &TempRoot,
    plan: PositionPlan,
    blockhash: &str,
    fee: u64,
    rent: u64,
) -> (ConfirmationDigest, Vec<u8>) {
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_read(&rpc, &plan);
    push_compile_and_sim(
        &rpc,
        &plan,
        blockhash,
        FIXED_LAST_VALID_BLOCK_HEIGHT,
        fee,
        rent,
    );
    let mut planner = ScriptedPlanner::new(plan.clone());
    let mut nonce = FixedNonce::new();
    let request = request_for(&plan, PositionMode::Simulate);
    let (outcome, io, _) = run_position(
        root,
        &rpc,
        request,
        FIXED_NOW_MILLIS,
        &mut planner,
        &mut nonce,
        None,
    );
    let outcome = outcome.unwrap();
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("simulated report");
    assert_eq!(report.status(), PositionStatus::Simulated);
    let digest = report.confirmation_digest().expect("preview digest");
    let message = report
        .simulation()
        .expect("simulation receipt")
        .message()
        .bytes()
        .to_vec();
    (digest, message)
}

fn prepare_execute(
    prefix: &str,
    mode: SignerMode,
    blockhash_for_preview: &str,
    _blockhash_for_execute: &str,
) -> ExecuteHarness {
    let root = TempRoot::new(prefix);
    let key = RuntimeKey::generate();
    let plan = plan_for_wallet(&key.wallet());
    let signer = FakeSignerServer::start(root.path(), key.clone(), mode);
    let (digest, preview_simulation_message) =
        create_preview(&root, plan.clone(), blockhash_for_preview, 5_000, 2_000_000);
    ExecuteHarness {
        root,
        key,
        signer,
        plan,
        digest,
        preview_simulation_message,
    }
}

fn execute_script(
    harness: &ExecuteHarness,
    rpc: &ScriptedRpc,
    blockhash: &str,
    last_valid: u64,
    fee: u64,
    rent: u64,
    block_height: u64,
) {
    push_read(rpc, &harness.plan);
    push_compile_and_sim(rpc, &harness.plan, blockhash, last_valid, fee, rent);
    rpc.push_http_json("getBlockHeight", 200, json!(block_height));
}

fn run_execute(
    harness: &ExecuteHarness,
    rpc: &ScriptedRpc,
    clock_millis: i64,
    socket: Option<&SignerSocketPath>,
) -> (PositionHostOutcome, ScriptedHostIo) {
    let mut planner = ScriptedPlanner::new(harness.plan.clone());
    let mut nonce = FixedNonce::new();
    let request = request_for(&harness.plan, PositionMode::Execute(harness.digest));
    let (outcome, io, _) = run_position(
        &harness.root,
        rpc,
        request,
        clock_millis,
        &mut planner,
        &mut nonce,
        Some(socket.unwrap_or(&harness.signer.socket_path())),
    );
    (outcome.unwrap(), io)
}

fn assert_no_send_or_status(rpc: &ScriptedRpc) {
    assert!(rpc.sent_transaction_bytes().is_empty());
    assert!(
        !rpc.methods()
            .iter()
            .any(|method| method == "sendTransaction"),
        "no broadcast may occur"
    );
    assert!(
        !rpc.methods()
            .iter()
            .any(|method| method == "getSignatureStatuses"),
        "no status query may occur"
    );
}

// ------------------------------ negative cases first ----------------------

#[test]
fn formal_configuration_stays_closed_without_runtime_elevation() {
    let root = TempRoot::new("exec-formal-closed");
    let mut runner = RealTaskRunner::offline(root.store());
    assert_eq!(
        HostTasks::position_execution_authority(&mut runner),
        PositionExecutionAuthority::Disabled
    );
    let config = uniclaviger_host::HostConfig::standard()
        .with_rpc_url("https://elevation.invalid/rpc")
        .with_write_attempts(9, 9);
    let mut live = RealTaskRunner::live(root.store(), &config);
    assert_eq!(
        HostTasks::position_execution_authority(&mut live),
        PositionExecutionAuthority::Disabled
    );
    let socket = SignerSocketPath::parse("/tmp/t18-closed-never.sock").unwrap();
    let config_with_signer = config.clone().with_signer_socket(socket.clone());
    let mut live_signer = RealTaskRunner::live(root.store(), &config_with_signer);
    assert_eq!(
        HostTasks::position_execution_authority(&mut live_signer),
        PositionExecutionAuthority::Disabled
    );
    let closed_rpc = ScriptedRpc::empty(ENDPOINT);
    let mut built_closed = RealTaskRunner::offline(root.store())
        .with_write_transport(Box::new(closed_rpc.tx_transport()))
        .with_write_rpc_url("https://elevation.invalid/rpc")
        .with_signer_socket(socket.clone());
    assert_eq!(
        HostTasks::position_execution_authority(&mut built_closed),
        PositionExecutionAuthority::Disabled
    );
    // Default formal wiring is closed; only the explicit reviewed D1 B value
    // can open it, and it reads no URL/env/HostConfig input.
    assert!(authorization::FormalExecutionWiring::default().is_closed());
    assert_eq!(
        authorization::FormalExecutionWiring::default().authority(),
        PositionExecutionAuthority::Disabled
    );
    assert_eq!(
        authorization::FormalExecutionWiring::reviewed_d1_b().authority(),
        PositionExecutionAuthority::ExplicitlyAuthorized
    );
    assert_eq!(
        authorization::FormalExecutionWiring::production_d1_b().authority(),
        PositionExecutionAuthority::ExplicitlyAuthorized
    );
    assert!(authorization::default_formal_execution_wiring().is_closed());

    let production_endpoint = PositionReadEndpoint::parse(ENDPOINT).unwrap();
    let production_rpc = ScriptedRpc::empty(ENDPOINT);
    let mut production_runner = RealTaskRunner::production_d1_b(
        root.store(),
        production_endpoint,
        Box::new(production_rpc.tx_transport()),
        Some(socket.clone()),
    );
    assert_eq!(
        HostTasks::position_execution_authority(&mut production_runner),
        PositionExecutionAuthority::ExplicitlyAuthorized
    );
    let cli_source =
        fs::read_to_string(workspace_root().join("crates/host/cli/src/position_cli.rs")).unwrap();
    assert!(cli_source.contains("RealTaskRunner::production_d1_b("));
    assert!(!cli_source.contains("RealTaskRunner::offline("));

    let auth_source = fs::read_to_string(
        workspace_root().join("crates/host/cli/src/host/tasks/authorization.rs"),
    )
    .unwrap();
    let auth_code: String = auth_source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    for forbidden in [
        "std::env",
        "env::var",
        "UNICLAVIGER_",
        "cfg(",
        "with_rpc_url",
        "HostConfig",
    ] {
        assert!(
            !auth_code.contains(forbidden),
            "authorization wiring must not consult {forbidden}"
        );
    }
    let execution_source =
        fs::read_to_string(workspace_root().join("crates/host/cli/src/host/tasks/execution.rs"))
            .unwrap();
    let execution_code: String = execution_source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    for forbidden in ["std::env", "env::var", "UNICLAVIGER_SIGNER", "cfg("] {
        assert!(
            !execution_code.contains(forbidden),
            "execution wiring must not consult {forbidden}"
        );
    }
    // Every default-closed port refuses before touching store/signer/RPC.
    let digest = ConfirmationDigest::from_bytes([0x11; 32]);
    let now = Timestamp::from_millis(FIXED_NOW_MILLIS);
    let message = UnsignedMessage::new(vec![0x80, 1, 2, 3]).unwrap();
    assert_eq!(
        HostTasks::position_load_preview(&mut runner, PreviewStoreTask::descriptor(), digest, now)
            .unwrap_err(),
        PositionError::ExecutionDisabled
    );
    assert_eq!(
        HostTasks::position_claim_preview(
            &mut runner,
            PreviewStoreTask::descriptor(),
            digest,
            Revision::INITIAL,
            now
        )
        .unwrap_err(),
        PositionError::ExecutionDisabled
    );
    assert_eq!(
        HostTasks::position_signer_identity(
            &mut runner,
            uniclaviger_component_task_contract::contracts::SignMessageTask::descriptor()
        )
        .unwrap_err(),
        PositionError::ExecutionDisabled
    );
    assert_eq!(
        HostTasks::position_signer_request(
            &mut runner,
            uniclaviger_component_task_contract::contracts::PrepareSignRequestTask::descriptor(),
            (
                message,
                Rid(FIXED_REQUEST_ID.to_string()),
                "kamino-position-v2".to_string()
            )
        )
        .unwrap_err(),
        PositionError::ExecutionDisabled
    );
    assert_eq!(
        HostTasks::position_block_height(
            &mut runner,
            uniclaviger_component_task_contract::contracts::ReadPositionBlockHeightTask::descriptor(
            )
        )
        .unwrap_err(),
        PositionError::ExecutionDisabled
    );
    // V1 bare sign/submit/resend entries are fixed refused.
    let dummy = SignedTransaction::new(
        vec![1u8; 100],
        SignatureBytes::from_bytes([0x22; 64]),
        MessageDigest::from_bytes([0x44; 32]),
    )
    .unwrap();
    assert_eq!(
        HostTasks::sign_message(
            &mut runner,
            uniclaviger_component_task_contract::contracts::SignMessageTask::descriptor(),
            Rid(FIXED_REQUEST_ID.to_string()),
            &UnsignedMessage::new(vec![0x80, 1]).unwrap(),
            "ctx",
            &SignerPublicKey::from_bytes([0x33; 32])
        )
        .unwrap_err(),
        uniclaviger_data::write::WriteErrorCode::UnsupportedOperation
    );
    assert_eq!(
        HostTasks::submit_transaction(&mut runner, SubmitTransactionTask::descriptor(), &dummy)
            .unwrap_err(),
        uniclaviger_data::write::WriteErrorCode::UnsupportedOperation
    );
    assert_eq!(
        HostTasks::resend_transaction(&mut runner, &dummy).unwrap_err(),
        uniclaviger_data::write::WriteErrorCode::UnsupportedOperation
    );
    assert_eq!(
        HostTasks::signature_status(
            &mut runner,
            uniclaviger_component_task_contract::contracts::CheckSignatureStatusTask::descriptor(),
            &SignatureBytes::from_bytes([0x22; 64])
        )
        .unwrap_err(),
        uniclaviger_data::write::WriteErrorCode::UnsupportedOperation
    );
    assert_eq!(
        HostTasks::assemble_signed_transaction(
            &mut runner,
            uniclaviger_solana_tx::AssembleRequest {
                unsigned_message: UnsignedMessage::new(vec![0x80, 1]).unwrap(),
                signature: SignatureBytes::from_bytes([0x22; 64]),
                signer_public_key: SignerPublicKey::from_bytes([0x33; 32]),
                expected_fee_payer: AccountId::new(harness_wallet_text()),
            }
        )
        .unwrap_err(),
        uniclaviger_data::write::WriteErrorCode::UnsupportedOperation
    );
    assert_eq!(
        HostTasks::signer_identity(
            &mut runner,
            &SignerSocketPath::parse("/tmp/t18-never-opened.sock").unwrap()
        )
        .unwrap_err(),
        uniclaviger_data::write::WriteErrorCode::UnsupportedOperation
    );
    // Even the reviewed production runner keeps the v1 bare sign/submit/
    // resend/status entries fixed refused; v2 only runs through the execution
    // port.
    assert_eq!(
        HostTasks::sign_message(
            &mut production_runner,
            uniclaviger_component_task_contract::contracts::SignMessageTask::descriptor(),
            Rid(FIXED_REQUEST_ID.to_string()),
            &UnsignedMessage::new(vec![0x80, 1]).unwrap(),
            "ctx",
            &SignerPublicKey::from_bytes([0x33; 32])
        )
        .unwrap_err(),
        uniclaviger_data::write::WriteErrorCode::UnsupportedOperation
    );
    assert_eq!(
        HostTasks::submit_transaction(
            &mut production_runner,
            SubmitTransactionTask::descriptor(),
            &dummy
        )
        .unwrap_err(),
        uniclaviger_data::write::WriteErrorCode::UnsupportedOperation
    );
    assert_eq!(
        HostTasks::resend_transaction(&mut production_runner, &dummy).unwrap_err(),
        uniclaviger_data::write::WriteErrorCode::UnsupportedOperation
    );
    assert_eq!(
        HostTasks::signature_status(
            &mut production_runner,
            uniclaviger_component_task_contract::contracts::CheckSignatureStatusTask::descriptor(),
            &SignatureBytes::from_bytes([0x22; 64])
        )
        .unwrap_err(),
        uniclaviger_data::write::WriteErrorCode::UnsupportedOperation
    );
}

fn harness_wallet_text() -> String {
    RuntimeKey::generate().wallet().as_str().to_string()
}

#[test]
fn unknown_preview_digest_is_refused_with_zero_signer_and_send() {
    let root = TempRoot::new("exec-missing-preview");
    let key = RuntimeKey::generate();
    let plan = plan_for_wallet(&key.wallet());
    let signer = FakeSignerServer::start(root.path(), key.clone(), SignerMode::Normal);
    let rpc = ScriptedRpc::empty(ENDPOINT);
    let digest = ConfirmationDigest::from_bytes([0x77; 32]);
    let mut planner = ScriptedPlanner::new(plan.clone());
    let mut nonce = FixedNonce::new();
    let request = request_for(&plan, PositionMode::Execute(digest));
    let (outcome, io, _) = run_position(
        &root,
        &rpc,
        request,
        FIXED_NOW_MILLIS,
        &mut planner,
        &mut nonce,
        Some(&signer.socket_path()),
    );
    let outcome = outcome.unwrap();
    assert_eq!(outcome.status, HostStatus::Reported);
    assert!(outcome.output_written);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("sealed refusal report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.error(), Some(PositionError::PreviewUnavailable));
    assert!(
        outcome
            .errors
            .iter()
            .any(|error| *error == PositionError::PreviewUnavailable),
        "expected PreviewUnavailable, got {:?}",
        outcome.errors
    );
    signer.assert_zero_contact();
    rpc.assert_no_calls();
    io.assert_no_prompts();
}

#[test]
fn wrong_identity_key_stops_before_claim_sign_and_send() {
    let harness = prepare_execute(
        "exec-wrong-identity",
        SignerMode::WrongIdentityKey,
        FIXED_BLOCKHASH,
        FIXED_BLOCKHASH,
    );
    let rpc = ScriptedRpc::empty(ENDPOINT);
    execute_script(
        &harness,
        &rpc,
        FIXED_BLOCKHASH,
        FIXED_LAST_VALID_BLOCK_HEIGHT,
        5_000,
        2_000_000,
        FIXED_BLOCK_HEIGHT,
    );
    let (outcome, io) = run_execute(&harness, &rpc, FIXED_NOW_MILLIS, None);
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.as_ref().expect("rejection report");
    assert_eq!(report.status(), PositionStatus::Rejected);
    assert_eq!(
        report.error(),
        Some(PositionError::Write {
            code: uniclaviger_data::write::WriteErrorCode::SignerIdentityMismatch,
        })
    );
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert_eq!(harness.signer.identity_calls(), 1);
    assert_eq!(harness.signer.sign_calls(), 0);
    assert_no_send_or_status(&rpc);
    io.assert_no_prompts();
    assert_eq!(io.outputs.len(), 1);
    // The preview remains available (never claimed).
    let record = match StorePreviewTask::new(&harness.root.store())
        .load(harness.digest, Timestamp::from_millis(FIXED_NOW_MILLIS))
    {
        ProcessResult::Completed(record) => record,
        other => panic!("preview must remain available: {other:?}"),
    };
    assert!(matches!(record.state(), PreviewState::Available));
}

#[test]
fn unsupported_hardware_provider_stops_with_zero_sign_and_send() {
    let harness = prepare_execute(
        "exec-hardware",
        SignerMode::HardwareProvider,
        FIXED_BLOCKHASH,
        FIXED_BLOCKHASH,
    );
    let rpc = ScriptedRpc::empty(ENDPOINT);
    execute_script(
        &harness,
        &rpc,
        FIXED_BLOCKHASH,
        FIXED_LAST_VALID_BLOCK_HEIGHT,
        5_000,
        2_000_000,
        FIXED_BLOCK_HEIGHT,
    );
    let (outcome, _io) = run_execute(&harness, &rpc, FIXED_NOW_MILLIS, None);
    assert!(
        outcome.errors.iter().any(|error| *error
            == PositionError::Write {
                code: uniclaviger_data::write::WriteErrorCode::HardwareSignerUnavailable
            }),
        "expected hardware provider refusal, got {:?}",
        outcome.errors
    );
    assert_eq!(harness.signer.identity_calls(), 1);
    assert_eq!(harness.signer.sign_calls(), 0);
    assert_no_send_or_status(&rpc);
}

#[test]
fn wrong_signature_wrong_signed_key_and_denied_signer_never_broadcast() {
    for mode in [
        SignerMode::WrongSignature,
        SignerMode::WrongSignedKey,
        SignerMode::Denied,
        SignerMode::Locked,
    ] {
        let harness = prepare_execute("exec-sign-fail", mode, FIXED_BLOCKHASH, FIXED_BLOCKHASH);
        let rpc = ScriptedRpc::empty(ENDPOINT);
        execute_script(
            &harness,
            &rpc,
            FIXED_BLOCKHASH,
            FIXED_LAST_VALID_BLOCK_HEIGHT,
            5_000,
            2_000_000,
            FIXED_BLOCK_HEIGHT,
        );
        let (outcome, _io) = run_execute(&harness, &rpc, FIXED_NOW_MILLIS, None);
        assert_eq!(outcome.status, HostStatus::Reported, "{mode:?}");
        let report = outcome.report.as_ref().expect("rejection report");
        assert_eq!(report.status(), PositionStatus::Rejected, "{mode:?}");
        let expected = match mode {
            SignerMode::WrongSignature => PositionError::InvalidSignature,
            SignerMode::WrongSignedKey => PositionError::Write {
                code: uniclaviger_data::write::WriteErrorCode::SignerIdentityMismatch,
            },
            SignerMode::Denied => PositionError::Write {
                code: uniclaviger_data::write::WriteErrorCode::SignerDenied,
            },
            SignerMode::Locked => PositionError::Write {
                code: uniclaviger_data::write::WriteErrorCode::SignerLocked,
            },
            other => panic!("unexpected mode {other:?}"),
        };
        assert_eq!(report.error(), Some(expected), "{mode:?}");
        assert_eq!(report.submitted(), Some(false));
        assert!(report.signature().is_none());
        assert_eq!(harness.signer.identity_calls(), 1, "{mode:?}");
        assert_eq!(harness.signer.sign_calls(), 1, "{mode:?}");
        assert_no_send_or_status(&rpc);
    }
}

#[test]
fn fee_and_rent_failures_before_signing_contact_no_signer_and_send_nothing() {
    // Fee above the 5000 lamport ceiling.
    let harness = prepare_execute(
        "exec-fee",
        SignerMode::Normal,
        FIXED_BLOCKHASH,
        FIXED_BLOCKHASH,
    );
    let rpc = ScriptedRpc::empty(ENDPOINT);
    execute_script(
        &harness,
        &rpc,
        FIXED_BLOCKHASH,
        FIXED_LAST_VALID_BLOCK_HEIGHT,
        5_001,
        2_000_000,
        FIXED_BLOCK_HEIGHT,
    );
    let (outcome, _io) = run_execute(&harness, &rpc, FIXED_NOW_MILLIS, None);
    assert!(
        outcome
            .errors
            .iter()
            .any(|error| *error == PositionError::FeeExceeded),
        "expected FeeExceeded, got {:?}",
        outcome.errors
    );
    harness.signer.assert_zero_contact();
    assert_no_send_or_status(&rpc);

    // Measured rent that differs from the quoted plan is refused.
    let harness = prepare_execute(
        "exec-rent",
        SignerMode::Normal,
        FIXED_BLOCKHASH,
        FIXED_BLOCKHASH,
    );
    let rpc = ScriptedRpc::empty(ENDPOINT);
    execute_script(
        &harness,
        &rpc,
        FIXED_BLOCKHASH,
        FIXED_LAST_VALID_BLOCK_HEIGHT,
        5_000,
        2_000_001,
        FIXED_BLOCK_HEIGHT,
    );
    let (outcome, _io) = run_execute(&harness, &rpc, FIXED_NOW_MILLIS, None);
    assert!(
        outcome.errors.iter().any(|error| *error
            == PositionError::Write {
                code: uniclaviger_data::write::WriteErrorCode::BoundsExceeded
            }),
        "expected BoundsExceeded, got {:?}",
        outcome.errors
    );
    harness.signer.assert_zero_contact();
    assert_no_send_or_status(&rpc);
}

#[test]
fn missing_signer_socket_stops_at_identity_with_zero_sign_and_send() {
    let harness = prepare_execute(
        "exec-missing-socket",
        SignerMode::Normal,
        FIXED_BLOCKHASH,
        FIXED_BLOCKHASH,
    );
    let rpc = ScriptedRpc::empty(ENDPOINT);
    execute_script(
        &harness,
        &rpc,
        FIXED_BLOCKHASH,
        FIXED_LAST_VALID_BLOCK_HEIGHT,
        5_000,
        2_000_000,
        FIXED_BLOCK_HEIGHT,
    );
    let missing = missing_socket_path(harness.root.path());
    let mut planner = ScriptedPlanner::new(harness.plan.clone());
    let mut nonce = FixedNonce::new();
    let request = request_for(&harness.plan, PositionMode::Execute(harness.digest));
    let (outcome, _io, _) = run_position(
        &harness.root,
        &rpc,
        request,
        FIXED_NOW_MILLIS,
        &mut planner,
        &mut nonce,
        Some(&missing),
    );
    let outcome = outcome.unwrap();
    assert!(
        outcome.errors.iter().any(|error| *error
            == PositionError::Write {
                code: uniclaviger_data::write::WriteErrorCode::SignerUnavailable
            }),
        "expected signer unavailable, got {:?}",
        outcome.errors
    );
    harness.signer.assert_zero_contact();
    assert_no_send_or_status(&rpc);
}

// ------------------------------ positive evidence -------------------------

#[test]
fn execute_reloads_revalidates_replans_resimulates_signs_once_and_confirms() {
    let new_blockhash = bs58::encode([0x22u8; 32]).into_string();
    let harness = prepare_execute(
        "exec-happy",
        SignerMode::Normal,
        FIXED_BLOCKHASH,
        &new_blockhash,
    );
    let rpc = ScriptedRpc::empty(ENDPOINT);
    execute_script(
        &harness,
        &rpc,
        &new_blockhash,
        FIXED_LAST_VALID_BLOCK_HEIGHT,
        5_000,
        2_000_000,
        FIXED_BLOCK_HEIGHT,
    );
    rpc.push_response(
        "sendTransaction",
        ScriptResponse::EchoSubmittedSignature { status: 200 },
    );
    push_confirmed_status(&rpc, "confirmed");

    let (outcome, io) = run_execute(&harness, &rpc, FIXED_NOW_MILLIS, None);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert!(outcome.errors.is_empty());
    assert!(outcome.contract_errors.is_empty());
    assert_eq!(io.outputs.len(), 1, "exactly one rendered document");
    io.assert_no_prompts();
    assert_eq!(
        outcome.acquired_resources.len(),
        outcome.released_resources.len()
    );
    let report = outcome.report.as_ref().expect("decision report");
    assert_eq!(report.status(), PositionStatus::Confirmed);
    assert_eq!(report.submitted(), Some(true));
    assert_eq!(report.error(), None);
    assert_eq!(report.confirmation_digest(), Some(harness.digest));
    assert_eq!(
        report.expires_at(),
        Some(Timestamp::from_millis(
            FIXED_NOW_MILLIS + PREVIEW_TTL_MILLIS
        ))
    );
    let signature = report.signature().expect("confirmed signature");
    assert_eq!(
        report.simulation().unwrap().message().bytes().len() > 0,
        true
    );

    // The execute path re-fetched a fresh blockhash and re-simulated the new
    // exact message before signing; the preview digest bound neither hash.
    rpc.assert_methods(&[
        "getGenesisHash",
        "getLatestBlockhash",
        "getFeeForMessage",
        "getMinimumBalanceForRentExemption",
        "simulateTransaction",
        "getBlockHeight",
        "sendTransaction",
        "getSignatureStatuses",
    ]);
    rpc.assert_single_endpoint(ENDPOINT);
    let trace = rpc.trace();
    assert!(
        trace
            .iter()
            .filter(|entry| entry.method == "simulateTransaction")
            .count()
            == 1
    );
    let sim_encoded = trace
        .iter()
        .find(|entry| entry.method == "simulateTransaction")
        .unwrap()
        .params[0]
        .as_str()
        .unwrap();
    let envelope = base64::engine::general_purpose::STANDARD
        .decode(sim_encoded)
        .unwrap();
    assert_eq!(envelope[0], 1);
    assert!(envelope[1..65].iter().all(|byte| *byte == 0));
    let simulated_message = envelope[65..].to_vec();
    assert_eq!(
        simulated_message,
        report.simulation().unwrap().message().bytes()
    );
    assert_ne!(
        simulated_message, harness.preview_simulation_message,
        "fresh blockhash must produce and resimulate a new exact message"
    );

    // Exactly one send, one status query, same bytes as the signed message.
    let sent = rpc.sent_transaction_bytes();
    assert_eq!(sent.len(), 1);
    let inspected = inspect_transaction(&sent[0], &[]).expect("valid signed transaction");
    assert_eq!(inspected.signatures.len(), 1);
    assert_eq!(inspected.signatures[0], signature.bytes());
    assert_eq!(
        inspected.recent_blockhash_base58(),
        new_blockhash,
        "signed transaction must embed the re-simulated fresh blockhash"
    );
    inspected
        .verify_signature(&harness.key.public_key_bytes())
        .expect("runtime signer signature verifies independently");
    assert_eq!(inspected.message_bytes, simulated_message);

    // Signer saw exactly one identity read and one exact-message signature.
    assert_eq!(harness.signer.identity_calls(), 1);
    assert_eq!(harness.signer.sign_calls(), 1);
    let requests = harness.signer.requests();
    assert_eq!(requests.len(), 1);
    let signed_bytes = base64::engine::general_purpose::STANDARD
        .decode(requests[0]["message_bytes"].as_str().unwrap())
        .unwrap();
    assert_eq!(signed_bytes, simulated_message);
    assert_eq!(requests[0]["request_id"], FIXED_REQUEST_ID);
    assert_eq!(requests[0]["context"], "kamino-position-v2");
    assert!(!requests[0].to_string().contains("passphrase"));

    // Stored preview record is now confirmed with the queryable signature.
    let stored = match StorePreviewTask::new(&harness.root.store())
        .load(harness.digest, Timestamp::from_millis(FIXED_NOW_MILLIS + 1))
    {
        ProcessResult::Completed(record) => record,
        other => panic!("confirmed preview record must load: {other:?}"),
    };
    assert!(matches!(
        stored.state(),
        PreviewState::Confirmed { signature: stored_sig, slot, .. }
            if *stored_sig == signature && *slot == Slot(FIXED_SLOT)
    ));

    let document: Value = serde_json::from_str(&io.outputs[0].content).unwrap();
    assert_eq!(document["schemaVersion"], "tx-output/v2");
    assert_eq!(document["mode"], "execute");
    assert_eq!(document["status"], "confirmed");
    assert_eq!(document["submitted"], true);
    assert_eq!(document["signature"], signature.to_base58());
    assert_eq!(document["confirmationDigest"], harness.digest.to_hex());
    for forbidden in [
        "PRIVATE KEY",
        "passphrase",
        "secretKey",
        "seed_phrase",
        "control_socket",
    ] {
        assert!(!io.outputs[0].content.contains(forbidden));
    }
}

#[test]
fn failed_resimulation_after_fresh_blockhash_stops_before_signer_and_send() {
    let new_blockhash = bs58::encode([0x33u8; 32]).into_string();
    let harness = prepare_execute(
        "exec-resim-fail",
        SignerMode::Normal,
        FIXED_BLOCKHASH,
        &new_blockhash,
    );
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_read(&rpc, &harness.plan);
    rpc.push_http_json(
        "getLatestBlockhash",
        200,
        json!({
            "context": {"slot": FIXED_SLOT},
            "value": {"blockhash": new_blockhash, "lastValidBlockHeight": FIXED_LAST_VALID_BLOCK_HEIGHT},
        }),
    );
    rpc.push_http_json(
        "getFeeForMessage",
        200,
        json!({"context": {"slot": FIXED_SLOT}, "value": 5_000}),
    );
    for _ in harness.plan.rent() {
        rpc.push_http_json("getMinimumBalanceForRentExemption", 200, json!(2_000_000));
    }
    rpc.push_http_json(
        "simulateTransaction",
        200,
        json!({
            "context": {"slot": FIXED_SLOT},
            "value": {
                "err": {"InstructionError": [0, "Custom"]},
                "logs": [],
                "unitsConsumed": 123u64,
                "accounts": accounts_json(&harness.plan, 8_000, "Ag=="),
            },
        }),
    );
    let (outcome, _io) = run_execute(&harness, &rpc, FIXED_NOW_MILLIS, None);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    let report = outcome.report.as_ref().expect("simulation failure report");
    assert_eq!(report.status(), PositionStatus::SimulationFailed);
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    harness.signer.assert_zero_contact();
    assert_no_send_or_status(&rpc);
    rpc.assert_methods(&[
        "getGenesisHash",
        "getLatestBlockhash",
        "getFeeForMessage",
        "getMinimumBalanceForRentExemption",
        "simulateTransaction",
    ]);
}

#[test]
fn post_signature_expiry_before_broadcast_keeps_signature_and_sends_zero() {
    let harness = prepare_execute(
        "exec-post-expiry",
        SignerMode::Normal,
        FIXED_BLOCKHASH,
        FIXED_BLOCKHASH,
    );
    let rpc = ScriptedRpc::empty(ENDPOINT);
    execute_script(
        &harness,
        &rpc,
        FIXED_BLOCKHASH,
        FIXED_LAST_VALID_BLOCK_HEIGHT,
        5_000,
        2_000_000,
        FIXED_LAST_VALID_BLOCK_HEIGHT + 1,
    );
    let (outcome, io) = run_execute(&harness, &rpc, FIXED_NOW_MILLIS, None);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    let report = outcome.report.as_ref().expect("expiry report");
    assert_eq!(report.status(), PositionStatus::Unknown);
    assert_eq!(report.submitted(), None);
    assert!(report.signature().is_some(), "signature stays queryable");
    assert_eq!(
        report.error(),
        Some(PositionError::Write {
            code: uniclaviger_data::write::WriteErrorCode::BlockhashExpired
        })
    );
    assert_eq!(harness.signer.sign_calls(), 1);
    assert_no_send_or_status(&rpc);
    assert_eq!(io.outputs.len(), 1);
    let stored = match StorePreviewTask::new(&harness.root.store())
        .load(harness.digest, Timestamp::from_millis(FIXED_NOW_MILLIS + 1))
    {
        ProcessResult::Completed(record) => record,
        other => panic!("frozen preview record must remain: {other:?}"),
    };
    assert!(matches!(stored.state(), PreviewState::Frozen { .. }));
}

// --------------------- production-shaped CLI wiring ----------------------

const COMMON_FIXTURE: &str = "klend/position/common.json";
const MARKET_7U3: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const OBLIGATION_7U3: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const REPAY_RESERVE: &str = "5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR";

fn real_request(wallet: &WalletAddress, mode: PositionMode) -> PositionRequest {
    PositionRequest::new(
        Scope::new("default", uniclaviger_data::shapes::Network::MainnetBeta),
        Some(wallet.clone()),
        AccountId::new(MARKET_7U3),
        Some(AccountId::new(OBLIGATION_7U3)),
        AccountId::new(REPAY_RESERVE),
        uniclaviger_data::position::PositionAction::repay(40).unwrap(),
        mode,
    )
    .unwrap()
}

fn production_cli_argv(
    wallet: &WalletAddress,
    digest: Option<ConfirmationDigest>,
    json: bool,
    signer_socket: Option<&SignerSocketPath>,
) -> Vec<String> {
    let mut argv = vec![
        "repay".to_string(),
        "--market".to_string(),
        MARKET_7U3.to_string(),
        "--reserve".to_string(),
        REPAY_RESERVE.to_string(),
        "--obligation".to_string(),
        OBLIGATION_7U3.to_string(),
        "--wallet".to_string(),
        wallet.as_str().to_string(),
        "--liquidity-base-units".to_string(),
        "40".to_string(),
        "--rpc-url".to_string(),
        ENDPOINT.to_string(),
    ];
    if let Some(digest) = digest {
        argv.push("--execute".to_string());
        argv.push("--confirm-digest".to_string());
        argv.push(digest.to_hex());
    }
    if json {
        argv.push("--json".to_string());
    }
    if let Some(socket) = signer_socket {
        argv.push("--signer-socket".to_string());
        argv.push(socket.as_str().to_string());
    }
    argv
}

fn script_real_read_and_simulate(
    rpc: &ScriptedRpc,
    wallet: &WalletAddress,
    blockhash: &str,
    simulate_only_plan: bool,
) -> Vec<String> {
    let request = real_request(wallet, PositionMode::Simulate);
    let (lookup, program_accounts, _) = observed_position_fixture(
        COMMON_FIXTURE,
        REPAY_RESERVE,
        Some(wallet.as_str()),
        Some(10_000_000_000),
    );
    rpc.set_account_lookup(lookup.clone(), program_accounts.clone());
    let (_snapshot, plan, _evidence, required) =
        fixture_plan_evidence(&request, &lookup, &program_accounts);
    rpc.push_http_json("getGenesisHash", 200, json!(FIXED_GENESIS_HASH));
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
    for estimate in plan.rent() {
        rpc.push_http_json(
            "getMinimumBalanceForRentExemption",
            200,
            json!(estimate.lamports()),
        );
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
                "accounts": fixture_post_accounts(&plan, &required, FIXED_SLOT),
            },
        }),
    );
    let _ = simulate_only_plan;
    vec![]
}

fn run_production_cli(
    root: &TempRoot,
    rpc: &ScriptedRpc,
    argv: &[String],
    env_signer_socket: Option<&str>,
    clock_millis: i64,
) -> (CliTerminal, ScriptedHostIo) {
    let clock = TestClock::fixed(clock_millis);
    let mut io = ScriptedHostIo::new();
    let terminal = run_production_with(
        argv,
        None,
        env_signer_socket,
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
    (terminal, io)
}

fn expect_hosted(terminal: CliTerminal, context: &str) -> PositionHostOutcome {
    match terminal {
        CliTerminal::Hosted(outcome) => outcome,
        CliTerminal::Exit {
            code,
            stdout,
            stderr,
        } => panic!(
            "{context}: expected hosted outcome, got exit {code} stdout={stdout} stderr={stderr}"
        ),
    }
}

fn production_preview(
    root: &TempRoot,
    wallet: &WalletAddress,
    blockhash: &str,
) -> (ConfirmationDigest, ScriptedHostIo) {
    let rpc = ScriptedRpc::empty(ENDPOINT);
    script_real_read_and_simulate(&rpc, wallet, blockhash, true);
    let argv = production_cli_argv(wallet, None, true, None);
    let (terminal, io) = run_production_cli(root, &rpc, &argv, None, FIXED_NOW_MILLIS);
    let outcome = expect_hosted(terminal, "production simulate preview");
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("simulated report");
    assert_eq!(report.status(), PositionStatus::Simulated);
    let digest = report.confirmation_digest().expect("preview digest");
    assert_no_send_or_status(&rpc);
    rpc.assert_single_endpoint(ENDPOINT);
    (digest, io)
}

fn production_execute_script(rpc: &ScriptedRpc, wallet: &WalletAddress, blockhash: &str) {
    script_real_read_and_simulate(rpc, wallet, blockhash, false);
    rpc.push_http_json("getBlockHeight", 200, json!(FIXED_BLOCK_HEIGHT));
    rpc.push_response(
        "sendTransaction",
        ScriptResponse::EchoSubmittedSignature { status: 200 },
    );
    push_confirmed_status(rpc, "confirmed");
}

#[test]
fn production_cli_simulate_default_and_simulate_only_never_contact_signer_or_send() {
    for simulate_only in [false, true] {
        let root = TempRoot::new("prod-sim-ignore-signer");
        let key = RuntimeKey::generate();
        let wallet = key.wallet();
        let signer = FakeSignerServer::start(root.path(), key.clone(), SignerMode::Normal);
        let rpc = ScriptedRpc::empty(ENDPOINT);
        script_real_read_and_simulate(&rpc, &wallet, FIXED_BLOCKHASH, true);
        let mut argv = production_cli_argv(&wallet, None, true, Some(&signer.socket_path()));
        if simulate_only {
            argv.push("--simulate-only".to_string());
        }
        let (terminal, io) = run_production_cli(
            &root,
            &rpc,
            &argv,
            Some(signer.socket_path().as_str()),
            FIXED_NOW_MILLIS,
        );
        let outcome = expect_hosted(terminal, "production simulate");
        assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
        assert!(outcome.output_written);
        assert_eq!(io.outputs.len(), 1);
        io.assert_no_prompts();
        let report = outcome.report.as_ref().expect("simulated report");
        assert_eq!(report.status(), PositionStatus::Simulated);
        assert_eq!(report.submitted(), Some(false));
        assert!(report.signature().is_none());
        assert_eq!(hosted_exit_code(&outcome), 0);
        signer.assert_zero_contact();
        assert_no_send_or_status(&rpc);
        rpc.assert_single_endpoint(ENDPOINT);
        let methods = rpc.methods();
        assert_eq!(
            methods
                .iter()
                .filter(|method| method.as_str() == "simulateTransaction")
                .count(),
            1
        );
        assert!(methods.iter().any(|method| method == "getProgramAccounts"));
        assert!(methods.iter().any(|method| method == "getAccountInfo"));
        let socket_path = signer.path().to_string_lossy().to_string();
        assert!(!io.outputs[0].content.contains(&socket_path));
        for forbidden in ["PRIVATE KEY", "passphrase", "secretKey", "control_socket"] {
            assert!(!io.outputs[0].content.contains(forbidden));
        }
    }
}

#[test]
fn production_cli_simulate_ignores_invalid_signer_env_and_missing_socket_file() {
    let root = TempRoot::new("prod-sim-ignore-invalid-signer");
    let key = RuntimeKey::generate();
    let wallet = key.wallet();
    let missing = missing_socket_path(root.path());
    for (env_signer, flag_socket) in [
        (Some("relative-invalid-env.sock"), None),
        (None, Some(missing.clone())),
    ] {
        let rpc = ScriptedRpc::empty(ENDPOINT);
        script_real_read_and_simulate(&rpc, &wallet, FIXED_BLOCKHASH, true);
        let argv = production_cli_argv(&wallet, None, true, flag_socket.as_ref());
        let (terminal, io) = run_production_cli(&root, &rpc, &argv, env_signer, FIXED_NOW_MILLIS);
        let outcome = expect_hosted(terminal, "production simulate ignores signer");
        assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
        assert_eq!(
            outcome.report.as_ref().expect("simulated report").status(),
            PositionStatus::Simulated
        );
        assert_no_send_or_status(&rpc);
        rpc.assert_single_endpoint(ENDPOINT);
        assert_eq!(io.outputs.len(), 1);
    }
}

#[test]
fn production_cli_execute_full_flow_uses_same_endpoint_store_and_env_signer() {
    let root = TempRoot::new("prod-exec-env");
    let key = RuntimeKey::generate();
    let wallet = key.wallet();
    let signer = FakeSignerServer::start(root.path(), key.clone(), SignerMode::Normal);
    let (digest, _) = production_preview(&root, &wallet, FIXED_BLOCKHASH);

    let new_blockhash = bs58::encode([0x22u8; 32]).into_string();
    let rpc = ScriptedRpc::empty(ENDPOINT);
    production_execute_script(&rpc, &wallet, &new_blockhash);
    let argv = production_cli_argv(&wallet, Some(digest), true, None);
    let (terminal, io) = run_production_cli(
        &root,
        &rpc,
        &argv,
        Some(signer.socket_path().as_str()),
        FIXED_NOW_MILLIS,
    );
    let outcome = expect_hosted(terminal, "production execute via env signer");
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert!(outcome.errors.is_empty());
    assert_eq!(io.outputs.len(), 1);
    io.assert_no_prompts();
    let report = outcome.report.as_ref().expect("execute report");
    assert_eq!(report.status(), PositionStatus::Confirmed);
    assert_eq!(report.submitted(), Some(true));
    assert_eq!(report.error(), None);
    assert_eq!(report.confirmation_digest(), Some(digest));
    let signature = report.signature().expect("confirmed signature");
    assert_eq!(hosted_exit_code(&outcome), 0);
    rpc.assert_single_endpoint(ENDPOINT);
    let methods = rpc.methods();
    let simulate_count = methods
        .iter()
        .filter(|method| method.as_str() == "simulateTransaction")
        .count();
    assert_eq!(
        simulate_count, 1,
        "execute replan resimulation calls simulate once"
    );
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "sendTransaction")
            .count(),
        1
    );
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "getSignatureStatuses")
            .count(),
        1
    );
    let sent = rpc.sent_transaction_bytes();
    assert_eq!(sent.len(), 1);
    let inspected = inspect_transaction(&sent[0], &[]).expect("valid signed transaction");
    assert_eq!(inspected.signatures.len(), 1);
    assert_eq!(inspected.signatures[0], signature.bytes());
    assert_eq!(inspected.recent_blockhash_base58(), new_blockhash);
    inspected
        .verify_signature(&key.public_key_bytes())
        .expect("runtime signer signature verifies independently");
    assert_eq!(signer.identity_calls(), 1);
    assert_eq!(signer.sign_calls(), 1);
    let stored = match StorePreviewTask::new(&root.store())
        .load(digest, Timestamp::from_millis(FIXED_NOW_MILLIS + 1))
    {
        ProcessResult::Completed(record) => record,
        other => panic!("confirmed preview record must load: {other:?}"),
    };
    assert!(matches!(
        stored.state(),
        PreviewState::Confirmed { signature: stored_sig, .. } if *stored_sig == signature
    ));
    let document: Value = serde_json::from_str(&io.outputs[0].content).unwrap();
    assert_eq!(document["schemaVersion"], "tx-output/v2");
    assert_eq!(document["mode"], "execute");
    assert_eq!(document["status"], "confirmed");
    assert_eq!(document["submitted"], true);
    assert_eq!(document["signature"], signature.to_base58());
    let socket_path = signer.path().to_string_lossy().to_string();
    assert!(!io.outputs[0].content.contains(&socket_path));
    assert!(!io.outputs[0].content.contains("PRIVATE KEY"));
}

#[test]
fn production_cli_execute_prefers_flag_signer_socket_over_env_socket() {
    let root = TempRoot::new("prod-exec-flag-priority");
    let key = RuntimeKey::generate();
    let wallet = key.wallet();
    let flag_signer = FakeSignerServer::start_named(
        root.path(),
        "flag-sign.sock",
        key.clone(),
        SignerMode::Normal,
    );
    let env_signer = FakeSignerServer::start_named(
        root.path(),
        "env-sign.sock",
        key.clone(),
        SignerMode::Normal,
    );
    let (digest, _) = production_preview(&root, &wallet, FIXED_BLOCKHASH);

    let rpc = ScriptedRpc::empty(ENDPOINT);
    production_execute_script(&rpc, &wallet, FIXED_BLOCKHASH);
    let argv = production_cli_argv(
        &wallet,
        Some(digest),
        true,
        Some(&flag_signer.socket_path()),
    );
    let (terminal, io) = run_production_cli(
        &root,
        &rpc,
        &argv,
        Some(env_signer.socket_path().as_str()),
        FIXED_NOW_MILLIS,
    );
    let outcome = expect_hosted(terminal, "production execute flag priority");
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(
        outcome.report.as_ref().expect("execute report").status(),
        PositionStatus::Confirmed
    );
    assert_eq!(flag_signer.identity_calls(), 1);
    assert_eq!(flag_signer.sign_calls(), 1);
    env_signer.assert_zero_contact();
    rpc.assert_single_endpoint(ENDPOINT);
    assert_eq!(rpc.sent_transaction_bytes().len(), 1);
    let flag_path = flag_signer.path().to_string_lossy().to_string();
    let env_path = env_signer.path().to_string_lossy().to_string();
    assert!(!io.outputs[0].content.contains(&flag_path));
    assert!(!io.outputs[0].content.contains(&env_path));
}

#[test]
fn production_cli_execute_missing_socket_and_missing_socket_file_refuse_with_zero_effects() {
    let root = TempRoot::new("prod-exec-missing-socket");
    let key = RuntimeKey::generate();
    let wallet = key.wallet();
    let signer = FakeSignerServer::start(root.path(), key.clone(), SignerMode::Normal);
    let (digest, _) = production_preview(&root, &wallet, FIXED_BLOCKHASH);
    let missing = missing_socket_path(root.path());

    let cases: Vec<(Option<SignerSocketPath>, Option<&str>)> =
        vec![(None, None), (Some(missing), None)];
    for (flag_socket, env_signer) in cases {
        let rpc = ScriptedRpc::empty(ENDPOINT);
        production_execute_script(&rpc, &wallet, FIXED_BLOCKHASH);
        let argv = production_cli_argv(&wallet, Some(digest), true, flag_socket.as_ref());
        let (terminal, io) = run_production_cli(&root, &rpc, &argv, env_signer, FIXED_NOW_MILLIS);
        let outcome = expect_hosted(terminal, "production execute missing socket");
        assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
        let report = outcome.report.as_ref().expect("rejected report");
        assert_eq!(report.status(), PositionStatus::Rejected);
        assert_eq!(
            report.error(),
            Some(PositionError::Write {
                code: uniclaviger_data::write::WriteErrorCode::SignerUnavailable
            })
        );
        assert_eq!(hosted_exit_code(&outcome), 1);
        assert_eq!(
            io.outputs.len(),
            1,
            "sealed rejection report is written once"
        );
        signer.assert_zero_contact();
        assert_no_send_or_status(&rpc);
        assert!(
            !rpc.methods()
                .iter()
                .any(|method| method == "getBlockHeight"),
            "failure precedes freeze/height query"
        );
        rpc.assert_single_endpoint(ENDPOINT);
    }
    let record = match StorePreviewTask::new(&root.store())
        .load(digest, Timestamp::from_millis(FIXED_NOW_MILLIS + 1))
    {
        ProcessResult::Completed(record) => record,
        other => panic!("preview must remain available: {other:?}"),
    };
    assert!(matches!(record.state(), PreviewState::Available));
}
