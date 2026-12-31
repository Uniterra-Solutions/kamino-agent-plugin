//! Host-position wiring tests with scripted task-machine test doubles.
//!
//! Every lower layer (component binding/query task machines and plugin read,
//! store, collect and output tasks) is replaced by a scripted machine that
//! hands out declared outcome classes in any order: success, failure,
//! undecidable, delayed and out-of-order. Assertions cover only which event
//! went to which machine, in what order, with what values, and lifecycle
//! acquisition/reverse-order release. Local business results are never
//! asserted here; they are covered by component and plugin tests.

mod support;

use std::cell::Cell;
use std::collections::VecDeque;

use uniclaviger_component_position_reconcile::reconcile::ReconcileTask;
use uniclaviger_component_positions_query::query_task::{
    AccountEvidenceRequirement, FieldSupplementGroup, FieldSupplementRequirement,
    FreezeTargetInput, FreezeTargetOutcome, QueryDispatch, QueryPlan, QueryReply, QueryTask,
    QueryTaskInput, QueryTaskOutcome, QueryTaskReport, ReplyKind, SectionKind, SectionRequirement,
};
use uniclaviger_component_task_contract::contracts::*;
use uniclaviger_component_wallet_binding::binding_task::{
    BindingTaskInput, BindingTaskOutcome, BindingTaskReport, UnbindBindingInput,
    UnbindBindingOutcome, ViewBindingInput, ViewBindingOutcome,
};
use uniclaviger_component_wallet_binding::{
    ValidateAddressInput, ValidateAddressOutcome, ValidateAddressRefusal,
};
use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::{JSON_SCHEMA_VERSION, PAGE_VERSION};
use uniclaviger_data::shapes::*;
use uniclaviger_host::host::machine::{
    host_command_flow, host_lifecycle_flow, host_output_flow, host_query_flow,
};
use uniclaviger_host::{
    FixedClock, Host, HostClock, HostCommand, HostConfig, HostIo, HostLifecycle, HostOutcome,
    HostRequest, HostStatus, HostTasks, KLEND_PROGRAM_ID, RuntimeNow,
};
use uniclaviger_kernel::{MachineSpec, validate_machine};
use uniclaviger_store::{
    CommitBindingOutcome, ReadBindingOutcome, StoreReadOutcome, StoreTaskOutcome,
};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const WALLET_C: &str = "CktdckSe6NPFRwUFEwx8GqKSsQnai7KhMdSeLKexrfz";
const NOW: i64 = 1_700_000_000_000;

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-default", Network::MainnetBeta)
}

fn request(command: HostCommand, mode: OutputMode) -> HostRequest {
    HostRequest {
        request_id: RequestId("req-wiring".to_string()),
        scope: scope(),
        command,
        mode,
    }
}

fn sample_report(command: CommandKind) -> Report {
    Report {
        schema_version: FormatVersion::new(JSON_SCHEMA_VERSION),
        command,
        binding: Binding::unbound(Revision::INITIAL),
        scope: Some(scope()),
        target: None,
        observed_at: Timestamp::from_millis(NOW),
        slot_range: None,
        scope_version: PageVersion::new(PAGE_VERSION),
        status: Completeness::Complete,
        proven_empty_scope: false,
        requires_retry: false,
        coverage: Coverage {
            sections: Vec::new(),
            accounts: Vec::new(),
            conflicts: Vec::new(),
            slot_range: None,
        },
        groups: Vec::new(),
        positions: Vec::new(),
        issues: Vec::new(),
    }
}

fn target() -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-wiring".to_string()),
        scope: scope(),
        wallet: wallet(WALLET_A),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

fn evidence(target: &QueryTarget, origin: SourceOrigin) -> ExternalEvidence {
    ExternalEvidence {
        target: target.clone(),
        source: SourceRef {
            origin,
            locator: "scripted".to_string(),
        },
        outcome: EvidenceOutcome::Complete,
        observations: Vec::new(),
        sections: Vec::new(),
        accounts: Vec::new(),
        issues: Vec::new(),
        unexamined: Vec::new(),
        observed_at: target.read_started_at,
        slot_range: None,
    }
}

fn process_class<T>(result: &ProcessResult<T>) -> &'static str {
    match result {
        ProcessResult::Completed(_) => "Completed",
        ProcessResult::Refused(_) => "Refused",
        ProcessResult::Unavailable(_) => "Unavailable",
        ProcessResult::Failed(_) => "Failed",
    }
}

fn validation_class(result: &ValidateAddressOutcome) -> &'static str {
    match result {
        ValidateAddressOutcome::Succeeded(_) => "Completed",
        ValidateAddressOutcome::Refused(
            ValidateAddressRefusal::InvalidAddress(_) | ValidateAddressRefusal::SensitiveInput(_),
        ) => "Refused",
        ValidateAddressOutcome::Failed(error) => match error.code {
            SafeErrorCode::SourceFailed => "Unavailable",
            _ => "Failed",
        },
    }
}

fn store_class(result: &StoreWriteResult) -> &'static str {
    match result {
        StoreWriteResult::Applied(_) => "Applied",
        StoreWriteResult::Conflict(_) => "Conflict",
        StoreWriteResult::NotSubmitted(_) => "NotSubmitted",
        StoreWriteResult::Uncertain(_) => "Uncertain",
    }
}

fn store_outcome(result: StoreWriteResult) -> StoreTaskOutcome {
    let outcome = match result {
        StoreWriteResult::Applied(revision) => CommitBindingOutcome::Committed(revision),
        StoreWriteResult::Conflict(conflict) => CommitBindingOutcome::RevisionConflict(conflict),
        StoreWriteResult::NotSubmitted(error) => CommitBindingOutcome::NotSubmitted(error),
        StoreWriteResult::Uncertain(error) => CommitBindingOutcome::Uncertain(error),
    };
    StoreTaskOutcome::new(outcome)
}

struct ScriptedTasks {
    calls: Vec<(TaskKind, WriteAuthority)>,
    binding_inputs: Vec<String>,
    query_inputs: Vec<String>,
    candidate_debug: Vec<String>,
    read_scopes: Vec<Scope>,
    confirmations: Vec<RebindConfirmation>,
    proposals: Vec<ConditionalWriteProposal>,
    portfolio_requests: Vec<PortfolioReadRequest>,
    klend_requests: Vec<KlendReadRequest>,
    metrics_requests: Vec<MetricsReadRequest>,
    output_reports: Vec<Report>,
    output_modes: Vec<OutputMode>,
    freeze_inputs: Vec<String>,
    freeze_outcomes: VecDeque<FreezeTargetOutcome>,
    query_starts: Vec<String>,
    query_plans: Vec<QueryPlan>,
    query_replies: Vec<QueryReply>,
    intruder_replies: Vec<QueryReply>,
    binding_outcomes: VecDeque<BindingTaskOutcome>,
    unbind_outcomes: VecDeque<UnbindBindingOutcome>,
    view_outcomes: VecDeque<ViewBindingOutcome>,
    query_outcomes: VecDeque<QueryTaskOutcome>,
    validate_results: VecDeque<ValidateAddressOutcome>,
    read_results: VecDeque<ProcessResult<Binding>>,
    confirm_results: VecDeque<ProcessResult<ConfirmationOutcome>>,
    store_results: VecDeque<StoreWriteResult>,
    portfolio_evidence: VecDeque<ExternalEvidence>,
    klend_evidence: VecDeque<ExternalEvidence>,
    metrics_evidence: VecDeque<ExternalEvidence>,
    output_results: VecDeque<ProcessResult<RenderedOutput>>,
    intruders: VecDeque<QueryReply>,
}

impl ScriptedTasks {
    fn new() -> Self {
        Self {
            calls: Vec::new(),
            binding_inputs: Vec::new(),
            query_inputs: Vec::new(),
            candidate_debug: Vec::new(),
            read_scopes: Vec::new(),
            confirmations: Vec::new(),
            proposals: Vec::new(),
            portfolio_requests: Vec::new(),
            klend_requests: Vec::new(),
            metrics_requests: Vec::new(),
            output_reports: Vec::new(),
            output_modes: Vec::new(),
            freeze_inputs: Vec::new(),
            freeze_outcomes: VecDeque::new(),
            query_starts: Vec::new(),
            query_plans: Vec::new(),
            query_replies: Vec::new(),
            intruder_replies: Vec::new(),
            binding_outcomes: VecDeque::new(),
            unbind_outcomes: VecDeque::new(),
            view_outcomes: VecDeque::new(),
            query_outcomes: VecDeque::new(),
            validate_results: VecDeque::new(),
            read_results: VecDeque::new(),
            confirm_results: VecDeque::new(),
            store_results: VecDeque::new(),
            portfolio_evidence: VecDeque::new(),
            klend_evidence: VecDeque::new(),
            metrics_evidence: VecDeque::new(),
            output_results: VecDeque::new(),
            intruders: VecDeque::new(),
        }
    }

    fn kinds(&self) -> Vec<TaskKind> {
        self.calls.iter().map(|(kind, _)| *kind).collect()
    }

    fn store_call_count(&self) -> usize {
        self.calls
            .iter()
            .filter(|(kind, _)| *kind == TaskKind::StoreBinding)
            .count()
    }

    fn record(&mut self, task: TaskDescriptor) {
        self.calls.push((task.kind, task.authority));
    }
}

impl HostTasks for ScriptedTasks {
    fn binding_task(&mut self, input: BindingTaskInput) -> BindingTaskOutcome {
        self.calls
            .push((TaskKind::BindingTask, WriteAuthority::ReadOnly));
        let label = match &input {
            BindingTaskInput::Start(_) => "Start:Bind".to_string(),
            BindingTaskInput::AddressInput(result) => {
                format!("AddressInput:{}", process_class(result))
            }
            BindingTaskInput::Validation(result) => {
                format!("Validation:{}", validation_class(result))
            }
            BindingTaskInput::Read(result) => format!("Read:{}", process_class(result)),
            BindingTaskInput::Confirmation(result) => {
                format!("Confirmation:{}", process_class(result))
            }
            BindingTaskInput::Store(result) => format!("Store:{}", store_class(result)),
            BindingTaskInput::Reread(result) => format!("Reread:{}", process_class(result)),
        };
        self.binding_inputs.push(label);
        self.binding_outcomes
            .pop_front()
            .expect("unexpected binding task call: script an outcome")
    }

    fn view_binding(&mut self, input: ViewBindingInput) -> ViewBindingOutcome {
        self.calls
            .push((TaskKind::BindingTask, WriteAuthority::ReadOnly));
        let label = match &input {
            ViewBindingInput::Start(_) => "Start:View".to_string(),
            ViewBindingInput::Read(result) => format!("Read:{}", process_class(result)),
        };
        self.binding_inputs.push(label);
        self.view_outcomes
            .pop_front()
            .expect("unexpected view binding task call: script an outcome")
    }

    fn unbind_binding(&mut self, input: UnbindBindingInput) -> UnbindBindingOutcome {
        self.calls
            .push((TaskKind::BindingTask, WriteAuthority::ReadOnly));
        let label = match &input {
            UnbindBindingInput::Start(_) => "Start:Unbind".to_string(),
            UnbindBindingInput::Read(result) => format!("Read:{}", process_class(result)),
            UnbindBindingInput::Store(result) => format!("Store:{}", store_class(result)),
            UnbindBindingInput::Reread(result) => format!("Reread:{}", process_class(result)),
        };
        self.binding_inputs.push(label);
        self.unbind_outcomes
            .pop_front()
            .expect("unexpected unbind binding task call: script an outcome")
    }

    fn freeze_target(&mut self, input: FreezeTargetInput) -> FreezeTargetOutcome {
        self.calls
            .push((TaskKind::CreateQueryTarget, WriteAuthority::ReadOnly));
        let label = match &input {
            FreezeTargetInput::Start(start) => format!(
                "{:?}:{}:{}:{}:{}",
                start.scope,
                start.request_id.0,
                start.read_started_at.as_millis(),
                start.page_version.0,
                process_class(&start.binding_result)
            ),
        };
        self.freeze_inputs.push(label);
        self.freeze_outcomes
            .pop_front()
            .expect("unexpected freeze target call: script an outcome")
    }

    fn query_task(&mut self, task: TaskDescriptor, input: QueryTaskInput) -> QueryTaskOutcome {
        assert_eq!(task, QueryTask::descriptor());
        self.record(task);
        let label = match &input {
            QueryTaskInput::Start { start, plan } => {
                self.query_starts.push(format!(
                    "{:?}:{}:{}:{}",
                    start.scope,
                    start.request_id.0,
                    start.read_started_at.as_millis(),
                    start.page_version.0
                ));
                self.query_plans.push(plan.clone());
                "Start"
            }
            QueryTaskInput::Next => "Next",
            QueryTaskInput::AcceptReply(reply) => {
                self.query_replies.push(reply.clone());
                "AcceptReply"
            }
            QueryTaskInput::AcceptReconciled(_) => "AcceptReconciled",
            QueryTaskInput::AcceptSealed(_) => "AcceptSealed",
            QueryTaskInput::Cancel => "Cancel",
            QueryTaskInput::RejectDispatch(_) => "RejectDispatch",
            QueryTaskInput::ObserveIntruder(reply) => {
                self.intruder_replies.push(reply.clone());
                "ObserveIntruder"
            }
        };
        self.query_inputs.push(label.to_string());
        self.query_outcomes
            .pop_front()
            .expect("unexpected query task call: script an outcome")
    }

    fn reconcile_positions(
        &mut self,
        dataset: Dataset,
        field_catalog: &uniclaviger_data::positions::FieldCatalog,
        source_map: &uniclaviger_data::positions::SourceMap,
    ) -> AttributedDataset {
        self.calls
            .push((TaskKind::ReconcilePositions, WriteAuthority::ReadOnly));
        ReconcileTask::attribute_dataset(dataset, field_catalog, source_map)
    }

    fn validate_address(&mut self, input: ValidateAddressInput) -> ValidateAddressOutcome {
        self.calls
            .push((TaskKind::ValidateAddress, WriteAuthority::ReadOnly));
        let ValidateAddressInput::Start(input) = input;
        self.candidate_debug.push(format!("{input:?}"));
        self.validate_results
            .pop_front()
            .unwrap_or(ValidateAddressOutcome::Succeeded(wallet(WALLET_A)))
    }

    fn read_binding(&mut self, input: Scope) -> StoreReadOutcome {
        self.calls
            .push((TaskKind::ReadBinding, WriteAuthority::ReadOnly));
        self.read_scopes.push(input);
        let result = self
            .read_results
            .pop_front()
            .unwrap_or(ProcessResult::Completed(Binding::unbound(
                Revision::INITIAL,
            )));
        let outcome = match result {
            ProcessResult::Completed(binding) => ReadBindingOutcome::Binding(binding),
            ProcessResult::Failed(error) if error.code == SafeErrorCode::SettingInvalidVersion => {
                ReadBindingOutcome::InvalidVersion(error)
            }
            ProcessResult::Failed(error) if error.code == SafeErrorCode::SettingUnreadable => {
                ReadBindingOutcome::Unavailable(error)
            }
            ProcessResult::Failed(error) | ProcessResult::Refused(error) => {
                ReadBindingOutcome::Corrupt(error)
            }
            ProcessResult::Unavailable(error) => ReadBindingOutcome::Unavailable(error),
        };
        StoreReadOutcome::new(outcome)
    }

    fn confirm_rebind(&mut self, input: RebindConfirmation) -> ProcessResult<ConfirmationOutcome> {
        self.calls
            .push((TaskKind::ConfirmRebind, WriteAuthority::ReadOnly));
        self.confirmations.push(input);
        self.confirm_results
            .pop_front()
            .unwrap_or(ProcessResult::Completed(ConfirmationOutcome::Unconfirmed))
    }

    fn store_binding(&mut self, input: ConditionalWriteProposal) -> StoreTaskOutcome {
        self.calls.push((
            TaskKind::StoreBinding,
            WriteAuthority::HostExclusiveSharedWrite,
        ));
        self.proposals.push(input);
        let result = self
            .store_results
            .pop_front()
            .expect("unexpected store task invocation: script a store result");
        store_outcome(result)
    }

    fn collect_portfolio(&mut self, input: PortfolioReadRequest) -> ExternalEvidence {
        self.calls
            .push((TaskKind::CollectPortfolio, WriteAuthority::ReadOnly));
        let target = input.target.clone();
        self.portfolio_requests.push(input);
        self.portfolio_evidence
            .pop_front()
            .unwrap_or_else(|| evidence(&target, SourceOrigin::PortfolioApi))
    }

    fn collect_klend(&mut self, task: TaskDescriptor, input: KlendReadRequest) -> ExternalEvidence {
        assert_eq!(task, CollectKlendTask::descriptor());
        self.record(task);
        let target = input.target.clone();
        self.klend_requests.push(input);
        self.klend_evidence
            .pop_front()
            .unwrap_or_else(|| evidence(&target, SourceOrigin::KlendProgram))
    }

    fn collect_metrics(&mut self, input: MetricsReadRequest) -> ExternalEvidence {
        self.calls
            .push((TaskKind::CollectMetrics, WriteAuthority::ReadOnly));
        let target = input.target.clone();
        self.metrics_requests.push(input);
        self.metrics_evidence
            .pop_front()
            .unwrap_or_else(|| evidence(&target, SourceOrigin::MetricsApi))
    }

    fn project_output(
        &mut self,
        task: TaskDescriptor,
        input: OutputRequest,
    ) -> ProcessResult<RenderedOutput> {
        assert_eq!(task, ProjectOutputTask::descriptor());
        self.record(task);
        self.output_modes.push(input.mode);
        self.output_reports.push(input.report);
        self.output_results.pop_front().unwrap_or_else(|| {
            ProcessResult::Completed(RenderedOutput {
                mode: input.mode,
                content: "scripted-output".to_string(),
            })
        })
    }

    fn take_intruding_replies(&mut self) -> Vec<QueryReply> {
        self.intruders.drain(..).collect()
    }
}

struct ScriptedIo {
    address: VecDeque<ProcessResult<AddressCandidate>>,
    outputs: Vec<RenderedOutput>,
    write_results: VecDeque<ProcessResult<()>>,
    cancel_checks: VecDeque<bool>,
}

impl ScriptedIo {
    fn new() -> Self {
        Self {
            address: VecDeque::new(),
            outputs: Vec::new(),
            write_results: VecDeque::new(),
            cancel_checks: VecDeque::new(),
        }
    }
}

impl HostIo for ScriptedIo {
    fn read_address(&mut self) -> ProcessResult<AddressCandidate> {
        self.address.pop_front().unwrap_or_else(|| {
            ProcessResult::Refused(SafeError::new(
                SafeErrorCode::InvalidInput,
                "no public address was provided",
            ))
        })
    }

    fn write_output(&mut self, rendered: &RenderedOutput) -> ProcessResult<()> {
        self.outputs.push(rendered.clone());
        self.write_results
            .pop_front()
            .unwrap_or(ProcessResult::Completed(()))
    }

    fn cancel_requested(&mut self) -> bool {
        self.cancel_checks.pop_front().unwrap_or(false)
    }
}

struct Harness {
    tasks: ScriptedTasks,
    io: ScriptedIo,
    clock: FixedClock,
    config: HostConfig,
}

impl Harness {
    fn new() -> Self {
        Self {
            tasks: ScriptedTasks::new(),
            io: ScriptedIo::new(),
            clock: FixedClock::new(Timestamp::from_millis(NOW)),
            config: HostConfig::standard(),
        }
    }

    fn run(&mut self, request: HostRequest) -> HostOutcome {
        let mut host = Host::new(
            &mut self.tasks,
            &self.clock,
            &mut self.io,
            self.config.clone(),
        );
        host.run(request)
    }
}

fn assert_single_write_authority(tasks: &ScriptedTasks) {
    let writers: Vec<_> = tasks
        .calls
        .iter()
        .filter(|(_, authority)| *authority == WriteAuthority::HostExclusiveSharedWrite)
        .collect();
    assert!(
        writers
            .iter()
            .all(|(kind, _)| *kind == TaskKind::StoreBinding),
        "only the store task may hold shared write authority: {writers:?}"
    );
    for (kind, authority) in &tasks.calls {
        if *kind == TaskKind::StoreBinding {
            assert_eq!(*authority, WriteAuthority::HostExclusiveSharedWrite);
        } else {
            assert_ne!(*authority, WriteAuthority::HostExclusiveSharedWrite);
        }
    }
    assert_eq!(
        writers.len(),
        tasks.store_call_count(),
        "write authority must match store invocations"
    );
}

fn report_outcome(
    command: CommandKind,
    contract_errors: Vec<SafeError>,
    store_write: Option<StoreWriteResult>,
) -> BindingTaskOutcome {
    BindingTaskOutcome::ReportReady(BindingTaskReport {
        report: sample_report(command),
        contract_errors,
        store_write,
    })
}

fn view_outcome(command: CommandKind, contract_errors: Vec<SafeError>) -> ViewBindingOutcome {
    ViewBindingOutcome::Found(BindingTaskReport {
        report: sample_report(command),
        contract_errors,
        store_write: None,
    })
}

fn unbind_outcome(
    command: CommandKind,
    contract_errors: Vec<SafeError>,
    store_write: Option<StoreWriteResult>,
) -> UnbindBindingOutcome {
    UnbindBindingOutcome::Cleared(BindingTaskReport {
        report: sample_report(command),
        contract_errors,
        store_write,
    })
}

#[test]
fn host_binding_routes_tasks_in_order_passes_values_and_releases_reverse() {
    let mut h = Harness::new();
    h.io.address
        .push_back(ProcessResult::Completed(AddressCandidate::from_input(
            WALLET_A.to_string(),
        )));
    h.tasks
        .validate_results
        .push_back(ValidateAddressOutcome::Succeeded(wallet(WALLET_A)));
    let read_result = ProcessResult::Completed(Binding::bound(Revision(2), wallet(WALLET_B)));
    h.tasks.read_results.push_back(read_result);
    let proposal = ConditionalWriteProposal {
        scope: scope(),
        expected_revision: Revision(INITIAL_REVISION),
        change: BindingChange::Set(wallet(WALLET_A)),
    };
    h.tasks.binding_outcomes.extend([
        BindingTaskOutcome::AddressInputRequired,
        BindingTaskOutcome::AddressValidationRequired(AddressCandidate::from_input(
            WALLET_A.to_string(),
        )),
        BindingTaskOutcome::BindingReadRequired,
        BindingTaskOutcome::StoreRequired(proposal.clone()),
    ]);
    let store_result = StoreWriteResult::Applied(Revision(1));
    h.tasks.store_results.push_back(store_result.clone());
    let contract_error = SafeError::new(SafeErrorCode::ContractViolation, "scripted-error");
    h.tasks.binding_outcomes.push_back(report_outcome(
        CommandKind::Bind,
        vec![contract_error.clone()],
        Some(store_result.clone()),
    ));
    let rendered = RenderedOutput {
        mode: OutputMode::Json,
        content: "scripted-report".to_string(),
    };
    h.tasks
        .output_results
        .push_back(ProcessResult::Completed(rendered.clone()));

    let outcome = h.run(request(HostCommand::Bind, OutputMode::Json));

    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(
        h.tasks.kinds(),
        vec![
            TaskKind::BindingTask,
            TaskKind::BindingTask,
            TaskKind::ValidateAddress,
            TaskKind::BindingTask,
            TaskKind::ReadBinding,
            TaskKind::BindingTask,
            TaskKind::StoreBinding,
            TaskKind::BindingTask,
            TaskKind::ProjectOutput,
        ]
    );
    assert_eq!(outcome.task_order, h.tasks.kinds());
    assert_eq!(
        h.tasks.binding_inputs,
        vec![
            "Start:Bind",
            "AddressInput:Completed",
            "Validation:Completed",
            "Read:Completed",
            "Store:Applied",
        ]
    );
    assert_eq!(
        h.tasks.candidate_debug,
        vec!["AddressCandidate(<redacted>)"]
    );
    assert_eq!(h.tasks.read_scopes, vec![scope()]);
    assert_eq!(h.tasks.proposals, vec![proposal]);
    assert_eq!(
        h.tasks.output_reports,
        vec![sample_report(CommandKind::Bind)]
    );
    assert_eq!(h.tasks.output_modes, vec![OutputMode::Json]);
    assert_eq!(h.io.outputs, vec![rendered]);
    assert_eq!(outcome.report, Some(sample_report(CommandKind::Bind)));
    assert_eq!(outcome.store_write, Some(store_result));
    assert_eq!(outcome.contract_errors, vec![contract_error]);
    assert!(outcome.output_written);
    assert_single_write_authority(&h.tasks);
    assert_eq!(
        outcome.acquired_resources,
        vec!["binding-task", "setting-write", "output-task"]
    );
    assert_eq!(
        outcome.released_resources,
        vec!["setting-write", "output-task", "binding-task"]
    );
}

#[test]
fn host_view_and_unbind_routes_skip_input_and_store_when_scripted() {
    // View scripted directly to report ready after one read task.
    let mut view = Harness::new();
    let read_result = ProcessResult::Completed(Binding::bound(Revision(1), wallet(WALLET_A)));
    view.tasks.read_results.push_back(read_result);
    view.tasks.view_outcomes.extend([
        ViewBindingOutcome::ReadRequired,
        view_outcome(CommandKind::ViewBinding, Vec::new()),
    ]);
    let outcome = view.run(request(HostCommand::View, OutputMode::Text));
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(
        view.tasks.kinds(),
        vec![
            TaskKind::BindingTask,
            TaskKind::ReadBinding,
            TaskKind::BindingTask,
            TaskKind::ProjectOutput,
        ]
    );
    assert_eq!(
        view.tasks.binding_inputs,
        vec!["Start:View", "Read:Completed"]
    );
    assert_eq!(view.tasks.read_scopes, vec![scope()]);
    assert_eq!(view.tasks.candidate_debug, Vec::<String>::new());
    assert_eq!(view.tasks.store_call_count(), 0);
    assert_eq!(view.tasks.output_modes, vec![OutputMode::Text]);
    assert_single_write_authority(&view.tasks);

    // Unbind scripted to store then report; checks value passing and release.
    let mut unbind = Harness::new();
    unbind
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    let clear = ConditionalWriteProposal {
        scope: scope(),
        expected_revision: Revision(1),
        change: BindingChange::Clear,
    };
    unbind.tasks.unbind_outcomes.extend([
        UnbindBindingOutcome::ReadRequired,
        UnbindBindingOutcome::StoreRequired(clear.clone()),
    ]);
    unbind
        .tasks
        .store_results
        .push_back(StoreWriteResult::Applied(Revision(2)));
    unbind
        .tasks
        .unbind_outcomes
        .push_back(unbind_outcome(CommandKind::Unbind, Vec::new(), None));
    let outcome = unbind.run(request(HostCommand::Unbind, OutputMode::Json));
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(unbind.tasks.proposals, vec![clear.clone()]);
    assert_eq!(
        unbind.tasks.kinds(),
        vec![
            TaskKind::BindingTask,
            TaskKind::ReadBinding,
            TaskKind::BindingTask,
            TaskKind::StoreBinding,
            TaskKind::BindingTask,
            TaskKind::ProjectOutput,
        ]
    );
    assert_eq!(
        unbind.tasks.binding_inputs,
        vec!["Start:Unbind", "Read:Completed", "Store:Applied"]
    );
    assert_eq!(
        outcome.released_resources,
        vec!["setting-write", "output-task", "binding-task"]
    );
    assert_single_write_authority(&unbind.tasks);

    // Unbind conflict asks one owner-permitted reread and still releases the
    // write and output resources in reverse order without a second decision.
    let mut rereread = Harness::new();
    rereread
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    rereread
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(2),
            wallet(WALLET_B),
        )));
    rereread.tasks.unbind_outcomes.extend([
        UnbindBindingOutcome::ReadRequired,
        UnbindBindingOutcome::StoreRequired(clear.clone()),
        UnbindBindingOutcome::RereadRequired,
    ]);
    let conflict = StoreWriteResult::Conflict(WriteConflict {
        expected: Revision(1),
        actual: Revision(2),
    });
    rereread.tasks.store_results.push_back(conflict.clone());
    rereread
        .tasks
        .unbind_outcomes
        .push_back(UnbindBindingOutcome::Conflict(BindingTaskReport {
            report: sample_report(CommandKind::Unbind),
            contract_errors: Vec::new(),
            store_write: Some(conflict),
        }));
    let outcome = rereread.run(request(HostCommand::Unbind, OutputMode::Json));
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(rereread.tasks.proposals, vec![clear]);
    assert_eq!(
        rereread.tasks.kinds(),
        vec![
            TaskKind::BindingTask,
            TaskKind::ReadBinding,
            TaskKind::BindingTask,
            TaskKind::StoreBinding,
            TaskKind::BindingTask,
            TaskKind::ReadBinding,
            TaskKind::BindingTask,
            TaskKind::ProjectOutput,
        ]
    );
    assert_eq!(
        rereread.tasks.binding_inputs,
        vec![
            "Start:Unbind",
            "Read:Completed",
            "Store:Conflict",
            "Reread:Completed"
        ]
    );
    assert_eq!(rereread.tasks.read_scopes, vec![scope(), scope()]);
    assert_eq!(
        outcome.released_resources,
        vec!["setting-write", "output-task", "binding-task"]
    );
    assert_single_write_authority(&rereread.tasks);
}

#[test]
fn host_binding_handles_failure_undecidable_delayed_and_out_of_order_outcomes() {
    // Address input refusal: component machine still decides the report; the
    // Host just passes the result class and runs output.
    let mut refused = Harness::new();
    refused
        .io
        .address
        .push_back(ProcessResult::Refused(SafeError::new(
            SafeErrorCode::InvalidInput,
            "no public address was provided",
        )));
    refused.tasks.binding_outcomes.extend([
        BindingTaskOutcome::AddressInputRequired,
        report_outcome(CommandKind::Bind, Vec::new(), None),
    ]);
    let outcome = refused.run(request(HostCommand::Bind, OutputMode::Json));
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(
        refused.tasks.binding_inputs,
        vec!["Start:Bind", "AddressInput:Refused"]
    );
    assert_eq!(
        refused.tasks.kinds(),
        vec![
            TaskKind::BindingTask,
            TaskKind::BindingTask,
            TaskKind::ProjectOutput
        ]
    );
    assert_eq!(
        outcome.released_resources,
        vec!["output-task", "binding-task"]
    );

    // Out-of-order validation directly from Start, with an undecidable
    // (Unavailable) validation answer. No address read or read-binding task is
    // dispatched by the Host without the component asking for it.
    let mut direct_validate = Harness::new();
    direct_validate.tasks.binding_outcomes.extend([
        BindingTaskOutcome::AddressValidationRequired(AddressCandidate::from_input(
            WALLET_A.to_string(),
        )),
        report_outcome(CommandKind::Bind, Vec::new(), None),
    ]);
    direct_validate
        .tasks
        .validate_results
        .push_back(ValidateAddressOutcome::Failed(SafeError::new(
            SafeErrorCode::SourceFailed,
            "undecidable",
        )));
    let outcome = direct_validate.run(request(HostCommand::Bind, OutputMode::Text));
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(
        direct_validate.tasks.kinds(),
        vec![
            TaskKind::BindingTask,
            TaskKind::ValidateAddress,
            TaskKind::BindingTask,
            TaskKind::ProjectOutput,
        ]
    );
    assert_eq!(
        direct_validate.tasks.binding_inputs,
        vec!["Start:Bind", "Validation:Unavailable"]
    );
    assert_eq!(
        direct_validate.tasks.candidate_debug,
        vec!["AddressCandidate(<redacted>)"]
    );
    assert_eq!(direct_validate.tasks.read_scopes, Vec::new());

    // Out-of-order confirmation directly from Start with a failed input task.
    let mut direct_confirm = Harness::new();
    let confirmation = RebindConfirmation {
        scope: scope(),
        current: wallet(WALLET_A),
        proposed: wallet(WALLET_B),
    };
    direct_confirm.tasks.binding_outcomes.extend([
        BindingTaskOutcome::ConfirmationRequired(confirmation.clone()),
        report_outcome(CommandKind::Rebind, Vec::new(), None),
    ]);
    direct_confirm
        .tasks
        .confirm_results
        .push_back(ProcessResult::Failed(SafeError::new(
            SafeErrorCode::InvalidInput,
            "terminal confirmation failed",
        )));
    let outcome = direct_confirm.run(request(HostCommand::Bind, OutputMode::Json));
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(direct_confirm.tasks.confirmations, vec![confirmation]);
    assert_eq!(
        direct_confirm.tasks.kinds(),
        vec![
            TaskKind::BindingTask,
            TaskKind::ConfirmRebind,
            TaskKind::BindingTask,
            TaskKind::ProjectOutput,
        ]
    );
    assert_eq!(
        direct_confirm.tasks.binding_inputs,
        vec!["Start:Bind", "Confirmation:Failed"]
    );
    assert_eq!(direct_confirm.tasks.validate_results.len(), 0);
    assert_eq!(direct_confirm.tasks.read_scopes, Vec::new());

    // Out-of-order store directly from Start, conflict triggers a reread, and
    // a delayed report still releases the write and output resources in reverse.
    let mut delayed = Harness::new();
    let proposal = ConditionalWriteProposal {
        scope: scope(),
        expected_revision: Revision(1),
        change: BindingChange::Set(wallet(WALLET_B)),
    };
    let conflict = StoreWriteResult::Conflict(WriteConflict {
        expected: Revision(1),
        actual: Revision(2),
    });
    delayed.tasks.binding_outcomes.extend([
        BindingTaskOutcome::StoreRequired(proposal.clone()),
        BindingTaskOutcome::BindingRereadRequired,
        report_outcome(CommandKind::Rebind, Vec::new(), Some(conflict.clone())),
    ]);
    delayed.tasks.store_results.push_back(conflict);
    delayed
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(2),
            wallet(WALLET_C),
        )));
    let outcome = delayed.run(request(HostCommand::Bind, OutputMode::Json));
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(delayed.tasks.proposals, vec![proposal]);
    assert_eq!(delayed.tasks.read_scopes, vec![scope()]);
    assert_eq!(
        delayed.tasks.binding_inputs,
        vec!["Start:Bind", "Store:Conflict", "Reread:Completed"]
    );
    assert_eq!(
        delayed.tasks.kinds(),
        vec![
            TaskKind::BindingTask,
            TaskKind::StoreBinding,
            TaskKind::BindingTask,
            TaskKind::ReadBinding,
            TaskKind::BindingTask,
            TaskKind::ProjectOutput,
        ]
    );
    assert_eq!(
        outcome.store_write,
        Some(StoreWriteResult::Conflict(WriteConflict {
            expected: Revision(1),
            actual: Revision(2),
        }))
    );
    assert_eq!(
        outcome.released_resources,
        vec!["setting-write", "output-task", "binding-task"]
    );
    assert_single_write_authority(&delayed.tasks);
}

#[test]
fn host_output_failure_paths_release_resources_in_reverse_order() {
    // Projection task failure releases output-task and binding-task, records
    // the safe task error and does not write output.
    let mut projection_fail = Harness::new();
    projection_fail
        .tasks
        .binding_outcomes
        .push_back(report_outcome(CommandKind::Bind, Vec::new(), None));
    let projection_error = SafeError::new(SafeErrorCode::OutputFailed, "projection failed");
    projection_fail
        .tasks
        .output_results
        .push_back(ProcessResult::Failed(projection_error.clone()));
    let outcome = projection_fail.run(request(HostCommand::Bind, OutputMode::Json));
    assert_eq!(outcome.status, HostStatus::OutputFailed);
    assert_eq!(outcome.contract_errors, vec![projection_error]);
    assert!(!outcome.output_written);
    assert!(outcome.rendered.is_none());
    assert!(projection_fail.io.outputs.is_empty());
    assert_eq!(
        outcome.acquired_resources,
        vec!["binding-task", "output-task"]
    );
    assert_eq!(
        outcome.released_resources,
        vec!["output-task", "binding-task"]
    );
    assert_eq!(
        projection_fail.tasks.kinds(),
        vec![TaskKind::BindingTask, TaskKind::ProjectOutput]
    );

    // Output write failure releases in reverse without retrying projection.
    let mut write_fail = Harness::new();
    write_fail.tasks.binding_outcomes.push_back(report_outcome(
        CommandKind::Bind,
        Vec::new(),
        None,
    ));
    let rendered = RenderedOutput {
        mode: OutputMode::Text,
        content: "scripted".to_string(),
    };
    write_fail
        .tasks
        .output_results
        .push_back(ProcessResult::Completed(rendered.clone()));
    let write_error = SafeError::new(SafeErrorCode::OutputFailed, "write failed");
    write_fail
        .io
        .write_results
        .push_back(ProcessResult::Failed(write_error.clone()));
    let outcome = write_fail.run(request(HostCommand::Bind, OutputMode::Text));
    assert_eq!(outcome.status, HostStatus::OutputFailed);
    assert_eq!(outcome.rendered, Some(rendered));
    assert!(!outcome.output_written);
    assert_eq!(outcome.contract_errors, vec![write_error]);
    assert_eq!(
        outcome.released_resources,
        vec!["output-task", "binding-task"]
    );
    assert_eq!(
        write_fail.tasks.kinds(),
        vec![TaskKind::BindingTask, TaskKind::ProjectOutput]
    );
}

#[test]
fn host_query_scripted_machine_drives_collect_tasks_and_keeps_order() {
    let mut h = Harness::new();
    let binding_result = ProcessResult::Completed(Binding::bound(Revision(3), wallet(WALLET_B)));
    h.tasks.read_results.push_back(binding_result.clone());
    let frozen = target();
    h.tasks
        .freeze_outcomes
        .push_back(FreezeTargetOutcome::Target(frozen.clone()));
    let portfolio_request = PortfolioReadRequest {
        target: frozen.clone(),
        sections: vec![PortfolioSection::Lending, PortfolioSection::Earn],
    };
    let section_requirement = SectionRequirement {
        target: frozen.clone(),
        sections: vec![SectionKind::Lending, SectionKind::Earn],
    };
    let klend_request = KlendReadRequest {
        target: frozen.clone(),
        program_id: AccountId::new(KLEND_PROGRAM_ID),
    };
    let account_evidence_requirement = AccountEvidenceRequirement {
        target: frozen.clone(),
        program_id: AccountId::new(KLEND_PROGRAM_ID),
    };
    let field_key = PositionKey::obligation(
        Network::MainnetBeta,
        wallet(WALLET_B),
        EquityKind::Lending,
        "market-wiring",
        "obligation-wiring",
    );
    let field_requirement = FieldSupplementRequirement {
        target: frozen.clone(),
        key: field_key.clone(),
        groups: vec![FieldSupplementGroup {
            fields: vec![FieldId::new("borrowing.deposit_usd")],
            pricing: PricingBasis {
                currency: Currency::Usd,
                period: ObservationPeriod::AllTime,
            },
        }],
    };
    let expected_metrics_request = MetricsReadRequest {
        target: frozen.clone(),
        requests: vec![FieldRequest {
            target: frozen.clone(),
            key: field_key.clone(),
            fields: vec![FieldId::new("borrowing.deposit_usd")],
            pricing: PricingBasis {
                currency: Currency::Usd,
                period: ObservationPeriod::AllTime,
            },
        }],
    };
    let portfolio_evidence = evidence(&frozen, SourceOrigin::PortfolioApi);
    let klend_evidence = evidence(&frozen, SourceOrigin::KlendProgram);
    let metrics_evidence = evidence(&frozen, SourceOrigin::MetricsApi);
    h.tasks
        .portfolio_evidence
        .push_back(portfolio_evidence.clone());
    h.tasks.klend_evidence.push_back(klend_evidence.clone());
    h.tasks.metrics_evidence.push_back(metrics_evidence.clone());
    let reconcile_dataset = Dataset {
        target: frozen.clone(),
        observations: Vec::new(),
        conflicts: Vec::new(),
        sections: Vec::new(),
        accounts: Vec::new(),
        issues: Vec::new(),
        slot_range: None,
        observed_at: Timestamp::from_millis(NOW),
    };
    h.tasks.query_outcomes.extend([
        QueryTaskOutcome::Started,
        QueryTaskOutcome::DispatchRequired(QueryDispatch::Sections(section_requirement.clone())),
        QueryTaskOutcome::ReplyAccepted,
        QueryTaskOutcome::DispatchRequired(QueryDispatch::AccountEvidence(
            account_evidence_requirement.clone(),
        )),
        QueryTaskOutcome::ReplyAccepted,
        QueryTaskOutcome::DispatchRequired(QueryDispatch::Reconcile(reconcile_dataset.clone())),
        QueryTaskOutcome::ReplyAccepted,
        QueryTaskOutcome::DispatchRequired(QueryDispatch::Fields(field_requirement)),
        QueryTaskOutcome::ReplyAccepted,
        QueryTaskOutcome::DispatchRequired(QueryDispatch::Reconcile(reconcile_dataset)),
        QueryTaskOutcome::ReplyAccepted,
    ]);
    let contract_error = SafeError::new(SafeErrorCode::ContractViolation, "query-scripted");
    let report_errors = vec![contract_error.clone()];
    let query_report = sample_report(CommandKind::Query);
    h.tasks
        .query_outcomes
        .push_back(QueryTaskOutcome::ReportReady(QueryTaskReport {
            report: query_report.clone(),
            contract_errors: report_errors.clone(),
        }));

    let outcome = h.run(request(HostCommand::Query, OutputMode::Json));

    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(
        h.tasks.kinds(),
        vec![
            TaskKind::ReadBinding,
            TaskKind::CreateQueryTarget,
            TaskKind::QueryTask,
            TaskKind::QueryTask,
            TaskKind::CollectPortfolio,
            TaskKind::QueryTask,
            TaskKind::QueryTask,
            TaskKind::CollectKlend,
            TaskKind::QueryTask,
            TaskKind::QueryTask,
            TaskKind::ReconcilePositions,
            TaskKind::QueryTask,
            TaskKind::QueryTask,
            TaskKind::CollectMetrics,
            TaskKind::QueryTask,
            TaskKind::QueryTask,
            TaskKind::ReconcilePositions,
            TaskKind::QueryTask,
            TaskKind::QueryTask,
            TaskKind::ProjectOutput,
        ]
    );
    assert_eq!(outcome.task_order, h.tasks.kinds());
    assert_eq!(
        h.tasks.query_inputs,
        vec![
            "Start",
            "Next",
            "AcceptReply",
            "Next",
            "AcceptReply",
            "Next",
            "AcceptReconciled",
            "Next",
            "AcceptReply",
            "Next",
            "AcceptReconciled",
            "Next"
        ]
    );
    assert_eq!(h.tasks.read_scopes, vec![scope()]);
    assert_eq!(
        h.tasks.freeze_inputs,
        vec![format!(
            "{:?}:req-wiring:{NOW}:{}:Completed",
            scope(),
            PAGE_VERSION
        )]
    );
    assert_eq!(h.tasks.query_starts.len(), 1);
    assert_eq!(
        h.tasks.query_starts,
        vec![format!("{:?}:req-wiring:{NOW}:{}", scope(), PAGE_VERSION)]
    );
    assert_eq!(
        h.tasks.query_plans,
        vec![QueryPlan::all_sections(AccountId::new(KLEND_PROGRAM_ID))]
    );
    assert_eq!(h.tasks.portfolio_requests, vec![portfolio_request]);
    assert_eq!(h.tasks.klend_requests, vec![klend_request]);
    assert_eq!(h.tasks.metrics_requests, vec![expected_metrics_request]);
    assert_eq!(
        h.tasks.query_replies,
        vec![
            QueryReply {
                kind: ReplyKind::Sections,
                evidence: portfolio_evidence,
                subject_key: None,
            },
            QueryReply {
                kind: ReplyKind::Accounts,
                evidence: klend_evidence,
                subject_key: None,
            },
            QueryReply {
                kind: ReplyKind::Fields,
                evidence: metrics_evidence,
                subject_key: Some(field_key),
            },
        ]
    );
    assert_eq!(h.tasks.output_reports, vec![query_report.clone()]);
    assert_eq!(outcome.report, Some(query_report));
    assert_eq!(outcome.contract_errors, report_errors);
    assert_eq!(
        outcome.acquired_resources,
        vec![
            "query-task",
            "external:collect_portfolio",
            "external:collect_klend",
            "external:collect_metrics",
            "output-task",
        ]
    );
    assert_eq!(
        outcome.released_resources,
        vec![
            "external:collect_portfolio",
            "external:collect_klend",
            "external:collect_metrics",
            "output-task",
            "query-task",
        ]
    );
    assert_single_write_authority(&h.tasks);
}

#[test]
fn host_query_handles_error_reports_cancel_intruders_and_direct_dispatch() {
    // Error report ready immediately from the component: no collect task runs,
    // but the report is still projected/written and resources released.
    let mut report_only = Harness::new();
    let setting_error = SafeError::new(SafeErrorCode::SettingUnreadable, "unreadable");
    report_only
        .tasks
        .read_results
        .push_back(ProcessResult::Failed(setting_error.clone()));
    report_only
        .tasks
        .freeze_outcomes
        .push_back(FreezeTargetOutcome::SettingError(setting_error));
    report_only
        .tasks
        .query_outcomes
        .push_back(QueryTaskOutcome::ReportReady(QueryTaskReport {
            report: sample_report(CommandKind::Query),
            contract_errors: Vec::new(),
        }));
    let outcome = report_only.run(request(HostCommand::Query, OutputMode::Text));
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(
        report_only.tasks.kinds(),
        vec![
            TaskKind::ReadBinding,
            TaskKind::CreateQueryTarget,
            TaskKind::QueryTask,
            TaskKind::ProjectOutput,
        ]
    );
    assert_eq!(report_only.tasks.query_inputs, vec!["Start"]);
    assert_eq!(
        outcome.released_resources,
        vec!["output-task", "query-task"]
    );

    // Cancellation between task steps terminates without output and releases
    // the query-task resource once.
    let mut cancelled = Harness::new();
    cancelled
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    cancelled
        .tasks
        .freeze_outcomes
        .push_back(FreezeTargetOutcome::Target(target()));
    let cancel_error = SafeError::new(SafeErrorCode::ContractViolation, "session-error");
    cancelled.tasks.query_outcomes.extend([
        QueryTaskOutcome::Started,
        QueryTaskOutcome::Cancelled {
            contract_errors: vec![cancel_error.clone()],
        },
    ]);
    cancelled.io.cancel_checks.push_back(true);
    let outcome = cancelled.run(request(HostCommand::Query, OutputMode::Json));
    assert_eq!(outcome.status, HostStatus::Cancelled);
    assert!(outcome.report.is_none());
    assert!(outcome.rendered.is_none());
    assert!(!outcome.output_written);
    assert_eq!(outcome.contract_errors, vec![cancel_error]);
    assert_eq!(
        cancelled.tasks.kinds(),
        vec![
            TaskKind::ReadBinding,
            TaskKind::CreateQueryTarget,
            TaskKind::QueryTask,
            TaskKind::QueryTask,
        ]
    );
    assert_eq!(cancelled.tasks.query_inputs, vec!["Start", "Cancel"]);
    assert_eq!(outcome.acquired_resources, vec!["query-task"]);
    assert_eq!(outcome.released_resources, vec!["query-task"]);
    assert!(cancelled.io.outputs.is_empty());

    // Out-of-order dispatch directly from Start plus a delayed intruder result:
    // the intruder is handed to the query task machine and its safe error is
    // recorded while the query still completes.
    let mut intruder = Harness::new();
    intruder
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    let frozen = target();
    intruder
        .tasks
        .freeze_outcomes
        .push_back(FreezeTargetOutcome::Target(frozen.clone()));
    let portfolio_request = PortfolioReadRequest {
        target: frozen.clone(),
        sections: vec![PortfolioSection::Lending],
    };
    let section_requirement = SectionRequirement {
        target: frozen.clone(),
        sections: vec![SectionKind::Lending],
    };
    let intruder_reply = QueryReply::other(evidence(&frozen, SourceOrigin::PortfolioApi));
    intruder.tasks.intruders.push_back(intruder_reply.clone());
    let intruder_error = SafeError::new(
        SafeErrorCode::ContractViolation,
        "external result type is not a dispatched query task and was ignored",
    );
    intruder.tasks.query_outcomes.extend([
        QueryTaskOutcome::DispatchRequired(QueryDispatch::Sections(section_requirement.clone())),
        QueryTaskOutcome::ReplyAccepted,
        QueryTaskOutcome::IntruderIgnored(intruder_error.clone()),
        QueryTaskOutcome::ReportReady(QueryTaskReport {
            report: sample_report(CommandKind::Query),
            contract_errors: Vec::new(),
        }),
    ]);
    let outcome = intruder.run(request(HostCommand::Query, OutputMode::Json));
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(
        intruder.tasks.query_inputs,
        vec!["Start", "AcceptReply", "ObserveIntruder", "Next"]
    );
    assert_eq!(intruder.tasks.portfolio_requests, vec![portfolio_request]);
    assert_eq!(intruder.tasks.intruder_replies, vec![intruder_reply]);
    assert_eq!(outcome.contract_errors, vec![intruder_error]);

    // The Host feeds only typed query inputs and consumes only typed outcome
    // classes; reply correlation, stale/duplicate handling, supplement
    // closeout, sealing and cancellation stay in the query component owner.
    let host_mod = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/host/mod.rs"),
    )
    .unwrap();
    assert!(!host_mod.contains("query_task_intruder"));
    assert!(!host_mod.contains("call_query_intruder"));
    assert!(host_mod.contains("QueryTaskInput::ObserveIntruder("));
    assert!(host_mod.contains("QueryTaskInput::AcceptReply("));
    assert!(host_mod.contains("QueryTaskInput::Cancel"));
    for forbidden in [
        "seal_dataset",
        "assess_dataset",
        "required_fields",
        "FieldSupplementGroup",
        "MissingReason",
        "QuerySession",
        "QueryTerminal",
        "ReplyDisposition",
    ] {
        assert!(
            !host_mod.contains(forbidden),
            "Host holds query owner decision token {forbidden}"
        );
    }
}

fn assert_closed_flow(
    spec: &MachineSpec,
    walk: support::WalkReport,
    states: impl IntoIterator<Item = String>,
    declared: impl IntoIterator<Item = (String, String, String)>,
) {
    assert_eq!(validate_machine(spec), Ok(()));
    let expected_states: std::collections::BTreeSet<String> = states.into_iter().collect();
    assert_eq!(walk.reachable_states, expected_states);
    let expected_edges: std::collections::BTreeSet<(String, String, String)> =
        declared.into_iter().collect();
    assert_eq!(walk.reachable_edges, expected_edges);
    for (state, _) in &walk.ignored_cells {
        assert!(
            spec.terminal.contains(&state.as_str()),
            "non-terminal state {state} ignored an event in {}",
            spec.name
        );
    }
    assert!(walk.paths > 0);
}

macro_rules! walk_flow {
    ($flow:ident, $depth:expr) => {{
        let spec: &MachineSpec = &$flow::SPEC;
        let find_state = |name: &str| {
            $flow::State::ALL
                .iter()
                .copied()
                .find(|state| state.name() == name)
                .unwrap_or_else(|| panic!("unknown state {name}"))
        };
        let find_event = |name: &str| {
            $flow::Event::ALL
                .iter()
                .copied()
                .find(|event| event.name() == name)
                .unwrap_or_else(|| panic!("unknown event {name}"))
        };
        let declared: Vec<($flow::State, $flow::Event, $flow::State)> = spec
            .transitions
            .iter()
            .map(|transition| {
                (
                    find_state(transition.from),
                    find_event(transition.event),
                    find_state(transition.target),
                )
            })
            .collect();
        let edges: Vec<(String, String, String)> = declared
            .iter()
            .map(|(from, event, to)| {
                (
                    from.name().to_string(),
                    event.name().to_string(),
                    to.name().to_string(),
                )
            })
            .collect();
        let walk = support::walk_machine(
            find_state(spec.initial),
            $flow::State::ALL,
            spec.terminal,
            $flow::Event::ALL,
            &declared,
            |state| state.name(),
            |event| event.name(),
            |state, event| state.step(event),
            $depth,
        );
        (spec, walk, edges)
    }};
}

#[test]
fn host_declared_machines_are_bounded_exhaustively_closed() {
    // Command routing.
    {
        let (spec, walk, edges) = walk_flow!(host_command_flow, 1);
        assert_closed_flow(
            spec,
            walk,
            host_command_flow::State::ALL
                .iter()
                .map(|s| s.name().to_string()),
            edges,
        );
    }
    // Query task advancement: freeze target, dispatch, replies, seal, report
    // and cancel are closed.
    {
        let (spec, walk, edges) = walk_flow!(host_query_flow, 2);
        assert_closed_flow(
            spec,
            walk,
            host_query_flow::State::ALL
                .iter()
                .map(|s| s.name().to_string()),
            edges,
        );
    }
    // Output task and termination/failure.
    {
        let (spec, walk, edges) = walk_flow!(host_output_flow, 2);
        assert_closed_flow(
            spec,
            walk,
            host_output_flow::State::ALL
                .iter()
                .map(|s| s.name().to_string()),
            edges,
        );
    }
    // Lifecycle acquisition/release/failure drain.
    {
        let (spec, walk, edges) = walk_flow!(host_lifecycle_flow, 3);
        assert_closed_flow(
            spec,
            walk,
            host_lifecycle_flow::State::ALL
                .iter()
                .map(|s| s.name().to_string()),
            edges,
        );
    }

    // Every host machine avoids scheduling/time/retry/backoff states and events.
    let forbidden = [
        "wait",
        "waiting",
        "retry",
        "retrying",
        "backoff",
        "sleep",
        "timeout",
        "timed",
        "poll",
        "delay",
        "delayed",
        "deadline",
        "schedule",
        "scheduled",
        "interval",
    ];
    for spec in [
        &host_command_flow::SPEC,
        &host_query_flow::SPEC,
        &host_output_flow::SPEC,
        &host_lifecycle_flow::SPEC,
    ] {
        for name in spec
            .states
            .iter()
            .chain(spec.events.iter())
            .chain(std::iter::once(&spec.name))
        {
            let lower = name.to_ascii_lowercase();
            for token in forbidden {
                assert!(
                    !lower.contains(token),
                    "host machine {} declares scheduling/time name {name}",
                    spec.name
                );
            }
        }
    }
}

#[test]
fn host_lifecycle_releases_in_reverse_on_start_failure_interrupt_and_shutdown_failure() {
    let mut failed_start = HostLifecycle::new();
    failed_start.acquire("first");
    failed_start.acquire("second");
    failed_start.acquire("third");
    assert_eq!(failed_start.acquired(), ["first", "second", "third"]);
    assert!(failed_start.fail_start());
    assert_eq!(failed_start.released(), ["third", "second", "first"]);
    assert_eq!(failed_start.active_len(), 0);
    assert!(!failed_start.failed());
    assert_eq!(failed_start.state().name(), "Released");

    let mut interrupted = HostLifecycle::new();
    interrupted.acquire("first");
    interrupted.acquire("second");
    assert!(interrupted.interrupt());
    assert_eq!(interrupted.released(), ["second", "first"]);
    assert_eq!(interrupted.active_len(), 0);
    assert_eq!(interrupted.state().name(), "Released");

    let mut shutdown_failure = HostLifecycle::new();
    shutdown_failure.acquire("first");
    shutdown_failure.acquire("second");
    shutdown_failure.acquire("third");
    assert!(!shutdown_failure.shutdown_with_failure(Some(1)));
    assert_eq!(shutdown_failure.released(), ["third", "second", "first"]);
    assert_eq!(shutdown_failure.active_len(), 0);
    assert!(shutdown_failure.failed());
    assert_eq!(shutdown_failure.state().name(), "Failed");

    let mut normal = HostLifecycle::new();
    normal.acquire("first");
    normal.acquire("second");
    assert!(normal.shutdown());
    assert_eq!(normal.released(), ["second", "first"]);
    assert_eq!(normal.state().name(), "Released");

    let mut nothing = HostLifecycle::new();
    assert!(nothing.shutdown());
    assert_eq!(nothing.state().name(), "Released");
    assert!(nothing.released().is_empty());
}

const INITIAL_REVISION: u64 = 0;

struct CountingClock {
    timestamp: Timestamp,
    reads: Cell<usize>,
}

impl CountingClock {
    fn new(timestamp: Timestamp) -> Self {
        Self {
            timestamp,
            reads: Cell::new(0),
        }
    }

    fn reads(&self) -> usize {
        self.reads.get()
    }
}

impl HostClock for CountingClock {
    fn now(&self) -> Timestamp {
        self.reads.set(self.reads.get() + 1);
        self.timestamp
    }
}

#[test]
fn host_run_reads_runtime_now_once_per_logical_event() {
    let clock = CountingClock::new(Timestamp::from_millis(NOW));
    let mut tasks = ScriptedTasks::new();
    tasks.view_outcomes.extend([
        ViewBindingOutcome::ReadRequired,
        view_outcome(CommandKind::ViewBinding, Vec::new()),
    ]);
    let mut io = ScriptedIo::new();
    let outcome = {
        let mut host = Host::new(&mut tasks, &clock, &mut io, HostConfig::standard());
        host.run(request(HostCommand::View, OutputMode::Json))
    };
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(clock.reads(), 1);
}

#[test]
fn cli_runtime_now_has_a_single_read_entry() {
    fn collect(dir: &std::path::Path, out: &mut Vec<(std::path::PathBuf, String)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                out.push((path, text));
            }
        }
    }
    let source_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect(&source_root, &mut files);
    let mut clock_reads = Vec::new();
    for (path, text) in files {
        if text.contains(".clock.now()") {
            clock_reads.push(
                path.strip_prefix(&source_root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
    clock_reads.sort();
    assert_eq!(clock_reads, vec!["host/mod.rs"]);
}

#[test]
fn runtime_now_request_id_preserves_req_millis_format_and_reads_once() {
    let clock = CountingClock::new(Timestamp::from_millis(NOW));
    let request_id = RuntimeNow::new(&clock).request_id();
    assert_eq!(request_id, RequestId(format!("req-{NOW}")));
    assert_eq!(clock.reads(), 1);
}

#[test]
fn cli_runtime_request_id_has_a_single_construction_entry() {
    fn collect(dir: &std::path::Path, out: &mut Vec<(std::path::PathBuf, String)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                out.push((path, text));
            }
        }
    }
    let source_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect(&source_root, &mut files);
    let mut constructors = Vec::new();
    let mut runtime_source = String::new();
    for (path, text) in files {
        let relative = path
            .strip_prefix(&source_root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if relative == "host/mod.rs" {
            runtime_source = text.clone();
        }
        let count = text.matches("RequestId(format!").count();
        if count > 0 {
            constructors.push((relative, count));
        }
        assert!(
            !text.contains("RequestId::new("),
            "request ids must be built by the runtime entry only"
        );
    }
    constructors.sort();
    assert_eq!(constructors, vec![("host/mod.rs".to_string(), 5)]);
    for format in [
        "\"req-{}\"",
        "\"req-bridge-{}-{}\"",
        "\"bridge-{}-{}\"",
        "\"bridge-{}-{}-0\"",
        "\"bridge-{}-{}-event\"",
    ] {
        assert!(
            runtime_source.contains(format),
            "missing frozen request id format {format}"
        );
    }
}

#[test]
fn host_query_resolves_wallet_through_the_closed_resolve_machine() {
    let spec = &host_query_flow::SPEC;
    assert_eq!(spec.initial, "ResolveWallet");
    assert!(spec.states.contains(&"ResolveWallet"));
    assert!(spec.states.contains(&"FreezeTarget"));
    assert!(!spec.states.contains(&"AcquireTarget"));
    assert!(spec.events.contains(&"WalletResolved"));
    assert!(!spec.states.contains(&"ReadBinding"));
    assert!(!spec.events.contains(&"BindingReadSettled"));
    for (from, event, to) in [
        (
            host_query_flow::State::ResolveWallet,
            host_query_flow::Event::WalletResolved,
            host_query_flow::State::FreezeTarget,
        ),
        (
            host_query_flow::State::ResolveWallet,
            host_query_flow::Event::TargetFrozen,
            host_query_flow::State::QueryLoop,
        ),
    ] {
        assert_eq!(from.step(event), Some(to));
    }
    // A query resolves the current scope binding once (no explicit wallet) and
    // leaves the frozen target untouched for every later dispatch.
    let mut h = Harness::new();
    h.tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::unbound(Revision(
            INITIAL_REVISION,
        ))));
    h.tasks
        .freeze_outcomes
        .push_back(FreezeTargetOutcome::Unbound(Binding::unbound(Revision(
            INITIAL_REVISION,
        ))));
    h.tasks
        .query_outcomes
        .extend([QueryTaskOutcome::ReportReady(QueryTaskReport {
            report: sample_report(CommandKind::Query),
            contract_errors: Vec::new(),
        })]);
    let outcome = h.run(request(HostCommand::Query, OutputMode::Json));
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(
        h.tasks.kinds(),
        vec![
            TaskKind::ReadBinding,
            TaskKind::CreateQueryTarget,
            TaskKind::QueryTask,
            TaskKind::ProjectOutput,
        ]
    );
    assert_eq!(h.tasks.read_scopes, vec![scope()]);
    assert_eq!(
        h.tasks.freeze_inputs,
        vec![format!(
            "{:?}:req-wiring:{NOW}:{}:Completed",
            scope(),
            PAGE_VERSION
        )]
    );
    assert_eq!(h.tasks.query_inputs, vec!["Start"]);
    assert_eq!(h.tasks.store_call_count(), 0);
    assert_single_write_authority(&h.tasks);
}
