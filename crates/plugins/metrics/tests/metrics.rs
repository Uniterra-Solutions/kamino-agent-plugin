//! Offline tests for the metrics supplement read.
//!
//! All inputs are fixture-derived typed data; no network access is performed.

use std::fs;
use std::path::PathBuf;

use uniclaviger_data::contracts::{
    Currency, EvidenceOutcome, ExternalEvidence, FieldAnswer, FieldRequest, MetricsReadRequest,
    ObservationPeriod, PricingBasis, StopReason,
};
use uniclaviger_data::positions::{
    CONTRACT_VERSION, FieldCatalog, FieldContract, FieldSource, FieldVerification, PAGE_VERSION,
    REFERENCE_DATE,
};
use uniclaviger_data::shapes::*;
use uniclaviger_metrics::{
    MetricFact, MetricLookup, MetricQuality, MetricTable, MetricsReadTask, MetricsSource,
};

fn collect_metrics(
    request: MetricsReadRequest,
    source: &dyn MetricsSource,
) -> uniclaviger_metrics::MetricsCollection {
    MetricsReadTask::new(source, &field_catalog())
        .run(request)
        .collection
}

fn read_metrics(request: MetricsReadRequest, source: &dyn MetricsSource) -> ExternalEvidence {
    MetricsReadTask::new(source, &field_catalog())
        .run(request)
        .collection
        .evidence
}

fn exact_decimal_is_zero(value: &ExactDecimal) -> bool {
    value
        .as_str()
        .trim_start_matches('-')
        .chars()
        .all(|c| c == '0' || c == '.')
}

fn exact_decimal_is_negative(value: &ExactDecimal) -> bool {
    value.as_str().starts_with('-') && !exact_decimal_is_zero(value)
}

fn test_field_contract(id: &str, unit: &str, status: &str) -> FieldContract {
    FieldContract {
        id: id.to_string(),
        page_version: PAGE_VERSION.to_string(),
        group: "Test".to_string(),
        display_name: id.to_string(),
        applies_when: "test".to_string(),
        definition: "test".to_string(),
        unit: unit.to_string(),
        source: FieldSource {
            kind: "metrics_api".to_string(),
            endpoint: "test".to_string(),
            locator: "test".to_string(),
        },
        source_time: "test".to_string(),
        display_precision: "test".to_string(),
        missing_semantics: "test".to_string(),
        fixed_samples: vec!["test".to_string()],
        verification: FieldVerification {
            status: status.to_string(),
            source: "test".to_string(),
            note: "test".to_string(),
        },
    }
}

fn field_catalog() -> FieldCatalog {
    FieldCatalog {
        page_version: PAGE_VERSION.to_string(),
        contract_version: CONTRACT_VERSION.to_string(),
        reference_date: REFERENCE_DATE.to_string(),
        fields: [
            ("borrowing.applicable_yield", "Ratio", "verified"),
            (
                "borrowing.apr_apy_rewards",
                "PendingVerification",
                "pending",
            ),
            ("borrowing.deposit_usd", "Usd", "verified"),
            ("common.wallet", "Identifier", "verified"),
            ("earn.apy", "Ratio", "verified"),
            ("earn.balance_token", "TokenAmount(decimals)", "verified"),
            ("earn.balance_usd", "Usd", "verified"),
            ("earn.pnl_usd", "Usd", "verified"),
            ("earn.total_earned", "PendingVerification", "pending"),
            ("leverage.classification", "Text", "verified"),
            ("liquidity.rewards_apy", "Ratio", "verified"),
            ("liquidity.strategy_pnl", "Usd", "verified"),
            ("liquidity.yield_rate", "Ratio", "verified"),
            ("multiply.leverage", "Ratio", "verified"),
            ("multiply.net_value", "Usd", "verified"),
            ("multiply.pnl", "Usd", "verified"),
            ("private_credit.product_label", "Text", "verified"),
            ("staking.farm", "Identifier", "verified"),
            ("unknown_product.name", "Text", "verified"),
            ("withdraw_ticket.ticket_id", "Identifier", "verified"),
        ]
        .into_iter()
        .map(|(id, unit, status)| test_field_contract(id, unit, status))
        .collect(),
        pending_verification: Vec::new(),
    }
}

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "CktdckSe6NPFRwUFEwx8GqKSsQnai7KhMdSeLKexrfz";
const MARKET: &str = "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq";
const OBLIGATION_A1: &str = "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT";
const OBLIGATION_A2: &str = "jwV7SyvqCSrVcKibYvurCCWr7DUmT7yRYPmY9QwvrGo";
const RESERVE: &str = "2M63RiFcaBhnuEY26tPQJUw7ALwr67d3etXXd5wWSctG";
const MINT_SOL: &str = "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK";
const VAULT: &str = "32AnP5jEbw4UBM8MyKEHSbTzhtXr3xPrRBgiKbFGjFUo";
const STRATEGY: &str = "365C2aTKVmZBb3FLUpVjLXDDxu6ckuVm13zbpnZGT499";

const READ_AT: i64 = 1_767_000_000_000;
const OBSERVED_AT: i64 = 1_767_000_000_500;
const DATA_TIME: i64 = 1_767_000_000_400;
const SLOT: u64 = 4_242;

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn target_for(wallet_text: &str, page_version: &str) -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-metrics-fixture".to_string()),
        scope: Scope::new("config-fixture", Network::MainnetBeta),
        wallet: wallet(wallet_text),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(READ_AT),
        page_version: PageVersion::new(page_version),
    }
}

fn target() -> QueryTarget {
    target_for(WALLET_A, PAGE_VERSION)
}

fn obligation_key(wallet_text: &str, kind: EquityKind, obligation: &str) -> PositionKey {
    PositionKey::obligation(
        Network::MainnetBeta,
        wallet(wallet_text),
        kind,
        MARKET,
        obligation,
    )
}

fn vault_key(wallet_text: &str, vault: &str) -> PositionKey {
    PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet(wallet_text),
        kind: EquityKind::Earn,
        subject: PositionSubject::Vault(VaultLocator {
            vault: AccountId::new(vault),
            product_label: None,
        }),
    }
}

fn strategy_key(wallet_text: &str, strategy: &str, share_mint: &str) -> PositionKey {
    PositionKey {
        network: Network::MainnetBeta,
        wallet: wallet(wallet_text),
        kind: EquityKind::Liquidity,
        subject: PositionSubject::Strategy(StrategyLocator {
            strategy: AccountId::new(strategy),
            share_mint: MintId(share_mint.to_string()),
        }),
    }
}

fn decimal(text: &str) -> ObservationValue {
    ObservationValue::Decimal(ExactDecimal::parse(text).unwrap())
}

fn basis(currency: Currency, period: ObservationPeriod) -> PricingBasis {
    PricingBasis { currency, period }
}

fn usd(period: ObservationPeriod) -> PricingBasis {
    basis(Currency::Usd, period)
}

fn request_for(
    target: &QueryTarget,
    key: PositionKey,
    fields: &[&str],
    pricing: PricingBasis,
) -> FieldRequest {
    FieldRequest {
        target: target.clone(),
        key,
        fields: fields
            .iter()
            .map(|field| FieldId::new((*field).to_string()))
            .collect(),
        pricing,
    }
}

fn fact(
    key: PositionKey,
    field: &str,
    value: ObservationValue,
    unit: Unit,
    pricing: PricingBasis,
    quality: MetricQuality,
) -> MetricFact {
    MetricFact {
        observation: Observation {
            key,
            line: Some(AssetLine {
                direction: Direction::Deposit,
                reserve: Some(AccountId::new(RESERVE)),
                mint: MintId(MINT_SOL.to_string()),
            }),
            field: FieldId::new(field),
            value,
            unit,
            source: SourceRef {
                origin: SourceOrigin::MetricsApi,
                locator: format!("fixture:{field}"),
            },
            observed_at: Timestamp::from_millis(OBSERVED_AT),
            data_time: Some(Timestamp::from_millis(DATA_TIME)),
            slot: Some(Slot(SLOT)),
            corroborating_sources: Vec::new(),
        },
        basis: pricing,
        quality,
    }
}

fn read_request(target: &QueryTarget, requests: Vec<FieldRequest>) -> MetricsReadRequest {
    MetricsReadRequest {
        target: target.clone(),
        requests,
    }
}

fn observation_for<'a>(evidence: &'a ExternalEvidence, field: &str) -> &'a Observation {
    evidence
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == field)
        .unwrap_or_else(|| panic!("missing observation for field {field}"))
}

fn issue_codes(evidence: &ExternalEvidence) -> Vec<IssueCode> {
    evidence.issues.iter().map(|issue| issue.code).collect()
}

fn issue_for_field<'a>(evidence: &'a ExternalEvidence, field: &str) -> &'a Issue {
    evidence
        .issues
        .iter()
        .find(|issue| {
            issue
                .affected
                .iter()
                .any(|affected| matches!(affected, AffectedItem::Field(id) if id.as_str() == field))
        })
        .unwrap_or_else(|| panic!("missing issue for field {field}"))
}

#[test]
fn known_pnl_yield_and_pricing_evidence_are_returned() {
    let target = target();
    let pnl_key = obligation_key(WALLET_A, EquityKind::Multiply, OBLIGATION_A2);
    let apy_key = vault_key(WALLET_A, VAULT);
    let mut table = MetricTable::new();
    table.insert(fact(
        pnl_key.clone(),
        "multiply.pnl",
        decimal("-125.50"),
        Unit::Usd,
        usd(ObservationPeriod::AllTime),
        MetricQuality::Complete,
    ));
    table.insert(fact(
        apy_key.clone(),
        "earn.apy",
        decimal("-0.0446"),
        Unit::Ratio,
        usd(ObservationPeriod::AllTime),
        MetricQuality::Complete,
    ));

    let request = read_request(
        &target,
        vec![
            request_for(
                &target,
                pnl_key.clone(),
                &["multiply.pnl"],
                usd(ObservationPeriod::AllTime),
            ),
            request_for(
                &target,
                apy_key.clone(),
                &["earn.apy"],
                usd(ObservationPeriod::AllTime),
            ),
        ],
    );
    let collection = collect_metrics(request, &table);

    assert_eq!(collection.answers.len(), 2);
    let pnl_answer = &collection.answers[0];
    assert_eq!(pnl_answer.key, pnl_key);
    assert_eq!(pnl_answer.requested_basis, usd(ObservationPeriod::AllTime));
    assert_eq!(
        pnl_answer.source_basis,
        Some(usd(ObservationPeriod::AllTime))
    );
    match &pnl_answer.answer {
        FieldAnswer::Known(observation) => {
            assert_eq!(observation.field.as_str(), "multiply.pnl");
            assert_eq!(observation.value, decimal("-125.50"));
            assert_eq!(observation.unit, Unit::Usd);
            assert_eq!(observation.key, pnl_key);
            assert_eq!(observation.source.locator, "fixture:multiply.pnl");
            assert_eq!(observation.observed_at, Timestamp::from_millis(OBSERVED_AT));
            assert_eq!(
                observation.data_time,
                Some(Timestamp::from_millis(DATA_TIME))
            );
            assert_eq!(observation.slot, Some(Slot(SLOT)));
        }
        other => panic!("unexpected P&L answer: {other:?}"),
    }

    let apy_answer = &collection.answers[1];
    assert_eq!(
        apy_answer.source_basis,
        Some(usd(ObservationPeriod::AllTime))
    );
    match &apy_answer.answer {
        FieldAnswer::Known(observation) => {
            assert_eq!(observation.unit, Unit::Ratio);
            assert_eq!(observation.value, decimal("-0.0446"));
            let raw = match &observation.value {
                ObservationValue::Decimal(raw) => raw,
                other => panic!("expected decimal ratio, got {other:?}"),
            };
            assert_eq!(raw.as_str(), "-0.0446");
        }
        other => panic!("unexpected APY answer: {other:?}"),
    }

    let evidence = &collection.evidence;
    assert_eq!(evidence.target, target);
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    assert_eq!(evidence.observed_at, Timestamp::from_millis(READ_AT));
    assert_eq!(
        evidence.slot_range,
        Some(SlotRange::new(Some(Slot(SLOT)), Some(Slot(SLOT))))
    );
    assert_eq!(evidence.source.origin, SourceOrigin::MetricsApi);
    assert!(
        issue_codes(evidence)
            .iter()
            .filter(|code| **code == IssueCode::PendingVerification)
            .count()
            == 0
    );
    assert_eq!(field_catalog().page_version, PAGE_VERSION);
    assert_eq!(evidence.observations.len(), 2);
}

#[test]
fn negative_zero_null_absent_and_unavailable_stay_distinct() {
    let target = target();
    let zero_key = obligation_key(WALLET_A, EquityKind::Multiply, OBLIGATION_A2);
    let negative_key = obligation_key(WALLET_A, EquityKind::Multiply, OBLIGATION_A1);
    let earn_key = vault_key(WALLET_A, VAULT);
    let price_key = obligation_key(WALLET_A, EquityKind::Lending, OBLIGATION_A1);
    let rate_key = obligation_key(WALLET_A, EquityKind::Lending, OBLIGATION_A2);
    let mut table = MetricTable::new();
    table.insert(fact(
        zero_key.clone(),
        "multiply.pnl",
        decimal("0"),
        Unit::Usd,
        usd(ObservationPeriod::AllTime),
        MetricQuality::Complete,
    ));
    table.insert(fact(
        negative_key.clone(),
        "multiply.pnl",
        decimal("-0.0446"),
        Unit::Usd,
        usd(ObservationPeriod::AllTime),
        MetricQuality::Complete,
    ));
    table.insert(fact(
        earn_key.clone(),
        "earn.pnl_usd",
        ObservationValue::Null,
        Unit::Usd,
        usd(ObservationPeriod::AllTime),
        MetricQuality::Complete,
    ));
    table.insert(fact(
        earn_key.clone(),
        "earn.total_earned",
        ObservationValue::Missing(MissingReason::FieldAbsent),
        Unit::Usd,
        usd(ObservationPeriod::AllTime),
        MetricQuality::Complete,
    ));
    table.insert(fact(
        price_key.clone(),
        "borrowing.deposit_usd",
        ObservationValue::Missing(MissingReason::PriceUnavailable),
        Unit::Usd,
        usd(ObservationPeriod::Unknown),
        MetricQuality::Complete,
    ));
    table.insert(fact(
        rate_key.clone(),
        "borrowing.applicable_yield",
        ObservationValue::Missing(MissingReason::RateUnavailable),
        Unit::Ratio,
        usd(ObservationPeriod::AllTime),
        MetricQuality::Complete,
    ));

    let request = read_request(
        &target,
        vec![
            request_for(
                &target,
                zero_key.clone(),
                &["multiply.pnl"],
                usd(ObservationPeriod::AllTime),
            ),
            request_for(
                &target,
                negative_key.clone(),
                &["multiply.pnl"],
                usd(ObservationPeriod::AllTime),
            ),
            request_for(
                &target,
                earn_key.clone(),
                &["earn.pnl_usd", "earn.total_earned"],
                usd(ObservationPeriod::AllTime),
            ),
            request_for(
                &target,
                price_key.clone(),
                &["borrowing.deposit_usd"],
                usd(ObservationPeriod::Unknown),
            ),
            request_for(
                &target,
                rate_key.clone(),
                &["borrowing.applicable_yield"],
                usd(ObservationPeriod::AllTime),
            ),
        ],
    );
    let collection = collect_metrics(request, &table);
    let evidence = &collection.evidence;

    let zero = observation_for(evidence, "multiply.pnl");
    assert_eq!(zero.key, zero_key);
    match &zero.value {
        ObservationValue::Decimal(value) => {
            assert!(exact_decimal_is_zero(value));
            assert!(!exact_decimal_is_negative(value));
            assert_eq!(value.as_str(), "0");
        }
        other => panic!("expected known zero, got {other:?}"),
    }

    let negative = evidence
        .observations
        .iter()
        .find(|observation| observation.key == negative_key)
        .unwrap();
    match &negative.value {
        ObservationValue::Decimal(value) => {
            assert!(exact_decimal_is_negative(value));
            assert!(!exact_decimal_is_zero(value));
            assert_eq!(value.as_str(), "-0.0446");
        }
        other => panic!("expected known negative, got {other:?}"),
    }

    assert_eq!(
        observation_for(evidence, "earn.pnl_usd").value,
        ObservationValue::Null
    );
    assert_eq!(
        observation_for(evidence, "earn.total_earned").value,
        ObservationValue::Missing(MissingReason::FieldAbsent)
    );
    assert_eq!(
        observation_for(evidence, "borrowing.deposit_usd").value,
        ObservationValue::Missing(MissingReason::PriceUnavailable)
    );
    assert_eq!(
        observation_for(evidence, "borrowing.applicable_yield").value,
        ObservationValue::Missing(MissingReason::RateUnavailable)
    );

    for field in [
        "earn.pnl_usd",
        "earn.total_earned",
        "borrowing.deposit_usd",
        "borrowing.applicable_yield",
    ] {
        let observation = observation_for(evidence, field);
        assert!(
            !matches!(&observation.value, ObservationValue::Decimal(value) if exact_decimal_is_zero(value))
        );
    }

    assert_eq!(
        issue_for_field(evidence, "borrowing.deposit_usd").code,
        IssueCode::PriceUnavailable
    );
    assert_eq!(
        issue_for_field(evidence, "borrowing.applicable_yield").code,
        IssueCode::RateUnavailable
    );
    assert!(
        !issue_codes(evidence)
            .iter()
            .any(|code| matches!(code, IssueCode::PnlTruncated | IssueCode::PeriodUnknown))
    );
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
}

#[test]
fn truncated_history_is_partial_and_never_zero() {
    let target = target();
    let multiply_key = obligation_key(WALLET_A, EquityKind::Multiply, OBLIGATION_A2);
    let earn_key = vault_key(WALLET_A, VAULT);
    let mut table = MetricTable::new();
    table.insert(fact(
        multiply_key.clone(),
        "multiply.pnl",
        decimal("42.5"),
        Unit::Usd,
        usd(ObservationPeriod::AllTime),
        MetricQuality::TruncatedHistory,
    ));
    table.insert(fact(
        earn_key.clone(),
        "earn.pnl_usd",
        ObservationValue::Missing(MissingReason::TruncatedHistory),
        Unit::Usd,
        usd(ObservationPeriod::AllTime),
        MetricQuality::Complete,
    ));

    let request = read_request(
        &target,
        vec![
            request_for(
                &target,
                multiply_key,
                &["multiply.pnl"],
                usd(ObservationPeriod::AllTime),
            ),
            request_for(
                &target,
                earn_key,
                &["earn.pnl_usd"],
                usd(ObservationPeriod::AllTime),
            ),
        ],
    );
    let collection = collect_metrics(request, &table);
    let evidence = &collection.evidence;

    let multiply_answer = &collection.answers[0];
    match &multiply_answer.answer {
        FieldAnswer::Partial(observations, issue) => {
            assert_eq!(issue.code, IssueCode::PnlTruncated);
            assert_eq!(observations.len(), 1);
            assert_eq!(
                observations[0].value,
                ObservationValue::Missing(MissingReason::TruncatedHistory)
            );
            assert!(!matches!(
                observations[0].value,
                ObservationValue::Decimal(_)
            ));
        }
        other => panic!("expected partial truncated P&L, got {other:?}"),
    }

    let multiply_obs = evidence
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == "multiply.pnl")
        .unwrap();
    assert_eq!(
        multiply_obs.value,
        ObservationValue::Missing(MissingReason::TruncatedHistory)
    );
    let earn_obs = observation_for(evidence, "earn.pnl_usd");
    assert_eq!(
        earn_obs.value,
        ObservationValue::Missing(MissingReason::TruncatedHistory)
    );

    let pnl_issues = evidence
        .issues
        .iter()
        .filter(|issue| issue.code == IssueCode::PnlTruncated)
        .count();
    assert_eq!(pnl_issues, 2);
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    assert!(
        evidence
            .issues
            .iter()
            .all(|issue| issue.code != IssueCode::PeriodUnknown)
    );
}

#[test]
fn not_applicable_requires_an_explicit_rule() {
    let target = target();
    let earn_key = vault_key(WALLET_A, VAULT);
    let strategy_key = strategy_key(WALLET_A, STRATEGY, MINT_SOL);
    let rule = "no vault shares held: APY is not defined for this position".to_string();
    let mut table = MetricTable::new();
    table.insert(fact(
        earn_key.clone(),
        "earn.apy",
        decimal("0"),
        Unit::Ratio,
        usd(ObservationPeriod::AllTime),
        MetricQuality::NotApplicable { rule: rule.clone() },
    ));
    table.insert(fact(
        strategy_key.clone(),
        "liquidity.yield_rate",
        ObservationValue::Missing(MissingReason::NotApplicable),
        Unit::Ratio,
        usd(ObservationPeriod::AllTime),
        MetricQuality::Complete,
    ));

    let request = read_request(
        &target,
        vec![
            request_for(
                &target,
                earn_key,
                &["earn.apy"],
                usd(ObservationPeriod::AllTime),
            ),
            request_for(
                &target,
                strategy_key,
                &["liquidity.yield_rate"],
                usd(ObservationPeriod::AllTime),
            ),
        ],
    );
    let collection = collect_metrics(request, &table);
    let evidence = &collection.evidence;

    let proven = &collection.answers[0];
    match &proven.answer {
        FieldAnswer::Known(observation) => {
            assert_eq!(
                observation.value,
                ObservationValue::Missing(MissingReason::NotApplicable)
            );
            assert_eq!(observation.source.origin, SourceOrigin::Contract);
            assert_eq!(observation.source.locator, rule);
        }
        other => panic!("expected known not-applicable with rule, got {other:?}"),
    }

    let unproven = &collection.answers[1];
    match &unproven.answer {
        FieldAnswer::Partial(observations, issue) => {
            assert_eq!(issue.code, IssueCode::PendingVerification);
            assert_eq!(
                observations[0].value,
                ObservationValue::Missing(MissingReason::PendingVerification)
            );
            assert_ne!(
                observations[0].value,
                ObservationValue::Missing(MissingReason::NotApplicable)
            );
        }
        other => panic!("expected unproven not-applicable rejection, got {other:?}"),
    }
    assert!(
        evidence
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::PendingVerification
                && issue.reason.contains("rule"))
    );
    assert_eq!(
        observation_for(evidence, "earn.apy").value,
        ObservationValue::Missing(MissingReason::NotApplicable)
    );
    assert!(
        evidence
            .observations
            .iter()
            .all(|observation| !matches!(observation.value, ObservationValue::Decimal(_)))
    );
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
}

#[test]
fn unknown_period_is_never_defaulted() {
    let target = target();
    let key = obligation_key(WALLET_A, EquityKind::Multiply, OBLIGATION_A2);

    // Requested period unknown with a source fact present: the fact must not be used.
    let mut all_time_table = MetricTable::new();
    all_time_table.insert(fact(
        key.clone(),
        "multiply.pnl",
        decimal("99"),
        Unit::Usd,
        usd(ObservationPeriod::AllTime),
        MetricQuality::Complete,
    ));
    let request_unknown = read_request(
        &target,
        vec![request_for(
            &target,
            key.clone(),
            &["multiply.pnl"],
            usd(ObservationPeriod::Unknown),
        )],
    );
    let unknown_request_collection = collect_metrics(request_unknown, &all_time_table);
    match &unknown_request_collection.answers[0].answer {
        FieldAnswer::Undetermined(issue) => {
            assert_eq!(issue.code, IssueCode::PeriodUnknown);
        }
        other => panic!("expected undetermined period, got {other:?}"),
    }
    assert_eq!(
        unknown_request_collection.answers[0].source_basis, None,
        "no source fact may be used under an unknown requested period"
    );
    let unknown_obs = observation_for(&unknown_request_collection.evidence, "multiply.pnl");
    assert_eq!(
        unknown_obs.value,
        ObservationValue::Missing(MissingReason::UnknownPeriod)
    );

    // Source period unknown even though the request names a period.
    let mut unknown_source_table = MetricTable::new();
    unknown_source_table.insert(fact(
        key.clone(),
        "multiply.pnl",
        decimal("99"),
        Unit::Usd,
        usd(ObservationPeriod::Unknown),
        MetricQuality::Complete,
    ));
    let request_seven = read_request(
        &target,
        vec![request_for(
            &target,
            key.clone(),
            &["multiply.pnl"],
            usd(ObservationPeriod::SevenDays),
        )],
    );
    let source_unknown_collection = collect_metrics(request_seven, &unknown_source_table);
    match &source_unknown_collection.answers[0].answer {
        FieldAnswer::Undetermined(issue) => assert_eq!(issue.code, IssueCode::PeriodUnknown),
        other => panic!("expected undetermined source period, got {other:?}"),
    }
    assert_eq!(
        source_unknown_collection.answers[0].source_basis,
        Some(usd(ObservationPeriod::Unknown))
    );
    assert_eq!(
        observation_for(&source_unknown_collection.evidence, "multiply.pnl").value,
        ObservationValue::Missing(MissingReason::UnknownPeriod)
    );

    // Requested SevenDays versus source AllTime: no silent substitution.
    let request_mismatch = read_request(
        &target,
        vec![request_for(
            &target,
            key,
            &["multiply.pnl"],
            usd(ObservationPeriod::SevenDays),
        )],
    );
    let mismatch_collection = collect_metrics(request_mismatch, &all_time_table);
    match &mismatch_collection.answers[0].answer {
        FieldAnswer::Undetermined(issue) => {
            assert_eq!(issue.code, IssueCode::PeriodUnknown);
            assert!(issue.reason.contains("differs"));
        }
        other => panic!("expected period mismatch, got {other:?}"),
    }
    assert_eq!(
        mismatch_collection.answers[0].source_basis,
        Some(usd(ObservationPeriod::AllTime))
    );
    assert_eq!(
        observation_for(&mismatch_collection.evidence, "multiply.pnl").value,
        ObservationValue::Missing(MissingReason::UnknownPeriod)
    );
    for collection in [
        unknown_request_collection,
        source_unknown_collection,
        mismatch_collection,
    ] {
        assert!(
            collection
                .evidence
                .observations
                .iter()
                .all(|observation| !matches!(observation.value, ObservationValue::Decimal(_)))
        );
        assert_eq!(collection.evidence.outcome, EvidenceOutcome::Complete);
    }
}

#[test]
fn partial_failure_preserves_known_fields_and_full_failure_has_no_facts() {
    let target = target();
    let key = vault_key(WALLET_A, VAULT);
    let mut table = MetricTable::new();
    table.insert(fact(
        key.clone(),
        "earn.pnl_usd",
        decimal("12.34"),
        Unit::Usd,
        usd(ObservationPeriod::AllTime),
        MetricQuality::Complete,
    ));
    table.fail(
        key.clone(),
        FieldId::new("earn.apy"),
        StopReason::Timeout,
        "metrics endpoint timed out",
    );

    let request = read_request(
        &target,
        vec![request_for(
            &target,
            key.clone(),
            &["earn.pnl_usd", "earn.apy"],
            usd(ObservationPeriod::AllTime),
        )],
    );
    let collection = collect_metrics(request, &table);
    let evidence = &collection.evidence;

    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::Timeout)
    );
    assert_eq!(
        observation_for(evidence, "earn.pnl_usd").value,
        decimal("12.34")
    );
    assert!(
        evidence
            .observations
            .iter()
            .all(|observation| observation.field.as_str() != "earn.apy")
    );
    assert_eq!(
        issue_for_field(evidence, "earn.apy").code,
        IssueCode::Timeout
    );
    match &collection.answers[1].answer {
        FieldAnswer::Unavailable(issue) => {
            assert_eq!(issue.code, IssueCode::Timeout);
        }
        other => panic!("expected unavailable answer, got {other:?}"),
    }
    assert_eq!(evidence.unexamined.len(), 1);
    assert!(evidence.unexamined[0].description.contains("earn.apy"));
    assert_eq!(evidence.unexamined[0].section, Some(PortfolioSection::Earn));

    // A read where every requested field fails carries no usable facts.
    let mut failing_table = MetricTable::new();
    failing_table.fail(
        key.clone(),
        FieldId::new("earn.apy"),
        StopReason::Timeout,
        "metrics endpoint timed out",
    );
    let full_failure = read_metrics(
        read_request(
            &target,
            vec![request_for(
                &target,
                key,
                &["earn.apy"],
                usd(ObservationPeriod::AllTime),
            )],
        ),
        &failing_table,
    );
    assert_eq!(full_failure.outcome, EvidenceOutcome::TimedOut);
    assert!(full_failure.observations.is_empty());
    assert_eq!(
        issue_for_field(&full_failure, "earn.apy").code,
        IssueCode::Timeout
    );
    assert_eq!(full_failure.unexamined.len(), 1);
}

#[test]
fn unprovided_field_is_not_derived_from_apy() {
    let target = target();
    let key = vault_key(WALLET_A, VAULT);
    let mut table = MetricTable::new();
    table.insert(fact(
        key.clone(),
        "earn.apy",
        decimal("0.08"),
        Unit::Ratio,
        usd(ObservationPeriod::AllTime),
        MetricQuality::Complete,
    ));

    let request = read_request(
        &target,
        vec![request_for(
            &target,
            key,
            &["earn.apy", "earn.total_earned"],
            usd(ObservationPeriod::AllTime),
        )],
    );
    let collection = collect_metrics(request, &table);
    let evidence = &collection.evidence;

    assert_eq!(observation_for(evidence, "earn.apy").value, decimal("0.08"));
    assert!(
        evidence
            .observations
            .iter()
            .all(|observation| observation.field.as_str() != "earn.total_earned")
    );
    assert_eq!(
        evidence.observations.len(),
        1,
        "no earned amount may be derived from APY"
    );
    match &collection.answers[1].answer {
        FieldAnswer::Unavailable(issue) => {
            assert_eq!(issue.code, IssueCode::UnmappedField);
            assert!(issue.reason.contains("does not provide"));
        }
        other => panic!("expected unavailable unprovided field, got {other:?}"),
    }
    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::Unsupported)
    );
    assert_eq!(evidence.unexamined.len(), 1);
    assert!(
        evidence.unexamined[0]
            .description
            .contains("earn.total_earned")
    );
    assert_eq!(
        issue_for_field(evidence, "earn.total_earned").code,
        IssueCode::UnmappedField
    );
}

struct WrongKeySource {
    fact: MetricFact,
}

impl MetricsSource for WrongKeySource {
    fn lookup(&self, _key: &PositionKey, _field: &FieldId) -> MetricLookup {
        MetricLookup::Fact(Box::new(self.fact.clone()))
    }
}

#[test]
fn identity_mismatch_is_rejected_not_attributed() {
    let target = target();
    let key_a = obligation_key(WALLET_A, EquityKind::Multiply, OBLIGATION_A2);
    let key_b = obligation_key(WALLET_B, EquityKind::Multiply, OBLIGATION_A2);
    let empty_table = MetricTable::new();

    // Field request target bound to another wallet.
    let mut external_target = target.clone();
    external_target.wallet = wallet(WALLET_B);
    let request = read_request(
        &target,
        vec![request_for(
            &external_target,
            key_b.clone(),
            &["multiply.pnl"],
            usd(ObservationPeriod::AllTime),
        )],
    );
    let collection = collect_metrics(request, &empty_table);
    assert_eq!(collection.evidence.outcome, EvidenceOutcome::Rejected);
    assert!(collection.evidence.observations.is_empty());
    assert_eq!(
        issue_for_field(&collection.evidence, "multiply.pnl").code,
        IssueCode::ContractViolation
    );

    // Same target but a position key owned by another wallet.
    let request = read_request(
        &target,
        vec![request_for(
            &target,
            key_b.clone(),
            &["multiply.pnl"],
            usd(ObservationPeriod::AllTime),
        )],
    );
    let collection = collect_metrics(request, &empty_table);
    assert_eq!(collection.evidence.outcome, EvidenceOutcome::Rejected);
    assert!(collection.evidence.observations.is_empty());
    assert_eq!(
        issue_for_field(&collection.evidence, "multiply.pnl").code,
        IssueCode::ContractViolation
    );

    // Source returns a fact whose observation key belongs to another wallet.
    let wrong_fact = fact(
        key_b,
        "multiply.pnl",
        decimal("10"),
        Unit::Usd,
        usd(ObservationPeriod::AllTime),
        MetricQuality::Complete,
    );
    let source = WrongKeySource { fact: wrong_fact };
    let request = read_request(
        &target,
        vec![request_for(
            &target,
            key_a,
            &["multiply.pnl"],
            usd(ObservationPeriod::AllTime),
        )],
    );
    let collection = collect_metrics(request, &source);
    assert_eq!(collection.evidence.outcome, EvidenceOutcome::Rejected);
    assert!(collection.evidence.observations.is_empty());
    assert_eq!(
        issue_for_field(&collection.evidence, "multiply.pnl").code,
        IssueCode::ContractViolation
    );
}

#[test]
fn field_version_unit_and_catalog_are_enforced() {
    let old_target = target_for(WALLET_A, "portfolio-positions@2025-01-01.0");
    let pnl_key = obligation_key(WALLET_A, EquityKind::Multiply, OBLIGATION_A2);
    let mut table = MetricTable::new();
    table.insert(fact(
        pnl_key.clone(),
        "multiply.pnl",
        decimal("5"),
        Unit::Usd,
        usd(ObservationPeriod::AllTime),
        MetricQuality::Complete,
    ));

    // Unsupported page version.
    let wrong_version = collect_metrics(
        read_request(
            &old_target,
            vec![request_for(
                &old_target,
                pnl_key.clone(),
                &["multiply.pnl"],
                usd(ObservationPeriod::AllTime),
            )],
        ),
        &table,
    );
    assert_eq!(wrong_version.evidence.outcome, EvidenceOutcome::Rejected);
    assert!(wrong_version.evidence.observations.is_empty());
    assert_eq!(
        issue_for_field(&wrong_version.evidence, "multiply.pnl").code,
        IssueCode::ContractViolation
    );

    // Unknown field id.
    let target = target();
    let unknown_field = collect_metrics(
        read_request(
            &target,
            vec![request_for(
                &target,
                pnl_key.clone(),
                &["metrics.not_in_catalog"],
                usd(ObservationPeriod::AllTime),
            )],
        ),
        &table,
    );
    assert_eq!(unknown_field.evidence.outcome, EvidenceOutcome::Unsupported);
    assert!(unknown_field.evidence.observations.is_empty());
    assert_eq!(
        issue_for_field(&unknown_field.evidence, "metrics.not_in_catalog").code,
        IssueCode::UnmappedField
    );

    // Unit mismatch between source and field catalog.
    let apy_key = vault_key(WALLET_A, VAULT);
    let mut wrong_unit_table = MetricTable::new();
    wrong_unit_table.insert(fact(
        apy_key.clone(),
        "earn.apy",
        decimal("0.1"),
        Unit::Usd,
        usd(ObservationPeriod::AllTime),
        MetricQuality::Complete,
    ));
    let wrong_unit = collect_metrics(
        read_request(
            &target,
            vec![request_for(
                &target,
                apy_key,
                &["earn.apy"],
                usd(ObservationPeriod::AllTime),
            )],
        ),
        &wrong_unit_table,
    );
    assert_eq!(wrong_unit.evidence.outcome, EvidenceOutcome::Rejected);
    assert!(wrong_unit.evidence.observations.is_empty());
    assert_eq!(
        issue_for_field(&wrong_unit.evidence, "earn.apy").code,
        IssueCode::ContractViolation
    );

    // Requested currency incompatible with the cataloged USD field.
    let price_key = obligation_key(WALLET_A, EquityKind::Lending, OBLIGATION_A1);
    let wrong_currency = collect_metrics(
        read_request(
            &target,
            vec![request_for(
                &target,
                price_key,
                &["borrowing.deposit_usd"],
                basis(Currency::Token, ObservationPeriod::Unknown),
            )],
        ),
        &table,
    );
    assert_eq!(wrong_currency.evidence.outcome, EvidenceOutcome::Rejected);
    assert!(wrong_currency.evidence.observations.is_empty());
    assert_eq!(
        issue_for_field(&wrong_currency.evidence, "borrowing.deposit_usd").code,
        IssueCode::ContractViolation
    );
}

#[test]
fn offline_fixture_values_underpin_metric_cases() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/positions");
    let public_sample = fs::read_to_string(fixtures.join("public-deidentified-sample.json"))
        .expect("read public de-identified sample fixture");
    for needle in [
        "\"apy\": \"0.05\"",
        "\"yieldRateType\": \"pending\"",
        "\"amount\": \"100\"",
        "\"amount\": \"2.5\"",
        "\"collateralAmount\": \"0\"",
        "\"klend-withdraw-ticket-stream-held\"",
    ] {
        assert!(
            public_sample.contains(needle),
            "public sample fixture missing {needle}"
        );
    }

    let vectors = fs::read_to_string(fixtures.join("hand-calculated-vectors.json"))
        .expect("read hand-calculated vectors fixture");
    for needle in [
        "\"-0.0446\"",
        "\"-4.46%\"",
        "\"0.000000001\"",
        "\"missing_and_true_zero\"",
        "\"negative_pnl_ratio\"",
    ] {
        assert!(vectors.contains(needle), "vector fixture missing {needle}");
    }

    let faults =
        fs::read_to_string(fixtures.join("fault-table.json")).expect("read fault table fixture");
    for needle in [
        "\"truncated_pnl\"",
        "\"rate_unavailable\"",
        "\"price_unavailable\"",
        "\"stale_data\"",
        "\"different_slots\"",
    ] {
        assert!(faults.contains(needle), "fault fixture missing {needle}");
    }
}
