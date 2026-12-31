//! Reconciliation tests: unique attribution, deduplication, conflicts,
//! withholding of duplicate economic units, explicit gaps and field mapping.

use std::collections::BTreeSet;

use super::{
    breaks_group_count, group_for_key, group_for_kind, group_label, has_unique_key,
    is_underlying_borrow, kind_label, missing_reason_issue_code, page_group_from_str,
    unit_matches_catalog, validate_field_contract,
};
use serde_json::Value;
use uniclaviger_data::contracts::{
    FieldRequirement, FieldRequirementStatus, ProcessResult, ReconciledPositions,
};
use uniclaviger_data::positions::{FieldCatalog, FieldContract, SourceMap};
use uniclaviger_data::shapes::*;

fn fixtures_catalogs() -> (FieldCatalog, SourceMap) {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../contracts/positions");
    let catalog: FieldCatalog = serde_json::from_str(
        &std::fs::read_to_string(root.join("field-catalog.json")).expect("read field catalog"),
    )
    .expect("parse field catalog");
    let map: SourceMap = serde_json::from_str(
        &std::fs::read_to_string(root.join("source-map.json")).expect("read source map"),
    )
    .expect("parse source map");
    (catalog, map)
}

fn field_catalog() -> FieldCatalog {
    fixtures_catalogs().0
}

fn cached_catalog() -> FieldCatalog {
    fixtures_catalogs().0
}

fn source_map() -> SourceMap {
    fixtures_catalogs().1
}

fn map_field(field: &FieldId) -> Option<FieldContract> {
    let (catalog, _) = fixtures_catalogs();
    super::map_field(&catalog, field).cloned()
}

fn is_field_mapped(field: &FieldId) -> bool {
    map_field(field).is_some()
}

fn field_requirement(field: &FieldId) -> Option<FieldRequirement> {
    let (catalog, _) = fixtures_catalogs();
    super::field_requirement(&catalog, field)
}

fn group_for_section(section: PortfolioSection) -> PageGroup {
    let (_, map) = fixtures_catalogs();
    super::group_for_section(section, &map)
}

fn sections_for_group(group: PageGroup) -> Vec<PortfolioSection> {
    let (_, map) = fixtures_catalogs();
    super::sections_for_group(group, &map)
}

fn reconcile(dataset: &Dataset) -> ReconciledPositions {
    let (catalog, map) = fixtures_catalogs();
    super::reconcile(dataset, &catalog, &map)
}

fn reconcile_task(dataset: Dataset) -> ProcessResult<ReconciledPositions> {
    let (catalog, map) = fixtures_catalogs();
    super::reconcile_task(dataset, catalog, map)
}

fn validate_field_catalog() -> Vec<Issue> {
    let (catalog, map) = fixtures_catalogs();
    super::validate_field_catalog(&catalog, &map)
}

fn unmapped_fields(dataset: &Dataset) -> Vec<FieldId> {
    let (catalog, _) = fixtures_catalogs();
    super::unmapped_fields(&catalog, dataset)
}

fn unmapped_field_issues(dataset: &Dataset) -> Vec<Issue> {
    let (catalog, _) = fixtures_catalogs();
    super::unmapped_field_issues(&catalog, dataset)
}

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "CktdckSe6NPFRwUFEwx8GqKSsQnai7KhMdSeLKexrfz";
const OBSERVED_AT: i64 = 1_700_000_000_000;

fn address(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn target_for(wallet: &WalletAddress, network: Network) -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-reconcile".to_string()),
        scope: Scope::new("config-default", network),
        wallet: wallet.clone(),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(OBSERVED_AT),
        page_version: PageVersion::new(uniclaviger_data::positions::PAGE_VERSION),
    }
}

fn empty_dataset(target: QueryTarget) -> Dataset {
    Dataset {
        target,
        observations: vec![],
        conflicts: vec![],
        sections: vec![],
        accounts: vec![],
        issues: vec![],
        slot_range: None,
        observed_at: Timestamp::from_millis(OBSERVED_AT),
    }
}

fn section_evidence(section: PortfolioSection, slot: u64) -> SectionEvidence {
    SectionEvidence {
        section,
        indexed: Some(true),
        applied_slot: Some(Slot(slot)),
        min_slot: Some(Slot(slot)),
        read_at: Timestamp::from_millis(OBSERVED_AT),
        price_updated_at: None,
        equity_updated_at: None,
        stream_held: false,
        outcome: SectionOutcome::Responded,
        issue: None,
    }
}

#[allow(clippy::too_many_arguments)]
fn observation(
    key: PositionKey,
    line: Option<AssetLine>,
    field: &str,
    value: &str,
    unit: Unit,
    origin: SourceOrigin,
    locator: &str,
    slot: u64,
) -> Observation {
    Observation {
        key,
        line,
        field: FieldId::new(field),
        value: ObservationValue::Decimal(ExactDecimal::parse(value).unwrap()),
        unit,
        source: SourceRef {
            origin,
            locator: locator.to_string(),
        },
        observed_at: Timestamp::from_millis(OBSERVED_AT),
        data_time: Some(Timestamp::from_millis(OBSERVED_AT)),
        slot: Some(Slot(slot)),
        corroborating_sources: Vec::new(),
    }
}

fn asset_line(direction: Direction, reservation: &str, mint: &str) -> AssetLine {
    AssetLine {
        direction,
        reserve: Some(AccountId::new(reservation)),
        mint: MintId(mint.to_string()),
    }
}

fn obligation_key(
    wallet: &WalletAddress,
    kind: EquityKind,
    market: &str,
    obligation: &str,
) -> PositionKey {
    PositionKey::obligation(
        Network::MainnetBeta,
        wallet.clone(),
        kind,
        market,
        obligation,
    )
}

fn fixture(name: &str) -> Value {
    let path = format!(
        "{}/../../../fixtures/positions/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {path}: {e}"))
}

fn kind_from_label(record_id: &str, label: &str) -> EquityKind {
    match label {
        "lending" => EquityKind::Lending,
        "multiply" => EquityKind::Multiply,
        "leverage" => EquityKind::Leverage,
        // Reordered/relabelled duplicate of A1 keeps the same economic kind so
        // identity never depends on a display strategy label.
        _ if record_id.starts_with("A1") => EquityKind::Lending,
        _ => EquityKind::Unknown,
    }
}

fn synthetic_wallet_dataset() -> (Dataset, Value) {
    let fixture = fixture("synthetic-wallet-a.json");
    let wallet = address(fixture["wallet"].as_str().unwrap());
    let network = Network::MainnetBeta;
    let target = target_for(&wallet, network);
    let mut observations = Vec::new();

    for page in fixture["pages"].as_array().unwrap() {
        let page_number = page["page"].as_u64().unwrap();
        let applied_slot = page["coverage"]["applied_slot"].as_u64().unwrap();
        for record in page["records"].as_array().unwrap() {
            let record_id = record["record_id"].as_str().unwrap();
            let record_wallet = match record.get("wallet").and_then(|v| v.as_str()) {
                Some(other) => address(other),
                None => wallet.clone(),
            };
            let kind = kind_from_label(record_id, record["strategy_label"].as_str().unwrap());
            let key = obligation_key(
                &record_wallet,
                kind,
                record["market"].as_str().unwrap(),
                record["obligation"].as_str().unwrap(),
            );
            let locator = format!("synthetic_wallet_a/page{page_number}/{record_id}");
            for line in record["lines"].as_array().unwrap() {
                let direction = match line["direction"].as_str().unwrap() {
                    "deposit" => Direction::Deposit,
                    "borrow" => Direction::Borrow,
                    other => panic!("unknown direction {other}"),
                };
                let field = match direction {
                    Direction::Deposit => "borrowing.deposit_quantity",
                    Direction::Borrow => "borrowing.borrow_quantity",
                    _ => unreachable!(),
                };
                let decimals = line["decimals"].as_u64().unwrap() as u8;
                let asset = asset_line(
                    direction,
                    line["reserve"].as_str().unwrap(),
                    line["mint"].as_str().unwrap(),
                );
                observations.push(observation(
                    key.clone(),
                    Some(asset),
                    field,
                    line["amount"].as_str().unwrap(),
                    Unit::TokenAmount(decimals),
                    SourceOrigin::PortfolioApi,
                    &locator,
                    applied_slot,
                ));
            }
        }
    }

    let mut dataset = empty_dataset(target);
    dataset.observations = observations;
    dataset.sections = vec![
        section_evidence(PortfolioSection::Lending, 1001),
        section_evidence(PortfolioSection::Multiply, 1001),
        section_evidence(PortfolioSection::Leverage, 1001),
    ];
    (dataset, fixture)
}

#[test]
fn synthetic_wallet_reconciles_to_unique_a1_a2_a3_and_is_permutation_stable() {
    let (dataset, fixture) = synthetic_wallet_dataset();
    let result = reconcile(&dataset);

    let expected: BTreeSet<String> = fixture["expected_unique_accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap().to_string())
        .collect();
    let actual: BTreeSet<String> = result
        .records
        .iter()
        .map(|record| match &record.key.subject {
            PositionSubject::Obligation(locator) => locator.obligation.as_str().to_string(),
            other => panic!("unexpected subject {other:?}"),
        })
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(result.records.len(), 3, "exactly A1, A2 and A3 once");
    assert_eq!(result.issues, vec![], "known mapped fields with no gaps");

    let wallet_a = address(WALLET_A);
    for record in &result.records {
        assert_eq!(record.key.network, Network::MainnetBeta);
        assert_eq!(record.key.wallet, wallet_a);
        assert_ne!(record.key.wallet, address(WALLET_B));
    }

    let by_obligation = |obligation: &str| {
        result
            .records
            .iter()
            .find(|record| matches!(
                &record.key.subject,
                PositionSubject::Obligation(locator) if locator.obligation.as_str() == obligation
            ))
            .unwrap_or_else(|| panic!("missing obligation {obligation}"))
    };

    // A1: deposit SOL 10 and borrow USDC 250 kept as separate lines, duplicate
    // response merged into the one record with both provenance locators.
    let a1 = by_obligation("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT");
    assert_eq!(a1.group, PageGroup::Borrowing);
    let a1_values: BTreeSet<(Direction, String, String)> = a1
        .observations
        .iter()
        .map(|obs| {
            (
                obs.line.as_ref().unwrap().direction,
                obs.line.as_ref().unwrap().mint.0.clone(),
                match &obs.value {
                    ObservationValue::Decimal(value) => value.as_str().to_string(),
                    other => panic!("unexpected value {other:?}"),
                },
            )
        })
        .collect();
    assert_eq!(a1_values.len(), 2);
    assert!(a1_values.iter().any(|(direction, mint, amount)| {
        *direction == Direction::Deposit
            && mint == "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK"
            && amount == "10"
    }));
    assert!(a1_values.iter().any(|(direction, mint, amount)| {
        *direction == Direction::Borrow
            && mint == "2Yp9s1Anx9zSri2UZCFDPDCKvXHbB5WgP2oxgrc6dZXf"
            && amount == "250"
    }));
    let a1_locators: BTreeSet<&str> = a1
        .observations
        .iter()
        .flat_map(|obs| {
            std::iter::once(obs.source.locator.as_str()).chain(
                obs.corroborating_sources
                    .iter()
                    .map(|source| source.locator.as_str()),
            )
        })
        .collect();
    assert_eq!(
        a1_locators,
        BTreeSet::from([
            "synthetic_wallet_a/page1/A1",
            "synthetic_wallet_a/page1/A1_duplicate",
        ])
    );

    // A2: pure deposit kept, never netted with A1 borrow.
    let a2 = by_obligation("jwV7SyvqCSrVcKibYvurCCWr7DUmT7yRYPmY9QwvrGo");
    assert_eq!(a2.observations.len(), 1);
    assert_eq!(
        a2.observations[0].line.as_ref().unwrap().direction,
        Direction::Deposit
    );
    assert_eq!(
        a2.observations[0].line.as_ref().unwrap().mint.0,
        "2Yp9s1Anx9zSri2UZCFDPDCKvXHbB5WgP2oxgrc6dZXf"
    );
    assert_eq!(
        a2.observations[0].value,
        ObservationValue::Decimal(ExactDecimal::parse("500").unwrap())
    );

    // A3: second page, halted new deposits, multi-asset deposit and borrow.
    let a3 = by_obligation("oqtkwi1j2wZuJSh74CMk7wk77nFUQDt1Qhf3Liweew9");
    assert_eq!(a3.group, PageGroup::Leverage);
    assert_eq!(a3.observations.len(), 3);
    assert!(a3.observations.iter().any(|obs| {
        obs.line.as_ref().unwrap().direction == Direction::Borrow
            && obs.value == ObservationValue::Decimal(ExactDecimal::parse("0.5").unwrap())
    }));

    // Other-wallet and empty-account records never appear.
    assert!(
        result
            .records
            .iter()
            .all(|record| record.key.wallet == wallet_a)
    );
    assert_eq!(
        result.records.len(),
        3,
        "empty account with no lines cannot create a position"
    );

    // Groups: one record in Borrowing, Multiply and Leverage, all complete.
    assert_eq!(result.groups.len(), 3);
    for group in &result.groups {
        assert_eq!(group.records.len(), 1);
        assert_eq!(group.position_count, Some(1));
    }
    assert_eq!(result.groups[0].label, "Borrowing");
    assert_eq!(result.groups[1].label, "Multiply");
    assert_eq!(result.groups[2].label, "Leverage");

    // Permutation property: reverse, rotate and swap orders all reconcile to
    // exactly the same records, provenance and grouping.
    let mut reversed = dataset.clone();
    reversed.observations.reverse();
    assert_eq!(reconcile(&reversed), result);

    let mut rotated = dataset.clone();
    rotated.observations.rotate_left(3);
    rotated.sections.reverse();
    assert_eq!(reconcile(&rotated), result);

    let mut shuffled = dataset.clone();
    shuffled.observations.swap(0, 4);
    shuffled.observations.swap(1, 6);
    shuffled.observations.reverse();
    assert_eq!(reconcile(&shuffled), result);

    // The task-shaped entry point returns the same reconciliation.
    assert_eq!(
        reconcile_task(dataset.clone()),
        ProcessResult::Completed(result)
    );
}

#[test]
fn dual_source_same_content_dedups_and_conflicts_keep_both_observations() {
    let wallet = address(WALLET_A);
    let key_a = obligation_key(&wallet, EquityKind::Lending, "market-1", "obligation-a");
    let key_b = obligation_key(&wallet, EquityKind::Lending, "market-1", "obligation-b");
    let mint_a = "2Yp9s1Anx9zSri2UZCFDPDCKvXHbB5WgP2oxgrc6dZXf";
    let mint_b = "2ciZWVtsqzVAGQ9T4hWfH8wZBXrMt2caxu7rC3v6MNC1";
    let line_a = asset_line(Direction::Deposit, "reserve-a", mint_a);
    let line_b = asset_line(Direction::Deposit, "reserve-b", mint_b);

    let portfolio_obs = observation(
        key_a.clone(),
        Some(line_a.clone()),
        "borrowing.deposit_quantity",
        "10",
        Unit::TokenAmount(6),
        SourceOrigin::PortfolioApi,
        "portfolio:lending:row0",
        100,
    );
    let klend_same = observation(
        key_a.clone(),
        Some(line_a.clone()),
        "borrowing.deposit_quantity",
        "10",
        Unit::TokenAmount(6),
        SourceOrigin::KlendProgram,
        "klend:scan:account-a",
        100,
    );
    let same_name_other_mint = observation(
        key_b.clone(),
        Some(line_b.clone()),
        "borrowing.deposit_quantity",
        "10",
        Unit::TokenAmount(6),
        SourceOrigin::PortfolioApi,
        "portfolio:lending:row1",
        100,
    );

    let mut dataset = empty_dataset(target_for(&wallet, Network::MainnetBeta));
    dataset.observations = vec![
        portfolio_obs.clone(),
        klend_same.clone(),
        same_name_other_mint.clone(),
    ];
    dataset.sections = vec![section_evidence(PortfolioSection::Lending, 100)];

    let result = reconcile(&dataset);
    assert_eq!(
        result.records.len(),
        2,
        "same name different mint stays separate"
    );
    assert_eq!(result.conflicts, vec![]);
    assert_eq!(result.issues, vec![]);

    let record_a = result
        .records
        .iter()
        .find(|record| record.key == key_a)
        .unwrap();
    assert_eq!(
        record_a.observations.len(),
        1,
        "equal values collapse to one observation carrying every source"
    );
    let origins: BTreeSet<String> = record_a
        .observations
        .iter()
        .flat_map(|obs| {
            std::iter::once(obs.source.origin)
                .chain(obs.corroborating_sources.iter().map(|source| source.origin))
        })
        .map(|origin| format!("{origin:?}"))
        .collect();
    assert_eq!(
        origins,
        BTreeSet::from([
            format!("{:?}", SourceOrigin::PortfolioApi),
            format!("{:?}", SourceOrigin::KlendProgram),
        ])
    );
    assert_eq!(
        record_a.observations[0].corroborating_sources.len(),
        1,
        "primary source is excluded from corroborating_sources"
    );
    let primary = &record_a.observations[0].source;
    assert!(
        !record_a.observations[0]
            .corroborating_sources
            .contains(primary),
        "primary source is not duplicated inside corroborating_sources"
    );

    let record_b = result
        .records
        .iter()
        .find(|record| record.key == key_b)
        .unwrap();
    assert_eq!(
        record_b.observations[0].line.as_ref().unwrap().mint.0,
        mint_b
    );
    assert_ne!(mint_a, mint_b);

    // Conflicting value for the same key/line/field: both kept and flagged.
    let klend_conflict = observation(
        key_a.clone(),
        Some(line_a.clone()),
        "borrowing.deposit_quantity",
        "11",
        Unit::TokenAmount(6),
        SourceOrigin::MetricsApi,
        "metrics:valuation:row0",
        100,
    );
    let mut conflicted = dataset.clone();
    conflicted.observations.push(klend_conflict.clone());
    let result_conflicted = reconcile(&conflicted);
    assert_eq!(result_conflicted.records.len(), 2);
    let record_a = result_conflicted
        .records
        .iter()
        .find(|record| record.key == key_a)
        .unwrap();
    assert_eq!(record_a.observations.len(), 2);
    assert!(
        record_a
            .observations
            .iter()
            .any(|obs| obs.value == ObservationValue::Decimal(ExactDecimal::parse("11").unwrap()))
    );
    assert!(
        record_a
            .observations
            .iter()
            .any(|obs| obs.value == ObservationValue::Decimal(ExactDecimal::parse("10").unwrap()))
    );
    assert!(!result_conflicted.conflicts.is_empty());
    assert!(
        result_conflicted
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::ConflictingObservation && !issue.retryable)
    );
    assert!(result_conflicted.issues.iter().any(|issue| {
        issue.code == IssueCode::ConflictingObservation
            && issue
                .affected
                .contains(&AffectedItem::Position(key_a.clone()))
            && issue.affected.contains(&AffectedItem::Field(FieldId::new(
                "borrowing.deposit_quantity",
            )))
    }));

    let mut reversed = conflicted.clone();
    reversed.observations.reverse();
    assert_eq!(reconcile(&reversed), result_conflicted);
}

#[test]
fn exact_tiny_nonzero_true_zero_and_missing_stay_distinct() {
    let wallet = address(WALLET_A);
    let key = obligation_key(&wallet, EquityKind::Lending, "market-1", "obligation-1");
    let reserve = "reserve-1";
    let mint = "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK";

    let tiny = observation(
        key.clone(),
        Some(asset_line(Direction::Deposit, reserve, mint)),
        "borrowing.deposit_quantity",
        "0.000000001",
        Unit::TokenAmount(9),
        SourceOrigin::KlendProgram,
        "klend:tiny",
        200,
    );
    let zero = observation(
        key.clone(),
        Some(asset_line(Direction::Borrow, reserve, mint)),
        "borrowing.borrow_quantity",
        "0",
        Unit::TokenAmount(9),
        SourceOrigin::KlendProgram,
        "klend:zero",
        200,
    );
    let mut missing_usd = observation(
        key.clone(),
        Some(asset_line(Direction::Deposit, reserve, mint)),
        "borrowing.deposit_usd",
        "0",
        Unit::Usd,
        SourceOrigin::PortfolioApi,
        "portfolio:price-missing",
        200,
    );
    missing_usd.value = ObservationValue::Missing(MissingReason::PriceUnavailable);

    let vault_key = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet.clone(),
        kind: EquityKind::Earn,
        subject: PositionSubject::Vault(VaultLocator {
            vault: AccountId::new("vault-1"),
            product_label: Some("SOL Vault".to_string()),
        }),
    };
    let mut null_usd = observation(
        vault_key,
        Some(AssetLine {
            direction: Direction::Share,
            reserve: None,
            mint: MintId(mint.to_string()),
        }),
        "earn.balance_usd",
        "0",
        Unit::Usd,
        SourceOrigin::PortfolioApi,
        "portfolio:source-null",
        200,
    );
    null_usd.value = ObservationValue::Null;

    let mut dataset = empty_dataset(target_for(&wallet, Network::MainnetBeta));
    dataset.observations = vec![tiny, zero, missing_usd, null_usd];

    let result = reconcile(&dataset);
    let record = result
        .records
        .iter()
        .find(|record| record.key == key)
        .unwrap();

    let tiny_value = record
        .observations
        .iter()
        .find(|obs| {
            obs.line.as_ref().unwrap().direction == Direction::Deposit
                && obs.field.as_str() == "borrowing.deposit_quantity"
        })
        .unwrap();
    assert_eq!(
        tiny_value.value,
        ObservationValue::Decimal(ExactDecimal::parse("0.000000001").unwrap())
    );
    assert_ne!(
        tiny_value.value,
        ObservationValue::Decimal(ExactDecimal::parse("0").unwrap())
    );

    let zero_value = record
        .observations
        .iter()
        .find(|obs| obs.field.as_str() == "borrowing.borrow_quantity")
        .unwrap();
    assert_eq!(
        zero_value.value,
        ObservationValue::Decimal(ExactDecimal::parse("0").unwrap())
    );

    let missing_value = record
        .observations
        .iter()
        .find(|obs| obs.field.as_str() == "borrowing.deposit_usd")
        .unwrap();
    assert_eq!(
        missing_value.value,
        ObservationValue::Missing(MissingReason::PriceUnavailable)
    );
    assert!(result.issues.iter().any(|issue| {
        issue.code == IssueCode::PriceUnavailable
            && issue
                .affected
                .contains(&AffectedItem::Field(FieldId::new("borrowing.deposit_usd")))
    }));

    let null_record = result
        .records
        .iter()
        .find(|record| record.group == PageGroup::Earn)
        .unwrap();
    assert_eq!(null_record.observations[0].value, ObservationValue::Null);
}

#[test]
fn vault_and_strategy_underlying_borrows_are_not_direct_user_liabilities() {
    let wallet = address(WALLET_A);
    let mint = "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK";
    let reserve = "reserve-1";

    let earn_key = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet.clone(),
        kind: EquityKind::Earn,
        subject: PositionSubject::Vault(VaultLocator {
            vault: AccountId::new("vault-earn"),
            product_label: Some("Earn Vault".to_string()),
        }),
    };
    let private_credit_key = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet.clone(),
        kind: EquityKind::PrivateCredit,
        subject: PositionSubject::Vault(VaultLocator {
            vault: AccountId::new("vault-credit"),
            product_label: Some("Private Credit".to_string()),
        }),
    };
    let liquidity_key = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet.clone(),
        kind: EquityKind::Liquidity,
        subject: PositionSubject::Strategy(StrategyLocator {
            strategy: AccountId::new("strategy-1"),
            share_mint: MintId(mint.to_string()),
        }),
    };

    let share_line = AssetLine {
        direction: Direction::Share,
        reserve: None,
        mint: MintId(mint.to_string()),
    };
    let borrow_line = asset_line(Direction::Borrow, reserve, mint);

    let mut dataset = empty_dataset(target_for(&wallet, Network::MainnetBeta));
    dataset.observations = vec![
        // Earn vault share plus its underlying protocol borrow.
        observation(
            earn_key.clone(),
            Some(share_line.clone()),
            "earn.balance_token",
            "10",
            Unit::TokenAmount(9),
            SourceOrigin::PortfolioApi,
            "portfolio:earn",
            300,
        ),
        observation(
            earn_key.clone(),
            Some(borrow_line.clone()),
            "borrowing.borrow_quantity",
            "500",
            Unit::TokenAmount(9),
            SourceOrigin::PortfolioApi,
            "portfolio:earn-underlying-borrow",
            300,
        ),
        // Private credit vault underlying loan.
        observation(
            private_credit_key.clone(),
            Some(share_line.clone()),
            "private_credit.share_quantity",
            "5",
            Unit::TokenAmount(9),
            SourceOrigin::PortfolioApi,
            "portfolio:private-credit",
            300,
        ),
        observation(
            private_credit_key.clone(),
            Some(borrow_line.clone()),
            "borrowing.borrow_quantity",
            "7",
            Unit::TokenAmount(9),
            SourceOrigin::PortfolioApi,
            "portfolio:private-credit-loan",
            300,
        ),
        // Liquidity strategy composition: token A/B are not extra positions.
        observation(
            liquidity_key.clone(),
            Some(share_line),
            "liquidity.share_quantity",
            "5",
            Unit::TokenAmount(9),
            SourceOrigin::PortfolioApi,
            "portfolio:liquidity-share",
            300,
        ),
        observation(
            liquidity_key.clone(),
            Some(asset_line(Direction::TokenA, reserve, mint)),
            "liquidity.token_a",
            "1",
            Unit::TokenAmount(9),
            SourceOrigin::PortfolioApi,
            "portfolio:liquidity-a",
            300,
        ),
        observation(
            liquidity_key.clone(),
            Some(asset_line(Direction::TokenB, reserve, mint)),
            "liquidity.token_b",
            "2",
            Unit::TokenAmount(9),
            SourceOrigin::PortfolioApi,
            "portfolio:liquidity-b",
            300,
        ),
        observation(
            liquidity_key.clone(),
            Some(borrow_line),
            "borrowing.borrow_quantity",
            "9",
            Unit::TokenAmount(9),
            SourceOrigin::PortfolioApi,
            "portfolio:liquidity-underlying-borrow",
            300,
        ),
    ];

    let result = reconcile(&dataset);
    assert_eq!(result.records.len(), 3, "one record per vault/strategy key");
    assert!(
        result
            .records
            .iter()
            .all(|record| record.group != PageGroup::Borrowing),
        "underlying borrows never create a direct Borrowing position"
    );
    assert!(
        result
            .records
            .iter()
            .flat_map(|record| record.observations.iter())
            .all(|obs| obs
                .line
                .as_ref()
                .is_none_or(|line| line.direction != Direction::Borrow))
    );
    assert!(
        result
            .records
            .iter()
            .flat_map(|record| record.observations.iter())
            .all(|obs| obs.field.as_str() != "borrowing.borrow_quantity")
    );

    let earn = result
        .records
        .iter()
        .find(|record| record.key == earn_key)
        .unwrap();
    assert_eq!(earn.group, PageGroup::Earn);
    assert_eq!(earn.observations.len(), 1);

    let credit = result
        .records
        .iter()
        .find(|record| record.key == private_credit_key)
        .unwrap();
    assert_eq!(credit.group, PageGroup::PrivateCredit);
    assert_eq!(credit.observations.len(), 1);

    let liquidity = result
        .records
        .iter()
        .find(|record| record.key == liquidity_key)
        .unwrap();
    assert_eq!(liquidity.group, PageGroup::Liquidity);
    assert_eq!(
        liquidity.observations.len(),
        3,
        "share and token A/B composition stay in one position"
    );
}

#[test]
fn withdraw_tickets_and_staked_shares_never_merge_or_double_count() {
    let wallet = address(WALLET_A);
    let mint = "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK";
    let vault = AccountId::new("vault-shared");

    let vault_key = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet.clone(),
        kind: EquityKind::Earn,
        subject: PositionSubject::Vault(VaultLocator {
            vault: vault.clone(),
            product_label: Some("Shared Vault".to_string()),
        }),
    };
    let stake_key = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet.clone(),
        kind: EquityKind::Staking,
        subject: PositionSubject::Stake(StakeLocator {
            farm: AccountId::new("farm-1"),
            mint: MintId(mint.to_string()),
            sub_account: Some(AccountId::new("vault-shared")),
        }),
    };
    let ticket_key = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet.clone(),
        kind: EquityKind::WithdrawTicket,
        subject: PositionSubject::WithdrawTicket(TicketLocator {
            ticket: AccountId::new("ticket-1"),
            reserve: None,
            vault: None,
        }),
    };

    let share_line = AssetLine {
        direction: Direction::Share,
        reserve: None,
        mint: MintId(mint.to_string()),
    };
    let staked_line = AssetLine {
        direction: Direction::Staked,
        reserve: None,
        mint: MintId(mint.to_string()),
    };

    let mut ticket_id = observation(
        ticket_key.clone(),
        None,
        "withdraw_ticket.ticket_id",
        "0",
        Unit::Identifier,
        SourceOrigin::PortfolioApi,
        "portfolio:tickets",
        400,
    );
    ticket_id.value = ObservationValue::Text("ticket-1".to_string());
    let mut underlying = observation(
        ticket_key.clone(),
        None,
        "withdraw_ticket.underlying_quantity",
        "0",
        Unit::TokenAmount(6),
        SourceOrigin::PortfolioApi,
        "portfolio:tickets",
        400,
    );
    underlying.value = ObservationValue::Missing(MissingReason::Unavailable);
    let mut unlinked = observation(
        ticket_key.clone(),
        None,
        "withdraw_ticket.vault_or_unlinked",
        "0",
        Unit::Identifier,
        SourceOrigin::PortfolioApi,
        "portfolio:tickets",
        400,
    );
    unlinked.value = ObservationValue::Text("unlinked".to_string());
    let mut invalid = observation(
        ticket_key.clone(),
        None,
        "withdraw_ticket.invalid_flag",
        "0",
        Unit::Boolean,
        SourceOrigin::PortfolioApi,
        "portfolio:tickets",
        400,
    );
    invalid.value = ObservationValue::Boolean(true);

    let mut dataset = empty_dataset(target_for(&wallet, Network::MainnetBeta));
    dataset.observations = vec![
        // Vault share balance and the same shares already staked are kept as
        // separate records, never added back together.
        observation(
            vault_key.clone(),
            Some(share_line),
            "earn.balance_token",
            "10",
            Unit::TokenAmount(9),
            SourceOrigin::PortfolioApi,
            "portfolio:earn",
            400,
        ),
        observation(
            stake_key.clone(),
            Some(staked_line),
            "staking.staked_quantity",
            "10",
            Unit::TokenAmount(9),
            SourceOrigin::PortfolioApi,
            "portfolio:staking",
            400,
        ),
        ticket_id,
        observation(
            ticket_key.clone(),
            None,
            "withdraw_ticket.remaining_shares",
            "0",
            Unit::TokenAmount(6),
            SourceOrigin::PortfolioApi,
            "portfolio:tickets",
            400,
        ),
        underlying,
        unlinked,
        invalid,
    ];
    let mut ticket_section = section_evidence(PortfolioSection::WithdrawTickets, 400);
    ticket_section.stream_held = true;
    ticket_section.issue = Some(Issue {
        code: IssueCode::StreamHeld,
        affected: vec![AffectedItem::Section(PortfolioSection::WithdrawTickets)],
        reason: "withdraw ticket stream held".to_string(),
        next_step: "retry later".to_string(),
        retryable: true,
    });
    dataset.sections = vec![
        section_evidence(PortfolioSection::Earn, 400),
        section_evidence(PortfolioSection::Staking, 400),
        ticket_section,
    ];
    dataset.issues = vec![Issue {
        code: IssueCode::StreamHeld,
        affected: vec![AffectedItem::Section(PortfolioSection::WithdrawTickets)],
        reason: "withdraw ticket stream held".to_string(),
        next_step: "retry later".to_string(),
        retryable: true,
    }];

    let result = reconcile(&dataset);

    // Ticket exists as its own record even when vault share is zero.
    let ticket = result
        .records
        .iter()
        .find(|record| record.key == ticket_key)
        .unwrap();
    assert_eq!(ticket.group, PageGroup::WithdrawTickets);
    let remaining = ticket
        .observations
        .iter()
        .find(|obs| obs.field.as_str() == "withdraw_ticket.remaining_shares")
        .unwrap();
    assert_eq!(
        remaining.value,
        ObservationValue::Decimal(ExactDecimal::parse("0").unwrap()),
        "zero remaining shares is a real zero, not missing"
    );
    assert!(
        result
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::WithdrawTicketUnlinked)
    );
    assert!(
        result
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::WithdrawTicketExpired)
    );
    assert!(
        result
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::StreamHeld)
    );

    // Vault, staking and ticket are three distinct records, never summed.
    assert_eq!(result.records.len(), 3);
    let vault_records: Vec<&PositionRecord> = result
        .records
        .iter()
        .filter(|record| record.key == vault_key)
        .collect();
    assert_eq!(vault_records.len(), 1);
    assert!(
        result
            .records
            .iter()
            .flat_map(|record| record.observations.iter())
            .all(|obs| match &obs.value {
                ObservationValue::Decimal(value) => value.as_str() != "20",
                _ => true,
            }),
        "same shares in vault and staking are never added together"
    );
    let stake = result
        .records
        .iter()
        .find(|record| record.key == stake_key)
        .unwrap();
    assert_eq!(stake.group, PageGroup::Staking);
    assert_eq!(
        stake.observations[0].value,
        ObservationValue::Decimal(ExactDecimal::parse("10").unwrap())
    );

    // Stream-held withdraw ticket coverage prevents a complete-group count.
    let ticket_group = result
        .groups
        .iter()
        .find(|group| group.group == PageGroup::WithdrawTickets)
        .unwrap();
    assert_eq!(ticket_group.position_count, None);
    let earn_group = result
        .groups
        .iter()
        .find(|group| group.group == PageGroup::Earn)
        .unwrap();
    assert_eq!(earn_group.position_count, Some(1));
    assert_eq!(earn_group.records[0].key, vault_key);
    // Ticket record did not absorb the vault record.
    assert_ne!(ticket.key, vault_key);
}

#[test]
fn missing_unique_key_and_unknown_product_are_preserved_with_gaps() {
    let wallet = address(WALLET_A);
    let target = target_for(&wallet, Network::MainnetBeta);

    let key_without_unique_id = obligation_key(&wallet, EquityKind::Lending, "market-1", "");
    let mut missing_key_observation = observation(
        key_without_unique_id,
        Some(asset_line(
            Direction::Deposit,
            "reserve-1",
            "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
        )),
        "borrowing.deposit_quantity",
        "1",
        Unit::TokenAmount(9),
        SourceOrigin::PortfolioApi,
        "fixture:missing-row",
        500,
    );
    missing_key_observation.observed_at = Timestamp::from_millis(OBSERVED_AT);

    let unknown_key = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet.clone(),
        kind: EquityKind::Unknown,
        subject: PositionSubject::UnknownProduct(UnknownProductLocator {
            product_name: "Example Omni Position".to_string(),
            product_id: AccountId::new("3HnQy4daBH3Kp7cG1LJ52JSujvnvskoUkevGLNVFcU8B"),
        }),
    };
    let mut unknown_observation = observation(
        unknown_key.clone(),
        None,
        "unknown_product.name",
        "0",
        Unit::Text,
        SourceOrigin::PortfolioApi,
        "portfolio:unknown-product",
        500,
    );
    unknown_observation.value = ObservationValue::Text("Example Omni Position".to_string());

    let mut dataset = empty_dataset(target);
    dataset.observations = vec![missing_key_observation, unknown_observation];

    let result = reconcile(&dataset);
    assert_eq!(result.records.len(), 2);

    let missing_record = result
        .records
        .iter()
        .find(|record| {
            matches!(
                &record.key.subject,
                PositionSubject::UnknownProduct(locator)
                    if locator.product_id.as_str().contains("fixture:missing-row#row0")
            )
        })
        .expect("raw row preserved by source and row index");
    assert_eq!(missing_record.group, PageGroup::Supplemental);
    assert_eq!(missing_record.observations.len(), 1);
    assert!(
        result.issues.iter().any(|issue| {
            issue.code == IssueCode::MissingUniqueKey
                && issue
                    .affected
                    .contains(&AffectedItem::Position(missing_record.key.clone()))
                && issue.reason.contains("fixture:missing-row")
                && issue.reason.contains("raw row 0")
        }),
        "missing unique key is reported explicitly"
    );
    assert!(
        !result
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::UnknownProduct
                && issue
                    .affected
                    .contains(&AffectedItem::Position(missing_record.key.clone()))),
        "raw missing-key preservation is not mislabeled as a known unknown product"
    );

    let unknown_record = result
        .records
        .iter()
        .find(|record| record.key == unknown_key)
        .unwrap();
    assert_eq!(unknown_record.group, PageGroup::Supplemental);
    assert!(result.issues.iter().any(|issue| {
        issue.code == IssueCode::UnknownProduct
            && issue
                .affected
                .contains(&AffectedItem::Position(unknown_key.clone()))
            && issue.reason.contains("Example Omni Position")
            && issue
                .reason
                .contains("3HnQy4daBH3Kp7cG1LJ52JSujvnvskoUkevGLNVFcU8B")
    }));
}

#[test]
fn field_mapping_is_complete_pending_stays_explicit_and_unmapped_is_caught() {
    assert_eq!(validate_field_catalog(), vec![]);

    let catalog = cached_catalog();
    assert_eq!(catalog.fields.len(), field_catalog().fields.len());
    let map = source_map();
    let source_sections: BTreeSet<&str> = map
        .sections
        .iter()
        .map(|section| section.portfolio_section.as_str())
        .collect();
    for section in PortfolioSection::ALL {
        assert!(source_sections.contains(section.as_str()));
        let _ = group_for_section(*section);
    }
    assert_eq!(
        group_for_section(PortfolioSection::Lending),
        PageGroup::Borrowing
    );
    assert_eq!(
        group_for_section(PortfolioSection::WithdrawTickets),
        PageGroup::WithdrawTickets
    );
    assert_eq!(group_for_kind(EquityKind::Earn), PageGroup::Earn);
    assert_eq!(group_for_kind(EquityKind::Unknown), PageGroup::Supplemental);

    let mut pending_count = 0usize;
    for field in &catalog.fields {
        let id = FieldId::new(field.id.clone());
        assert!(is_field_mapped(&id), "{} must map to catalog", field.id);
        assert!(map_field(&id).is_some());
        let requirement = field_requirement(&id).expect("field requirement");
        assert!(!requirement.applies_when.trim().is_empty());
        assert!(!requirement.unit.trim().is_empty());
        if field.verification.status == "pending" {
            pending_count += 1;
            assert_eq!(
                requirement.verification,
                FieldRequirementStatus::PendingVerification,
                "{} must stay explicitly pending",
                field.id
            );
            assert!(
                catalog
                    .pending_verification
                    .iter()
                    .any(|pending| pending.field_id == field.id),
                "{} needs a pending_verification entry",
                field.id
            );
        }
    }
    assert!(pending_count > 0, "pending fields must remain visible");

    let verified = field_requirement(&FieldId::new("borrowing.deposit_quantity")).unwrap();
    assert_eq!(verified.verification, FieldRequirementStatus::Verified);

    assert!(unit_matches_catalog(
        &Unit::TokenAmount(9),
        "TokenAmount(decimals)"
    ));
    assert!(!unit_matches_catalog(&Unit::TokenAmount(9), "Usd"));
    assert!(unit_matches_catalog(&Unit::Ratio, "Ratio"));
    assert!(unit_matches_catalog(
        &Unit::Identifier,
        "PendingVerification"
    ));
    assert!(!unit_matches_catalog(&Unit::Text, "UnknownUnit"));

    // A mutation of one catalog row to an unmapped unit, source and group is
    // detected instead of silently accepted.
    let mut mutated: FieldContract = catalog.fields[0].clone();
    mutated.unit = "MysteryAmount".to_string();
    mutated.source.kind = "mystery_source".to_string();
    mutated.group = "MysteryGroup".to_string();
    let mutation_issues = validate_field_contract(&mutated);
    assert_eq!(
        mutation_issues
            .iter()
            .filter(|issue| issue.code == IssueCode::UnmappedField)
            .count(),
        3,
        "unmapped unit, source and group are each caught"
    );

    let wallet = address(WALLET_A);
    let key = obligation_key(&wallet, EquityKind::Lending, "market-1", "obligation-1");
    let line = asset_line(
        Direction::Deposit,
        "reserve-1",
        "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
    );
    let mut dataset = empty_dataset(target_for(&wallet, Network::MainnetBeta));
    dataset.observations = vec![observation(
        key.clone(),
        Some(line.clone()),
        "borrowing.deposit_quantity",
        "1",
        Unit::TokenAmount(9),
        SourceOrigin::KlendProgram,
        "klend:row0",
        600,
    )];
    assert_eq!(unmapped_fields(&dataset), vec![]);
    assert_eq!(unmapped_field_issues(&dataset), vec![]);

    // Adding an observation with an unmapped field must be caught, including
    // by the reconcile gap list, and the raw observation is not dropped.
    dataset.observations.push(observation(
        key.clone(),
        Some(line.clone()),
        "borrowing.unmapped_column",
        "1",
        Unit::TokenAmount(9),
        SourceOrigin::PortfolioApi,
        "portfolio:new-column",
        600,
    ));
    assert_eq!(
        unmapped_fields(&dataset),
        vec![FieldId::new("borrowing.unmapped_column")]
    );
    let mapping_issues = unmapped_field_issues(&dataset);
    assert!(
        mapping_issues
            .iter()
            .any(|issue| issue.code == IssueCode::UnmappedField)
    );
    let result = reconcile(&dataset);
    let record = result
        .records
        .iter()
        .find(|record| record.key == key)
        .unwrap();
    assert_eq!(
        record.observations.len(),
        2,
        "unmapped field kept, not dropped"
    );
    assert!(result.issues.iter().any(|issue| {
        issue.code == IssueCode::UnmappedField
            && issue.affected.contains(&AffectedItem::Field(FieldId::new(
                "borrowing.unmapped_column",
            )))
            && issue
                .affected
                .contains(&AffectedItem::Position(key.clone()))
    }));

    // Pending catalog field (earn.total_earned) remains visible as pending.
    let earn_key = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet.clone(),
        kind: EquityKind::Earn,
        subject: PositionSubject::Vault(VaultLocator {
            vault: AccountId::new("vault-1"),
            product_label: None,
        }),
    };
    let mut pending_dataset = empty_dataset(target_for(&wallet, Network::MainnetBeta));
    pending_dataset.observations = vec![observation(
        earn_key.clone(),
        Some(AssetLine {
            direction: Direction::Share,
            reserve: None,
            mint: MintId("2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK".to_string()),
        }),
        "earn.total_earned",
        "0.05",
        Unit::Text,
        SourceOrigin::PortfolioApi,
        "portfolio:vault-total-earned",
        600,
    )];
    let pending_result = reconcile(&pending_dataset);
    assert!(pending_result.issues.iter().any(|issue| {
        issue.code == IssueCode::PendingVerification
            && issue
                .affected
                .contains(&AffectedItem::Field(FieldId::new("earn.total_earned")))
            && issue
                .affected
                .contains(&AffectedItem::Position(earn_key.clone()))
    }));
}

#[test]
fn attribution_excludes_other_wallets_and_networks_and_group_counts_need_proof() {
    let wallet_a = address(WALLET_A);
    let wallet_b = address(WALLET_B);
    let target = target_for(&wallet_a, Network::MainnetBeta);

    let key_a = obligation_key(&wallet_a, EquityKind::Lending, "market-1", "obligation-a");
    let key_b = obligation_key(&wallet_b, EquityKind::Lending, "market-1", "obligation-b");
    let key_devnet = PositionKey::obligation(
        Network::Devnet,
        wallet_a.clone(),
        EquityKind::Lending,
        "market-1",
        "obligation-devnet",
    );
    let line = asset_line(
        Direction::Deposit,
        "reserve-1",
        "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
    );

    let mut dataset = empty_dataset(target);
    dataset.observations = vec![
        observation(
            key_a.clone(),
            Some(line.clone()),
            "borrowing.deposit_quantity",
            "10",
            Unit::TokenAmount(9),
            SourceOrigin::KlendProgram,
            "klend:a",
            700,
        ),
        observation(
            key_b.clone(),
            Some(line.clone()),
            "borrowing.deposit_quantity",
            "99",
            Unit::TokenAmount(9),
            SourceOrigin::KlendProgram,
            "klend:b",
            700,
        ),
        observation(
            key_devnet.clone(),
            Some(line.clone()),
            "borrowing.deposit_quantity",
            "77",
            Unit::TokenAmount(9),
            SourceOrigin::KlendProgram,
            "klend:devnet",
            700,
        ),
    ];
    dataset.sections = vec![section_evidence(PortfolioSection::Lending, 700)];
    // Field-level gap must not erase a proven position count.
    dataset.issues = vec![
        Issue {
            code: IssueCode::PriceUnavailable,
            affected: vec![
                AffectedItem::Position(key_a.clone()),
                AffectedItem::Field(FieldId::new("borrowing.deposit_usd")),
            ],
            reason: "price missing".to_string(),
            next_step: "retry price".to_string(),
            retryable: true,
        },
        Issue {
            code: IssueCode::DecodeFailure,
            affected: vec![AffectedItem::Position(key_b.clone())],
            reason: "other wallet decode failure".to_string(),
            next_step: "ignore for this target".to_string(),
            retryable: true,
        },
    ];
    // Dataset conflict for another wallet must also not leak into target.
    let other_conflict_obs = observation(
        key_b.clone(),
        Some(line.clone()),
        "borrowing.deposit_quantity",
        "98",
        Unit::TokenAmount(9),
        SourceOrigin::PortfolioApi,
        "portfolio:b",
        700,
    );
    dataset.conflicts = vec![ConflictingObservation {
        key: key_b.clone(),
        field: FieldId::new("borrowing.deposit_quantity"),
        first: dataset.observations[1].clone(),
        second: other_conflict_obs,
        reason: "other wallet disagreement".to_string(),
    }];

    let result = reconcile(&dataset);
    assert_eq!(result.records.len(), 1);
    assert_eq!(result.records[0].key, key_a);
    assert_eq!(result.records[0].key.wallet, wallet_a);
    assert_eq!(result.records[0].key.network, Network::MainnetBeta);
    assert_eq!(result.conflicts, vec![]);
    assert!(result.issues.iter().all(|issue| {
        !issue
            .affected
            .contains(&AffectedItem::Position(key_b.clone()))
    }));
    assert!(result.issues.iter().all(|issue| {
        !issue
            .affected
            .contains(&AffectedItem::Position(key_devnet.clone()))
    }));
    assert!(
        result
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::PriceUnavailable)
    );
    // Field-level price issue does not invalidate group count.
    let borrowing = result
        .groups
        .iter()
        .find(|group| group.group == PageGroup::Borrowing)
        .unwrap();
    assert_eq!(borrowing.label, "Borrowing");
    assert_eq!(borrowing.position_count, Some(1));
    assert!(
        result.records[0]
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::PriceUnavailable)
    );

    // A coverage break on the section hides the count while keeping records.
    let mut broken = dataset.clone();
    broken.sections[0].issue = Some(Issue {
        code: IssueCode::PaginationInterrupted,
        affected: vec![AffectedItem::Section(PortfolioSection::Lending)],
        reason: "pagination interrupted".to_string(),
        next_step: "retry".to_string(),
        retryable: true,
    });
    let broken_result = reconcile(&broken);
    let borrowing = broken_result
        .groups
        .iter()
        .find(|group| group.group == PageGroup::Borrowing)
        .unwrap();
    assert_eq!(borrowing.position_count, None);
    assert_eq!(borrowed_records_count(&broken_result), 1);
    assert!(broken_result.issues.iter().any(|issue| {
        issue.code == IssueCode::PaginationInterrupted
            && issue
                .affected
                .contains(&AffectedItem::Section(PortfolioSection::Lending))
    }));

    // Without section evidence the group is not proven complete either.
    let mut unproven = dataset.clone();
    unproven.sections.clear();
    let unproven_result = reconcile(&unproven);
    assert_eq!(unproven_result.groups[0].position_count, None);
    assert_eq!(unproven_result.records.len(), 1);
}

fn borrowed_records_count(result: &ReconciledPositions) -> usize {
    result.records.len()
}

#[test]
fn unit_matches_catalog_is_exhaustively_tabled() {
    let units = [
        Unit::TokenAmount(0),
        Unit::TokenAmount(9),
        Unit::Usd,
        Unit::Ratio,
        Unit::Percent,
        Unit::Count,
        Unit::Boolean,
        Unit::Text,
        Unit::Identifier,
        Unit::Slot,
        Unit::Timestamp,
        Unit::UnixMilliseconds,
    ];
    let catalog_units = [
        "TokenAmount(decimals)",
        "Usd",
        "Ratio",
        "Percent",
        "Count",
        "Boolean",
        "Text",
        "Identifier",
        "Slot",
        "Timestamp",
        "UnixMilliseconds",
        "PendingVerification",
    ];
    for unit in &units {
        for catalog in catalog_units {
            let expected = matches!(
                (unit, catalog),
                (Unit::TokenAmount(_), "TokenAmount(decimals)")
                    | (Unit::Usd, "Usd")
                    | (Unit::Ratio, "Ratio")
                    | (Unit::Percent, "Percent")
                    | (Unit::Count, "Count")
                    | (Unit::Boolean, "Boolean")
                    | (Unit::Text, "Text")
                    | (Unit::Identifier, "Identifier")
                    | (Unit::Slot, "Slot")
                    | (Unit::Timestamp, "Timestamp")
                    | (Unit::UnixMilliseconds, "UnixMilliseconds")
                    | (_, "PendingVerification")
            );
            assert_eq!(
                unit_matches_catalog(unit, catalog),
                expected,
                "{unit:?} vs catalog unit {catalog}"
            );
        }
        assert!(!unit_matches_catalog(unit, "UnknownUnit"));
    }
    for field in &field_catalog().fields {
        assert!(
            catalog_units.contains(&field.unit.as_str()),
            "catalog field {} uses a unit outside the exhaustive table: {}",
            field.id,
            field.unit
        );
    }
}

#[test]
fn page_groups_sections_and_labels_are_exhaustively_mapped() {
    let kinds = [
        (
            EquityKind::Lending,
            PageGroup::Borrowing,
            "Borrowing",
            "lending",
        ),
        (
            EquityKind::Multiply,
            PageGroup::Multiply,
            "Multiply",
            "multiply",
        ),
        (
            EquityKind::Leverage,
            PageGroup::Leverage,
            "Leverage",
            "leverage",
        ),
        (EquityKind::Earn, PageGroup::Earn, "Earn", "earn"),
        (
            EquityKind::PrivateCredit,
            PageGroup::PrivateCredit,
            "PrivateCredit",
            "private_credit",
        ),
        (
            EquityKind::Liquidity,
            PageGroup::Liquidity,
            "Liquidity",
            "liquidity",
        ),
        (
            EquityKind::Staking,
            PageGroup::Staking,
            "Staking",
            "staking",
        ),
        (
            EquityKind::WithdrawTicket,
            PageGroup::WithdrawTickets,
            "WithdrawTickets",
            "withdraw_ticket",
        ),
        (
            EquityKind::Unknown,
            PageGroup::Supplemental,
            "Supplemental",
            "unknown",
        ),
    ];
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
    ];
    for (kind, group, label, raw_kind) in kinds {
        assert_eq!(group_for_kind(kind), group);
        assert_eq!(group_label(group), label);
        assert_eq!(kind_label(kind), raw_kind);
    }
    for group in groups {
        let label = group_label(group);
        assert_eq!(page_group_from_str(label), Some(group));
        let sections = sections_for_group(group);
        if group == PageGroup::Supplemental {
            assert!(sections.is_empty());
        } else {
            assert!(
                !sections.is_empty(),
                "{group:?} must own a portfolio section"
            );
        }
        for section in sections {
            assert_eq!(group_for_section(section), group);
        }
    }
    assert_eq!(
        page_group_from_str("Private Credit"),
        Some(PageGroup::PrivateCredit)
    );
    assert_eq!(
        page_group_from_str("Withdraw Ticket"),
        Some(PageGroup::WithdrawTickets)
    );
    assert_eq!(page_group_from_str("NotAGroup"), None);

    let mut covered = Vec::new();
    for group in groups {
        for section in sections_for_group(group) {
            assert!(
                !covered.contains(&section),
                "section {section:?} mapped to multiple groups"
            );
            covered.push(section);
        }
    }
    assert_eq!(covered.len(), PortfolioSection::ALL.len());

    let wallet = address(WALLET_A);
    let known = obligation_key(&wallet, EquityKind::Lending, "market-1", "obligation-1");
    assert_eq!(group_for_key(&known), PageGroup::Borrowing);
    let unknown = PositionKey {
        network: Network::MainnetBeta,
        wallet,
        kind: EquityKind::Unknown,
        subject: PositionSubject::UnknownProduct(UnknownProductLocator {
            product_name: "Unknown".to_string(),
            product_id: AccountId::new("unknown-1"),
        }),
    };
    assert_eq!(group_for_key(&unknown), PageGroup::Supplemental);
}

#[test]
fn missing_reasons_and_issue_group_breaks_are_exhaustively_tabled() {
    let reasons = [
        (MissingReason::SourceNull, None),
        (MissingReason::FieldAbsent, None),
        (MissingReason::NotApplicable, None),
        (MissingReason::Unavailable, None),
        (
            MissingReason::PendingVerification,
            Some(IssueCode::PendingVerification),
        ),
        (MissingReason::Stale, Some(IssueCode::StaleData)),
        (
            MissingReason::PriceUnavailable,
            Some(IssueCode::PriceUnavailable),
        ),
        (
            MissingReason::RateUnavailable,
            Some(IssueCode::RateUnavailable),
        ),
        (MissingReason::StreamHeld, Some(IssueCode::StreamHeld)),
        (MissingReason::Unsupported, None),
        (MissingReason::UnknownPeriod, Some(IssueCode::PeriodUnknown)),
        (MissingReason::NotComputed, None),
        (
            MissingReason::TruncatedHistory,
            Some(IssueCode::PnlTruncated),
        ),
    ];
    let wallet = address(WALLET_A);
    let key = obligation_key(&wallet, EquityKind::Lending, "market-1", "obligation-1");
    let line = asset_line(
        Direction::Deposit,
        "reserve-1",
        "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
    );
    for (reason, expected) in reasons {
        assert_eq!(missing_reason_issue_code(reason), expected);
        let mut missing = observation(
            key.clone(),
            Some(line.clone()),
            "borrowing.deposit_quantity",
            "0",
            Unit::TokenAmount(9),
            SourceOrigin::KlendProgram,
            "klend:missing",
            100,
        );
        missing.value = ObservationValue::Missing(reason);
        let mut dataset = empty_dataset(target_for(&wallet, Network::MainnetBeta));
        dataset.observations = vec![missing];
        let result = reconcile(&dataset);
        match expected {
            Some(code) => assert!(
                result.issues.iter().any(|issue| issue.code == code),
                "missing reason {reason:?} must surface {code:?}"
            ),
            None => assert!(
                result.issues.is_empty(),
                "missing reason {reason:?} must not invent an issue: {:?}",
                result.issues
            ),
        }
    }

    let breaking = [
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
    let non_breaking = [
        IssueCode::UnknownProduct,
        IssueCode::RateUnavailable,
        IssueCode::PriceUnavailable,
        IssueCode::StaleData,
        IssueCode::ConflictingObservation,
        IssueCode::PnlTruncated,
        IssueCode::PeriodUnknown,
        IssueCode::Unbound,
        IssueCode::SettingUnreadable,
        IssueCode::SettingInvalidVersion,
        IssueCode::SettingCorrupt,
        IssueCode::WriteConflict,
        IssueCode::WriteNotSubmitted,
        IssueCode::WriteUncertain,
        IssueCode::PendingVerification,
        IssueCode::UnmappedField,
        IssueCode::InvalidInput,
        IssueCode::ContractViolation,
        IssueCode::WithdrawTicketUnlinked,
        IssueCode::WithdrawTicketExpired,
    ];
    for code in breaking {
        assert!(
            breaks_group_count(code),
            "{code:?} must break a group count"
        );
    }
    for code in non_breaking {
        assert!(
            !breaks_group_count(code),
            "{code:?} must preserve a group count"
        );
    }
}

#[test]
fn unique_key_and_underlying_borrow_rules_are_exhaustively_tabled() {
    let wallet = address(WALLET_A);
    let valid_keys = [
        obligation_key(&wallet, EquityKind::Lending, "market-1", "obligation-1"),
        PositionKey {
            network: Network::MainnetBeta,
            wallet: wallet.clone(),
            kind: EquityKind::Earn,
            subject: PositionSubject::Vault(VaultLocator {
                vault: AccountId::new("vault-1"),
                product_label: None,
            }),
        },
        PositionKey {
            network: Network::MainnetBeta,
            wallet: wallet.clone(),
            kind: EquityKind::Liquidity,
            subject: PositionSubject::Strategy(StrategyLocator {
                strategy: AccountId::new("strategy-1"),
                share_mint: MintId("mint-1".to_string()),
            }),
        },
        PositionKey {
            network: Network::MainnetBeta,
            wallet: wallet.clone(),
            kind: EquityKind::Staking,
            subject: PositionSubject::Stake(StakeLocator {
                farm: AccountId::new("farm-1"),
                mint: MintId("mint-1".to_string()),
                sub_account: None,
            }),
        },
        PositionKey {
            network: Network::MainnetBeta,
            wallet: wallet.clone(),
            kind: EquityKind::WithdrawTicket,
            subject: PositionSubject::WithdrawTicket(TicketLocator {
                ticket: AccountId::new("ticket-1"),
                reserve: None,
                vault: None,
            }),
        },
        PositionKey {
            network: Network::MainnetBeta,
            wallet: wallet.clone(),
            kind: EquityKind::Unknown,
            subject: PositionSubject::UnknownProduct(UnknownProductLocator {
                product_name: "Unknown".to_string(),
                product_id: AccountId::new("product-1"),
            }),
        },
    ];
    assert!(valid_keys.iter().all(has_unique_key));

    let blank_keys = [
        obligation_key(&wallet, EquityKind::Lending, "market-1", "  "),
        obligation_key(&wallet, EquityKind::Lending, "", "obligation-1"),
        PositionKey {
            network: Network::MainnetBeta,
            wallet: wallet.clone(),
            kind: EquityKind::Earn,
            subject: PositionSubject::Vault(VaultLocator {
                vault: AccountId::new(""),
                product_label: None,
            }),
        },
        PositionKey {
            network: Network::MainnetBeta,
            wallet: wallet.clone(),
            kind: EquityKind::Liquidity,
            subject: PositionSubject::Strategy(StrategyLocator {
                strategy: AccountId::new("strategy-1"),
                share_mint: MintId(" ".to_string()),
            }),
        },
        PositionKey {
            network: Network::MainnetBeta,
            wallet: wallet.clone(),
            kind: EquityKind::Staking,
            subject: PositionSubject::Stake(StakeLocator {
                farm: AccountId::new("farm-1"),
                mint: MintId(String::new()),
                sub_account: None,
            }),
        },
        PositionKey {
            network: Network::MainnetBeta,
            wallet: wallet.clone(),
            kind: EquityKind::WithdrawTicket,
            subject: PositionSubject::WithdrawTicket(TicketLocator {
                ticket: AccountId::new(""),
                reserve: None,
                vault: None,
            }),
        },
        PositionKey {
            network: Network::MainnetBeta,
            wallet: wallet.clone(),
            kind: EquityKind::Unknown,
            subject: PositionSubject::UnknownProduct(UnknownProductLocator {
                product_name: "Unknown".to_string(),
                product_id: AccountId::new(""),
            }),
        },
    ];
    assert!(blank_keys.iter().all(|key| !has_unique_key(key)));

    let base_observation = observation(
        valid_keys[0].clone(),
        Some(asset_line(
            Direction::Borrow,
            "reserve-1",
            "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
        )),
        "borrowing.deposit_quantity",
        "1",
        Unit::TokenAmount(9),
        SourceOrigin::KlendProgram,
        "klend:row0",
        100,
    );
    let vault_borrow = Observation {
        key: valid_keys[1].clone(),
        ..base_observation.clone()
    };
    let strategy_borrow = Observation {
        key: valid_keys[2].clone(),
        ..base_observation.clone()
    };
    let vault_deposit = Observation {
        key: valid_keys[1].clone(),
        line: Some(asset_line(
            Direction::Deposit,
            "reserve-1",
            "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
        )),
        field: FieldId::new("earn.balance_token"),
        ..base_observation.clone()
    };
    let vault_borrow_field = Observation {
        key: valid_keys[1].clone(),
        line: Some(asset_line(
            Direction::Deposit,
            "reserve-1",
            "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
        )),
        field: FieldId::new("borrowing.borrow_quantity"),
        ..base_observation.clone()
    };
    let obligation_borrow = base_observation.clone();

    assert!(is_underlying_borrow(&vault_borrow));
    assert!(is_underlying_borrow(&strategy_borrow));
    assert!(is_underlying_borrow(&vault_borrow_field));
    assert!(!is_underlying_borrow(&vault_deposit));
    assert!(!is_underlying_borrow(&obligation_borrow));
}

#[test]
fn same_obligation_across_klend_lending_and_portfolio_multiply_or_leverage_is_one_record() {
    let wallet = address(WALLET_A);
    let target = target_for(&wallet, Network::MainnetBeta);
    let mint = "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK";
    let line = asset_line(Direction::Deposit, "reserve-1", mint);

    let multiply_identity = ("market-multiply", "obligation-multiply");
    let leverage_identity = ("market-leverage", "obligation-leverage");
    let klend_multiply = obligation_key(
        &wallet,
        EquityKind::Lending,
        multiply_identity.0,
        multiply_identity.1,
    );
    let portfolio_multiply = obligation_key(
        &wallet,
        EquityKind::Multiply,
        multiply_identity.0,
        multiply_identity.1,
    );
    let klend_leverage = obligation_key(
        &wallet,
        EquityKind::Lending,
        leverage_identity.0,
        leverage_identity.1,
    );
    let portfolio_leverage = obligation_key(
        &wallet,
        EquityKind::Leverage,
        leverage_identity.0,
        leverage_identity.1,
    );

    let observations = vec![
        observation(
            klend_multiply.clone(),
            Some(line.clone()),
            "borrowing.deposit_quantity",
            "10",
            Unit::TokenAmount(9),
            SourceOrigin::KlendProgram,
            "klend:obligation-multiply",
            100,
        ),
        observation(
            portfolio_multiply.clone(),
            Some(line.clone()),
            "borrowing.deposit_quantity",
            "10",
            Unit::TokenAmount(9),
            SourceOrigin::PortfolioApi,
            "portfolio:multiply/row0",
            100,
        ),
        observation(
            portfolio_multiply.clone(),
            None,
            "multiply.net_value",
            "500",
            Unit::Usd,
            SourceOrigin::PortfolioApi,
            "portfolio:multiply/row0",
            100,
        ),
        observation(
            portfolio_multiply.clone(),
            None,
            "multiply.ltv",
            "0.5",
            Unit::Ratio,
            SourceOrigin::PortfolioApi,
            "portfolio:multiply/row0",
            100,
        ),
        observation(
            portfolio_multiply.clone(),
            None,
            "multiply.net_apy",
            "0.1",
            Unit::Ratio,
            SourceOrigin::PortfolioApi,
            "portfolio:multiply/row0",
            100,
        ),
        observation(
            klend_leverage.clone(),
            Some(line.clone()),
            "borrowing.deposit_quantity",
            "2",
            Unit::TokenAmount(9),
            SourceOrigin::KlendProgram,
            "klend:obligation-leverage",
            100,
        ),
        observation(
            portfolio_leverage.clone(),
            None,
            "leverage.net_value",
            "120",
            Unit::Usd,
            SourceOrigin::PortfolioApi,
            "portfolio:leverage/row0",
            100,
        ),
    ];

    let mut dataset = empty_dataset(target);
    dataset.observations = observations;
    dataset.sections = PortfolioSection::ALL
        .iter()
        .map(|section| section_evidence(*section, 100))
        .collect();

    let result = reconcile(&dataset);
    assert_eq!(result.records.len(), 2, "one record per obligation");
    assert!(result.conflicts.is_empty());
    assert!(result.issues.is_empty());

    let multiply = result
        .records
        .iter()
        .find(|record| {
            matches!(&record.key.subject, PositionSubject::Obligation(locator)
                if locator.market.0 == multiply_identity.0)
        })
        .unwrap();
    assert_eq!(multiply.key.kind, EquityKind::Multiply);
    assert_eq!(multiply.group, PageGroup::Multiply);
    assert!(
        multiply
            .observations
            .iter()
            .any(
                |observation| observation.field.as_str() == "multiply.net_value"
                    && observation.value
                        == ObservationValue::Decimal(ExactDecimal::parse("500").unwrap())
            )
    );
    assert!(
        multiply
            .observations
            .iter()
            .any(|observation| observation.field.as_str() == "multiply.ltv")
    );
    assert!(
        multiply
            .observations
            .iter()
            .any(|observation| observation.field.as_str() == "multiply.net_apy")
    );
    let quantities: Vec<&Observation> = multiply
        .observations
        .iter()
        .filter(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
        .collect();
    assert_eq!(
        quantities.len(),
        1,
        "equal KLend/Portfolio quantity collapses"
    );
    assert_eq!(
        quantities[0].value,
        ObservationValue::Decimal(ExactDecimal::parse("10").unwrap())
    );
    assert_eq!(
        quantities[0].corroborating_sources.len(),
        1,
        "both sources are preserved deterministically"
    );
    assert!(
        !quantities[0]
            .corroborating_sources
            .contains(&quantities[0].source)
    );

    let leverage = result
        .records
        .iter()
        .find(|record| {
            matches!(&record.key.subject, PositionSubject::Obligation(locator)
                if locator.market.0 == leverage_identity.0)
        })
        .unwrap();
    assert_eq!(leverage.key.kind, EquityKind::Leverage);
    assert_eq!(leverage.group, PageGroup::Leverage);
    assert!(
        leverage
            .observations
            .iter()
            .any(|observation| observation.field.as_str() == "leverage.net_value")
    );
    assert!(
        leverage
            .observations
            .iter()
            .any(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
    );
    let multiply_group = result
        .groups
        .iter()
        .find(|group| group.group == PageGroup::Multiply)
        .unwrap();
    assert_eq!(multiply_group.position_count, Some(1));
    let borrow_group = result
        .groups
        .iter()
        .find(|group| group.group == PageGroup::Borrowing);
    assert!(
        borrow_group.is_none(),
        "merged obligation is not duplicated"
    );
}

#[test]
fn pending_fields_do_not_false_conflict_and_same_name_different_mint_stays_separate() {
    let wallet = address(WALLET_A);
    let key = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet.clone(),
        kind: EquityKind::Earn,
        subject: PositionSubject::Vault(VaultLocator {
            vault: AccountId::new("vault-1"),
            product_label: None,
        }),
    };
    let share_line = AssetLine {
        direction: Direction::Share,
        reserve: None,
        mint: MintId("2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK".to_string()),
    };
    let mut first = observation(
        key.clone(),
        Some(share_line.clone()),
        "earn.total_earned",
        "1",
        Unit::Text,
        SourceOrigin::PortfolioApi,
        "portfolio:earn-total-earned",
        100,
    );
    first.value = ObservationValue::Text("1".to_string());
    let mut second = observation(
        key.clone(),
        Some(share_line),
        "earn.total_earned",
        "2",
        Unit::Text,
        SourceOrigin::MetricsApi,
        "metrics:earn-total-earned",
        100,
    );
    second.value = ObservationValue::Text("2".to_string());

    let obligation = obligation_key(&wallet, EquityKind::Lending, "market-1", "obligation-1");
    let mint_a = "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK";
    let mint_b = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
    let mint_obs_a = observation(
        obligation.clone(),
        Some(asset_line(Direction::Deposit, "reserve-a", mint_a)),
        "borrowing.deposit_quantity",
        "5",
        Unit::TokenAmount(6),
        SourceOrigin::KlendProgram,
        "klend:mint-a",
        100,
    );
    let mint_obs_b = observation(
        obligation.clone(),
        Some(asset_line(Direction::Deposit, "reserve-b", mint_b)),
        "borrowing.deposit_quantity",
        "5",
        Unit::TokenAmount(6),
        SourceOrigin::PortfolioApi,
        "portfolio:mint-b",
        100,
    );

    let mut dataset = empty_dataset(target_for(&wallet, Network::MainnetBeta));
    dataset.observations = vec![first, second, mint_obs_a, mint_obs_b];

    let result = reconcile(&dataset);
    assert!(
        result.conflicts.is_empty(),
        "pending fields never false-conflict"
    );
    assert!(result.issues.iter().any(|issue| {
        issue.code == IssueCode::PendingVerification
            && issue
                .affected
                .contains(&AffectedItem::Field(FieldId::new("earn.total_earned")))
    }));
    assert!(
        !result
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::ConflictingObservation)
    );
    let earn_record = result
        .records
        .iter()
        .find(|record| record.key == key)
        .unwrap();
    assert_eq!(
        earn_record.observations.len(),
        2,
        "both pending values kept"
    );
    let obligation_record = result
        .records
        .iter()
        .find(|record| record.key == obligation)
        .unwrap();
    let mints: BTreeSet<String> = obligation_record
        .observations
        .iter()
        .filter(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
        .map(|observation| observation.line.as_ref().unwrap().mint.0.clone())
        .collect();
    assert_eq!(
        mints,
        BTreeSet::from([mint_a.to_string(), mint_b.to_string()]),
        "same name/symbol different mint lines stay separate"
    );

    let attributed = super::attribute_query_dataset(&dataset, &field_catalog());
    assert!(
        attributed.conflicts.is_empty(),
        "query projection pending/different-line facts never false-conflict"
    );
}

#[test]
fn query_projection_normalizes_keys_and_preserves_query_ordering_and_foreign_issues() {
    let wallet_a = address(WALLET_A);
    let wallet_b = address(WALLET_B);
    let target = target_for(&wallet_a, Network::MainnetBeta);
    let lending = obligation_key(&wallet_a, EquityKind::Lending, "market-1", "obligation-1");
    let multiply = obligation_key(&wallet_a, EquityKind::Multiply, "market-1", "obligation-1");
    let foreign = obligation_key(&wallet_b, EquityKind::Lending, "market-1", "foreign-1");
    let line = asset_line(
        Direction::Deposit,
        "reserve-1",
        "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
    );

    let klend_obs = observation(
        lending.clone(),
        Some(line.clone()),
        "borrowing.deposit_quantity",
        "11",
        Unit::TokenAmount(9),
        SourceOrigin::KlendProgram,
        "klend:a",
        200,
    );
    let portfolio_obs = observation(
        multiply.clone(),
        Some(line.clone()),
        "borrowing.deposit_quantity",
        "10",
        Unit::TokenAmount(9),
        SourceOrigin::PortfolioApi,
        "portfolio:b",
        200,
    );
    let net_value = observation(
        multiply.clone(),
        None,
        "multiply.net_value",
        "500",
        Unit::Usd,
        SourceOrigin::PortfolioApi,
        "portfolio:z",
        200,
    );
    let foreign_obs = observation(
        foreign.clone(),
        Some(line.clone()),
        "borrowing.deposit_quantity",
        "99",
        Unit::TokenAmount(9),
        SourceOrigin::KlendProgram,
        "klend:foreign",
        200,
    );

    let conflict = ConflictingObservation {
        key: multiply.clone(),
        field: FieldId::new("borrowing.deposit_quantity"),
        first: portfolio_obs.clone(),
        second: klend_obs.clone(),
        reason: "sources disagree".to_string(),
    };
    let mut dataset = empty_dataset(target);
    dataset.observations = vec![
        portfolio_obs.clone(),
        foreign_obs.clone(),
        net_value.clone(),
        klend_obs.clone(),
    ];
    dataset.conflicts = vec![conflict.clone(), conflict];
    dataset.issues = vec![
        Issue {
            code: IssueCode::PriceUnavailable,
            affected: vec![
                AffectedItem::Position(lending.clone()),
                AffectedItem::Field(FieldId::new("multiply.net_value")),
            ],
            reason: "price missing".to_string(),
            next_step: "retry price".to_string(),
            retryable: true,
        },
        Issue {
            code: IssueCode::ContractViolation,
            affected: vec![AffectedItem::All],
            reason: "global".to_string(),
            next_step: "check contract".to_string(),
            retryable: false,
        },
    ];

    let attributed = super::attribute_query_dataset(&dataset, &field_catalog());
    assert_eq!(attributed.issues.len(), 2);
    assert_eq!(attributed.issues[0].code, IssueCode::PriceUnavailable);
    assert_eq!(
        attributed.issues[0].affected,
        vec![
            AffectedItem::Position(multiply.clone()),
            AffectedItem::Field(FieldId::new("multiply.net_value")),
        ],
        "query projection keeps incoming issue order and canonicalizes position keys"
    );
    assert_eq!(attributed.issues[1].code, IssueCode::ContractViolation);
    assert_eq!(attributed.foreign_issues.len(), 1);
    assert_eq!(attributed.foreign_issues[0].code, IssueCode::OwnerMismatch);
    assert_eq!(
        attributed.foreign_issues[0].affected,
        vec![AffectedItem::Position(foreign)]
    );

    assert!(
        attributed
            .observations
            .iter()
            .all(|observation| observation.key != lending),
        "cross-kind obligation keys canonicalize to the highest kind"
    );
    assert_eq!(
        attributed
            .observations
            .iter()
            .map(|observation| helper_query_observation_sort_key(observation))
            .collect::<Vec<_>>(),
        {
            let mut keys: Vec<_> = attributed
                .observations
                .iter()
                .map(helper_query_observation_sort_key)
                .collect();
            keys.sort();
            keys
        },
        "query projection returns input observations in the query ordering"
    );
    assert!(
        attributed
            .observations
            .iter()
            .all(|observation| observation.source == portfolio_obs.source
                || observation.source == net_value.source
                || observation.source == klend_obs.source),
        "original source refs stay untouched"
    );
    assert_eq!(
        attributed.conflicts.len(),
        2,
        "the incoming conflict and the detected conflict for the same disagreeing values are both preserved"
    );
    let detected = attributed
        .conflicts
        .iter()
        .find(|conflict| {
            conflict
                .reason
                .contains("disagree for the same key and line/field")
        })
        .expect("query projection detects the disagreeing merged observations");
    assert_eq!(detected.key, multiply);
    assert_eq!(detected.first.key, multiply);
    assert_eq!(detected.second.key, multiply);
    assert_eq!(detected.first.source.origin, SourceOrigin::KlendProgram);
    assert_eq!(detected.second.source.origin, SourceOrigin::PortfolioApi);
    assert!(detected.reason.contains("klend_program:klend:a"));
    assert!(detected.reason.contains("portfolio_api:portfolio:b"));
    let incoming = attributed
        .conflicts
        .iter()
        .find(|conflict| conflict.reason == "sources disagree")
        .expect("incoming conflict is preserved");
    assert_eq!(incoming.key, multiply);
    assert_eq!(incoming.first.key, multiply);
    assert_eq!(incoming.second.key, multiply);
}

#[test]
fn query_projection_merges_equal_observations_with_stable_sources_and_order() {
    let wallet_a = address(WALLET_A);
    let target = target_for(&wallet_a, Network::MainnetBeta);
    let key = obligation_key(&wallet_a, EquityKind::Lending, "market-1", "obligation-1");
    let line_a = asset_line(
        Direction::Deposit,
        "reserve-a",
        "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
    );
    let line_b = asset_line(
        Direction::Deposit,
        "reserve-b",
        "2Yp9s1Anx9zSri2UZCFDPDCKvXHbB5WgP2oxgrc6dZXf",
    );
    let portfolio = observation(
        key.clone(),
        Some(line_a.clone()),
        "borrowing.deposit_quantity",
        "10",
        Unit::TokenAmount(9),
        SourceOrigin::PortfolioApi,
        "portfolio:a",
        100,
    );
    let klend = observation(
        key.clone(),
        Some(line_a.clone()),
        "borrowing.deposit_quantity",
        "10",
        Unit::TokenAmount(9),
        SourceOrigin::KlendProgram,
        "klend:a",
        100,
    );
    let different_line = observation(
        key.clone(),
        Some(line_b),
        "borrowing.deposit_quantity",
        "10",
        Unit::TokenAmount(9),
        SourceOrigin::PortfolioApi,
        "portfolio:b",
        100,
    );
    let different_value = observation(
        key.clone(),
        Some(line_a),
        "borrowing.deposit_quantity",
        "11",
        Unit::TokenAmount(9),
        SourceOrigin::MetricsApi,
        "metrics:c",
        100,
    );

    let mut dataset = empty_dataset(target);
    dataset.observations = vec![
        portfolio.clone(),
        different_line.clone(),
        klend.clone(),
        different_value.clone(),
    ];
    let attributed = super::attribute_query_dataset(&dataset, &field_catalog());
    assert_eq!(
        attributed.observations.len(),
        3,
        "equal observations merge; different line/value stay separate"
    );
    let merged = attributed
        .observations
        .iter()
        .find(|observation| observation.source.origin == SourceOrigin::KlendProgram)
        .expect("merged observation keeps deterministic primary source");
    assert_eq!(merged.source.locator, "klend:a");
    assert_eq!(merged.corroborating_sources.len(), 1);
    assert_eq!(
        merged.corroborating_sources[0].origin,
        SourceOrigin::PortfolioApi
    );
    assert_eq!(merged.corroborating_sources[0].locator, "portfolio:a");
    assert!(
        !merged.corroborating_sources.contains(&merged.source),
        "primary source is excluded from corroborating_sources"
    );
    let sort_keys: Vec<_> = attributed
        .observations
        .iter()
        .map(helper_query_observation_sort_key)
        .collect();
    let mut sorted = sort_keys.clone();
    sorted.sort();
    assert_eq!(
        sort_keys, sorted,
        "merge result keeps the named query observation ordering"
    );

    let mut reversed = dataset;
    reversed.observations.reverse();
    assert_eq!(
        super::attribute_query_dataset(&reversed, &field_catalog()),
        attributed,
        "same-value merge is independent of input order"
    );

    assert_eq!(
        attributed.conflicts.len(),
        1,
        "distinct merged values on the same key/line/field become one detected conflict"
    );
    let conflict = &attributed.conflicts[0];
    assert_eq!(conflict.key, key);
    assert_eq!(conflict.field, FieldId::new("borrowing.deposit_quantity"));
    let conflict_values: BTreeSet<String> = [&conflict.first, &conflict.second]
        .iter()
        .filter_map(|observation| match &observation.value {
            ObservationValue::Decimal(value) => Some(value.as_str().to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(
        conflict_values,
        BTreeSet::from(["10".to_string(), "11".to_string()]),
        "both conflicting values are preserved"
    );
    assert_eq!(
        conflict.first.source.origin,
        SourceOrigin::KlendProgram,
        "conflict pair order follows the named query observation ordering"
    );
    assert_eq!(conflict.second.source.origin, SourceOrigin::MetricsApi);
    assert!(conflict.reason.contains("klend_program:klend:a"));
    assert!(conflict.reason.contains("metrics_api:metrics:c"));
}

fn helper_query_observation_sort_key(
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

#[test]
fn query_projection_answers_field_and_group_applicability_separately_from_gaps() {
    use uniclaviger_data::contracts::FieldApplicabilityStatus;

    let wallet_a = address(WALLET_A);
    let target = target_for(&wallet_a, Network::MainnetBeta);
    let lending = obligation_key(&wallet_a, EquityKind::Lending, "market-1", "obligation-1");
    let line = asset_line(
        Direction::Deposit,
        "reserve-1",
        "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK",
    );
    let mapped = observation(
        lending.clone(),
        Some(line.clone()),
        "borrowing.deposit_quantity",
        "10",
        Unit::TokenAmount(9),
        SourceOrigin::PortfolioApi,
        "portfolio:a",
        100,
    );
    let pending = observation(
        lending.clone(),
        Some(line.clone()),
        "earn.total_earned",
        "1",
        Unit::TokenAmount(9),
        SourceOrigin::MetricsApi,
        "metrics:a",
        100,
    );
    let unmapped = observation(
        lending.clone(),
        Some(line.clone()),
        "borrowing.unmapped_column",
        "2",
        Unit::TokenAmount(9),
        SourceOrigin::PortfolioApi,
        "portfolio:b",
        100,
    );
    let ticket = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet_a.clone(),
        kind: EquityKind::WithdrawTicket,
        subject: PositionSubject::WithdrawTicket(TicketLocator {
            ticket: AccountId::new("ticket-1"),
            reserve: Some(AccountId::new("reserve-1")),
            vault: Some(AccountId::new("vault-1")),
        }),
    };
    let ticket_obs = observation(
        ticket.clone(),
        None,
        "withdraw_ticket.status",
        "1",
        Unit::TokenAmount(9),
        SourceOrigin::PortfolioApi,
        "portfolio:ticket",
        100,
    );
    let unknown = PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet_a.clone(),
        kind: EquityKind::Unknown,
        subject: PositionSubject::UnknownProduct(UnknownProductLocator {
            product_name: "Mystery".to_string(),
            product_id: AccountId::new("unknown-1"),
        }),
    };
    let unknown_obs = observation(
        unknown.clone(),
        None,
        "borrowing.deposit_quantity",
        "1",
        Unit::TokenAmount(9),
        SourceOrigin::PortfolioApi,
        "portfolio:unknown",
        100,
    );

    let mut dataset = empty_dataset(target);
    dataset.observations = vec![mapped, pending.clone(), unmapped, ticket_obs, unknown_obs];
    dataset.issues = vec![Issue {
        code: IssueCode::StaleData,
        affected: vec![AffectedItem::Position(lending.clone())],
        reason: "stale".to_string(),
        next_step: "retry".to_string(),
        retryable: true,
    }];

    let attributed = super::attribute_query_dataset(&dataset, &field_catalog());
    assert_eq!(
        attributed.issues.len(),
        1,
        "catalog applicability facts must not be folded into query gap issues: {:?}",
        attributed.issues
    );
    assert!(
        !attributed
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::UnmappedField
                || issue.code == IssueCode::PendingVerification)
    );

    let status_for = |field: &str| {
        attributed
            .field_applicability
            .observation_fields
            .iter()
            .find(|fact| fact.field.as_str() == field)
            .map(|fact| fact.status.clone())
            .expect("observation field applicability fact")
    };
    assert_eq!(
        status_for("borrowing.deposit_quantity"),
        FieldApplicabilityStatus::Mapped
    );
    match status_for("earn.total_earned") {
        FieldApplicabilityStatus::Pending { reason } => {
            assert!(!reason.trim().is_empty())
        }
        other => panic!("pending catalog field must answer Pending, got {other:?}"),
    }
    assert_eq!(
        status_for("borrowing.unmapped_column"),
        FieldApplicabilityStatus::Unmapped
    );

    let positions = &attributed.field_applicability.positions;
    let lending_fact = positions
        .iter()
        .find(|fact| fact.key == lending)
        .expect("lending position applicability");
    assert_eq!(lending_fact.group, PageGroup::Borrowing);
    assert!(
        lending_fact
            .fields
            .contains(&FieldId::new("borrowing.deposit_quantity"))
    );
    assert!(
        lending_fact
            .fields
            .contains(&FieldId::new("borrowing.unmapped_column"))
    );
    assert_eq!(lending_fact.accounts, vec![AccountId::new("obligation-1")]);
    assert!(!lending_fact.unknown_product);

    let ticket_fact = positions
        .iter()
        .find(|fact| fact.key == ticket)
        .expect("withdraw ticket applicability");
    assert_eq!(ticket_fact.group, PageGroup::WithdrawTickets);
    assert_eq!(
        ticket_fact.accounts,
        vec![AccountId::new("ticket-1")],
        "query projection keeps the query-specific withdraw-ticket account applicability"
    );
    let unknown_fact = positions
        .iter()
        .find(|fact| fact.key == unknown)
        .expect("unknown product applicability");
    assert_eq!(unknown_fact.group, PageGroup::Supplemental);
    assert!(unknown_fact.unknown_product);

    let groups = &attributed.field_applicability.groups;
    assert_eq!(groups.len(), 9);
    let borrowing = groups
        .iter()
        .find(|fact| fact.group == PageGroup::Borrowing)
        .expect("borrowing group applicability");
    assert_eq!(borrowing.label, "Borrowing");
    assert_eq!(borrowing.sections, vec![PortfolioSection::Lending]);
    assert!(borrowing.obligation);
    let supplemental = groups
        .iter()
        .find(|fact| fact.group == PageGroup::Supplemental)
        .expect("supplemental group applicability");
    assert!(supplemental.sections.is_empty());
    assert!(!supplemental.obligation);
    assert!(
        attributed
            .field_applicability
            .group_breaking_issue_codes
            .contains(&IssueCode::MissingSection)
    );
    assert!(
        !attributed
            .field_applicability
            .group_breaking_issue_codes
            .contains(&IssueCode::UnmappedField)
    );
    // The pending observation is still kept on the attributed dataset; query
    // sealing projects its field applicability status into the existing gap.
    assert!(
        attributed
            .observations
            .iter()
            .any(|observation| observation.key == pending.key)
    );
}

#[test]
fn reconcile_attribution_flow_is_closed_and_rejects_illegal_events() {
    use super::reconcile_attribution_flow::{Event, State};
    assert_eq!(
        uniclaviger_kernel::validate_machine(&super::reconcile_attribution_flow::SPEC),
        Ok(())
    );
    assert!(super::reconcile_attribution_flow::SPEC.open.is_empty());
    assert_eq!(
        State::Requested.step(Event::Start),
        Some(State::Attributing)
    );
    assert_eq!(
        State::Attributing.step(Event::AttributedAnswer),
        Some(State::Attributed)
    );
    for (state, event) in [
        (State::Requested, Event::AttributedAnswer),
        (State::Attributing, Event::Start),
        (State::Attributed, Event::Start),
        (State::Attributed, Event::AttributedAnswer),
    ] {
        assert!(
            state.step(event).is_none(),
            "closed reconcile_attribution_flow must reject {state:?}/{event:?}"
        );
    }
}
