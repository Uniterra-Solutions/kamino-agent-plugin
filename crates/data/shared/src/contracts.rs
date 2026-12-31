//! Cross-boundary request, result and evidence data shapes.
//!
//! Task declarations (task kinds, write authority and marker structs) live in
//! the components crate; this module holds only the pure data and result
//! shapes exchanged across task boundaries.

use std::fmt;

use serde::{Deserialize, Serialize};
use uniclaviger_kernel::data;

use crate::shapes::*;

data! {
    /// Raw address input wrapper whose debug/display never echoes the text.
    pub struct AddressCandidate(String);
}

impl AddressCandidate {
    pub fn from_input(raw: String) -> Self {
        Self(raw)
    }

    /// Raw untrusted text for the address validation component only. It is
    /// never formatted, logged or returned in an error by this type.
    pub fn raw_input(&self) -> &str {
        &self.0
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

data! {
    /// Classification of a processed result before any report projection.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ProcessResultClass {
        Completed,
        Refused,
        Unavailable,
        Failed,
    }
}

data! {
    /// Terminal result of one task invocation.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub enum ProcessResult<T> {
        Completed(T),
        Refused(SafeError),
        Unavailable(SafeError),
        Failed(SafeError),
    }
}

data! {
    /// Explicit rebind confirmation answer from interactive or stdin input.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ConfirmationOutcome {
        Confirmed,
        Cancelled,
        Unconfirmed,
    }
}

data! {
    /// New and old verified addresses shown before asking for confirmation.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct RebindConfirmation {
        pub scope: Scope,
        pub current: WalletAddress,
        pub proposed: WalletAddress,
    }
}

data! {
    /// A proposed conditional change guarded by the old revision.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ConditionalWriteProposal {
        pub scope: Scope,
        pub expected_revision: Revision,
        pub change: BindingChange,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub enum BindingChange {
        Set(WalletAddress),
        Clear,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct WriteConflict {
        pub expected: Revision,
        pub actual: Revision,
    }
}

data! {
    /// Four terminal store answers; an uncertain outcome must never claim old or
    /// new value without re-reading and verifying.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub enum StoreWriteResult {
        Applied(Revision),
        Conflict(WriteConflict),
        NotSubmitted(SafeError),
        Uncertain(SafeError),
    }
}

data! {
    /// Inputs to freeze a query target after reading the binding.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct QueryTargetRequest {
        pub request_id: RequestId,
        pub scope: Scope,
        pub binding: Binding,
        pub page_version: PageVersion,
        pub read_started_at: Timestamp,
    }
}

data! {
    /// Request to read the portfolio source for a frozen target.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct PortfolioReadRequest {
        pub target: QueryTarget,
        pub sections: Vec<PortfolioSection>,
    }
}

data! {
    /// Request to scan KLend directly for accounts owned by the frozen wallet,
    /// independent of any market list.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct KlendReadRequest {
        pub target: QueryTarget,
        pub program_id: AccountId,
    }
}

data! {
    /// One field answer class from a supplement/metrics source.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub enum FieldAnswer {
        Known(Box<Observation>),
        Partial(Vec<Observation>, Issue),
        Unavailable(Issue),
        Undetermined(Issue),
    }
}

data! {
    /// Pricing basis accepted by metric reads; periods are never defaulted.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Currency {
        Usd,
        Token,
    }
}

data! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ObservationPeriod {
        SevenDays,
        ThirtyDays,
        AllTime,
        SinceInception,
        Current,
        Unknown,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct PricingBasis {
        pub currency: Currency,
        pub period: ObservationPeriod,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct FieldRequest {
        pub target: QueryTarget,
        pub key: PositionKey,
        pub fields: Vec<FieldId>,
        pub pricing: PricingBasis,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct MetricsReadRequest {
        pub target: QueryTarget,
        pub requests: Vec<FieldRequest>,
    }
}

data! {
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
}

data! {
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
}

data! {
    /// Scope that was not examined because an external read stopped early.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct UnexaminedScope {
        pub description: String,
        pub section: Option<PortfolioSection>,
    }
}

data! {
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
}

data! {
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
}

data! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum FieldRequirementStatus {
        Verified,
        PendingVerification,
    }
}

data! {
    /// Reconcile answer for one attributed observation field against the page
    /// field catalog. Applicability facts stay separate from query gap issues.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum FieldApplicabilityStatus {
        Mapped,
        Pending { reason: String },
        Unmapped,
    }
}

data! {
    /// Field catalog applicability answer for one attributed observation.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ObservationFieldApplicability {
        pub key: PositionKey,
        pub field: FieldId,
        pub status: FieldApplicabilityStatus,
    }
}

data! {
    /// Product/account applicability answer for one attributed position key:
    /// its display group plus the fields and accounts that apply to it.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct PositionFieldApplicability {
        pub key: PositionKey,
        pub group: PageGroup,
        pub fields: Vec<FieldId>,
        pub accounts: Vec<AccountId>,
        pub unknown_product: bool,
    }
}

data! {
    /// Display-group applicability answer: label, member sections and whether
    /// an account gap breaks this group's position count.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct PageGroupApplicability {
        pub group: PageGroup,
        pub label: String,
        pub sections: Vec<PortfolioSection>,
        pub obligation: bool,
    }
}

data! {
    /// Complete field/display-group applicability answer returned by the
    /// reconcile query projection, separated from query gap issues.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct AttributedFieldApplicability {
        pub observation_fields: Vec<ObservationFieldApplicability>,
        pub positions: Vec<PositionFieldApplicability>,
        pub groups: Vec<PageGroupApplicability>,
        pub group_breaking_issue_codes: Vec<IssueCode>,
    }
}

data! {
    /// Attribution and same-account identity answer for one frozen query
    /// dataset: target-attributed canonical observations/conflicts, rekeyed
    /// dataset issues, explicit foreign-observation attribution gaps, the
    /// reconcile-owned field/group applicability answer and the unchanged
    /// section/account coverage facts.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct AttributedDataset {
        pub target: QueryTarget,
        pub observations: Vec<Observation>,
        pub conflicts: Vec<ConflictingObservation>,
        pub issues: Vec<Issue>,
        pub foreign_issues: Vec<Issue>,
        pub field_applicability: AttributedFieldApplicability,
        pub sections: Vec<SectionEvidence>,
        pub accounts: Vec<AccountEvidence>,
        pub slot_range: Option<SlotRange>,
        pub observed_at: Timestamp,
    }
}

data! {
    /// Reconciled records/groups before report sealing.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ReconciledPositions {
        pub records: Vec<PositionRecord>,
        pub groups: Vec<PositionGroup>,
        pub conflicts: Vec<ConflictingObservation>,
        pub issues: Vec<Issue>,
    }
}

data! {
    /// One required field still absent after collection and field
    /// supplementation; SealReport turns this fact into the field gap.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct MissingRequiredField {
        pub key: PositionKey,
        pub field: FieldId,
    }
}

data! {
    /// Input to the SealReport operation: frozen binding, attributed evidence
    /// dataset and required fields still absent after supplementation.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SealRequest {
        pub binding: Binding,
        pub dataset: AttributedDataset,
        pub missing_fields: Vec<MissingRequiredField>,
    }
}

data! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum OutputMode {
        Text,
        Json,
    }
}

/// Read-only purpose notice rendered with every text projection. The notice
/// is declared data passed by the Host through the output task input; no
/// component implementation constant is imported by plugins.
pub const READ_ONLY_PURPOSE: &str = "read-only: this public address is used only as a query target; binding does not prove ownership or grant signing authority";

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct OutputRequest {
        pub report: Report,
        pub mode: OutputMode,
        pub read_only_purpose: String,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct RenderedOutput {
        pub mode: OutputMode,
        pub content: String,
    }
}
