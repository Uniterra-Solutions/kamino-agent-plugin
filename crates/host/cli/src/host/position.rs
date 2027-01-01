//! Host session for the v2 position-management simulation flow.
//!
//! The session receives one validated immutable endpoint, both injected RPC
//! transports, the Host clock, a nonce source, the local preview store and an
//! injected planner. Every advancement is driven by a lower task answer or by
//! a `PositionTask` requirement/terminal report; the Host makes no business
//! decision of its own. Simulate requests never require signing or sending,
//! and execution capabilities are absent by default through the refusable
//! `HostTasks` execution port.

use uniclaviger_component_wallet_binding::ResolveWalletOutcome;
use uniclaviger_component_write_transaction::{
    PositionTask, PositionTaskRequirement, PositionTaskStep,
};
use uniclaviger_data::contracts::{OutputMode, ProcessResult, RenderedOutput};
use uniclaviger_data::oracle::{OracleDecodeAnswer, OraclePlanEvidence, PriceDemand};
use uniclaviger_data::position::{
    ObservedBatch, PlannedPosition, PositionAccountSnapshot, PositionBatchInput, PositionError,
    PositionFailure, PositionPlan, PositionPlanUsage, PositionPlanningInput, PositionReport,
    PositionRequest, PositionSnapshot, PositionStatus, PositionTaskResult, PreviewRecord,
    SimulationReceipt,
};
use uniclaviger_data::shapes::{AccountId, RequestId, Revision, SafeError, Slot, Timestamp};
use uniclaviger_data::write::{
    MessageDigest, SignatureBytes, SignedTransaction, SignerPublicKey, UnsignedMessage,
    WriteErrorCode,
};
use uniclaviger_klend::KlendAccountSource;
use uniclaviger_rpc::{PositionReadEndpoint, RpcTransport};
use uniclaviger_solana_tx::{CompilePositionInput, CompilePositionTask};
use uniclaviger_store::{
    CreatePositionPreviewOutcome, CreatePositionPreviewTask, LocalStore, PreviewSignatureStage,
};
use uniclaviger_terminal::PositionReportProjectionTask;
use uniclaviger_tx_submit::{
    QuoteFeeRequest, QuoteFeeTask, QuoteRentRequest, QuoteRentTask, ReadBlockhashRequest,
    ReadBlockhashTask, SendOutcome, SimulateRequest, SimulateTask, SolanaRpcTransport,
};

use super::machine::host_position_flow;
use super::rpc::HostPositionTransports;
use super::{
    HostClock, HostIo, HostLifecycle, HostRetryPolicy, HostSleeper, HostStatus, HostTasks,
    RuntimeNow,
};

const EFFECT_LOAD_PREVIEW: &str = "position_load_preview";
const EFFECT_CLAIM_PREVIEW: &str = "position_claim_preview";
const EFFECT_SIGNER_IDENTITY: &str = "position_signer_identity";
const EFFECT_PREPARE_SIGN_REQUEST: &str = "position_prepare_sign_request";
const EFFECT_SIGN_MESSAGE: &str = "position_sign_message";
const EFFECT_ASSEMBLE_SIGNED: &str = "position_assemble_signed";
const EFFECT_RECORD_SIGNATURE: &str = "position_record_signature";
const EFFECT_BROADCAST: &str = "position_broadcast";
const EFFECT_DELIVERY: &str = "position_delivery";
const EFFECT_BLOCK_HEIGHT: &str = "position_block_height";

/// Host-local planner port operation tags. Every planner adapter method checks
/// its exact tag so wrong wiring is refused before any planning effect.
pub type PositionPlannerOperation = &'static str;

pub const PLANNER_OPERATION_PLAN: PositionPlannerOperation = "position_plan";
pub const PLANNER_OPERATION_READ_SNAPSHOT: PositionPlannerOperation = "position_read_snapshot";
pub const PLANNER_OPERATION_DESCRIBE_PRICES: PositionPlannerOperation = "position_describe_prices";
pub const PLANNER_OPERATION_DECODE_SCOPE: PositionPlannerOperation = "position_decode_scope";
pub const PLANNER_OPERATION_DESCRIBE_POST: PositionPlannerOperation = "position_describe_post";
pub const PLANNER_OPERATION_VALIDATE_SIMULATION: PositionPlannerOperation =
    "position_validate_simulation";

const POSITION_TASK_BINDING: &str = "binding_task";
const POSITION_TASK_READ_BINDING: &str = "read_binding";
const POSITION_TASK_READ_SNAPSHOT: &str = "read_position_snapshot";
const POSITION_TASK_READ_BATCH: &str = "read_position_batch";
const POSITION_TASK_DESCRIBE_PRICES: &str = "describe_prices";
const POSITION_TASK_DECODE_SCOPE: &str = "decode_scope_prices";
const POSITION_TASK_PLAN: &str = "plan_position";
const POSITION_TASK_COMPILE: &str = "compile_position_plan";
const POSITION_TASK_SIMULATE: &str = "simulate_position_transaction";
const POSITION_TASK_QUOTE_FEE: &str = "quote_position_fee";
const POSITION_TASK_QUOTE_RENT: &str = "quote_position_rent";
const POSITION_TASK_PREVIEW_STORE: &str = "preview_store";
const POSITION_TASK_PREPARE_SIGN: &str = "prepare_sign_request";
const POSITION_TASK_SIGN_MESSAGE: &str = "sign_message";
const POSITION_TASK_SUBMIT: &str = "submit_transaction";
const POSITION_TASK_CHECK_STATUS: &str = "check_position_signature_status";
const POSITION_TASK_BLOCK_HEIGHT: &str = "read_position_block_height";
const POSITION_TASK_PROJECT_OUTPUT: &str = "project_position_output";

const POSITION_SIGN_CONTEXT: &str = "kamino-position-v2";

/// Injected planner port. T17 wires the single K `PositionPlannerTask` here;
/// this session only passes the bound request, observed source, read snapshot,
/// declared task descriptors, simulation evidence and receipts by value.
pub trait PositionPlannerPort {
    /// Checked planning entry: request, same snapshot and explicit oracle
    /// evidence in, plan plus its per-round admitted usage ceiling out.
    /// Implementations must supply this entry directly; there is no legacy
    /// bare-plan fallback or default usage decision here.
    fn plan_position_input(
        &mut self,
        operation: PositionPlannerOperation,
        input: PositionPlanningInput,
    ) -> PositionTaskResult<PlannedPosition>;

    /// Run K's single-batch observed reader with the single declared
    /// ReadSnapshot descriptor. The Host forwards each final-batch read event
    /// through `batch`; K owns all selection, Clock, slot-floor and absence
    /// judgement. Implementations must supply this entry directly.
    #[allow(clippy::too_many_arguments)]
    fn read_position_snapshot(
        &mut self,
        operation: PositionPlannerOperation,
        source: &mut dyn KlendAccountSource,
        batch: &mut dyn FnMut(PositionBatchInput) -> PositionTaskResult<ObservedBatch>,
        input: uniclaviger_data::position::PositionReadInput,
        genesis_hash: AccountId,
        observed_at: Timestamp,
    ) -> PositionTaskResult<PositionSnapshot>;

    /// Answer the price demand for this bound request and B snapshot through
    /// K's DescribePrices operation. Implementations must supply this entry
    /// directly; there is no fabricated `NoExternalDecode` fallback.
    fn describe_prices(
        &mut self,
        operation: PositionPlannerOperation,
        request: &PositionRequest,
        snapshot: &PositionSnapshot,
    ) -> PositionTaskResult<PriceDemand>;

    /// Decode one complete Scope input through the Scope plugin task.
    /// Implementations must supply this entry directly; decoding stays only
    /// in Scope and Host never substitutes a default answer.
    fn decode_scope_prices(
        &mut self,
        operation: PositionPlannerOperation,
        input: uniclaviger_data::oracle::OracleDecodeInput,
    ) -> PositionTaskResult<OracleDecodeAnswer>;

    fn describe_post_accounts(
        &mut self,
        operation: PositionPlannerOperation,
        plan: &PositionPlan,
        snapshot: &PositionSnapshot,
        selection_review_slot: Option<Slot>,
        blockhash_context_slot: Slot,
    ) -> PositionTaskResult<(Slot, Vec<PositionAccountSnapshot>)>;

    #[allow(clippy::too_many_arguments)]
    fn validate_simulation(
        &mut self,
        operation: PositionPlannerOperation,
        plan: &PositionPlan,
        snapshot: &PositionSnapshot,
        selection_review_slot: Option<Slot>,
        blockhash_context_slot: Slot,
        receipt: &SimulationReceipt,
    ) -> PositionTaskResult<SimulationReceipt>;
}

/// Injected nonce source used only after a successful simulation to bind one
/// preview record. The Host supplies the clock value alongside the request.
pub trait PositionNonceSource {
    fn next_nonce(&mut self, now: Timestamp) -> String;
}

/// One v2 position host invocation input.
pub struct PositionHostRequest {
    pub request: PositionRequest,
    pub request_id: RequestId,
    pub output_mode: OutputMode,
}

/// Observable result of one v2 position host session. Exactly one rendered
/// document is written when a decision report is produced.
pub struct PositionHostOutcome {
    pub status: HostStatus,
    pub report: Option<PositionReport>,
    pub rendered: Option<RenderedOutput>,
    pub output_written: bool,
    pub task_order: Vec<&'static str>,
    pub acquired_resources: Vec<String>,
    pub released_resources: Vec<String>,
    pub errors: Vec<PositionError>,
    pub contract_errors: Vec<SafeError>,
}

struct PositionRun {
    now: Timestamp,
    lifecycle: HostLifecycle,
    task_order: Vec<&'static str>,
    errors: Vec<PositionError>,
    contract_errors: Vec<SafeError>,
    report: Option<PositionReport>,
    rendered: Option<RenderedOutput>,
    output_written: bool,
}

impl PositionRun {
    fn new(now: Timestamp) -> Self {
        Self {
            now,
            lifecycle: HostLifecycle::new(),
            task_order: Vec::new(),
            errors: Vec::new(),
            contract_errors: Vec::new(),
            report: None,
            rendered: None,
            output_written: false,
        }
    }

    fn record(&mut self, kind: &'static str) {
        self.task_order.push(kind);
    }

    fn enter(&mut self, resource: &str) {
        self.lifecycle.acquire(resource);
    }

    fn leave(&mut self) {
        self.lifecycle.release_one();
    }
}

#[derive(Default)]
struct RequirementState {
    snapshot: Option<PositionSnapshot>,
    plan: Option<PositionPlan>,
    message: Option<UnsignedMessage>,
    digest: Option<MessageDigest>,
    last_valid_block_height: Option<u64>,
    blockhash_context_slot: Option<Slot>,
    preview_record: Option<PreviewRecord>,
    signed_transaction: Option<SignedTransaction>,
}

/// Host session for one v2 position request. Simulate requests use only the
/// injected read/transaction transports, store, clock, nonce and planner; the
/// execution port on [`HostTasks`] defaults to `ExecutionDisabled`.
pub struct HostPositionSession<'a> {
    tasks: &'a mut dyn HostTasks,
    clock: &'a dyn HostClock,
    io: &'a mut dyn HostIo,
    transports: HostPositionTransports,
    endpoint: String,
    store: LocalStore,
    planner: &'a mut dyn PositionPlannerPort,
    nonce: &'a mut dyn PositionNonceSource,
}

impl<'a> HostPositionSession<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tasks: &'a mut dyn HostTasks,
        clock: &'a dyn HostClock,
        io: &'a mut dyn HostIo,
        endpoint: PositionReadEndpoint,
        read_transport: Box<dyn RpcTransport>,
        tx_transport: Box<dyn SolanaRpcTransport>,
        retry_policy: HostRetryPolicy,
        sleeper: Box<dyn HostSleeper>,
        store: LocalStore,
        planner: &'a mut dyn PositionPlannerPort,
        nonce: &'a mut dyn PositionNonceSource,
    ) -> Self {
        let endpoint_text = endpoint.as_str().to_string();
        let transports = HostPositionTransports::new(
            endpoint,
            read_transport,
            tx_transport,
            retry_policy,
            sleeper,
        );
        Self {
            tasks,
            clock,
            io,
            transports,
            endpoint: endpoint_text,
            store,
            planner,
            nonce,
        }
    }

    pub fn run(&mut self, input: PositionHostRequest) -> PositionHostOutcome {
        let now = RuntimeNow::new(self.clock).now();
        let mut run = PositionRun::new(now);
        run.enter("position-session");
        let output_ok = self.run_flow(&input, &mut run);
        run.lifecycle.shutdown();
        let status = if output_ok {
            HostStatus::Reported
        } else {
            HostStatus::OutputFailed
        };
        let mut outcome = outcome_from(run);
        outcome.status = status;
        outcome
    }

    fn run_flow(&mut self, input: &PositionHostRequest, run: &mut PositionRun) -> bool {
        let authority = self.tasks.position_execution_authority();
        let scope = input.request.scope().clone();
        let explicit_wallet = PositionRequest::wallet(&input.request).cloned();
        let resolution = {
            let tasks = &mut *self.tasks;
            let mut read = |read_scope: &uniclaviger_data::shapes::Scope| {
                tasks.read_binding(read_scope.clone()).result
            };
            super::position_io::run_resolve_wallet(&scope, explicit_wallet, &mut read)
        };
        let from_binding = matches!(
            &resolution,
            ResolveWalletOutcome::Selected {
                binding: Some(_),
                ..
            }
        );
        if from_binding {
            run.record(POSITION_TASK_READ_BINDING);
        }
        let request = match resolution {
            ResolveWalletOutcome::Selected { wallet, .. } => {
                match super::position_io::with_wallet(&input.request, wallet) {
                    Ok(request) => request,
                    Err(_) => input.request.clone(),
                }
            }
            ResolveWalletOutcome::Unbound(_)
            | ResolveWalletOutcome::SettingUnreadable(_)
            | ResolveWalletOutcome::Failed(_)
            | ResolveWalletOutcome::ReadRequired => input.request.clone(),
        };
        let mut task = match PositionTask::new(request.clone(), authority) {
            Ok(task) => task,
            Err(error) => {
                run.errors.push(error);
                return false;
            }
        };
        let mut state = RequirementState::default();
        let mut flow = host_position_flow::State::NextTask;
        let started = task.start();
        let (mut pending, next_event) = step_to_event(started, run);
        if let Some(event) = next_event {
            let Some(next) = flow.step(event) else {
                run.contract_errors.push(contract_safe_error());
                return false;
            };
            flow = next;
        }
        while flow == host_position_flow::State::NextTask {
            let Some(requirement) = pending.take() else {
                run.contract_errors.push(contract_safe_error());
                return false;
            };
            let step = self.dispatch_requirement(
                requirement,
                &input.request_id,
                &request,
                &mut task,
                &mut state,
                run,
            );
            let (next_pending, event) = step_to_event(step, run);
            pending = next_pending;
            if let Some(event) = event {
                let Some(next) = flow.step(event) else {
                    run.contract_errors.push(contract_safe_error());
                    return false;
                };
                flow = next;
            }
        }
        if flow == host_position_flow::State::ProjectReport {
            let Some(report) = run.report.clone() else {
                run.contract_errors.push(contract_safe_error());
                let _ = self.io.write_diagnostic("position report unavailable\n");
                return false;
            };
            run.record(POSITION_TASK_PROJECT_OUTPUT);
            let projected = PositionReportProjectionTask::run(&report, input.output_mode);
            match projected {
                ProcessResult::Completed(rendered) => {
                    run.rendered = Some(rendered.clone());
                    let Some(next) = flow.step(host_position_flow::Event::Projected) else {
                        run.contract_errors.push(contract_safe_error());
                        return false;
                    };
                    flow = next;
                    if flow == host_position_flow::State::WritingOutput {
                        let written = self.io.write_output(&rendered);
                        match written {
                            ProcessResult::Completed(()) => {
                                run.output_written = true;
                                let Some(next) = flow.step(host_position_flow::Event::Written)
                                else {
                                    run.contract_errors.push(contract_safe_error());
                                    return false;
                                };
                                flow = next;
                            }
                            ProcessResult::Refused(error)
                            | ProcessResult::Unavailable(error)
                            | ProcessResult::Failed(error) => {
                                run.contract_errors.push(error);
                                let _ = self
                                    .io
                                    .write_diagnostic("position output could not be written\n");
                                let Some(next) = flow.step(host_position_flow::Event::WriteFailed)
                                else {
                                    run.contract_errors.push(contract_safe_error());
                                    return false;
                                };
                                flow = next;
                            }
                        }
                    }
                }
                ProcessResult::Refused(error)
                | ProcessResult::Unavailable(error)
                | ProcessResult::Failed(error) => {
                    run.contract_errors.push(error);
                    let _ = self
                        .io
                        .write_diagnostic("position report could not be projected\n");
                    let Some(next) = flow.step(host_position_flow::Event::ProjectionFailed) else {
                        run.contract_errors.push(contract_safe_error());
                        return false;
                    };
                    flow = next;
                }
            }
        }
        flow == host_position_flow::State::Reported
    }

    fn dispatch_requirement(
        &mut self,
        requirement: PositionTaskRequirement,
        request_id: &RequestId,
        request: &PositionRequest,
        task: &mut PositionTask,
        state: &mut RequirementState,
        run: &mut PositionRun,
    ) -> Result<PositionTaskStep, PositionError> {
        match requirement {
            PositionTaskRequirement::PlanPosition => self.plan_position(request, task, state, run),
            PositionTaskRequirement::LoadOriginalPreview { digest } => {
                run.record(POSITION_TASK_PREVIEW_STORE);
                run.enter("position-preview-store");
                let loaded = self
                    .tasks
                    .position_load_preview(EFFECT_LOAD_PREVIEW, digest, run.now);
                run.leave();
                let result = match loaded {
                    Ok(record) => {
                        state.preview_record = Some(record.clone());
                        PositionTaskResult::Completed(record)
                    }
                    Err(error) => PositionTaskResult::Failed(PositionFailure::new(error)),
                };
                task.load_original_result(result, run.now)
            }
            PositionTaskRequirement::CompilePositionPlan => self.compile_position(task, state, run),
            PositionTaskRequirement::SimulatePositionTransaction => {
                self.simulate_position(request, task, state, run)
            }
            PositionTaskRequirement::StorePreview { record } => {
                run.record(POSITION_TASK_PREVIEW_STORE);
                run.enter("position-preview-store");
                let stored = CreatePositionPreviewTask::new(&self.store).create(
                    &record,
                    Revision::INITIAL,
                    run.now,
                );
                run.leave();
                match stored {
                    CreatePositionPreviewOutcome::Created(record) => {
                        state.preview_record = Some(record);
                        task.preview_stored(run.now)
                    }
                    CreatePositionPreviewOutcome::Exists(_)
                    | CreatePositionPreviewOutcome::RevisionConflict(_)
                    | CreatePositionPreviewOutcome::IllegalTransition(_) => {
                        task.preview_unavailable(run.now)
                    }
                }
            }
            PositionTaskRequirement::CheckSignerIdentity => {
                run.record(POSITION_TASK_SIGN_MESSAGE);
                let result = match self.tasks.position_signer_identity(EFFECT_SIGNER_IDENTITY) {
                    Ok(key) => PositionTaskResult::Completed(key),
                    Err(error) => PositionTaskResult::Failed(PositionFailure::new(error)),
                };
                task.signer_identity_result(run.now, result)
            }
            PositionTaskRequirement::ClaimPreview {
                digest,
                expected_revision,
            } => {
                run.record(POSITION_TASK_PREVIEW_STORE);
                run.enter("position-preview-store");
                let claimed = self.tasks.position_claim_preview(
                    EFFECT_CLAIM_PREVIEW,
                    digest,
                    expected_revision,
                    run.now,
                );
                run.leave();
                match claimed {
                    Ok(record) => {
                        state.preview_record = Some(record.clone());
                        task.claim_result(run.now, PositionTaskResult::Completed(record))
                    }
                    Err(error) => task.claim_result(
                        run.now,
                        PositionTaskResult::Failed(PositionFailure::new(error)),
                    ),
                }
            }
            PositionTaskRequirement::PrepareSignRequest => {
                self.prepare_and_sign(request_id, task, state, run)
            }
            PositionTaskRequirement::PersistFrozenSignature { signature } => {
                self.persist_frozen_signature(signature, task, state, run)
            }
            PositionTaskRequirement::BroadcastFrozenTransaction => {
                let signed = state
                    .signed_transaction
                    .clone()
                    .ok_or_else(|| contract_error())?;
                run.record(POSITION_TASK_SUBMIT);
                match self.tasks.position_broadcast(EFFECT_BROADCAST, &signed) {
                    Ok(SendOutcome::Accepted { signature })
                    | Ok(SendOutcome::DuplicateAccepted { signature }) => {
                        task.broadcast_accepted(signature, run.now)
                    }
                    Ok(SendOutcome::Rejected { code }) => {
                        task.broadcast_rejected(PositionError::Write { code }, run.now)
                    }
                    Err(_) => task.broadcast_ambiguous(run.now),
                }
            }
            PositionTaskRequirement::CheckSignatureStatus { signature } => {
                run.record(POSITION_TASK_CHECK_STATUS);
                match self.tasks.position_delivery(EFFECT_DELIVERY, &signature) {
                    Ok(PositionStatus::Confirmed) => {
                        task.status_confirmed(uniclaviger_data::shapes::Slot(0), run.now)
                    }
                    Ok(PositionStatus::Failed) => task.status_failed(
                        PositionError::Write {
                            code: WriteErrorCode::SubmitRejected,
                        },
                        run.now,
                    ),
                    Ok(PositionStatus::Unknown) => task.status_unresolved(
                        PositionError::Write {
                            code: WriteErrorCode::SubmitUnknown,
                        },
                        run.now,
                    ),
                    Ok(_) => Err(contract_error()),
                    Err(error) => task.status_unresolved(error, run.now),
                }
            }
        }
    }

    fn plan_position(
        &mut self,
        request: &PositionRequest,
        task: &mut PositionTask,
        state: &mut RequirementState,
        run: &mut PositionRun,
    ) -> Result<PositionTaskStep, PositionError> {
        if !super::position_io::transports_match(&self.transports, &self.endpoint) {
            return task.read_failed(PositionFailure::new(PositionError::InvalidRpcUrl));
        }
        run.record(POSITION_TASK_READ_SNAPSHOT);
        run.enter("position-read");
        let observed = super::position_io::read_position_snapshot(
            &self.transports,
            self.planner,
            PLANNER_OPERATION_READ_SNAPSHOT,
            request,
            run.now,
            &mut |kind| run.record(kind),
        );
        run.leave();
        let snapshot = match observed {
            PositionTaskResult::Completed(snapshot) => snapshot,
            PositionTaskResult::Failed(failure) => return task.read_failed(failure),
        };
        state.snapshot = Some(snapshot.clone());

        run.record(POSITION_TASK_DESCRIBE_PRICES);
        run.enter("position-describe-prices");
        let work =
            self.planner
                .describe_prices(PLANNER_OPERATION_DESCRIBE_PRICES, request, &snapshot);
        run.leave();
        let evidence = match work {
            PositionTaskResult::Completed(PriceDemand::NoExternalDecode) => {
                OraclePlanEvidence::NoExternalDecode
            }
            PositionTaskResult::Completed(PriceDemand::DecodeScopePrices(input)) => {
                run.record(POSITION_TASK_DECODE_SCOPE);
                run.enter("position-decode-scope");
                let answer = self
                    .planner
                    .decode_scope_prices(PLANNER_OPERATION_DECODE_SCOPE, input);
                run.leave();
                match answer {
                    PositionTaskResult::Completed(answer) => {
                        OraclePlanEvidence::DecodeScopePrices(answer)
                    }
                    PositionTaskResult::Failed(failure) => return task.plan_failed(failure),
                }
            }
            PositionTaskResult::Failed(failure) => return task.plan_failed(failure),
        };

        let planning = match PositionPlanningInput::new(request.clone(), snapshot, evidence) {
            Ok(planning) => planning,
            Err(_) => {
                return task.plan_failed(PositionFailure::new(PositionError::Write {
                    code: WriteErrorCode::ContractViolation,
                }));
            }
        };
        run.record(POSITION_TASK_PLAN);
        run.enter("position-plan");
        let planned = self
            .planner
            .plan_position_input(PLANNER_OPERATION_PLAN, planning);
        run.leave();
        match planned {
            PositionTaskResult::Completed(planned) => {
                state.plan = Some(planned.plan().clone());
                task.plan_planned(planned)
            }
            PositionTaskResult::Failed(failure) => task.plan_failed(failure),
        }
    }

    fn compile_position(
        &mut self,
        task: &mut PositionTask,
        state: &mut RequirementState,
        run: &mut PositionRun,
    ) -> Result<PositionTaskStep, PositionError> {
        let plan = state.plan.clone().ok_or_else(|| contract_error())?;
        let snapshot = state.snapshot.clone().ok_or_else(|| contract_error())?;
        run.record(POSITION_TASK_COMPILE);
        run.enter("position-compile");
        let config = match self.transports.tx_config() {
            Ok(config) => config,
            Err(error) => {
                run.leave();
                return task.compile_failed(PositionFailure::new(error));
            }
        };
        let base_floor = snapshot
            .batch()
            .slot()
            .max(snapshot.evidence().min_context_slot());
        let floor = match snapshot.selection_review_slot() {
            Some(review) => base_floor.max(review),
            None => base_floor,
        };
        let outcome = ReadBlockhashTask::new(self.transports.tx_transport(), &config).run(
            &ReadBlockhashRequest {
                min_context_slot: Some(floor),
            },
        );
        let blockhash = match outcome.into_position_result() {
            PositionTaskResult::Completed(blockhash) => blockhash,
            PositionTaskResult::Failed(failure) => {
                run.leave();
                return task.compile_failed(failure);
            }
        };
        state.blockhash_context_slot = Some(blockhash.context_slot);
        let compiled = CompilePositionTask::new()
            .compile(&CompilePositionInput::Position(plan, blockhash.blockhash));
        run.leave();
        let execution = match compiled.into_position_result() {
            Ok(execution) => execution,
            Err(error) => {
                return task.compile_failed(PositionFailure::new(PositionError::from_write(
                    error.write_error_code(),
                )));
            }
        };
        state.message = Some(execution.message().clone());
        state.digest = Some(execution.message_digest());
        state.last_valid_block_height = Some(blockhash.last_valid_block_height);
        task.compiled()
    }

    fn simulate_position(
        &mut self,
        request: &PositionRequest,
        task: &mut PositionTask,
        state: &mut RequirementState,
        run: &mut PositionRun,
    ) -> Result<PositionTaskStep, PositionError> {
        let plan = state.plan.clone().ok_or_else(|| contract_error())?;
        let message = state.message.clone().ok_or_else(|| contract_error())?;
        let digest = state.digest.ok_or_else(|| contract_error())?;
        let snapshot = state.snapshot.clone().ok_or_else(|| contract_error())?;
        let blockhash_context_slot = state
            .blockhash_context_slot
            .ok_or_else(|| contract_error())?;
        let selection_review_slot = snapshot.selection_review_slot();
        let (minimum_slot, post_accounts) = match self.planner.describe_post_accounts(
            PLANNER_OPERATION_DESCRIBE_POST,
            &plan,
            &snapshot,
            selection_review_slot,
            blockhash_context_slot,
        ) {
            PositionTaskResult::Completed(request) => request,
            PositionTaskResult::Failed(failure) => return task.pre_simulation_failed(failure),
        };
        let config = match self.transports.tx_config() {
            Ok(config) => config,
            Err(error) => {
                return task.pre_simulation_failed(PositionFailure::new(error));
            }
        };

        run.record(POSITION_TASK_QUOTE_FEE);
        run.enter("position-fee");
        let fee = QuoteFeeTask::new(self.transports.tx_transport(), &config)
            .run(&QuoteFeeRequest::position(
                message.clone(),
                Some(minimum_slot),
            ))
            .into_position_result();
        run.leave();
        let fee_lamports = match fee {
            PositionTaskResult::Completed(fee) => fee,
            PositionTaskResult::Failed(failure) => return task.pre_simulation_failed(failure),
        };

        let mut measured_rent: u64 = 0;
        for estimate in plan.rent() {
            run.record(POSITION_TASK_QUOTE_RENT);
            run.enter("position-rent");
            let quote = QuoteRentTask::new(self.transports.tx_transport(), &config)
                .run(&QuoteRentRequest::position(estimate.bytes()))
                .into_position_result();
            run.leave();
            let lamports = match quote {
                PositionTaskResult::Completed(lamports) => lamports,
                PositionTaskResult::Failed(failure) => {
                    return task.pre_simulation_failed(failure);
                }
            };
            measured_rent = match measured_rent.checked_add(lamports) {
                Some(value) => value,
                None => {
                    return task.pre_simulation_failed(PositionFailure::new(
                        PositionError::Write {
                            code: WriteErrorCode::BoundsExceeded,
                        },
                    ));
                }
            };
        }
        if let Err(error) =
            PositionTask::validate_measured_limits(&plan, fee_lamports, measured_rent)
        {
            return task.pre_simulation_failed(PositionFailure::new(error));
        }
        if measured_rent != plan.total_rent_lamports() {
            return task.pre_simulation_failed(PositionFailure::new(PositionError::Write {
                code: WriteErrorCode::BoundsExceeded,
            }));
        }

        run.record(POSITION_TASK_SIMULATE);
        run.enter("position-simulate");
        let simulated = SimulateTask::new(self.transports.tx_transport(), &config)
            .run(&SimulateRequest::position(
                message,
                digest,
                post_accounts,
                Some(minimum_slot),
            ))
            .into_position_result();
        let validated = match simulated {
            PositionTaskResult::Completed(receipt) => self.planner.validate_simulation(
                PLANNER_OPERATION_VALIDATE_SIMULATION,
                &plan,
                &snapshot,
                selection_review_slot,
                blockhash_context_slot,
                &receipt,
            ),
            PositionTaskResult::Failed(failure) => PositionTaskResult::Failed(failure),
        };
        run.leave();
        match validated {
            PositionTaskResult::Completed(receipt) => {
                if matches!(
                    request.mode(),
                    uniclaviger_data::position::PositionMode::Execute(_)
                ) {
                    task.resimulation_result(PositionTaskResult::Completed(receipt), run.now)
                } else {
                    let nonce = self.nonce.next_nonce(run.now);
                    task.simulation_result(PositionTaskResult::Completed(receipt), &nonce, run.now)
                }
            }
            PositionTaskResult::Failed(failure) => {
                if matches!(
                    request.mode(),
                    uniclaviger_data::position::PositionMode::Execute(_)
                ) {
                    task.resimulation_result(PositionTaskResult::Failed(failure), run.now)
                } else {
                    task.simulation_result(PositionTaskResult::Failed(failure), "", run.now)
                }
            }
        }
    }

    fn prepare_and_sign(
        &mut self,
        request_id: &RequestId,
        task: &mut PositionTask,
        state: &mut RequirementState,
        run: &mut PositionRun,
    ) -> Result<PositionTaskStep, PositionError> {
        let plan = state.plan.clone().ok_or_else(|| contract_error())?;
        let message = state.message.clone().ok_or_else(|| contract_error())?;
        run.record(POSITION_TASK_PREPARE_SIGN);
        let prepared = match self.tasks.position_signer_request(
            EFFECT_PREPARE_SIGN_REQUEST,
            (
                message.clone(),
                request_id.clone(),
                POSITION_SIGN_CONTEXT.to_string(),
            ),
        ) {
            Ok(prepared) => prepared,
            Err(error) => {
                return task.signing_failed(PositionFailure::new(error));
            }
        };
        run.record(POSITION_TASK_SIGN_MESSAGE);
        let expected = SignerPublicKey::from_bytes(plan.signer().bytes());
        let signed =
            match self
                .tasks
                .position_sign_message(EFFECT_SIGN_MESSAGE, prepared, &expected)
            {
                Ok(signed) => signed,
                Err(error) => {
                    return task.signing_failed(PositionFailure::new(error));
                }
            };
        let assembled =
            self.tasks
                .position_assemble_signed(EFFECT_ASSEMBLE_SIGNED, &message, &signed);
        match assembled {
            Ok(signed_transaction) => {
                state.signed_transaction = Some(signed_transaction);
                task.signature_verified(signed.signature(), signed.signer_public_key().clone())
            }
            Err(error) => task.signing_failed(PositionFailure::new(error)),
        }
    }

    fn persist_frozen_signature(
        &mut self,
        signature: SignatureBytes,
        task: &mut PositionTask,
        state: &mut RequirementState,
        run: &mut PositionRun,
    ) -> Result<PositionTaskStep, PositionError> {
        let Some(record) = state.preview_record.clone() else {
            return task.freeze_failed(run.now);
        };
        let digest = record.digest();
        run.record(POSITION_TASK_PREVIEW_STORE);
        run.enter("position-preview-store");
        let signed_record = self.tasks.position_record_signature(
            EFFECT_RECORD_SIGNATURE,
            digest,
            record.revision(),
            signature,
            PreviewSignatureStage::SignedVerified,
            run.now,
        );
        let frozen_record = match signed_record {
            Ok(updated) => {
                state.preview_record = Some(updated.clone());
                let result = self.tasks.position_record_signature(
                    EFFECT_RECORD_SIGNATURE,
                    digest,
                    updated.revision(),
                    signature,
                    PreviewSignatureStage::Frozen,
                    run.now,
                );
                result.ok()
            }
            Err(_) => None,
        };
        run.leave();
        let Some(frozen_record) = frozen_record else {
            return task.freeze_failed(run.now);
        };
        state.preview_record = Some(frozen_record);
        run.record(POSITION_TASK_BLOCK_HEIGHT);
        let block_height = match self.tasks.position_block_height(EFFECT_BLOCK_HEIGHT) {
            Ok(height) => height,
            Err(_) => return task.freeze_failed(run.now),
        };
        let last_valid = state
            .last_valid_block_height
            .ok_or_else(|| contract_error())?;
        task.frozen(run.now, block_height, last_valid)
    }
}

fn step_to_event(
    step: Result<PositionTaskStep, PositionError>,
    run: &mut PositionRun,
) -> (
    Option<PositionTaskRequirement>,
    Option<host_position_flow::Event>,
) {
    match step {
        Ok(PositionTaskStep::NextTask(requirement)) => (
            Some(requirement),
            Some(host_position_flow::Event::TaskAdvanced),
        ),
        Ok(PositionTaskStep::Terminal(report)) => {
            if let Some(error) = report.error() {
                run.errors.push(error);
            }
            run.report = Some(report);
            (None, Some(host_position_flow::Event::Terminal))
        }
        Err(error) => {
            run.errors.push(error);
            run.contract_errors.push(contract_safe_error());
            (None, Some(host_position_flow::Event::TaskStopped))
        }
    }
}

fn contract_error() -> PositionError {
    PositionError::Write {
        code: WriteErrorCode::ContractViolation,
    }
}

fn contract_safe_error() -> SafeError {
    SafeError::new(
        uniclaviger_data::shapes::SafeErrorCode::ContractViolation,
        "position host contract violation",
    )
}

fn outcome_from(run: PositionRun) -> PositionHostOutcome {
    PositionHostOutcome {
        status: HostStatus::OutputFailed,
        report: run.report,
        rendered: run.rendered,
        output_written: run.output_written,
        task_order: run.task_order,
        acquired_resources: run.lifecycle.acquired().to_vec(),
        released_resources: run.lifecycle.released().to_vec(),
        errors: run.errors,
        contract_errors: run.contract_errors,
    }
}
