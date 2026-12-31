//! FreezeTarget task machine and scripted query session: target freezing,
//! collection, neutral field supplement and sealing with strict reply
//! correlation.
//!
//! FreezeTarget owns the single target judgement: it freezes a verified
//! binding into an immutable target (wallet, scope, revision, request,
//! read-start time and page version) or answers Unbound/SettingError. The
//! query session consumes that already-decided answer and never re-judges the
//! target or binding. Every accepted reply must belong to a task dispatched by
//! this session, for the frozen target and the current stage. Wrong-typed,
//! stale-target, duplicate and post-terminal replies leave the stage unchanged
//! and record a safe contract error without echoing any raw data.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::query::seal::{
    SealErrorStart, SealReportInput, SealReportOutcome, SealReportSession, SealReportStart,
    issue_for_evidence_outcome,
};
use crate::query::{freeze_target_flow, query_flow};
use uniclaviger_data::contracts::*;
use uniclaviger_data::shapes::*;

/// Values the Host injects once when starting a FreezeTarget task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreezeTargetStart {
    pub scope: Scope,
    pub request_id: RequestId,
    pub page_version: PageVersion,
    pub read_started_at: Timestamp,
    pub binding_result: ProcessResult<Binding>,
}

/// One declared input event handed to the FreezeTarget task machine.
#[derive(Debug)]
pub enum FreezeTargetInput {
    Start(FreezeTargetStart),
}

/// Declared terminal answer returned to the Host after a FreezeTarget input.
/// `Target` carries the immutable wallet/scope/revision/request target;
/// `Unbound` preserves the completed unbound/cleared binding; `SettingError`
/// preserves the original safe read error; `Failed` reports a contract
/// violation for an illegal out-of-order input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FreezeTargetOutcome {
    Target(QueryTarget),
    Unbound(Binding),
    SettingError(SafeError),
    Failed(SafeError),
}

/// Private pure judgement of the FreezeTarget operation. A completed bound
/// binding freezes exactly one immutable target; a completed unbound/cleared
/// binding is Unbound with its facts preserved; any non-completed read is a
/// setting error and never becomes Unbound.
enum FreezeTargetClass {
    Target(QueryTarget),
    Unbound(Binding),
    SettingError(SafeError),
}

/// Stateful FreezeTarget task machine owned by the component layer. It has no
/// permit and reads/writes nothing: the Host injects the binding read answer
/// once and receives one typed terminal answer.
#[derive(Debug, Clone)]
pub struct FreezeTargetSession {
    state: freeze_target_flow::State,
}

impl FreezeTargetSession {
    pub fn new() -> Self {
        Self {
            state: freeze_target_flow::State::Requested,
        }
    }

    /// Advance the FreezeTarget task with one declared input and return its
    /// typed terminal answer.
    pub fn advance(&mut self, input: FreezeTargetInput) -> FreezeTargetOutcome {
        let FreezeTargetInput::Start(start) = input;
        let Some(classifying) = self.state.step(freeze_target_flow::Event::Start) else {
            return FreezeTargetOutcome::Failed(contract_violation(
                "freeze target task can only start once from Requested",
            ));
        };
        self.state = classifying;
        match classify_freeze_target(start) {
            FreezeTargetClass::Target(target) => {
                self.state = self
                    .state
                    .step(freeze_target_flow::Event::TargetFrozen)
                    .expect("freeze_target_flow declares target freezing");
                FreezeTargetOutcome::Target(target)
            }
            FreezeTargetClass::Unbound(binding) => {
                self.state = self
                    .state
                    .step(freeze_target_flow::Event::UnboundFound)
                    .expect("freeze_target_flow declares unbound classification");
                FreezeTargetOutcome::Unbound(binding)
            }
            FreezeTargetClass::SettingError(error) => {
                self.state = self
                    .state
                    .step(freeze_target_flow::Event::ReadFailed)
                    .expect("freeze_target_flow declares setting read failure");
                FreezeTargetOutcome::SettingError(error)
            }
        }
    }
}

impl Default for FreezeTargetSession {
    fn default() -> Self {
        Self::new()
    }
}

/// Private pure target judgement: freeze the verified binding into an
/// immutable target, preserve an unbound/cleared binding, or answer the
/// setting read error. This is the single target decision in the crate.
fn classify_freeze_target(start: FreezeTargetStart) -> FreezeTargetClass {
    let binding = match start.binding_result {
        ProcessResult::Completed(binding) => binding,
        ProcessResult::Refused(error)
        | ProcessResult::Unavailable(error)
        | ProcessResult::Failed(error) => return FreezeTargetClass::SettingError(error),
    };
    let request = QueryTargetRequest {
        request_id: start.request_id,
        scope: start.scope,
        binding: binding.clone(),
        page_version: start.page_version,
        read_started_at: start.read_started_at,
    };
    let Some(wallet) = request.binding.wallet() else {
        return FreezeTargetClass::Unbound(request.binding);
    };
    FreezeTargetClass::Target(QueryTarget {
        request_id: request.request_id,
        scope: request.scope,
        wallet: wallet.clone(),
        binding_revision: request.binding.revision,
        read_started_at: request.read_started_at,
        page_version: request.page_version,
    })
}

fn contract_violation(message: &str) -> SafeError {
    SafeError::new(SafeErrorCode::ContractViolation, message.to_string())
}

/// Input to the query task. The already-frozen target answer is injected by
/// the FreezeTarget task; the query layer never re-judges target freezing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryStart {
    pub scope: Scope,
    pub request_id: RequestId,
    pub page_version: PageVersion,
    pub read_started_at: Timestamp,
    pub target_result: FreezeTargetOutcome,
}

/// One required field with its explicit pricing basis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequiredField {
    pub field: FieldId,
    pub pricing: PricingBasis,
}

/// Neutral product-section selector requested from the section source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SectionKind {
    Lending,
    Multiply,
    Leverage,
    Earn,
    PrivateCredit,
    Liquidity,
    Staking,
    WithdrawTickets,
}

impl SectionKind {
    pub const ALL: &'static [SectionKind] = &[
        SectionKind::Lending,
        SectionKind::Multiply,
        SectionKind::Leverage,
        SectionKind::Earn,
        SectionKind::PrivateCredit,
        SectionKind::Liquidity,
        SectionKind::Staking,
        SectionKind::WithdrawTickets,
    ];
}

/// Neutral requirement for evidence from the requested product sections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionRequirement {
    pub target: QueryTarget,
    pub sections: Vec<SectionKind>,
}

/// Neutral group of missing fields sharing one explicit pricing basis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldSupplementGroup {
    pub fields: Vec<FieldId>,
    pub pricing: PricingBasis,
}

/// Neutral requirement for missing field values belonging to one key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldSupplementRequirement {
    pub target: QueryTarget,
    pub key: PositionKey,
    pub groups: Vec<FieldSupplementGroup>,
}

/// Neutral requirement for direct account evidence for the frozen wallet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountEvidenceRequirement {
    pub target: QueryTarget,
    pub program_id: AccountId,
}

/// Predefined sources and per-key-class required fields for one query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryPlan {
    /// Product sections requested from the section source.
    pub sections: Vec<SectionKind>,
    /// Program id passed to the direct account scan.
    pub account_program_id: AccountId,
    /// Required supplement fields per equity key class. Keys whose class is
    /// not listed receive no field dispatch and no not-provided gap.
    pub required_fields: BTreeMap<EquityKind, Vec<RequiredField>>,
}

impl QueryPlan {
    /// Standard plan across all eight product sections with explicit
    /// per-key-class field requirements. Multiply obligations request USD
    /// since-inception P&L; Earn vaults request since-inception P&L and
    /// current snapshot APY; Liquidity strategies request since-inception P&L
    /// and current yield/reward APY. Other key classes are supplied by the
    /// section source and dispatch no standard field supplement request.
    pub fn all_sections(account_program_id: AccountId) -> Self {
        let mut required_fields = BTreeMap::new();
        required_fields.insert(
            EquityKind::Multiply,
            vec![RequiredField {
                field: FieldId::new("multiply.pnl"),
                pricing: PricingBasis {
                    currency: Currency::Usd,
                    period: ObservationPeriod::SinceInception,
                },
            }],
        );
        required_fields.insert(
            EquityKind::Earn,
            vec![
                RequiredField {
                    field: FieldId::new("earn.pnl_usd"),
                    pricing: PricingBasis {
                        currency: Currency::Usd,
                        period: ObservationPeriod::SinceInception,
                    },
                },
                RequiredField {
                    field: FieldId::new("earn.apy"),
                    pricing: PricingBasis {
                        currency: Currency::Usd,
                        period: ObservationPeriod::Current,
                    },
                },
            ],
        );
        required_fields.insert(
            EquityKind::Liquidity,
            vec![
                RequiredField {
                    field: FieldId::new("liquidity.strategy_pnl"),
                    pricing: PricingBasis {
                        currency: Currency::Usd,
                        period: ObservationPeriod::SinceInception,
                    },
                },
                RequiredField {
                    field: FieldId::new("liquidity.yield_rate"),
                    pricing: PricingBasis {
                        currency: Currency::Usd,
                        period: ObservationPeriod::Current,
                    },
                },
                RequiredField {
                    field: FieldId::new("liquidity.rewards_apy"),
                    pricing: PricingBasis {
                        currency: Currency::Usd,
                        period: ObservationPeriod::Current,
                    },
                },
            ],
        );
        Self {
            sections: SectionKind::ALL.to_vec(),
            account_program_id,
            required_fields,
        }
    }

    /// Required supplement fields for one equity key class; non-applicable
    /// classes return an empty slice so no request or NotProvided gap is
    /// produced.
    pub fn requirements_for(&self, kind: EquityKind) -> &[RequiredField] {
        self.required_fields
            .get(&kind)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

/// One requirement dispatched by the query component for the Host to execute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryDispatch {
    Sections(SectionRequirement),
    AccountEvidence(AccountEvidenceRequirement),
    Fields(FieldSupplementRequirement),
    /// Permit for the Host-owned ReconcilePositions attribution and
    /// same-account identity answer over the frozen query dataset.
    Reconcile(Dataset),
    /// Permit for the Host-driven SealReport answer over the attributed
    /// dataset and frozen binding.
    Seal(SealRequest),
}

impl QueryDispatch {
    pub fn target(&self) -> &QueryTarget {
        match self {
            QueryDispatch::Sections(requirement) => &requirement.target,
            QueryDispatch::AccountEvidence(requirement) => &requirement.target,
            QueryDispatch::Fields(requirement) => &requirement.target,
            QueryDispatch::Reconcile(dataset) => &dataset.target,
            QueryDispatch::Seal(request) => &request.dataset.target,
        }
    }
}

/// Neutral requirement kind answered by one external reply event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReplyKind {
    Sections,
    Accounts,
    Fields,
    Other,
}

/// Terminal answer event injected for one dispatched requirement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryReply {
    pub kind: ReplyKind,
    pub evidence: ExternalEvidence,
    /// Per-key correlation for field supplementation requirements.
    pub subject_key: Option<PositionKey>,
}

impl QueryReply {
    pub fn sections(evidence: ExternalEvidence) -> Self {
        Self {
            kind: ReplyKind::Sections,
            evidence,
            subject_key: None,
        }
    }

    pub fn accounts(evidence: ExternalEvidence) -> Self {
        Self {
            kind: ReplyKind::Accounts,
            evidence,
            subject_key: None,
        }
    }

    pub fn fields(subject_key: PositionKey, evidence: ExternalEvidence) -> Self {
        Self {
            kind: ReplyKind::Fields,
            evidence,
            subject_key: Some(subject_key),
        }
    }

    pub fn other(evidence: ExternalEvidence) -> Self {
        Self {
            kind: ReplyKind::Other,
            evidence,
            subject_key: None,
        }
    }

    pub fn with_subject_key(mut self, key: PositionKey) -> Self {
        self.subject_key = Some(key);
        self
    }
}

/// Effect of one injected reply on the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReplyDisposition {
    Accepted,
    RejectedSource(SafeError),
    IgnoredWrongType,
    IgnoredStaleTarget,
    IgnoredDuplicate,
    IgnoredTerminal,
}

/// One declared edge traversed by the query flow machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct QueryEdge {
    pub(crate) from: query_flow::State,
    pub(crate) event: query_flow::Event,
    pub(crate) to: query_flow::State,
}

/// Terminal outcome of a started query session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum QueryTerminal {
    Complete(Report),
    Partial(Report),
    Error(Report),
    Cancelled,
}

impl QueryTerminal {
    #[cfg(test)]
    pub(crate) fn state_name(&self) -> &'static str {
        match self {
            QueryTerminal::Complete(_) => "CompleteReport",
            QueryTerminal::Partial(_) => "PartialReport",
            QueryTerminal::Error(_) => "ErrorReport",
            QueryTerminal::Cancelled => "Cancelled",
        }
    }

    #[cfg(test)]
    pub(crate) fn report(&self) -> Option<&Report> {
        match self {
            QueryTerminal::Complete(report)
            | QueryTerminal::Partial(report)
            | QueryTerminal::Error(report) => Some(report),
            QueryTerminal::Cancelled => None,
        }
    }
}

/// Outcome of starting a query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StartOutcome {
    /// No binding target exists: prompt to bind first, dispatch zero queries.
    Unbound(SafeError),
    /// Reading local settings failed: report a setting error, dispatch zero
    /// queries.
    SettingError(SafeError),
    /// FreezeTarget reported a contract violation: report a contract error
    /// and dispatch zero queries.
    Failed(SafeError),
    /// Target frozen and collection tasks ready to be drained.
    Started(Box<QuerySession>),
}

fn advance_acquire(event: query_flow::Event) -> query_flow::State {
    query_flow::State::AcquireTarget
        .step(event)
        .expect("query_flow declares the acquire-target answer cell")
}

fn acquire_answer(state: query_flow::State, error: SafeError) -> StartOutcome {
    match state {
        query_flow::State::Unbound => StartOutcome::Unbound(error),
        query_flow::State::SettingError => StartOutcome::SettingError(error),
        other => unreachable!("acquire target transition landed in {other:?}"),
    }
}

/// Start the query task from the already-decided FreezeTarget answer. No
/// target or binding judgement is repeated here; this only maps the typed
/// owner answer onto the declared query flow events.
pub(crate) fn start_query(start: QueryStart, plan: QueryPlan) -> StartOutcome {
    let target = match start.target_result {
        FreezeTargetOutcome::Target(target) => target,
        FreezeTargetOutcome::Unbound(_) => {
            let state = advance_acquire(query_flow::Event::UnboundFound);
            return acquire_answer(
                state,
                SafeError::new(SafeErrorCode::Unbound, "bind a public address first"),
            );
        }
        FreezeTargetOutcome::SettingError(error) => {
            let state = advance_acquire(query_flow::Event::ReadFailed);
            return acquire_answer(state, error);
        }
        FreezeTargetOutcome::Failed(error) => {
            return StartOutcome::Failed(error);
        }
    };

    let frozen_binding = Binding::bound(target.binding_revision, target.wallet.clone());
    let mut pending_dispatches = VecDeque::new();
    pending_dispatches.push_back(QueryDispatch::Sections(SectionRequirement {
        target: target.clone(),
        sections: plan.sections.clone(),
    }));
    pending_dispatches.push_back(QueryDispatch::AccountEvidence(AccountEvidenceRequirement {
        target: target.clone(),
        program_id: plan.account_program_id.clone(),
    }));

    let mut session = QuerySession {
        stage: query_flow::State::AcquireTarget,
        target,
        frozen_binding,
        plan,
        pending_collect: vec![ReplyKind::Sections, ReplyKind::Accounts],
        collect_sections: None,
        collect_accounts: None,
        field_requirements_outstanding: BTreeMap::new(),
        accepted_fields: BTreeMap::new(),
        reconcile_phase: None,
        pending_dispatches,
        report: None,
        terminal: None,
        contract_errors: Vec::new(),
        trace: Vec::new(),
        reports_emitted: 0,
    };
    session.advance(query_flow::Event::TargetFrozen);
    StartOutcome::Started(Box::new(session))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReconcilePhase {
    AfterCollect,
    BeforeSeal,
}

/// One running query session driven by injected external results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QuerySession {
    stage: query_flow::State,
    target: QueryTarget,
    frozen_binding: Binding,
    plan: QueryPlan,
    pending_collect: Vec<ReplyKind>,
    collect_sections: Option<ExternalEvidence>,
    collect_accounts: Option<ExternalEvidence>,
    field_requirements_outstanding: BTreeMap<PositionKey, FieldSupplementRequirement>,
    accepted_fields: BTreeMap<PositionKey, ExternalEvidence>,
    reconcile_phase: Option<ReconcilePhase>,
    pending_dispatches: VecDeque<QueryDispatch>,
    report: Option<Report>,
    terminal: Option<QueryTerminal>,
    contract_errors: Vec<SafeError>,
    trace: Vec<QueryEdge>,
    reports_emitted: usize,
}

impl QuerySession {
    /// Frozen identity of this query. Settings changes cannot alter it.
    pub(crate) fn target(&self) -> &QueryTarget {
        &self.target
    }

    #[cfg(test)]
    pub(crate) fn stage(&self) -> query_flow::State {
        self.stage
    }

    pub(crate) fn terminal(&self) -> Option<&QueryTerminal> {
        self.terminal.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn report(&self) -> Option<&Report> {
        self.report.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn reports_emitted(&self) -> usize {
        self.reports_emitted
    }

    pub(crate) fn contract_errors(&self) -> &[SafeError] {
        &self.contract_errors
    }

    #[cfg(test)]
    pub(crate) fn trace(&self) -> &[QueryEdge] {
        &self.trace
    }

    /// Drain newly dispatched tasks for the Host to execute.
    pub(crate) fn take_dispatches(&mut self) -> Vec<QueryDispatch> {
        self.pending_dispatches.drain(..).collect()
    }

    /// Cancel an active query: no report is sealed and later replies are
    /// ignored. Returns false if the session already terminated.
    pub(crate) fn cancel(&mut self) -> bool {
        if self.terminal.is_some() {
            return false;
        }
        let Some(next) = self.stage.step(query_flow::Event::Cancelled) else {
            return false;
        };
        self.pending_dispatches.clear();
        self.field_requirements_outstanding.clear();
        self.reconcile_phase = None;
        let from = self.stage;
        self.stage = next;
        self.trace.push(QueryEdge {
            from,
            event: query_flow::Event::Cancelled,
            to: next,
        });
        self.terminal = Some(QueryTerminal::Cancelled);
        true
    }

    /// Consume one external reply. Source origin, expected kind, frozen
    /// target, duplicate and per-key correlation are decided only here; only
    /// expected, correlated, non-duplicate replies for the current stage
    /// advance the session.
    pub(crate) fn accept_reply(&mut self, reply: QueryReply) -> ReplyDisposition {
        if let Some(error) = source_origin_violation(&reply) {
            return ReplyDisposition::RejectedSource(error);
        }
        if self.terminal.is_some() {
            self.record_contract_error("reply arrived after the query reached a terminal state");
            return ReplyDisposition::IgnoredTerminal;
        }
        match self.stage {
            query_flow::State::Collect => self.accept_collect_reply(reply),
            query_flow::State::FillFields => self.accept_field_reply(reply),
            _ => {
                self.record_contract_error("reply has no matching dispatched query task");
                ReplyDisposition::IgnoredWrongType
            }
        }
    }

    /// Consume the single Host-owned ReconcilePositions attribution answer for
    /// the current permit. Only the phase that requested it accepts it; a
    /// mismatched target or out-of-order answer never advances the session.
    pub(crate) fn accept_reconciled(&mut self, attributed: AttributedDataset) -> ReplyDisposition {
        if self.terminal.is_some() {
            self.record_contract_error(
                "reconcile answer arrived after the query reached a terminal state",
            );
            return ReplyDisposition::IgnoredTerminal;
        }
        let Some(phase) = self.reconcile_phase.take() else {
            self.record_contract_error("reconcile answer has no matching dispatched query task");
            return ReplyDisposition::IgnoredWrongType;
        };
        if attributed.target != self.target {
            self.reconcile_phase = Some(phase);
            self.record_contract_error(
                "stale reconcile answer does not match the frozen query target",
            );
            return ReplyDisposition::IgnoredStaleTarget;
        }
        self.apply_reconciled(phase, attributed);
        ReplyDisposition::Accepted
    }

    fn record_contract_error(&mut self, message: &str) {
        self.contract_errors.push(SafeError::new(
            SafeErrorCode::ContractViolation,
            message.to_string(),
        ));
    }

    fn advance(&mut self, event: query_flow::Event) {
        if let Some(next) = self.stage.step(event) {
            let from = self.stage;
            self.stage = next;
            self.trace.push(QueryEdge {
                from,
                event,
                to: next,
            });
        }
    }

    fn accept_collect_reply(&mut self, reply: QueryReply) -> ReplyDisposition {
        let kind = reply.kind;
        if kind != ReplyKind::Sections && kind != ReplyKind::Accounts {
            self.record_contract_error("reply task type is not expected while collecting evidence");
            return ReplyDisposition::IgnoredWrongType;
        }
        if reply.subject_key.is_some() {
            self.record_contract_error(
                "collection reply carried an unexpected subject correlation",
            );
            return ReplyDisposition::IgnoredWrongType;
        }
        if reply.evidence.target != self.target {
            self.record_contract_error("stale reply target does not match the frozen query target");
            return ReplyDisposition::IgnoredStaleTarget;
        }

        let already_received = match kind {
            ReplyKind::Sections => self.collect_sections.is_some(),
            ReplyKind::Accounts => self.collect_accounts.is_some(),
            _ => false,
        };
        if already_received {
            self.record_contract_error("duplicate terminal result for a collected source");
            return ReplyDisposition::IgnoredDuplicate;
        }
        if !self.pending_collect.contains(&kind) {
            self.record_contract_error("reply has no matching dispatched collection task");
            return ReplyDisposition::IgnoredWrongType;
        }

        self.pending_collect.retain(|pending| *pending != kind);
        match kind {
            ReplyKind::Sections => self.collect_sections = Some(reply.evidence),
            ReplyKind::Accounts => self.collect_accounts = Some(reply.evidence),
            _ => unreachable!(),
        }

        if self.pending_collect.is_empty() {
            self.reconcile_phase = Some(ReconcilePhase::AfterCollect);
            let dataset = self.collect_dataset();
            self.pending_dispatches
                .push_back(QueryDispatch::Reconcile(dataset));
        }
        ReplyDisposition::Accepted
    }

    fn accept_field_reply(&mut self, reply: QueryReply) -> ReplyDisposition {
        if reply.kind != ReplyKind::Fields {
            if (reply.kind == ReplyKind::Sections && self.collect_sections.is_some())
                || (reply.kind == ReplyKind::Accounts && self.collect_accounts.is_some())
            {
                self.record_contract_error(
                    "duplicate terminal result for an already collected source",
                );
                return ReplyDisposition::IgnoredDuplicate;
            }
            self.record_contract_error(
                "reply task type is not expected while supplementing fields",
            );
            return ReplyDisposition::IgnoredWrongType;
        }
        if reply.evidence.target != self.target {
            self.record_contract_error("stale reply target does not match the frozen query target");
            return ReplyDisposition::IgnoredStaleTarget;
        }
        let Some(key) = reply.subject_key else {
            self.record_contract_error("field supplement reply has no subject correlation");
            return ReplyDisposition::IgnoredWrongType;
        };
        if self.accepted_fields.contains_key(&key) {
            self.record_contract_error("duplicate terminal result for a supplemented field key");
            return ReplyDisposition::IgnoredDuplicate;
        }
        if !self.field_requirements_outstanding.contains_key(&key) {
            self.record_contract_error("field supplement reply has no matching dispatched request");
            return ReplyDisposition::IgnoredWrongType;
        }

        self.field_requirements_outstanding.remove(&key);
        self.accepted_fields.insert(key, reply.evidence);

        if self.field_requirements_outstanding.is_empty() {
            self.reconcile_phase = Some(ReconcilePhase::BeforeSeal);
            let dataset = self.finish_field_dataset();
            self.pending_dispatches
                .push_back(QueryDispatch::Reconcile(dataset));
        }
        ReplyDisposition::Accepted
    }

    fn apply_reconciled(&mut self, phase: ReconcilePhase, attributed: AttributedDataset) {
        match phase {
            ReconcilePhase::AfterCollect => self.apply_after_collect(attributed),
            ReconcilePhase::BeforeSeal => self.apply_before_seal(attributed),
        }
    }

    fn apply_after_collect(&mut self, attributed: AttributedDataset) {
        let assessment = SealReportSession::assess(&attributed);
        if !assessment.usable_facts {
            self.advance(query_flow::Event::NoUsableFacts);
            let report = self.seal_internal(&attributed, Vec::new());
            self.reports_emitted += 1;
            let terminal = QueryTerminal::Error(report.clone());
            self.report = Some(report);
            self.terminal = Some(terminal);
            return;
        }
        self.advance(query_flow::Event::FactsAvailable);

        let keys = attributed_keys(&attributed);
        let mut planned = Vec::new();
        for key in keys {
            let requirements = self.plan.requirements_for(key.kind);
            if requirements.is_empty() {
                continue;
            }
            // Missing fields for one key are grouped by their explicit field
            // pricing into neutral supplement groups inside one per-key
            // requirement; field-to-source mapping stays with the source.
            let mut grouped: Vec<(PricingBasis, Vec<FieldId>)> = Vec::new();
            for requirement in requirements {
                if has_known_field(&attributed, &key, &requirement.field) {
                    continue;
                }
                if let Some((_, fields)) = grouped
                    .iter_mut()
                    .find(|(pricing, _)| *pricing == requirement.pricing)
                {
                    if !fields.contains(&requirement.field) {
                        fields.push(requirement.field.clone());
                    }
                } else {
                    grouped.push((requirement.pricing.clone(), vec![requirement.field.clone()]));
                }
            }
            if !grouped.is_empty() {
                planned.push((key, grouped));
            }
        }

        if planned.is_empty() {
            self.advance(query_flow::Event::NoMoreFields);
            self.dispatch_seal(attributed, Vec::new());
            return;
        }

        self.advance(query_flow::Event::NeedsFields);
        for (key, grouped) in planned {
            let groups: Vec<FieldSupplementGroup> = grouped
                .into_iter()
                .map(|(pricing, fields)| FieldSupplementGroup { fields, pricing })
                .collect();
            let requirement = FieldSupplementRequirement {
                target: self.target.clone(),
                key: key.clone(),
                groups,
            };
            self.field_requirements_outstanding
                .insert(key, requirement.clone());
            self.pending_dispatches
                .push_back(QueryDispatch::Fields(requirement));
        }
    }

    fn apply_before_seal(&mut self, attributed: AttributedDataset) {
        let missing_fields = missing_required_fields(&attributed, &self.plan);
        self.advance(query_flow::Event::FieldsResolved);
        self.dispatch_seal(attributed, missing_fields);
    }

    fn dispatch_seal(
        &mut self,
        dataset: AttributedDataset,
        missing_fields: Vec<MissingRequiredField>,
    ) {
        self.pending_dispatches
            .push_back(QueryDispatch::Seal(SealRequest {
                binding: self.frozen_binding.clone(),
                dataset,
                missing_fields,
            }));
    }

    /// Consume the Host-driven SealReport answer. Only the Seal stage accepts
    /// it; the answer itself is the single source of completeness, empty-set
    /// evidence, gaps and stable ordering.
    pub(crate) fn accept_sealed(&mut self, outcome: SealReportOutcome) -> ReplyDisposition {
        if self.terminal.is_some() {
            self.record_contract_error(
                "seal answer arrived after the query reached a terminal state",
            );
            return ReplyDisposition::IgnoredTerminal;
        }
        if self.stage != query_flow::State::Seal {
            self.record_contract_error("seal answer has no matching dispatched query task");
            return ReplyDisposition::IgnoredWrongType;
        }
        let (event, report, terminal) = match outcome {
            SealReportOutcome::Complete(report) => (
                query_flow::Event::SealedComplete,
                report.clone(),
                QueryTerminal::Complete(report),
            ),
            SealReportOutcome::Partial(report) => (
                query_flow::Event::SealedPartial,
                report.clone(),
                QueryTerminal::Partial(report),
            ),
            SealReportOutcome::Error(report) => (
                query_flow::Event::SealedError,
                report.clone(),
                QueryTerminal::Error(report),
            ),
            SealReportOutcome::InvalidEvidence(error) | SealReportOutcome::Failed(error) => {
                self.record_contract_error(&error.message);
                return ReplyDisposition::RejectedSource(error);
            }
        };
        self.advance(event);
        self.reports_emitted += 1;
        self.report = Some(report);
        self.terminal = Some(terminal);
        ReplyDisposition::Accepted
    }

    /// Seal an early no-usable-facts report through the same SealReport
    /// operation; no Host dispatch is needed because the flow terminates at
    /// ErrorReport from NoUsableFacts.
    fn seal_internal(
        &mut self,
        dataset: &AttributedDataset,
        missing_fields: Vec<MissingRequiredField>,
    ) -> Report {
        let mut session = SealReportSession::new();
        match session.advance(SealReportInput::Start(SealReportStart {
            request: SealRequest {
                binding: self.frozen_binding.clone(),
                dataset: dataset.clone(),
                missing_fields,
            },
        })) {
            SealReportOutcome::Complete(report)
            | SealReportOutcome::Partial(report)
            | SealReportOutcome::Error(report) => report,
            SealReportOutcome::InvalidEvidence(error) | SealReportOutcome::Failed(error) => {
                self.record_contract_error(&error.message);
                self.error_seal_report(&error, "discard the mismatched task result and retry")
            }
        }
    }

    fn error_seal_report(&self, error: &SafeError, next_step: &str) -> Report {
        let mut session = SealReportSession::new();
        match session.seal_error(SealErrorStart {
            binding: self.frozen_binding.clone(),
            scope: Some(self.target.scope.clone()),
            target: Some(self.target.clone()),
            observed_at: self.target.read_started_at,
            page_version: self.target.page_version.clone(),
            error: error.clone(),
            next_step: next_step.to_string(),
        }) {
            SealReportOutcome::Error(report) => report,
            other => unreachable!("error sealing must answer Error, got {other:?}"),
        }
    }

    fn collect_dataset(&self) -> Dataset {
        let mut dataset = Dataset {
            target: self.target.clone(),
            observations: Vec::new(),
            conflicts: Vec::new(),
            sections: Vec::new(),
            accounts: Vec::new(),
            issues: Vec::new(),
            slot_range: None,
            observed_at: self.target.read_started_at,
        };

        if let Some(evidence) = &self.collect_sections {
            merge_evidence(&mut dataset, evidence, None);
        }
        if let Some(evidence) = &self.collect_accounts {
            merge_evidence(&mut dataset, evidence, None);
        }

        dataset
    }

    fn finish_field_dataset(&self) -> Dataset {
        let mut dataset = self.collect_dataset();
        for (key, evidence) in &self.accepted_fields {
            merge_evidence(&mut dataset, evidence, Some(key));
        }
        dataset
    }
}

fn source_origin_violation(reply: &QueryReply) -> Option<SafeError> {
    let (expected, message) = match reply.kind {
        ReplyKind::Sections => (
            SourceOrigin::PortfolioApi,
            "portfolio task returned evidence from an unexpected source type",
        ),
        ReplyKind::Accounts => (
            SourceOrigin::KlendProgram,
            "KLend task returned evidence from an unexpected source type",
        ),
        ReplyKind::Fields => (
            SourceOrigin::MetricsApi,
            "metrics task returned evidence from an unexpected source type",
        ),
        ReplyKind::Other => return None,
    };
    if reply.evidence.source.origin != expected {
        Some(SafeError::new(
            SafeErrorCode::ContractViolation,
            message.to_string(),
        ))
    } else {
        None
    }
}

fn merge_evidence(
    dataset: &mut Dataset,
    evidence: &ExternalEvidence,
    subject: Option<&PositionKey>,
) {
    dataset
        .observations
        .extend(evidence.observations.iter().cloned());
    dataset.sections.extend(evidence.sections.iter().cloned());
    dataset.accounts.extend(evidence.accounts.iter().cloned());
    dataset.issues.extend(evidence.issues.iter().cloned());
    if let Some(issue) = issue_for_evidence_outcome(evidence, subject)
        && !evidence
            .issues
            .iter()
            .any(|existing| existing.code == issue.code)
    {
        dataset.issues.push(issue);
    }
    dataset.slot_range =
        crate::query::seal::combine_slot_range_with_range(dataset.slot_range, evidence.slot_range);
    dataset.observed_at = dataset.observed_at.max(evidence.observed_at);
    for section in &evidence.sections {
        dataset.observed_at = dataset.observed_at.max(section.read_at);
        dataset.slot_range =
            crate::query::seal::combine_slot_ranges(dataset.slot_range, [section.applied_slot]);
    }
    for observation in &evidence.observations {
        dataset.observed_at = dataset.observed_at.max(observation.observed_at);
        dataset.slot_range =
            crate::query::seal::combine_slot_ranges(dataset.slot_range, [observation.slot]);
    }
    for account in &evidence.accounts {
        dataset.observed_at = dataset.observed_at.max(account.observed_at);
        dataset.slot_range =
            crate::query::seal::combine_slot_ranges(dataset.slot_range, [account.slot]);
    }
}

fn attributed_keys(dataset: &AttributedDataset) -> Vec<PositionKey> {
    let mut keys = BTreeSet::new();
    for observation in &dataset.observations {
        keys.insert(observation.key.clone());
    }
    for conflict in &dataset.conflicts {
        keys.insert(conflict.key.clone());
    }
    keys.into_iter().collect()
}

fn is_known_value(value: &ObservationValue) -> bool {
    matches!(
        value,
        ObservationValue::Decimal(_) | ObservationValue::Boolean(_) | ObservationValue::Text(_)
    )
}

fn has_known_field(dataset: &AttributedDataset, key: &PositionKey, field: &FieldId) -> bool {
    dataset.observations.iter().any(|observation| {
        observation.key == *key && observation.field == *field && is_known_value(&observation.value)
    })
}

fn missing_required_fields(
    dataset: &AttributedDataset,
    plan: &QueryPlan,
) -> Vec<MissingRequiredField> {
    let mut missing = Vec::new();
    for key in attributed_keys(dataset) {
        let requirements = plan.requirements_for(key.kind);
        if requirements.is_empty() {
            continue;
        }
        for requirement in requirements {
            let field = &requirement.field;
            let any_observation = dataset
                .observations
                .iter()
                .any(|observation| observation.key == key && observation.field == *field);
            let known = has_known_field(dataset, &key, field);
            if any_observation || known {
                continue;
            }
            missing.push(MissingRequiredField {
                key: key.clone(),
                field: field.clone(),
            });
        }
    }
    missing
}
