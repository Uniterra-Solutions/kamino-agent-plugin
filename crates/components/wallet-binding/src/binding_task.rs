//! Host-facing binding task sessions.
//!
//! The sessions own all local binding state (known revision, pending rebind,
//! proposal validation and store-outcome report mapping). The Host only sends
//! one declared input at a time and receives an outcome class; every branch
//! deciding the next step or report is in this component, never in the Host.
//!
//! Bind advances through the closed [`bind_flow`] machine (Input -> Validate
//! -> Read -> Confirm -> Commit -> Reread) and ends in one of its typed
//! result states. View has its own closed read-only [`view_flow`] machine
//! (`Requested` -> `Read` -> `Found` / `Unbound` / `SettingUnreadable`) and no
//! write or commit permit. Unbind has its own closed [`unbind_flow`] machine
//! (`Requested` -> `Read` -> `(Commit)` -> `(Reread)`) with typed terminals
//! `Cleared`, `Unbound`, `Conflict` and `WriteFailed`. ResolveWallet has its
//! own closed [`resolve_wallet_flow`] machine: an explicit wallet is a pure
//! `Select` with no read permit, otherwise the binding is read once and
//! classified into `Selected`, `Unbound` or `SettingUnreadable` without ever
//! writing the binding back.

use crate::address::{ValidateAddressOutcome, ValidateAddressRefusal};
use crate::binding::{
    BindReadClass, ExplicitWalletChoice, ResolveWalletReadClass, UnbindReadClass, ViewReadClass,
    classify_bind_read, classify_resolve_wallet_read, classify_unbind_read, classify_view_read,
    judge_explicit_wallet,
};
use crate::results::{binding_report, issue_from_safe_error, process_result_error};
use uniclaviger_data::contracts::*;
use uniclaviger_data::shapes::*;

pub use crate::binding::bind_flow;
pub use crate::binding::binding_flow;
pub use crate::binding::resolve_wallet_flow;
pub use crate::binding::unbind_flow;
pub use crate::binding::view_flow;

/// Values the Host injects once when starting a Bind task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindingTaskStart {
    pub scope: Scope,
    pub observed_at: Timestamp,
    pub page_version: PageVersion,
}

/// One declared input event handed to the Bind task machine.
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

/// Declared outcome class returned to the Host after each Bind input.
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

/// Stateful Bind task machine owned by the component layer.
#[derive(Debug, Clone)]
pub struct BindingTaskSession {
    started: bool,
    scope: Scope,
    observed_at: Timestamp,
    page_version: PageVersion,
    command: CommandKind,
    bind_state: bind_flow::State,
    bind_wallet: Option<WalletAddress>,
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
            observed_at: Timestamp::from_millis(0),
            page_version: PageVersion::new(""),
            command: CommandKind::Bind,
            bind_state: bind_flow::State::Input,
            bind_wallet: None,
            pending: None,
            proposals: None,
            reread: None,
            known_binding: None,
            store_write: None,
            contract_errors: Vec::new(),
        }
    }

    /// Advance the Bind task with one declared input and return its outcome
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
        self.observed_at = start.observed_at;
        self.page_version = start.page_version;
        self.bind_state = bind_flow::State::Input;
        self.bind_wallet = None;
        self.pending = None;
        self.proposals = None;
        self.reread = None;
        self.known_binding = None;
        self.store_write = None;
        self.contract_errors.clear();
        self.command = CommandKind::Bind;
        let _ = self.bind_step(bind_flow::Event::Start);
        BindingTaskOutcome::AddressInputRequired
    }

    fn on_address_input(&mut self, result: ProcessResult<AddressCandidate>) -> BindingTaskOutcome {
        match result {
            ProcessResult::Completed(candidate) => {
                if !self.bind_step(bind_flow::Event::AddressInputCompleted) {
                    return self.contract_violation_report(
                        "address input arrived outside the Bind input stage",
                    );
                }
                BindingTaskOutcome::AddressValidationRequired(candidate)
            }
            other => {
                if !self.bind_step(bind_flow::Event::AddressInputFailed) {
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
                if !self.bind_step(bind_flow::Event::ValidationSucceeded) {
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
                if !self.bind_step(bind_flow::Event::ValidationRefused) {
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
                if !self.bind_step(bind_flow::Event::ValidationFailed) {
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
        match result {
            ProcessResult::Completed(binding) => match classify_bind_read(&binding, &proposed) {
                BindReadClass::SameAddress => {
                    if !self.bind_step(bind_flow::Event::ReadSameAddress) {
                        return self.contract_violation_report("Bind read answer was rejected");
                    }
                    self.report_complete(CommandKind::Bind, binding)
                }
                BindReadClass::UnboundOrCleared => {
                    if !self.bind_step(bind_flow::Event::ReadUnboundOrCleared) {
                        return self.contract_violation_report("Bind read answer was rejected");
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
                        return self.contract_violation_report("Bind read answer was rejected");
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
            },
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
        }
    }

    fn on_confirmation(
        &mut self,
        result: ProcessResult<ConfirmationOutcome>,
    ) -> BindingTaskOutcome {
        let Some(pending) = self.pending.clone() else {
            return self
                .contract_violation_report("confirmation arrived without a pending rebound");
        };
        if self.bind_state != bind_flow::State::Confirm {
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

    fn on_store(&mut self, result: StoreWriteResult) -> BindingTaskOutcome {
        self.store_write = Some(result.clone());
        let Some(proposal) = self.proposals.clone() else {
            return self.contract_violation_report(
                "store result arrived without a conditional write proposal",
            );
        };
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

/// Values the Host injects once when starting an Unbind task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnbindBindingStart {
    pub scope: Scope,
    pub observed_at: Timestamp,
    pub page_version: PageVersion,
}

/// One declared input event handed to the Unbind task machine.
#[derive(Debug)]
pub enum UnbindBindingInput {
    Start(UnbindBindingStart),
    Read(ProcessResult<Binding>),
    Store(StoreWriteResult),
    Reread(ProcessResult<Binding>),
}

/// Declared outcome class returned to the Host after each Unbind input.
///
/// `Cleared`, `Unbound`, `Conflict` and `WriteFailed` are the typed terminals
/// of the closed [`unbind_flow`] machine and carry the owner-built report;
/// `Failed` reports an illegal/out-of-order input as a contract violation.
#[derive(Debug)]
#[allow(clippy::large_enum_variant)]
pub enum UnbindBindingOutcome {
    ReadRequired,
    StoreRequired(ConditionalWriteProposal),
    RereadRequired,
    Cleared(BindingTaskReport),
    Unbound(BindingTaskReport),
    Conflict(BindingTaskReport),
    WriteFailed(BindingTaskReport),
    Failed(BindingTaskReport),
}

#[derive(Debug, Clone)]
struct UnbindRereadContext {
    error: SafeError,
    previous_binding: Binding,
    conflict: bool,
}

/// Stateful Unbind task machine owned by the component layer. It clears only
/// the current scope through one revision-guarded conditional proposal and
/// keeps all conditional-write failure and reread handling in this owner.
#[derive(Debug, Clone)]
pub struct UnbindBindingSession {
    state: unbind_flow::State,
    scope: Scope,
    observed_at: Timestamp,
    page_version: PageVersion,
    proposal: Option<ConditionalWriteProposal>,
    reread: Option<UnbindRereadContext>,
    known_binding: Option<Binding>,
    store_write: Option<StoreWriteResult>,
    contract_errors: Vec<SafeError>,
}

impl UnbindBindingSession {
    pub fn new() -> Self {
        Self {
            state: unbind_flow::State::Requested,
            scope: Scope::new(String::new(), Network::MainnetBeta),
            observed_at: Timestamp::from_millis(0),
            page_version: PageVersion::new(""),
            proposal: None,
            reread: None,
            known_binding: None,
            store_write: None,
            contract_errors: Vec::new(),
        }
    }

    /// Advance the Unbind task with one declared input and return its outcome
    /// class for the Host projection.
    pub fn advance(&mut self, input: UnbindBindingInput) -> UnbindBindingOutcome {
        match input {
            UnbindBindingInput::Start(start) => self.start(start),
            UnbindBindingInput::Read(result) => self.on_read(result),
            UnbindBindingInput::Store(result) => self.on_store(result),
            UnbindBindingInput::Reread(result) => self.on_reread(result),
        }
    }

    fn unbind_step(&mut self, event: unbind_flow::Event) -> bool {
        match self.state.step(event) {
            Some(next) => {
                self.state = next;
                true
            }
            None => false,
        }
    }

    fn start(&mut self, start: UnbindBindingStart) -> UnbindBindingOutcome {
        if !self.unbind_step(unbind_flow::Event::Start) {
            return self.contract_violation("unbind task can only start once from Requested");
        }
        self.scope = start.scope;
        self.observed_at = start.observed_at;
        self.page_version = start.page_version;
        self.proposal = None;
        self.reread = None;
        self.known_binding = None;
        self.store_write = None;
        self.contract_errors.clear();
        UnbindBindingOutcome::ReadRequired
    }

    fn on_read(&mut self, result: ProcessResult<Binding>) -> UnbindBindingOutcome {
        match classify_unbind_read(&self.scope, result) {
            UnbindReadClass::Clear { binding, proposal } => {
                if !self.unbind_step(unbind_flow::Event::ReadBound) {
                    return self.contract_violation("unbind read arrived outside the Read stage");
                }
                self.known_binding = Some(binding);
                self.proposal = Some(proposal.clone());
                UnbindBindingOutcome::StoreRequired(proposal)
            }
            UnbindReadClass::Unbound(binding) => {
                if !self.unbind_step(unbind_flow::Event::ReadUnbound) {
                    return self.contract_violation("unbind read arrived outside the Read stage");
                }
                self.known_binding = Some(binding.clone());
                let report = self.report_complete(binding);
                UnbindBindingOutcome::Unbound(report)
            }
            UnbindReadClass::SettingUnreadable(error) => {
                if !self.unbind_step(unbind_flow::Event::ReadFailed) {
                    return self.contract_violation("unbind read arrived outside the Read stage");
                }
                let report = self.report_error(Binding::unbound(Revision::INITIAL), error);
                UnbindBindingOutcome::WriteFailed(report)
            }
        }
    }

    fn on_store(&mut self, result: StoreWriteResult) -> UnbindBindingOutcome {
        self.store_write = Some(result.clone());
        let Some(proposal) = self.proposal.clone() else {
            return self
                .contract_violation("store result arrived without a conditional write proposal");
        };
        if self.state != unbind_flow::State::Commit {
            return self
                .contract_violation("store result arrived without a conditional write proposal");
        }
        let event = match &result {
            StoreWriteResult::Applied(_) => unbind_flow::Event::StoreApplied,
            StoreWriteResult::Conflict(_) => unbind_flow::Event::StoreConflict,
            StoreWriteResult::NotSubmitted(_) => unbind_flow::Event::StoreNotSubmitted,
            StoreWriteResult::Uncertain(_) => unbind_flow::Event::StoreUncertain,
        };
        if !self.unbind_step(event) {
            return self.contract_violation("store result answer was rejected");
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
        match result {
            StoreWriteResult::Applied(revision) => {
                let binding = match &proposal.change {
                    BindingChange::Set(wallet) => Binding::bound(revision, wallet.clone()),
                    BindingChange::Clear => Binding::cleared(revision),
                };
                self.known_binding = Some(binding.clone());
                let report = self.report_complete(binding);
                UnbindBindingOutcome::Cleared(report)
            }
            StoreWriteResult::Conflict(conflict) => {
                let error = SafeError::new(
                    SafeErrorCode::WriteConflict,
                    format!(
                        "local binding setting revision changed from {} to {} before the write",
                        conflict.expected, conflict.actual
                    ),
                );
                self.reread = Some(UnbindRereadContext {
                    error,
                    previous_binding,
                    conflict: true,
                });
                UnbindBindingOutcome::RereadRequired
            }
            StoreWriteResult::NotSubmitted(error) => {
                let report = self.report_error(previous_binding, error);
                UnbindBindingOutcome::WriteFailed(report)
            }
            StoreWriteResult::Uncertain(error) => {
                self.reread = Some(UnbindRereadContext {
                    error,
                    previous_binding,
                    conflict: false,
                });
                UnbindBindingOutcome::RereadRequired
            }
        }
    }

    fn on_reread(&mut self, result: ProcessResult<Binding>) -> UnbindBindingOutcome {
        let Some(context) = self.reread.take() else {
            return self
                .contract_violation("binding reread arrived without a pending store result");
        };
        let event = if context.conflict {
            unbind_flow::Event::ConflictRereadSettled
        } else {
            unbind_flow::Event::UncertainRereadSettled
        };
        if !self.unbind_step(event) {
            return self
                .contract_violation("binding reread arrived without a pending store result");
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
        let report = self.report_error(binding, context.error);
        if context.conflict {
            UnbindBindingOutcome::Conflict(report)
        } else {
            UnbindBindingOutcome::WriteFailed(report)
        }
    }

    fn report_complete(&self, binding: Binding) -> BindingTaskReport {
        self.report_ready(binding, Completeness::Complete, Vec::new())
    }

    fn report_error(&self, binding: Binding, error: SafeError) -> BindingTaskReport {
        let issue = issue_from_safe_error(&error);
        self.report_ready(binding, Completeness::Error, vec![issue])
    }

    fn report_ready(
        &self,
        binding: Binding,
        status: Completeness,
        issues: Vec<Issue>,
    ) -> BindingTaskReport {
        BindingTaskReport {
            report: binding_report(
                CommandKind::Unbind,
                binding,
                self.scope.clone(),
                self.observed_at,
                self.page_version.clone(),
                status,
                issues,
            ),
            contract_errors: self.contract_errors.clone(),
            store_write: self.store_write.clone(),
        }
    }

    fn contract_violation(&mut self, message: &str) -> UnbindBindingOutcome {
        let error = contract_violation(message);
        self.contract_errors.push(error.clone());
        let report = self.report_error(Binding::unbound(Revision::INITIAL), error);
        UnbindBindingOutcome::Failed(report)
    }
}

/// Values the Host injects once when starting a ResolveWallet task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveWalletStart {
    pub scope: Scope,
    pub explicit_wallet: Option<WalletAddress>,
}

/// One declared input event handed to the ResolveWallet task machine.
#[derive(Debug)]
pub enum ResolveWalletInput {
    Start(ResolveWalletStart),
    Read(ProcessResult<Binding>),
}

/// Declared terminal answer returned to the Host after each ResolveWallet
/// input. `ReadRequired` is the only effect permit and is emitted only when no
/// explicit wallet was supplied. `Selected` carries the selected public
/// wallet plus the original binding facts when the selection came from a read;
/// `Unbound` preserves the completed unbound/cleared binding; `SettingUnreadable`
/// preserves the read error; `Failed` reports a contract violation. An explicit
/// wallet is never written back to the binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveWalletOutcome {
    ReadRequired,
    Selected {
        wallet: WalletAddress,
        binding: Option<Binding>,
    },
    Unbound(Binding),
    SettingUnreadable(SafeError),
    Failed(SafeError),
}

/// Stateful ResolveWallet task machine owned by the component layer. It has no
/// write permit: an explicit wallet is selected purely, otherwise it asks for
/// one scope binding read and classifies the answer.
#[derive(Debug, Clone)]
pub struct ResolveWalletSession {
    state: resolve_wallet_flow::State,
}

impl ResolveWalletSession {
    pub fn new() -> Self {
        Self {
            state: resolve_wallet_flow::State::Requested,
        }
    }

    /// Advance the ResolveWallet task with one declared input and return its
    /// typed terminal answer or the single Read permit.
    pub fn advance(&mut self, input: ResolveWalletInput) -> ResolveWalletOutcome {
        match input {
            ResolveWalletInput::Start(start) => self.start(start),
            ResolveWalletInput::Read(result) => self.on_read(result),
        }
    }

    fn resolve_step(&mut self, event: resolve_wallet_flow::Event) -> bool {
        match self.state.step(event) {
            Some(next) => {
                self.state = next;
                true
            }
            None => false,
        }
    }

    fn start(&mut self, start: ResolveWalletStart) -> ResolveWalletOutcome {
        if !self.resolve_step(resolve_wallet_flow::Event::Start) {
            return self
                .contract_violation("resolve wallet task can only start once from Requested");
        }
        match judge_explicit_wallet(start.explicit_wallet.as_ref()) {
            ExplicitWalletChoice::Selected(wallet) => {
                if !self.resolve_step(resolve_wallet_flow::Event::ExplicitProvided) {
                    return self.contract_violation("resolve wallet explicit answer was rejected");
                }
                if !self.resolve_step(resolve_wallet_flow::Event::SelectExplicit) {
                    return self.contract_violation("resolve wallet select answer was rejected");
                }
                ResolveWalletOutcome::Selected {
                    wallet,
                    binding: None,
                }
            }
            ExplicitWalletChoice::ReadRequired => {
                if !self.resolve_step(resolve_wallet_flow::Event::ExplicitAbsent) {
                    return self.contract_violation("resolve wallet read permit was rejected");
                }
                ResolveWalletOutcome::ReadRequired
            }
        }
    }

    fn on_read(&mut self, result: ProcessResult<Binding>) -> ResolveWalletOutcome {
        match classify_resolve_wallet_read(result) {
            ResolveWalletReadClass::Selected { wallet, binding } => {
                if !self.resolve_step(resolve_wallet_flow::Event::ReadSelected) {
                    return self
                        .contract_violation("resolve wallet read arrived outside the Read stage");
                }
                ResolveWalletOutcome::Selected {
                    wallet,
                    binding: Some(binding),
                }
            }
            ResolveWalletReadClass::Unbound(binding) => {
                if !self.resolve_step(resolve_wallet_flow::Event::ReadUnbound) {
                    return self
                        .contract_violation("resolve wallet read arrived outside the Read stage");
                }
                ResolveWalletOutcome::Unbound(binding)
            }
            ResolveWalletReadClass::SettingUnreadable(error) => {
                if !self.resolve_step(resolve_wallet_flow::Event::ReadFailed) {
                    return self
                        .contract_violation("resolve wallet read arrived outside the Read stage");
                }
                ResolveWalletOutcome::SettingUnreadable(error)
            }
        }
    }

    fn contract_violation(&mut self, message: &str) -> ResolveWalletOutcome {
        ResolveWalletOutcome::Failed(SafeError::new(
            SafeErrorCode::ContractViolation,
            message.to_string(),
        ))
    }
}

impl Default for ResolveWalletSession {
    fn default() -> Self {
        Self::new()
    }
}

impl Default for ViewBindingSession {
    fn default() -> Self {
        Self::new()
    }
}

impl Default for UnbindBindingSession {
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
