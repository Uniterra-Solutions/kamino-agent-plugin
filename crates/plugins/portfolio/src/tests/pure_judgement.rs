//! Exhaustive tests for portfolio pure judgement.

use std::collections::BTreeSet;

use crate::task::{
    PortfolioResultClass, aggregate_portfolio_outcome, classify_portfolio_outcome,
    portfolio_read_flow,
};
use kamino_agent_data::contracts::{EvidenceOutcome, StopReason};

const ALL_STOPS: [StopReason; 5] = [
    StopReason::Timeout,
    StopReason::Rejected,
    StopReason::LimitReached,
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
        EvidenceOutcome::Failed,
    ];
    out.extend(ALL_STOPS.iter().map(|stop| EvidenceOutcome::Partial(*stop)));
    out
}

#[test]
fn portfolio_outcome_aggregation_is_exhaustive() {
    let first_stops: Vec<Option<StopReason>> = std::iter::once(None)
        .chain(ALL_STOPS.iter().copied().map(Some))
        .collect();
    for first in &first_stops {
        for all_equal in [false, true] {
            for had_responded in [false, true] {
                for had_gap in [false, true] {
                    let outcome =
                        aggregate_portfolio_outcome(*first, all_equal, had_responded, had_gap);
                    let expected = match first {
                        Some(stop) if had_responded => EvidenceOutcome::Partial(*stop),
                        Some(stop) if all_equal => match stop {
                            StopReason::Timeout => EvidenceOutcome::TimedOut,
                            StopReason::Rejected => EvidenceOutcome::Rejected,
                            StopReason::LimitReached => EvidenceOutcome::LimitReached,
                            StopReason::Unsupported => EvidenceOutcome::Unsupported,
                            StopReason::SourceFailed => EvidenceOutcome::Failed,
                            _ => EvidenceOutcome::Partial(*stop),
                        },
                        Some(stop) => EvidenceOutcome::Partial(*stop),
                        None if had_gap => EvidenceOutcome::Partial(StopReason::SourceFailed),
                        None => EvidenceOutcome::Complete,
                    };
                    assert_eq!(
                        outcome, expected,
                        "first={first:?} all_equal={all_equal} responded={had_responded} gap={had_gap}"
                    );
                }
            }
        }
    }
}

#[test]
fn portfolio_result_classes_are_exhaustive_and_reach_declared_terminals() {
    let outcomes = all_outcomes();
    let mut classes = BTreeSet::new();
    for outcome in outcomes {
        let (class, event) = classify_portfolio_outcome(outcome);
        let terminal = portfolio_read_flow::State::Finalizing
            .step(event)
            .expect("finalizing declares every result event");
        assert_eq!(terminal, class.terminal_state());
        assert_eq!(PortfolioResultClass::from_terminal(terminal), Some(class));
        classes.insert(class.terminal_state().name());
    }
    assert_eq!(
        classes,
        [
            "CompleteEvidence",
            "PartialEvidence",
            "Refused",
            "UnavailableTimeout",
            "Unsupported",
            "LimitReached",
            "Failed",
        ]
        .into_iter()
        .collect::<BTreeSet<_>>()
    );
}
