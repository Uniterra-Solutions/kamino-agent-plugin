//! Abstract task declarations, write authority and evidence contracts.
//!
//! The Host is the only actor that owns shared-setting write authority. Task
//! declarations state their input/output types and authority; binding tasks
//! only hand back a [`ConditionalWriteProposal`] and the conditional store task
//! is the sole task marked [`WriteAuthority::HostExclusiveSharedWrite`].

use std::fmt;
use std::marker::PhantomData;

use serde::{Deserialize, Serialize};

use crate::data::*;
use crate::kernel::BoundaryValue;

pub mod positions;

pub use positions::{
    CONFIG_VERSION, CONTRACT_VERSION, JSON_SCHEMA_VERSION, PAGE_VERSION, REFERENCE_DATE,
    field_catalog, load_field_catalog, load_source_map, load_value_semantics, load_versions,
    source_map, value_semantics, versions,
};

/// Who may perform a task's write side effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WriteAuthority {
    /// Reads settings or injects pure values only.
    ReadOnly,
    /// Returns a conditional proposal; never writes settings itself.
    ProposeConditionalWrite,
    /// Host-owned, cross-process locked conditional store with revision check.
    HostExclusiveSharedWrite,
}

impl BoundaryValue for WriteAuthority {}

/// Stable task identifiers used by table-driven host wiring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    ValidateAddress,
    ReadBinding,
    ConfirmRebind,
    StoreBinding,
    CreateQueryTarget,
    CollectPortfolio,
    CollectKlend,
    CollectMetrics,
    ReconcilePositions,
    SealReport,
    ProjectOutput,
}

impl BoundaryValue for TaskKind {}

/// Runtime declaration passed to the host by value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TaskDescriptor {
    pub kind: TaskKind,
    pub input_type: &'static str,
    pub output_type: &'static str,
    pub authority: WriteAuthority,
}

/// Compile-time contract for one abstract task.
pub trait TaskContract {
    type Input;
    type Output;
    const KIND: TaskKind;
    const AUTHORITY: WriteAuthority;

    fn descriptor() -> TaskDescriptor {
        TaskDescriptor {
            kind: Self::KIND,
            input_type: std::any::type_name::<Self::Input>(),
            output_type: std::any::type_name::<Self::Output>(),
            authority: Self::AUTHORITY,
        }
    }
}

/// Raw address input wrapper whose debug/display never echoes the text.
pub struct AddressCandidate(String);

impl AddressCandidate {
    pub fn from_input(raw: String) -> Self {
        Self(raw)
    }

    /// Validate through the single public-address constructor; rejection text
    /// is fixed and never echoes the candidate.
    pub fn validate(&self) -> Result<WalletAddress, AddressError> {
        WalletAddress::parse(&self.0)
    }
}

impl fmt::Debug for AddressCandidate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AddressCandidate(<redacted>)")
    }
}

impl fmt::Display for AddressCandidate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted address input>")
    }
}

/// Classification of a processed result before any report projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessResultClass {
    Completed,
    Refused,
    Unavailable,
    Failed,
}

impl BoundaryValue for ProcessResultClass {}

/// Terminal result of one task invocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcessResult<T> {
    Completed(T),
    Refused(SafeError),
    Unavailable(SafeError),
    Failed(SafeError),
}

impl<T: BoundaryValue> BoundaryValue for ProcessResult<T> {}

impl<T> ProcessResult<T> {
    pub fn class(&self) -> ProcessResultClass {
        match self {
            ProcessResult::Completed(_) => ProcessResultClass::Completed,
            ProcessResult::Refused(_) => ProcessResultClass::Refused,
            ProcessResult::Unavailable(_) => ProcessResultClass::Unavailable,
            ProcessResult::Failed(_) => ProcessResultClass::Failed,
        }
    }

    pub fn is_completed(&self) -> bool {
        matches!(self, ProcessResult::Completed(_))
    }

    pub fn error(&self) -> Option<&SafeError> {
        match self {
            ProcessResult::Refused(error)
            | ProcessResult::Unavailable(error)
            | ProcessResult::Failed(error) => Some(error),
            ProcessResult::Completed(_) => None,
        }
    }
}

/// Explicit rebind confirmation answer from interactive or stdin input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfirmationOutcome {
    Confirmed,
    Cancelled,
    Unconfirmed,
}

impl BoundaryValue for ConfirmationOutcome {}

/// New and old verified addresses shown before asking for confirmation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RebindConfirmation {
    pub scope: Scope,
    pub current: WalletAddress,
    pub proposed: WalletAddress,
}

impl BoundaryValue for RebindConfirmation {}

/// A proposed conditional change guarded by the old revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConditionalWriteProposal {
    pub scope: Scope,
    pub expected_revision: Revision,
    pub change: BindingChange,
}

impl BoundaryValue for ConditionalWriteProposal {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum BindingChange {
    Set(WalletAddress),
    Clear,
}

impl BoundaryValue for BindingChange {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteConflict {
    pub expected: Revision,
    pub actual: Revision,
}

impl BoundaryValue for WriteConflict {}

/// Four terminal store answers; an uncertain outcome must never claim old or
/// new value without re-reading and verifying.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StoreWriteResult {
    Applied(Revision),
    Conflict(WriteConflict),
    NotSubmitted(SafeError),
    Uncertain(SafeError),
}

impl BoundaryValue for StoreWriteResult {}

/// Inputs to freeze a query target after reading the binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryTargetRequest {
    pub request_id: RequestId,
    pub scope: Scope,
    pub binding: Binding,
    pub page_version: PageVersion,
    pub read_started_at: Timestamp,
}

impl BoundaryValue for QueryTargetRequest {}

/// Request to read the portfolio source for a frozen target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortfolioReadRequest {
    pub target: QueryTarget,
    pub sections: Vec<PortfolioSection>,
}

impl BoundaryValue for PortfolioReadRequest {}

/// Request to scan KLend directly for accounts owned by the frozen wallet,
/// independent of any market list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KlendReadRequest {
    pub target: QueryTarget,
    pub program_id: AccountId,
}

impl BoundaryValue for KlendReadRequest {}

/// One field answer class from a supplement/metrics source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FieldAnswer {
    Known(Box<Observation>),
    Partial(Vec<Observation>, Issue),
    Unavailable(Issue),
    Undetermined(Issue),
}

impl BoundaryValue for FieldAnswer {}

/// Pricing basis accepted by metric reads; periods are never defaulted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Currency {
    Usd,
    Token,
}

impl BoundaryValue for Currency {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationPeriod {
    SevenDays,
    ThirtyDays,
    AllTime,
    SinceInception,
    Unknown,
}

impl BoundaryValue for ObservationPeriod {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PricingBasis {
    pub currency: Currency,
    pub period: ObservationPeriod,
}

impl BoundaryValue for PricingBasis {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldRequest {
    pub target: QueryTarget,
    pub key: PositionKey,
    pub fields: Vec<FieldId>,
    pub pricing: PricingBasis,
}

impl BoundaryValue for FieldRequest {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricsReadRequest {
    pub target: QueryTarget,
    pub requests: Vec<FieldRequest>,
}

impl BoundaryValue for MetricsReadRequest {}

/// Why an external read stopped early. Every variant still terminates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    PaginationInterrupted,
    Timeout,
    Rejected,
    LimitReached,
    DuplicateCursor,
    SourceFailed,
    Unsupported,
}

impl BoundaryValue for StopReason {}

/// Terminal classification of one external evidence read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceOutcome {
    Complete,
    Partial(StopReason),
    Unsupported,
    Rejected,
    TimedOut,
    LimitReached,
    DuplicateCursor,
    Failed,
}

impl BoundaryValue for EvidenceOutcome {}

/// Scope that was not examined because an external read stopped early.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnexaminedScope {
    pub description: String,
    pub section: Option<PortfolioSection>,
}

impl BoundaryValue for UnexaminedScope {}

/// All evidence returned by one external read task; errors are never swallowed
/// by an empty observation list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalEvidence {
    pub target: QueryTarget,
    pub source: SourceRef,
    pub outcome: EvidenceOutcome,
    pub observations: Vec<Observation>,
    pub sections: Vec<SectionEvidence>,
    pub accounts: Vec<AccountEvidence>,
    pub issues: Vec<Issue>,
    pub unexamined: Vec<UnexaminedScope>,
    pub observed_at: Timestamp,
    pub slot_range: Option<SlotRange>,
}

impl BoundaryValue for ExternalEvidence {}

/// Requirement extracted from the page field catalog for one field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldRequirement {
    pub field: FieldId,
    pub group: String,
    pub applies_when: String,
    pub unit: String,
    pub source: SourceOrigin,
    pub source_time: String,
    pub requires_metrics: bool,
    pub verification: FieldRequirementStatus,
}

impl BoundaryValue for FieldRequirement {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldRequirementStatus {
    Verified,
    PendingVerification,
}

impl BoundaryValue for FieldRequirementStatus {}

impl FieldRequirement {
    pub fn from_contract(contract: &positions::FieldContract) -> Self {
        let source = match contract.source.kind.as_str() {
            "portfolio_api" => SourceOrigin::PortfolioApi,
            "klend_program" => SourceOrigin::KlendProgram,
            "metrics_api" => SourceOrigin::MetricsApi,
            "local_settings" => SourceOrigin::LocalSettings,
            "host_clock" => SourceOrigin::HostClock,
            "evidence_reduction" => SourceOrigin::EvidenceReduction,
            _ => SourceOrigin::Contract,
        };
        let requires_metrics = matches!(
            contract.source.kind.as_str(),
            "metrics_api" | "portfolio_api"
        ) && (contract.id.contains("pnl")
            || contract.id.contains("apy")
            || contract.id.contains("apr")
            || contract.id.contains("yield")
            || contract.id.contains("usd"));
        Self {
            field: FieldId::new(contract.id.clone()),
            group: contract.group.clone(),
            applies_when: contract.applies_when.clone(),
            unit: contract.unit.clone(),
            source,
            source_time: contract.source_time.clone(),
            requires_metrics,
            verification: if contract.verification.status == "pending" {
                FieldRequirementStatus::PendingVerification
            } else {
                FieldRequirementStatus::Verified
            },
        }
    }
}

/// Reconciled records/groups before report sealing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconciledPositions {
    pub records: Vec<PositionRecord>,
    pub groups: Vec<PositionGroup>,
    pub conflicts: Vec<ConflictingObservation>,
    pub issues: Vec<Issue>,
}

impl BoundaryValue for ReconciledPositions {}

/// Input to the seal operation: frozen binding and evidence dataset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealRequest {
    pub binding: Binding,
    pub dataset: Dataset,
}

impl BoundaryValue for SealRequest {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputMode {
    Text,
    Json,
}

impl BoundaryValue for OutputMode {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputRequest {
    pub report: Report,
    pub mode: OutputMode,
}

impl BoundaryValue for OutputRequest {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderedOutput {
    pub mode: OutputMode,
    pub content: String,
}

impl BoundaryValue for RenderedOutput {}

/// Raw address input must be validated before display; invalid or sensitive
/// input is refused with a fixed reason that never repeats the input.
pub struct ValidateAddressTask;
impl TaskContract for ValidateAddressTask {
    type Input = AddressCandidate;
    type Output = ProcessResult<WalletAddress>;
    const KIND: TaskKind = TaskKind::ValidateAddress;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Reads the single binding or reports a setting error; never writes.
pub struct ReadBindingTask;
impl TaskContract for ReadBindingTask {
    type Input = Scope;
    type Output = ProcessResult<Binding>;
    const KIND: TaskKind = TaskKind::ReadBinding;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Asks for explicit confirmation of old/new addresses before a rebind.
pub struct ConfirmRebindTask;
impl TaskContract for ConfirmRebindTask {
    type Input = RebindConfirmation;
    type Output = ProcessResult<ConfirmationOutcome>;
    const KIND: TaskKind = TaskKind::ConfirmRebind;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// The only task allowed to write/delete local binding settings; Host injects
/// the exclusive shared write authority and store plugin performs the locked
/// conditional replacement under the revision guard.
pub struct StoreBindingTask;
impl TaskContract for StoreBindingTask {
    type Input = ConditionalWriteProposal;
    type Output = StoreWriteResult;
    const KIND: TaskKind = TaskKind::StoreBinding;
    const AUTHORITY: WriteAuthority = WriteAuthority::HostExclusiveSharedWrite;
}

/// Freezes the verified binding into an immutable query target.
pub struct CreateQueryTargetTask;
impl TaskContract for CreateQueryTargetTask {
    type Input = QueryTargetRequest;
    type Output = ProcessResult<QueryTarget>;
    const KIND: TaskKind = TaskKind::CreateQueryTarget;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Portfolio plugin read returning product records and sync evidence.
pub struct CollectPortfolioTask;
impl TaskContract for CollectPortfolioTask {
    type Input = PortfolioReadRequest;
    type Output = ExternalEvidence;
    const KIND: TaskKind = TaskKind::CollectPortfolio;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// KLend plugin read returning account facts, reserve conversions and gaps.
pub struct CollectKlendTask;
impl TaskContract for CollectKlendTask {
    type Input = KlendReadRequest;
    type Output = ExternalEvidence;
    const KIND: TaskKind = TaskKind::CollectKlend;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Metrics plugin read returning field facts and quality.
pub struct CollectMetricsTask;
impl TaskContract for CollectMetricsTask {
    type Input = MetricsReadRequest;
    type Output = ExternalEvidence;
    const KIND: TaskKind = TaskKind::CollectMetrics;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Reconciles attributed equity keys, field catalog and evidence.
pub struct ReconcilePositionsTask;
impl TaskContract for ReconcilePositionsTask {
    type Input = Dataset;
    type Output = ProcessResult<ReconciledPositions>;
    const KIND: TaskKind = TaskKind::ReconcilePositions;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Seals the single report once from evidence.
pub struct SealReportTask;
impl TaskContract for SealReportTask {
    type Input = SealRequest;
    type Output = ProcessResult<Report>;
    const KIND: TaskKind = TaskKind::SealReport;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Projects one report into text or one parseable JSON document.
pub struct ProjectOutputTask;
impl TaskContract for ProjectOutputTask {
    type Input = OutputRequest;
    type Output = ProcessResult<RenderedOutput>;
    const KIND: TaskKind = TaskKind::ProjectOutput;
    const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;
}

/// Phantom marker helper for downstream table-driven hosts that need to name
/// the pair of input/output types without instantiating a task.
pub struct TaskSignature<I, O>(PhantomData<fn(I) -> O>);

impl<I, O> TaskSignature<I, O> {
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

impl<I, O> Default for TaskSignature<I, O> {
    fn default() -> Self {
        Self::new()
    }
}
