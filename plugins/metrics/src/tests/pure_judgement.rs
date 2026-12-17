//! Exhaustive and property-based tests for metrics pure judgement.

use std::collections::BTreeSet;

use crate::ratio_as_percent;
use crate::task::{
    MetricsResultClass, aggregate_metrics_outcome, classify_metrics_outcome,
    evidence_outcome as metrics_evidence_outcome, metrics_read_flow,
};
use kamino_agent_data::contracts::{EvidenceOutcome, StopReason};
use kamino_agent_data::shapes::ExactDecimal;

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
    let semantics = kamino_agent_data::positions::value_semantics();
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
