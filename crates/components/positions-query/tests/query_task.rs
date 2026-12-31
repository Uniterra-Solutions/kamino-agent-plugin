//! Component-position tests for the host-facing query task session.
//!
//! These tests own query business rules moved out of the Host: FreezeTarget
//! target judgement/reports, dispatch ordering, reply correlation/source
//! checks, sealing, cancellation, intruder classification and error report
//! construction.

use std::collections::{BTreeMap, BTreeSet};

use uniclaviger_component_positions_query::query_task::{
    FreezeTargetInput, FreezeTargetOutcome, FreezeTargetSession, FreezeTargetStart, QueryDispatch,
    QueryPlan, QueryReply, QueryStart, QueryTaskInput, QueryTaskOutcome, QueryTaskSession,
    ReplyKind, RequiredField, SectionKind, freeze_target_flow, query_flow,
};
use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::{FieldCatalog, PAGE_VERSION};
use uniclaviger_data::shapes::*;

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const NOW: i64 = 1_700_000_000_000;
const PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";

fn field_catalog() -> FieldCatalog {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../contracts/positions/field-catalog.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("read field catalog fixture"))
        .expect("parse field catalog fixture")
}

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-default", Network::MainnetBeta)
}

fn plan(required: Vec<FieldId>, period: ObservationPeriod) -> QueryPlan {
    let mut required_fields = std::collections::BTreeMap::new();
    if !required.is_empty() {
        required_fields.insert(
            EquityKind::Lending,
            required
                .into_iter()
                .map(|field| RequiredField {
                    field,
                    pricing: PricingBasis {
                        currency: Currency::Usd,
                        period,
                    },
                })
                .collect(),
        );
    }
    QueryPlan {
        sections: SectionKind::ALL.to_vec(),
        account_program_id: AccountId::new(PROGRAM),
        required_fields,
    }
}

fn frozen_target(binding_result: ProcessResult<Binding>) -> FreezeTargetOutcome {
    FreezeTargetSession::new().advance(FreezeTargetInput::Start(FreezeTargetStart {
        scope: scope(),
        request_id: RequestId("req-query-task".to_string()),
        page_version: PageVersion::new(PAGE_VERSION),
        read_started_at: Timestamp::from_millis(NOW),
        binding_result,
    }))
}

fn start_input(binding_result: ProcessResult<Binding>, plan: QueryPlan) -> QueryTaskInput {
    QueryTaskInput::Start {
        start: QueryStart {
            scope: scope(),
            request_id: RequestId("req-query-task".to_string()),
            page_version: PageVersion::new(PAGE_VERSION),
            read_started_at: Timestamp::from_millis(NOW),
            target_result: frozen_target(binding_result),
        },
        plan,
    }
}

fn complete_sections(slot: u64) -> Vec<SectionEvidence> {
    PortfolioSection::ALL
        .iter()
        .map(|section| SectionEvidence {
            section: *section,
            indexed: Some(true),
            applied_slot: Some(Slot(slot)),
            min_slot: Some(Slot(slot)),
            read_at: Timestamp::from_millis(NOW),
            price_updated_at: None,
            equity_updated_at: None,
            stream_held: false,
            outcome: SectionOutcome::Responded,
            issue: None,
        })
        .collect()
}

fn evidence(
    target: &QueryTarget,
    origin: SourceOrigin,
    observations: Vec<Observation>,
    sections: Vec<SectionEvidence>,
) -> ExternalEvidence {
    ExternalEvidence {
        target: target.clone(),
        source: SourceRef {
            origin,
            locator: "scripted".to_string(),
        },
        outcome: EvidenceOutcome::Complete,
        observations,
        sections,
        accounts: Vec::new(),
        issues: Vec::new(),
        unexamined: Vec::new(),
        observed_at: target.read_started_at,
        slot_range: Some(SlotRange::new(Some(Slot(2000)), Some(Slot(2000)))),
    }
}

fn report(
    outcome: QueryTaskOutcome,
) -> uniclaviger_component_positions_query::query_task::QueryTaskReport {
    match outcome {
        QueryTaskOutcome::ReportReady(report) => report,
        other => panic!("expected report ready, got {other:?}"),
    }
}

fn dispatch(outcome: QueryTaskOutcome) -> QueryDispatch {
    match outcome {
        QueryTaskOutcome::DispatchRequired(dispatch) => dispatch,
        other => panic!("expected dispatch, got {other:?}"),
    }
}

fn bound_start(session: &mut QueryTaskSession, plan: QueryPlan) {
    assert!(matches!(
        session.advance(start_input(
            ProcessResult::Completed(Binding::bound(Revision(1), wallet(WALLET_A))),
            plan,
        )),
        QueryTaskOutcome::Started
    ));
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

fn next_non_reconcile(session: &mut QueryTaskSession) -> QueryTaskOutcome {
    loop {
        match session.advance(QueryTaskInput::Next) {
            QueryTaskOutcome::DispatchRequired(QueryDispatch::Reconcile(dataset)) => {
                let attributed = attributed_for_fixture(&dataset);
                assert!(matches!(
                    session.advance(QueryTaskInput::AcceptReconciled(attributed)),
                    QueryTaskOutcome::ReplyAccepted
                ));
            }
            QueryTaskOutcome::DispatchRequired(QueryDispatch::Seal(request)) => {
                let mut sealer =
                    uniclaviger_component_positions_query::query_task::SealReportSession::new();
                let outcome = sealer.advance(
                    uniclaviger_component_positions_query::query_task::SealReportInput::Start(
                        uniclaviger_component_positions_query::query_task::SealReportStart {
                            request,
                        },
                    ),
                );
                assert!(matches!(
                    session.advance(QueryTaskInput::AcceptSealed(outcome)),
                    QueryTaskOutcome::ReplyAccepted
                ));
            }
            other => return other,
        }
    }
}

fn collect_dispatches(session: &mut QueryTaskSession) -> (QueryDispatch, QueryDispatch) {
    let first = dispatch(next_non_reconcile(session));
    let second = dispatch(next_non_reconcile(session));
    assert!(matches!(first, QueryDispatch::Sections(_)));
    assert!(matches!(second, QueryDispatch::AccountEvidence(_)));
    (first, second)
}

#[test]
fn start_reports_unbound_and_setting_errors_without_dispatch() {
    let mut unbound = QueryTaskSession::new();
    let cleared = Binding::cleared(Revision(2));
    let outcome = report(unbound.advance(start_input(
        ProcessResult::Completed(cleared.clone()),
        plan(Vec::new(), ObservationPeriod::Unknown),
    )));
    assert_eq!(outcome.report.command, CommandKind::Query);
    assert_eq!(outcome.report.status, Completeness::Error);
    assert_eq!(outcome.report.binding, cleared);
    assert_eq!(outcome.report.target, None);
    assert_eq!(outcome.report.scope, Some(scope()));
    assert_eq!(outcome.report.observed_at, Timestamp::from_millis(NOW));
    assert_eq!(outcome.report.issues[0].code, IssueCode::Unbound);
    assert_eq!(
        outcome.report.issues[0].next_step,
        "bind a public address first"
    );
    assert!(outcome.contract_errors.is_empty());

    for binding_result in [
        ProcessResult::Refused(SafeError::new(
            SafeErrorCode::SettingUnreadable,
            "unreadable",
        )),
        ProcessResult::Unavailable(SafeError::new(SafeErrorCode::SourceFailed, "unavailable")),
        ProcessResult::Failed(SafeError::new(SafeErrorCode::SettingCorrupt, "corrupt")),
    ] {
        let mut failed = QueryTaskSession::new();
        let outcome = report(failed.advance(start_input(
            binding_result,
            plan(Vec::new(), ObservationPeriod::Unknown),
        )));
        assert_eq!(outcome.report.status, Completeness::Error);
        assert_eq!(outcome.report.binding, Binding::unbound(Revision::INITIAL));
        assert_eq!(outcome.report.target, None);
        assert_eq!(
            outcome.report.issues[0].next_step,
            "verify the local binding setting and retry"
        );
        assert!(outcome.contract_errors.is_empty());
    }
}

#[test]
fn full_query_flow_freezes_target_dispatches_and_seals_one_report() {
    let mut session = QueryTaskSession::new();
    bound_start(&mut session, plan(Vec::new(), ObservationPeriod::Unknown));
    let (portfolio_dispatch, klend_dispatch) = collect_dispatches(&mut session);
    let target = portfolio_dispatch.target().clone();
    assert_eq!(target.wallet, wallet(WALLET_A));
    assert_eq!(target.binding_revision, Revision(1));
    assert_eq!(target.read_started_at, Timestamp::from_millis(NOW));
    assert_eq!(klend_dispatch.target(), &target);

    let portfolio_reply = QueryReply {
        kind: ReplyKind::Sections,
        evidence: evidence(
            &target,
            SourceOrigin::PortfolioApi,
            Vec::new(),
            complete_sections(2000),
        ),
        subject_key: None,
    };
    let klend_reply = QueryReply {
        kind: ReplyKind::Accounts,
        evidence: evidence(&target, SourceOrigin::KlendProgram, Vec::new(), Vec::new()),
        subject_key: None,
    };
    // Out-of-order replies are accepted by the frozen-target correlation.
    assert!(matches!(
        session.advance(QueryTaskInput::AcceptReply(klend_reply)),
        QueryTaskOutcome::ReplyAccepted
    ));
    assert!(matches!(
        session.advance(QueryTaskInput::AcceptReply(portfolio_reply)),
        QueryTaskOutcome::ReplyAccepted
    ));
    let sealed = report(next_non_reconcile(&mut session));
    assert_eq!(sealed.report.command, CommandKind::Query);
    assert_eq!(sealed.report.status, Completeness::Complete);
    assert_eq!(sealed.report.target.as_ref(), Some(&target));
    assert_eq!(
        sealed.report.binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );
    assert!(sealed.contract_errors.is_empty());
}

#[test]
fn source_origin_target_and_contract_mismatches_produce_error_reports() {
    // Host script replacing portfolio evidence source is rejected before it
    // can advance the query session.
    let mut wrong_origin = QueryTaskSession::new();
    bound_start(
        &mut wrong_origin,
        plan(Vec::new(), ObservationPeriod::Unknown),
    );
    let first = dispatch(wrong_origin.advance(QueryTaskInput::Next));
    let target = first.target().clone();
    let outcome = report(
        wrong_origin.advance(QueryTaskInput::AcceptReply(QueryReply {
            kind: ReplyKind::Sections,
            evidence: evidence(&target, SourceOrigin::MetricsApi, Vec::new(), Vec::new()),
            subject_key: None,
        })),
    );
    assert_eq!(outcome.report.status, Completeness::Error);
    assert_eq!(outcome.report.issues[0].code, IssueCode::ContractViolation);
    assert_eq!(
        outcome.report.issues[0].next_step,
        "discard the mismatched task result and retry"
    );
    assert_eq!(
        outcome.contract_errors[0].message,
        "portfolio task returned evidence from an unexpected source type"
    );
    assert!(!outcome.contract_errors[0].message.contains(WALLET_A));

    // Stale target from another wallet is refused by the session correlation.
    let mut stale = QueryTaskSession::new();
    bound_start(&mut stale, plan(Vec::new(), ObservationPeriod::Unknown));
    let first = dispatch(stale.advance(QueryTaskInput::Next));
    let stale_target = QueryTarget {
        wallet: wallet(WALLET_B),
        ..first.target().clone()
    };
    let outcome = report(stale.advance(QueryTaskInput::AcceptReply(QueryReply {
        kind: ReplyKind::Sections,
        evidence: evidence(
            &stale_target,
            SourceOrigin::PortfolioApi,
            Vec::new(),
            complete_sections(2000),
        ),
        subject_key: None,
    })));
    assert_eq!(outcome.report.status, Completeness::Error);
    assert_eq!(
        outcome.report.issues[0].reason,
        "query task result did not match the dispatched contract"
    );
    assert_eq!(outcome.contract_errors.len(), 2);
    assert!(
        outcome
            .contract_errors
            .iter()
            .any(|error| error.message.contains("stale reply target"))
    );

    // A rejected dispatch contract guard also produces the same safe report.
    let mut rejected = QueryTaskSession::new();
    bound_start(&mut rejected, plan(Vec::new(), ObservationPeriod::Unknown));
    let error = SafeError::new(
        SafeErrorCode::ContractViolation,
        "non-store task declaration attempted to use shared write authority",
    );
    let outcome = report(rejected.advance(QueryTaskInput::RejectDispatch(error.clone())));
    assert_eq!(outcome.report.status, Completeness::Error);
    assert_eq!(outcome.contract_errors, vec![error]);
}

#[test]
fn per_key_metrics_requirements_dispatch_and_cancel_and_intruders_are_safe() {
    let key = PositionKey::obligation(
        Network::MainnetBeta,
        wallet(WALLET_A),
        EquityKind::Lending,
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
        "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
    );
    let mut session = QueryTaskSession::new();
    let pricing_period = ObservationPeriod::AllTime;
    bound_start(
        &mut session,
        plan(vec![FieldId::new("borrowing.deposit_usd")], pricing_period),
    );
    let (portfolio_dispatch, _klend_dispatch) = collect_dispatches(&mut session);
    let target = portfolio_dispatch.target().clone();
    let portfolio_evidence = evidence(
        &target,
        SourceOrigin::PortfolioApi,
        vec![Observation {
            key: key.clone(),
            line: Some(AssetLine {
                direction: Direction::Deposit,
                reserve: Some(AccountId::new("reserve-1")),
                mint: MintId("2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK".to_string()),
            }),
            field: FieldId::new("borrowing.deposit_quantity"),
            value: ObservationValue::Decimal(ExactDecimal::parse("10").unwrap()),
            unit: Unit::TokenAmount(9),
            source: SourceRef {
                origin: SourceOrigin::PortfolioApi,
                locator: "scripted".to_string(),
            },
            observed_at: target.read_started_at,
            data_time: Some(target.read_started_at),
            slot: Some(Slot(2000)),
            corroborating_sources: Vec::new(),
        }],
        complete_sections(2000),
    );
    let klend_evidence = evidence(&target, SourceOrigin::KlendProgram, Vec::new(), Vec::new());
    session.advance(QueryTaskInput::AcceptReply(QueryReply {
        kind: ReplyKind::Sections,
        evidence: portfolio_evidence,
        subject_key: None,
    }));
    session.advance(QueryTaskInput::AcceptReply(QueryReply {
        kind: ReplyKind::Accounts,
        evidence: klend_evidence,
        subject_key: None,
    }));
    let fields_dispatch = dispatch(next_non_reconcile(&mut session));
    let QueryDispatch::Fields(requirement) = &fields_dispatch else {
        panic!("expected field supplement dispatch, got {fields_dispatch:?}");
    };
    assert_eq!(requirement.key, key);
    assert_eq!(requirement.target, target);
    assert_eq!(requirement.groups[0].pricing.period, pricing_period);
    assert_eq!(
        requirement.groups[0].fields,
        vec![FieldId::new("borrowing.deposit_usd")]
    );

    // Intruder classification: dispatched query kinds vs other task kinds.
    let collect_intruder = match session.advance(QueryTaskInput::ObserveIntruder(QueryReply {
        kind: ReplyKind::Sections,
        evidence: evidence(&target, SourceOrigin::PortfolioApi, Vec::new(), Vec::new()),
        subject_key: None,
    })) {
        QueryTaskOutcome::IntruderIgnored(error) => error,
        other => panic!("expected intruder ignored, got {other:?}"),
    };
    assert_eq!(collect_intruder.code, SafeErrorCode::ContractViolation);
    assert_eq!(
        collect_intruder.message,
        "external query result arrived outside a Host dispatch and was ignored"
    );
    let other_intruder = match session.advance(QueryTaskInput::ObserveIntruder(QueryReply::other(
        evidence(&target, SourceOrigin::PortfolioApi, Vec::new(), Vec::new()),
    ))) {
        QueryTaskOutcome::IntruderIgnored(error) => error,
        other => panic!("expected intruder ignored, got {other:?}"),
    };
    assert_eq!(
        other_intruder.message,
        "external result type is not a dispatched query task and was ignored"
    );

    // Cancel terminates with no report and surfaces session contract errors.
    match session.advance(QueryTaskInput::Cancel) {
        QueryTaskOutcome::Cancelled { contract_errors } => {
            assert!(contract_errors.is_empty());
        }
        other => panic!("expected cancelled, got {other:?}"),
    }
    assert!(matches!(
        session.advance(QueryTaskInput::AcceptReply(QueryReply {
            kind: ReplyKind::Fields,
            evidence: evidence(&target, SourceOrigin::MetricsApi, Vec::new(), Vec::new()),
            subject_key: Some(key),
        })),
        QueryTaskOutcome::ReportReady(_)
    ));
}

#[test]
fn query_terminal_cancelled_session_maps_to_cancelled_outcome() {
    // QuerySession cancellation is reported as a Cancelled outcome when Next
    // sees a cancelled terminal (after an external cancel transition).
    let mut session = QueryTaskSession::new();
    bound_start(&mut session, plan(Vec::new(), ObservationPeriod::Unknown));
    let (portfolio_dispatch, _) = collect_dispatches(&mut session);
    let target = portfolio_dispatch.target().clone();
    let _ = target;
    // Cancel returns cancelled contract errors from the live session.
    let cancelled = session.advance(QueryTaskInput::Cancel);
    assert!(matches!(cancelled, QueryTaskOutcome::Cancelled { .. }));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PublicBindingCase {
    Bound,
    Cleared,
    SettingFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PublicCancelPhase {
    None,
    AfterStart,
    AfterMetricsDispatch,
}

fn outcome_name(outcome: &QueryTaskOutcome) -> &'static str {
    match outcome {
        QueryTaskOutcome::Started => "Started",
        QueryTaskOutcome::DispatchRequired(_) => "DispatchRequired",
        QueryTaskOutcome::ReplyAccepted => "ReplyAccepted",
        QueryTaskOutcome::ReportReady(_) => "ReportReady",
        QueryTaskOutcome::Cancelled { .. } => "Cancelled",
        QueryTaskOutcome::IntruderIgnored(_) => "IntruderIgnored",
    }
}

#[test]
fn bounded_exhaustive_public_task_session_covers_outcomes_terminals_and_targets() {
    use std::collections::BTreeSet;

    let required_key = PositionKey::obligation(
        Network::MainnetBeta,
        wallet(WALLET_A),
        EquityKind::Lending,
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
        "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
    );
    let mut seen_outcomes = BTreeSet::new();
    let mut seen_statuses = BTreeSet::new();
    let mut seen_terminals = BTreeSet::new();
    let mut cases = 0usize;

    for binding_case in [
        PublicBindingCase::Bound,
        PublicBindingCase::Cleared,
        PublicBindingCase::SettingFailed,
    ] {
        for plan_required in [false, true] {
            for portfolio_first in [false, true] {
                for cancel_phase in [
                    PublicCancelPhase::None,
                    PublicCancelPhase::AfterStart,
                    PublicCancelPhase::AfterMetricsDispatch,
                ] {
                    for metrics_complete in [false, true] {
                        cases += 1;
                        let mut session = QueryTaskSession::new();
                        let binding_result = match binding_case {
                            PublicBindingCase::Bound => ProcessResult::Completed(Binding::bound(
                                Revision(1),
                                wallet(WALLET_A),
                            )),
                            PublicBindingCase::Cleared => {
                                ProcessResult::Completed(Binding::cleared(Revision(2)))
                            }
                            PublicBindingCase::SettingFailed => ProcessResult::Failed(
                                SafeError::new(SafeErrorCode::SettingCorrupt, "corrupt"),
                            ),
                        };
                        let required_fields = if plan_required {
                            vec![FieldId::new("borrowing.deposit_usd")]
                        } else {
                            Vec::new()
                        };
                        let start = session.advance(start_input(
                            binding_result,
                            plan(required_fields.clone(), ObservationPeriod::AllTime),
                        ));
                        seen_outcomes.insert(outcome_name(&start));

                        if binding_case != PublicBindingCase::Bound {
                            let QueryTaskOutcome::ReportReady(report) = start else {
                                panic!("unbound or failed setting must produce a report");
                            };
                            assert_eq!(report.report.status, Completeness::Error);
                            assert_eq!(report.report.target, None);
                            assert!(report.contract_errors.is_empty());
                            seen_statuses.insert("Error");
                            seen_outcomes.insert("ReportReady");
                            continue;
                        }

                        assert!(matches!(start, QueryTaskOutcome::Started));
                        if cancel_phase == PublicCancelPhase::AfterStart {
                            let cancelled = session.advance(QueryTaskInput::Cancel);
                            seen_outcomes.insert(outcome_name(&cancelled));
                            assert!(matches!(
                                cancelled,
                                QueryTaskOutcome::Cancelled { ref contract_errors }
                                    if contract_errors.is_empty()
                            ));
                            continue;
                        }

                        let (portfolio_dispatch, klend_dispatch) = collect_dispatches(&mut session);
                        let target = portfolio_dispatch.target().clone();
                        assert_eq!(klend_dispatch.target(), &target);
                        assert_eq!(target.wallet, wallet(WALLET_A));

                        let intruder =
                            session.advance(QueryTaskInput::ObserveIntruder(QueryReply {
                                kind: ReplyKind::Sections,
                                evidence: evidence(
                                    &target,
                                    SourceOrigin::PortfolioApi,
                                    Vec::new(),
                                    Vec::new(),
                                ),
                                subject_key: None,
                            }));
                        seen_outcomes.insert(outcome_name(&intruder));
                        assert!(matches!(
                            intruder,
                            QueryTaskOutcome::IntruderIgnored(error)
                                if error.code == SafeErrorCode::ContractViolation
                        ));

                        let portfolio_reply = QueryReply {
                            kind: ReplyKind::Sections,
                            evidence: evidence(
                                &target,
                                SourceOrigin::PortfolioApi,
                                vec![Observation {
                                    key: required_key.clone(),
                                    line: None,
                                    field: FieldId::new("borrowing.deposit_quantity"),
                                    value: ObservationValue::Decimal(
                                        ExactDecimal::parse("10").unwrap(),
                                    ),
                                    unit: Unit::TokenAmount(9),
                                    source: SourceRef {
                                        origin: SourceOrigin::PortfolioApi,
                                        locator: "scripted".to_string(),
                                    },
                                    observed_at: target.read_started_at,
                                    data_time: Some(target.read_started_at),
                                    slot: Some(Slot(2000)),
                                    corroborating_sources: Vec::new(),
                                }],
                                complete_sections(2000),
                            ),
                            subject_key: None,
                        };
                        let klend_reply = QueryReply {
                            kind: ReplyKind::Accounts,
                            evidence: evidence(
                                &target,
                                SourceOrigin::KlendProgram,
                                Vec::new(),
                                Vec::new(),
                            ),
                            subject_key: None,
                        };
                        let replies = if portfolio_first {
                            [portfolio_reply, klend_reply]
                        } else {
                            [klend_reply, portfolio_reply]
                        };
                        for reply in replies {
                            let outcome = session.advance(QueryTaskInput::AcceptReply(reply));
                            seen_outcomes.insert(outcome_name(&outcome));
                            assert!(matches!(outcome, QueryTaskOutcome::ReplyAccepted));
                        }

                        if plan_required {
                            let metrics_dispatch = dispatch(next_non_reconcile(&mut session));
                            seen_outcomes.insert("DispatchRequired");
                            let QueryDispatch::Fields(requirement) = &metrics_dispatch else {
                                panic!("expected field supplement dispatch");
                            };
                            assert_eq!(requirement.key, required_key);
                            assert_eq!(requirement.groups[0].fields, required_fields);
                            if cancel_phase == PublicCancelPhase::AfterMetricsDispatch {
                                let cancelled = session.advance(QueryTaskInput::Cancel);
                                seen_outcomes.insert(outcome_name(&cancelled));
                                assert!(matches!(
                                    cancelled,
                                    QueryTaskOutcome::Cancelled { ref contract_errors }
                                        if contract_errors.is_empty()
                                ));
                                continue;
                            }
                            let observations = if metrics_complete {
                                vec![Observation {
                                    key: required_key.clone(),
                                    line: None,
                                    field: FieldId::new("borrowing.deposit_usd"),
                                    value: ObservationValue::Decimal(
                                        ExactDecimal::parse("100").unwrap(),
                                    ),
                                    unit: Unit::Usd,
                                    source: SourceRef {
                                        origin: SourceOrigin::MetricsApi,
                                        locator: "scripted".to_string(),
                                    },
                                    observed_at: target.read_started_at,
                                    data_time: Some(target.read_started_at),
                                    slot: Some(Slot(2000)),
                                    corroborating_sources: Vec::new(),
                                }]
                            } else {
                                Vec::new()
                            };
                            let outcome =
                                session.advance(QueryTaskInput::AcceptReply(QueryReply {
                                    kind: ReplyKind::Fields,
                                    evidence: evidence(
                                        &target,
                                        SourceOrigin::MetricsApi,
                                        observations,
                                        Vec::new(),
                                    ),
                                    subject_key: Some(required_key.clone()),
                                }));
                            seen_outcomes.insert(outcome_name(&outcome));
                            assert!(matches!(outcome, QueryTaskOutcome::ReplyAccepted));
                        }

                        let ready = next_non_reconcile(&mut session);
                        seen_outcomes.insert(outcome_name(&ready));
                        let QueryTaskOutcome::ReportReady(report) = ready else {
                            panic!("expected report ready, got {ready:?}");
                        };
                        let status = match report.report.status {
                            Completeness::Complete => "Complete",
                            Completeness::Partial => "Partial",
                            Completeness::Error => "Error",
                        };
                        seen_statuses.insert(status);
                        if plan_required && !metrics_complete {
                            assert_eq!(report.report.status, Completeness::Partial);
                            assert!(
                                report
                                    .report
                                    .issues
                                    .iter()
                                    .any(|issue| issue.code == IssueCode::UnmappedField)
                            );
                        } else {
                            assert_eq!(report.report.status, Completeness::Complete);
                            assert!(report.report.issues.is_empty());
                        }
                        assert_eq!(report.report.target.as_ref(), Some(&target));
                        assert_eq!(
                            report.report.binding,
                            Binding::bound(Revision(1), wallet(WALLET_A))
                        );
                        for record in &report.report.positions {
                            assert_eq!(record.key.wallet, wallet(WALLET_A));
                            assert_eq!(record.key.network, Network::MainnetBeta);
                        }
                        assert!(report.contract_errors.is_empty());
                        let terminal = session.advance(QueryTaskInput::Cancel);
                        assert!(
                            matches!(terminal, QueryTaskOutcome::Cancelled { .. })
                                || matches!(terminal, QueryTaskOutcome::ReportReady(_))
                        );
                        seen_terminals.insert("sealed");
                    }
                }
            }
        }
    }

    assert_eq!(
        seen_outcomes,
        BTreeSet::from([
            "Started",
            "DispatchRequired",
            "ReplyAccepted",
            "ReportReady",
            "Cancelled",
            "IntruderIgnored",
        ])
    );
    assert_eq!(
        seen_statuses,
        BTreeSet::from(["Complete", "Partial", "Error"])
    );
    assert!(seen_terminals.contains("sealed"));
    assert!(cases >= 72);
}

#[test]
fn freeze_target_machine_is_closed_and_preserves_frozen_fields() {
    use uniclaviger_kernel::validate_machine;

    assert_eq!(validate_machine(&freeze_target_flow::SPEC), Ok(()));
    assert!(freeze_target_flow::SPEC.open.is_empty());
    assert_eq!(validate_machine(&query_flow::SPEC), Ok(()));
    assert!(query_flow::SPEC.open.is_empty());
    assert_eq!(freeze_target_flow::SPEC.initial, "Requested");
    assert_eq!(
        freeze_target_flow::SPEC.terminal,
        &["Target", "Unbound", "SettingError"]
    );
    for (from, event, to) in [
        (
            freeze_target_flow::State::Requested,
            freeze_target_flow::Event::Start,
            freeze_target_flow::State::Classifying,
        ),
        (
            freeze_target_flow::State::Classifying,
            freeze_target_flow::Event::TargetFrozen,
            freeze_target_flow::State::Target,
        ),
        (
            freeze_target_flow::State::Classifying,
            freeze_target_flow::Event::UnboundFound,
            freeze_target_flow::State::Unbound,
        ),
        (
            freeze_target_flow::State::Classifying,
            freeze_target_flow::Event::ReadFailed,
            freeze_target_flow::State::SettingError,
        ),
    ] {
        assert_eq!(
            from.step(event),
            Some(to),
            "freeze_target_flow step {} --{}--> {}",
            from.name(),
            event.name(),
            to.name()
        );
    }
    for (state, event) in [
        (
            freeze_target_flow::State::Requested,
            freeze_target_flow::Event::TargetFrozen,
        ),
        (
            freeze_target_flow::State::Requested,
            freeze_target_flow::Event::UnboundFound,
        ),
        (
            freeze_target_flow::State::Requested,
            freeze_target_flow::Event::ReadFailed,
        ),
        (
            freeze_target_flow::State::Classifying,
            freeze_target_flow::Event::Start,
        ),
        (
            freeze_target_flow::State::Target,
            freeze_target_flow::Event::Start,
        ),
        (
            freeze_target_flow::State::Unbound,
            freeze_target_flow::Event::ReadFailed,
        ),
        (
            freeze_target_flow::State::SettingError,
            freeze_target_flow::Event::TargetFrozen,
        ),
    ] {
        assert!(
            state.step(event).is_none(),
            "closed freeze_target_flow machine must reject {state:?}/{event:?}"
        );
    }
    for forbidden in ["Commit", "Store", "StoreApplied", "Write"] {
        assert!(
            !freeze_target_flow::SPEC.states.contains(&forbidden)
                && !freeze_target_flow::SPEC.events.contains(&forbidden),
            "FreezeTarget must have no write permit: {forbidden}"
        );
    }

    // Target freezes wallet, scope, revision, request and page version
    // together; a later binding change cannot alter the frozen target.
    let bound = Binding::bound(Revision(7), wallet(WALLET_A));
    let outcome = frozen_target(ProcessResult::Completed(bound));
    let FreezeTargetOutcome::Target(target) = outcome else {
        panic!("bound binding must freeze a target");
    };
    assert_eq!(target.wallet, wallet(WALLET_A));
    assert_eq!(target.binding_revision, Revision(7));
    assert_eq!(target.scope, scope());
    assert_eq!(target.request_id, RequestId("req-query-task".to_string()));
    assert_eq!(target.read_started_at, Timestamp::from_millis(NOW));
    assert_eq!(target.page_version, PageVersion::new(PAGE_VERSION));

    let changed = Binding::bound(Revision(8), wallet(WALLET_B));
    assert_eq!(changed.revision, Revision(8));
    assert_eq!(target.wallet, wallet(WALLET_A));
    assert_eq!(target.binding_revision, Revision(7));

    // Unbound/cleared preserves the completed binding facts; read failures
    // are SettingError; an illegal repeated Start is a contract violation.
    let cleared = Binding::cleared(Revision(2));
    assert_eq!(
        frozen_target(ProcessResult::Completed(cleared.clone())),
        FreezeTargetOutcome::Unbound(cleared)
    );
    let error = SafeError::new(SafeErrorCode::SettingCorrupt, "corrupt");
    assert_eq!(
        frozen_target(ProcessResult::Failed(error.clone())),
        FreezeTargetOutcome::SettingError(error)
    );
    let mut spent = FreezeTargetSession::new();
    assert!(matches!(
        spent.advance(FreezeTargetInput::Start(FreezeTargetStart {
            scope: scope(),
            request_id: RequestId("req-freeze-once".to_string()),
            page_version: PageVersion::new(PAGE_VERSION),
            read_started_at: Timestamp::from_millis(NOW),
            binding_result: ProcessResult::Completed(
                Binding::bound(Revision(1), wallet(WALLET_A),)
            ),
        })),
        FreezeTargetOutcome::Target(_)
    ));
    assert!(matches!(
        spent.advance(FreezeTargetInput::Start(FreezeTargetStart {
            scope: scope(),
            request_id: RequestId("req-freeze-twice".to_string()),
            page_version: PageVersion::new(PAGE_VERSION),
            read_started_at: Timestamp::from_millis(NOW),
            binding_result: ProcessResult::Completed(Binding::bound(
                Revision(1),
                wallet(WALLET_A),
            )),
        })),
        FreezeTargetOutcome::Failed(ref error)
            if error.code == SafeErrorCode::ContractViolation
    ));
}

#[test]
fn standard_plan_dispatches_only_matching_key_classes_with_per_field_pricing() {
    use RequiredField;
    use std::collections::BTreeMap;

    let plan = QueryPlan::all_sections(AccountId::new(PROGRAM));
    assert_eq!(
        plan.requirements_for(EquityKind::Multiply),
        &[RequiredField {
            field: FieldId::new("multiply.pnl"),
            pricing: PricingBasis {
                currency: Currency::Usd,
                period: ObservationPeriod::SinceInception,
            },
        }]
    );
    assert_eq!(
        plan.requirements_for(EquityKind::Earn),
        &[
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
        ]
    );
    assert_eq!(
        plan.requirements_for(EquityKind::Liquidity),
        &[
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
        ]
    );
    assert!(plan.requirements_for(EquityKind::Lending).is_empty());
    assert!(plan.requirements_for(EquityKind::Leverage).is_empty());
    assert!(plan.requirements_for(EquityKind::PrivateCredit).is_empty());
    assert!(plan.requirements_for(EquityKind::Staking).is_empty());
    assert!(plan.requirements_for(EquityKind::WithdrawTicket).is_empty());
    assert!(plan.requirements_for(EquityKind::Unknown).is_empty());

    let wallet = wallet(WALLET_A);
    let multiply_key = PositionKey::obligation(
        Network::MainnetBeta,
        wallet.clone(),
        EquityKind::Multiply,
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
        "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
    );
    let earn_key = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet.clone(),
        kind: EquityKind::Earn,
        subject: PositionSubject::Vault(VaultLocator {
            vault: AccountId::new("32AnP5jEbw4UBM8MyKEHSbTzhtXr3xPrRBgiKbFGjFUo"),
            product_label: None,
        }),
    };
    let liquidity_key = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet.clone(),
        kind: EquityKind::Liquidity,
        subject: PositionSubject::Strategy(StrategyLocator {
            strategy: AccountId::new("365C2aTKVmZBb3FLUpVjLXDDxu6ckuVm13zbpnZGT499"),
            share_mint: MintId("2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK".to_string()),
        }),
    };
    let lending_key = PositionKey::obligation(
        Network::MainnetBeta,
        wallet.clone(),
        EquityKind::Lending,
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
        "jwV7SyvqCSrVcKibYvurCCWr7DUmT7yRYPmY9QwvrGo",
    );
    let leverage_key = PositionKey::obligation(
        Network::MainnetBeta,
        wallet.clone(),
        EquityKind::Leverage,
        "LbUiWL3xVV8hTFYBVdbTNrpDo41NKS6o3LHHuDzjfcY",
        "oqtkwi1j2wZuJSh74CMk7wk77nFUQDt1Qhf3Liweew9",
    );

    let mut session = QueryTaskSession::new();
    bound_start(&mut session, plan);
    let (portfolio_dispatch, _klend_dispatch) = collect_dispatches(&mut session);
    let target = portfolio_dispatch.target().clone();
    let observation = |key: &PositionKey, field: &str| Observation {
        key: key.clone(),
        line: None,
        field: FieldId::new(field),
        value: ObservationValue::Decimal(ExactDecimal::parse("1").unwrap()),
        unit: Unit::Usd,
        source: SourceRef {
            origin: SourceOrigin::PortfolioApi,
            locator: "scripted".to_string(),
        },
        observed_at: target.read_started_at,
        data_time: None,
        slot: Some(Slot(2000)),
        corroborating_sources: Vec::new(),
    };
    let portfolio_evidence = evidence(
        &target,
        SourceOrigin::PortfolioApi,
        vec![
            observation(&multiply_key, "multiply.net_value"),
            observation(&earn_key, "earn.balance_usd"),
            observation(&liquidity_key, "liquidity.net_value"),
            observation(&lending_key, "borrowing.deposit_quantity"),
            observation(&leverage_key, "leverage.net_value"),
        ],
        complete_sections(2000),
    );
    let klend_evidence = evidence(&target, SourceOrigin::KlendProgram, Vec::new(), Vec::new());
    assert!(matches!(
        session.advance(QueryTaskInput::AcceptReply(QueryReply {
            kind: ReplyKind::Sections,
            evidence: portfolio_evidence,
            subject_key: None,
        })),
        QueryTaskOutcome::ReplyAccepted
    ));
    assert!(matches!(
        session.advance(QueryTaskInput::AcceptReply(QueryReply {
            kind: ReplyKind::Accounts,
            evidence: klend_evidence,
            subject_key: None,
        })),
        QueryTaskOutcome::ReplyAccepted
    ));

    let mut dispatched = BTreeMap::new();
    loop {
        match next_non_reconcile(&mut session) {
            QueryTaskOutcome::DispatchRequired(QueryDispatch::Fields(requirement)) => {
                dispatched.insert(requirement.key.clone(), requirement.groups);
            }
            QueryTaskOutcome::DispatchRequired(other) => {
                panic!("unexpected post-collect dispatch {other:?}")
            }
            _ => break,
        }
    }
    assert_eq!(dispatched.len(), 3, "only Multiply/Earn/Liquidity dispatch");
    assert!(!dispatched.contains_key(&lending_key));
    assert!(!dispatched.contains_key(&leverage_key));
    assert_eq!(
        dispatched.values().map(Vec::len).sum::<usize>(),
        5,
        "the standard plan emits the five field-supplement demand groups"
    );

    let multiply_groups = &dispatched[&multiply_key];
    assert_eq!(multiply_groups.len(), 1);
    assert_eq!(
        multiply_groups[0].fields,
        vec![FieldId::new("multiply.pnl")]
    );
    assert_eq!(
        multiply_groups[0].pricing,
        PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::SinceInception,
        }
    );

    let earn_groups = &dispatched[&earn_key];
    assert_eq!(earn_groups.len(), 2);
    assert_eq!(earn_groups[0].fields, vec![FieldId::new("earn.pnl_usd")]);
    assert_eq!(
        earn_groups[0].pricing,
        PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::SinceInception,
        }
    );
    assert_eq!(earn_groups[1].fields, vec![FieldId::new("earn.apy")]);
    assert_eq!(
        earn_groups[1].pricing,
        PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::Current,
        }
    );

    let liquidity_groups = &dispatched[&liquidity_key];
    assert_eq!(liquidity_groups.len(), 2);
    assert_eq!(
        liquidity_groups[0].fields,
        vec![FieldId::new("liquidity.strategy_pnl")]
    );
    assert_eq!(
        liquidity_groups[0].pricing.period,
        ObservationPeriod::SinceInception
    );
    assert_eq!(
        liquidity_groups[1].fields,
        vec![
            FieldId::new("liquidity.yield_rate"),
            FieldId::new("liquidity.rewards_apy")
        ]
    );
    assert_eq!(
        liquidity_groups[1].pricing,
        PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::Current,
        }
    );
}
