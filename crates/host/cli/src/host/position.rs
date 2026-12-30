//! Host session for the v2 position-management simulation flow.
//!
//! The session receives one validated immutable endpoint, both injected RPC
//! transports, the Host clock, a nonce source, the local preview store and an
//! injected planner. Every advancement is driven by a lower task answer or by
//! a `PositionTask` requirement/terminal report; the Host makes no business
//! decision of its own. Simulate requests never require signing or sending,
//! and execution capabilities are absent by default through the refusable
//! `HostTasks` execution port.

use uniclaviger_component_task_contract::contracts::{
    CheckPositionSignatureStatusTask, CompilePositionPlanTask, DecodeScopePricesTask,
    DescribePositionOraclesTask, PositionPlannerTask, PreviewStoreTask, ProjectPositionOutputTask,
    QuotePositionFeeTask, QuotePositionRentTask, ReadBindingTask, ReadPositionBatchTask,
    ReadPositionBlockHeightTask, ReadPositionSnapshotTask, SimulatePositionTransactionTask,
    SubmitTransactionTask, TaskContract, TaskDescriptor, TaskKind,
};
use uniclaviger_component_wallet_binding::ResolveWalletOutcome;
use uniclaviger_component_write_transaction::{
    PositionPolicySession, PositionTask, PositionTaskRequirement, PositionTaskStep,
};
use uniclaviger_data::contracts::{OutputMode, ProcessResult, RenderedOutput};
use uniclaviger_data::oracle::{OracleDecodeAnswer, OraclePlanEvidence, OracleWork};
use uniclaviger_data::position::{
    PlannedPosition, PositionAccountSnapshot, PositionError, PositionFailure, PositionPlan,
    PositionPlanUsage, PositionPlanningInput, PositionReport, PositionRequest, PositionSnapshot,
    PositionStatus, PositionTaskResult, PreviewRecord, SimulationReceipt,
};
use uniclaviger_data::shapes::{AccountId, RequestId, Revision, SafeError, Slot, Timestamp};
use uniclaviger_data::write::{
    MessageDigest, SignatureBytes, SignedTransaction, SignerPublicKey, UnsignedMessage,
    WriteErrorCode,
};
use uniclaviger_klend::{KlendAccountSource, KlendBatchSource};
use uniclaviger_rpc::{PositionReadEndpoint, RpcTransport};
use uniclaviger_solana_tx::PositionTransactionCompiler;
use uniclaviger_store::{LocalStore, PreviewSignatureStage, PreviewStoreTask as StorePreview};
use uniclaviger_terminal::PositionReportProjectionTask;
use uniclaviger_tx_submit::{PositionRpcTask, SendOutcome, SolanaRpcTransport, TxSubmitError};

use super::machine::host_position_flow;
use super::rpc::HostPositionTransports;
use super::{
    HostClock, HostIo, HostLifecycle, HostRetryPolicy, HostSleeper, HostStatus, HostTasks,
    RuntimeNow,
};

const POSITION_SIGN_CONTEXT: &str = "kamino-position-v2";

/// Injected planner port. T17 wires the single K `PositionPlannerTask` here;
/// this session only passes the bound request, observed source, read snapshot,
/// declared task descriptors, simulation evidence and receipts by value.
pub trait PositionPlannerPort {
    /// Legacy bare-plan port retained only for old injected test doubles.
    /// Production implementations never expose a bare plan and override
    /// [`PositionPlannerPort::plan_position_input`] with the checked usage
    /// ceiling entry.
    fn plan_position(
        &mut self,
        task: TaskDescriptor,
        input: (PositionRequest, PositionSnapshot),
    ) -> PositionTaskResult<PositionPlan> {
        let _ = (task, input);
        PositionTaskResult::Failed(PositionFailure::new(
            PositionError::UnsupportedConfiguration,
        ))
    }

    /// Checked planning entry: request, same snapshot and explicit oracle
    /// evidence in, plan plus its per-round usage ceiling out. The default is
    /// only a compatibility bridge for old injected test doubles; the formal
    /// adapter overrides it and always calls K's checked planning entry.
    fn plan_position_input(
        &mut self,
        task: TaskDescriptor,
        input: PositionPlanningInput,
    ) -> PositionTaskResult<PlannedPosition> {
        if task != PositionPlannerTask::descriptor() {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                code: WriteErrorCode::ContractViolation,
            }));
        }
        let request = input.request().clone();
        let snapshot = input.snapshot().clone();
        let usage = match input.oracle() {
            OraclePlanEvidence::NoExternalDecode => PositionPlanUsage::ExecuteAllowed,
            OraclePlanEvidence::DecodeScopePrices(_) => PositionPlanUsage::SimulationOnly,
        };
        match self.plan_position(task, (request, snapshot)) {
            PositionTaskResult::Completed(plan) => {
                PositionTaskResult::Completed(PlannedPosition::new(plan, usage))
            }
            PositionTaskResult::Failed(failure) => PositionTaskResult::Failed(failure),
        }
    }

    /// Run K's single-batch observed reader with both declared descriptors.
    /// The default delegates to the legacy injected double only.
    #[allow(clippy::too_many_arguments)]
    fn read_position_snapshot(
        &mut self,
        task: TaskDescriptor,
        batch_task: TaskDescriptor,
        source: &mut dyn KlendAccountSource,
        batch_source: &mut dyn KlendBatchSource,
        input: uniclaviger_data::position::PositionReadInput,
        genesis_hash: AccountId,
        observed_at: Timestamp,
    ) -> PositionTaskResult<PositionSnapshot> {
        let _ = batch_source;
        if task != ReadPositionSnapshotTask::descriptor()
            || batch_task != ReadPositionBatchTask::descriptor()
        {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                code: WriteErrorCode::ContractViolation,
            }));
        }
        self.read_observed(
            task,
            source,
            input.request().clone(),
            genesis_hash,
            None,
            observed_at,
            input.caller_floor(),
        )
    }

    /// Describe whether this bound request and B snapshot need an external
    /// Oracle decode round. The default keeps legacy Pyth-only test doubles
    /// working; the formal adapter always calls K's descriptor-checked entry.
    fn describe_oracles(
        &mut self,
        task: TaskDescriptor,
        request: &PositionRequest,
        snapshot: &PositionSnapshot,
    ) -> PositionTaskResult<OracleWork> {
        let _ = (request, snapshot);
        if task != DescribePositionOraclesTask::descriptor() {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                code: WriteErrorCode::ContractViolation,
            }));
        }
        PositionTaskResult::Completed(OracleWork::NoExternalDecode)
    }

    /// Decode one complete Scope input through the Scope plugin task. The
    /// formal adapter overrides this with the descriptor-checked plugin call.
    fn decode_scope_prices(
        &mut self,
        task: TaskDescriptor,
        input: uniclaviger_data::oracle::OracleDecodeInput,
    ) -> PositionTaskResult<OracleDecodeAnswer> {
        let _ = input;
        if task != DecodeScopePricesTask::descriptor() {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                code: WriteErrorCode::ContractViolation,
            }));
        }
        PositionTaskResult::Failed(PositionFailure::new(
            PositionError::UnsupportedConfiguration,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn read_observed(
        &mut self,
        task: TaskDescriptor,
        source: &mut dyn KlendAccountSource,
        request: PositionRequest,
        genesis_hash: AccountId,
        block_time: Option<Timestamp>,
        observed_at: Timestamp,
        caller_floor: Option<Slot>,
    ) -> PositionTaskResult<PositionSnapshot> {
        let _ = (
            task,
            source,
            request,
            genesis_hash,
            block_time,
            observed_at,
            caller_floor,
        );
        PositionTaskResult::Failed(PositionFailure::new(
            PositionError::UnsupportedConfiguration,
        ))
    }

    fn simulation_post_accounts(
        &mut self,
        task: TaskDescriptor,
        plan: &PositionPlan,
        snapshot: &PositionSnapshot,
        selection_review_slot: Option<Slot>,
        blockhash_context_slot: Slot,
    ) -> PositionTaskResult<(Slot, Vec<PositionAccountSnapshot>)> {
        let _ = (
            task,
            plan,
            snapshot,
            selection_review_slot,
            blockhash_context_slot,
        );
        PositionTaskResult::Failed(PositionFailure::new(
            PositionError::UnsupportedConfiguration,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn validate_simulation(
        &mut self,
        task: TaskDescriptor,
        plan: &PositionPlan,
        snapshot: &PositionSnapshot,
        selection_review_slot: Option<Slot>,
        blockhash_context_slot: Slot,
        receipt: &SimulationReceipt,
    ) -> PositionTaskResult<SimulationReceipt> {
        let _ = (
            task,
            plan,
            snapshot,
            selection_review_slot,
            blockhash_context_slot,
            receipt,
        );
        PositionTaskResult::Failed(PositionFailure::new(
            PositionError::UnsupportedConfiguration,
        ))
    }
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
    pub task_order: Vec<TaskKind>,
    pub acquired_resources: Vec<String>,
    pub released_resources: Vec<String>,
    pub errors: Vec<PositionError>,
    pub contract_errors: Vec<SafeError>,
}

struct PositionRun {
    now: Timestamp,
    lifecycle: HostLifecycle,
    task_order: Vec<TaskKind>,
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

    fn record(&mut self, kind: TaskKind) {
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
                tasks.read_binding(ReadBindingTask::descriptor(), read_scope.clone())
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
            run.record(TaskKind::ReadBinding);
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
            run.record(ProjectPositionOutputTask::descriptor().kind);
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
                let descriptor = PreviewStoreTask::descriptor();
                run.record(descriptor.kind);
                run.enter("position-preview-store");
                let loaded = self
                    .tasks
                    .position_load_preview(descriptor, digest, run.now);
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
                run.record(PreviewStoreTask::descriptor().kind);
                run.enter("position-preview-store");
                let stored = StorePreview::new(&self.store).run(record, Revision::INITIAL, run.now);
                run.leave();
                match stored {
                    ProcessResult::Completed(record) => {
                        state.preview_record = Some(record);
                        task.preview_stored(run.now)
                    }
                    ProcessResult::Refused(_)
                    | ProcessResult::Unavailable(_)
                    | ProcessResult::Failed(_) => task.preview_unavailable(run.now),
                }
            }
            PositionTaskRequirement::CheckSignerIdentity => {
                let descriptor =
                    uniclaviger_component_task_contract::contracts::SignMessageTask::descriptor();
                run.record(descriptor.kind);
                let result = match self.tasks.position_signer_identity(descriptor) {
                    Ok(key) => PositionTaskResult::Completed(key),
                    Err(error) => PositionTaskResult::Failed(PositionFailure::new(error)),
                };
                task.signer_identity_result(run.now, result)
            }
            PositionTaskRequirement::ClaimPreview {
                digest,
                expected_revision,
            } => {
                let descriptor = PreviewStoreTask::descriptor();
                run.record(descriptor.kind);
                run.enter("position-preview-store");
                let claimed = self.tasks.position_claim_preview(
                    descriptor,
                    digest,
                    expected_revision,
                    run.now,
                );
                run.leave();
                match claimed {
                    Ok(record) => {
                        state.preview_record = Some(record);
                        task.claim(run.now, true)
                    }
                    Err(error) => task.claim_failed(run.now, PositionFailure::new(error)),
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
                let descriptor = SubmitTransactionTask::descriptor();
                run.record(descriptor.kind);
                match self.tasks.position_broadcast(descriptor, &signed) {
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
            PositionTaskRequirement::ResendFrozenTransaction => {
                let signed = state
                    .signed_transaction
                    .clone()
                    .ok_or_else(|| contract_error())?;
                let descriptor = SubmitTransactionTask::descriptor();
                run.record(descriptor.kind);
                match self.tasks.position_resend(descriptor, &signed) {
                    Ok(_) => task.status_absent(run.now),
                    Err(error) => task.status_unresolved(error, run.now),
                }
            }
            PositionTaskRequirement::CheckSignatureStatus { signature } => {
                let descriptor = CheckPositionSignatureStatusTask::descriptor();
                run.record(descriptor.kind);
                match self.tasks.position_signature_status(descriptor, &signature) {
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
        let read_descriptor = ReadPositionSnapshotTask::descriptor();
        let batch_descriptor = ReadPositionBatchTask::descriptor();
        run.record(read_descriptor.kind);
        run.enter("position-read");
        let observed = super::position_io::read_observed(
            &self.transports,
            self.planner,
            read_descriptor,
            batch_descriptor,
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

        let describe_descriptor = DescribePositionOraclesTask::descriptor();
        run.record(describe_descriptor.kind);
        run.enter("position-describe-oracles");
        let work = self
            .planner
            .describe_oracles(describe_descriptor, request, &snapshot);
        run.leave();
        let evidence = match work {
            PositionTaskResult::Completed(OracleWork::NoExternalDecode) => {
                OraclePlanEvidence::NoExternalDecode
            }
            PositionTaskResult::Completed(OracleWork::DecodeScopePrices(input)) => {
                let decode_descriptor = DecodeScopePricesTask::descriptor();
                run.record(decode_descriptor.kind);
                run.enter("position-decode-scope");
                let answer = self.planner.decode_scope_prices(decode_descriptor, input);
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
        let descriptor = PositionPlannerTask::descriptor();
        run.record(descriptor.kind);
        run.enter("position-plan");
        let planned = self.planner.plan_position_input(descriptor, planning);
        run.leave();
        if let PositionTaskResult::Completed(planned) = &planned {
            state.plan = Some(planned.plan().clone());
        }
        task.plan_planned_result(planned)
    }

    fn compile_position(
        &mut self,
        task: &mut PositionTask,
        state: &mut RequirementState,
        run: &mut PositionRun,
    ) -> Result<PositionTaskStep, PositionError> {
        let plan = state.plan.clone().ok_or_else(|| contract_error())?;
        let snapshot = state.snapshot.clone().ok_or_else(|| contract_error())?;
        run.record(CompilePositionPlanTask::descriptor().kind);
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
        let rpc = PositionRpcTask::new(self.transports.tx_transport(), &config);
        let blockhash = match rpc.get_latest_blockhash_at(floor) {
            PositionTaskResult::Completed(blockhash) => blockhash,
            PositionTaskResult::Failed(failure) => {
                run.leave();
                return task.compile_failed(failure);
            }
        };
        state.blockhash_context_slot = Some(blockhash.context_slot);
        let compiled = PositionTransactionCompiler::new().compile_task((plan, blockhash.blockhash));
        run.leave();
        let execution = match compiled {
            ProcessResult::Completed(execution) => execution,
            ProcessResult::Refused(error)
            | ProcessResult::Unavailable(error)
            | ProcessResult::Failed(error) => {
                run.contract_errors.push(error.clone());
                return task.compile_failed(failure_from_safe_error(&error));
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
        let descriptor = SimulatePositionTransactionTask::descriptor();
        let (minimum_slot, post_accounts) = match self.planner.simulation_post_accounts(
            descriptor,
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

        run.record(QuotePositionFeeTask::descriptor().kind);
        run.enter("position-fee");
        let rpc = PositionRpcTask::new(self.transports.tx_transport(), &config);
        let fee = rpc.quote_position_fee_at(&message, minimum_slot);
        run.leave();
        let fee_lamports = match fee {
            PositionTaskResult::Completed(fee) => fee,
            PositionTaskResult::Failed(failure) => return task.pre_simulation_failed(failure),
        };

        let mut measured_rent: u64 = 0;
        for estimate in plan.rent() {
            run.record(QuotePositionRentTask::descriptor().kind);
            run.enter("position-rent");
            let rpc = PositionRpcTask::new(self.transports.tx_transport(), &config);
            let quote = rpc.quote_position_rent(estimate.bytes()).into_result();
            run.leave();
            let lamports = match quote {
                Ok(lamports) => lamports,
                Err(error) => {
                    return task.pre_simulation_failed(PositionFailure::new(map_tx_error(error)));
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
            PositionPolicySession::validate_measured_limits(&plan, fee_lamports, measured_rent)
        {
            return task.pre_simulation_failed(PositionFailure::new(error));
        }
        if measured_rent != plan.total_rent_lamports() {
            return task.pre_simulation_failed(PositionFailure::new(PositionError::Write {
                code: WriteErrorCode::BoundsExceeded,
            }));
        }

        run.record(SimulatePositionTransactionTask::descriptor().kind);
        run.enter("position-simulate");
        let rpc = PositionRpcTask::new(self.transports.tx_transport(), &config);
        let simulated = rpc.simulate_position_transaction_with_context(
            &message,
            digest,
            &post_accounts,
            snapshot.batch().slot(),
            selection_review_slot,
            blockhash_context_slot,
        );
        let validated = match simulated {
            PositionTaskResult::Completed(receipt) => self.planner.validate_simulation(
                descriptor,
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
                if request.mode().is_execute() {
                    task.resimulation_result(PositionTaskResult::Completed(receipt), run.now)
                } else {
                    let nonce = self.nonce.next_nonce(run.now);
                    task.simulation_result(PositionTaskResult::Completed(receipt), &nonce, run.now)
                }
            }
            PositionTaskResult::Failed(failure) => {
                if request.mode().is_execute() {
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
        let descriptor =
            uniclaviger_component_task_contract::contracts::PrepareSignRequestTask::descriptor();
        run.record(descriptor.kind);
        let prepared = match self.tasks.position_signer_request(
            descriptor,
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
        let descriptor =
            uniclaviger_component_task_contract::contracts::SignMessageTask::descriptor();
        run.record(descriptor.kind);
        let expected = SignerPublicKey::from_bytes(plan.signer().bytes());
        let signed = match self
            .tasks
            .position_sign_message(descriptor, prepared, &expected)
        {
            Ok(signed) => signed,
            Err(error) => {
                return task.signing_failed(PositionFailure::new(error));
            }
        };
        let assembled = self
            .tasks
            .position_assemble_signed(descriptor, &message, &signed);
        match assembled {
            Ok(signed_transaction) => {
                state.signed_transaction = Some(signed_transaction);
                task.signature_verified(
                    signed.signature(),
                    signed.signer_public_key().clone(),
                    true,
                )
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
        let descriptor = PreviewStoreTask::descriptor();
        let Some(record) = state.preview_record.clone() else {
            return task.freeze_failed(run.now);
        };
        let digest = record.digest();
        run.record(descriptor.kind);
        run.enter("position-preview-store");
        let signed_record = self.tasks.position_record_signature(
            descriptor,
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
                    descriptor,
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
        let descriptor = ReadPositionBlockHeightTask::descriptor();
        run.record(descriptor.kind);
        let block_height = match self.tasks.position_block_height(descriptor) {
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

fn map_safe_error(error: &SafeError) -> PositionError {
    match error.code {
        uniclaviger_data::shapes::SafeErrorCode::UnsupportedSource => {
            PositionError::UnsupportedConfiguration
        }
        uniclaviger_data::shapes::SafeErrorCode::SettingUnreadable => {
            PositionError::PreviewUnavailable
        }
        uniclaviger_data::shapes::SafeErrorCode::TimedOut => PositionError::SnapshotIncomplete,
        uniclaviger_data::shapes::SafeErrorCode::InvalidInput => contract_error(),
        _ => contract_error(),
    }
}

fn failure_from_safe_error(error: &SafeError) -> PositionFailure {
    PositionFailure::new(map_safe_error(error))
}

fn map_tx_error(error: TxSubmitError) -> PositionError {
    match error {
        TxSubmitError::FeeUnavailable => PositionError::FeeUnavailable,
        TxSubmitError::FeeExceeded => PositionError::FeeExceeded,
        TxSubmitError::RentExceeded => PositionError::Write {
            code: WriteErrorCode::BoundsExceeded,
        },
        TxSubmitError::UnsupportedNetwork => PositionError::UnsupportedConfiguration,
        other => PositionError::Write {
            code: other.write_error_code(),
        },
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
