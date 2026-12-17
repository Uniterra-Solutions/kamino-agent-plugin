//! Exhaustive and property-based tests for portfolio pure judgement.

use std::collections::BTreeSet;

use crate::reader::{PageContinuation, decide_page_continuation};
use crate::task::{
    PortfolioResultClass, aggregate_portfolio_outcome, classify_portfolio_outcome,
    portfolio_read_flow,
};
use kamino_agent_data::contracts::{EvidenceOutcome, StopReason};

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
// Portfolio pure judgement
// ---------------------------------------------------------------------------

#[test]
fn portfolio_pagination_decision_golden_table_and_properties() {
    let mut seen = BTreeSet::new();
    assert_eq!(decide_page_continuation(false, 0, 64, None, &seen), None);
    assert_eq!(
        decide_page_continuation(false, 64, 1, Some("x"), &seen),
        None
    );
    assert_eq!(
        decide_page_continuation(true, 1, 1, Some("x"), &seen),
        Some(PageContinuation::StopLimitReached),
        "page budget check precedes cursor check"
    );
    assert_eq!(
        decide_page_continuation(true, 0, 64, None, &seen),
        Some(PageContinuation::StopMissingCursor)
    );
    assert_eq!(
        decide_page_continuation(true, 0, 64, Some(""), &seen),
        Some(PageContinuation::StopDuplicateCursor)
    );
    assert_eq!(
        decide_page_continuation(true, 0, 64, Some("c1"), &seen),
        Some(PageContinuation::Continue("c1".to_string()))
    );
    seen.insert("c1".to_string());
    assert_eq!(
        decide_page_continuation(true, 0, 64, Some("c1"), &seen),
        Some(PageContinuation::StopDuplicateCursor)
    );

    // Deterministic property sweep over bounded cursor/counter space.
    let mut seed = 0x5eed_u64;
    for _ in 0..5_000 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let has_next = (seed & 1) == 0;
        let pages = ((seed >> 1) % 4) as usize;
        let max_pages = 1 + ((seed >> 3) % 4) as usize;
        let cursor_case = (seed >> 5) % 4;
        let mut requested = BTreeSet::new();
        if (seed >> 7) & 1 == 0 {
            requested.insert("a".to_string());
        }
        let cursor = match cursor_case {
            0 => None,
            1 => Some(""),
            2 => Some("a"),
            _ => Some("b"),
        };
        let decision = decide_page_continuation(has_next, pages, max_pages, cursor, &requested);
        if !has_next {
            assert_eq!(decision, None);
            continue;
        }
        match decision.expect("has_next must produce a decision") {
            PageContinuation::Continue(next) => {
                assert!(!next.is_empty());
                assert!(!requested.contains(&next));
                assert!(pages < max_pages);
            }
            PageContinuation::StopLimitReached => assert!(pages >= max_pages),
            PageContinuation::StopMissingCursor => {
                assert!(pages < max_pages);
                assert_eq!(cursor, None);
            }
            PageContinuation::StopDuplicateCursor => {
                assert!(pages < max_pages);
                let next = cursor.expect("duplicate cursor requires a cursor");
                assert!(next.is_empty() || requested.contains(next));
            }
        }
    }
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
                            StopReason::DuplicateCursor => EvidenceOutcome::DuplicateCursor,
                            StopReason::Unsupported => EvidenceOutcome::Unsupported,
                            StopReason::SourceFailed => EvidenceOutcome::Failed,
                            StopReason::PaginationInterrupted => {
                                EvidenceOutcome::Partial(StopReason::PaginationInterrupted)
                            }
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
            "StoppedByBudget",
            "StoppedDuplicateCursor",
            "Failed",
        ]
        .into_iter()
        .collect::<BTreeSet<_>>()
    );
}
