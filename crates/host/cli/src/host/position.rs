//! Host session for the v2 position-management simulation flow.
//!
//! The session receives one validated immutable endpoint, both injected RPC
//! transports, the Host clock, a nonce source, the local preview store and an
//! injected planner. Every advancement is driven by a lower task answer or by
//! a `PositionTask` requirement/terminal report; the Host makes no business
//! decision of its own. Simulate requests never require signing or sending,
//! and execution capabilities are absent by default through the refusable
//! `HostTasks` execution port.

use kamino_agent_component_task_contract::contracts::{
    CheckPositionSignatureStatusTask, CompilePositionPlanTask, PositionPlannerTask,
    PreviewStoreTask, ProjectPositionOutputTask, QuotePositionFeeTask, QuotePositionRentTask,
    ReadPositionBlockHeightTask, ReadPositionSnapshotTask, SimulatePositionTransactionTask,
    SubmitTransactionTask, TaskContract, TaskDescriptor, TaskKind,
};
use kamino_agent_component_write_transaction::{
    PositionPolicySession, PositionTask, PositionTaskRequirement, PositionTaskStep,
};
use kamino_agent_data::contracts::{OutputMode, ProcessResult, RenderedOutput};
use kamino_agent_data::position::{
    PositionError, PositionPlan, PositionReport, PositionRequest, PositionSnapshot, PositionStatus,
    PreviewRecord,
};
use kamino_agent_data::shapes::{RequestId, Revision, SafeError, Timestamp};
use kamino_agent_data::write::{
    MessageDigest, SignatureBytes, SignedTransaction, SignerPublicKey, UnsignedMessage,
    WriteErrorCode,
};
use kamino_agent_plugin_rpc::{PositionReadEndpoint, RpcTransport};
use kamino_agent_plugin_solana_tx::PositionTransactionCompiler;
use kamino_agent_plugin_store::{
    LocalStore, PreviewSignatureStage, PreviewStoreTask as StorePreview,
};
use kamino_agent_plugin_terminal::PositionReportProjectionTask;
use kamino_agent_plugin_tx_submit::{
    PositionRpcTask, SendOutcome, SolanaRpcTransport, TxSubmitError,
};

use super::machine::host_position_flow;
use super::rpc::HostPositionTransports;
use super::{
    HostClock, HostIo, HostLifecycle, HostRetryPolicy, HostSleeper, HostStatus, HostTasks,
};

const POSITION_SIGN_CONTEXT: &str = "kamino-position-v2";

/// Injected planner port. T17 wires the single K `PositionPlannerTask` here;
/// this session only passes the bound request, read snapshot and declared task
/// descriptor by value.
pub trait PositionPlannerPort {
    fn plan_position(
        &mut self,
        task: TaskDescriptor,
        input: (PositionRequest, PositionSnapshot),
    ) -> ProcessResult<PositionPlan>;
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
        let now = self.clock.now();
        let mut run = PositionRun::new(now);
        run.enter("position-session");
        if !super::position_io::transports_match(&self.transports, &self.endpoint) {
            run.errors.push(PositionError::InvalidRpcUrl);
            run.lifecycle.shutdown();
            return outcome_from(run);
        }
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
        let (wallet, used_binding) =
            match super::position_io::resolve_wallet(&self.store, &input.request) {
                Ok(value) => value,
                Err(error) => {
                    run.errors.push(error);
                    return false;
                }
            };
        if used_binding {
            run.record(TaskKind::ReadBinding);
        }
        let request = match super::position_io::with_wallet(&input.request, wallet) {
            Ok(request) => request,
            Err(error) => {
                run.errors.push(error);
                return false;
            }
        };
        let authority = self.tasks.position_execution_authority();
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
                    let Some(next) = flow.step(host_position_flow::Event::ProjectionFailed) else {
                        run.contract_errors.push(contract_safe_error());
                        return false;
                    };
                    flow = next;
                }
            }
        }
        flow == host_position_flow::State::Completed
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
                match loaded {
                    Ok(record) => {
                        state.preview_record = Some(record.clone());
                        task.load_original(record, run.now)
                    }
                    Err(error) => Err(error),
                }
            }
            PositionTaskRequirement::CompilePositionPlan => {
                let plan = state.plan.clone().ok_or_else(|| contract_error())?;
                run.record(CompilePositionPlanTask::descriptor().kind);
                run.enter("position-compile");
                let config = self.transports.tx_config()?;
                let rpc = PositionRpcTask::new(self.transports.tx_transport(), &config);
                let blockhash = match rpc.get_latest_blockhash().into_result() {
                    Ok(blockhash) => blockhash,
                    Err(error) => {
                        run.leave();
                        return Err(map_tx_error(error));
                    }
                };
                let compiled =
                    PositionTransactionCompiler::new().compile_task((plan, blockhash.blockhash));
                run.leave();
                let execution = unpack_process(compiled, run)?;
                state.message = Some(execution.message().clone());
                state.digest = Some(execution.message_digest());
                state.last_valid_block_height = Some(blockhash.last_valid_block_height);
                task.compiled()
            }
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
                    kamino_agent_component_task_contract::contracts::SignMessageTask::descriptor();
                run.record(descriptor.kind);
                let key = self.tasks.position_signer_identity(descriptor)?;
                task.signer_identity(run.now, key)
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
                let accepted = match claimed {
                    Ok(record) => {
                        state.preview_record = Some(record);
                        true
                    }
                    Err(_) => false,
                };
                task.claim(run.now, accepted)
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
                self.tasks.position_resend(descriptor, &signed)?;
                task.status_absent(run.now)
            }
            PositionTaskRequirement::CheckSignatureStatus { signature } => {
                let descriptor = CheckPositionSignatureStatusTask::descriptor();
                run.record(descriptor.kind);
                let status = self
                    .tasks
                    .position_signature_status(descriptor, &signature)?;
                match status {
                    PositionStatus::Confirmed => {
                        task.status_confirmed(kamino_agent_data::shapes::Slot(0), run.now)
                    }
                    PositionStatus::Failed => task.status_failed(
                        PositionError::Write {
                            code: WriteErrorCode::SubmitRejected,
                        },
                        run.now,
                    ),
                    PositionStatus::Unknown => task.status_unresolved(
                        PositionError::Write {
                            code: WriteErrorCode::SubmitUnknown,
                        },
                        run.now,
                    ),
                    _ => Err(contract_error()),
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
        let wallet = PositionRequest::wallet(request)
            .cloned()
            .ok_or_else(|| PositionError::UnsupportedConfiguration)?;
        run.record(ReadPositionSnapshotTask::descriptor().kind);
        run.enter("position-read");
        let snapshot =
            super::position_io::read_snapshot(&self.transports, request, &wallet, run.now);
        run.leave();
        let snapshot = snapshot?;
        state.snapshot = Some(snapshot.clone());
        let descriptor = PositionPlannerTask::descriptor();
        run.record(descriptor.kind);
        run.enter("position-plan");
        let planned = self
            .planner
            .plan_position(descriptor, (request.clone(), snapshot));
        run.leave();
        let plan = unpack_process(planned, run)?;
        state.plan = Some(plan.clone());
        task.plan_ready(plan)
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
        let config = self.transports.tx_config()?;

        run.record(QuotePositionFeeTask::descriptor().kind);
        run.enter("position-fee");
        let rpc = PositionRpcTask::new(self.transports.tx_transport(), &config);
        let fee = rpc.quote_position_fee(&message).into_result();
        run.leave();
        let fee_lamports = match fee {
            Ok(fee) => fee,
            Err(error) => return Err(map_tx_error(error)),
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
                Err(error) => return Err(map_tx_error(error)),
            };
            measured_rent =
                measured_rent
                    .checked_add(lamports)
                    .ok_or_else(|| PositionError::Write {
                        code: WriteErrorCode::BoundsExceeded,
                    })?;
        }
        PositionPolicySession::validate_measured_limits(&plan, fee_lamports, measured_rent)?;
        if measured_rent != plan.total_rent_lamports() {
            return Err(PositionError::Write {
                code: WriteErrorCode::BoundsExceeded,
            });
        }

        run.record(SimulatePositionTransactionTask::descriptor().kind);
        run.enter("position-simulate");
        let rpc = PositionRpcTask::new(self.transports.tx_transport(), &config);
        let receipt = rpc
            .simulate_position_transaction(&message, digest, snapshot.accounts())
            .into_result();
        run.leave();
        let receipt = match receipt {
            Ok(receipt) => receipt,
            Err(error) => return Err(map_tx_error(error)),
        };
        if request.mode().is_execute() {
            task.resimulation_ready(receipt, run.now)
        } else {
            let nonce = self.nonce.next_nonce(run.now);
            task.simulation_ready(receipt, &nonce, run.now)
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
            kamino_agent_component_task_contract::contracts::PrepareSignRequestTask::descriptor();
        run.record(descriptor.kind);
        let prepared = self.tasks.position_signer_request(
            descriptor,
            (
                message.clone(),
                request_id.clone(),
                POSITION_SIGN_CONTEXT.to_string(),
            ),
        )?;
        let descriptor =
            kamino_agent_component_task_contract::contracts::SignMessageTask::descriptor();
        run.record(descriptor.kind);
        let expected = SignerPublicKey::from_bytes(plan.signer().bytes());
        let signed = self
            .tasks
            .position_sign_message(descriptor, prepared, &expected);
        let signed_message = match signed {
            Ok(message) => message,
            Err(_) => {
                return task.signature_verified(
                    SignatureBytes::from_bytes([0u8; 64]),
                    SignerPublicKey::from_bytes([0u8; 32]),
                    false,
                );
            }
        };
        let assembled = self
            .tasks
            .position_assemble_signed(descriptor, &message, &signed_message);
        match assembled {
            Ok(signed_transaction) => {
                state.signed_transaction = Some(signed_transaction);
                task.signature_verified(
                    signed_message.signature(),
                    signed_message.signer_public_key().clone(),
                    true,
                )
            }
            Err(_) => task.signature_verified(
                signed_message.signature(),
                signed_message.signer_public_key().clone(),
                false,
            ),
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
            run.report = Some(report);
            (None, Some(host_position_flow::Event::Terminal))
        }
        Err(error) => {
            run.errors.push(error);
            (None, Some(host_position_flow::Event::TaskStopped))
        }
    }
}

fn unpack_process<T>(result: ProcessResult<T>, run: &mut PositionRun) -> Result<T, PositionError> {
    match result {
        ProcessResult::Completed(value) => Ok(value),
        ProcessResult::Refused(error)
        | ProcessResult::Unavailable(error)
        | ProcessResult::Failed(error) => {
            let mapped = map_safe_error(&error);
            run.contract_errors.push(error);
            Err(mapped)
        }
    }
}

fn map_safe_error(error: &SafeError) -> PositionError {
    match error.code {
        kamino_agent_data::shapes::SafeErrorCode::UnsupportedSource => {
            PositionError::UnsupportedConfiguration
        }
        kamino_agent_data::shapes::SafeErrorCode::SettingUnreadable => {
            PositionError::PreviewUnavailable
        }
        kamino_agent_data::shapes::SafeErrorCode::TimedOut => PositionError::SnapshotIncomplete,
        _ => contract_error(),
    }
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
        kamino_agent_data::shapes::SafeErrorCode::ContractViolation,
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
