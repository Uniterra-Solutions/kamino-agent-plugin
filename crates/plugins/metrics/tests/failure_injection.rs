//! Failure injection for the metrics plugin.

use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::PAGE_VERSION;
use kamino_agent_data::shapes::*;
use kamino_agent_plugin_metrics::{
    MetricFact, MetricQuality, MetricTable, MetricsReadTask, metrics_read_flow,
};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const NOW: i64 = 1_700_000_000_000;

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-failure", Network::MainnetBeta)
}

fn target() -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-failure".to_string()),
        scope: scope(),
        wallet: wallet(WALLET_A),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

fn metric_key() -> PositionKey {
    PositionKey::obligation(
        Network::MainnetBeta,
        wallet(WALLET_A),
        EquityKind::Multiply,
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
        "jwV7SyvqCSrVcKibYvurCCWr7DUmT7yRYPmY9QwvrGo",
    )
}

fn metric_request(fields: &[&str]) -> MetricsReadRequest {
    MetricsReadRequest {
        target: target(),
        requests: vec![FieldRequest {
            target: target(),
            key: metric_key(),
            fields: fields.iter().map(|field| FieldId::new(*field)).collect(),
            pricing: PricingBasis {
                currency: Currency::Usd,
                period: ObservationPeriod::AllTime,
            },
        }],
    }
}

fn metric_fact(field: &str, value: &str, unit: Unit) -> MetricFact {
    MetricFact {
        observation: Observation {
            key: metric_key(),
            line: None,
            field: FieldId::new(field),
            value: ObservationValue::Decimal(ExactDecimal::parse(value).unwrap()),
            unit,
            source: SourceRef {
                origin: SourceOrigin::MetricsApi,
                locator: "injected-metrics".to_string(),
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

#[test]
fn metrics_timeout_refusal_error_format_and_partial_success() {
    let mut timeout_table = MetricTable::new();
    timeout_table.fail(
        metric_key(),
        FieldId::new("multiply.pnl"),
        StopReason::Timeout,
        "metrics timed out",
    );
    let timeout = MetricsReadTask::new(&timeout_table).run(metric_request(&["multiply.pnl"]));
    assert_eq!(
        timeout.terminal,
        metrics_read_flow::State::UnavailableTimeout
    );
    assert_eq!(timeout.result_class.terminal_state(), timeout.terminal);
    assert_eq!(
        timeout.collection.evidence.outcome,
        EvidenceOutcome::TimedOut
    );

    let mut refusal_table = MetricTable::new();
    refusal_table.fail(
        metric_key(),
        FieldId::new("multiply.pnl"),
        StopReason::Rejected,
        "source refused",
    );
    let refusal = MetricsReadTask::new(&refusal_table).run(metric_request(&["multiply.pnl"]));
    assert_eq!(refusal.terminal, metrics_read_flow::State::Refused);
    assert_eq!(
        refusal.collection.evidence.outcome,
        EvidenceOutcome::Rejected
    );

    // Wrong source unit is an error-format contract violation.
    let mut error_table = MetricTable::new();
    error_table.insert(metric_fact("multiply.net_value", "5", Unit::Text));
    let error_format =
        MetricsReadTask::new(&error_table).run(metric_request(&["multiply.net_value"]));
    assert_eq!(error_format.terminal, metrics_read_flow::State::Refused);
    assert_eq!(
        error_format.collection.evidence.outcome,
        EvidenceOutcome::Rejected
    );
    assert!(
        error_format
            .collection
            .evidence
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::ContractViolation)
    );

    let mut partial_table = MetricTable::new();
    partial_table.insert(metric_fact("multiply.net_value", "500", Unit::Usd));
    partial_table.fail(
        metric_key(),
        FieldId::new("multiply.pnl"),
        StopReason::Timeout,
        "metrics timed out",
    );
    let partial = MetricsReadTask::new(&partial_table)
        .run(metric_request(&["multiply.net_value", "multiply.pnl"]));
    assert_eq!(partial.terminal, metrics_read_flow::State::PartialAnswers);
    assert_eq!(
        partial.collection.evidence.outcome,
        EvidenceOutcome::Partial(StopReason::Timeout)
    );
    assert!(
        partial
            .collection
            .evidence
            .observations
            .iter()
            .any(|observation| observation.field.as_str() == "multiply.net_value")
    );
}
