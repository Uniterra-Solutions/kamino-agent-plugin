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

use std::collections::{BTreeMap, BTreeSet};

use requirements::{field_applicability_status, field_requirement_from_contract};
use uniclaviger_data::contracts::{
    AttributedDataset, AttributedFieldApplicability, FieldApplicabilityStatus, FieldRequirement,
    ObservationFieldApplicability, PageGroupApplicability, PositionFieldApplicability,
    ProcessResult, ReconciledPositions,
};
use uniclaviger_data::positions::{FieldCatalog, FieldContract, PendingVerification, SourceMap};
use uniclaviger_data::shapes::*;

mod requirements;
mod session;
#[cfg(test)]
mod tests;

pub use session::{ReconcileEdge, ReconcileSession, ReconcileTask, ReconcileTerminal};

uniclaviger_kernel::machine! {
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
        open {}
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
        reject {
            Receive { Attributed, Deduplicated, Mapped, SealedClean, SealedWithGaps }
            Attribute { Received, Deduplicated, Mapped, SealedClean, SealedWithGaps }
            Deduplicate { Received, Attributed, Mapped, SealedClean, SealedWithGaps }
            MapFields { Received, Attributed, Deduplicated, SealedClean, SealedWithGaps }
            Seal { Received, Attributed, Deduplicated, Mapped }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Query attribution projection: Requested + Start answers the attributed
    /// dataset for the frozen target, keeping the query-specific OwnerMismatch
    /// projection distinct from the full reconciliation answer.
    reconcile_attribution_flow {
        initial: Requested;
        states { Requested, Attributing }
        terminal { Attributed }
        events { Start, AttributedAnswer }
        open {}
        transitions {
            Requested { Start => Attributing }
            Attributing { AttributedAnswer => Attributed }
        }
        reject {
            Requested { AttributedAnswer }
            Attributing { Start }
        }
    }
}

/// Reconcile attributed observations into unique position records and display
/// groups.
#[allow(dead_code)]
fn reconcile(
    dataset: &Dataset,
    field_catalog: &FieldCatalog,
    source_map: &SourceMap,
) -> ReconciledPositions {
    match reconcile_task(dataset.clone(), field_catalog.clone(), source_map.clone()) {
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
fn reconcile_task(
    dataset: Dataset,
    field_catalog: FieldCatalog,
    source_map: SourceMap,
) -> ProcessResult<ReconciledPositions> {
    let mut session = ReconcileSession::new(dataset, field_catalog, source_map);
    session.run_to_terminal();
    session.into_result()
}

/// Field applicability lookup owned by reconciliation.
fn catalog_field<'a>(catalog: &'a FieldCatalog, field: &FieldId) -> Option<&'a FieldContract> {
    catalog.fields.iter().find(|row| row.id == field.as_str())
}

/// Pending-verification lookup owned by reconciliation.
fn catalog_pending<'a>(catalog: &'a FieldCatalog, id: &str) -> Option<&'a PendingVerification> {
    catalog
        .pending_verification
        .iter()
        .find(|pending| pending.field_id == id)
}

/// Map a field id to its decoded page contract entry.
#[allow(dead_code)]
fn map_field<'a>(catalog: &'a FieldCatalog, field: &FieldId) -> Option<&'a FieldContract> {
    catalog_field(catalog, field)
}

/// Whether a field id is present in the page field catalog.
#[allow(dead_code)]
fn is_field_mapped(catalog: &FieldCatalog, field: &FieldId) -> bool {
    map_field(catalog, field).is_some()
}

/// Typed field requirement extracted from the page contract.
#[allow(dead_code)]
fn field_requirement(catalog: &FieldCatalog, field: &FieldId) -> Option<FieldRequirement> {
    map_field(catalog, field).map(field_requirement_from_contract)
}

/// Display group for an equity kind per `contracts/positions/source-map.json`.
fn group_for_kind(kind: EquityKind) -> PageGroup {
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

/// Default display group for a portfolio section. The embedded source map
/// supplies the same mapping for full reconciliation; the query projection
/// without a source map consumes this single mapping owner too.
fn default_group_for_section(section: PortfolioSection) -> PageGroup {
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

/// Display group for a portfolio section read from the embedded source map.
fn group_for_section(section: PortfolioSection, map: &SourceMap) -> PageGroup {
    if let Some(entry) = map
        .sections
        .iter()
        .find(|entry| entry.portfolio_section == section.as_str())
        && let Some(group) = page_group_from_str(&entry.page_group)
    {
        return group;
    }
    default_group_for_section(section)
}

/// Stable display label for a page group.
const fn group_label(group: PageGroup) -> &'static str {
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
fn unit_matches_catalog(unit: &Unit, catalog_unit: &str) -> bool {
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
fn unmapped_fields(catalog: &FieldCatalog, dataset: &Dataset) -> Vec<FieldId> {
    let mut fields = BTreeSet::new();
    for observation in dataset
        .observations
        .iter()
        .chain(dataset.conflicts.iter().flat_map(|c| [&c.first, &c.second]))
    {
        if catalog_field(catalog, &observation.field).is_none() {
            fields.insert(observation.field.clone());
        }
    }
    fields.into_iter().collect()
}

/// Issues for dataset observations whose field is absent from the page catalog.
#[allow(dead_code)]
fn unmapped_field_issues(catalog: &FieldCatalog, dataset: &Dataset) -> Vec<Issue> {
    let mut issues = Vec::new();
    for observation in dataset
        .observations
        .iter()
        .chain(dataset.conflicts.iter().flat_map(|c| [&c.first, &c.second]))
    {
        if catalog_field(catalog, &observation.field).is_none() {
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
fn validate_field_catalog(catalog: &FieldCatalog, map: &SourceMap) -> Vec<Issue> {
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
        if field.verification.status == "pending" && catalog_pending(catalog, &field.id).is_none() {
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
/// source kinds. Unit tests mutate a contract row and observe the gap.
#[allow(dead_code)]
fn validate_field_contract(field: &FieldContract) -> Vec<Issue> {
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

/// Result of the single private key-normalization operation shared by the
/// query attribution projection and the full reconciliation pipeline. The
/// projection-specific attribution/filtering happens before this call; this
/// operation only normalizes identity/scope keys and rekeys observations,
/// issues and conflicts through the owner rules.
#[derive(Debug, Clone, PartialEq, Eq)]
struct NormalizedKeys {
    observations: Vec<Observation>,
    issues: Vec<Issue>,
    conflicts: Vec<ConflictingObservation>,
}

fn normalize_dataset_keys(
    target: &QueryTarget,
    observations: Vec<Observation>,
    issues: Vec<Issue>,
    conflicts: Vec<ConflictingObservation>,
) -> NormalizedKeys {
    let obligation_kinds = collect_obligation_kinds(observations.iter().cloned());
    let observations = observations
        .into_iter()
        .map(|mut observation| {
            observation.key = canonical_key(&observation.key, &obligation_kinds);
            observation
        })
        .collect();
    let issues = issues
        .iter()
        .map(|issue| rekey_issue(issue, &obligation_kinds))
        .collect();
    let conflicts = conflicts
        .iter()
        .filter(|conflict| attributed(&conflict.key, target))
        .map(|conflict| canonical_conflict(rekey_conflict(conflict, &obligation_kinds)))
        .collect();
    NormalizedKeys {
        observations,
        issues,
        conflicts,
    }
}

/// Attribute one frozen query dataset to its target and resolve same-account
/// cross-source identity using the single ownership rules of this crate,
/// preserving the query-specific explicit OwnerMismatch gap projection for
/// foreign observations and the incoming dataset issue order. Input
/// observations/conflicts are returned in the original query ordering; the
/// query-specific ordering is a named projection distinct from the full
/// reconciliation ordering.
fn attribute_query_dataset(dataset: &Dataset, field_catalog: &FieldCatalog) -> AttributedDataset {
    let target = &dataset.target;
    let mut candidate_observations = Vec::new();
    let mut foreign_issues = Vec::new();
    for observation in &dataset.observations {
        if attributed(&observation.key, target) {
            candidate_observations.push(observation.clone());
        } else {
            foreign_issues.push(Issue {
                code: IssueCode::OwnerMismatch,
                affected: vec![AffectedItem::Position(observation.key.clone())],
                reason:
                    "observation belongs to a different network or wallet than the frozen target"
                        .to_string(),
                next_step: "discard the unrelated observation and re-query the frozen target"
                    .to_string(),
                retryable: false,
            });
        }
    }
    for conflict in &dataset.conflicts {
        for observation in [&conflict.first, &conflict.second] {
            if attributed(&observation.key, target) && !candidate_observations.contains(observation)
            {
                candidate_observations.push(observation.clone());
            }
        }
    }
    let normalized = normalize_dataset_keys(
        target,
        candidate_observations,
        dataset.issues.clone(),
        dataset.conflicts.clone(),
    );
    let observations = merge_query_observations(normalized.observations);
    let mut conflicts = normalized.conflicts;
    let mut by_key: BTreeMap<PositionKey, Vec<Observation>> = BTreeMap::new();
    for observation in &observations {
        by_key
            .entry(observation.key.clone())
            .or_default()
            .push(observation.clone());
    }
    for (key, record_observations) in &by_key {
        conflicts.extend(detect_conflicts_in_record(
            key,
            record_observations,
            field_catalog,
        ));
    }
    conflicts.sort_by_key(query_conflict_sort_key);
    conflicts.dedup_by(|a, b| query_conflict_sort_key(a) == query_conflict_sort_key(b));
    let field_applicability = query_field_applicability(
        &observations,
        &conflicts,
        &normalized.issues,
        &foreign_issues,
        &dataset.sections,
        field_catalog,
    );
    AttributedDataset {
        target: dataset.target.clone(),
        observations,
        conflicts,
        issues: normalized.issues,
        foreign_issues,
        field_applicability,
        sections: dataset.sections.clone(),
        accounts: dataset.accounts.clone(),
        slot_range: dataset.slot_range,
        observed_at: dataset.observed_at,
    }
}

/// Named query-projection display-group applicability. The full pipeline reads
/// the source map through `group_for_section`; the query projection receives
/// only the field catalog and uses the same default mapping without a second
/// display-group rule.
const PAGE_GROUPS: [PageGroup; 9] = [
    PageGroup::Borrowing,
    PageGroup::Multiply,
    PageGroup::Leverage,
    PageGroup::Earn,
    PageGroup::PrivateCredit,
    PageGroup::Liquidity,
    PageGroup::Staking,
    PageGroup::WithdrawTickets,
    PageGroup::Supplemental,
];

/// Checked failure codes that break a position group count. Kept once in the
/// reconcile owner and shared with the full pipeline and the query projection.
const GROUP_BREAKING_ISSUE_CODES: &[IssueCode] = &[
    IssueCode::MissingSection,
    IssueCode::IndexedFalseUnproven,
    IssueCode::AppliedSlotUnknown,
    IssueCode::SyncLag,
    IssueCode::StreamHeld,
    IssueCode::PaginationInterrupted,
    IssueCode::DecodeFailure,
    IssueCode::OwnerMismatch,
    IssueCode::LayoutUnsupported,
    IssueCode::MissingConverter,
    IssueCode::InterestRegression,
    IssueCode::Overflow,
    IssueCode::MissingUniqueKey,
    IssueCode::UnsupportedNetwork,
    IssueCode::Timeout,
    IssueCode::LimitReached,
    IssueCode::DuplicateCursor,
    IssueCode::SourceRejected,
    IssueCode::SourceFailed,
];

/// Account identifiers that apply to a position key in the query projection.
/// This preserves the query-specific account applicability (a withdraw ticket
/// maps only its ticket account) distinct from the full reconciliation
/// projection which also resolves linked reserve/vault accounts.
/// Query-projection product applicability: an unknown kind or unknown-product
/// subject must stay visible as an unrecognized product gap.
fn query_unknown_product(key: &PositionKey) -> bool {
    key.kind == EquityKind::Unknown || matches!(key.subject, PositionSubject::UnknownProduct(_))
}

fn query_position_accounts(key: &PositionKey) -> Vec<AccountId> {
    match &key.subject {
        PositionSubject::Obligation(locator) => vec![locator.obligation.clone()],
        PositionSubject::Vault(locator) => vec![locator.vault.clone()],
        PositionSubject::Strategy(locator) => vec![locator.strategy.clone()],
        PositionSubject::Stake(locator) => vec![locator.farm.clone()],
        PositionSubject::WithdrawTicket(locator) => vec![locator.ticket.clone()],
        PositionSubject::UnknownProduct(locator) => vec![locator.product_id.clone()],
    }
}

/// Answer field, product/account and display-group applicability for one
/// attributed query dataset. This is the single applicability owner for the
/// query projection: catalog observation field statuses, per-key display
/// group plus applicable fields/accounts, per-group section membership and
/// group-breaking issue codes. Report gaps stay with the sealing owner.
fn query_field_applicability(
    observations: &[Observation],
    conflicts: &[ConflictingObservation],
    issues: &[Issue],
    foreign_issues: &[Issue],
    sections: &[SectionEvidence],
    catalog: &FieldCatalog,
) -> AttributedFieldApplicability {
    let mut keys: BTreeSet<PositionKey> = BTreeSet::new();
    let mut fields_by_key: BTreeMap<PositionKey, BTreeSet<FieldId>> = BTreeMap::new();
    for observation in observations {
        keys.insert(observation.key.clone());
        fields_by_key
            .entry(observation.key.clone())
            .or_default()
            .insert(observation.field.clone());
    }
    for conflict in conflicts {
        keys.insert(conflict.key.clone());
        keys.insert(conflict.first.key.clone());
        keys.insert(conflict.second.key.clone());
    }
    for issue in issues
        .iter()
        .chain(foreign_issues.iter())
        .chain(sections.iter().filter_map(|section| section.issue.as_ref()))
    {
        for affected in &issue.affected {
            if let AffectedItem::Position(key) = affected {
                keys.insert(key.clone());
            }
        }
    }

    let observation_fields = observations
        .iter()
        .map(|observation| ObservationFieldApplicability {
            key: observation.key.clone(),
            field: observation.field.clone(),
            status: field_applicability_status(catalog, &observation.field),
        })
        .collect();
    let positions = keys
        .into_iter()
        .map(|key| {
            let fields = fields_by_key
                .get(&key)
                .map(|fields| fields.iter().cloned().collect())
                .unwrap_or_default();
            let accounts = query_position_accounts(&key);
            let group = group_for_key(&key);
            let unknown_product = query_unknown_product(&key);
            PositionFieldApplicability {
                group,
                key,
                fields,
                accounts,
                unknown_product,
            }
        })
        .collect();
    let groups = PAGE_GROUPS
        .iter()
        .copied()
        .map(|group| {
            let sections = PortfolioSection::ALL
                .iter()
                .copied()
                .filter(|section| default_group_for_section(*section) == group)
                .collect();
            PageGroupApplicability {
                group,
                label: group_label(group).to_string(),
                sections,
                obligation: obligation_group(group),
            }
        })
        .collect();
    AttributedFieldApplicability {
        observation_fields,
        positions,
        groups,
        group_breaking_issue_codes: GROUP_BREAKING_ISSUE_CODES.to_vec(),
    }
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

fn sections_for_group(group: PageGroup, map: &SourceMap) -> Vec<PortfolioSection> {
    PortfolioSection::ALL
        .iter()
        .copied()
        .filter(|section| group_for_section(*section, map) == group)
        .collect()
}

fn group_is_complete(
    group: PageGroup,
    dataset: &Dataset,
    issues: &[Issue],
    map: &SourceMap,
) -> bool {
    let sections = sections_for_group(group, map);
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
    GROUP_BREAKING_ISSUE_CODES.contains(&code)
}

fn issue_applies_to_key(
    issue: &Issue,
    key: &PositionKey,
    observations: &[Observation],
    map: &SourceMap,
) -> bool {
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
        AffectedItem::Section(section) => group_for_section(*section, map) == group_for_key(key),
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

    match catalog_field(catalog, &observation.field) {
        None => {
            issues.push(unmapped_field_issue(&observation.field, &observation.key));
        }
        Some(contract) => {
            if let FieldApplicabilityStatus::Pending { reason } =
                field_applicability_status(catalog, &observation.field)
            {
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

/// Merge same-value observations through the single merge operation and
/// return them in the named query projection ordering. Observations are
/// grouped by canonical key so equal line/field/value/unit observations from
/// different keys never merge.
fn merge_query_observations(observations: Vec<Observation>) -> Vec<Observation> {
    let mut by_key: BTreeMap<PositionKey, Vec<Observation>> = BTreeMap::new();
    for observation in observations {
        by_key
            .entry(observation.key.clone())
            .or_default()
            .push(observation);
    }
    let mut merged = Vec::new();
    for (_, key_observations) in by_key {
        merged.extend(merge_record_observations(key_observations));
    }
    merged.sort_by_key(query_observation_sort_key);
    merged
}

/// Query projection ordering for observations. This named query order is
/// distinct from the full reconciliation JSON ordering; it preserves the
/// original report observation ordering.
fn query_observation_sort_key(
    observation: &Observation,
) -> (String, String, String, String, String, i64) {
    (
        observation.field.0.clone(),
        observation
            .line
            .as_ref()
            .map(|line| line.direction.as_str().to_string())
            .unwrap_or_default(),
        observation
            .line
            .as_ref()
            .map(|line| line.mint.0.clone())
            .unwrap_or_default(),
        observation
            .line
            .as_ref()
            .and_then(|line| line.reserve.as_ref())
            .map(|reserve| reserve.0.clone())
            .unwrap_or_default(),
        observation.source.locator.clone(),
        observation.observed_at.as_millis(),
    )
}

/// Query projection ordering for conflicts, named separately from the full
/// reconciliation conflict identity ordering.
fn query_conflict_sort_key(conflict: &ConflictingObservation) -> String {
    format!(
        "{:?}|{:?}|{:?}|{:?}",
        conflict.key,
        conflict.field,
        query_observation_sort_key(&conflict.first),
        query_observation_sort_key(&conflict.second)
    )
}

/// Canonical sort key for a source reference, independent of input order.
fn source_sort_key(source: &SourceRef) -> (String, String) {
    (
        origin_label(source.origin).to_string(),
        source.locator.clone(),
    )
}

fn observation_meta_sort_key(observation: &Observation) -> String {
    format!(
        "{}|{}|{}|{}|{}",
        origin_label(observation.source.origin),
        observation.source.locator,
        observation.observed_at.as_millis(),
        observation
            .data_time
            .map(Timestamp::as_millis)
            .map(|value| value.to_string())
            .unwrap_or_default(),
        observation
            .slot
            .map(|slot| slot.get().to_string())
            .unwrap_or_default()
    )
}

/// Collapse semantically equal observations into one carrying every
/// contributing source deterministically.
fn merge_equal_observations(mut observations: Vec<Observation>) -> Observation {
    let mut sources: Vec<SourceRef> = Vec::new();
    for observation in &observations {
        sources.push(observation.source.clone());
        sources.extend(observation.corroborating_sources.iter().cloned());
    }
    sources.sort_by_key(source_sort_key);
    sources.dedup();
    observations.sort_by_key(observation_meta_sort_key);
    let mut merged = observations
        .into_iter()
        .next()
        .expect("merge_equal_observations requires at least one observation");
    if let Some((primary, rest)) = sources.split_first() {
        merged.source = primary.clone();
        merged.corroborating_sources = rest.to_vec();
    } else {
        merged.corroborating_sources = Vec::new();
    }
    merged
}

type ObligationIdentity = (Network, WalletAddress, String, String);

fn obligation_identity(key: &PositionKey) -> Option<ObligationIdentity> {
    match &key.subject {
        PositionSubject::Obligation(locator) => Some((
            key.network,
            key.wallet.clone(),
            locator.market.0.clone(),
            locator.obligation.0.clone(),
        )),
        _ => None,
    }
}

fn obligation_kind_rank(kind: EquityKind) -> u8 {
    match kind {
        EquityKind::Multiply => 3,
        EquityKind::Leverage => 2,
        EquityKind::Lending => 1,
        _ => 0,
    }
}

fn collect_obligation_kinds(
    observations: impl Iterator<Item = Observation>,
) -> BTreeMap<ObligationIdentity, EquityKind> {
    let mut kinds: BTreeMap<ObligationIdentity, EquityKind> = BTreeMap::new();
    for observation in observations {
        let Some(identity) = obligation_identity(&observation.key) else {
            continue;
        };
        let kind = observation.key.kind;
        kinds
            .entry(identity)
            .and_modify(|current| {
                if obligation_kind_rank(kind) > obligation_kind_rank(*current) {
                    *current = kind;
                }
            })
            .or_insert(kind);
    }
    kinds
}

fn canonical_key(
    key: &PositionKey,
    obligation_kinds: &BTreeMap<ObligationIdentity, EquityKind>,
) -> PositionKey {
    let Some(identity) = obligation_identity(key) else {
        return key.clone();
    };
    let Some(kind) = obligation_kinds.get(&identity) else {
        return key.clone();
    };
    PositionKey {
        network: key.network,
        wallet: key.wallet.clone(),
        kind: *kind,
        subject: key.subject.clone(),
    }
}

fn rekey_issue(
    issue: &Issue,
    obligation_kinds: &BTreeMap<ObligationIdentity, EquityKind>,
) -> Issue {
    let mut rekeyed = issue.clone();
    for affected in &mut rekeyed.affected {
        if let AffectedItem::Position(key) = affected {
            *key = canonical_key(key, obligation_kinds);
        }
    }
    rekeyed
}

fn rekey_conflict(
    conflict: &ConflictingObservation,
    obligation_kinds: &BTreeMap<ObligationIdentity, EquityKind>,
) -> ConflictingObservation {
    let mut rekeyed = conflict.clone();
    rekeyed.key = canonical_key(&conflict.key, obligation_kinds);
    rekeyed.first.key = canonical_key(&conflict.first.key, obligation_kinds);
    rekeyed.second.key = canonical_key(&conflict.second.key, obligation_kinds);
    rekeyed
}

fn field_is_pending(catalog: &FieldCatalog, field: &FieldId) -> bool {
    match catalog_field(catalog, field) {
        None => true,
        Some(contract) => {
            contract.verification.status == "pending"
                || catalog_pending(catalog, field.as_str()).is_some()
        }
    }
}

fn values_conflict(first: &Observation, second: &Observation) -> bool {
    if matches!(first.value, ObservationValue::Missing(_))
        || matches!(second.value, ObservationValue::Missing(_))
    {
        return false;
    }
    first.value != second.value || first.unit != second.unit
}

/// Single private same-value merge and deduplication operation shared by the
/// query attribution projection and the full reconciliation pipeline. It
/// groups one record's observations by line/field and collapses equal
/// value/unit observations into one carrying every contributing source
/// deterministically; different values stay separate for conflict handling.
fn merge_record_observations(observations: Vec<Observation>) -> Vec<Observation> {
    let mut by_line_field: BTreeMap<(Option<AssetLine>, FieldId), Vec<Observation>> =
        BTreeMap::new();
    for observation in observations {
        by_line_field
            .entry((observation.line.clone(), observation.field.clone()))
            .or_default()
            .push(observation);
    }
    let mut canonical = Vec::new();
    for (_, group) in by_line_field {
        let mut partitions: Vec<Vec<Observation>> = Vec::new();
        for observation in group {
            if let Some(partition) = partitions.iter_mut().find(|partition| {
                partition[0].value == observation.value && partition[0].unit == observation.unit
            }) {
                partition.push(observation);
            } else {
                partitions.push(vec![observation]);
            }
        }
        let mut merged: Vec<Observation> = partitions
            .into_iter()
            .map(merge_equal_observations)
            .collect();
        merged.sort_by_key(observation_sort_key);
        canonical.extend(merged);
    }
    canonical.sort_by_key(observation_sort_key);
    canonical
}

/// Detect genuine conflicts between distinct merged observations of one
/// record. This is the single conflict decision shared by the full
/// reconciliation pipeline and the query attribution projection: both
/// observations and their sources are preserved and the reason names both
/// sources. Pair ordering stays with each projection.
fn detect_conflicts_in_record(
    key: &PositionKey,
    observations: &[Observation],
    catalog: &FieldCatalog,
) -> Vec<ConflictingObservation> {
    let mut conflicts = Vec::new();
    for (i, first) in observations.iter().enumerate() {
        for second in &observations[i + 1..] {
            if first.line != second.line || first.field != second.field {
                continue;
            }
            if field_is_pending(catalog, &first.field) || !values_conflict(first, second) {
                continue;
            }
            conflicts.push(ConflictingObservation {
                key: key.clone(),
                field: first.field.clone(),
                first: first.clone(),
                second: second.clone(),
                reason: format!(
                    "sources {}:{} and {}:{} disagree for the same key and line/field",
                    origin_label(first.source.origin),
                    first.source.locator,
                    origin_label(second.source.origin),
                    second.source.locator
                ),
            });
        }
    }
    conflicts
}

/// Detect genuine conflicts between distinct merged observations of one
/// record and canonicalize pair ordering for the full reconciliation answer.
fn detect_record_conflicts(
    key: &PositionKey,
    observations: &[Observation],
    catalog: &FieldCatalog,
) -> Vec<ConflictingObservation> {
    detect_conflicts_in_record(key, observations, catalog)
        .into_iter()
        .map(canonical_conflict)
        .collect()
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
