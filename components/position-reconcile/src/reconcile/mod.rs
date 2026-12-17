//! Attribution, deduplication, conflict handling and page field mapping.
//!
//! Reconciliation operates only on the frozen [`Dataset`] and the embedded
//! page contract. It has no I/O and no clock. Its output is deterministic
//! regardless of the order in which observations, accounts or sections arrive.
//!
//! Identity rules:
//! * an observation belongs to a query only when `PositionKey.network` and
//!   `PositionKey.wallet` match the frozen target; other wallets and networks
//!   are never re-attributed;
//! * a position identity is `network + wallet + kind + subject`; identical
//!   content from another source is kept as provenance on the same record,
//!   while conflicting content for the same key/line/field keeps both
//!   observations and raises a gap;
//! * an observation without a unique key is preserved under a raw
//!   source+row identity and reported as [`IssueCode::MissingUniqueKey`];
//! * fields absent from `contracts/positions/field-catalog.json` raise
//!   [`IssueCode::UnmappedField`], and pending catalog entries stay explicit
//!   as [`IssueCode::PendingVerification`].

use std::collections::BTreeSet;

use crate::requirements::field_requirement_from_contract;
use kamino_agent_data::contracts::{FieldRequirement, ProcessResult, ReconciledPositions};
use kamino_agent_data::positions::{FieldCatalog, FieldContract, field_catalog, source_map};
use kamino_agent_data::shapes::*;

mod session;

pub use session::{ReconcileEdge, ReconcileSession, ReconcileTask, ReconcileTerminal};

kamino_agent_kernel::machine! {
    /// Reconciliation task stages from receiving a frozen dataset to sealing
    /// unique position records and display groups.
    ///
    /// Every stage consumes the answer class of its pure operation as an event
    /// and looks up the declared table; there is no scheduling, time or world
    /// progress state inside the machine. Terminal classes distinguish a clean
    /// result from one carrying explicit gaps or conflicts.
    pub reconcile_flow {
        initial: Receive;
        states { Receive, Attribute, Deduplicate, MapFields, Seal }
        terminal { Reconciled, ReconciledWithGaps }
        events {
            Received, Attributed, Deduplicated, Mapped,
            SealedClean, SealedWithGaps
        }
        open { Receive, Attribute, Deduplicate, MapFields, Seal }
        transitions {
            Receive { Received => Attribute }
            Attribute { Attributed => Deduplicate }
            Deduplicate { Deduplicated => MapFields }
            MapFields { Mapped => Seal }
            Seal {
                SealedClean => Reconciled,
                SealedWithGaps => ReconciledWithGaps,
            }
        }
    }
}

/// Reconcile attributed observations into unique position records and display
/// groups.
#[allow(dead_code)]
pub(crate) fn reconcile(dataset: &Dataset) -> ReconciledPositions {
    match reconcile_task(dataset.clone()) {
        ProcessResult::Completed(result) => result,
        ProcessResult::Refused(_) | ProcessResult::Unavailable(_) | ProcessResult::Failed(_) => {
            unreachable!("reconciliation always completes for a frozen dataset")
        }
    }
}

/// Task-shaped entry point for the table-driven host. The pure stage pipeline
/// is driven through the declared [`reconcile_flow`] machine and always ends
/// in a completed result carrying either clean records or explicit gaps.
#[allow(dead_code)]
pub(crate) fn reconcile_task(dataset: Dataset) -> ProcessResult<ReconciledPositions> {
    let mut session = ReconcileSession::new(dataset);
    session.run_to_terminal();
    session.into_result()
}

/// Map a field id to its embedded page contract entry.
#[allow(dead_code)]
pub(crate) fn map_field(field: &FieldId) -> Option<&'static FieldContract> {
    field_catalog().get(field.as_str())
}

/// Whether a field id is present in the page field catalog.
#[allow(dead_code)]
pub(crate) fn is_field_mapped(field: &FieldId) -> bool {
    map_field(field).is_some()
}

/// Typed field requirement extracted from the page contract.
#[allow(dead_code)]
pub(crate) fn field_requirement(field: &FieldId) -> Option<FieldRequirement> {
    map_field(field).map(field_requirement_from_contract)
}

/// Display group for an equity kind per `contracts/positions/source-map.json`.
pub(crate) fn group_for_kind(kind: EquityKind) -> PageGroup {
    match kind {
        EquityKind::Lending => PageGroup::Borrowing,
        EquityKind::Multiply => PageGroup::Multiply,
        EquityKind::Leverage => PageGroup::Leverage,
        EquityKind::Earn => PageGroup::Earn,
        EquityKind::PrivateCredit => PageGroup::PrivateCredit,
        EquityKind::Liquidity => PageGroup::Liquidity,
        EquityKind::Staking => PageGroup::Staking,
        EquityKind::WithdrawTicket => PageGroup::WithdrawTickets,
        EquityKind::Unknown => PageGroup::Supplemental,
    }
}

/// Display group for a portfolio section read from the embedded source map.
pub(crate) fn group_for_section(section: PortfolioSection) -> PageGroup {
    let map = source_map();
    if let Some(entry) = map
        .sections
        .iter()
        .find(|entry| entry.portfolio_section == section.as_str())
        && let Some(group) = page_group_from_str(&entry.page_group)
    {
        return group;
    }
    match section {
        PortfolioSection::Lending => PageGroup::Borrowing,
        PortfolioSection::Multiply => PageGroup::Multiply,
        PortfolioSection::Leverage => PageGroup::Leverage,
        PortfolioSection::Earn => PageGroup::Earn,
        PortfolioSection::PrivateCredit => PageGroup::PrivateCredit,
        PortfolioSection::Liquidity => PageGroup::Liquidity,
        PortfolioSection::Staking => PageGroup::Staking,
        PortfolioSection::WithdrawTickets => PageGroup::WithdrawTickets,
    }
}

/// Stable display label for a page group.
pub(crate) const fn group_label(group: PageGroup) -> &'static str {
    match group {
        PageGroup::Borrowing => "Borrowing",
        PageGroup::Multiply => "Multiply",
        PageGroup::Leverage => "Leverage",
        PageGroup::Earn => "Earn",
        PageGroup::PrivateCredit => "PrivateCredit",
        PageGroup::Liquidity => "Liquidity",
        PageGroup::Staking => "Staking",
        PageGroup::WithdrawTickets => "WithdrawTickets",
        PageGroup::Supplemental => "Supplemental",
    }
}

/// Whether an observed unit is compatible with a catalog unit string.
pub(crate) fn unit_matches_catalog(unit: &Unit, catalog_unit: &str) -> bool {
    match catalog_unit {
        "TokenAmount(decimals)" => matches!(unit, Unit::TokenAmount(_)),
        "Usd" => matches!(unit, Unit::Usd),
        "Ratio" => matches!(unit, Unit::Ratio),
        "Percent" => matches!(unit, Unit::Percent),
        "Count" => matches!(unit, Unit::Count),
        "Boolean" => matches!(unit, Unit::Boolean),
        "Text" => matches!(unit, Unit::Text),
        "Identifier" => matches!(unit, Unit::Identifier),
        "Slot" => matches!(unit, Unit::Slot),
        "Timestamp" => matches!(unit, Unit::Timestamp),
        "UnixMilliseconds" => matches!(unit, Unit::UnixMilliseconds),
        // Pending fields intentionally do not pin a unit yet.
        "PendingVerification" => true,
        _ => false,
    }
}

/// Field ids observed in the dataset that are absent from the page catalog.
#[allow(dead_code)]
pub(crate) fn unmapped_fields(dataset: &Dataset) -> Vec<FieldId> {
    let catalog = field_catalog();
    let mut fields = BTreeSet::new();
    for observation in dataset
        .observations
        .iter()
        .chain(dataset.conflicts.iter().flat_map(|c| [&c.first, &c.second]))
    {
        if catalog.get(observation.field.as_str()).is_none() {
            fields.insert(observation.field.clone());
        }
    }
    fields.into_iter().collect()
}

/// Issues for dataset observations whose field is absent from the page catalog.
#[allow(dead_code)]
pub(crate) fn unmapped_field_issues(dataset: &Dataset) -> Vec<Issue> {
    let catalog = field_catalog();
    let mut issues = Vec::new();
    for observation in dataset
        .observations
        .iter()
        .chain(dataset.conflicts.iter().flat_map(|c| [&c.first, &c.second]))
    {
        if catalog.get(observation.field.as_str()).is_none() {
            issues.push(unmapped_field_issue(&observation.field, &observation.key));
        }
    }
    sort_dedup_issues(issues)
}

/// Validate the embedded page catalog and source map mapping coverage.
///
/// Any catalog field with an unknown unit, source kind or group, or any
/// portfolio section without a mapped display group, yields a gap instead of
/// being silently treated as covered.
#[allow(dead_code)]
pub(crate) fn validate_field_catalog() -> Vec<Issue> {
    let catalog = field_catalog();
    let map = source_map();
    let mut issues = Vec::new();

    if catalog.page_version != map.page_version {
        issues.push(Issue {
            code: IssueCode::ContractViolation,
            affected: vec![AffectedItem::All],
            reason: format!(
                "field catalog page version {} differs from source map page version {}",
                catalog.page_version, map.page_version
            ),
            next_step: "align the page contract files before claiming field coverage".to_string(),
            retryable: false,
        });
    }

    for field in &catalog.fields {
        issues.extend(validate_field_contract(field));
        if field.verification.status == "pending" && catalog.pending_for(&field.id).is_none() {
            issues.push(Issue {
                code: IssueCode::PendingVerification,
                affected: vec![AffectedItem::Field(FieldId::new(field.id.clone()))],
                reason: format!(
                    "pending field {} has no explicit pending_verification entry",
                    field.id
                ),
                next_step: "document the pending verification reason and impact".to_string(),
                retryable: false,
            });
        }
    }

    for section in PortfolioSection::ALL {
        let Some(mapping) = map
            .sections
            .iter()
            .find(|entry| entry.portfolio_section == section.as_str())
        else {
            issues.push(Issue {
                code: IssueCode::UnmappedField,
                affected: vec![AffectedItem::Section(*section)],
                reason: format!(
                    "portfolio section {} has no source-map entry",
                    section.as_str()
                ),
                next_step: "add the section display group and dedup rule to the source map"
                    .to_string(),
                retryable: false,
            });
            continue;
        };
        if page_group_from_str(&mapping.page_group).is_none() {
            issues.push(Issue {
                code: IssueCode::UnmappedField,
                affected: vec![AffectedItem::Section(*section)],
                reason: format!(
                    "source-map section {} names an unmapped page group {}",
                    section.as_str(),
                    mapping.page_group
                ),
                next_step: "map the section to a declared display group".to_string(),
                retryable: false,
            });
        }
    }

    sort_dedup_issues(issues)
}

/// Validate one field contract entry against the declared units, groups and
/// source kinds. Exposed so tests can mutate a contract row and observe the
/// gap.
#[allow(dead_code)]
pub(crate) fn validate_field_contract(field: &FieldContract) -> Vec<Issue> {
    let mut issues = Vec::new();
    let affected = vec![AffectedItem::Field(FieldId::new(field.id.clone()))];

    if !is_known_catalog_unit(&field.unit) {
        issues.push(Issue {
            code: IssueCode::UnmappedField,
            affected: affected.clone(),
            reason: format!("field {} declares unmapped unit {}", field.id, field.unit),
            next_step: "map the field unit to a declared value unit".to_string(),
            retryable: false,
        });
    }
    if !is_known_source_kind(&field.source.kind) {
        issues.push(Issue {
            code: IssueCode::UnmappedField,
            affected: affected.clone(),
            reason: format!(
                "field {} declares unmapped source kind {}",
                field.id, field.source.kind
            ),
            next_step: "map the field source to a declared observation origin".to_string(),
            retryable: false,
        });
    }
    if !is_known_catalog_group(&field.group) {
        issues.push(Issue {
            code: IssueCode::UnmappedField,
            affected,
            reason: format!(
                "field {} declares unmapped display group {}",
                field.id, field.group
            ),
            next_step: "map the field group to a declared display group".to_string(),
            retryable: false,
        });
    }
    issues
}

fn attributed(key: &PositionKey, target: &QueryTarget) -> bool {
    key.network == target.scope.network && key.wallet == target.wallet
}

fn attributed_observations(dataset: &Dataset) -> Vec<(usize, Observation)> {
    let mut observations = Vec::new();
    for (index, observation) in dataset.observations.iter().enumerate() {
        if attributed(&observation.key, &dataset.target) {
            observations.push((index, observation.clone()));
        }
    }
    let mut offset = dataset.observations.len();
    for conflict in &dataset.conflicts {
        for observation in [&conflict.first, &conflict.second] {
            if attributed(&observation.key, &dataset.target)
                && !dataset.observations.contains(observation)
            {
                observations.push((offset, observation.clone()));
                offset += 1;
            }
        }
    }
    observations
}

fn attributed_issues(dataset: &Dataset) -> Vec<Issue> {
    dataset
        .issues
        .iter()
        .chain(
            dataset
                .sections
                .iter()
                .filter_map(|section| section.issue.as_ref()),
        )
        .filter(|issue| {
            let mut has_position = false;
            let mut keeps_target = false;
            for affected in &issue.affected {
                if let AffectedItem::Position(key) = affected {
                    has_position = true;
                    if attributed(key, &dataset.target) {
                        keeps_target = true;
                    }
                }
            }
            !has_position || keeps_target
        })
        .cloned()
        .collect()
}

fn has_unique_key(key: &PositionKey) -> bool {
    match &key.subject {
        PositionSubject::Obligation(locator) => {
            !is_blank(locator.market.0.as_str()) && !is_blank(locator.obligation.as_str())
        }
        PositionSubject::Vault(locator) => !is_blank(locator.vault.as_str()),
        PositionSubject::Strategy(locator) => {
            !is_blank(locator.strategy.as_str()) && !is_blank(locator.share_mint.0.as_str())
        }
        PositionSubject::Stake(locator) => {
            !is_blank(locator.farm.as_str()) && !is_blank(locator.mint.0.as_str())
        }
        PositionSubject::WithdrawTicket(locator) => !is_blank(locator.ticket.as_str()),
        PositionSubject::UnknownProduct(locator) => !is_blank(locator.product_id.as_str()),
    }
}

fn is_blank(value: &str) -> bool {
    value.trim().is_empty()
}

fn raw_key_for(observation: &Observation, index: usize) -> PositionKey {
    PositionKey {
        network: observation.key.network,
        wallet: observation.key.wallet.clone(),
        kind: observation.key.kind,
        subject: PositionSubject::UnknownProduct(UnknownProductLocator {
            product_name: format!("raw observation for {}", kind_label(observation.key.kind)),
            product_id: AccountId::new(format!("{}#row{}", observation.source.locator, index)),
        }),
    }
}

fn is_underlying_borrow(observation: &Observation) -> bool {
    let is_vault_or_strategy = matches!(
        observation.key.subject,
        PositionSubject::Vault(_) | PositionSubject::Strategy(_)
    );
    if !is_vault_or_strategy {
        return false;
    }
    let borrow_line = observation
        .line
        .as_ref()
        .is_some_and(|line| line.direction == Direction::Borrow);
    let borrow_field = observation.field.as_str().starts_with("borrowing.");
    borrow_line || borrow_field
}

fn product_name(key: &PositionKey) -> String {
    match &key.subject {
        PositionSubject::UnknownProduct(locator) => locator.product_name.clone(),
        _ => format!("{} (unspecified)", kind_label(key.kind)),
    }
}

fn product_id(key: &PositionKey) -> String {
    match &key.subject {
        PositionSubject::UnknownProduct(locator) => locator.product_id.as_str().to_string(),
        _ => "unknown".to_string(),
    }
}

fn kind_label(kind: EquityKind) -> &'static str {
    match kind {
        EquityKind::Lending => "lending",
        EquityKind::Multiply => "multiply",
        EquityKind::Leverage => "leverage",
        EquityKind::Earn => "earn",
        EquityKind::PrivateCredit => "private_credit",
        EquityKind::Liquidity => "liquidity",
        EquityKind::Staking => "staking",
        EquityKind::WithdrawTicket => "withdraw_ticket",
        EquityKind::Unknown => "unknown",
    }
}

fn origin_label(origin: SourceOrigin) -> &'static str {
    match origin {
        SourceOrigin::PortfolioApi => "portfolio_api",
        SourceOrigin::KlendProgram => "klend_program",
        SourceOrigin::MetricsApi => "metrics_api",
        SourceOrigin::LocalSettings => "local_settings",
        SourceOrigin::HostClock => "host_clock",
        SourceOrigin::EvidenceReduction => "evidence_reduction",
        SourceOrigin::Contract => "contract",
    }
}

fn group_for_key(key: &PositionKey) -> PageGroup {
    match &key.subject {
        PositionSubject::UnknownProduct(_) => PageGroup::Supplemental,
        _ => group_for_kind(key.kind),
    }
}

fn page_group_from_str(value: &str) -> Option<PageGroup> {
    match value {
        "Borrowing" => Some(PageGroup::Borrowing),
        "Multiply" => Some(PageGroup::Multiply),
        "Leverage" => Some(PageGroup::Leverage),
        "Earn" => Some(PageGroup::Earn),
        "PrivateCredit" | "Private Credit" => Some(PageGroup::PrivateCredit),
        "Liquidity" => Some(PageGroup::Liquidity),
        "Staking" => Some(PageGroup::Staking),
        "WithdrawTickets" | "Withdraw Ticket" => Some(PageGroup::WithdrawTickets),
        "Supplemental" => Some(PageGroup::Supplemental),
        _ => None,
    }
}

fn sections_for_group(group: PageGroup) -> Vec<PortfolioSection> {
    PortfolioSection::ALL
        .iter()
        .copied()
        .filter(|section| group_for_section(*section) == group)
        .collect()
}

fn group_is_complete(group: PageGroup, dataset: &Dataset, issues: &[Issue]) -> bool {
    let sections = sections_for_group(group);
    if sections.is_empty() {
        return false;
    }
    for section in &sections {
        let mut found = false;
        for evidence in dataset
            .sections
            .iter()
            .filter(|evidence| evidence.section == *section)
        {
            found = true;
            if evidence.outcome != SectionOutcome::Responded
                || evidence.indexed == Some(false)
                || evidence.stream_held
                || evidence.applied_slot.is_none()
                || evidence.issue.is_some()
            {
                return false;
            }
        }
        if !found {
            return false;
        }
    }

    for issue in issues {
        if !breaks_group_count(issue.code) {
            continue;
        }
        for affected in &issue.affected {
            match affected {
                AffectedItem::All => return false,
                AffectedItem::Section(section) if sections.contains(section) => return false,
                AffectedItem::Account(_) if obligation_group(group) => return false,
                AffectedItem::Position(key) if group_for_key(key) == group => return false,
                _ => {}
            }
        }
    }
    true
}

fn obligation_group(group: PageGroup) -> bool {
    matches!(
        group,
        PageGroup::Borrowing | PageGroup::Multiply | PageGroup::Leverage
    )
}

fn breaks_group_count(code: IssueCode) -> bool {
    matches!(
        code,
        IssueCode::MissingSection
            | IssueCode::IndexedFalseUnproven
            | IssueCode::AppliedSlotUnknown
            | IssueCode::SyncLag
            | IssueCode::StreamHeld
            | IssueCode::PaginationInterrupted
            | IssueCode::DecodeFailure
            | IssueCode::OwnerMismatch
            | IssueCode::LayoutUnsupported
            | IssueCode::MissingConverter
            | IssueCode::InterestRegression
            | IssueCode::Overflow
            | IssueCode::MissingUniqueKey
            | IssueCode::UnsupportedNetwork
            | IssueCode::Timeout
            | IssueCode::LimitReached
            | IssueCode::DuplicateCursor
            | IssueCode::SourceRejected
            | IssueCode::SourceFailed
    )
}

fn issue_applies_to_key(issue: &Issue, key: &PositionKey, observations: &[Observation]) -> bool {
    issue.affected.iter().any(|affected| match affected {
        AffectedItem::All => true,
        AffectedItem::Position(position_key) => position_key == key,
        AffectedItem::Account(account) => match &key.subject {
            PositionSubject::Obligation(locator) => locator.obligation == *account,
            PositionSubject::Vault(locator) => locator.vault == *account,
            PositionSubject::Strategy(locator) => locator.strategy == *account,
            PositionSubject::Stake(locator) => locator.farm == *account,
            PositionSubject::WithdrawTicket(locator) => {
                locator.ticket == *account
                    || locator.reserve.as_ref() == Some(account)
                    || locator.vault.as_ref() == Some(account)
            }
            PositionSubject::UnknownProduct(locator) => locator.product_id == *account,
        },
        AffectedItem::Section(section) => group_for_section(*section) == group_for_key(key),
        AffectedItem::Field(field) => observations
            .iter()
            .any(|observation| observation.field == *field),
    })
}

fn validate_observation_against_catalog(
    observation: &Observation,
    catalog: &FieldCatalog,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    let affected = vec![
        AffectedItem::Position(observation.key.clone()),
        AffectedItem::Field(observation.field.clone()),
    ];

    match catalog.get(observation.field.as_str()) {
        None => {
            issues.push(unmapped_field_issue(&observation.field, &observation.key));
        }
        Some(contract) => {
            if contract.verification.status == "pending"
                || catalog.pending_for(&contract.id).is_some()
            {
                let reason = catalog
                    .pending_for(&contract.id)
                    .map(|pending| pending.reason.clone())
                    .unwrap_or_else(|| contract.verification.note.clone());
                issues.push(Issue {
                    code: IssueCode::PendingVerification,
                    affected: affected.clone(),
                    reason,
                    next_step:
                        "verify the field definition against a dated de-identified frontend sample"
                            .to_string(),
                    retryable: false,
                });
            }
            if !unit_matches_catalog(&observation.unit, &contract.unit) {
                issues.push(Issue {
                    code: IssueCode::ContractViolation,
                    affected: affected.clone(),
                    reason: format!(
                        "field {} observed with unit {:?}, catalog unit is {}",
                        observation.field.as_str(),
                        observation.unit,
                        contract.unit
                    ),
                    next_step: "emit the observation with the unit declared by the page catalog"
                        .to_string(),
                    retryable: false,
                });
            }
        }
    }

    if let ObservationValue::Missing(reason) = &observation.value
        && let Some(code) = missing_reason_issue_code(*reason)
        && !issues.iter().any(|issue| issue.code == code)
    {
        issues.push(Issue {
            code,
            affected,
            reason: format!(
                "field {} is missing at source: {reason:?}",
                observation.field.as_str()
            ),
            next_step: "retry or complete the missing data; do not substitute zero".to_string(),
            retryable: true,
        });
    }

    issues
}

fn missing_reason_issue_code(reason: MissingReason) -> Option<IssueCode> {
    match reason {
        MissingReason::PriceUnavailable => Some(IssueCode::PriceUnavailable),
        MissingReason::RateUnavailable => Some(IssueCode::RateUnavailable),
        MissingReason::Stale => Some(IssueCode::StaleData),
        MissingReason::StreamHeld => Some(IssueCode::StreamHeld),
        MissingReason::TruncatedHistory => Some(IssueCode::PnlTruncated),
        MissingReason::PendingVerification => Some(IssueCode::PendingVerification),
        MissingReason::UnknownPeriod => Some(IssueCode::PeriodUnknown),
        MissingReason::SourceNull
        | MissingReason::FieldAbsent
        | MissingReason::NotApplicable
        | MissingReason::Unavailable
        | MissingReason::Unsupported
        | MissingReason::NotComputed => None,
    }
}

fn unmapped_field_issue(field: &FieldId, key: &PositionKey) -> Issue {
    Issue {
        code: IssueCode::UnmappedField,
        affected: vec![
            AffectedItem::Position(key.clone()),
            AffectedItem::Field(field.clone()),
        ],
        reason: format!("field {} is not present in the page field catalog", field.as_str()),
        next_step: "map the field in contracts/positions/field-catalog.json before claiming frontend coverage".to_string(),
        retryable: false,
    }
}

fn is_known_catalog_unit(unit: &str) -> bool {
    matches!(
        unit,
        "TokenAmount(decimals)"
            | "Usd"
            | "Ratio"
            | "Percent"
            | "Count"
            | "Boolean"
            | "Text"
            | "Identifier"
            | "Slot"
            | "Timestamp"
            | "UnixMilliseconds"
            | "PendingVerification"
    )
}

fn is_known_source_kind(kind: &str) -> bool {
    matches!(
        kind,
        "portfolio_api"
            | "klend_program"
            | "metrics_api"
            | "local_settings"
            | "host_clock"
            | "evidence_reduction"
            | "contract"
            | "public_docs"
    )
}

fn is_known_catalog_group(group: &str) -> bool {
    matches!(
        group,
        "Common"
            | "Earn"
            | "Multiply"
            | "Borrowing"
            | "Liquidity"
            | "Leverage"
            | "PrivateCredit"
            | "Staking"
            | "WithdrawTicket"
            | "UnknownProduct"
            | "PendingVerification"
    )
}

fn canonical_conflict(mut conflict: ConflictingObservation) -> ConflictingObservation {
    if observation_sort_key(&conflict.first) > observation_sort_key(&conflict.second) {
        std::mem::swap(&mut conflict.first, &mut conflict.second);
    }
    conflict
}

fn conflict_identity(conflict: &ConflictingObservation) -> String {
    format!(
        "{}|{}|{}|{}",
        serde_json::to_string(&conflict.key).unwrap_or_default(),
        serde_json::to_string(&conflict.field).unwrap_or_default(),
        observation_sort_key(&conflict.first),
        observation_sort_key(&conflict.second)
    )
}

fn observation_sort_key(observation: &Observation) -> String {
    serde_json::to_string(observation).unwrap_or_default()
}

fn issue_sort_key(issue: &Issue) -> String {
    serde_json::to_string(issue).unwrap_or_default()
}

fn sort_dedup_issues(mut issues: Vec<Issue>) -> Vec<Issue> {
    issues.sort_by_key(issue_sort_key);
    issues.dedup();
    issues
}
