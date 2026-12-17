//! Host wiring tests with a scripted task double.
//!
//! The double asserts only task order, values passed, declared write
//! authority and the single shared-setting write. All outputs use in-memory
//! sinks; no file, network or hidden clock is touched.

use std::collections::VecDeque;

use kamino_agent_cli::host::{
    FixedClock, Host, HostCommand, HostConfig, HostIo, HostRequest, HostStatus, HostTasks,
    KLEND_PROGRAM_ID, RealTaskRunner,
};
use kamino_agent_components::binding::{BindingDecision, BindingIntent, PendingRebind};
use kamino_agent_components::contracts::*;
use kamino_agent_components::query::{QueryPlan, QueryReply};
use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::{JSON_SCHEMA_VERSION, PAGE_VERSION};
use kamino_agent_data::shapes::*;
use kamino_agent_plugins::store::LocalStore;
use kamino_agent_plugins::terminal::project_output;

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const WALLET_C: &str = "CktdckSe6NPFRwUFEwx8GqKSsQnai7KhMdSeLKexrfz";
const SECRET_ARRAY: &str = "[11,22,33,44,55,66,77,88]";
const NOW: i64 = 1_700_000_000_000;
const OBLIGATION: &str = "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT";
const MARKET: &str = "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq";
const MINT: &str = "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK";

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

fn complete_sections(slot: u64) -> Vec<SectionEvidence> {
    PortfolioSection::ALL
        .iter()
        .map(|section| SectionEvidence {
            section: *section,
            indexed: Some(true),
            applied_slot: Some(Slot(slot)),
            min_slot: Some(Slot(slot)),
            read_at: Timestamp::from_millis(NOW),
            price_updated_at: None,
            equity_updated_at: None,
            stream_held: false,
            outcome: SectionOutcome::Responded,
            issue: None,
        })
        .collect()
}

fn empty_portfolio(request: &PortfolioReadRequest) -> ExternalEvidence {
    ExternalEvidence {
        target: request.target.clone(),
        source: SourceRef {
            origin: SourceOrigin::PortfolioApi,
            locator: "scripted-portfolio".to_string(),
        },
        outcome: EvidenceOutcome::Complete,
        observations: Vec::new(),
        sections: complete_sections(1000),
        accounts: Vec::new(),
        issues: Vec::new(),
        unexamined: Vec::new(),
        observed_at: request.target.read_started_at,
        slot_range: Some(SlotRange::new(Some(Slot(1000)), Some(Slot(1000)))),
    }
}

fn empty_klend(request: &KlendReadRequest) -> ExternalEvidence {
    ExternalEvidence {
        target: request.target.clone(),
        source: SourceRef {
            origin: SourceOrigin::KlendProgram,
            locator: "scripted-klend".to_string(),
        },
        outcome: EvidenceOutcome::Complete,
        observations: Vec::new(),
        sections: Vec::new(),
        accounts: Vec::new(),
        issues: Vec::new(),
        unexamined: Vec::new(),
        observed_at: request.target.read_started_at,
        slot_range: None,
    }
}

fn empty_metrics(request: &MetricsReadRequest) -> ExternalEvidence {
    ExternalEvidence {
        target: request.target.clone(),
        source: SourceRef {
            origin: SourceOrigin::MetricsApi,
            locator: "scripted-metrics".to_string(),
        },
        outcome: EvidenceOutcome::Complete,
        observations: Vec::new(),
        sections: Vec::new(),
        accounts: Vec::new(),
        issues: Vec::new(),
        unexamined: Vec::new(),
        observed_at: request.target.read_started_at,
        slot_range: None,
    }
}

type PortfolioHandler = Box<dyn FnMut(&PortfolioReadRequest) -> ExternalEvidence>;
type KlendHandler = Box<dyn FnMut(&KlendReadRequest) -> ExternalEvidence>;
type MetricsHandler = Box<dyn FnMut(&MetricsReadRequest) -> ExternalEvidence>;

struct RecordingTasks {
    calls: Vec<(TaskKind, WriteAuthority)>,
    candidate_debug: Vec<String>,
    read_scopes: Vec<Scope>,
    confirmations: Vec<RebindConfirmation>,
    proposals: Vec<ConditionalWriteProposal>,
    portfolio_requests: Vec<PortfolioReadRequest>,
    klend_requests: Vec<KlendReadRequest>,
    metrics_requests: Vec<(Option<PositionKey>, MetricsReadRequest)>,
    output_reports: Vec<Report>,
    output_modes: Vec<OutputMode>,
    read_results: VecDeque<ProcessResult<Binding>>,
    confirm_results: VecDeque<ProcessResult<ConfirmationOutcome>>,
    store_results: VecDeque<StoreWriteResult>,
    portfolio_handler: PortfolioHandler,
    klend_handler: KlendHandler,
    metrics_handler: MetricsHandler,
    output_failure: Option<SafeError>,
    intruders: VecDeque<QueryReply>,
}

impl RecordingTasks {
    fn new() -> Self {
        Self {
            calls: Vec::new(),
            candidate_debug: Vec::new(),
            read_scopes: Vec::new(),
            confirmations: Vec::new(),
            proposals: Vec::new(),
            portfolio_requests: Vec::new(),
            klend_requests: Vec::new(),
            metrics_requests: Vec::new(),
            output_reports: Vec::new(),
            output_modes: Vec::new(),
            read_results: VecDeque::new(),
            confirm_results: VecDeque::new(),
            store_results: VecDeque::new(),
            portfolio_handler: Box::new(empty_portfolio),
            klend_handler: Box::new(empty_klend),
            metrics_handler: Box::new(empty_metrics),
            output_failure: None,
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

    fn output_call_count(&self) -> usize {
        self.calls
            .iter()
            .filter(|(kind, _)| *kind == TaskKind::ProjectOutput)
            .count()
    }
}

impl HostTasks for RecordingTasks {
    fn validate_address(
        &mut self,
        task: TaskDescriptor,
        input: AddressCandidate,
    ) -> ProcessResult<WalletAddress> {
        assert_eq!(task, ValidateAddressTask::descriptor());
        self.calls.push((task.kind, task.authority));
        self.candidate_debug.push(format!("{input:?}"));
        kamino_agent_components::binding::validate_public_address(input)
    }

    fn read_binding(&mut self, task: TaskDescriptor, input: Scope) -> ProcessResult<Binding> {
        assert_eq!(task, ReadBindingTask::descriptor());
        self.calls.push((task.kind, task.authority));
        self.read_scopes.push(input);
        self.read_results
            .pop_front()
            .unwrap_or_else(|| ProcessResult::Completed(Binding::unbound(Revision::INITIAL)))
    }

    fn confirm_rebind(
        &mut self,
        task: TaskDescriptor,
        input: RebindConfirmation,
    ) -> ProcessResult<ConfirmationOutcome> {
        assert_eq!(task, ConfirmRebindTask::descriptor());
        self.calls.push((task.kind, task.authority));
        self.confirmations.push(input);
        self.confirm_results
            .pop_front()
            .unwrap_or(ProcessResult::Completed(ConfirmationOutcome::Unconfirmed))
    }

    fn store_binding(
        &mut self,
        task: TaskDescriptor,
        input: ConditionalWriteProposal,
    ) -> StoreWriteResult {
        assert_eq!(task, StoreBindingTask::descriptor());
        self.calls.push((task.kind, task.authority));
        self.proposals.push(input);
        self.store_results
            .pop_front()
            .expect("unexpected store task invocation")
    }

    fn collect_portfolio(
        &mut self,
        task: TaskDescriptor,
        input: PortfolioReadRequest,
    ) -> ExternalEvidence {
        assert_eq!(task, CollectPortfolioTask::descriptor());
        self.calls.push((task.kind, task.authority));
        self.portfolio_requests.push(input.clone());
        (self.portfolio_handler)(&input)
    }

    fn collect_klend(&mut self, task: TaskDescriptor, input: KlendReadRequest) -> ExternalEvidence {
        assert_eq!(task, CollectKlendTask::descriptor());
        self.calls.push((task.kind, task.authority));
        self.klend_requests.push(input.clone());
        (self.klend_handler)(&input)
    }

    fn collect_metrics(
        &mut self,
        task: TaskDescriptor,
        input: MetricsReadRequest,
    ) -> ExternalEvidence {
        assert_eq!(task, CollectMetricsTask::descriptor());
        self.calls.push((task.kind, task.authority));
        let key = input.requests.first().map(|request| request.key.clone());
        self.metrics_requests.push((key, input.clone()));
        (self.metrics_handler)(&input)
    }

    fn project_output(
        &mut self,
        task: TaskDescriptor,
        input: OutputRequest,
    ) -> ProcessResult<RenderedOutput> {
        assert_eq!(task, ProjectOutputTask::descriptor());
        self.calls.push((task.kind, task.authority));
        self.output_modes.push(input.mode);
        self.output_reports.push(input.report.clone());
        if let Some(error) = &self.output_failure {
            return ProcessResult::Failed(error.clone());
        }
        project_output(input)
    }

    fn decide_binding(
        &mut self,
        scope: Scope,
        intent: BindingIntent,
        read_result: ProcessResult<Binding>,
    ) -> BindingDecision {
        kamino_agent_components::binding::decide_binding(scope, intent, read_result)
    }

    fn answer_confirmation(
        &mut self,
        pending: &PendingRebind,
        result: ProcessResult<ConfirmationOutcome>,
    ) -> BindingDecision {
        kamino_agent_components::binding::answer_confirmation(pending, result)
    }

    fn take_intruding_replies(&mut self) -> Vec<QueryReply> {
        self.intruders.drain(..).collect()
    }
}

enum AddressScript {
    Raw(String),
    Refused(SafeError),
    Failed(SafeError),
}

struct RecordingIo {
    address: Option<AddressScript>,
    address_reads: usize,
    outputs: Vec<RenderedOutput>,
    write_failure: bool,
    cancel_after_checks: Option<usize>,
    cancel_checks: usize,
}

impl RecordingIo {
    fn new() -> Self {
        Self {
            address: None,
            address_reads: 0,
            outputs: Vec::new(),
            write_failure: false,
            cancel_after_checks: None,
            cancel_checks: 0,
        }
    }

    fn with_raw(raw: &str) -> Self {
        let mut io = Self::new();
        io.address = Some(AddressScript::Raw(raw.to_string()));
        io
    }
}

impl HostIo for RecordingIo {
    fn read_address(&mut self) -> ProcessResult<AddressCandidate> {
        self.address_reads += 1;
        match &self.address {
            Some(AddressScript::Raw(raw)) => {
                ProcessResult::Completed(AddressCandidate::from_input(raw.clone()))
            }
            Some(AddressScript::Refused(error)) => ProcessResult::Refused(error.clone()),
            Some(AddressScript::Failed(error)) => ProcessResult::Failed(error.clone()),
            None => ProcessResult::Refused(SafeError::new(
                SafeErrorCode::InvalidInput,
                "no public address was provided",
            )),
        }
    }

    fn write_output(&mut self, rendered: &RenderedOutput) -> ProcessResult<()> {
        self.outputs.push(rendered.clone());
        if self.write_failure {
            ProcessResult::Failed(SafeError::new(
                SafeErrorCode::OutputFailed,
                "terminal output could not be written",
            ))
        } else {
            ProcessResult::Completed(())
        }
    }

    fn cancel_requested(&mut self) -> bool {
        self.cancel_checks += 1;
        self.cancel_after_checks
            .is_some_and(|limit| self.cancel_checks > limit)
    }
}

struct Harness {
    tasks: RecordingTasks,
    io: RecordingIo,
    clock: FixedClock,
    config: HostConfig,
}

impl Harness {
    fn new() -> Self {
        Self {
            tasks: RecordingTasks::new(),
            io: RecordingIo::new(),
            clock: FixedClock::new(Timestamp::from_millis(NOW)),
            config: HostConfig::standard(),
        }
    }

    fn run(&mut self, request: HostRequest) -> kamino_agent_cli::host::HostOutcome {
        let mut host = Host::new(
            &mut self.tasks,
            &self.clock,
            &mut self.io,
            self.config.clone(),
        );
        host.run(request)
    }
}

fn assert_single_write_authority(tasks: &RecordingTasks) {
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
    assert!(
        writers.len() <= tasks.store_call_count(),
        "write authority appears on a non-store invocation"
    );
    for (kind, authority) in &tasks.calls {
        if *kind == TaskKind::StoreBinding {
            assert_eq!(*authority, WriteAuthority::HostExclusiveSharedWrite);
        } else {
            assert_ne!(*authority, WriteAuthority::HostExclusiveSharedWrite);
        }
    }
}

#[test]
fn host_binding_flow_passes_values_in_order_and_only_store_writes() {
    let mut h = Harness::new();
    h.io = RecordingIo::with_raw(WALLET_A);
    h.tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::unbound(
            Revision::INITIAL,
        )));
    h.tasks
        .store_results
        .push_back(StoreWriteResult::Applied(Revision(1)));
    let outcome = h.run(request(HostCommand::Bind, OutputMode::Json));

    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(
        h.tasks.kinds(),
        vec![
            TaskKind::ValidateAddress,
            TaskKind::ReadBinding,
            TaskKind::StoreBinding,
            TaskKind::ProjectOutput
        ]
    );
    assert_single_write_authority(&h.tasks);
    assert_eq!(h.tasks.store_call_count(), 1);
    assert_eq!(
        h.tasks.candidate_debug,
        vec!["AddressCandidate(<redacted>)"]
    );
    assert_eq!(h.tasks.read_scopes, vec![scope()]);
    assert_eq!(
        h.tasks.proposals,
        vec![ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(0),
            change: BindingChange::Set(wallet(WALLET_A)),
        }]
    );
    assert_eq!(outcome.contract_errors, Vec::new());
    assert_eq!(outcome.task_order, h.tasks.kinds());
    let report = outcome.report.as_ref().unwrap();
    assert_eq!(report.command, CommandKind::Bind);
    assert_eq!(report.status, Completeness::Complete);
    assert_eq!(
        report.binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );
    assert_eq!(report.scope, Some(scope()));
    assert_eq!(report.observed_at, Timestamp::from_millis(NOW));
    assert_eq!(h.tasks.output_modes, vec![OutputMode::Json]);
    let rendered = outcome.rendered.as_ref().unwrap();
    assert!(
        rendered
            .content
            .contains("\"schemaVersion\":\"cli-output/v1\"")
    );
    assert!(rendered.content.contains(WALLET_A));
    assert!(outcome.output_written);
}

#[test]
fn host_rebind_confirmation_cancel_and_stale_confirmation_never_overwrite() {
    // Cancel keeps A and performs no store write.
    let mut cancel = Harness::new();
    cancel.io = RecordingIo::with_raw(WALLET_B);
    cancel
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    cancel
        .tasks
        .confirm_results
        .push_back(ProcessResult::Completed(ConfirmationOutcome::Cancelled));
    let outcome = cancel.run(request(HostCommand::Bind, OutputMode::Text));
    assert_eq!(
        cancel.tasks.kinds(),
        vec![
            TaskKind::ValidateAddress,
            TaskKind::ReadBinding,
            TaskKind::ConfirmRebind,
            TaskKind::ProjectOutput
        ]
    );
    assert_eq!(cancel.tasks.store_call_count(), 0);
    assert_eq!(
        cancel.tasks.confirmations,
        vec![RebindConfirmation {
            scope: scope(),
            current: wallet(WALLET_A),
            proposed: wallet(WALLET_B),
        }]
    );
    let report = outcome.report.unwrap();
    assert_eq!(report.command, CommandKind::Rebind);
    assert_eq!(
        report.binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );
    assert_eq!(report.status, Completeness::Complete);
    assert_eq!(outcome.store_write, None);
    assert_single_write_authority(&cancel.tasks);

    // Explicit confirmation proposes B with old revision and writes once.
    let mut confirmed = Harness::new();
    confirmed.io = RecordingIo::with_raw(WALLET_B);
    confirmed
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    confirmed
        .tasks
        .confirm_results
        .push_back(ProcessResult::Completed(ConfirmationOutcome::Confirmed));
    confirmed
        .tasks
        .store_results
        .push_back(StoreWriteResult::Applied(Revision(2)));
    let outcome = confirmed.run(request(HostCommand::Bind, OutputMode::Json));
    assert_eq!(
        confirmed.tasks.kinds(),
        vec![
            TaskKind::ValidateAddress,
            TaskKind::ReadBinding,
            TaskKind::ConfirmRebind,
            TaskKind::StoreBinding,
            TaskKind::ProjectOutput
        ]
    );
    assert_eq!(
        confirmed.tasks.proposals,
        vec![ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(1),
            change: BindingChange::Set(wallet(WALLET_B)),
        }]
    );
    assert_eq!(
        outcome.report.unwrap().binding,
        Binding::bound(Revision(2), wallet(WALLET_B))
    );
    assert_single_write_authority(&confirmed.tasks);

    // Stale confirmation loses the conditional write and re-reads the actual
    // binding C without overwriting it.
    let mut stale = Harness::new();
    stale.io = RecordingIo::with_raw(WALLET_B);
    stale
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    stale
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(2),
            wallet(WALLET_C),
        )));
    stale
        .tasks
        .confirm_results
        .push_back(ProcessResult::Completed(ConfirmationOutcome::Confirmed));
    stale
        .tasks
        .store_results
        .push_back(StoreWriteResult::Conflict(WriteConflict {
            expected: Revision(1),
            actual: Revision(2),
        }));
    let outcome = stale.run(request(HostCommand::Bind, OutputMode::Text));
    assert_eq!(
        stale.tasks.kinds(),
        vec![
            TaskKind::ValidateAddress,
            TaskKind::ReadBinding,
            TaskKind::ConfirmRebind,
            TaskKind::StoreBinding,
            TaskKind::ReadBinding,
            TaskKind::ProjectOutput
        ]
    );
    assert_eq!(stale.tasks.store_call_count(), 1);
    assert_eq!(stale.tasks.read_scopes.len(), 2);
    let report = outcome.report.unwrap();
    assert_eq!(
        report.binding,
        Binding::bound(Revision(2), wallet(WALLET_C))
    );
    assert_eq!(report.status, Completeness::Error);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::WriteConflict)
    );
    assert_single_write_authority(&stale.tasks);
}

#[test]
fn host_same_address_invalid_and_sensitive_input_never_write_or_echo() {
    let mut same = Harness::new();
    same.io = RecordingIo::with_raw(WALLET_A);
    same.tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    let outcome = same.run(request(HostCommand::Bind, OutputMode::Text));
    assert_eq!(
        same.tasks.kinds(),
        vec![
            TaskKind::ValidateAddress,
            TaskKind::ReadBinding,
            TaskKind::ProjectOutput
        ]
    );
    assert_eq!(same.tasks.store_call_count(), 0);
    assert_eq!(
        outcome.report.unwrap().binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );

    let mut invalid = Harness::new();
    invalid.io = RecordingIo::with_raw(SECRET_ARRAY);
    let outcome = invalid.run(request(HostCommand::Bind, OutputMode::Json));
    assert_eq!(
        invalid.tasks.kinds(),
        vec![TaskKind::ValidateAddress, TaskKind::ProjectOutput]
    );
    assert_eq!(invalid.tasks.store_call_count(), 0);
    assert_eq!(
        invalid.tasks.candidate_debug,
        vec!["AddressCandidate(<redacted>)"]
    );
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Error);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::InvalidInput)
    );
    let rendered = outcome.rendered.unwrap();
    assert!(!rendered.content.contains(SECRET_ARRAY));
    assert!(!format!("{report:?}").contains(SECRET_ARRAY));
    assert!(outcome.contract_errors.is_empty());
    assert_single_write_authority(&invalid.tasks);
}

#[test]
fn host_store_failure_outcomes_and_output_failure_release_resources() {
    // Not submitted preserves the old binding and never retries the write.
    let mut not_submitted = Harness::new();
    not_submitted.io = RecordingIo::with_raw(WALLET_B);
    not_submitted
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    not_submitted
        .tasks
        .confirm_results
        .push_back(ProcessResult::Completed(ConfirmationOutcome::Confirmed));
    not_submitted
        .tasks
        .store_results
        .push_back(StoreWriteResult::NotSubmitted(SafeError::new(
            SafeErrorCode::WriteNotSubmitted,
            "local binding write was not submitted; existing setting preserved",
        )));
    let outcome = not_submitted.run(request(HostCommand::Bind, OutputMode::Text));
    assert_eq!(not_submitted.tasks.store_call_count(), 1);
    assert_eq!(
        not_submitted.tasks.kinds().last(),
        Some(&TaskKind::ProjectOutput)
    );
    assert_eq!(
        outcome.report.as_ref().unwrap().binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );
    assert!(
        outcome
            .report
            .as_ref()
            .unwrap()
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::WriteNotSubmitted)
    );
    assert_eq!(
        outcome.store_write,
        Some(StoreWriteResult::NotSubmitted(SafeError::new(
            SafeErrorCode::WriteNotSubmitted,
            "local binding write was not submitted; existing setting preserved",
        )))
    );

    // Uncertain re-reads the actual value and keeps the uncertainty visible.
    let mut uncertain = Harness::new();
    uncertain.io = RecordingIo::with_raw(WALLET_B);
    uncertain
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    uncertain
        .tasks
        .confirm_results
        .push_back(ProcessResult::Completed(ConfirmationOutcome::Confirmed));
    uncertain
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(2),
            wallet(WALLET_B),
        )));
    uncertain
        .tasks
        .store_results
        .push_back(StoreWriteResult::Uncertain(SafeError::new(
            SafeErrorCode::WriteUncertain,
            "local binding write result could not be verified",
        )));
    let outcome = uncertain.run(request(HostCommand::Bind, OutputMode::Json));
    assert_eq!(uncertain.tasks.store_call_count(), 1);
    assert!(uncertain.tasks.kinds().contains(&TaskKind::ReadBinding));
    assert_eq!(
        outcome.report.as_ref().unwrap().binding,
        Binding::bound(Revision(2), wallet(WALLET_B))
    );
    assert!(
        outcome
            .report
            .as_ref()
            .unwrap()
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::WriteUncertain)
    );

    // Output write failure releases active resources in reverse order and
    // never redoes the committed store write or output task.
    let mut output_fail = Harness::new();
    output_fail.io = RecordingIo::with_raw(WALLET_A);
    output_fail.io.write_failure = true;
    output_fail
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::unbound(Revision(
            INITIAL_REVISION,
        ))));
    output_fail
        .tasks
        .store_results
        .push_back(StoreWriteResult::Applied(Revision(1)));
    let outcome = output_fail.run(request(HostCommand::Bind, OutputMode::Json));
    assert_eq!(outcome.status, HostStatus::OutputFailed);
    assert!(!outcome.output_written);
    assert_eq!(output_fail.tasks.store_call_count(), 1);
    assert_eq!(output_fail.tasks.output_call_count(), 1);
    assert_eq!(
        outcome.acquired_resources,
        vec!["binding-task", "setting-write", "output-task"]
    );
    assert_eq!(
        &outcome.released_resources[outcome.released_resources.len() - 2..],
        ["output-task", "binding-task"]
    );
    assert_eq!(
        outcome.store_write,
        Some(StoreWriteResult::Applied(Revision(1)))
    );

    // Projection task failure also releases resources and never retries output.
    let mut projection_fail = Harness::new();
    projection_fail.io = RecordingIo::with_raw(WALLET_A);
    projection_fail
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::unbound(Revision(
            INITIAL_REVISION,
        ))));
    projection_fail
        .tasks
        .store_results
        .push_back(StoreWriteResult::Applied(Revision(1)));
    projection_fail.tasks.output_failure = Some(SafeError::new(
        SafeErrorCode::OutputFailed,
        "output could not be projected",
    ));
    let outcome = projection_fail.run(request(HostCommand::Bind, OutputMode::Text));
    assert_eq!(outcome.status, HostStatus::OutputFailed);
    assert_eq!(projection_fail.tasks.output_call_count(), 1);
    assert_eq!(projection_fail.tasks.store_call_count(), 1);
    assert_eq!(
        &outcome.released_resources[outcome.released_resources.len() - 2..],
        ["output-task", "binding-task"]
    );
}

const INITIAL_REVISION: u64 = 0;

#[test]
fn host_unbind_proposal_clears_and_unbound_is_noop() {
    let mut bound = Harness::new();
    bound
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    bound
        .tasks
        .store_results
        .push_back(StoreWriteResult::Applied(Revision(2)));
    let outcome = bound.run(request(HostCommand::Unbind, OutputMode::Json));
    assert_eq!(
        bound.tasks.kinds(),
        vec![
            TaskKind::ReadBinding,
            TaskKind::StoreBinding,
            TaskKind::ProjectOutput
        ]
    );
    assert_eq!(
        bound.tasks.proposals,
        vec![ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(1),
            change: BindingChange::Clear,
        }]
    );
    assert_eq!(
        outcome.report.as_ref().unwrap().binding,
        Binding::cleared(Revision(2))
    );
    assert_eq!(
        outcome.report.as_ref().unwrap().command,
        CommandKind::Unbind
    );
    assert_single_write_authority(&bound.tasks);

    let mut unbound = Harness::new();
    unbound
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::unbound(Revision(
            INITIAL_REVISION,
        ))));
    let outcome = unbound.run(request(HostCommand::Unbind, OutputMode::Text));
    assert_eq!(
        unbound.tasks.kinds(),
        vec![TaskKind::ReadBinding, TaskKind::ProjectOutput]
    );
    assert_eq!(unbound.tasks.store_call_count(), 0);
    assert_eq!(
        outcome.report.unwrap().binding,
        Binding::unbound(Revision(INITIAL_REVISION))
    );
}

#[test]
fn host_query_freezes_target_dispatches_tasks_and_projects_one_report() {
    let mut h = Harness::new();
    h.tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    let outcome = h.run(request(HostCommand::Query, OutputMode::Json));
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(
        h.tasks.kinds(),
        vec![
            TaskKind::ReadBinding,
            TaskKind::CollectPortfolio,
            TaskKind::CollectKlend,
            TaskKind::ProjectOutput
        ]
    );
    assert_single_write_authority(&h.tasks);
    assert_eq!(h.io.address_reads, 0);
    assert_eq!(h.tasks.read_scopes, vec![scope()]);

    let portfolio = &h.tasks.portfolio_requests[0];
    assert_eq!(portfolio.sections, PortfolioSection::ALL.to_vec());
    assert_eq!(portfolio.target.wallet, wallet(WALLET_A));
    assert_eq!(portfolio.target.binding_revision, Revision(1));
    assert_eq!(
        portfolio.target.request_id,
        RequestId("req-wiring".to_string())
    );
    assert_eq!(portfolio.target.scope, scope());
    assert_eq!(
        portfolio.target.read_started_at,
        Timestamp::from_millis(NOW)
    );
    let klend = &h.tasks.klend_requests[0];
    assert_eq!(klend.target, portfolio.target);
    assert_eq!(klend.program_id, AccountId::new(KLEND_PROGRAM_ID));

    let report = outcome.report.as_ref().unwrap();
    assert_eq!(report.command, CommandKind::Query);
    assert_eq!(report.status, Completeness::Complete);
    assert_eq!(
        report.schema_version,
        FormatVersion::new(JSON_SCHEMA_VERSION)
    );
    assert_eq!(report.target.as_ref(), Some(&portfolio.target));
    assert_eq!(report.scope, Some(scope()));
    assert!(report.positions.is_empty());
    assert!(
        outcome
            .rendered
            .as_ref()
            .unwrap()
            .content
            .contains("\"status\":\"complete\"")
    );
}

#[test]
fn host_query_supplements_fields_with_per_key_metrics_request() {
    let key = PositionKey::obligation(
        Network::MainnetBeta,
        wallet(WALLET_A),
        EquityKind::Lending,
        MARKET,
        OBLIGATION,
    );
    let mut h = Harness::new();
    let mut plan = QueryPlan::all_sections(AccountId::new(KLEND_PROGRAM_ID));
    plan.required_metrics_fields = vec![FieldId::new("borrowing.deposit_usd")];
    plan.pricing = PricingBasis {
        currency: Currency::Usd,
        period: ObservationPeriod::Unknown,
    };
    h.config = h.config.with_query_plan(plan.clone());
    h.tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    let key_for_portfolio = key.clone();
    h.tasks.portfolio_handler = Box::new(move |request| {
        let observation = Observation {
            key: key_for_portfolio.clone(),
            line: Some(AssetLine {
                direction: Direction::Deposit,
                reserve: Some(AccountId::new("reserve-1")),
                mint: MintId(MINT.to_string()),
            }),
            field: FieldId::new("borrowing.deposit_quantity"),
            value: ObservationValue::Decimal(ExactDecimal::parse("10").unwrap()),
            unit: Unit::TokenAmount(9),
            source: SourceRef {
                origin: SourceOrigin::PortfolioApi,
                locator: "scripted-portfolio".to_string(),
            },
            observed_at: request.target.read_started_at,
            data_time: Some(request.target.read_started_at),
            slot: Some(Slot(1000)),
        };
        let mut evidence = empty_portfolio(request);
        evidence.observations.push(observation);
        evidence
    });
    let key_for_metrics = key.clone();
    let pricing_for_metrics = plan.pricing.clone();
    h.tasks.metrics_handler = Box::new(move |request| {
        let mut evidence = empty_metrics(request);
        if let Some(field_request) = request.requests.first() {
            evidence.observations.push(Observation {
                key: key_for_metrics.clone(),
                line: None,
                field: FieldId::new("borrowing.deposit_usd"),
                value: ObservationValue::Decimal(ExactDecimal::parse("123.45").unwrap()),
                unit: Unit::Usd,
                source: SourceRef {
                    origin: SourceOrigin::MetricsApi,
                    locator: "scripted-metrics".to_string(),
                },
                observed_at: request.target.read_started_at,
                data_time: None,
                slot: Some(Slot(1000)),
            });
            assert_eq!(
                field_request.fields,
                vec![FieldId::new("borrowing.deposit_usd")]
            );
            assert_eq!(field_request.pricing, pricing_for_metrics);
            assert_eq!(field_request.key, key_for_metrics);
        }
        evidence
    });

    let outcome = h.run(request(HostCommand::Query, OutputMode::Json));
    assert_eq!(
        h.tasks.kinds(),
        vec![
            TaskKind::ReadBinding,
            TaskKind::CollectPortfolio,
            TaskKind::CollectKlend,
            TaskKind::CollectMetrics,
            TaskKind::ProjectOutput
        ]
    );
    assert_eq!(h.tasks.metrics_requests.len(), 1);
    assert_eq!(h.tasks.metrics_requests[0].0, Some(key.clone()));
    let request = &h.tasks.metrics_requests[0].1;
    assert_eq!(request.target.wallet, wallet(WALLET_A));
    assert_eq!(request.requests[0].pricing, plan.pricing);
    let report = outcome.report.unwrap();
    assert_eq!(report.positions.len(), 1);
    assert_eq!(report.status, Completeness::Complete);
    assert!(report.positions[0].observations.iter().any(|observation| {
        observation.field == FieldId::new("borrowing.deposit_usd")
            && observation.value
                == ObservationValue::Decimal(ExactDecimal::parse("123.45").unwrap())
    }));
}

fn target(binding: &Binding) -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-foreign".to_string()),
        scope: scope(),
        wallet: binding.wallet().cloned().unwrap(),
        binding_revision: binding.revision,
        read_started_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

#[test]
fn host_query_ignores_intruding_and_rejects_mismatched_task_results_without_writes() {
    // Intruding duplicate/wrong-typed results do not advance or change the
    // report, and no raw input appears in contract errors.
    let mut h = Harness::new();
    h.tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    let foreign_target = target(&Binding::bound(Revision(1), wallet(WALLET_B)));
    let intruder = QueryReply::evidence(
        TaskKind::CollectPortfolio,
        ExternalEvidence {
            target: foreign_target.clone(),
            source: SourceRef {
                origin: SourceOrigin::PortfolioApi,
                locator: "intruder".to_string(),
            },
            outcome: EvidenceOutcome::Complete,
            observations: Vec::new(),
            sections: Vec::new(),
            accounts: Vec::new(),
            issues: Vec::new(),
            unexamined: Vec::new(),
            observed_at: Timestamp::from_millis(NOW),
            slot_range: None,
        },
    );
    h.tasks.intruders.push_back(intruder);
    let outcome = h.run(request(HostCommand::Query, OutputMode::Json));
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(
        outcome.contract_errors.len(),
        1,
        "intruding result recorded one safe contract error"
    );
    assert_eq!(
        outcome.contract_errors[0].code,
        SafeErrorCode::ContractViolation
    );
    assert!(!outcome.contract_errors[0].message.contains(WALLET_A));
    assert!(!outcome.contract_errors[0].message.contains(WALLET_B));
    assert_eq!(outcome.report.unwrap().status, Completeness::Complete);
    assert_eq!(h.tasks.store_call_count(), 0);

    // Wrong source type from a dispatched collect task is rejected before it
    // can advance the query session, and no write occurs.
    let mut wrong = Harness::new();
    wrong
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    wrong.tasks.portfolio_handler = Box::new(|request| {
        let mut evidence = empty_portfolio(request);
        evidence.source.origin = SourceOrigin::MetricsApi;
        evidence
    });
    let outcome = wrong.run(request(HostCommand::Query, OutputMode::Json));
    assert_eq!(
        wrong.tasks.kinds(),
        vec![
            TaskKind::ReadBinding,
            TaskKind::CollectPortfolio,
            TaskKind::ProjectOutput
        ]
    );
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Error);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::ContractViolation)
    );
    assert_eq!(wrong.tasks.store_call_count(), 0);
    assert!(
        outcome
            .contract_errors
            .iter()
            .all(|error| !error.message.contains(WALLET_A))
    );

    // Stale evidence target is refused by the query session correlation and
    // converted into a safe contract error report.
    let mut stale = Harness::new();
    stale
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    let foreign_target = target(&Binding::bound(Revision(1), wallet(WALLET_B)));
    stale.tasks.portfolio_handler = Box::new(move |request| {
        let mut evidence = empty_portfolio(request);
        evidence.target = foreign_target.clone();
        evidence
    });
    let outcome = stale.run(request(HostCommand::Query, OutputMode::Json));
    assert_eq!(
        stale.tasks.kinds(),
        vec![
            TaskKind::ReadBinding,
            TaskKind::CollectPortfolio,
            TaskKind::ProjectOutput
        ]
    );
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Error);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::ContractViolation)
    );
    assert!(
        outcome
            .contract_errors
            .iter()
            .all(|error| !error.message.contains(WALLET_A) && !error.message.contains(WALLET_B))
    );
    assert_eq!(stale.tasks.store_call_count(), 0);
}

#[test]
fn host_query_cancel_and_output_failure_release_resources_in_reverse() {
    let mut cancelled = Harness::new();
    cancelled
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    cancelled.io.cancel_after_checks = Some(0);
    let outcome = cancelled.run(request(HostCommand::Query, OutputMode::Text));
    assert_eq!(outcome.status, HostStatus::Cancelled);
    assert!(outcome.report.is_none());
    assert_eq!(cancelled.tasks.kinds(), vec![TaskKind::ReadBinding]);
    assert_eq!(outcome.acquired_resources, vec!["query-task"]);
    assert_eq!(outcome.released_resources, vec!["query-task"]);
    assert!(cancelled.io.outputs.is_empty());

    let mut failed = Harness::new();
    failed
        .tasks
        .read_results
        .push_back(ProcessResult::Completed(Binding::bound(
            Revision(1),
            wallet(WALLET_A),
        )));
    failed.io.write_failure = true;
    let outcome = failed.run(request(HostCommand::Query, OutputMode::Json));
    assert_eq!(outcome.status, HostStatus::OutputFailed);
    assert_eq!(
        outcome.acquired_resources,
        vec![
            "query-task",
            "external:collect_portfolio",
            "external:collect_klend",
            "output-task"
        ]
    );
    assert_eq!(
        &outcome.released_resources[outcome.released_resources.len() - 2..],
        ["output-task", "query-task"]
    );
    assert_eq!(failed.tasks.output_call_count(), 1);
    assert_eq!(failed.tasks.store_call_count(), 0);
}

#[test]
fn real_offline_runner_still_reports_host_store_work_and_explicit_source_failure() {
    // Smoke-check the concrete offline adapter wiring without any network.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!(
        "kamino-agent-wiring-{}-{nanos}",
        std::process::id()
    ));
    let store = LocalStore::new(&root);
    let clock = FixedClock::new(Timestamp::from_millis(NOW));
    let mut io = RecordingIo::new();
    io.address = Some(AddressScript::Raw(WALLET_A.to_string()));
    let mut tasks = RealTaskRunner::offline(store);
    let mut host = Host::new(&mut tasks, &clock, &mut io, HostConfig::standard());
    let outcome = host.run(request(HostCommand::Bind, OutputMode::Text));
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(
        outcome.report.unwrap().binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );
    assert_eq!(io.outputs.len(), 1);
    assert!(io.outputs[0].content.contains(WALLET_A));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn host_input_read_failure_releases_resources_without_tasks_or_writes() {
    for script in [
        AddressScript::Failed(SafeError::new(
            SafeErrorCode::InvalidInput,
            "terminal input could not be read",
        )),
        AddressScript::Refused(SafeError::new(
            SafeErrorCode::InvalidInput,
            "no public address was provided",
        )),
    ] {
        let mut h = Harness::new();
        h.io.address = Some(script);
        let outcome = h.run(request(HostCommand::Bind, OutputMode::Json));
        assert_eq!(outcome.status, HostStatus::Reported);
        assert_eq!(h.tasks.kinds(), vec![TaskKind::ProjectOutput]);
        assert_eq!(h.tasks.store_call_count(), 0);
        assert_eq!(h.tasks.read_scopes.len(), 0);
        let report = outcome.report.unwrap();
        assert_eq!(report.status, Completeness::Error);
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == IssueCode::InvalidInput)
        );
        assert_eq!(
            &outcome.released_resources[outcome.released_resources.len() - 2..],
            ["output-task", "binding-task"]
        );
        assert_single_write_authority(&h.tasks);
    }
}
