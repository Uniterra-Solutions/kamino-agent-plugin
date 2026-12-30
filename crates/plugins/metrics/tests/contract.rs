//! Contract tests for the metrics plugin task machine.

use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::{
    CONTRACT_VERSION, FieldCatalog, FieldContract, FieldSource, FieldVerification, PAGE_VERSION,
    REFERENCE_DATE,
};
use uniclaviger_data::shapes::*;
use uniclaviger_kernel::{MachineSpec, validate_machine};
use uniclaviger_metrics::{
    MetricFact, MetricLookup, MetricQuality, MetricTable, MetricsReadTask, MetricsSource,
    metrics_read_flow, read_liquidity_pnl_flow, read_obligation_pnl_flow,
    read_strategy_metrics_flow, read_vault_metrics_flow, read_vault_pnl_flow,
};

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
const NOW: i64 = 1_700_000_000_000;

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-contract", Network::MainnetBeta)
}

fn target() -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-contract".to_string()),
        scope: scope(),
        wallet: wallet(WALLET_A),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

fn assert_machine(name: &str, spec: &MachineSpec, path: &[&str], expected: &[&str]) {
    assert_eq!(spec.name, name);
    validate_machine(spec).unwrap_or_else(|error| panic!("{name} invalid: {error}"));
    let mut state = spec.initial;
    let mut visited = vec![state];
    for event in path {
        let transition = spec
            .transitions
            .iter()
            .find(|transition| transition.from == state && transition.event == *event)
            .unwrap_or_else(|| {
                panic!("{name}: no declared transition from {state} on event {event}")
            });
        state = transition.target;
        visited.push(state);
    }
    assert_eq!(visited, expected, "{name}: transition path mismatch");
}

#[test]
fn metrics_task_machine_has_declared_transition_paths() {
    assert_machine(
        "metrics_read_flow",
        &metrics_read_flow::SPEC,
        &[
            "Accept",
            "BeginRequest",
            "KnownAnswer",
            "PartialAnswer",
            "UndeterminedAnswer",
            "UnavailableAnswer",
            "Finalize",
            "Finalize",
            "ReachComplete",
        ],
        &[
            "Accepted",
            "Requesting",
            "LookingUp",
            "LookingUp",
            "LookingUp",
            "LookingUp",
            "LookingUp",
            "Aggregating",
            "Finalizing",
            "CompleteAnswers",
        ],
    );
    assert_machine(
        "metrics_read_flow",
        &metrics_read_flow::SPEC,
        &["Accept", "Finalize", "Finalize", "ReachFailed"],
        &[
            "Accepted",
            "Requesting",
            "Aggregating",
            "Finalizing",
            "Failed",
        ],
    );
    assert!(metrics_read_flow::SPEC.open.is_empty());
    assert!(
        metrics_read_flow::State::Accepted
            .step(metrics_read_flow::Event::ReachComplete)
            .is_none()
    );
    assert!(
        metrics_read_flow::State::Finalizing
            .step(metrics_read_flow::Event::BeginRequest)
            .is_none()
    );
}

#[test]
fn obligation_pnl_machine_has_declared_transition_paths() {
    assert_machine(
        "read_obligation_pnl_flow",
        &read_obligation_pnl_flow::SPEC,
        &["Get", "LookupComplete", "Decide", "ReachFields"],
        &["Requested", "Fetching", "Deciding", "Finalizing", "Fields"],
    );
    for (event, terminal) in [
        ("ReachNotProvided", "NotProvided"),
        ("ReachWrongUnit", "WrongUnit"),
        ("ReachUnknownPeriod", "UnknownPeriod"),
        ("ReachBadShape", "BadShape"),
        ("ReachRefused", "Refused"),
        ("ReachTimeout", "UnavailableTimeout"),
        ("ReachBudget", "StoppedByBudget"),
        ("ReachDuplicateCursor", "StoppedDuplicateCursor"),
        ("ReachUnsupported", "Unsupported"),
        ("ReachFailed", "Failed"),
    ] {
        assert_machine(
            "read_obligation_pnl_flow",
            &read_obligation_pnl_flow::SPEC,
            &["SkipGet", "Decide", event],
            &["Requested", "Deciding", "Finalizing", terminal],
        );
    }
    assert!(read_obligation_pnl_flow::SPEC.open.is_empty());
    assert!(
        read_obligation_pnl_flow::State::Requested
            .step(read_obligation_pnl_flow::Event::ReachFields)
            .is_none()
    );
    assert!(
        read_obligation_pnl_flow::State::Fetching
            .step(read_obligation_pnl_flow::Event::Get)
            .is_none()
    );
    assert!(
        read_obligation_pnl_flow::State::Finalizing
            .step(read_obligation_pnl_flow::Event::Decide)
            .is_none()
    );
}

#[test]
fn vault_pnl_machine_has_declared_transition_paths() {
    assert_machine(
        "read_vault_pnl_flow",
        &read_vault_pnl_flow::SPEC,
        &["Get", "LookupComplete", "Decide", "ReachFields"],
        &["Requested", "Fetching", "Deciding", "Finalizing", "Fields"],
    );
    for (event, terminal) in [
        ("ReachNotProvided", "NotProvided"),
        ("ReachWrongUnit", "WrongUnit"),
        ("ReachUnknownPeriod", "UnknownPeriod"),
        ("ReachBadShape", "BadShape"),
        ("ReachRefused", "Refused"),
        ("ReachTimeout", "UnavailableTimeout"),
        ("ReachBudget", "StoppedByBudget"),
        ("ReachDuplicateCursor", "StoppedDuplicateCursor"),
        ("ReachUnsupported", "Unsupported"),
        ("ReachFailed", "Failed"),
    ] {
        assert_machine(
            "read_vault_pnl_flow",
            &read_vault_pnl_flow::SPEC,
            &["SkipGet", "Decide", event],
            &["Requested", "Deciding", "Finalizing", terminal],
        );
    }
    assert!(read_vault_pnl_flow::SPEC.open.is_empty());
    assert!(
        read_vault_pnl_flow::State::Requested
            .step(read_vault_pnl_flow::Event::ReachFields)
            .is_none()
    );
    assert!(
        read_vault_pnl_flow::State::Fetching
            .step(read_vault_pnl_flow::Event::Get)
            .is_none()
    );
    assert!(
        read_vault_pnl_flow::State::Finalizing
            .step(read_vault_pnl_flow::Event::Decide)
            .is_none()
    );
}

#[test]
fn vault_metrics_machine_has_declared_transition_paths() {
    assert_machine(
        "read_vault_metrics_flow",
        &read_vault_metrics_flow::SPEC,
        &["Get", "LookupComplete", "Decide", "ReachFields"],
        &["Requested", "Fetching", "Deciding", "Finalizing", "Fields"],
    );
    for (event, terminal) in [
        ("ReachNotProvided", "NotProvided"),
        ("ReachWrongUnit", "WrongUnit"),
        ("ReachUnknownPeriod", "UnknownPeriod"),
        ("ReachBadShape", "BadShape"),
        ("ReachRefused", "Refused"),
        ("ReachTimeout", "UnavailableTimeout"),
        ("ReachBudget", "StoppedByBudget"),
        ("ReachDuplicateCursor", "StoppedDuplicateCursor"),
        ("ReachUnsupported", "Unsupported"),
        ("ReachFailed", "Failed"),
    ] {
        assert_machine(
            "read_vault_metrics_flow",
            &read_vault_metrics_flow::SPEC,
            &["SkipGet", "Decide", event],
            &["Requested", "Deciding", "Finalizing", terminal],
        );
    }
    assert!(read_vault_metrics_flow::SPEC.open.is_empty());
    assert!(
        read_vault_metrics_flow::State::Requested
            .step(read_vault_metrics_flow::Event::ReachFields)
            .is_none()
    );
    assert!(
        read_vault_metrics_flow::State::Fetching
            .step(read_vault_metrics_flow::Event::Get)
            .is_none()
    );
    assert!(
        read_vault_metrics_flow::State::Finalizing
            .step(read_vault_metrics_flow::Event::Decide)
            .is_none()
    );
}

#[test]
fn liquidity_pnl_machine_has_declared_transition_paths() {
    assert_machine(
        "read_liquidity_pnl_flow",
        &read_liquidity_pnl_flow::SPEC,
        &["Get", "LookupComplete", "Decide", "ReachFields"],
        &["Requested", "Fetching", "Deciding", "Finalizing", "Fields"],
    );
    for (event, terminal) in [
        ("ReachNotProvided", "NotProvided"),
        ("ReachWrongUnit", "WrongUnit"),
        ("ReachUnknownPeriod", "UnknownPeriod"),
        ("ReachBadShape", "BadShape"),
        ("ReachRefused", "Refused"),
        ("ReachTimeout", "UnavailableTimeout"),
        ("ReachBudget", "StoppedByBudget"),
        ("ReachDuplicateCursor", "StoppedDuplicateCursor"),
        ("ReachUnsupported", "Unsupported"),
        ("ReachFailed", "Failed"),
    ] {
        assert_machine(
            "read_liquidity_pnl_flow",
            &read_liquidity_pnl_flow::SPEC,
            &["SkipGet", "Decide", event],
            &["Requested", "Deciding", "Finalizing", terminal],
        );
    }
    assert!(read_liquidity_pnl_flow::SPEC.open.is_empty());
    assert!(
        read_liquidity_pnl_flow::State::Requested
            .step(read_liquidity_pnl_flow::Event::ReachFields)
            .is_none()
    );
    assert!(
        read_liquidity_pnl_flow::State::Fetching
            .step(read_liquidity_pnl_flow::Event::Get)
            .is_none()
    );
    assert!(
        read_liquidity_pnl_flow::State::Finalizing
            .step(read_liquidity_pnl_flow::Event::Decide)
            .is_none()
    );
}

#[test]
fn strategy_metrics_machine_has_declared_transition_paths() {
    assert_machine(
        "read_strategy_metrics_flow",
        &read_strategy_metrics_flow::SPEC,
        &["Get", "LookupComplete", "Decide", "ReachFields"],
        &["Requested", "Fetching", "Deciding", "Finalizing", "Fields"],
    );
    for (event, terminal) in [
        ("ReachNotProvided", "NotProvided"),
        ("ReachWrongUnit", "WrongUnit"),
        ("ReachUnknownPeriod", "UnknownPeriod"),
        ("ReachBadShape", "BadShape"),
        ("ReachRefused", "Refused"),
        ("ReachTimeout", "UnavailableTimeout"),
        ("ReachBudget", "StoppedByBudget"),
        ("ReachDuplicateCursor", "StoppedDuplicateCursor"),
        ("ReachUnsupported", "Unsupported"),
        ("ReachFailed", "Failed"),
    ] {
        assert_machine(
            "read_strategy_metrics_flow",
            &read_strategy_metrics_flow::SPEC,
            &["SkipGet", "Decide", event],
            &["Requested", "Deciding", "Finalizing", terminal],
        );
    }
    assert!(read_strategy_metrics_flow::SPEC.open.is_empty());
    assert!(
        read_strategy_metrics_flow::State::Requested
            .step(read_strategy_metrics_flow::Event::ReachFields)
            .is_none()
    );
    assert!(
        read_strategy_metrics_flow::State::Fetching
            .step(read_strategy_metrics_flow::Event::Get)
            .is_none()
    );
    assert!(
        read_strategy_metrics_flow::State::Finalizing
            .step(read_strategy_metrics_flow::Event::Decide)
            .is_none()
    );
}

fn key() -> PositionKey {
    PositionKey::obligation(
        Network::MainnetBeta,
        wallet(WALLET_A),
        EquityKind::Multiply,
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
        "jwV7SyvqCSrVcKibYvurCCWr7DUmT7yRYPmY9QwvrGo",
    )
}

fn metric_request() -> MetricsReadRequest {
    MetricsReadRequest {
        target: target(),
        requests: vec![FieldRequest {
            target: target(),
            key: key(),
            fields: vec![FieldId::new("multiply.pnl")],
            pricing: PricingBasis {
                currency: Currency::Usd,
                period: ObservationPeriod::AllTime,
            },
        }],
    }
}

fn metric_fact() -> MetricFact {
    MetricFact {
        observation: Observation {
            key: key(),
            line: None,
            field: FieldId::new("multiply.pnl"),
            value: ObservationValue::Decimal(ExactDecimal::parse("-4.46").unwrap()),
            unit: Unit::Usd,
            source: SourceRef {
                origin: SourceOrigin::MetricsApi,
                locator: "recorded-metrics".to_string(),
            },
            observed_at: Timestamp::from_millis(NOW),
            data_time: None,
            slot: None,
            corroborating_sources: Vec::new(),
        },
        basis: PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::AllTime,
        },
        quality: MetricQuality::Complete,
    }
}

struct RecordedMetrics;

impl MetricsSource for RecordedMetrics {
    fn lookup(&self, _key: &PositionKey, _field: &FieldId) -> MetricLookup {
        MetricLookup::Fact(Box::new(metric_fact()))
    }
}

#[test]
fn metrics_task_contract_is_implementation_independent() {
    let mut table = MetricTable::new();
    table.insert(metric_fact());
    let first = MetricsReadTask::new(&table, &field_catalog()).run(metric_request());
    let second = MetricsReadTask::new(&RecordedMetrics, &field_catalog()).run(metric_request());
    assert_eq!(first.terminal, metrics_read_flow::State::CompleteAnswers);
    assert_eq!(first.result_class.terminal_state(), first.terminal);
    assert_eq!(first.collection.evidence.outcome, EvidenceOutcome::Complete);
    assert_eq!(second.terminal, first.terminal);
    assert_eq!(second.result_class, first.result_class);
    assert_eq!(second.collection, first.collection);
}
