//! Contract tests for the metrics plugin task machine.

use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::PAGE_VERSION;
use kamino_agent_data::shapes::*;
use kamino_agent_kernel::{MachineSpec, validate_machine};
use kamino_agent_plugin_metrics::{
    MetricFact, MetricLookup, MetricQuality, MetricTable, MetricsReadTask, MetricsSource,
    metrics_read_flow,
};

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
    let first = MetricsReadTask::new(&table).run(metric_request());
    let second = MetricsReadTask::new(&RecordedMetrics).run(metric_request());
    assert_eq!(first.terminal, metrics_read_flow::State::CompleteAnswers);
    assert_eq!(first.result_class.terminal_state(), first.terminal);
    assert_eq!(first.collection.evidence.outcome, EvidenceOutcome::Complete);
    assert_eq!(second.terminal, first.terminal);
    assert_eq!(second.result_class, first.result_class);
    assert_eq!(second.collection, first.collection);
}
