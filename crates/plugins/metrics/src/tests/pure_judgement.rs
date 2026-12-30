//! Exhaustive and property-based tests for metrics pure judgement.

use std::collections::BTreeSet;

use crate::task::{MetricsResultClass, metrics_read_flow};
use crate::{
    CatalogUnit, aggregate_metrics_outcome, classify_metrics_outcome, currency_matches_unit,
    evidence_outcome as metrics_evidence_outcome, field_requires_period, parse_catalog_unit,
    ratio_as_percent, request_pricing_compatible, section_for_field, unit_for_catalog,
    unit_matches_catalog,
};
use uniclaviger_data::contracts::{
    Currency, EvidenceOutcome, ObservationPeriod, PricingBasis, StopReason,
};
use uniclaviger_data::positions::{
    CONTRACT_VERSION, FieldCatalog, FieldContract, FieldSource, FieldVerification, PAGE_VERSION,
    REFERENCE_DATE, RateDisplayRule, ValueSemantics,
};
use uniclaviger_data::shapes::{ExactDecimal, PortfolioSection, Unit};

fn catalog_field<'a>(catalog: &'a FieldCatalog, id: &str) -> Option<&'a FieldContract> {
    catalog.fields.iter().find(|field| field.id == id)
}

fn scan_quoted(line: &str, key: &str) -> Option<String> {
    let start = line.find(key)? + key.len();
    let rest = line[start..].trim_start().strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn field_catalog() -> FieldCatalog {
    let text = include_str!("../../../../../contracts/positions/field-catalog.json");
    let mut fields = Vec::new();
    let mut current_id: Option<String> = None;
    for line in text.lines() {
        if let Some(id) = scan_quoted(line, "\"id\":") {
            current_id = Some(id);
        }
        if let Some(unit) = scan_quoted(line, "\"unit\":")
            && let Some(id) = current_id.take()
        {
            fields.push(FieldContract {
                id,
                page_version: PAGE_VERSION.to_string(),
                group: String::new(),
                display_name: String::new(),
                applies_when: String::new(),
                definition: String::new(),
                unit,
                source: FieldSource {
                    kind: String::new(),
                    endpoint: String::new(),
                    locator: String::new(),
                },
                source_time: String::new(),
                display_precision: String::new(),
                missing_semantics: String::new(),
                fixed_samples: Vec::new(),
                verification: FieldVerification {
                    status: "verified".to_string(),
                    source: String::new(),
                    note: String::new(),
                },
            });
        }
    }
    FieldCatalog {
        page_version: PAGE_VERSION.to_string(),
        contract_version: CONTRACT_VERSION.to_string(),
        reference_date: REFERENCE_DATE.to_string(),
        fields,
        pending_verification: Vec::new(),
    }
}

const ALL_STOPS: [StopReason; 7] = [
    StopReason::PaginationInterrupted,
    StopReason::Timeout,
    StopReason::Rejected,
    StopReason::LimitReached,
    StopReason::DuplicateCursor,
    StopReason::SourceFailed,
    StopReason::Unsupported,
];

fn all_outcomes() -> Vec<EvidenceOutcome> {
    let mut out = vec![
        EvidenceOutcome::Complete,
        EvidenceOutcome::Unsupported,
        EvidenceOutcome::Rejected,
        EvidenceOutcome::TimedOut,
        EvidenceOutcome::LimitReached,
        EvidenceOutcome::DuplicateCursor,
        EvidenceOutcome::Failed,
    ];
    out.extend(ALL_STOPS.iter().map(|stop| EvidenceOutcome::Partial(*stop)));
    out
}

// ---------------------------------------------------------------------------
// Metrics pure judgement
// ---------------------------------------------------------------------------

#[test]
fn metrics_outcome_aggregation_and_classes_are_exhaustive() {
    for stop in ALL_STOPS {
        for usable_fact in [false, true] {
            let outcome = aggregate_metrics_outcome(Some(stop), usable_fact);
            let expected = if usable_fact {
                EvidenceOutcome::Partial(stop)
            } else {
                metrics_evidence_outcome(stop)
            };
            assert_eq!(outcome, expected);
        }
    }
    assert_eq!(
        aggregate_metrics_outcome(None, true),
        EvidenceOutcome::Complete
    );
    assert_eq!(
        aggregate_metrics_outcome(None, false),
        EvidenceOutcome::Complete
    );

    let mut classes = BTreeSet::new();
    for outcome in all_outcomes() {
        let (class, event) = classify_metrics_outcome(outcome);
        let terminal = metrics_read_flow::State::Finalizing
            .step(event)
            .expect("finalizing declares every metrics result event");
        assert_eq!(terminal, class.terminal_state());
        assert_eq!(MetricsResultClass::from_terminal(terminal), Some(class));
        classes.insert(class.terminal_state().name());
    }
    assert_eq!(classes.len(), 8);
}

#[test]
fn ratio_as_percent_golden_table_and_decimal_properties() {
    let semantics = ValueSemantics {
        page_version: PAGE_VERSION.to_string(),
        reference_date: REFERENCE_DATE.to_string(),
        contract_version: CONTRACT_VERSION.to_string(),
        value_kinds: Vec::new(),
        unit_definitions: Vec::new(),
        missing_rules: Vec::new(),
        rate_display: RateDisplayRule {
            rule: "-0.0446".to_string(),
            example_input: "-0.0446".to_string(),
            example_output: "-4.46%".to_string(),
            never_derive_earned_amount_from_apy: true,
        },
        precision_rules: Vec::new(),
    };
    assert_eq!(semantics.rate_display.example_input, "-0.0446");
    assert_eq!(semantics.rate_display.example_output, "-4.46%");
    assert!(semantics.rate_display.never_derive_earned_amount_from_apy);
    let example = ExactDecimal::parse(semantics.rate_display.example_input.clone()).unwrap();
    assert_eq!(
        ratio_as_percent(&example),
        semantics.rate_display.example_output
    );

    for (input, expected) in [
        ("0", "0%"),
        ("-0", "-0%"),
        ("0.000", "0%"),
        ("0.5", "50%"),
        ("0.123", "12.3%"),
        ("-0.000000001", "-0.0000001%"),
        ("1", "100%"),
        ("12", "1200%"),
        ("-0.0446", "-4.46%"),
        ("0.00", "0%"),
        ("-1.25", "-125%"),
    ] {
        let decimal = ExactDecimal::parse(input).unwrap();
        assert_eq!(ratio_as_percent(&decimal), expected, "input {input}");
        assert_eq!(decimal.as_str(), input, "ratio must not be mutated");
    }
    for integer in -30_i64..=30 {
        for fraction in [0_u32, 1, 5, 25, 46, 999] {
            let text = if fraction == 0 {
                format!("{integer}")
            } else {
                format!("{integer}.{fraction:03}")
            };
            let decimal = ExactDecimal::parse(text.clone()).unwrap();
            let rendered = ratio_as_percent(&decimal);
            assert!(rendered.ends_with('%'));
            assert_eq!(decimal.as_str(), text);
        }
    }
}

#[test]
fn catalog_unit_parsing_and_matching_are_exhaustive() {
    let catalog_cases = [
        ("Usd", CatalogUnit::Usd, Unit::Usd),
        ("Ratio", CatalogUnit::Ratio, Unit::Ratio),
        ("Percent", CatalogUnit::Percent, Unit::Percent),
        ("Count", CatalogUnit::Count, Unit::Count),
        ("Boolean", CatalogUnit::Boolean, Unit::Boolean),
        ("Text", CatalogUnit::Text, Unit::Text),
        ("Identifier", CatalogUnit::Identifier, Unit::Identifier),
        ("Slot", CatalogUnit::Slot, Unit::Slot),
        ("Timestamp", CatalogUnit::Timestamp, Unit::Timestamp),
        (
            "UnixMilliseconds",
            CatalogUnit::UnixMilliseconds,
            Unit::UnixMilliseconds,
        ),
        (
            "TokenAmount(decimals)",
            CatalogUnit::TokenAmount,
            Unit::TokenAmount(6),
        ),
    ];
    for (text, catalog, unit) in catalog_cases {
        assert_eq!(parse_catalog_unit(text), catalog, "unit text {text}");
        assert!(
            unit_matches_catalog(&unit, catalog),
            "{unit:?} must match catalog unit {catalog:?}"
        );
    }
    assert_eq!(
        parse_catalog_unit("not-a-declared-unit"),
        CatalogUnit::PendingVerification
    );
    for unit in [
        Unit::Usd,
        Unit::Ratio,
        Unit::TokenAmount(0),
        Unit::Boolean,
        Unit::Text,
    ] {
        assert!(
            unit_matches_catalog(&unit, CatalogUnit::PendingVerification),
            "pending verification unit accepts {unit:?}"
        );
        if unit != Unit::Text {
            assert!(!unit_matches_catalog(&unit, CatalogUnit::Text));
        }
    }
    assert!(!unit_matches_catalog(&Unit::Usd, CatalogUnit::Ratio));
    assert!(!unit_matches_catalog(&Unit::Ratio, CatalogUnit::Usd));
    assert!(!unit_matches_catalog(
        &Unit::TokenAmount(9),
        CatalogUnit::Usd
    ));
}

#[test]
fn catalog_unit_resolution_and_pricing_compatibility_hold_for_all_fields() {
    let usd = PricingBasis {
        currency: Currency::Usd,
        period: ObservationPeriod::Unknown,
    };
    let token = PricingBasis {
        currency: Currency::Token,
        period: ObservationPeriod::Unknown,
    };
    let catalog = field_catalog();
    assert!(!catalog.fields.is_empty());
    for contract in &catalog.fields {
        let expected = parse_catalog_unit(&contract.unit);
        for basis in [&usd, &token] {
            let unit = unit_for_catalog(contract, basis);
            assert!(
                unit_matches_catalog(&unit, expected),
                "{} resolved to {unit:?}, expected catalog unit {expected:?}",
                contract.id
            );
            let compatible = request_pricing_compatible(expected, basis);
            if expected == CatalogUnit::Usd {
                assert_eq!(compatible.is_ok(), basis.currency == Currency::Usd);
            } else if expected == CatalogUnit::TokenAmount {
                assert_eq!(compatible.is_ok(), basis.currency == Currency::Token);
            } else {
                assert!(compatible.is_ok(), "{} accepts {:?}", contract.id, basis);
            }
            let currency_ok = currency_matches_unit(&unit, basis.currency);
            match unit {
                Unit::Usd => assert_eq!(currency_ok, basis.currency == Currency::Usd),
                Unit::TokenAmount(_) => {
                    assert_eq!(currency_ok, basis.currency == Currency::Token)
                }
                _ => assert!(currency_ok),
            }
        }
    }

    let apy = catalog_field(&catalog, "earn.apy").expect("earn.apy in catalog");
    assert_eq!(unit_for_catalog(apy, &token), Unit::Ratio);
    let pnl = catalog_field(&catalog, "multiply.pnl").expect("multiply.pnl in catalog");
    assert_eq!(unit_for_catalog(pnl, &usd), Unit::Usd);
    assert_eq!(unit_for_catalog(pnl, &token), Unit::Usd);

    for expected in [
        CatalogUnit::Usd,
        CatalogUnit::TokenAmount,
        CatalogUnit::Ratio,
        CatalogUnit::Percent,
        CatalogUnit::Count,
        CatalogUnit::Boolean,
        CatalogUnit::Text,
        CatalogUnit::Identifier,
        CatalogUnit::Slot,
        CatalogUnit::Timestamp,
        CatalogUnit::UnixMilliseconds,
        CatalogUnit::PendingVerification,
    ] {
        for basis in [&usd, &token] {
            let result = request_pricing_compatible(expected, basis);
            let allowed = match expected {
                CatalogUnit::Usd => basis.currency == Currency::Usd,
                CatalogUnit::TokenAmount => basis.currency == Currency::Token,
                _ => true,
            };
            assert_eq!(
                result.is_ok(),
                allowed,
                "{expected:?} with {:?}",
                basis.currency
            );
        }
    }
}

#[test]
fn period_requirements_and_section_mapping_are_exhaustive() {
    for field in [
        "multiply.pnl",
        "earn.pnl_usd",
        "earn.apy",
        "earn.apr",
        "liquidity.yield_rate",
        "liquidity.rewards_apy",
        "earn.total_earned",
    ] {
        assert!(field_requires_period(field), "{field} requires a period");
    }
    for field in [
        "earn.balance_usd",
        "earn.balance_token",
        "borrowing.deposit_usd",
        "common.wallet",
        "multiply.net_value",
    ] {
        assert!(!field_requires_period(field), "{field} has no period");
    }

    for (field, section) in [
        ("earn.balance_usd", Some(PortfolioSection::Earn)),
        ("multiply.pnl", Some(PortfolioSection::Multiply)),
        ("borrowing.deposit_usd", Some(PortfolioSection::Lending)),
        ("leverage.classification", Some(PortfolioSection::Leverage)),
        (
            "private_credit.product_label",
            Some(PortfolioSection::PrivateCredit),
        ),
        ("liquidity.yield_rate", Some(PortfolioSection::Liquidity)),
        ("staking.farm", Some(PortfolioSection::Staking)),
        (
            "withdraw_ticket.ticket_id",
            Some(PortfolioSection::WithdrawTickets),
        ),
        ("common.wallet", None),
        ("unknown_product.name", None),
    ] {
        assert_eq!(section_for_field(field), section, "field {field}");
    }
}
