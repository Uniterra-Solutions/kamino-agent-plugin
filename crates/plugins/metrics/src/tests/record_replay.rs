//! Record-and-replay tests for the metrics plugin.

use crate::task::metrics_read_flow;
use crate::{MetricFact, MetricQuality, MetricTable, MetricsReadTask, ratio_as_percent};
use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::PAGE_VERSION;
use kamino_agent_data::shapes::*;

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const MARKET: &str = "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq";
const NOW: i64 = 1_700_000_000_000;

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/../../../fixtures/positions/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path}: {error}"))
}

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-replay", Network::MainnetBeta)
}

fn target() -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-replay".to_string()),
        scope: scope(),
        wallet: wallet(WALLET_A),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

// ---------------------------------------------------------------------------
// Metrics replay: recorded negative ratio fixture
// ---------------------------------------------------------------------------

fn metric_key() -> PositionKey {
    PositionKey::obligation(
        Network::MainnetBeta,
        wallet(WALLET_A),
        EquityKind::Multiply,
        MARKET,
        "jwV7SyvqCSrVcKibYvurCCWr7DUmT7yRYPmY9QwvrGo",
    )
}

#[test]
fn metrics_replays_recorded_ratio_fixture_without_network() {
    let vectors = fixture("hand-calculated-vectors.json");
    assert!(vectors.contains("\"ratio\": \"-0.0446\""));
    assert!(vectors.contains("\"expected_display\": \"-4.46%\""));

    let mut table = MetricTable::new();
    table.insert(MetricFact {
        observation: Observation {
            key: metric_key(),
            line: None,
            field: FieldId::new("multiply.leverage"),
            value: ObservationValue::Decimal(ExactDecimal::parse("-0.0446").unwrap()),
            unit: Unit::Ratio,
            source: SourceRef {
                origin: SourceOrigin::MetricsApi,
                locator: "fixture:negative_pnl_ratio".to_string(),
            },
            observed_at: Timestamp::from_millis(NOW),
            data_time: None,
            slot: Some(Slot(1000)),
            corroborating_sources: Vec::new(),
        },
        basis: PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::AllTime,
        },
        quality: MetricQuality::Complete,
    });
    let request = MetricsReadRequest {
        target: target(),
        requests: vec![FieldRequest {
            target: target(),
            key: metric_key(),
            fields: vec![FieldId::new("multiply.leverage")],
            pricing: PricingBasis {
                currency: Currency::Usd,
                period: ObservationPeriod::AllTime,
            },
        }],
    };
    let outcome = MetricsReadTask::new(&table).run(request.clone());
    assert_eq!(outcome.terminal, metrics_read_flow::State::CompleteAnswers);
    assert_eq!(outcome.result_class.terminal_state(), outcome.terminal);
    assert_eq!(
        outcome.collection.evidence.outcome,
        EvidenceOutcome::Complete
    );
    let observation = outcome
        .collection
        .evidence
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == "multiply.leverage")
        .expect("recorded metric observation");
    let ObservationValue::Decimal(ratio) = &observation.value else {
        panic!("expected decimal ratio, got {:?}", observation.value);
    };
    let rendered = ratio_as_percent(ratio);
    assert_eq!(rendered, "-4.46%");

    let replay = MetricsReadTask::new(&table).run(request);
    assert_eq!(replay.terminal, outcome.terminal);
    assert_eq!(replay.collection, outcome.collection);
}
