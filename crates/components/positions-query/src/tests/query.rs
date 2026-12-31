//! Tests for the query task and coverage decision table.
//!
//! All evidence is synthetic and clock values come from fixed fixtures. No
//! test performs network I/O, sleeps or reads a real user setting.

use std::collections::{BTreeMap, BTreeSet};

use crate::query::query_flow;
use crate::query::*;
use crate::tests::support;
use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::{FieldCatalog, JSON_SCHEMA_VERSION, PAGE_VERSION};
use uniclaviger_data::shapes::*;

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const MARKET_1: &str = "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq";
const MARKET_2: &str = "LbUiWL3xVV8hTFYBVdbTNrpDo41NKS6o3LHHuDzjfcY";
const OBLIGATION_A1: &str = "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT";
const OBLIGATION_A2: &str = "jwV7SyvqCSrVcKibYvurCCWr7DUmT7yRYPmY9QwvrGo";
const OBLIGATION_A3: &str = "oqtkwi1j2wZuJSh74CMk7wk77nFUQDt1Qhf3Liweew9";
const PROGRAM_ID: &str = "2gdreoMtSHnPQVPxVzqaa1iKRh4ZZ6JQXJnWFRxh6hWi";
const MINT_SOL: &str = "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK";
const RESERVE_SOL: &str = "2M63RiFcaBhnuEY26tPQJUw7ALwr67d3etXXd5wWSctG";
const TS: i64 = 1_700_000_000_000;

fn field_catalog() -> FieldCatalog {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../contracts/positions/field-catalog.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("read field catalog fixture"))
        .expect("parse field catalog fixture")
}

fn attributed_for_fixture(dataset: &Dataset) -> AttributedDataset {
    let target = &dataset.target;
    let attributed =
        |key: &PositionKey| key.network == target.scope.network && key.wallet == target.wallet;

    let mut issues: Vec<Issue> = dataset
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
                    if attributed(key) {
                        keeps_target = true;
                    }
                }
            }
            !has_position || keeps_target
        })
        .cloned()
        .collect();

    let mut candidates = Vec::new();
    for (index, observation) in dataset.observations.iter().enumerate() {
        if attributed(&observation.key) {
            candidates.push((index, observation.clone()));
        }
    }
    let mut offset = dataset.observations.len();
    for conflict in &dataset.conflicts {
        for observation in [&conflict.first, &conflict.second] {
            if attributed(&observation.key) && !dataset.observations.contains(observation) {
                candidates.push((offset, observation.clone()));
                offset += 1;
            }
        }
    }

    let mut raw_missing_keys: BTreeSet<PositionKey> = BTreeSet::new();
    let mut observations: Vec<Observation> = Vec::new();
    for (index, mut observation) in candidates {
        if !fixture_has_unique_key(&observation.key) {
            let synthetic = fixture_raw_key_for(&observation, index);
            issues.push(Issue {
                code: IssueCode::MissingUniqueKey,
                affected: vec![AffectedItem::Position(synthetic.clone())],
                reason: format!(
                    "observation from {}:{} at raw row {} lacks a unique key; preserved by source and row position without matching by name or amount",
                    fixture_source_origin_key(observation.source.origin),
                    observation.source.locator,
                    index
                ),
                next_step: "retry with a source row that carries its unique account/product identifier".to_string(),
                retryable: true,
            });
            raw_missing_keys.insert(synthetic.clone());
            observation.key = synthetic;
        }
        if fixture_is_underlying_borrow(&observation) {
            continue;
        }
        observations.push(observation);
    }

    type Identity = (Network, WalletAddress, String, String);
    let identity = |key: &PositionKey| match &key.subject {
        PositionSubject::Obligation(locator) => Some((
            key.network,
            key.wallet.clone(),
            locator.market.0.clone(),
            locator.obligation.0.clone(),
        )),
        _ => None,
    };
    let rank = |kind: EquityKind| match kind {
        EquityKind::Multiply => 3,
        EquityKind::Leverage => 2,
        EquityKind::Lending => 1,
        _ => 0,
    };
    let mut kinds: BTreeMap<Identity, EquityKind> = BTreeMap::new();
    for observation in &observations {
        let Some(id) = identity(&observation.key) else {
            continue;
        };
        let kind = observation.key.kind;
        kinds
            .entry(id)
            .and_modify(|current| {
                if rank(kind) > rank(*current) {
                    *current = kind;
                }
            })
            .or_insert(kind);
    }
    let canonical_key = |key: &PositionKey| {
        let Some(id) = identity(key) else {
            return key.clone();
        };
        let Some(kind) = kinds.get(&id) else {
            return key.clone();
        };
        PositionKey {
            network: key.network,
            wallet: key.wallet.clone(),
            kind: *kind,
            subject: key.subject.clone(),
        }
    };
    let rekey_issue = |issue: &Issue| {
        let mut rekeyed = issue.clone();
        for affected in &mut rekeyed.affected {
            if let AffectedItem::Position(key) = affected {
                *key = canonical_key(key);
            }
        }
        rekeyed
    };
    let rekey_conflict = |conflict: &ConflictingObservation| {
        let mut rekeyed = conflict.clone();
        rekeyed.key = canonical_key(&conflict.key);
        rekeyed.first.key = canonical_key(&conflict.first.key);
        rekeyed.second.key = canonical_key(&conflict.second.key);
        rekeyed
    };
    let canonical_pair = |mut conflict: ConflictingObservation| {
        if fixture_observation_sort_key(&conflict.first)
            > fixture_observation_sort_key(&conflict.second)
        {
            std::mem::swap(&mut conflict.first, &mut conflict.second);
        }
        conflict
    };
    let observations: Vec<Observation> = observations
        .into_iter()
        .map(|mut observation| {
            observation.key = canonical_key(&observation.key);
            observation
        })
        .collect();
    issues = issues.iter().map(rekey_issue).collect();
    let mut conflicts: Vec<ConflictingObservation> = dataset
        .conflicts
        .iter()
        .filter(|conflict| attributed(&conflict.key))
        .map(|conflict| canonical_pair(rekey_conflict(conflict)))
        .collect();

    let mut grouped: BTreeMap<PositionKey, Vec<Observation>> = BTreeMap::new();
    for observation in observations {
        grouped
            .entry(observation.key.clone())
            .or_default()
            .push(observation);
    }

    let catalog = field_catalog();
    let mut all_issues = issues;
    let mut record_of_key: BTreeMap<PositionKey, (PageGroup, Vec<Observation>)> = BTreeMap::new();
    let mut detected_conflicts: Vec<ConflictingObservation> = Vec::new();
    for (key, record_observations) in grouped {
        let canonical = fixture_merge_record_observations(record_observations);
        for (index, first) in canonical.iter().enumerate() {
            for second in &canonical[index + 1..] {
                if first.line != second.line || first.field != second.field {
                    continue;
                }
                let pending = match catalog
                    .fields
                    .iter()
                    .find(|field| field.id == first.field.as_str())
                {
                    None => true,
                    Some(contract) => {
                        contract.verification.status == "pending"
                            || catalog
                                .pending_verification
                                .iter()
                                .any(|pending| pending.field_id == first.field.as_str())
                    }
                };
                if pending || !fixture_values_conflict(first, second) {
                    continue;
                }
                detected_conflicts.push(canonical_pair(ConflictingObservation {
                    key: key.clone(),
                    field: first.field.clone(),
                    first: first.clone(),
                    second: second.clone(),
                    reason: format!(
                        "sources {}:{} and {}:{} disagree for the same key and line/field",
                        fixture_source_origin_key(first.source.origin),
                        first.source.locator,
                        fixture_source_origin_key(second.source.origin),
                        second.source.locator
                    ),
                }));
            }
        }

        for observation in &canonical {
            all_issues.extend(fixture_validate_observation_against_catalog(
                observation,
                &catalog,
            ));
        }
        if !raw_missing_keys.contains(&key)
            && (matches!(key.subject, PositionSubject::UnknownProduct(_))
                || key.kind == EquityKind::Unknown)
        {
            all_issues.push(Issue {
                code: IssueCode::UnknownProduct,
                affected: vec![AffectedItem::Position(key.clone())],
                reason: format!(
                    "unrecognized product equity {}, {} is preserved in supplemental data",
                    fixture_product_name(&key),
                    fixture_product_id(&key)
                ),
                next_step: "keep the safe name and identifier; verify its frontend grouping and source mapping".to_string(),
                retryable: true,
            });
        }
        if let PositionSubject::WithdrawTicket(ticket) = &key.subject {
            let mut unlinked = ticket.reserve.is_none() && ticket.vault.is_none();
            let mut expired = false;
            for observation in &canonical {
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
        record_of_key.insert(key.clone(), (fixture_group_for_key(&key), canonical));
    }

    conflicts.extend(detected_conflicts);
    conflicts.sort_by(|a, b| {
        fixture_conflict_identity(a)
            .cmp(&fixture_conflict_identity(b))
            .then_with(|| a.reason.cmp(&b.reason))
    });
    conflicts.dedup_by(|a, b| fixture_conflict_identity(a) == fixture_conflict_identity(b));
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
    all_issues.sort_by_key(|issue| serde_json::to_string(issue).unwrap_or_default());
    all_issues.dedup();

    let mut flat_observations = Vec::new();
    let mut keys: BTreeSet<PositionKey> = record_of_key.keys().cloned().collect();
    let mut fields_by_key: BTreeMap<PositionKey, BTreeSet<FieldId>> = BTreeMap::new();
    for (key, (_, record_observations)) in &record_of_key {
        let fields = fields_by_key.entry(key.clone()).or_default();
        for observation in record_observations {
            fields.insert(observation.field.clone());
            flat_observations.push(observation.clone());
        }
    }
    flat_observations
        .sort_by_key(|observation| serde_json::to_string(observation).unwrap_or_default());
    for conflict in &conflicts {
        keys.insert(conflict.key.clone());
        keys.insert(conflict.first.key.clone());
        keys.insert(conflict.second.key.clone());
    }
    for issue in &all_issues {
        for affected in &issue.affected {
            if let AffectedItem::Position(key) = affected {
                keys.insert(key.clone());
            }
        }
    }
    let positions = keys
        .into_iter()
        .map(|key| {
            let fields = fields_by_key
                .get(&key)
                .map(|fields| fields.iter().cloned().collect())
                .unwrap_or_default();
            let accounts = match &key.subject {
                PositionSubject::Obligation(locator) => vec![locator.obligation.clone()],
                PositionSubject::Vault(locator) => vec![locator.vault.clone()],
                PositionSubject::Strategy(locator) => vec![locator.strategy.clone()],
                PositionSubject::Stake(locator) => vec![locator.farm.clone()],
                PositionSubject::WithdrawTicket(locator) => {
                    let mut accounts = vec![locator.ticket.clone()];
                    if let Some(reserve) = &locator.reserve {
                        accounts.push(reserve.clone());
                    }
                    if let Some(vault) = &locator.vault {
                        accounts.push(vault.clone());
                    }
                    accounts
                }
                PositionSubject::UnknownProduct(locator) => vec![locator.product_id.clone()],
            };
            PositionFieldApplicability {
                group: fixture_group_for_key(&key),
                key,
                fields,
                accounts,
            }
        })
        .collect();
    let groups = [
        PageGroup::Borrowing,
        PageGroup::Multiply,
        PageGroup::Leverage,
        PageGroup::Earn,
        PageGroup::PrivateCredit,
        PageGroup::Liquidity,
        PageGroup::Staking,
        PageGroup::WithdrawTickets,
        PageGroup::Supplemental,
    ]
    .into_iter()
    .map(|group| PageGroupApplicability {
        group,
        label: fixture_group_label(group).to_string(),
        sections: PortfolioSection::ALL
            .iter()
            .copied()
            .filter(|section| fixture_group_for_section(*section) == group)
            .collect(),
        obligation: matches!(
            group,
            PageGroup::Borrowing | PageGroup::Multiply | PageGroup::Leverage
        ),
    })
    .collect();
    AttributedDataset {
        target: target.clone(),
        observations: flat_observations,
        conflicts,
        issues: all_issues,
        field_applicability: AttributedFieldApplicability {
            positions,
            groups,
            group_breaking_issue_codes: vec![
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
            ],
        },
        sections: dataset.sections.clone(),
        accounts: dataset.accounts.clone(),
        slot_range: dataset.slot_range,
        observed_at: dataset.observed_at,
    }
}

fn fixture_has_unique_key(key: &PositionKey) -> bool {
    match &key.subject {
        PositionSubject::Obligation(locator) => {
            !locator.market.0.trim().is_empty() && !locator.obligation.0.trim().is_empty()
        }
        PositionSubject::Vault(locator) => !locator.vault.0.trim().is_empty(),
        PositionSubject::Strategy(locator) => {
            !locator.strategy.0.trim().is_empty() && !locator.share_mint.0.trim().is_empty()
        }
        PositionSubject::Stake(locator) => {
            !locator.farm.0.trim().is_empty() && !locator.mint.0.trim().is_empty()
        }
        PositionSubject::WithdrawTicket(locator) => !locator.ticket.0.trim().is_empty(),
        PositionSubject::UnknownProduct(locator) => !locator.product_id.0.trim().is_empty(),
    }
}

fn fixture_kind_label(kind: EquityKind) -> &'static str {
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

fn fixture_raw_key_for(observation: &Observation, index: usize) -> PositionKey {
    PositionKey {
        network: observation.key.network,
        wallet: observation.key.wallet.clone(),
        kind: observation.key.kind,
        subject: PositionSubject::UnknownProduct(UnknownProductLocator {
            product_name: format!(
                "raw observation for {}",
                fixture_kind_label(observation.key.kind)
            ),
            product_id: AccountId::new(format!("{}#row{}", observation.source.locator, index)),
        }),
    }
}

fn fixture_is_underlying_borrow(observation: &Observation) -> bool {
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

fn fixture_product_name(key: &PositionKey) -> String {
    match &key.subject {
        PositionSubject::UnknownProduct(locator) => locator.product_name.clone(),
        _ => format!("{} (unspecified)", fixture_kind_label(key.kind)),
    }
}

fn fixture_product_id(key: &PositionKey) -> String {
    match &key.subject {
        PositionSubject::UnknownProduct(locator) => locator.product_id.as_str().to_string(),
        _ => "unknown".to_string(),
    }
}

fn fixture_observation_sort_key(observation: &Observation) -> String {
    serde_json::to_string(observation).unwrap_or_default()
}

fn fixture_conflict_identity(conflict: &ConflictingObservation) -> String {
    format!(
        "{}|{}|{}|{}",
        serde_json::to_string(&conflict.key).unwrap_or_default(),
        serde_json::to_string(&conflict.field).unwrap_or_default(),
        fixture_observation_sort_key(&conflict.first),
        fixture_observation_sort_key(&conflict.second)
    )
}

fn fixture_unit_matches_catalog(unit: &Unit, catalog_unit: &str) -> bool {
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
        "PendingVerification" => true,
        _ => false,
    }
}

fn fixture_missing_reason_issue_code(reason: MissingReason) -> Option<IssueCode> {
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

fn fixture_validate_observation_against_catalog(
    observation: &Observation,
    catalog: &FieldCatalog,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    let affected = vec![
        AffectedItem::Position(observation.key.clone()),
        AffectedItem::Field(observation.field.clone()),
    ];
    match catalog
        .fields
        .iter()
        .find(|row| row.id == observation.field.as_str())
    {
        None => issues.push(Issue {
            code: IssueCode::UnmappedField,
            affected: vec![
                AffectedItem::Position(observation.key.clone()),
                AffectedItem::Field(observation.field.clone()),
            ],
            reason: format!(
                "field {} is not present in the page field catalog",
                observation.field.as_str()
            ),
            next_step: "map the field in contracts/positions/field-catalog.json before claiming frontend coverage".to_string(),
            retryable: false,
        }),
        Some(contract) => {
            if let FieldApplicabilityStatus::Pending { reason } =
                fixture_field_status(catalog, &observation.field)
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
            if !fixture_unit_matches_catalog(&observation.unit, &contract.unit) {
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
        && let Some(code) = fixture_missing_reason_issue_code(*reason)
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

fn fixture_group_for_key(key: &PositionKey) -> PageGroup {
    if matches!(key.subject, PositionSubject::UnknownProduct(_)) {
        return PageGroup::Supplemental;
    }
    match key.kind {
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

fn fixture_group_label(group: PageGroup) -> &'static str {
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

fn fixture_group_for_section(section: PortfolioSection) -> PageGroup {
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

fn fixture_field_status(catalog: &FieldCatalog, field: &FieldId) -> FieldApplicabilityStatus {
    match catalog.fields.iter().find(|row| row.id == field.as_str()) {
        None => FieldApplicabilityStatus::Unmapped,
        Some(contract) => {
            let pending = catalog
                .pending_verification
                .iter()
                .find(|pending| pending.field_id == contract.id);
            if contract.verification.status == "pending" || pending.is_some() {
                FieldApplicabilityStatus::Pending {
                    reason: pending
                        .map(|pending| pending.reason.clone())
                        .unwrap_or_else(|| contract.verification.note.clone()),
                }
            } else {
                FieldApplicabilityStatus::Mapped
            }
        }
    }
}

fn fixture_source_origin_key(origin: SourceOrigin) -> &'static str {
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

fn fixture_merge_equal_observations(mut observations: Vec<Observation>) -> Observation {
    let mut sources: Vec<SourceRef> = Vec::new();
    for observation in &observations {
        sources.push(observation.source.clone());
        sources.extend(observation.corroborating_sources.iter().cloned());
    }
    sources.sort_by_key(|source| {
        (
            fixture_source_origin_key(source.origin).to_string(),
            source.locator.clone(),
        )
    });
    sources.dedup();
    observations.sort_by_key(|observation| {
        format!(
            "{}|{}|{}|{}|{}",
            fixture_source_origin_key(observation.source.origin),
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
    });
    let mut merged = observations
        .into_iter()
        .next()
        .expect("fixture merge requires at least one observation");
    if let Some((primary, rest)) = sources.split_first() {
        merged.source = primary.clone();
        merged.corroborating_sources = rest.to_vec();
    } else {
        merged.corroborating_sources = Vec::new();
    }
    merged
}

fn fixture_merge_record_observations(observations: Vec<Observation>) -> Vec<Observation> {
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
            .map(fixture_merge_equal_observations)
            .collect();
        merged.sort_by_key(|observation| serde_json::to_string(observation).unwrap_or_default());
        canonical.extend(merged);
    }
    canonical.sort_by_key(|observation| serde_json::to_string(observation).unwrap_or_default());
    canonical
}

fn fixture_values_conflict(first: &Observation, second: &Observation) -> bool {
    if matches!(first.value, ObservationValue::Missing(_))
        || matches!(second.value, ObservationValue::Missing(_))
    {
        return false;
    }
    first.value != second.value || first.unit != second.unit
}

fn seal_dataset(binding: &Binding, dataset: &Dataset) -> Report {
    let attributed = attributed_for_fixture(dataset);
    let mut session = SealReportSession::new();
    match session.advance(SealReportInput::Start(SealReportStart {
        request: SealRequest {
            binding: binding.clone(),
            dataset: attributed,
            missing_fields: Vec::new(),
        },
    })) {
        SealReportOutcome::Complete(report)
        | SealReportOutcome::Partial(report)
        | SealReportOutcome::Error(report) => report,
        other => panic!("expected sealed report, got {other:?}"),
    }
}

fn settle_reconciles(session: &mut QuerySession) -> Vec<QueryDispatch> {
    let mut dispatches_out = Vec::new();
    loop {
        let dispatches = session.take_dispatches();
        if dispatches.is_empty() {
            return dispatches_out;
        }
        for dispatch in dispatches {
            match dispatch {
                QueryDispatch::Reconcile(dataset) => {
                    let attributed = attributed_for_fixture(&dataset);
                    assert_eq!(
                        session.accept_reconciled(attributed),
                        ReplyDisposition::Accepted
                    );
                }
                QueryDispatch::Seal(request) => {
                    let mut sealer = SealReportSession::new();
                    let outcome =
                        sealer.advance(SealReportInput::Start(SealReportStart { request }));
                    assert_eq!(session.accept_sealed(outcome), ReplyDisposition::Accepted);
                }
                other => dispatches_out.push(other),
            }
        }
    }
}

fn ts(offset: i64) -> Timestamp {
    Timestamp::from_millis(TS + offset)
}

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope(network: Network) -> Scope {
    Scope::new("config-default", network)
}

fn target(network: Network, wallet_text: &str, request: &str) -> QueryTarget {
    QueryTarget {
        request_id: RequestId(request.to_string()),
        scope: scope(network),
        wallet: wallet(wallet_text),
        binding_revision: Revision(1),
        read_started_at: ts(0),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

fn obligation_key(
    network: Network,
    wallet_text: &str,
    kind: EquityKind,
    market: &str,
    obligation: &str,
) -> PositionKey {
    PositionKey::obligation(network, wallet(wallet_text), kind, market, obligation)
}

fn observation(
    key: PositionKey,
    field: &str,
    value: ObservationValue,
    unit: Unit,
    slot: u64,
) -> Observation {
    Observation {
        key,
        line: Some(AssetLine {
            direction: Direction::Deposit,
            reserve: Some(AccountId::new(RESERVE_SOL)),
            mint: MintId(MINT_SOL.to_string()),
        }),
        field: FieldId::new(field),
        value,
        unit,
        source: SourceRef {
            origin: SourceOrigin::PortfolioApi,
            locator: "fixture:query".to_string(),
        },
        observed_at: ts(0),
        data_time: Some(ts(0)),
        slot: Some(Slot(slot)),
        corroborating_sources: Vec::new(),
    }
}

fn fixture_field_unit(field: &str, default: Unit) -> Unit {
    match field {
        "borrowing.deposit_usd" | "borrowing.net_value" | "multiply.net_value" | "multiply.pnl" => {
            Unit::Usd
        }
        "multiply.ltv" | "multiply.net_apy" => Unit::Ratio,
        "unknown_product.id" => Unit::Identifier,
        _ => default,
    }
}

fn decimal_observation(key: PositionKey, field: &str, value: &str, slot: u64) -> Observation {
    observation(
        key,
        field,
        ObservationValue::Decimal(ExactDecimal::parse(value).unwrap()),
        fixture_field_unit(field, Unit::TokenAmount(9)),
        slot,
    )
}

fn missing_observation(
    key: PositionKey,
    field: &str,
    reason: MissingReason,
    slot: u64,
) -> Observation {
    observation(
        key,
        field,
        ObservationValue::Missing(reason),
        fixture_field_unit(field, Unit::TokenAmount(9)),
        slot,
    )
}

fn responded_section(section: PortfolioSection, slot: u64, min_slot: u64) -> SectionEvidence {
    SectionEvidence {
        section,
        indexed: Some(true),
        applied_slot: Some(Slot(slot)),
        min_slot: Some(Slot(min_slot)),
        read_at: ts(0),
        price_updated_at: Some(ts(0)),
        equity_updated_at: Some(ts(0)),
        stream_held: false,
        outcome: SectionOutcome::Responded,
        issue: None,
    }
}

fn complete_sections(base_slot: u64) -> Vec<SectionEvidence> {
    PortfolioSection::ALL
        .iter()
        .enumerate()
        .map(|(index, section)| responded_section(*section, base_slot + index as u64, base_slot))
        .collect()
}

fn account_evidence(
    wallet_text: &str,
    obligation: &str,
    market: &str,
    slot: u64,
) -> AccountEvidence {
    AccountEvidence {
        obligation: AccountId::new(obligation),
        market: MarketId(market.to_string()),
        program_owner: AccountId::new(PROGRAM_ID),
        wallet_owner: AccountId::new(wallet_text),
        layout: "obligation-v2".to_string(),
        program_owner_verified: true,
        wallet_owner_verified: true,
        market_verified: true,
        layout_supported: true,
        slot: Some(Slot(slot)),
        observed_at: ts(0),
        source: SourceRef {
            origin: SourceOrigin::KlendProgram,
            locator: "fixture:query".to_string(),
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn evidence(
    target: &QueryTarget,
    outcome: EvidenceOutcome,
    observations: Vec<Observation>,
    sections: Vec<SectionEvidence>,
    accounts: Vec<AccountEvidence>,
    issues: Vec<Issue>,
    unexamined: Vec<UnexaminedScope>,
    slot_range: Option<SlotRange>,
) -> ExternalEvidence {
    ExternalEvidence {
        target: target.clone(),
        source: SourceRef {
            origin: SourceOrigin::PortfolioApi,
            locator: "fixture:query".to_string(),
        },
        outcome,
        observations,
        sections,
        accounts,
        issues,
        unexamined,
        observed_at: ts(10),
        slot_range,
    }
}

fn with_origin(mut evidence: ExternalEvidence, origin: SourceOrigin) -> ExternalEvidence {
    evidence.source.origin = origin;
    evidence
}

fn accounts_reply(mut evidence: ExternalEvidence) -> QueryReply {
    evidence.source.origin = SourceOrigin::KlendProgram;
    QueryReply::accounts(evidence)
}

fn fields_reply(key: PositionKey, mut evidence: ExternalEvidence) -> QueryReply {
    evidence.source.origin = SourceOrigin::MetricsApi;
    QueryReply::fields(key, evidence)
}

fn issue(code: IssueCode, affected: Vec<AffectedItem>, retryable: bool) -> Issue {
    Issue {
        code,
        affected,
        reason: format!("fixture issue {code:?}"),
        next_step: "retry or resolve the gap".to_string(),
        retryable,
    }
}

fn dataset(
    network: Network,
    wallet_text: &str,
    observations: Vec<Observation>,
    sections: Vec<SectionEvidence>,
    accounts: Vec<AccountEvidence>,
    issues: Vec<Issue>,
) -> Dataset {
    Dataset {
        target: target(network, wallet_text, "req-fixture"),
        observations,
        conflicts: Vec::new(),
        sections,
        accounts,
        issues,
        slot_range: None,
        observed_at: ts(0),
    }
}

fn issue_code_name(code: IssueCode) -> String {
    serde_json::to_value(code)
        .unwrap()
        .as_str()
        .unwrap()
        .to_string()
}

fn report_issue_codes(report: &Report) -> BTreeSet<String> {
    report
        .issues
        .iter()
        .map(|issue| issue_code_name(issue.code))
        .collect()
}

fn fixture(name: &str) -> serde_json::Value {
    let path = format!(
        "{}/../../../fixtures/positions/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path}: {error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("parse {path}: {error}"))
}

fn start_plan(required_fields: Vec<FieldId>) -> QueryPlan {
    let mut field_requirements = BTreeMap::new();
    if !required_fields.is_empty() {
        field_requirements.insert(
            EquityKind::Lending,
            required_fields
                .into_iter()
                .map(|field| RequiredField {
                    field,
                    pricing: PricingBasis {
                        currency: Currency::Usd,
                        period: ObservationPeriod::Unknown,
                    },
                })
                .collect(),
        );
    }
    QueryPlan {
        sections: SectionKind::ALL.to_vec(),
        account_program_id: AccountId::new(PROGRAM_ID),
        required_fields: field_requirements,
    }
}

fn freeze_query_start(
    query_scope: Scope,
    request_id: RequestId,
    page_version: PageVersion,
    read_started_at: Timestamp,
    binding_result: ProcessResult<Binding>,
) -> QueryStart {
    let target_result =
        FreezeTargetSession::new().advance(FreezeTargetInput::Start(FreezeTargetStart {
            scope: query_scope.clone(),
            request_id: request_id.clone(),
            page_version: page_version.clone(),
            read_started_at,
            binding_result,
        }));
    QueryStart {
        scope: query_scope,
        request_id,
        page_version,
        read_started_at,
        target_result,
    }
}

fn start_bound(
    network: Network,
    wallet_text: &str,
    request: &str,
    plan: QueryPlan,
) -> QuerySession {
    let start = freeze_query_start(
        scope(network),
        RequestId(request.to_string()),
        PageVersion::new(PAGE_VERSION),
        ts(0),
        ProcessResult::Completed(Binding::bound(Revision(1), wallet(wallet_text))),
    );
    match start_query(start, plan) {
        StartOutcome::Started(session) => *session,
        other => panic!("expected started session, got {other:?}"),
    }
}

fn key_value_map(report: &Report) -> BTreeMap<(String, String), String> {
    let mut values = BTreeMap::new();
    for record in &report.positions {
        let obligation = match &record.key.subject {
            PositionSubject::Obligation(locator) => locator.obligation.0.clone(),
            _ => "non-obligation".to_string(),
        };
        for observation in &record.observations {
            if let ObservationValue::Decimal(decimal) = &observation.value {
                values.insert(
                    (obligation.clone(), observation.field.0.clone()),
                    decimal.as_str().to_string(),
                );
            }
        }
    }
    values
}

fn check_complete_positions(
    report: &Report,
    expected: &[(&str, &str, &str)],
) -> Result<(), String> {
    if report.status != Completeness::Complete {
        return Err(format!("expected complete, got {:?}", report.status));
    }
    if !report.issues.is_empty() {
        return Err(format!("unexpected issues: {:?}", report.issues));
    }
    let expected_positions: BTreeSet<&str> = expected
        .iter()
        .map(|(obligation, _, _)| *obligation)
        .collect();
    let actual = key_value_map(report);
    let expected: BTreeMap<(String, String), String> = expected
        .iter()
        .map(|(obligation, field, value)| {
            (
                (obligation.to_string(), field.to_string()),
                value.to_string(),
            )
        })
        .collect();
    if actual != expected {
        return Err(format!("expected {expected:?}, got {actual:?}"));
    }
    if report.positions.len() != expected_positions.len() {
        return Err(format!(
            "expected {} positions, got {}",
            expected_positions.len(),
            report.positions.len()
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// R3: absent or unreadable bindings never dispatch a query
// ---------------------------------------------------------------------------

#[test]
fn unbound_cleared_and_unreadable_bindings_prompt_with_zero_queries() {
    for binding in [Binding::unbound(Revision(0)), Binding::cleared(Revision(3))] {
        let start = freeze_query_start(
            scope(Network::MainnetBeta),
            RequestId("req-unbound".to_string()),
            PageVersion::new(PAGE_VERSION),
            ts(0),
            ProcessResult::Completed(binding),
        );
        match start_query(start, start_plan(Vec::new())) {
            StartOutcome::Unbound(error) => {
                assert_eq!(error.code, SafeErrorCode::Unbound);
                assert_eq!(error.message, "bind a public address first");
            }
            other => panic!("expected unbound outcome, got {other:?}"),
        }
    }

    let failed = freeze_query_start(
        scope(Network::Devnet),
        RequestId("req-setting-error".to_string()),
        PageVersion::new(PAGE_VERSION),
        ts(0),
        ProcessResult::Failed(SafeError::new(
            SafeErrorCode::SettingCorrupt,
            "settings corrupt",
        )),
    );
    match start_query(failed, start_plan(Vec::new())) {
        StartOutcome::SettingError(error) => {
            assert_eq!(error.code, SafeErrorCode::SettingCorrupt);
        }
        other => panic!("expected setting error, got {other:?}"),
    }
}

fn query_state_from_spec(name: &str) -> query_flow::State {
    query_flow::State::ALL
        .iter()
        .copied()
        .find(|state| state.name() == name)
        .unwrap_or_else(|| panic!("unknown query state {name}"))
}

fn query_event_from_spec(name: &str) -> query_flow::Event {
    query_flow::Event::ALL
        .iter()
        .copied()
        .find(|event| event.name() == name)
        .unwrap_or_else(|| panic!("unknown query event {name}"))
}

#[test]
fn query_flow_is_bounded_exhaustively_reachable() {
    use uniclaviger_kernel::{MachineSpec, validate_machine};

    assert_eq!(validate_machine(&query_flow::SPEC), Ok(()));
    let spec: &MachineSpec = &query_flow::SPEC;
    assert!(
        spec.open.is_empty(),
        "query_flow must close every open state"
    );
    assert_eq!(
        spec.transitions
            .iter()
            .filter(|transition| transition.target == uniclaviger_kernel::REJECT_TARGET)
            .count(),
        47,
        "query_flow must declare explicit rejects for all non-transition cells"
    );
    assert!(
        spec.transitions
            .iter()
            .all(|transition| transition.target != uniclaviger_kernel::IGNORE_TARGET),
        "query_flow must reject rather than ignore illegal events"
    );
    let declared: Vec<(query_flow::State, query_flow::Event, query_flow::State)> = spec
        .transitions
        .iter()
        .filter(|transition| transition.target != uniclaviger_kernel::REJECT_TARGET)
        .map(|transition| {
            (
                query_state_from_spec(transition.from),
                query_event_from_spec(transition.event),
                query_state_from_spec(transition.target),
            )
        })
        .collect();
    let report = support::walk_machine(
        query_state_from_spec(spec.initial),
        query_flow::State::ALL,
        spec.terminal,
        query_flow::Event::ALL,
        &declared,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
        16,
    );

    let expected_states: BTreeSet<String> = query_flow::State::ALL
        .iter()
        .map(|state| state.name().to_string())
        .collect();
    assert_eq!(report.reachable_states, expected_states);
    let declared_edges: BTreeSet<(String, String, String)> = spec
        .transitions
        .iter()
        .filter(|transition| transition.target != uniclaviger_kernel::REJECT_TARGET)
        .map(|transition| {
            (
                transition.from.to_string(),
                transition.event.to_string(),
                transition.target.to_string(),
            )
        })
        .collect();
    assert_eq!(report.reachable_edges, declared_edges);
    for state in query_flow::State::ALL {
        let has_outgoing = query_flow::Event::ALL
            .iter()
            .any(|event| state.step(*event).is_some());
        let is_terminal = spec.terminal.contains(&state.name());
        assert_eq!(
            has_outgoing,
            !is_terminal,
            "state {} terminal={is_terminal} outgoing={has_outgoing}",
            state.name()
        );
    }
}

#[test]
fn query_flow_machine_matches_fixture_event_sequences() {
    let value = fixture("expected-event-sequences.json");
    let query = &value["query_flow"];
    assert_eq!(query["initial"], query_flow::SPEC.initial);
    let state_by_name = |name: &str| {
        query_flow::State::ALL
            .iter()
            .copied()
            .find(|state| state.name() == name)
            .unwrap_or_else(|| panic!("unknown state {name}"))
    };
    let event_by_name = |name: &str| {
        query_flow::Event::ALL
            .iter()
            .copied()
            .find(|event| event.name() == name)
            .unwrap_or_else(|| panic!("unknown event {name}"))
    };
    for sequence in query["sequences"].as_array().unwrap() {
        for step in sequence["steps"].as_array().unwrap() {
            let from = state_by_name(step[0].as_str().unwrap());
            let event = event_by_name(step[1].as_str().unwrap());
            let expected = state_by_name(step[2].as_str().unwrap());
            assert_eq!(from.step(event), Some(expected));
        }
    }
}

// ---------------------------------------------------------------------------
// R6/R7/P: coverage decision table and fault fixtures
// ---------------------------------------------------------------------------

fn fault_dataset(id: &str) -> Option<Dataset> {
    let key_a1 = obligation_key(
        Network::MainnetBeta,
        WALLET_A,
        EquityKind::Lending,
        MARKET_1,
        OBLIGATION_A1,
    );
    let key_a2 = obligation_key(
        Network::MainnetBeta,
        WALLET_A,
        EquityKind::Lending,
        MARKET_1,
        OBLIGATION_A2,
    );
    let key_a3 = obligation_key(
        Network::MainnetBeta,
        WALLET_A,
        EquityKind::Lending,
        MARKET_2,
        OBLIGATION_A3,
    );
    let dataset = match id {
        "complete_empty" => dataset(
            Network::MainnetBeta,
            WALLET_A,
            vec![],
            complete_sections(2000),
            vec![],
            vec![],
        ),
        "complete_positions" => dataset(
            Network::MainnetBeta,
            WALLET_A,
            vec![
                decimal_observation(key_a1.clone(), "borrowing.deposit_quantity", "10", 2000),
                decimal_observation(key_a2.clone(), "borrowing.deposit_quantity", "500", 2000),
                decimal_observation(key_a3.clone(), "borrowing.borrow_quantity", "0.5", 2001),
            ],
            complete_sections(2000),
            vec![
                account_evidence(WALLET_A, OBLIGATION_A1, MARKET_1, 2000),
                account_evidence(WALLET_A, OBLIGATION_A2, MARKET_1, 2000),
                account_evidence(WALLET_A, OBLIGATION_A3, MARKET_2, 2001),
            ],
            vec![],
        ),
        "partial_account_decode_failure" => dataset(
            Network::MainnetBeta,
            WALLET_A,
            vec![
                decimal_observation(key_a1.clone(), "borrowing.deposit_quantity", "10", 2000),
                decimal_observation(key_a2.clone(), "borrowing.deposit_quantity", "500", 2000),
            ],
            complete_sections(2000),
            vec![
                account_evidence(WALLET_A, OBLIGATION_A1, MARKET_1, 2000),
                account_evidence(WALLET_A, OBLIGATION_A2, MARKET_1, 2000),
            ],
            vec![issue(
                IssueCode::DecodeFailure,
                vec![AffectedItem::Account(AccountId::new(OBLIGATION_A3))],
                true,
            )],
        ),
        "pagination_interrupt" => dataset(
            Network::MainnetBeta,
            WALLET_A,
            vec![decimal_observation(
                key_a1.clone(),
                "borrowing.deposit_quantity",
                "10",
                2000,
            )],
            complete_sections(2000),
            vec![account_evidence(WALLET_A, OBLIGATION_A1, MARKET_1, 2000)],
            vec![issue(
                IssueCode::PaginationInterrupted,
                vec![AffectedItem::Section(PortfolioSection::Lending)],
                true,
            )],
        ),
        "full_timeout" => dataset(
            Network::MainnetBeta,
            WALLET_A,
            vec![],
            vec![],
            vec![],
            vec![issue(IssueCode::Timeout, vec![AffectedItem::All], true)],
        ),
        "source_failed_empty_list" => dataset(
            Network::MainnetBeta,
            WALLET_A,
            vec![],
            vec![],
            vec![],
            vec![issue(
                IssueCode::SourceFailed,
                vec![AffectedItem::All],
                true,
            )],
        ),
        "unproven_coverage_empty" => {
            let sections = PortfolioSection::ALL
                .iter()
                .map(|section| {
                    let mut section = responded_section(*section, 2000, 2000);
                    section.indexed = Some(false);
                    section.applied_slot = None;
                    section
                })
                .collect();
            dataset(
                Network::MainnetBeta,
                WALLET_A,
                vec![],
                sections,
                vec![],
                vec![],
            )
        }
        "stream_held" => {
            let mut sections = complete_sections(2000);
            sections
                .iter_mut()
                .find(|section| section.section == PortfolioSection::WithdrawTickets)
                .unwrap()
                .stream_held = true;
            dataset(
                Network::MainnetBeta,
                WALLET_A,
                vec![decimal_observation(
                    key_a1.clone(),
                    "borrowing.deposit_quantity",
                    "10",
                    2000,
                )],
                sections,
                vec![],
                vec![],
            )
        }
        "rate_unavailable" => dataset(
            Network::MainnetBeta,
            WALLET_A,
            vec![missing_observation(
                key_a1.clone(),
                "borrowing.deposit_quantity",
                MissingReason::RateUnavailable,
                2000,
            )],
            complete_sections(2000),
            vec![],
            vec![],
        ),
        "price_unavailable" => dataset(
            Network::MainnetBeta,
            WALLET_A,
            vec![
                decimal_observation(key_a1.clone(), "borrowing.deposit_quantity", "10", 2000),
                missing_observation(
                    key_a1.clone(),
                    "borrowing.deposit_usd",
                    MissingReason::PriceUnavailable,
                    2000,
                ),
            ],
            complete_sections(2000),
            vec![],
            vec![],
        ),
        "different_slots" => {
            let sections: Vec<SectionEvidence> = PortfolioSection::ALL
                .iter()
                .enumerate()
                .map(|(index, section)| responded_section(*section, 2000 + index as u64, 2000))
                .collect();
            dataset(
                Network::MainnetBeta,
                WALLET_A,
                vec![decimal_observation(
                    key_a1.clone(),
                    "borrowing.deposit_quantity",
                    "10",
                    2004,
                )],
                sections,
                vec![],
                vec![],
            )
        }
        "stale_data" => dataset(
            Network::MainnetBeta,
            WALLET_A,
            vec![missing_observation(
                key_a1.clone(),
                "borrowing.deposit_quantity",
                MissingReason::Stale,
                2000,
            )],
            complete_sections(2000),
            vec![],
            vec![],
        ),
        "truncated_pnl" => dataset(
            Network::MainnetBeta,
            WALLET_A,
            vec![
                decimal_observation(key_a1.clone(), "borrowing.deposit_quantity", "10", 2000),
                missing_observation(
                    key_a1.clone(),
                    "multiply.pnl",
                    MissingReason::TruncatedHistory,
                    2000,
                ),
            ],
            complete_sections(2000),
            vec![],
            vec![],
        ),
        "unknown_product" => {
            let unknown_key = PositionKey {
                network: Network::MainnetBeta,
                wallet: wallet(WALLET_A),
                kind: EquityKind::Unknown,
                subject: PositionSubject::UnknownProduct(UnknownProductLocator {
                    product_name: "Example Omni Position".to_string(),
                    product_id: AccountId::new("3HnQy4daBH3Kp7cG1LJ52JSujvnvskoUkevGLNVFcU8B"),
                }),
            };
            dataset(
                Network::MainnetBeta,
                WALLET_A,
                vec![decimal_observation(
                    unknown_key,
                    "unknown_product.id",
                    "1",
                    2000,
                )],
                complete_sections(2000),
                vec![],
                vec![],
            )
        }
        "missing_unique_key" => dataset(
            Network::MainnetBeta,
            WALLET_A,
            vec![decimal_observation(
                key_a1.clone(),
                "borrowing.deposit_quantity",
                "10",
                2000,
            )],
            complete_sections(2000),
            vec![account_evidence(WALLET_A, OBLIGATION_A1, MARKET_1, 2000)],
            vec![issue(
                IssueCode::MissingUniqueKey,
                vec![AffectedItem::All],
                true,
            )],
        ),
        "conflicting_same_key" => dataset(
            Network::MainnetBeta,
            WALLET_A,
            vec![
                decimal_observation(key_a1.clone(), "borrowing.deposit_quantity", "10", 2000),
                decimal_observation(key_a1.clone(), "borrowing.deposit_quantity", "11", 2000),
            ],
            complete_sections(2000),
            vec![],
            vec![],
        ),
        "unsupported_network" => dataset(
            Network::Devnet,
            WALLET_A,
            vec![],
            vec![],
            vec![],
            vec![issue(
                IssueCode::UnsupportedNetwork,
                vec![AffectedItem::All],
                false,
            )],
        ),
        "unbound_query" => return None,
        other => panic!("unhandled fault fixture {other}"),
    };
    Some(dataset)
}

#[test]
fn fault_table_decision_table_matches_sealed_reports() {
    let value = fixture("fault-table.json");
    let fixtures = value["fixtures"].as_array().unwrap();
    assert!(fixtures.len() >= 18);
    for entry in fixtures {
        let id = entry["id"].as_str().unwrap();
        let expected_status = entry["expected_status"].as_str().unwrap();
        let expected_usable = entry["usable_facts"].as_bool().unwrap();
        let expected_proven_empty = entry["proven_empty_scope"].as_bool().unwrap();
        let expected_retry = entry["retry_hint"].as_bool().unwrap();
        let expected_may_empty = entry["may_claim_no_positions"].as_bool().unwrap();
        let expected_codes: BTreeSet<String> = entry["expected_issue_codes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|code| code.as_str().unwrap().to_string())
            .collect();

        if id == "unbound_query" {
            let start = freeze_query_start(
                scope(Network::MainnetBeta),
                RequestId("req-unbound".to_string()),
                PageVersion::new(PAGE_VERSION),
                ts(0),
                ProcessResult::Completed(Binding::unbound(Revision(0))),
            );
            match start_query(start, start_plan(Vec::new())) {
                StartOutcome::Unbound(error) => {
                    assert_eq!(error.code, SafeErrorCode::Unbound);
                    assert_eq!(expected_status, "error");
                    assert!(!expected_usable);
                    assert!(!expected_proven_empty);
                    assert!(!expected_retry);
                    assert!(!expected_may_empty);
                    assert_eq!(expected_codes, BTreeSet::from(["unbound".to_string()]));
                }
                other => panic!("unbound fixture did not prompt bind: {other:?}"),
            }
            continue;
        }

        let dataset = fault_dataset(id).unwrap_or_else(|| panic!("missing builder for {id}"));
        let assessment = SealReportSession::assess(&attributed_for_fixture(&dataset));
        let frozen_binding = Binding::bound(
            dataset.target.binding_revision,
            dataset.target.wallet.clone(),
        );
        let report = seal_dataset(&frozen_binding, &dataset);

        let actual_status = serde_json::to_value(report.status)
            .unwrap()
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(actual_status, expected_status, "fixture {id} status");
        assert_eq!(
            assessment.usable_facts, expected_usable,
            "fixture {id} usable facts"
        );
        assert_eq!(
            assessment.proven_empty_scope, expected_proven_empty,
            "fixture {id} proven empty"
        );
        assert_eq!(
            report.requires_retry, expected_retry,
            "fixture {id} retry hint"
        );
        assert_eq!(
            report.proven_empty_scope, expected_may_empty,
            "fixture {id} may claim no positions"
        );
        assert_eq!(
            report_issue_codes(&report),
            expected_codes,
            "fixture {id} issues"
        );
        assert_eq!(report.command, CommandKind::Query);
        assert_eq!(report.schema_version.as_str(), JSON_SCHEMA_VERSION);
        assert_eq!(report.scope_version.as_str(), PAGE_VERSION);
        assert_eq!(report.target, Some(dataset.target.clone()));
    }
}

#[test]
fn report_only_claims_no_positions_for_complete_proven_empty_scope() {
    let empty = fault_dataset("complete_empty").unwrap();
    let binding = Binding::bound(Revision(1), wallet(WALLET_A));
    let complete_empty = seal_dataset(&binding, &empty);
    assert_eq!(complete_empty.status, Completeness::Complete);
    assert!(complete_empty.positions.is_empty());
    assert!(complete_empty.groups.is_empty());
    assert!(complete_empty.proven_empty_scope);
    assert!(!complete_empty.requires_retry);

    let partial = seal_dataset(&binding, &fault_dataset("stream_held").unwrap());
    assert_eq!(partial.status, Completeness::Partial);
    assert!(!partial.proven_empty_scope);
    assert!(
        !partial.positions.is_empty(),
        "known details must be preserved"
    );

    let error = seal_dataset(&binding, &fault_dataset("full_timeout").unwrap());
    assert_eq!(error.status, Completeness::Error);
    assert!(error.positions.is_empty());
    assert!(error.groups.is_empty());
    assert!(!error.proven_empty_scope);
    assert!(error.requires_retry);

    let different_slots = seal_dataset(&binding, &fault_dataset("different_slots").unwrap());
    assert_eq!(different_slots.status, Completeness::Complete);
    assert!(different_slots.issues.is_empty());
    assert!(!different_slots.requires_retry);
    let range = different_slots.slot_range.unwrap();
    assert_eq!(range.min, Some(Slot(2000)));
    assert_eq!(range.max, Some(Slot(2007)));
    assert_ne!(range.min, range.max, "no single snapshot may be claimed");
}

// ---------------------------------------------------------------------------
// Scripted session: correlation, cancellation, duplicates and late results
// ---------------------------------------------------------------------------

fn empty_complete_evidence(target: &QueryTarget) -> ExternalEvidence {
    evidence(
        target,
        EvidenceOutcome::Complete,
        vec![],
        complete_sections(2000),
        vec![],
        vec![],
        vec![],
        Some(SlotRange::new(Some(Slot(2000)), Some(Slot(2007)))),
    )
}

#[test]
fn scripted_session_ignores_wrong_typed_stale_duplicate_and_late_replies() {
    let mut session = start_bound(
        Network::MainnetBeta,
        WALLET_A,
        "req-correlation",
        start_plan(Vec::new()),
    );
    assert_eq!(session.stage(), query_flow::State::Collect);
    let dispatches = settle_reconciles(&mut session);
    assert_eq!(dispatches.len(), 2);
    assert!(matches!(dispatches[0], QueryDispatch::Sections(_)));
    assert!(matches!(dispatches[1], QueryDispatch::AccountEvidence(_)));
    assert!(
        dispatches
            .iter()
            .all(|dispatch| dispatch.target() == session.target())
    );

    let portfolio = empty_complete_evidence(session.target());
    let klend = evidence(
        session.target(),
        EvidenceOutcome::Complete,
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        None,
    );

    // Wrong requirement kind while collecting.
    let wrong_typed = fields_reply(
        obligation_key(
            Network::MainnetBeta,
            WALLET_A,
            EquityKind::Lending,
            MARKET_1,
            OBLIGATION_A1,
        ),
        portfolio.clone(),
    );
    assert_eq!(
        session.accept_reply(wrong_typed),
        ReplyDisposition::IgnoredWrongType
    );
    assert_eq!(session.stage(), query_flow::State::Collect);

    // A reply whose evidence origin contradicts its requirement kind is
    // rejected by the owner session before any correlation or stage advance.
    let wrong_origin = with_origin(portfolio.clone(), SourceOrigin::MetricsApi);
    assert_eq!(
        session.accept_reply(QueryReply::sections(wrong_origin)),
        ReplyDisposition::RejectedSource(SafeError::new(
            SafeErrorCode::ContractViolation,
            "portfolio task returned evidence from an unexpected source type"
        ))
    );
    assert_eq!(session.stage(), query_flow::State::Collect);

    // Collection reply carrying an unexpected per-key subject is wrong-typed.
    let wrong_shape = QueryReply::sections(portfolio.clone()).with_subject_key(obligation_key(
        Network::MainnetBeta,
        WALLET_A,
        EquityKind::Lending,
        MARKET_1,
        OBLIGATION_A1,
    ));
    assert_eq!(
        session.accept_reply(wrong_shape),
        ReplyDisposition::IgnoredWrongType
    );

    // A stale reply for a different target must not advance or attribute data.
    let target_b = target(Network::MainnetBeta, WALLET_B, "req-old");
    let stale = evidence(
        &target_b,
        EvidenceOutcome::Complete,
        vec![],
        complete_sections(2000),
        vec![],
        vec![],
        vec![],
        None,
    );
    assert_eq!(
        session.accept_reply(QueryReply::sections(stale)),
        ReplyDisposition::IgnoredStaleTarget
    );
    assert_eq!(session.stage(), query_flow::State::Collect);
    assert_eq!(session.reports_emitted(), 0);

    // Out-of-order delivery is accepted: account evidence arrives before
    // base sections. Account evidence alone never seals an empty report.
    assert_eq!(
        session.accept_reply(accounts_reply(klend.clone())),
        ReplyDisposition::Accepted
    );
    assert_eq!(session.stage(), query_flow::State::Collect);
    assert!(session.terminal().is_none());
    assert_eq!(session.reports_emitted(), 0);
    assert_eq!(
        session.accept_reply(QueryReply::sections(portfolio.clone())),
        ReplyDisposition::Accepted
    );
    settle_reconciles(&mut session);
    assert!(matches!(
        session.terminal(),
        Some(QueryTerminal::Complete(_))
    ));
    assert_eq!(session.reports_emitted(), 1);
    assert_eq!(session.stage(), query_flow::State::CompleteReport);

    // Duplicate and late terminal results do not advance or emit another report.
    assert_eq!(
        session.accept_reply(accounts_reply(klend)),
        ReplyDisposition::IgnoredTerminal
    );
    assert_eq!(
        session.accept_reply(QueryReply::sections(portfolio)),
        ReplyDisposition::IgnoredTerminal
    );
    assert_eq!(session.reports_emitted(), 1);
    assert_eq!(session.contract_errors().len(), 5);
    for error in session.contract_errors() {
        assert_eq!(error.code, SafeErrorCode::ContractViolation);
        assert!(!error.message.contains(WALLET_A));
        assert!(!error.message.contains(WALLET_B));
        assert!(!error.message.contains(OBLIGATION_A1));
    }
}

#[test]
fn scripted_session_supplements_fields_per_key_and_preserves_partial_failures() {
    let key1 = obligation_key(
        Network::MainnetBeta,
        WALLET_A,
        EquityKind::Lending,
        MARKET_1,
        OBLIGATION_A1,
    );
    let key2 = obligation_key(
        Network::MainnetBeta,
        WALLET_A,
        EquityKind::Lending,
        MARKET_1,
        OBLIGATION_A2,
    );
    let mut session = start_bound(
        Network::MainnetBeta,
        WALLET_A,
        "req-fields",
        start_plan(vec![FieldId::new("borrowing.deposit_usd")]),
    );
    settle_reconciles(&mut session);
    let portfolio = evidence(
        session.target(),
        EvidenceOutcome::Complete,
        vec![
            decimal_observation(key1.clone(), "borrowing.deposit_quantity", "10", 2000),
            decimal_observation(key2.clone(), "borrowing.deposit_quantity", "500", 2000),
        ],
        complete_sections(2000),
        vec![
            account_evidence(WALLET_A, OBLIGATION_A1, MARKET_1, 2000),
            account_evidence(WALLET_A, OBLIGATION_A2, MARKET_1, 2000),
        ],
        vec![],
        vec![],
        Some(SlotRange::new(Some(Slot(2000)), Some(Slot(2007)))),
    );
    let klend = evidence(
        session.target(),
        EvidenceOutcome::Complete,
        vec![],
        vec![],
        vec![
            account_evidence(WALLET_A, OBLIGATION_A1, MARKET_1, 2000),
            account_evidence(WALLET_A, OBLIGATION_A2, MARKET_1, 2000),
        ],
        vec![],
        vec![],
        None,
    );
    assert_eq!(
        session.accept_reply(QueryReply::sections(portfolio)),
        ReplyDisposition::Accepted
    );
    assert_eq!(
        session.accept_reply(accounts_reply(klend)),
        ReplyDisposition::Accepted
    );
    let metric_dispatches = settle_reconciles(&mut session);
    assert_eq!(session.stage(), query_flow::State::FillFields);
    assert_eq!(metric_dispatches.len(), 2);
    let mut keys: Vec<PositionKey> = metric_dispatches
        .iter()
        .map(|dispatch| match dispatch {
            QueryDispatch::Fields(requirement) => requirement.key.clone(),
            other => panic!("unexpected dispatch {other:?}"),
        })
        .collect();
    keys.sort();
    assert_eq!(keys, vec![key1.clone(), key2.clone()]);

    // Key2 returns known, key1 returns partially available and unavailable.
    let reply_key2 = fields_reply(
        key2.clone(),
        evidence(
            session.target(),
            EvidenceOutcome::Complete,
            vec![decimal_observation(
                key2.clone(),
                "borrowing.deposit_usd",
                "500",
                2000,
            )],
            vec![],
            vec![],
            vec![],
            vec![],
            None,
        ),
    );
    let reply_key1 = fields_reply(
        key1.clone(),
        evidence(
            session.target(),
            EvidenceOutcome::Partial(StopReason::Timeout),
            vec![decimal_observation(
                key1.clone(),
                "borrowing.deposit_usd",
                "10",
                2000,
            )],
            vec![],
            vec![],
            vec![issue(
                IssueCode::Timeout,
                vec![AffectedItem::Position(key1.clone())],
                true,
            )],
            vec![UnexaminedScope {
                description: "remaining metrics fields".to_string(),
                section: None,
            }],
            None,
        ),
    );

    // Wrong key and duplicate reply are ignored while the stage stays stable.
    let wrong_key = obligation_key(
        Network::MainnetBeta,
        WALLET_A,
        EquityKind::Lending,
        MARKET_2,
        OBLIGATION_A3,
    );
    let wrong_reply = fields_reply(
        wrong_key,
        evidence(
            session.target(),
            EvidenceOutcome::Complete,
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            None,
        ),
    );
    assert_eq!(
        session.accept_reply(wrong_reply),
        ReplyDisposition::IgnoredWrongType
    );
    assert_eq!(
        session.accept_reply(reply_key2.clone()),
        ReplyDisposition::Accepted
    );
    assert_eq!(
        session.accept_reply(reply_key2),
        ReplyDisposition::IgnoredDuplicate
    );
    assert_eq!(session.stage(), query_flow::State::FillFields);
    assert_eq!(session.reports_emitted(), 0);

    assert_eq!(session.accept_reply(reply_key1), ReplyDisposition::Accepted);
    settle_reconciles(&mut session);
    let terminal = session.terminal().unwrap().clone();
    let report = match terminal {
        QueryTerminal::Partial(report) => report,
        other => panic!("expected partial report, got {other:?}"),
    };
    assert_eq!(session.reports_emitted(), 1);
    assert_eq!(report.status, Completeness::Partial);
    assert!(report.requires_retry);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::Timeout),
        "known values are kept while the partial failure remains visible"
    );
    let values = key_value_map(&report);
    assert_eq!(
        values.get(&(
            OBLIGATION_A1.to_string(),
            "borrowing.deposit_usd".to_string()
        )),
        Some(&"10".to_string())
    );
    assert_eq!(
        values.get(&(
            OBLIGATION_A2.to_string(),
            "borrowing.deposit_usd".to_string()
        )),
        Some(&"500".to_string())
    );
}

#[test]
fn cancellation_seals_no_report_and_ignores_late_results() {
    let mut session = start_bound(
        Network::MainnetBeta,
        WALLET_A,
        "req-cancel",
        start_plan(Vec::new()),
    );
    settle_reconciles(&mut session);
    assert_eq!(session.reports_emitted(), 0);
    assert!(session.cancel());
    assert!(!session.cancel());
    assert_eq!(session.terminal(), Some(&QueryTerminal::Cancelled));
    assert!(session.report().is_none());
    assert_eq!(session.reports_emitted(), 0);

    let late = QueryReply::sections(empty_complete_evidence(session.target()));
    assert_eq!(
        session.accept_reply(late),
        ReplyDisposition::IgnoredTerminal
    );
    assert_eq!(session.reports_emitted(), 0);
    assert!(session.report().is_none());
}

#[test]
fn concurrent_binding_change_never_attributed_to_new_wallet() {
    let mut session = start_bound(
        Network::Devnet,
        WALLET_A,
        "req-concurrent",
        start_plan(Vec::new()),
    );
    settle_reconciles(&mut session);

    // Simulate a concurrent rebind of the shared setting to wallet B while
    // the query is in flight. The session holds only its frozen target.
    let mut current_setting = Binding::bound(Revision(2), wallet(WALLET_B));
    assert_eq!(current_setting.wallet().map(|w| w.as_str()), Some(WALLET_B));

    let key_a = obligation_key(
        Network::Devnet,
        WALLET_A,
        EquityKind::Lending,
        MARKET_1,
        OBLIGATION_A1,
    );
    let key_b = obligation_key(
        Network::Devnet,
        WALLET_B,
        EquityKind::Lending,
        MARKET_1,
        OBLIGATION_A2,
    );
    let portfolio = evidence(
        session.target(),
        EvidenceOutcome::Complete,
        vec![
            decimal_observation(key_a.clone(), "borrowing.deposit_quantity", "10", 2000),
            decimal_observation(key_b.clone(), "borrowing.deposit_quantity", "99", 2000),
        ],
        complete_sections(2000),
        vec![
            account_evidence(WALLET_A, OBLIGATION_A1, MARKET_1, 2000),
            account_evidence(WALLET_B, OBLIGATION_A2, MARKET_1, 2000),
        ],
        vec![],
        vec![],
        None,
    );
    let klend = evidence(
        session.target(),
        EvidenceOutcome::Complete,
        vec![],
        vec![],
        vec![
            account_evidence(WALLET_A, OBLIGATION_A1, MARKET_1, 2000),
            account_evidence(WALLET_B, OBLIGATION_A2, MARKET_1, 2000),
        ],
        vec![],
        vec![],
        None,
    );
    session.accept_reply(QueryReply::sections(portfolio));
    session.accept_reply(accounts_reply(klend));
    settle_reconciles(&mut session);
    let report = session.terminal().unwrap().report().unwrap().clone();
    assert_eq!(report.target.as_ref().unwrap().wallet.as_str(), WALLET_A);
    assert_eq!(report.binding.wallet().unwrap().as_str(), WALLET_A);
    assert_eq!(report.binding.revision, Revision(1));
    assert_eq!(report.positions.len(), 1);
    assert_eq!(report.positions[0].key.wallet.as_str(), WALLET_A);
    assert_eq!(
        key_value_map(&report).get(&(
            OBLIGATION_A1.to_string(),
            "borrowing.deposit_quantity".to_string()
        )),
        Some(&"10".to_string())
    );
    current_setting = Binding::bound(Revision(1), wallet(WALLET_A));
    assert_eq!(current_setting.revision, Revision(1));

    // Even if a caller passes the new binding at seal time, the frozen target
    // identity owns the report; A's facts are never labeled B.
    let temp = target(Network::Devnet, WALLET_A, "req-seal-binding");
    let ds = dataset(
        Network::Devnet,
        WALLET_A,
        vec![decimal_observation(
            key_a,
            "borrowing.deposit_quantity",
            "10",
            2000,
        )],
        complete_sections(2000),
        vec![],
        vec![],
    );
    let report = seal_dataset(&Binding::bound(Revision(2), wallet(WALLET_B)), &ds);
    assert_eq!(report.target.as_ref().unwrap().wallet.as_str(), WALLET_A);
    assert_eq!(report.binding.wallet().unwrap().as_str(), WALLET_A);
    assert_eq!(report.binding.revision, Revision(1));
    assert_eq!(report.positions.len(), 1);
    assert_eq!(report.positions[0].key.wallet.as_str(), WALLET_A);
    let _ = temp;
}

// ---------------------------------------------------------------------------
// Bounded exhaustive scripted-machine walk
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BoundaryFailure {
    None,
    Unbound,
    ReadFailed,
    ReadRefused,
    ReadUnavailable,
    Cancelled,
    CancelledDuringFillFields,
    PortfolioTimeout,
    PortfolioRejected,
    KlendTimeout,
    PaginationInterrupt,
    MetricsTimeout,
    MetricsUndecidable,
    UnsupportedOutcome,
}

const FAILURES: [BoundaryFailure; 14] = [
    BoundaryFailure::None,
    BoundaryFailure::Unbound,
    BoundaryFailure::ReadFailed,
    BoundaryFailure::ReadRefused,
    BoundaryFailure::ReadUnavailable,
    BoundaryFailure::Cancelled,
    BoundaryFailure::CancelledDuringFillFields,
    BoundaryFailure::PortfolioTimeout,
    BoundaryFailure::PortfolioRejected,
    BoundaryFailure::KlendTimeout,
    BoundaryFailure::PaginationInterrupt,
    BoundaryFailure::MetricsTimeout,
    BoundaryFailure::MetricsUndecidable,
    BoundaryFailure::UnsupportedOutcome,
];

const NETWORKS: [Network; 2] = [Network::MainnetBeta, Network::Devnet];
const WALLETS: [&str; 2] = [WALLET_A, WALLET_B];
// (pages, accounts), covering 0-2 pages and 0-2 accounts.
const PAGE_ACCOUNT_CELLS: [(usize, usize); 4] = [(0, 0), (1, 1), (1, 2), (2, 2)];

#[derive(Debug)]
struct WalkCase {
    network: Network,
    wallet_index: usize,
    concurrent_change: bool,
    pages: usize,
    accounts: usize,
    reverse_order: bool,
    duplicate_reply: bool,
    failure: BoundaryFailure,
}

struct WalkTally {
    terminal_states: BTreeSet<String>,
    reached_edges: BTreeSet<(String, String, String)>,
    reached_states: BTreeSet<String>,
    cases: usize,
}

fn walk_evidence_for_account(
    target: &QueryTarget,
    account_index: usize,
    exact: bool,
) -> (PositionKey, Observation, AccountEvidence) {
    let obligation = if account_index == 0 {
        OBLIGATION_A1
    } else {
        OBLIGATION_A2
    };
    let market = if account_index == 0 {
        MARKET_1
    } else {
        MARKET_2
    };
    let key = obligation_key(
        target.scope.network,
        target.wallet.as_str(),
        EquityKind::Lending,
        market,
        obligation,
    );
    let value = if exact { "10" } else { "0" };
    let observation = decimal_observation(key.clone(), "borrowing.deposit_quantity", value, 2000);
    let account = account_evidence(
        target.wallet.as_str(),
        obligation,
        market,
        2000 + account_index as u64,
    );
    (key, observation, account)
}

fn run_walk_case(case: &WalkCase) -> (Option<QuerySession>, String, Option<Report>) {
    let queried = WALLETS[case.wallet_index];
    let other = WALLETS[1 - case.wallet_index];
    let binding_result = match case.failure {
        BoundaryFailure::Unbound => ProcessResult::Completed(Binding::unbound(Revision(1))),
        BoundaryFailure::ReadFailed => ProcessResult::Failed(SafeError::new(
            SafeErrorCode::SettingUnreadable,
            "settings unreadable",
        )),
        BoundaryFailure::ReadRefused => ProcessResult::Refused(SafeError::new(
            SafeErrorCode::SettingCorrupt,
            "settings refused",
        )),
        BoundaryFailure::ReadUnavailable => ProcessResult::Unavailable(SafeError::new(
            SafeErrorCode::SettingUnreadable,
            "settings unavailable",
        )),
        _ => ProcessResult::Completed(Binding::bound(Revision(1), wallet(queried))),
    };
    let required = if case.accounts > 0 {
        vec![FieldId::new("borrowing.deposit_usd")]
    } else {
        Vec::new()
    };
    let start = freeze_query_start(
        Scope::new(format!("scope-{}", case.network.as_str()), case.network),
        RequestId("req-walk".to_string()),
        PageVersion::new(PAGE_VERSION),
        ts(0),
        binding_result,
    );
    let plan = start_plan(required);
    let mut session = match start_query(start, plan) {
        StartOutcome::Unbound(error) => {
            assert_eq!(error.code, SafeErrorCode::Unbound);
            return (None, "Unbound".to_string(), None);
        }
        StartOutcome::SettingError(error) => {
            let expected = match case.failure {
                BoundaryFailure::ReadRefused => SafeErrorCode::SettingCorrupt,
                _ => SafeErrorCode::SettingUnreadable,
            };
            assert_eq!(error.code, expected);
            return (None, "SettingError".to_string(), None);
        }
        StartOutcome::Failed(error) => panic!("unexpected freeze contract violation: {error:?}"),
        StartOutcome::Started(session) => *session,
    };

    let initial_dispatches = settle_reconciles(&mut session);
    assert_eq!(initial_dispatches.len(), 2);
    assert!(
        initial_dispatches
            .iter()
            .all(|dispatch| dispatch.target() == session.target())
    );

    if case.failure == BoundaryFailure::Cancelled {
        assert!(session.cancel());
        assert_eq!(session.reports_emitted(), 0);
        let late = QueryReply::sections(empty_complete_evidence(session.target()));
        assert_eq!(
            session.accept_reply(late),
            ReplyDisposition::IgnoredTerminal
        );
        return (Some(session.clone()), "Cancelled".to_string(), None);
    }

    // Simulated concurrent setting change: the frozen target stays on the
    // queried wallet regardless of the current local setting.
    let mut current_binding = Binding::bound(Revision(1), wallet(queried));
    if case.concurrent_change {
        current_binding = Binding::bound(Revision(2), wallet(other));
    }

    let include_account = |index: usize| -> bool {
        if case.pages == 0 {
            return false;
        }
        if case.pages == 1 {
            return index < case.accounts;
        }
        // Two pages: the first account is on page 1, the second on page 2.
        if index == 0 {
            return case.accounts >= 1;
        }
        case.accounts >= 2 && case.failure != BoundaryFailure::PaginationInterrupt
    };

    let mut keys_and_observations = Vec::new();
    let mut accounts = Vec::new();
    for index in 0..case.accounts {
        if include_account(index) {
            let (key, observation, account) =
                walk_evidence_for_account(session.target(), index, true);
            keys_and_observations.push((key, observation));
            accounts.push(account);
        }
    }

    let portfolio = match case.failure {
        BoundaryFailure::PortfolioTimeout => evidence(
            session.target(),
            EvidenceOutcome::TimedOut,
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            None,
        ),
        BoundaryFailure::PortfolioRejected => evidence(
            session.target(),
            EvidenceOutcome::Rejected,
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            None,
        ),
        BoundaryFailure::UnsupportedOutcome => evidence(
            session.target(),
            EvidenceOutcome::Unsupported,
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            None,
        ),
        BoundaryFailure::PaginationInterrupt if case.pages == 2 => evidence(
            session.target(),
            EvidenceOutcome::Partial(StopReason::PaginationInterrupted),
            keys_and_observations
                .iter()
                .map(|(_, observation)| observation.clone())
                .collect(),
            complete_sections(2000),
            accounts.clone(),
            vec![],
            vec![UnexaminedScope {
                description: "page 2 of lending".to_string(),
                section: Some(PortfolioSection::Lending),
            }],
            Some(SlotRange::new(Some(Slot(2000)), Some(Slot(2007)))),
        ),
        _ => evidence(
            session.target(),
            EvidenceOutcome::Complete,
            keys_and_observations
                .iter()
                .map(|(_, observation)| observation.clone())
                .collect(),
            complete_sections(2000),
            accounts.clone(),
            vec![],
            vec![],
            Some(SlotRange::new(Some(Slot(2000)), Some(Slot(2007)))),
        ),
    };
    let klend = match case.failure {
        BoundaryFailure::KlendTimeout => evidence(
            session.target(),
            EvidenceOutcome::TimedOut,
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            None,
        ),
        _ => evidence(
            session.target(),
            EvidenceOutcome::Complete,
            vec![],
            vec![],
            accounts,
            vec![],
            vec![],
            None,
        ),
    };

    let replies = if case.reverse_order {
        vec![
            accounts_reply(klend.clone()),
            QueryReply::sections(portfolio.clone()),
        ]
    } else {
        vec![
            QueryReply::sections(portfolio.clone()),
            accounts_reply(klend.clone()),
        ]
    };

    for (index, reply) in replies.iter().enumerate() {
        assert_eq!(
            session.accept_reply(reply.clone()),
            ReplyDisposition::Accepted
        );
        if case.duplicate_reply && index == 0 {
            assert_eq!(
                session.accept_reply(reply.clone()),
                ReplyDisposition::IgnoredDuplicate
            );
        }
    }

    let metric_dispatches = settle_reconciles(&mut session);
    if case.failure == BoundaryFailure::CancelledDuringFillFields
        && session.stage() == query_flow::State::FillFields
    {
        assert!(!metric_dispatches.is_empty());
        assert!(session.cancel());
        assert_eq!(session.terminal(), Some(&QueryTerminal::Cancelled));
        assert_eq!(session.reports_emitted(), 0);
        assert!(session.report().is_none());
        let late = QueryReply::sections(empty_complete_evidence(session.target()));
        assert_eq!(
            session.accept_reply(late),
            ReplyDisposition::IgnoredTerminal
        );
        return (Some(session.clone()), "Cancelled".to_string(), None);
    }
    if !metric_dispatches.is_empty() {
        assert_eq!(session.stage(), query_flow::State::FillFields);
        let mut ordered = metric_dispatches;
        if case.reverse_order {
            ordered.reverse();
        }
        for (index, dispatch) in ordered.iter().enumerate() {
            let QueryDispatch::Fields(requirement) = dispatch else {
                panic!("expected field supplement dispatch");
            };
            let key = &requirement.key;
            let metrics_evidence = match case.failure {
                BoundaryFailure::MetricsTimeout => evidence(
                    session.target(),
                    EvidenceOutcome::TimedOut,
                    vec![],
                    vec![],
                    vec![],
                    vec![],
                    vec![],
                    None,
                ),
                BoundaryFailure::MetricsUndecidable => evidence(
                    session.target(),
                    EvidenceOutcome::Complete,
                    vec![observation(
                        key.clone(),
                        "borrowing.deposit_usd",
                        ObservationValue::Missing(MissingReason::PendingVerification),
                        Unit::Usd,
                        2000,
                    )],
                    vec![],
                    vec![],
                    vec![],
                    vec![],
                    None,
                ),
                _ => evidence(
                    session.target(),
                    EvidenceOutcome::Complete,
                    vec![decimal_observation(
                        key.clone(),
                        "borrowing.deposit_usd",
                        "100",
                        2000,
                    )],
                    vec![],
                    vec![],
                    vec![],
                    vec![],
                    None,
                ),
            };
            let reply = fields_reply(key.clone(), metrics_evidence);
            assert_eq!(
                session.accept_reply(reply.clone()),
                ReplyDisposition::Accepted
            );
            settle_reconciles(&mut session);
            if case.duplicate_reply && index == 0 {
                let expected = if session.terminal().is_some() {
                    ReplyDisposition::IgnoredTerminal
                } else {
                    ReplyDisposition::IgnoredDuplicate
                };
                assert_eq!(session.accept_reply(reply), expected);
            }
        }
    }

    settle_reconciles(&mut session);
    let terminal = session
        .terminal()
        .unwrap_or_else(|| panic!("case {case:?} did not reach a terminal state"))
        .clone();
    let terminal_name = terminal.state_name().to_string();
    let report = terminal.report().cloned();

    if let Some(report) = &report {
        assert_eq!(session.reports_emitted(), 1, "case {case:?}");
        assert_eq!(
            report.target.as_ref().unwrap().wallet.as_str(),
            queried,
            "case {case:?}"
        );
        assert_eq!(
            report.target.as_ref().unwrap().scope.network,
            case.network,
            "case {case:?}"
        );
        assert_eq!(
            report.binding.wallet().unwrap().as_str(),
            queried,
            "case {case:?}"
        );
        for record in &report.positions {
            assert_eq!(record.key.wallet.as_str(), queried, "case {case:?}");
            assert_eq!(record.key.network, case.network, "case {case:?}");
        }
        assert_eq!(
            report.proven_empty_scope,
            terminal_name == "CompleteReport" && case.accounts == 0,
            "case {case:?}"
        );
        match case.failure {
            BoundaryFailure::None => {
                assert_eq!(report.status, Completeness::Complete, "case {case:?}");
                assert_eq!(report.positions.len(), case.accounts, "case {case:?}");
            }
            BoundaryFailure::PortfolioTimeout
            | BoundaryFailure::PortfolioRejected
            | BoundaryFailure::UnsupportedOutcome => {
                assert_eq!(report.status, Completeness::Error, "case {case:?}");
                assert!(report.positions.is_empty(), "case {case:?}");
            }
            BoundaryFailure::KlendTimeout
            | BoundaryFailure::PaginationInterrupt
            | BoundaryFailure::MetricsTimeout
            | BoundaryFailure::MetricsUndecidable => {
                let failure_injected = match case.failure {
                    BoundaryFailure::PaginationInterrupt => case.pages >= 2,
                    BoundaryFailure::MetricsTimeout | BoundaryFailure::MetricsUndecidable => {
                        case.accounts > 0
                    }
                    _ => true,
                };
                if failure_injected {
                    assert_eq!(report.status, Completeness::Partial, "case {case:?}");
                } else {
                    assert_eq!(report.status, Completeness::Complete, "case {case:?}");
                }
            }
            BoundaryFailure::CancelledDuringFillFields => {
                assert_eq!(report.status, Completeness::Complete, "case {case:?}");
                assert!(report.positions.is_empty(), "case {case:?}");
            }
            _ => {}
        }
        if report.status == Completeness::Complete {
            assert!(report.issues.is_empty(), "case {case:?}");
        } else {
            assert!(!report.issues.is_empty(), "case {case:?}");
        }
    } else {
        assert_eq!(session.reports_emitted(), 0, "case {case:?}");
    }

    // A late terminal reply after sealing/cancelling never changes the report.
    let report_before = session.report().cloned();
    let emitted_before = session.reports_emitted();
    let late = QueryReply::sections(portfolio);
    assert_eq!(
        session.accept_reply(late),
        ReplyDisposition::IgnoredTerminal,
        "case {case:?}"
    );
    assert_eq!(session.reports_emitted(), emitted_before, "case {case:?}");
    assert_eq!(session.report().cloned(), report_before, "case {case:?}");

    assert_eq!(
        current_binding.revision,
        if case.concurrent_change {
            Revision(2)
        } else {
            Revision(1)
        }
    );
    (Some(session.clone()), terminal_name, report)
}

#[test]
fn bounded_exhaustive_scripted_walk_records_terminals_and_uncovered_cells() {
    let mut tally = WalkTally {
        terminal_states: BTreeSet::new(),
        reached_edges: BTreeSet::new(),
        reached_states: BTreeSet::new(),
        cases: 0,
    };

    for network in NETWORKS {
        for wallet_index in 0..WALLETS.len() {
            for concurrent_change in [false, true] {
                for (pages, accounts) in PAGE_ACCOUNT_CELLS {
                    for reverse_order in [false, true] {
                        for duplicate_reply in [false, true] {
                            for failure in FAILURES {
                                let case = WalkCase {
                                    network,
                                    wallet_index,
                                    concurrent_change,
                                    pages,
                                    accounts,
                                    reverse_order,
                                    duplicate_reply,
                                    failure,
                                };
                                let (session, terminal_name, _report) = run_walk_case(&case);
                                tally.cases += 1;
                                tally.terminal_states.insert(terminal_name.clone());
                                if let Some(session) = session {
                                    for edge in session.trace() {
                                        tally.reached_edges.insert((
                                            edge.from.name().to_string(),
                                            edge.event.name().to_string(),
                                            edge.to.name().to_string(),
                                        ));
                                        tally.reached_states.insert(edge.from.name().to_string());
                                        tally.reached_states.insert(edge.to.name().to_string());
                                    }
                                } else {
                                    match terminal_name.as_str() {
                                        "Unbound" => {
                                            tally.reached_edges.insert((
                                                "AcquireTarget".to_string(),
                                                "UnboundFound".to_string(),
                                                "Unbound".to_string(),
                                            ));
                                            tally
                                                .reached_states
                                                .insert("AcquireTarget".to_string());
                                            tally.reached_states.insert("Unbound".to_string());
                                        }
                                        "SettingError" => {
                                            tally.reached_edges.insert((
                                                "AcquireTarget".to_string(),
                                                "ReadFailed".to_string(),
                                                "SettingError".to_string(),
                                            ));
                                            tally
                                                .reached_states
                                                .insert("AcquireTarget".to_string());
                                            tally.reached_states.insert("SettingError".to_string());
                                        }
                                        other => panic!("unexpected start terminal {other}"),
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    assert_eq!(
        tally.cases,
        NETWORKS.len() * WALLETS.len() * 2 * PAGE_ACCOUNT_CELLS.len() * 2 * 2 * FAILURES.len()
    );
    let expected_terminals: BTreeSet<String> = [
        "Unbound",
        "SettingError",
        "Cancelled",
        "ErrorReport",
        "PartialReport",
        "CompleteReport",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(tally.terminal_states, expected_terminals);

    let expected_states: BTreeSet<String> = query_flow::State::ALL
        .iter()
        .map(|state| state.name().to_string())
        .collect();
    assert_eq!(tally.reached_states, expected_states);

    let declared_edges: BTreeSet<(String, String, String)> = query_flow::SPEC
        .transitions
        .iter()
        .filter(|transition| transition.target != uniclaviger_kernel::REJECT_TARGET)
        .map(|transition| {
            (
                transition.from.to_string(),
                transition.event.to_string(),
                transition.target.to_string(),
            )
        })
        .collect();
    let uncovered: Vec<(String, String, String)> = declared_edges
        .difference(&tally.reached_edges)
        .cloned()
        .collect();
    println!(
        "bounded walk: {} cases, terminals {:?}, reached edges {}/{}",
        tally.cases,
        tally.terminal_states,
        tally.reached_edges.len(),
        declared_edges.len()
    );
    println!("uncovered declared transition cells: {uncovered:?}");
    // The only declared cell not traversed by the scripted session walker is
    // a sealing call that discovers no usable facts after reaching Seal; the
    // same terminal ErrorReport is reached through Collect::NoUsableFacts and
    // pure seal_dataset still returns an error report for such a dataset.
    assert_eq!(
        uncovered,
        vec![(
            "Seal".to_string(),
            "SealedError".to_string(),
            "ErrorReport".to_string()
        )]
    );
    assert!(
        query_flow::State::ALL
            .iter()
            .filter(|state| query_flow::SPEC.terminal.contains(&state.name()))
            .all(|state| tally.reached_states.contains(state.name()))
    );
}

// ---------------------------------------------------------------------------
// Mutation checks: dropping data, wrong amounts, clearing gaps and missing
// fields must change the expected outcome / fail the fixed expectation.
// ---------------------------------------------------------------------------

#[test]
fn mutation_checks_fail_fixed_expectations() {
    let binding = Binding::bound(Revision(1), wallet(WALLET_A));
    let key_a1 = obligation_key(
        Network::MainnetBeta,
        WALLET_A,
        EquityKind::Lending,
        MARKET_1,
        OBLIGATION_A1,
    );
    let key_a2 = obligation_key(
        Network::MainnetBeta,
        WALLET_A,
        EquityKind::Lending,
        MARKET_1,
        OBLIGATION_A2,
    );
    let key_a3 = obligation_key(
        Network::MainnetBeta,
        WALLET_A,
        EquityKind::Lending,
        MARKET_2,
        OBLIGATION_A3,
    );

    let base = dataset(
        Network::MainnetBeta,
        WALLET_A,
        vec![
            decimal_observation(key_a1.clone(), "borrowing.deposit_quantity", "10", 2000),
            decimal_observation(key_a2.clone(), "borrowing.deposit_quantity", "500", 2000),
            observation(
                key_a3.clone(),
                "borrowing.borrow_quantity",
                ObservationValue::Decimal(ExactDecimal::parse("2.25").unwrap()),
                Unit::TokenAmount(6),
                2001,
            ),
            decimal_observation(key_a1.clone(), "borrowing.net_value", "0.000000001", 2000),
        ],
        complete_sections(2000),
        vec![
            account_evidence(WALLET_A, OBLIGATION_A1, MARKET_1, 2000),
            account_evidence(WALLET_A, OBLIGATION_A2, MARKET_1, 2000),
            account_evidence(WALLET_A, OBLIGATION_A3, MARKET_2, 2001),
        ],
        vec![],
    );
    let expected = [
        (OBLIGATION_A1, "borrowing.deposit_quantity", "10"),
        (OBLIGATION_A2, "borrowing.deposit_quantity", "500"),
        (OBLIGATION_A3, "borrowing.borrow_quantity", "2.25"),
        (OBLIGATION_A1, "borrowing.net_value", "0.000000001"),
    ];
    let baseline = seal_dataset(&binding, &base);
    assert_eq!(check_complete_positions(&baseline, &expected), Ok(()));

    // 1. Dropping the last page (A3) must fail the fixed expected set.
    let mut dropped_last_page = base.clone();
    dropped_last_page
        .observations
        .retain(|observation| observation.key != key_a3);
    let dropped_report = seal_dataset(&binding, &dropped_last_page);
    assert_eq!(dropped_report.status, Completeness::Complete);
    assert!(check_complete_positions(&dropped_report, &expected).is_err());
    assert!(!key_value_map(&dropped_report).contains_key(&(
        OBLIGATION_A3.to_string(),
        "borrowing.borrow_quantity".to_string()
    )));

    // 2. Reversing the accrued borrow factor (2.25 back to 2) must fail.
    let mut reversed_factor = base.clone();
    for observation in &mut reversed_factor.observations {
        if observation.key == key_a3 && observation.field.0 == "borrowing.borrow_quantity" {
            observation.value = ObservationValue::Decimal(ExactDecimal::parse("2").unwrap());
        }
    }
    let reversed_report = seal_dataset(&binding, &reversed_factor);
    assert!(check_complete_positions(&reversed_report, &expected).is_err());

    // Tiny non-zero becoming zero is also caught by the fixed expectation.
    let mut zeroed_tiny = base.clone();
    for observation in &mut zeroed_tiny.observations {
        if observation.field.0 == "borrowing.net_value" {
            observation.value = ObservationValue::Decimal(ExactDecimal::parse("0").unwrap());
        }
    }
    let zeroed_report = seal_dataset(&binding, &zeroed_tiny);
    assert!(check_complete_positions(&zeroed_report, &expected).is_err());

    // 3. Clearing gaps from evidence must not turn an unproven scope into
    // complete: the seal re-derives the gap from stream-held evidence.
    let mut cleared_gaps = fault_dataset("stream_held").unwrap();
    cleared_gaps.issues.clear();
    let cleared_report = seal_dataset(&binding, &cleared_gaps);
    assert_eq!(cleared_report.status, Completeness::Partial);
    assert_eq!(
        report_issue_codes(&cleared_report),
        BTreeSet::from(["stream_held".to_string()])
    );

    let mut cleared_timeout = fault_dataset("full_timeout").unwrap();
    cleared_timeout.issues.clear();
    let cleared_timeout_report = seal_dataset(&binding, &cleared_timeout);
    assert_eq!(cleared_timeout_report.status, Completeness::Error);
    assert!(
        report_issue_codes(&cleared_timeout_report).contains("missing_section"),
        "removing the transport gap still leaves missing sections unproven"
    );

    // 4. Missing one page/field: the metrics source reports Complete but omits
    // the required field, so sealing must emit a gap and not complete.
    let mut session = start_bound(
        Network::MainnetBeta,
        WALLET_A,
        "req-mutation-field",
        start_plan(vec![FieldId::new("borrowing.deposit_usd")]),
    );
    settle_reconciles(&mut session);
    let portfolio = evidence(
        session.target(),
        EvidenceOutcome::Complete,
        vec![decimal_observation(
            key_a1.clone(),
            "borrowing.deposit_quantity",
            "10",
            2000,
        )],
        complete_sections(2000),
        vec![account_evidence(WALLET_A, OBLIGATION_A1, MARKET_1, 2000)],
        vec![],
        vec![],
        None,
    );
    let klend = evidence(
        session.target(),
        EvidenceOutcome::Complete,
        vec![],
        vec![],
        vec![account_evidence(WALLET_A, OBLIGATION_A1, MARKET_1, 2000)],
        vec![],
        vec![],
        None,
    );
    session.accept_reply(QueryReply::sections(portfolio));
    session.accept_reply(accounts_reply(klend));
    let dispatches = settle_reconciles(&mut session);
    assert_eq!(dispatches.len(), 1);
    let QueryDispatch::Fields(requirement) = &dispatches[0] else {
        panic!("expected field supplement dispatch");
    };
    let key = &requirement.key;
    // Mutant: metrics says Complete but supplies no required field observation.
    let missing_field_metrics = evidence(
        session.target(),
        EvidenceOutcome::Complete,
        vec![],
        vec![],
        vec![],
        vec![],
        vec![],
        None,
    );
    session.accept_reply(fields_reply(key.clone(), missing_field_metrics));
    settle_reconciles(&mut session);
    let report = session.terminal().unwrap().report().unwrap();
    assert_eq!(report.status, Completeness::Partial);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::UnmappedField),
        "missing required field must be reported as a gap"
    );
    assert!(!report.proven_empty_scope);

    // Control: supplying the field makes the same script complete.
    let mut control = start_bound(
        Network::MainnetBeta,
        WALLET_A,
        "req-control-field",
        start_plan(vec![FieldId::new("borrowing.deposit_usd")]),
    );
    settle_reconciles(&mut control);
    let portfolio = evidence(
        control.target(),
        EvidenceOutcome::Complete,
        vec![decimal_observation(
            key_a1.clone(),
            "borrowing.deposit_quantity",
            "10",
            2000,
        )],
        complete_sections(2000),
        vec![account_evidence(WALLET_A, OBLIGATION_A1, MARKET_1, 2000)],
        vec![],
        vec![],
        None,
    );
    let klend = evidence(
        control.target(),
        EvidenceOutcome::Complete,
        vec![],
        vec![],
        vec![account_evidence(WALLET_A, OBLIGATION_A1, MARKET_1, 2000)],
        vec![],
        vec![],
        None,
    );
    control.accept_reply(QueryReply::sections(portfolio));
    control.accept_reply(accounts_reply(klend));
    let dispatches = settle_reconciles(&mut control);
    let QueryDispatch::Fields(requirement) = &dispatches[0] else {
        panic!("expected field supplement dispatch");
    };
    let key = &requirement.key;
    control.accept_reply(fields_reply(
        key.clone(),
        evidence(
            control.target(),
            EvidenceOutcome::Complete,
            vec![decimal_observation(
                key.clone(),
                "borrowing.deposit_usd",
                "100",
                2000,
            )],
            vec![],
            vec![],
            vec![],
            vec![],
            None,
        ),
    ));
    settle_reconciles(&mut control);
    assert_eq!(
        control.terminal().unwrap().report().unwrap().status,
        Completeness::Complete
    );
}

#[test]
fn query_terminal_cancelled_has_no_report() {
    assert_eq!(QueryTerminal::Cancelled.report(), None);
    assert_eq!(QueryTerminal::Cancelled.state_name(), "Cancelled");
}

#[test]
fn seal_merges_cross_kind_obligation_records_dedups_equal_values_and_preserves_conflicts() {
    let lending_key = obligation_key(
        Network::MainnetBeta,
        WALLET_A,
        EquityKind::Lending,
        MARKET_1,
        OBLIGATION_A1,
    );
    let multiply_key = obligation_key(
        Network::MainnetBeta,
        WALLET_A,
        EquityKind::Multiply,
        MARKET_1,
        OBLIGATION_A1,
    );
    let line = AssetLine {
        direction: Direction::Deposit,
        reserve: Some(AccountId::new(RESERVE_SOL)),
        mint: MintId(MINT_SOL.to_string()),
    };

    let mut klend = observation(
        lending_key.clone(),
        "borrowing.deposit_quantity",
        ObservationValue::Decimal(ExactDecimal::parse("10").unwrap()),
        Unit::TokenAmount(9),
        2000,
    );
    klend.line = Some(line.clone());
    klend.source = SourceRef {
        origin: SourceOrigin::KlendProgram,
        locator: "klend:scan:account-1".to_string(),
    };
    let mut portfolio = observation(
        multiply_key.clone(),
        "borrowing.deposit_quantity",
        ObservationValue::Decimal(ExactDecimal::parse("10").unwrap()),
        Unit::TokenAmount(9),
        2000,
    );
    portfolio.line = Some(line.clone());
    portfolio.source = SourceRef {
        origin: SourceOrigin::PortfolioApi,
        locator: "portfolio:multiply:row0".to_string(),
    };

    let mut ds = dataset(
        Network::MainnetBeta,
        WALLET_A,
        vec![
            klend.clone(),
            portfolio.clone(),
            observation(
                multiply_key.clone(),
                "multiply.net_value",
                ObservationValue::Decimal(ExactDecimal::parse("500").unwrap()),
                Unit::Usd,
                2000,
            ),
            observation(
                multiply_key.clone(),
                "multiply.ltv",
                ObservationValue::Decimal(ExactDecimal::parse("0.5").unwrap()),
                Unit::Ratio,
                2000,
            ),
            observation(
                multiply_key.clone(),
                "multiply.net_apy",
                ObservationValue::Decimal(ExactDecimal::parse("0.1").unwrap()),
                Unit::Ratio,
                2000,
            ),
        ],
        complete_sections(2000),
        Vec::new(),
        Vec::new(),
    );
    // The multiply net_value/ltv/apy helpers attach a deposit line; strip it so
    // they represent obligation-level fields like the real Portfolio wire.
    for observation in ds.observations.iter_mut().skip(2) {
        observation.line = None;
    }
    let binding = Binding::bound(Revision(1), wallet(WALLET_A));
    let report = seal_dataset(&binding, &ds);
    assert_eq!(report.status, Completeness::Complete);
    assert!(report.issues.is_empty());
    assert_eq!(
        report.positions.len(),
        1,
        "one obligation is not duplicated"
    );
    let record = &report.positions[0];
    assert_eq!(record.key.kind, EquityKind::Multiply);
    assert_eq!(record.group, PageGroup::Multiply);
    let quantities: Vec<&Observation> = record
        .observations
        .iter()
        .filter(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
        .collect();
    assert_eq!(quantities.len(), 1);
    assert_eq!(
        quantities[0].corroborating_sources.len(),
        1,
        "both KLend and Portfolio sources are retained with primary excluded"
    );
    assert!(
        !quantities[0]
            .corroborating_sources
            .contains(&quantities[0].source)
    );
    assert!(
        record
            .observations
            .iter()
            .any(|observation| observation.field.as_str() == "multiply.net_value")
    );
    assert_eq!(report.groups.len(), 1);
    assert_eq!(report.groups[0].group, PageGroup::Multiply);
    assert_eq!(report.groups[0].position_count, Some(1));

    // A disagreeing value keeps both observations and emits a conflict issue.
    let mut conflicted = ds.clone();
    let mut different = portfolio;
    different.value = ObservationValue::Decimal(ExactDecimal::parse("11").unwrap());
    different.source = SourceRef {
        origin: SourceOrigin::MetricsApi,
        locator: "metrics:valuation".to_string(),
    };
    conflicted.observations.push(different);
    let report = seal_dataset(&binding, &conflicted);
    assert_eq!(report.status, Completeness::Partial);
    assert_eq!(report.positions.len(), 1);
    let record = &report.positions[0];
    let quantity_values: BTreeSet<String> = record
        .observations
        .iter()
        .filter(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
        .filter_map(|observation| match &observation.value {
            ObservationValue::Decimal(value) => Some(value.as_str().to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(
        quantity_values,
        BTreeSet::from(["10".to_string(), "11".to_string()]),
        "never last-wins; both values preserved"
    );
    assert_eq!(report.coverage.conflicts.len(), 1);
    assert!(report.issues.iter().any(|issue| {
        issue.code == IssueCode::ConflictingObservation
            && issue.affected.contains(&AffectedItem::Field(FieldId::new(
                "borrowing.deposit_quantity",
            )))
    }));
    assert_eq!(report.groups[0].position_count, Some(1));
}

#[test]
fn seal_pending_field_disagreement_and_different_mints_are_not_false_conflicts() {
    let earn_key = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet(WALLET_A),
        kind: EquityKind::Earn,
        subject: PositionSubject::Vault(VaultLocator {
            vault: AccountId::new("vault-1"),
            product_label: None,
        }),
    };
    let share_line = AssetLine {
        direction: Direction::Share,
        reserve: None,
        mint: MintId(MINT_SOL.to_string()),
    };
    let mut first = observation(
        earn_key.clone(),
        "earn.total_earned",
        ObservationValue::Text("1".to_string()),
        Unit::Text,
        2000,
    );
    first.line = Some(share_line.clone());
    let mut second = observation(
        earn_key.clone(),
        "earn.total_earned",
        ObservationValue::Text("2".to_string()),
        Unit::Text,
        2000,
    );
    second.line = Some(share_line);
    second.source = SourceRef {
        origin: SourceOrigin::MetricsApi,
        locator: "metrics:earn-total-earned".to_string(),
    };

    let obligation = obligation_key(
        Network::MainnetBeta,
        WALLET_A,
        EquityKind::Lending,
        MARKET_1,
        OBLIGATION_A2,
    );
    let mut mint_a = observation(
        obligation.clone(),
        "borrowing.deposit_quantity",
        ObservationValue::Decimal(ExactDecimal::parse("5").unwrap()),
        Unit::TokenAmount(6),
        2000,
    );
    mint_a.line = Some(AssetLine {
        direction: Direction::Deposit,
        reserve: Some(AccountId::new(RESERVE_SOL)),
        mint: MintId(MINT_SOL.to_string()),
    });
    let mut mint_b = observation(
        obligation.clone(),
        "borrowing.deposit_quantity",
        ObservationValue::Decimal(ExactDecimal::parse("5").unwrap()),
        Unit::TokenAmount(6),
        2000,
    );
    mint_b.line = Some(AssetLine {
        direction: Direction::Deposit,
        reserve: Some(AccountId::new(RESERVE_SOL)),
        mint: MintId("EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v".to_string()),
    });

    let ds = dataset(
        Network::MainnetBeta,
        WALLET_A,
        vec![first, second, mint_a, mint_b],
        complete_sections(2000),
        Vec::new(),
        Vec::new(),
    );
    let report = seal_dataset(&Binding::bound(Revision(1), wallet(WALLET_A)), &ds);
    assert!(
        report.coverage.conflicts.is_empty(),
        "pending/different-line facts are not conflicts"
    );
    assert!(
        !report
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::ConflictingObservation)
    );
    assert!(report.issues.iter().any(|issue| {
        issue.code == IssueCode::PendingVerification
            && issue
                .affected
                .contains(&AffectedItem::Field(FieldId::new("earn.total_earned")))
    }));
    let earn = report
        .positions
        .iter()
        .find(|record| record.key == earn_key)
        .unwrap();
    assert_eq!(earn.observations.len(), 2);
    let obligation_record = report
        .positions
        .iter()
        .find(|record| record.key == obligation)
        .unwrap();
    assert_eq!(obligation_record.observations.len(), 2);
}
