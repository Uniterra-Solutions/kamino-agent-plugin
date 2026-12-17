//! Table-driven Host wiring for the read-only CLI.
//!
//! The Host owns the per-invocation identity, clock reading, frozen query
//! target flow and the sole shared-setting write authorization. It injects
//! task declarations by value, passes opaque task results between declared
//! contracts, and never branches on concrete accounts, rates or products.
//!
//! Host routing table:
//! * CLI input -> binding task, query task, or input-error report
//! * binding change proposal -> conditional-store task (only shared write)
//! * final report -> output task -> end (success or failure)
//! * external result outside a dispatch -> ignored with a safe contract error

mod tasks;

pub use tasks::RealTaskRunner;

use std::time::{SystemTime, UNIX_EPOCH};

use crate::terminal::TerminalIo;
use kamino_agent_components::binding::{BindingDecision, BindingIntent, PendingRebind};
use kamino_agent_components::contracts::*;
use kamino_agent_components::query::{
    QueryDispatch, QueryPlan, QueryReply, QueryStart, QueryTerminal, ReplyDisposition,
    StartOutcome, start_query,
};
use kamino_agent_components::results::process_result_error;
use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::{JSON_SCHEMA_VERSION, PAGE_VERSION};
use kamino_agent_data::shapes::*;

/// Canonical KLend program id used for direct obligation scans.
pub const KLEND_PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
/// Default local configuration identity.
pub const DEFAULT_CONFIG_ID: &str = "default";

/// Host configuration fixed for one invocation family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostConfig {
    pub page_version: PageVersion,
    pub query_plan: QueryPlan,
}

impl HostConfig {
    /// Standard configuration: full Positions page contract and all portfolio
    /// sections plus a direct KLend account scan.
    pub fn standard() -> Self {
        Self {
            page_version: PageVersion::new(PAGE_VERSION),
            query_plan: QueryPlan::all_sections(AccountId::new(KLEND_PROGRAM_ID)),
        }
    }

    pub fn with_query_plan(mut self, query_plan: QueryPlan) -> Self {
        self.query_plan = query_plan;
        self
    }

    pub fn with_page_version(mut self, page_version: PageVersion) -> Self {
        self.page_version = page_version;
        self
    }
}

impl Default for HostConfig {
    fn default() -> Self {
        Self::standard()
    }
}

/// Read-only CLI command. Binding and query commands are mutually exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostCommand {
    Bind,
    View,
    Unbind,
    Query,
}

/// One invocation request; binding and query never run together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRequest {
    pub request_id: RequestId,
    pub scope: Scope,
    pub command: HostCommand,
    pub mode: OutputMode,
}

/// Host-provided clock read.
pub trait HostClock {
    fn now(&self) -> Timestamp;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SystemClock;

impl HostClock for SystemClock {
    fn now(&self) -> Timestamp {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or(0);
        Timestamp::from_millis(millis)
    }
}

/// Controlled clock for offline tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixedClock {
    timestamp: Timestamp,
}

impl FixedClock {
    pub fn new(timestamp: Timestamp) -> Self {
        Self { timestamp }
    }
}

impl HostClock for FixedClock {
    fn now(&self) -> Timestamp {
        self.timestamp
    }
}

/// Host-provided external input and output sink. Rejected input never echoes.
pub trait HostIo {
    /// Read one raw public-address input wrapped in a redacting candidate.
    fn read_address(&mut self) -> ProcessResult<AddressCandidate>;
    /// Write one rendered document (prompts are on a separate stream).
    fn write_output(&mut self, rendered: &RenderedOutput) -> ProcessResult<()>;
    /// Cooperative cancellation signal checked between trusted task steps.
    fn cancel_requested(&mut self) -> bool {
        false
    }
}

/// Production terminal adapter for Host external input and output. Prompts go
/// to the terminal prompt stream; only the rendered report goes to output.
pub struct TerminalHostIo<T: TerminalIo> {
    terminal: T,
}

impl<T: TerminalIo> TerminalHostIo<T> {
    pub fn new(terminal: T) -> Self {
        Self { terminal }
    }
}

impl<T: TerminalIo> HostIo for TerminalHostIo<T> {
    fn read_address(&mut self) -> ProcessResult<AddressCandidate> {
        use crate::terminal::input::{ADDRESS_PROMPT, NO_ADDRESS_PROVIDED};
        if let Err(error) = self.terminal.write_prompt(ADDRESS_PROMPT) {
            return ProcessResult::Failed(error);
        }
        match self.terminal.read_line() {
            Ok(Some(line)) => {
                let raw = line
                    .strip_suffix('\n')
                    .map(|rest| rest.strip_suffix('\r').unwrap_or(rest))
                    .unwrap_or(&line);
                ProcessResult::Completed(AddressCandidate::from_input(raw.to_string()))
            }
            Ok(None) => ProcessResult::Refused(SafeError::new(
                SafeErrorCode::InvalidInput,
                NO_ADDRESS_PROVIDED,
            )),
            Err(error) => ProcessResult::Failed(error),
        }
    }

    fn write_output(&mut self, rendered: &RenderedOutput) -> ProcessResult<()> {
        match self.terminal.write_output(&rendered.content) {
            Ok(()) => ProcessResult::Completed(()),
            Err(error) => ProcessResult::Failed(error),
        }
    }
}

/// Abstract task runner injected into the Host. Every method receives the
/// declared task descriptor by value so a Host double can assert the order,
/// the values passed and that only the store task carries shared write
/// authority.
pub trait HostTasks {
    fn validate_address(
        &mut self,
        task: TaskDescriptor,
        input: AddressCandidate,
    ) -> ProcessResult<WalletAddress>;
    fn read_binding(&mut self, task: TaskDescriptor, input: Scope) -> ProcessResult<Binding>;
    fn confirm_rebind(
        &mut self,
        task: TaskDescriptor,
        input: RebindConfirmation,
    ) -> ProcessResult<ConfirmationOutcome>;
    fn store_binding(
        &mut self,
        task: TaskDescriptor,
        input: ConditionalWriteProposal,
    ) -> StoreWriteResult;
    fn collect_portfolio(
        &mut self,
        task: TaskDescriptor,
        input: PortfolioReadRequest,
    ) -> ExternalEvidence;
    fn collect_klend(&mut self, task: TaskDescriptor, input: KlendReadRequest) -> ExternalEvidence;
    fn collect_metrics(
        &mut self,
        task: TaskDescriptor,
        input: MetricsReadRequest,
    ) -> ExternalEvidence;
    fn project_output(
        &mut self,
        task: TaskDescriptor,
        input: OutputRequest,
    ) -> ProcessResult<RenderedOutput>;

    /// Binding decision operation injected as a task answer; the Host does not
    /// call binding component internal pure operations directly.
    fn decide_binding(
        &mut self,
        scope: Scope,
        intent: BindingIntent,
        read_result: ProcessResult<Binding>,
    ) -> BindingDecision;

    /// Confirmation answer operation injected as a task answer.
    fn answer_confirmation(
        &mut self,
        pending: &PendingRebind,
        result: ProcessResult<ConfirmationOutcome>,
    ) -> BindingDecision;

    /// External results that arrived outside a Host dispatch. The default is
    /// empty; a double can inject late, duplicate or wrong-typed results.
    fn take_intruding_replies(&mut self) -> Vec<QueryReply> {
        Vec::new()
    }
}

/// Terminal status of one Host invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostStatus {
    /// Report was projected and written successfully.
    Reported,
    /// Output projection or write failed; no retry is attempted.
    OutputFailed,
    /// Query or binding flow was cancelled; no report was sealed.
    Cancelled,
}

/// Observable Host result for tests and callers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostOutcome {
    pub status: HostStatus,
    pub report: Option<Report>,
    pub rendered: Option<RenderedOutput>,
    pub output_written: bool,
    pub contract_errors: Vec<SafeError>,
    pub task_order: Vec<TaskKind>,
    pub acquired_resources: Vec<String>,
    pub released_resources: Vec<String>,
    pub store_write: Option<StoreWriteResult>,
}

impl HostOutcome {
    fn from_state(state: &RunState, status: HostStatus) -> Self {
        Self {
            status,
            report: state.report.clone(),
            rendered: state.rendered.clone(),
            output_written: state.output_written,
            contract_errors: state.contract_errors.clone(),
            task_order: state.task_order.clone(),
            acquired_resources: state.acquired.clone(),
            released_resources: state.released.clone(),
            store_write: state.store_write.clone(),
        }
    }
}

/// Per-invocation Host state: identity, clock value, known setting revision,
/// resource stack and safe contract error list.
struct RunState {
    now: Timestamp,
    known_binding: Option<Binding>,
    task_order: Vec<TaskKind>,
    acquired: Vec<String>,
    active: Vec<String>,
    released: Vec<String>,
    contract_errors: Vec<SafeError>,
    store_write: Option<StoreWriteResult>,
    report: Option<Report>,
    rendered: Option<RenderedOutput>,
    output_written: bool,
}

impl RunState {
    fn new(now: Timestamp) -> Self {
        Self {
            now,
            known_binding: None,
            task_order: Vec::new(),
            acquired: Vec::new(),
            active: Vec::new(),
            released: Vec::new(),
            contract_errors: Vec::new(),
            store_write: None,
            report: None,
            rendered: None,
            output_written: false,
        }
    }

    fn acquire(&mut self, resource: &str) {
        self.acquired.push(resource.to_string());
        self.active.push(resource.to_string());
    }

    fn release_top(&mut self) {
        if let Some(resource) = self.active.pop() {
            self.released.push(resource);
        }
    }

    fn release_all(&mut self) {
        while !self.active.is_empty() {
            self.release_top();
        }
    }

    fn record_task(&mut self, descriptor: TaskDescriptor) {
        self.task_order.push(descriptor.kind);
    }
}

fn contract_violation(message: &str) -> SafeError {
    SafeError::new(SafeErrorCode::ContractViolation, message.to_string())
}

/// The table-driven Host actor.
pub struct Host<'a> {
    tasks: &'a mut dyn HostTasks,
    clock: &'a dyn HostClock,
    io: &'a mut dyn HostIo,
    config: HostConfig,
}

impl<'a> Host<'a> {
    pub fn new(
        tasks: &'a mut dyn HostTasks,
        clock: &'a dyn HostClock,
        io: &'a mut dyn HostIo,
        config: HostConfig,
    ) -> Self {
        Self {
            tasks,
            clock,
            io,
            config,
        }
    }

    /// Run exactly one exclusive command and end after output success/failure.
    pub fn run(&mut self, request: HostRequest) -> HostOutcome {
        let now = self.clock.now();
        let mut state = RunState::new(now);
        match request.command {
            HostCommand::Bind => self.run_bind(&request, &mut state),
            HostCommand::View => self.run_view(&request, &mut state),
            HostCommand::Unbind => self.run_unbind(&request, &mut state),
            HostCommand::Query => self.run_query(&request, &mut state),
        }
    }

    fn run_bind(&mut self, request: &HostRequest, state: &mut RunState) -> HostOutcome {
        state.acquire("binding-task");
        let candidate = match self.io.read_address() {
            ProcessResult::Completed(candidate) => candidate,
            other => {
                let error = process_result_error(&other).cloned().unwrap_or_else(|| {
                    SafeError::new(
                        SafeErrorCode::InvalidInput,
                        "public address input is required",
                    )
                });
                let report = self.binding_report(
                    CommandKind::Bind,
                    &request.scope,
                    Binding::unbound(Revision::INITIAL),
                    Completeness::Error,
                    vec![issue_from_safe_error(&error)],
                    state,
                );
                return self.finish_output(request, report, state);
            }
        };

        let validated = self.call_validate(candidate, state);
        let wallet = match validated {
            ProcessResult::Completed(wallet) => wallet,
            other => {
                let error = process_result_error(&other).cloned().unwrap_or_else(|| {
                    contract_violation("address validation task returned no terminal answer")
                });
                let report = self.binding_report(
                    CommandKind::Bind,
                    &request.scope,
                    Binding::unbound(Revision::INITIAL),
                    Completeness::Error,
                    vec![issue_from_safe_error(&error)],
                    state,
                );
                return self.finish_output(request, report, state);
            }
        };

        let read_result = self.call_read_binding(&request.scope, state);
        if let ProcessResult::Completed(binding) = &read_result {
            state.known_binding = Some(binding.clone());
        }
        let decision = self.tasks.decide_binding(
            request.scope.clone(),
            BindingIntent::Bind(wallet),
            read_result,
        );
        self.continue_binding(request, CommandKind::Bind, decision, state)
    }

    fn run_view(&mut self, request: &HostRequest, state: &mut RunState) -> HostOutcome {
        state.acquire("binding-task");
        let read_result = self.call_read_binding(&request.scope, state);
        if let ProcessResult::Completed(binding) = &read_result {
            state.known_binding = Some(binding.clone());
        }
        let (binding, status, issues) = match read_result {
            ProcessResult::Completed(binding) => (binding, Completeness::Complete, Vec::new()),
            other => {
                let error = process_result_error(&other).cloned().unwrap_or_else(|| {
                    contract_violation("binding read task returned no terminal answer")
                });
                (
                    Binding::unbound(Revision::INITIAL),
                    Completeness::Error,
                    vec![issue_from_safe_error(&error)],
                )
            }
        };
        let report = self.binding_report(
            CommandKind::ViewBinding,
            &request.scope,
            binding,
            status,
            issues,
            state,
        );
        self.finish_output(request, report, state)
    }

    fn run_unbind(&mut self, request: &HostRequest, state: &mut RunState) -> HostOutcome {
        state.acquire("binding-task");
        let read_result = self.call_read_binding(&request.scope, state);
        if let ProcessResult::Completed(binding) = &read_result {
            state.known_binding = Some(binding.clone());
        }
        let decision =
            self.tasks
                .decide_binding(request.scope.clone(), BindingIntent::Unbind, read_result);
        self.continue_binding(request, CommandKind::Unbind, decision, state)
    }

    fn continue_binding(
        &mut self,
        request: &HostRequest,
        mut command: CommandKind,
        decision: BindingDecision,
        state: &mut RunState,
    ) -> HostOutcome {
        match decision {
            BindingDecision::Rejected(error) | BindingDecision::SettingError(error) => {
                let report = self.binding_report(
                    command,
                    &request.scope,
                    Binding::unbound(Revision::INITIAL),
                    Completeness::Error,
                    vec![issue_from_safe_error(&error)],
                    state,
                );
                self.finish_output(request, report, state)
            }
            BindingDecision::Current(binding) => {
                let report = self.binding_report(
                    command,
                    &request.scope,
                    binding,
                    Completeness::Complete,
                    Vec::new(),
                    state,
                );
                self.finish_output(request, report, state)
            }
            BindingDecision::AwaitConfirmation(pending) => {
                if pending.confirmation.scope != request.scope {
                    let error = contract_violation(
                        "confirmation request scope did not match the invocation scope",
                    );
                    state.contract_errors.push(error.clone());
                    let report = self.binding_report(
                        command,
                        &request.scope,
                        Binding::unbound(Revision::INITIAL),
                        Completeness::Error,
                        vec![issue_from_safe_error(&error)],
                        state,
                    );
                    return self.finish_output(request, report, state);
                }
                command = CommandKind::Rebind;
                let confirmation = self.call_confirm_rebind(&pending.confirmation, state);
                let answered = self.tasks.answer_confirmation(&pending, confirmation);
                self.continue_binding(request, command, answered, state)
            }
            BindingDecision::SubmitProposal(proposal) => {
                self.submit_proposal(request, command, proposal, state)
            }
        }
    }

    fn submit_proposal(
        &mut self,
        request: &HostRequest,
        command: CommandKind,
        proposal: ConditionalWriteProposal,
        state: &mut RunState,
    ) -> HostOutcome {
        let contract_ok = proposal.scope == request.scope
            && state
                .known_binding
                .as_ref()
                .is_some_and(|binding| binding.revision == proposal.expected_revision);
        if !contract_ok {
            let error = contract_violation(
                "setting change proposal did not match the invocation scope or known revision",
            );
            state.contract_errors.push(error.clone());
            let binding = self.known_binding_or_unbound(request, state);
            let report = self.binding_report(
                command,
                &request.scope,
                binding,
                Completeness::Error,
                vec![issue_from_safe_error(&error)],
                state,
            );
            return self.finish_output(request, report, state);
        }

        let derived_binding = Binding {
            revision: proposal.expected_revision,
            state: match &proposal.change {
                BindingChange::Set(wallet) => BindingState::Bound(wallet.clone()),
                BindingChange::Clear => BindingState::Cleared,
            },
        };
        let previous_binding = state.known_binding.clone().unwrap_or(derived_binding);
        let result = self.call_store_binding(proposal.clone(), state);
        state.store_write = Some(result.clone());

        let (binding, status, issues) = match result {
            StoreWriteResult::Applied(revision) => {
                let binding = match &proposal.change {
                    BindingChange::Set(wallet) => Binding::bound(revision, wallet.clone()),
                    BindingChange::Clear => Binding::cleared(revision),
                };
                (binding, Completeness::Complete, Vec::new())
            }
            StoreWriteResult::Conflict(conflict) => {
                let error = SafeError::new(
                    SafeErrorCode::WriteConflict,
                    format!(
                        "local binding setting revision changed from {} to {} before the write",
                        conflict.expected, conflict.actual
                    ),
                );
                let reread = self.call_read_binding(&request.scope, state);
                let binding = match reread {
                    ProcessResult::Completed(binding) => {
                        state.known_binding = Some(binding.clone());
                        binding
                    }
                    _ => previous_binding,
                };
                (
                    binding,
                    Completeness::Error,
                    vec![issue_from_safe_error(&error)],
                )
            }
            StoreWriteResult::NotSubmitted(error) => (
                previous_binding,
                Completeness::Error,
                vec![issue_from_safe_error(&error)],
            ),
            StoreWriteResult::Uncertain(error) => {
                let reread = self.call_read_binding(&request.scope, state);
                let binding = match reread {
                    ProcessResult::Completed(binding) => {
                        state.known_binding = Some(binding.clone());
                        binding
                    }
                    _ => previous_binding,
                };
                (
                    binding,
                    Completeness::Error,
                    vec![issue_from_safe_error(&error)],
                )
            }
        };
        let report = self.binding_report(command, &request.scope, binding, status, issues, state);
        self.finish_output(request, report, state)
    }

    fn known_binding_or_unbound(&self, _request: &HostRequest, state: &RunState) -> Binding {
        state
            .known_binding
            .clone()
            .unwrap_or_else(|| Binding::unbound(Revision::INITIAL))
    }

    fn binding_report(
        &self,
        command: CommandKind,
        scope: &Scope,
        binding: Binding,
        status: Completeness,
        issues: Vec<Issue>,
        state: &RunState,
    ) -> Report {
        Report {
            schema_version: FormatVersion::new(JSON_SCHEMA_VERSION),
            command,
            binding,
            scope: Some(scope.clone()),
            target: None,
            observed_at: state.now,
            slot_range: None,
            scope_version: self.config.page_version.clone(),
            status,
            coverage: Coverage {
                sections: Vec::new(),
                accounts: Vec::new(),
                conflicts: Vec::new(),
                slot_range: None,
            },
            groups: Vec::new(),
            positions: Vec::new(),
            issues,
        }
    }

    fn query_error_report(
        &self,
        scope: &Scope,
        binding: Binding,
        target: Option<QueryTarget>,
        error: &SafeError,
        next_step: &str,
        state: &RunState,
    ) -> Report {
        let mut issue = issue_from_safe_error(error);
        if !next_step.is_empty() {
            issue.next_step = next_step.to_string();
        }
        Report {
            schema_version: FormatVersion::new(JSON_SCHEMA_VERSION),
            command: CommandKind::Query,
            binding,
            scope: Some(scope.clone()),
            target,
            observed_at: state.now,
            slot_range: None,
            scope_version: self.config.page_version.clone(),
            status: Completeness::Error,
            coverage: Coverage {
                sections: Vec::new(),
                accounts: Vec::new(),
                conflicts: Vec::new(),
                slot_range: None,
            },
            groups: Vec::new(),
            positions: Vec::new(),
            issues: vec![issue],
        }
    }

    fn finish_output(
        &mut self,
        request: &HostRequest,
        report: Report,
        state: &mut RunState,
    ) -> HostOutcome {
        state.report = Some(report.clone());
        state.acquire("output-task");
        let output = self.call_project_output(report, request.mode, state);
        let rendered = match output {
            ProcessResult::Completed(rendered) => rendered,
            other => {
                if let Some(error) = process_result_error(&other).cloned() {
                    state.contract_errors.push(error);
                }
                state.release_all();
                return HostOutcome::from_state(state, HostStatus::OutputFailed);
            }
        };
        state.rendered = Some(rendered.clone());
        match self.io.write_output(&rendered) {
            ProcessResult::Completed(()) => {
                state.output_written = true;
                state.release_all();
                HostOutcome::from_state(state, HostStatus::Reported)
            }
            other => {
                if let Some(error) = process_result_error(&other).cloned() {
                    state.contract_errors.push(error);
                }
                state.release_all();
                HostOutcome::from_state(state, HostStatus::OutputFailed)
            }
        }
    }

    fn run_query(&mut self, request: &HostRequest, state: &mut RunState) -> HostOutcome {
        state.acquire("query-task");
        let binding_result = self.call_read_binding(&request.scope, state);
        if let ProcessResult::Completed(binding) = &binding_result {
            state.known_binding = Some(binding.clone());
        }
        let binding_for_report = binding_result
            .as_completed_binding()
            .unwrap_or_else(|| Binding::unbound(Revision::INITIAL));
        let start = QueryStart {
            scope: request.scope.clone(),
            request_id: request.request_id.clone(),
            page_version: self.config.page_version.clone(),
            read_started_at: state.now,
            binding_result,
        };
        let start_outcome = start_query(start, self.config.query_plan.clone());
        let mut session = match start_outcome {
            StartOutcome::Unbound(error) => {
                let report = self.query_error_report(
                    &request.scope,
                    binding_for_report,
                    None,
                    &error,
                    "bind a public address first",
                    state,
                );
                return self.finish_output(request, report, state);
            }
            StartOutcome::SettingError(error) => {
                let report = self.query_error_report(
                    &request.scope,
                    Binding::unbound(Revision::INITIAL),
                    None,
                    &error,
                    "verify the local binding setting and retry",
                    state,
                );
                return self.finish_output(request, report, state);
            }
            StartOutcome::Started(session) => *session,
        };

        loop {
            if self.io.cancel_requested() {
                session.cancel();
                state
                    .contract_errors
                    .extend(session.contract_errors().iter().cloned());
                state.release_all();
                return HostOutcome::from_state(state, HostStatus::Cancelled);
            }
            for intruder in self.tasks.take_intruding_replies() {
                let message = match intruder.kind {
                    TaskKind::CollectPortfolio
                    | TaskKind::CollectKlend
                    | TaskKind::CollectMetrics => {
                        "external query result arrived outside a Host dispatch and was ignored"
                    }
                    _ => "external result type is not a dispatched query task and was ignored",
                };
                state.contract_errors.push(contract_violation(message));
            }

            let dispatches = session.take_dispatches();
            if dispatches.is_empty() {
                if let Some(terminal) = session.terminal().cloned() {
                    state
                        .contract_errors
                        .extend(session.contract_errors().iter().cloned());
                    match terminal {
                        QueryTerminal::Complete(report)
                        | QueryTerminal::Partial(report)
                        | QueryTerminal::Error(report) => {
                            return self.finish_output(request, report, state);
                        }
                        QueryTerminal::Cancelled => {
                            state.release_all();
                            return HostOutcome::from_state(state, HostStatus::Cancelled);
                        }
                    }
                }
                let error =
                    contract_violation("query task has no pending dispatch and no terminal report");
                state.contract_errors.push(error.clone());
                let target = session.target().clone();
                let binding = Binding::bound(target.binding_revision, target.wallet.clone());
                let report = self.query_error_report(
                    &request.scope,
                    binding,
                    Some(target),
                    &error,
                    "discard the stalled query and retry",
                    state,
                );
                state
                    .contract_errors
                    .extend(session.contract_errors().iter().cloned());
                return self.finish_output(request, report, state);
            }

            for dispatch in dispatches {
                if self.io.cancel_requested() {
                    session.cancel();
                    state
                        .contract_errors
                        .extend(session.contract_errors().iter().cloned());
                    state.release_all();
                    return HostOutcome::from_state(state, HostStatus::Cancelled);
                }
                let reply = match self.execute_dispatch(&dispatch, state) {
                    Ok(reply) => reply,
                    Err(error) => {
                        state.contract_errors.push(error.clone());
                        let target = session.target().clone();
                        let binding =
                            Binding::bound(target.binding_revision, target.wallet.clone());
                        let report = self.query_error_report(
                            &request.scope,
                            binding,
                            Some(target),
                            &error,
                            "discard the mismatched task result and retry",
                            state,
                        );
                        state
                            .contract_errors
                            .extend(session.contract_errors().iter().cloned());
                        return self.finish_output(request, report, state);
                    }
                };
                let disposition = session.accept_reply(reply);
                if disposition != ReplyDisposition::Accepted {
                    let error = contract_violation(
                        "query task result did not match the dispatched contract",
                    );
                    state.contract_errors.push(error.clone());
                    let target = session.target().clone();
                    let binding = Binding::bound(target.binding_revision, target.wallet.clone());
                    let report = self.query_error_report(
                        &request.scope,
                        binding,
                        Some(target),
                        &error,
                        "discard the mismatched task result and retry",
                        state,
                    );
                    state
                        .contract_errors
                        .extend(session.contract_errors().iter().cloned());
                    return self.finish_output(request, report, state);
                }
            }
        }
    }

    fn execute_dispatch(
        &mut self,
        dispatch: &QueryDispatch,
        state: &mut RunState,
    ) -> Result<QueryReply, SafeError> {
        match dispatch {
            QueryDispatch::Portfolio(request) => {
                let task = CollectPortfolioTask::descriptor();
                ensure_read_only(task)?;
                state.acquire("external:collect_portfolio");
                state.record_task(task);
                let evidence = self.tasks.collect_portfolio(task, request.clone());
                state.release_top();
                if evidence.source.origin != SourceOrigin::PortfolioApi {
                    return Err(contract_violation(
                        "portfolio task returned evidence from an unexpected source type",
                    ));
                }
                Ok(QueryReply::evidence(TaskKind::CollectPortfolio, evidence))
            }
            QueryDispatch::Klend(request) => {
                let task = CollectKlendTask::descriptor();
                ensure_read_only(task)?;
                state.acquire("external:collect_klend");
                state.record_task(task);
                let evidence = self.tasks.collect_klend(task, request.clone());
                state.release_top();
                if evidence.source.origin != SourceOrigin::KlendProgram {
                    return Err(contract_violation(
                        "KLend task returned evidence from an unexpected source type",
                    ));
                }
                Ok(QueryReply::evidence(TaskKind::CollectKlend, evidence))
            }
            QueryDispatch::Metrics { key, request } => {
                let task = CollectMetricsTask::descriptor();
                ensure_read_only(task)?;
                state.acquire("external:collect_metrics");
                state.record_task(task);
                let evidence = self.tasks.collect_metrics(task, request.clone());
                state.release_top();
                if evidence.source.origin != SourceOrigin::MetricsApi {
                    return Err(contract_violation(
                        "metrics task returned evidence from an unexpected source type",
                    ));
                }
                Ok(QueryReply::metrics(key.clone(), evidence))
            }
        }
    }

    fn call_validate(
        &mut self,
        candidate: AddressCandidate,
        state: &mut RunState,
    ) -> ProcessResult<WalletAddress> {
        let task = ValidateAddressTask::descriptor();
        if let Err(error) = ensure_read_only(task) {
            state.contract_errors.push(error.clone());
            return ProcessResult::Failed(error);
        }
        state.record_task(task);
        self.tasks.validate_address(task, candidate)
    }

    fn call_read_binding(&mut self, scope: &Scope, state: &mut RunState) -> ProcessResult<Binding> {
        let task = ReadBindingTask::descriptor();
        if let Err(error) = ensure_read_only(task) {
            state.contract_errors.push(error.clone());
            return ProcessResult::Failed(error);
        }
        state.record_task(task);
        self.tasks.read_binding(task, scope.clone())
    }

    fn call_confirm_rebind(
        &mut self,
        confirmation: &RebindConfirmation,
        state: &mut RunState,
    ) -> ProcessResult<ConfirmationOutcome> {
        let task = ConfirmRebindTask::descriptor();
        if let Err(error) = ensure_read_only(task) {
            state.contract_errors.push(error.clone());
            return ProcessResult::Failed(error);
        }
        state.record_task(task);
        self.tasks.confirm_rebind(task, confirmation.clone())
    }

    fn call_store_binding(
        &mut self,
        proposal: ConditionalWriteProposal,
        state: &mut RunState,
    ) -> StoreWriteResult {
        let task = StoreBindingTask::descriptor();
        if task.authority != WriteAuthority::HostExclusiveSharedWrite
            || task.kind != TaskKind::StoreBinding
        {
            let error = contract_violation("store task declaration lacks shared write authority");
            state.contract_errors.push(error.clone());
            return StoreWriteResult::NotSubmitted(error);
        }
        state.acquire("setting-write");
        state.record_task(task);
        let result = self.tasks.store_binding(task, proposal);
        state.release_top();
        result
    }

    fn call_project_output(
        &mut self,
        report: Report,
        mode: OutputMode,
        state: &mut RunState,
    ) -> ProcessResult<RenderedOutput> {
        let task = ProjectOutputTask::descriptor();
        if let Err(error) = ensure_read_only(task) {
            state.contract_errors.push(error.clone());
            return ProcessResult::Failed(error);
        }
        state.record_task(task);
        self.tasks
            .project_output(task, OutputRequest { report, mode })
    }
}

trait ProcessResultBinding {
    fn as_completed_binding(&self) -> Option<Binding>;
}

impl ProcessResultBinding for ProcessResult<Binding> {
    fn as_completed_binding(&self) -> Option<Binding> {
        match self {
            ProcessResult::Completed(binding) => Some(binding.clone()),
            _ => None,
        }
    }
}

fn ensure_read_only(task: TaskDescriptor) -> Result<(), SafeError> {
    if task.authority == WriteAuthority::HostExclusiveSharedWrite
        || task.kind == TaskKind::StoreBinding
    {
        return Err(contract_violation(
            "non-store task declaration attempted to use shared write authority",
        ));
    }
    Ok(())
}

fn issue_from_safe_error(error: &SafeError) -> Issue {
    let (code, retryable, next_step) = match error.code {
        SafeErrorCode::InvalidInput
        | SafeErrorCode::SensitiveInput
        | SafeErrorCode::NotConfirmed => (
            IssueCode::InvalidInput,
            false,
            "provide a valid Solana Base58 public address (32 bytes); never enter a secret key",
        ),
        SafeErrorCode::SettingUnreadable => (
            IssueCode::SettingUnreadable,
            false,
            "verify the local binding setting file and permissions",
        ),
        SafeErrorCode::SettingInvalidVersion => (
            IssueCode::SettingInvalidVersion,
            false,
            "keep the file intact and use a supported configuration version",
        ),
        SafeErrorCode::SettingCorrupt => (
            IssueCode::SettingCorrupt,
            false,
            "keep the file intact and verify the binding setting content",
        ),
        SafeErrorCode::Unbound => (IssueCode::Unbound, false, "bind a public address first"),
        SafeErrorCode::WriteConflict => (
            IssueCode::WriteConflict,
            true,
            "view the current binding and confirm the change again",
        ),
        SafeErrorCode::WriteNotSubmitted => (
            IssueCode::WriteNotSubmitted,
            true,
            "check the local binding setting before retrying",
        ),
        SafeErrorCode::WriteUncertain => (
            IssueCode::WriteUncertain,
            false,
            "check the local binding setting before retrying; do not assume old or new value",
        ),
        SafeErrorCode::UnsupportedSource => (
            IssueCode::UnsupportedNetwork,
            false,
            "verify the network/source mapping",
        ),
        SafeErrorCode::SourceFailed => (IssueCode::SourceFailed, true, "retry the query"),
        SafeErrorCode::TimedOut => (IssueCode::Timeout, true, "retry the query"),
        SafeErrorCode::PendingVerification => (
            IssueCode::PendingVerification,
            false,
            "verify the field definition against a dated frontend sample",
        ),
        SafeErrorCode::ContractViolation | SafeErrorCode::OutputFailed => (
            IssueCode::ContractViolation,
            false,
            "discard the mismatched task result and retry",
        ),
    };
    Issue {
        code,
        affected: vec![AffectedItem::All],
        reason: error.message.clone(),
        next_step: next_step.to_string(),
        retryable,
    }
}
