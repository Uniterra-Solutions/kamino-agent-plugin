//! Exhaustive and property-based tests for KLend pure judgement.

use std::collections::BTreeSet;

use kamino_agent_data::contracts::{EvidenceOutcome, StopReason};
use kamino_agent_plugin_klend::fixed::{
    FixedPointError, SCALE_SF, ScaledFactor, accrue_borrow_sf, liquidity_sf, render_atoms,
};
use kamino_agent_plugin_klend::{KlendResultClass, classify_klend_outcome, klend_read_flow};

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
// KLend pure judgement
// ---------------------------------------------------------------------------

#[test]
fn klend_result_classes_are_exhaustive_including_undecidable() {
    let mut classes = BTreeSet::new();
    for outcome in all_outcomes() {
        for processing_undecidable in [false, true] {
            let (class, event) = classify_klend_outcome(outcome, processing_undecidable);
            let terminal = klend_read_flow::State::Finalizing
                .step(event)
                .expect("finalizing declares every KLend result event");
            assert_eq!(terminal, class.terminal_state());
            assert_eq!(KlendResultClass::from_terminal(terminal), Some(class));
            if class == KlendResultClass::Undecidable {
                assert_eq!(outcome, EvidenceOutcome::Failed);
                assert!(processing_undecidable);
            }
            classes.insert(class.terminal_state().name());
        }
    }
    assert_eq!(
        classes,
        [
            "EvidenceComplete",
            "EvidenceWithDifferences",
            "Undecidable",
            "Failed",
            "Refused",
            "UnavailableTimeout",
            "StoppedByBudget",
            "StoppedDuplicateCursor",
            "Unsupported",
        ]
        .into_iter()
        .collect::<BTreeSet<_>>()
    );
}

#[test]
fn klend_fixed_point_properties_hold_over_deterministic_inputs() {
    let one = ScaledFactor::one();
    let scaled = ScaledFactor::from_u128_sf(SCALE_SF * 9 / 8);
    let mut seed = 0x1234_5678_u64;
    for _ in 0..2_000 {
        seed = seed
            .wrapping_mul(2862933555777941757)
            .wrapping_add(3037000493);
        let available = seed % 1_000_000;
        let borrowed = u128::from((seed >> 8) % 1_000_000);
        let fee = u128::from((seed >> 16) % 10_000);
        let liquidity = liquidity_sf(available, borrowed, fee, fee, fee).unwrap();
        let expected = u128::from(available) * SCALE_SF + borrowed - fee * 3;
        assert_eq!(liquidity, expected);

        let amount = u128::from((seed >> 24) % 1_000_000);
        assert_eq!(accrue_borrow_sf(amount, one, one).unwrap(), amount);
        assert_eq!(
            accrue_borrow_sf(amount, one, scaled).unwrap(),
            amount * 9 / 8
        );
        assert_eq!(
            accrue_borrow_sf(amount, ScaledFactor::from_u128_sf(0), one),
            Err(FixedPointError::ZeroFactor)
        );
        assert_eq!(
            accrue_borrow_sf(amount, scaled, one),
            Err(FixedPointError::FactorRegression)
        );
        let rendered = render_atoms(amount, 9);
        assert!(!rendered.as_str().starts_with('.'));
        assert!(!rendered.as_str().ends_with('.'));
    }
}
