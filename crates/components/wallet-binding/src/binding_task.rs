//! Host-facing binding task session.
//!
//! The session owns all local binding state (known revision, pending rebind,
//! proposal validation and store-outcome report mapping). The Host only sends
//! one declared input at a time and receives a [`BindingTaskOutcome`] class;
//! every branch deciding the next step or report is in this component, never
//! in the Host.
//!
//! Bind advances through the closed [`bind_flow`] machine (Input -> Validate
//! -> Read -> Confirm -> Commit -> Reread) and ends in one of its typed
//! result states. View has its own closed read-only [`view_flow`] machine
//! (`Requested` -> `Read` -> `Found` / `Unbound` / `SettingUnreadable`) and
//! no write or commit permit; Unbind still uses the shared [`binding_flow`]
//! read decision until its own operation machine is split out.

use crate::address::{ValidateAddressOutcome, ValidateAddressRefusal};
use crate::binding::{
    BindReadClass, BindingDecision, BindingIntent, ViewReadClass, classify_bind_read,
    classify_view_read, decide_binding,
};
use crate::results::{binding_report, issue_from_safe_error, process_result_error};
use uniclaviger_data::contracts::*;
use uniclaviger_data::shapes::*;

pub use crate::binding::bind_flow;
pub use crate::binding::binding_flow;
pub use crate::binding::view_flow;

/// Which read-only binding command the Host routed here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingTaskRequest {
    Bind,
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
    Validation(ValidateAddressOutcome),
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

/// A verified rebind waiting for explicit confirmation. The old revision is
/// retained so a stale confirmation can only produce a proposal that the store
/// will reject as a conflict if a newer write landed in the meantime.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingBind {
    confirmation: RebindConfirmation,
    expected_revision: Revision,
}

impl PendingBind {
    /// Proposal produced only after explicit confirmation.
    fn proposal(&self) -> ConditionalWriteProposal {
        ConditionalWriteProposal {
            scope: self.confirmation.scope.clone(),
            expected_revision: self.expected_revision,
            change: BindingChange::Set(self.confirmation.proposed.clone()),
        }
    }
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
    bind_state: bind_flow::State,
    bind_wallet: Option<WalletAddress>,
    intent: Option<BindingIntent>,
    pending: Option<PendingBind>,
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
            request: BindingTaskRequest::Bind,
            observed_at: Timestamp::from_millis(0),
            page_version: PageVersion::new(""),
            command: CommandKind::Bind,
            bind_state: bind_flow::State::Input,
            bind_wallet: None,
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

    /// Apply one declared Bind machine event. Returns false when the cell is
    /// an explicit reject, so the caller reports a contract violation without
    /// a silent self-loop.
    fn bind_step(&mut self, event: bind_flow::Event) -> bool {
        match self.bind_state.step(event) {
            Some(next) => {
                self.bind_state = next;
                true
            }
            None => false,
        }
    }

    fn start(&mut self, start: BindingTaskStart) -> BindingTaskOutcome {
        self.started = true;
        self.scope = start.scope;
        self.request = start.request;
        self.observed_at = start.observed_at;
        self.page_version = start.page_version;
        self.bind_state = bind_flow::State::Input;
        self.bind_wallet = None;
        self.intent = None;
        self.pending = None;
        self.proposals = None;
        self.reread = None;
        self.known_binding = None;
        self.store_write = None;
        self.contract_errors.clear();
        self.command = match start.request {
            BindingTaskRequest::Bind => CommandKind::Bind,
            BindingTaskRequest::Unbind => CommandKind::Unbind,
        };
        match start.request {
            BindingTaskRequest::Bind => {
                let _ = self.bind_step(bind_flow::Event::Start);
                BindingTaskOutcome::AddressInputRequired
            }
            BindingTaskRequest::Unbind => BindingTaskOutcome::BindingReadRequired,
        }
    }

    fn on_address_input(&mut self, result: ProcessResult<AddressCandidate>) -> BindingTaskOutcome {
        match result {
            ProcessResult::Completed(candidate) => {
                if self.request != BindingTaskRequest::Bind
                    || !self.bind_step(bind_flow::Event::AddressInputCompleted)
                {
                    return self.contract_violation_report(
                        "address input arrived outside the Bind input stage",
                    );
                }
                BindingTaskOutcome::AddressValidationRequired(candidate)
            }
            other => {
                if self.request != BindingTaskRequest::Bind
                    || !self.bind_step(bind_flow::Event::AddressInputFailed)
                {
                    return self.contract_violation_report(
                        "address input arrived outside the Bind input stage",
                    );
                }
                let error = process_result_error(&other).cloned().unwrap_or_else(|| {
                    SafeError::new(
                        SafeErrorCode::InvalidInput,
                        "public address input is required",
                    )
                });
                self.report_error(
                    CommandKind::Bind,
                    Binding::unbound(Revision::INITIAL),
                    error,
                )
            }
        }
    }

    fn on_validation(&mut self, result: ValidateAddressOutcome) -> BindingTaskOutcome {
        match result {
            ValidateAddressOutcome::Succeeded(wallet) => {
                if self.request != BindingTaskRequest::Bind
                    || !self.bind_step(bind_flow::Event::ValidationSucceeded)
                {
                    return self.contract_violation_report(
                        "address validation arrived outside the Bind validation stage",
                    );
                }
                self.bind_wallet = Some(wallet);
                BindingTaskOutcome::BindingReadRequired
            }
            ValidateAddressOutcome::Refused(
                ValidateAddressRefusal::InvalidAddress(error)
                | ValidateAddressRefusal::SensitiveInput(error),
            ) => {
                if self.request != BindingTaskRequest::Bind
                    || !self.bind_step(bind_flow::Event::ValidationRefused)
                {
                    return self.contract_violation_report(
                        "address validation arrived outside the Bind validation stage",
                    );
                }
                self.report_error(
                    CommandKind::Bind,
                    Binding::unbound(Revision::INITIAL),
                    error,
                )
            }
            ValidateAddressOutcome::Failed(error) => {
                if self.request != BindingTaskRequest::Bind
                    || !self.bind_step(bind_flow::Event::ValidationFailed)
                {
                    return self.contract_violation_report(
                        "address validation arrived outside the Bind validation stage",
                    );
                }
                self.report_error(
                    CommandKind::Bind,
                    Binding::unbound(Revision::INITIAL),
                    error,
                )
            }
        }
    }

    fn on_read(&mut self, result: ProcessResult<Binding>) -> BindingTaskOutcome {
        if self.request == BindingTaskRequest::Bind {
            let Some(proposed) = self.bind_wallet.clone() else {
                return self.contract_violation_report(
                    "binding read arrived before a validated public address",
                );
            };
            if self.bind_state != bind_flow::State::Read {
                return self.contract_violation_report(
                    "binding read arrived before a validated public address",
                );
            }
            match &result {
                ProcessResult::Completed(binding) => {
                    self.known_binding = Some(binding.clone());
                }
                ProcessResult::Refused(_)
                | ProcessResult::Unavailable(_)
                | ProcessResult::Failed(_) => {}
            }
            return match result {
                ProcessResult::Completed(binding) => {
                    match classify_bind_read(&binding, &proposed) {
                        BindReadClass::SameAddress => {
                            if !self.bind_step(bind_flow::Event::ReadSameAddress) {
                                return self
                                    .contract_violation_report("Bind read answer was rejected");
                            }
                            self.report_complete(CommandKind::Bind, binding)
                        }
                        BindReadClass::UnboundOrCleared => {
                            if !self.bind_step(bind_flow::Event::ReadUnboundOrCleared) {
                                return self
                                    .contract_violation_report("Bind read answer was rejected");
                            }
                            let proposal = ConditionalWriteProposal {
                                scope: self.scope.clone(),
                                expected_revision: binding.revision,
                                change: BindingChange::Set(proposed),
                            };
                            self.proposals = Some(proposal.clone());
                            BindingTaskOutcome::StoreRequired(proposal)
                        }
                        BindReadClass::DifferentAddress(current) => {
                            if !self.bind_step(bind_flow::Event::ReadDifferentAddress) {
                                return self
                                    .contract_violation_report("Bind read answer was rejected");
                            }
                            let pending = PendingBind {
                                confirmation: RebindConfirmation {
                                    scope: self.scope.clone(),
                                    current,
                                    proposed,
                                },
                                expected_revision: binding.revision,
                            };
                            self.pending = Some(pending.clone());
                            self.command = CommandKind::Rebind;
                            BindingTaskOutcome::ConfirmationRequired(pending.confirmation)
                        }
                    }
                }
                ProcessResult::Refused(error)
                | ProcessResult::Unavailable(error)
                | ProcessResult::Failed(error) => {
                    if !self.bind_step(bind_flow::Event::ReadFailed) {
                        return self.contract_violation_report("Bind read answer was rejected");
                    }
                    self.report_error(
                        CommandKind::Bind,
                        Binding::unbound(Revision::INITIAL),
                        error,
                    )
                }
            };
        }
        if let ProcessResult::Completed(binding) = &result {
            self.known_binding = Some(binding.clone());
        }
        let intent = match &self.request {
            BindingTaskRequest::Unbind => BindingIntent::Unbind,
            BindingTaskRequest::Bind => unreachable!("Bind is handled by bind_flow above"),
        };
        let decision = decide_binding(self.scope.clone(), intent, result);
        self.continue_decision(decision)
    }

    fn on_confirmation(
        &mut self,
        result: ProcessResult<ConfirmationOutcome>,
    ) -> BindingTaskOutcome {
        let Some(pending) = self.pending.clone() else {
            return self
                .contract_violation_report("confirmation arrived without a pending rebound");
        };
        if self.request != BindingTaskRequest::Bind || self.bind_state != bind_flow::State::Confirm
        {
            return self
                .contract_violation_report("confirmation arrived without a pending rebound");
        }
        let event = match result {
            ProcessResult::Completed(ConfirmationOutcome::Confirmed) => bind_flow::Event::Confirmed,
            ProcessResult::Completed(ConfirmationOutcome::Cancelled)
            | ProcessResult::Completed(ConfirmationOutcome::Unconfirmed)
            | ProcessResult::Refused(_)
            | ProcessResult::Unavailable(_)
            | ProcessResult::Failed(_) => bind_flow::Event::Declined,
        };
        if !self.bind_step(event) {
            return self.contract_violation_report("confirmation answer was rejected");
        }
        if event == bind_flow::Event::Declined {
            let binding = Binding::bound(
                pending.expected_revision,
                pending.confirmation.current.clone(),
            );
            return self.report_complete(CommandKind::Rebind, binding);
        }
        let proposal = pending.proposal();
        self.proposals = Some(proposal.clone());
        BindingTaskOutcome::StoreRequired(proposal)
    }

    fn continue_decision(&mut self, decision: BindingDecision) -> BindingTaskOutcome {
        match decision {
            BindingDecision::Rejected(error) | BindingDecision::SettingError(error) => {
                self.report_error(self.command, Binding::unbound(Revision::INITIAL), error)
            }
            BindingDecision::Current(binding) => self.report_complete(self.command, binding),
            BindingDecision::SubmitProposal(proposal) => self.submit_proposal(proposal),
        }
    }

    fn submit_proposal(&mut self, proposal: ConditionalWriteProposal) -> BindingTaskOutcome {
        self.proposals = Some(proposal.clone());
        BindingTaskOutcome::StoreRequired(proposal)
    }

    fn on_store(&mut self, result: StoreWriteResult) -> BindingTaskOutcome {
        self.store_write = Some(result.clone());
        let Some(proposal) = self.proposals.clone() else {
            return self.contract_violation_report(
                "store result arrived without a conditional write proposal",
            );
        };
        if self.request == BindingTaskRequest::Bind {
            if self.bind_state != bind_flow::State::Commit {
                return self.contract_violation_report(
                    "store result arrived without a conditional write proposal",
                );
            }
            let event = match &result {
                StoreWriteResult::Applied(_) => bind_flow::Event::StoreApplied,
                StoreWriteResult::Conflict(_) => bind_flow::Event::StoreConflict,
                StoreWriteResult::NotSubmitted(_) => bind_flow::Event::StoreNotSubmitted,
                StoreWriteResult::Uncertain(_) => bind_flow::Event::StoreUncertain,
            };
            if !self.bind_step(event) {
                return self.contract_violation_report("store result answer was rejected");
            }
        }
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
                self.report_complete(command, binding)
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
            StoreWriteResult::NotSubmitted(error) => {
                self.report_error(command, previous_binding, error)
            }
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
            return self.contract_violation_report(
                "binding reread arrived without a pending store result",
            );
        };
        if self.request == BindingTaskRequest::Bind {
            if self.bind_state != bind_flow::State::Reread {
                return self.contract_violation_report(
                    "binding reread arrived without a pending store result",
                );
            }
            let event = if context.error.code == SafeErrorCode::WriteConflict {
                bind_flow::Event::StaleRereadSettled
            } else {
                bind_flow::Event::UncertainRereadSettled
            };
            if !self.bind_step(event) {
                return self.contract_violation_report("binding reread answer was rejected");
            }
        }
        let binding = match result {
            ProcessResult::Completed(binding) => {
                self.known_binding = Some(binding.clone());
                binding
            }
            ProcessResult::Refused(_)
            | ProcessResult::Unavailable(_)
            | ProcessResult::Failed(_) => context.previous_binding,
        };
        self.report_error(context.command, binding, context.error)
    }

    fn report_complete(&self, command: CommandKind, binding: Binding) -> BindingTaskOutcome {
        self.report_ready(command, binding, Completeness::Complete, Vec::new())
    }

    fn report_error(
        &self,
        command: CommandKind,
        binding: Binding,
        error: SafeError,
    ) -> BindingTaskOutcome {
        let issue = issue_from_safe_error(&error);
        self.report_ready(command, binding, Completeness::Error, vec![issue])
    }

    fn contract_violation_report(&mut self, message: &str) -> BindingTaskOutcome {
        let error = contract_violation(message);
        self.contract_errors.push(error.clone());
        let command = self.command;
        self.report_error(command, Binding::unbound(Revision::INITIAL), error)
    }

    fn report_ready(
        &self,
        command: CommandKind,
        binding: Binding,
        status: Completeness,
        issues: Vec<Issue>,
    ) -> BindingTaskOutcome {
        BindingTaskOutcome::ReportReady(BindingTaskReport {
            report: binding_report(
                command,
                binding,
                self.scope.clone(),
                self.observed_at,
                self.page_version.clone(),
                status,
                issues,
            ),
            contract_errors: self.contract_errors.clone(),
            store_write: self.store_write.clone(),
        })
    }
}

/// Values the Host injects once when starting a View task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewBindingStart {
    pub scope: Scope,
    pub observed_at: Timestamp,
    pub page_version: PageVersion,
}

/// One declared input event handed to the View task machine. The only external
/// effect a View invocation can request is the binding read.
#[derive(Debug)]
pub enum ViewBindingInput {
    Start(ViewBindingStart),
    Read(ProcessResult<Binding>),
}

/// Declared outcome class returned to the Host after each View input.
///
/// `Found`, `Unbound` and `SettingUnreadable` are the typed terminals of the
/// closed [`view_flow`] machine and carry the owner-built displayable report;
/// `Failed` reports an illegal/out-of-order input as a contract violation.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum ViewBindingOutcome {
    ReadRequired,
    Found(BindingTaskReport),
    Unbound(BindingTaskReport),
    SettingUnreadable(BindingTaskReport),
    Failed(BindingTaskReport),
}

/// Stateful View task machine owned by the component layer. It has no write or
/// commit permit: it can only request one binding read and project the
/// resulting found/unbound/setting-unreadable facts.
#[derive(Debug, Clone)]
pub struct ViewBindingSession {
    state: view_flow::State,
    scope: Scope,
    observed_at: Timestamp,
    page_version: PageVersion,
    contract_errors: Vec<SafeError>,
}

impl ViewBindingSession {
    pub fn new() -> Self {
        Self {
            state: view_flow::State::Requested,
            scope: Scope::new(String::new(), Network::MainnetBeta),
            observed_at: Timestamp::from_millis(0),
            page_version: PageVersion::new(""),
            contract_errors: Vec::new(),
        }
    }

    /// Advance the View task with one declared input and return its outcome
    /// class for the Host projection.
    pub fn advance(&mut self, input: ViewBindingInput) -> ViewBindingOutcome {
        match input {
            ViewBindingInput::Start(start) => self.start(start),
            ViewBindingInput::Read(result) => self.on_read(result),
        }
    }

    fn view_step(&mut self, event: view_flow::Event) -> bool {
        match self.state.step(event) {
            Some(next) => {
                self.state = next;
                true
            }
            None => false,
        }
    }

    fn start(&mut self, start: ViewBindingStart) -> ViewBindingOutcome {
        if !self.view_step(view_flow::Event::Start) {
            return self.contract_violation("view task can only start once from Requested");
        }
        self.scope = start.scope;
        self.observed_at = start.observed_at;
        self.page_version = start.page_version;
        self.contract_errors.clear();
        ViewBindingOutcome::ReadRequired
    }

    fn on_read(&mut self, result: ProcessResult<Binding>) -> ViewBindingOutcome {
        match classify_view_read(result) {
            ViewReadClass::Found(binding) => {
                if !self.view_step(view_flow::Event::ReadFound) {
                    return self.contract_violation("view read arrived outside the Read stage");
                }
                let report = binding_report(
                    CommandKind::ViewBinding,
                    binding,
                    self.scope.clone(),
                    self.observed_at,
                    self.page_version.clone(),
                    Completeness::Complete,
                    Vec::new(),
                );
                ViewBindingOutcome::Found(self.view_report(report))
            }
            ViewReadClass::Unbound(binding) => {
                if !self.view_step(view_flow::Event::ReadUnbound) {
                    return self.contract_violation("view read arrived outside the Read stage");
                }
                let report = binding_report(
                    CommandKind::ViewBinding,
                    binding,
                    self.scope.clone(),
                    self.observed_at,
                    self.page_version.clone(),
                    Completeness::Complete,
                    Vec::new(),
                );
                ViewBindingOutcome::Unbound(self.view_report(report))
            }
            ViewReadClass::SettingUnreadable(error) => {
                if !self.view_step(view_flow::Event::ReadFailed) {
                    return self.contract_violation("view read arrived outside the Read stage");
                }
                let report = binding_report(
                    CommandKind::ViewBinding,
                    Binding::unbound(Revision::INITIAL),
                    self.scope.clone(),
                    self.observed_at,
                    self.page_version.clone(),
                    Completeness::Error,
                    vec![issue_from_safe_error(&error)],
                );
                ViewBindingOutcome::SettingUnreadable(self.view_report(report))
            }
        }
    }

    fn view_report(&self, report: Report) -> BindingTaskReport {
        BindingTaskReport {
            report,
            contract_errors: self.contract_errors.clone(),
            store_write: None,
        }
    }

    fn contract_violation(&mut self, message: &str) -> ViewBindingOutcome {
        let error = contract_violation(message);
        self.contract_errors.push(error.clone());
        let report = binding_report(
            CommandKind::ViewBinding,
            Binding::unbound(Revision::INITIAL),
            self.scope.clone(),
            self.observed_at,
            self.page_version.clone(),
            Completeness::Error,
            vec![issue_from_safe_error(&error)],
        );
        ViewBindingOutcome::Failed(self.view_report(report))
    }
}

impl Default for ViewBindingSession {
    fn default() -> Self {
        Self::new()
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
