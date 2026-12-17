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

use kamino_agent_components::requirements::field_requirement_from_contract;
use kamino_agent_data::contracts::{FieldRequirement, ProcessResult, ReconciledPositions};
use kamino_agent_data::positions::{FieldCatalog, FieldContract, field_catalog, source_map};
use kamino_agent_data::shapes::*;

/// Reconcile attributed observations into unique position records and display
/// groups.
pub fn reconcile(dataset: &Dataset) -> ReconciledPositions {
    let catalog = field_catalog();
    let target = &dataset.target;

    let mut all_issues = attributed_issues(dataset);
    let mut candidates = attributed_observations(dataset);
    let mut raw_missing_keys = BTreeSet::new();

    // Rewrite observations that lack a unique key to a raw source+row identity
    // and report the gap instead of matching them by name or amount.
    let mut observations = Vec::with_capacity(candidates.len());
    for (index, mut observation) in candidates.drain(..) {
        if !has_unique_key(&observation.key) {
            let synthetic = raw_key_for(&observation, index);
            all_issues.push(Issue {
                code: IssueCode::MissingUniqueKey,
                affected: vec![AffectedItem::Position(synthetic.clone())],
                reason: format!(
                    "observation from {}:{} at raw row {} lacks a unique key; preserved by source and row position without matching by name or amount",
                    origin_label(observation.source.origin),
                    observation.source.locator,
                    index
                ),
                next_step: "retry with a source row that carries its unique account/product identifier".to_string(),
                retryable: true,
            });
            raw_missing_keys.insert(synthetic.clone());
            observation.key = synthetic;
        }
        // Underlying protocol borrows inside a vault or strategy are not the
        // wallet's direct liability and must never become a user position.
        if is_underlying_borrow(&observation) {
            continue;
        }
        observations.push(observation);
    }

    // Group by full identity prefix: network + wallet + kind + subject.
    let mut grouped: BTreeMap<PositionKey, Vec<Observation>> = BTreeMap::new();
    for observation in observations {
        grouped
            .entry(observation.key.clone())
            .or_default()
            .push(observation);
    }

    let mut detected_conflicts = Vec::new();
    let mut record_of_key: BTreeMap<PositionKey, (PageGroup, Vec<Observation>)> = BTreeMap::new();

    for (key, mut record_observations) in grouped {
        record_observations.sort_by_key(observation_sort_key);
        record_observations.dedup();

        // Detect disagreeing observations for the same key/line/field while
        // preserving every observation.
        let mut by_field: BTreeMap<(Option<AssetLine>, FieldId), Vec<Observation>> =
            BTreeMap::new();
        for observation in &record_observations {
            by_field
                .entry((observation.line.clone(), observation.field.clone()))
                .or_default()
                .push(observation.clone());
        }
        for ((_, field), group) in &by_field {
            for i in 0..group.len() {
                for j in (i + 1)..group.len() {
                    if group[i].value != group[j].value || group[i].unit != group[j].unit {
                        detected_conflicts.push(canonical_conflict(ConflictingObservation {
                            key: key.clone(),
                            field: field.clone(),
                            first: group[i].clone(),
                            second: group[j].clone(),
                            reason: format!(
                                "sources {}:{} and {}:{} disagree for the same key and field",
                                origin_label(group[i].source.origin),
                                group[i].source.locator,
                                origin_label(group[j].source.origin),
                                group[j].source.locator
                            ),
                        }));
                    }
                }
            }
        }

        // Map every observation field against the page contract.
        for observation in &record_observations {
            all_issues.extend(validate_observation_against_catalog(observation, catalog));
        }

        // Kind/identity gaps that always stay visible.
        if !raw_missing_keys.contains(&key)
            && (matches!(key.subject, PositionSubject::UnknownProduct(_))
                || key.kind == EquityKind::Unknown)
        {
            all_issues.push(Issue {
                code: IssueCode::UnknownProduct,
                affected: vec![AffectedItem::Position(key.clone())],
                reason: format!(
                    "unrecognized product equity {}, {} is preserved in supplemental data",
                    product_name(&key),
                    product_id(&key)
                ),
                next_step: "keep the safe name and identifier; verify its frontend grouping and source mapping".to_string(),
                retryable: true,
            });
        }

        if let PositionSubject::WithdrawTicket(ticket) = &key.subject {
            let unlinked_marker = ticket.reserve.is_none() && ticket.vault.is_none();
            let mut unlinked = unlinked_marker;
            let mut expired = false;
            for observation in &record_observations {
                if observation.field == FieldId::new("withdraw_ticket.vault_or_unlinked")
                    && matches!(&observation.value, ObservationValue::Text(text) if text.eq_ignore_ascii_case("unlinked"))
                {
                    unlinked = true;
                }
                if observation.field == FieldId::new("withdraw_ticket.invalid_flag")
                    && matches!(&observation.value, ObservationValue::Boolean(true))
                {
                    expired = true;
                }
            }
            if unlinked {
                all_issues.push(Issue {
                    code: IssueCode::WithdrawTicketUnlinked,
                    affected: vec![AffectedItem::Position(key.clone())],
                    reason: "withdraw ticket has no linked reserve or vault in the source data"
                        .to_string(),
                    next_step: "keep the ticket visible with an explicit unlinked marker; do not treat it as absent".to_string(),
                    retryable: true,
                });
            }
            if expired {
                all_issues.push(Issue {
                    code: IssueCode::WithdrawTicketExpired,
                    affected: vec![AffectedItem::Position(key.clone())],
                    reason: "source flags the withdraw ticket invalid or expired".to_string(),
                    next_step: "keep the ticket visible with its invalid/expired flag".to_string(),
                    retryable: false,
                });
            }
        }

        let group = group_for_key(&key);
        record_of_key.insert(key, (group, record_observations));
    }

    // Preserve existing conflicts for this target and merge with detected ones.
    let mut conflicts: Vec<ConflictingObservation> = dataset
        .conflicts
        .iter()
        .filter(|conflict| attributed(&conflict.key, target))
        .cloned()
        .map(canonical_conflict)
        .collect();
    conflicts.extend(detected_conflicts);
    conflicts.sort_by(|a, b| {
        conflict_identity(a)
            .cmp(&conflict_identity(b))
            .then_with(|| a.reason.cmp(&b.reason))
    });
    conflicts.dedup_by(|a, b| conflict_identity(a) == conflict_identity(b));

    for conflict in &conflicts {
        let already_reported = all_issues.iter().any(|issue| {
            issue.code == IssueCode::ConflictingObservation
                && issue
                    .affected
                    .contains(&AffectedItem::Position(conflict.key.clone()))
                && issue
                    .affected
                    .contains(&AffectedItem::Field(conflict.field.clone()))
        });
        if !already_reported {
            all_issues.push(Issue {
                code: IssueCode::ConflictingObservation,
                affected: vec![
                    AffectedItem::Position(conflict.key.clone()),
                    AffectedItem::Field(conflict.field.clone()),
                ],
                reason: conflict.reason.clone(),
                next_step: "compare both sources and source times; both observations are preserved for review".to_string(),
                retryable: false,
            });
        }
    }

    all_issues = sort_dedup_issues(all_issues);

    // Build unique records with their matching issues.
    let mut records = Vec::with_capacity(record_of_key.len());
    for (key, (group, observations)) in record_of_key {
        let issues: Vec<Issue> = all_issues
            .iter()
            .filter(|issue| issue_applies_to_key(issue, &key, &observations))
            .cloned()
            .collect();
        records.push(PositionRecord {
            key,
            group,
            observations,
            issues,
        });
    }

    // Build display groups in stable PageGroup order.
    let mut by_group: BTreeMap<PageGroup, Vec<PositionRecord>> = BTreeMap::new();
    for record in records {
        by_group.entry(record.group).or_default().push(record);
    }
    let mut groups = Vec::with_capacity(by_group.len());
    for (group, group_records) in &by_group {
        let complete = group_is_complete(*group, dataset, &all_issues);
        groups.push(PositionGroup {
            group: *group,
            label: group_label(*group).to_string(),
            position_count: complete.then_some(group_records.len() as u64),
            records: group_records.clone(),
        });
    }

    let positions: Vec<PositionRecord> = by_group.into_values().flatten().collect();

    ReconciledPositions {
        records: positions,
        groups,
        conflicts,
        issues: all_issues,
    }
}

/// Task-shaped entry point for the table-driven host.
pub fn reconcile_task(dataset: Dataset) -> ProcessResult<ReconciledPositions> {
    ProcessResult::Completed(reconcile(&dataset))
}

/// Map a field id to its embedded page contract entry.
pub fn map_field(field: &FieldId) -> Option<&'static FieldContract> {
    field_catalog().get(field.as_str())
}

/// Whether a field id is present in the page field catalog.
pub fn is_field_mapped(field: &FieldId) -> bool {
    map_field(field).is_some()
}

/// Typed field requirement extracted from the page contract.
pub fn field_requirement(field: &FieldId) -> Option<FieldRequirement> {
    map_field(field).map(field_requirement_from_contract)
}

/// Display group for an equity kind per `contracts/positions/source-map.json`.
pub fn group_for_kind(kind: EquityKind) -> PageGroup {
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
pub fn group_for_section(section: PortfolioSection) -> PageGroup {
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
pub const fn group_label(group: PageGroup) -> &'static str {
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
pub fn unit_matches_catalog(unit: &Unit, catalog_unit: &str) -> bool {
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
pub fn unmapped_fields(dataset: &Dataset) -> Vec<FieldId> {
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
pub fn unmapped_field_issues(dataset: &Dataset) -> Vec<Issue> {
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
pub fn validate_field_catalog() -> Vec<Issue> {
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
pub fn validate_field_contract(field: &FieldContract) -> Vec<Issue> {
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
