//! Host-facing binding task session.
//!
//! The session owns all local binding state (known revision, pending rebind,
//! proposal validation and store-outcome report mapping). The Host only sends
//! one declared input at a time and receives a [`BindingTaskOutcome`] class;
//! every branch deciding the next step or report is in this component, never
//! in the Host.

use crate::binding::{
    BindingDecision, BindingIntent, PendingRebind, answer_confirmation, decide_binding,
};
use crate::results::{issue_from_safe_error, process_result_error};
use kamino_agent_component_task_contract::contracts::{TaskContract, TaskKind, WriteAuthority};
use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::JSON_SCHEMA_VERSION;
use kamino_agent_data::shapes::*;

pub use crate::binding::binding_flow;

/// Which read-only binding command the Host routed here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingTaskRequest {
    Bind,
    View,
    Unbind,
}

/// Values the Host injects once when starting a binding task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingTaskStart {
    pub scope: Scope,
    pub request: BindingTaskRequest,
    pub observed_at: Timestamp,
    pub page_version: PageVersion,
}

/// One declared input event handed to the binding task machine.
#[derive(Debug)]
pub enum BindingTaskInput {
    Start(BindingTaskStart),
    AddressInput(ProcessResult<AddressCandidate>),
    Validation(ProcessResult<WalletAddress>),
    Read(ProcessResult<Binding>),
    Confirmation(ProcessResult<ConfirmationOutcome>),
    Store(StoreWriteResult),
    Reread(ProcessResult<Binding>),
}

/// Report plus host-visible contract error list and the store result when a
/// conditional write was attempted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingTaskReport {
    pub report: Report,
    pub contract_errors: Vec<SafeError>,
    pub store_write: Option<StoreWriteResult>,
}

/// Declared outcome class returned to the Host after each input.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum BindingTaskOutcome {
    AddressInputRequired,
    AddressValidationRequired(AddressCandidate),
    BindingReadRequired,
    ConfirmationRequired(RebindConfirmation),
    StoreRequired(ConditionalWriteProposal),
    BindingRereadRequired,
    ReportReady(BindingTaskReport),
}

#[derive(Debug, Clone)]
struct RereadContext {
    command: CommandKind,
    error: SafeError,
    previous_binding: Binding,
}

/// Stateful binding task machine owned by the component layer.
#[derive(Debug, Clone)]
pub struct BindingTaskSession {
    started: bool,
    scope: Scope,
    request: BindingTaskRequest,
    observed_at: Timestamp,
    page_version: PageVersion,
    command: CommandKind,
    intent: Option<BindingIntent>,
    pending: Option<PendingRebind>,
    proposals: Option<ConditionalWriteProposal>,
    reread: Option<RereadContext>,
    known_binding: Option<Binding>,
    store_write: Option<StoreWriteResult>,
    contract_errors: Vec<SafeError>,
}

impl BindingTaskSession {
    pub fn new() -> Self {
        Self {
            started: false,
            scope: Scope::new(String::new(), Network::MainnetBeta),
            request: BindingTaskRequest::View,
            observed_at: Timestamp::from_millis(0),
            page_version: PageVersion::new(""),
            command: CommandKind::Bind,
            intent: None,
            pending: None,
            proposals: None,
            reread: None,
            known_binding: None,
            store_write: None,
            contract_errors: Vec::new(),
        }
    }

    /// Advance the binding task with one declared input and return its outcome
    /// class for the Host table lookup.
    pub fn advance(&mut self, input: BindingTaskInput) -> BindingTaskOutcome {
        match input {
            BindingTaskInput::Start(start) => self.start(start),
            BindingTaskInput::AddressInput(result) => self.on_address_input(result),
            BindingTaskInput::Validation(result) => self.on_validation(result),
            BindingTaskInput::Read(result) => self.on_read(result),
            BindingTaskInput::Confirmation(result) => self.on_confirmation(result),
            BindingTaskInput::Store(result) => self.on_store(result),
            BindingTaskInput::Reread(result) => self.on_reread(result),
        }
    }

    fn start(&mut self, start: BindingTaskStart) -> BindingTaskOutcome {
        self.started = true;
        self.scope = start.scope;
        self.request = start.request;
        self.observed_at = start.observed_at;
        self.page_version = start.page_version;
        self.intent = None;
        self.pending = None;
        self.proposals = None;
        self.reread = None;
        self.known_binding = None;
        self.store_write = None;
        self.contract_errors.clear();
        self.command = match start.request {
            BindingTaskRequest::Bind => CommandKind::Bind,
            BindingTaskRequest::View => CommandKind::ViewBinding,
            BindingTaskRequest::Unbind => CommandKind::Unbind,
        };
        match start.request {
            BindingTaskRequest::Bind => BindingTaskOutcome::AddressInputRequired,
            BindingTaskRequest::View | BindingTaskRequest::Unbind => {
                BindingTaskOutcome::BindingReadRequired
            }
        }
    }

    fn on_address_input(&mut self, result: ProcessResult<AddressCandidate>) -> BindingTaskOutcome {
        match result {
            ProcessResult::Completed(candidate) => {
                BindingTaskOutcome::AddressValidationRequired(candidate)
            }
            other => {
                let error = process_result_error(&other).cloned().unwrap_or_else(|| {
                    SafeError::new(
                        SafeErrorCode::InvalidInput,
                        "public address input is required",
                    )
                });
                self.report_ready(
                    CommandKind::Bind,
                    Binding::unbound(Revision::INITIAL),
                    Completeness::Error,
                    vec![issue_from_safe_error(&error)],
                )
            }
        }
    }

    fn on_validation(&mut self, result: ProcessResult<WalletAddress>) -> BindingTaskOutcome {
        match result {
            ProcessResult::Completed(wallet) => {
                self.intent = Some(BindingIntent::Bind(wallet));
                BindingTaskOutcome::BindingReadRequired
            }
            other => {
                let error = process_result_error(&other).cloned().unwrap_or_else(|| {
                    contract_violation("address validation task returned no terminal answer")
                });
                self.report_ready(
                    CommandKind::Bind,
                    Binding::unbound(Revision::INITIAL),
                    Completeness::Error,
                    vec![issue_from_safe_error(&error)],
                )
            }
        }
    }

    fn on_read(&mut self, result: ProcessResult<Binding>) -> BindingTaskOutcome {
        if let ProcessResult::Completed(binding) = &result {
            self.known_binding = Some(binding.clone());
        }
        let intent = match &self.request {
            BindingTaskRequest::Bind => match &self.intent {
                Some(intent) => intent.clone(),
                None => {
                    let error = contract_violation(
                        "binding read arrived before a validated public address",
                    );
                    self.contract_errors.push(error.clone());
                    let command = self.command;
                    return self.report_ready(
                        command,
                        Binding::unbound(Revision::INITIAL),
                        Completeness::Error,
                        vec![issue_from_safe_error(&error)],
                    );
                }
            },
            BindingTaskRequest::View => BindingIntent::View,
            BindingTaskRequest::Unbind => BindingIntent::Unbind,
        };
        let decision = decide_binding(self.scope.clone(), intent, result);
        self.continue_decision(decision)
    }

    fn on_confirmation(
        &mut self,
        result: ProcessResult<ConfirmationOutcome>,
    ) -> BindingTaskOutcome {
        let Some(pending) = self.pending.clone() else {
            let error = contract_violation("confirmation arrived without a pending rebound");
            self.contract_errors.push(error.clone());
            let command = self.command;
            return self.report_ready(
                command,
                Binding::unbound(Revision::INITIAL),
                Completeness::Error,
                vec![issue_from_safe_error(&error)],
            );
        };
        let decision = answer_confirmation(&pending, result);
        self.continue_decision(decision)
    }

    fn continue_decision(&mut self, decision: BindingDecision) -> BindingTaskOutcome {
        match decision {
            BindingDecision::Rejected(error) | BindingDecision::SettingError(error) => {
                let command = self.command;
                self.report_ready(
                    command,
                    Binding::unbound(Revision::INITIAL),
                    Completeness::Error,
                    vec![issue_from_safe_error(&error)],
                )
            }
            BindingDecision::Current(binding) => {
                let command = self.command;
                self.report_ready(command, binding, Completeness::Complete, Vec::new())
            }
            BindingDecision::AwaitConfirmation(pending) => {
                if pending.confirmation.scope != self.scope {
                    let error = contract_violation(
                        "confirmation request scope did not match the invocation scope",
                    );
                    self.contract_errors.push(error.clone());
                    let command = self.command;
                    return self.report_ready(
                        command,
                        Binding::unbound(Revision::INITIAL),
                        Completeness::Error,
                        vec![issue_from_safe_error(&error)],
                    );
                }
                self.pending = Some(pending.clone());
                self.command = CommandKind::Rebind;
                BindingTaskOutcome::ConfirmationRequired(pending.confirmation)
            }
            BindingDecision::SubmitProposal(proposal) => self.submit_proposal(proposal),
        }
    }

    fn submit_proposal(&mut self, proposal: ConditionalWriteProposal) -> BindingTaskOutcome {
        let contract_ok = proposal.scope == self.scope
            && self
                .known_binding
                .as_ref()
                .is_some_and(|binding| binding.revision == proposal.expected_revision);
        if !contract_ok {
            let error = contract_violation(
                "setting change proposal did not match the invocation scope or known revision",
            );
            self.contract_errors.push(error.clone());
            let command = self.command;
            let binding = self
                .known_binding
                .clone()
                .unwrap_or_else(|| Binding::unbound(Revision::INITIAL));
            return self.report_ready(
                command,
                binding,
                Completeness::Error,
                vec![issue_from_safe_error(&error)],
            );
        }
        self.proposals = Some(proposal.clone());
        BindingTaskOutcome::StoreRequired(proposal)
    }

    fn on_store(&mut self, result: StoreWriteResult) -> BindingTaskOutcome {
        self.store_write = Some(result.clone());
        let Some(proposal) = self.proposals.clone() else {
            let error =
                contract_violation("store result arrived without a conditional write proposal");
            self.contract_errors.push(error.clone());
            let command = self.command;
            return self.report_ready(
                command,
                Binding::unbound(Revision::INITIAL),
                Completeness::Error,
                vec![issue_from_safe_error(&error)],
            );
        };
        let derived_binding = Binding {
            revision: proposal.expected_revision,
            state: match &proposal.change {
                BindingChange::Set(wallet) => BindingState::Bound(wallet.clone()),
                BindingChange::Clear => BindingState::Cleared,
            },
        };
        let previous_binding = self
            .known_binding
            .clone()
            .unwrap_or_else(|| derived_binding.clone());
        let command = self.command;
        match result {
            StoreWriteResult::Applied(revision) => {
                let binding = match &proposal.change {
                    BindingChange::Set(wallet) => Binding::bound(revision, wallet.clone()),
                    BindingChange::Clear => Binding::cleared(revision),
                };
                self.known_binding = Some(binding.clone());
                self.report_ready(command, binding, Completeness::Complete, Vec::new())
            }
            StoreWriteResult::Conflict(conflict) => {
                let error = SafeError::new(
                    SafeErrorCode::WriteConflict,
                    format!(
                        "local binding setting revision changed from {} to {} before the write",
                        conflict.expected, conflict.actual
                    ),
                );
                self.reread = Some(RereadContext {
                    command,
                    error,
                    previous_binding,
                });
                BindingTaskOutcome::BindingRereadRequired
            }
            StoreWriteResult::NotSubmitted(error) => self.report_ready(
                command,
                previous_binding,
                Completeness::Error,
                vec![issue_from_safe_error(&error)],
            ),
            StoreWriteResult::Uncertain(error) => {
                self.reread = Some(RereadContext {
                    command,
                    error,
                    previous_binding,
                });
                BindingTaskOutcome::BindingRereadRequired
            }
        }
    }

    fn on_reread(&mut self, result: ProcessResult<Binding>) -> BindingTaskOutcome {
        let Some(context) = self.reread.take() else {
            let error = contract_violation("binding reread arrived without a pending store result");
            self.contract_errors.push(error.clone());
            let command = self.command;
            return self.report_ready(
                command,
                Binding::unbound(Revision::INITIAL),
                Completeness::Error,
                vec![issue_from_safe_error(&error)],
            );
        };
        let binding = match result {
            ProcessResult::Completed(binding) => {
                self.known_binding = Some(binding.clone());
                binding
            }
            ProcessResult::Refused(_)
            | ProcessResult::Unavailable(_)
            | ProcessResult::Failed(_) => context.previous_binding,
        };
        self.report_ready(
            context.command,
            binding,
            Completeness::Error,
            vec![issue_from_safe_error(&context.error)],
        )
    }

    fn report_ready(
        &self,
        command: CommandKind,
        binding: Binding,
        status: Completeness,
        issues: Vec<Issue>,
    ) -> BindingTaskOutcome {
        BindingTaskOutcome::ReportReady(BindingTaskReport {
            report: Report {
                schema_version: FormatVersion::new(JSON_SCHEMA_VERSION),
                command,
                binding,
                scope: Some(self.scope.clone()),
                target: None,
                observed_at: self.observed_at,
                slot_range: None,
                scope_version: self.page_version.clone(),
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
            },
            contract_errors: self.contract_errors.clone(),
            store_write: self.store_write.clone(),
        })
    }
}

impl Default for BindingTaskSession {
    fn default() -> Self {
        Self::new()
    }
}

fn contract_violation(message: &str) -> SafeError {
    SafeError::new(SafeErrorCode::ContractViolation, message.to_string())
}

/// Component task wrapper for one raw public-address validation. The Host
/// dispatches this as the declared ValidateAddressTask and receives only the
/// process result class; the judgement lives in the component.
pub struct AddressValidationTask;

impl AddressValidationTask {
    pub fn run(candidate: AddressCandidate) -> ProcessResult<WalletAddress> {
        crate::binding::validate_public_address(candidate)
    }
}

/// Component binding task machine invoked by the Host by value. The Host
/// passes declared inputs and receives only the component outcome class; all
/// binding decisions, proposal checks and report mapping stay in the component
/// table.
pub struct BindingTask;
impl TaskContract for BindingTask {
    type Input = BindingTaskInput;
    type Output = BindingTaskOutcome;
    const KIND: TaskKind = TaskKind::BindingTask;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}
