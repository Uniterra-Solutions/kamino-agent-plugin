//! Record-and-replay tests for the metrics plugin.

use crate::task::metrics_read_flow;
use crate::{MetricFact, MetricQuality, MetricTable, MetricsReadTask, ratio_as_percent};
use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::{
    CONTRACT_VERSION, FieldCatalog, FieldContract, FieldSource, FieldVerification, PAGE_VERSION,
    REFERENCE_DATE,
};
use uniclaviger_data::shapes::*;

fn field_catalog() -> FieldCatalog {
    FieldCatalog {
        page_version: PAGE_VERSION.to_string(),
        contract_version: CONTRACT_VERSION.to_string(),
        reference_date: REFERENCE_DATE.to_string(),
        fields: vec![FieldContract {
            id: "multiply.leverage".to_string(),
            page_version: PAGE_VERSION.to_string(),
            group: "Test".to_string(),
            display_name: "leverage".to_string(),
            applies_when: "test".to_string(),
            definition: "test".to_string(),
            unit: "Ratio".to_string(),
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
                status: "verified".to_string(),
                source: "test".to_string(),
                note: "test".to_string(),
            },
        }],
        pending_verification: Vec::new(),
    }
}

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
    let outcome = MetricsReadTask::new(&table, &field_catalog()).run(request.clone());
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

    let replay = MetricsReadTask::new(&table, &field_catalog()).run(request);
    assert_eq!(replay.terminal, outcome.terminal);
    assert_eq!(replay.collection, outcome.collection);
}
