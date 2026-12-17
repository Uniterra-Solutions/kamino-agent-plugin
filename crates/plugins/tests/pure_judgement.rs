//! Exhaustive and property-based tests for pure plugin judgement functions.
//! No I/O, network, filesystem or hidden clock is touched.

use std::collections::BTreeSet;

use kamino_agent_data::contracts::ConfirmationOutcome;
use kamino_agent_data::contracts::{
    BindingChange, ConditionalWriteProposal, EvidenceOutcome, StopReason, WriteConflict,
};
use kamino_agent_data::shapes::*;
use kamino_agent_plugins::klend::fixed::{
    FixedPointError, SCALE_SF, ScaledFactor, accrue_borrow_sf, liquidity_sf, render_atoms,
};
use kamino_agent_plugins::klend::{KlendResultClass, classify_klend_outcome, klend_read_flow};
use kamino_agent_plugins::metrics::{
    MetricsResultClass, aggregate_metrics_outcome, classify_metrics_outcome,
    metrics_evidence_outcome, ratio_as_percent,
};
use kamino_agent_plugins::portfolio::{
    PageContinuation, PortfolioResultClass, aggregate_portfolio_outcome,
    classify_portfolio_outcome, decide_page_continuation, portfolio_read_flow,
};
use kamino_agent_plugins::store::{
    ConditionalWritePlan, encode_path_component, plan_conditional_write,
};
use kamino_agent_plugins::terminal::{
    format_timestamp, multiply_decimal_by_100, parse_address_input, parse_confirmation_answer,
};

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
        let terminal = kamino_agent_plugins::metrics::metrics_read_flow::State::Finalizing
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

// ---------------------------------------------------------------------------
// Store pure judgement
// ---------------------------------------------------------------------------

#[test]
fn store_conditional_write_plan_is_exhaustive_and_sound() {
    let wallet_a = WalletAddress::parse("4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a").unwrap();
    let wallet_b = WalletAddress::parse("8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH").unwrap();
    let bindings = [
        Binding::unbound(Revision(0)),
        Binding::unbound(Revision(1)),
        Binding::bound(Revision(0), wallet_a.clone()),
        Binding::bound(Revision(1), wallet_a.clone()),
        Binding::cleared(Revision(0)),
        Binding::cleared(Revision(2)),
    ];
    let changes = [
        BindingChange::Set(wallet_a.clone()),
        BindingChange::Set(wallet_b.clone()),
        BindingChange::Clear,
    ];
    let scope = Scope::new("config-pure", Network::MainnetBeta);
    for current in &bindings {
        for expected in [Revision(0), Revision(1), Revision(2)] {
            for change in &changes {
                let proposal = ConditionalWriteProposal {
                    scope: scope.clone(),
                    expected_revision: expected,
                    change: change.clone(),
                };
                let plan = plan_conditional_write(current, &proposal);
                if expected != current.revision {
                    assert_eq!(
                        plan,
                        ConditionalWritePlan::Conflict(WriteConflict {
                            expected,
                            actual: current.revision
                        })
                    );
                    continue;
                }
                match plan {
                    ConditionalWritePlan::NoOp(revision) => {
                        assert_eq!(revision, current.revision);
                        match change {
                            BindingChange::Set(wallet) => {
                                assert_eq!(current.wallet(), Some(wallet))
                            }
                            BindingChange::Clear => {
                                assert!(!matches!(current.state, BindingState::Bound(_)))
                            }
                        }
                    }
                    ConditionalWritePlan::Write(next) => {
                        assert_eq!(next.revision, current.revision.next());
                        match change {
                            BindingChange::Set(wallet) => {
                                assert_eq!(next.wallet(), Some(wallet))
                            }
                            BindingChange::Clear => {
                                assert_eq!(next.state, BindingState::Cleared)
                            }
                        }
                    }
                    ConditionalWritePlan::Conflict(_) => panic!("revisions matched"),
                }
            }
        }
    }
}

#[test]
fn store_path_component_encoding_never_escapes_or_repeats_separators() {
    let mut seed = 0xabcd_u64;
    for _ in 0..5_000 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let len = (seed % 24) as usize;
        let mut raw = String::new();
        for index in 0..len {
            let byte = ((seed >> ((index % 8) * 8)) & 0xFF) as u8;
            raw.push(char::from(byte));
            if byte == b'/' || byte == b'.' || byte == b'%' {
                // Ensure interesting path-like inputs appear frequently.
            }
        }
        for candidate in [
            raw,
            "/".to_string(),
            "..".to_string(),
            "a/b".to_string(),
            String::new(),
        ] {
            let encoded = encode_path_component(&candidate);
            assert!(!encoded.is_empty());
            assert!(!encoded.contains('/'));
            assert!(!encoded.contains('.'));
            assert!(!encoded.contains(std::path::MAIN_SEPARATOR));
            assert!(
                encoded
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || ch == '%')
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Terminal pure judgement
// ---------------------------------------------------------------------------

#[test]
fn terminal_confirmations_and_decimals_are_exhaustive() {
    let cases = [
        ("yes", ConfirmationOutcome::Confirmed),
        ("YES\n", ConfirmationOutcome::Confirmed),
        (" y \r\n", ConfirmationOutcome::Confirmed),
        ("no", ConfirmationOutcome::Cancelled),
        ("N", ConfirmationOutcome::Cancelled),
        ("", ConfirmationOutcome::Unconfirmed),
        ("maybe", ConfirmationOutcome::Unconfirmed),
        ("yes please", ConfirmationOutcome::Unconfirmed),
        ("true", ConfirmationOutcome::Unconfirmed),
    ];
    for (raw, expected) in cases {
        assert_eq!(parse_confirmation_answer(raw), expected, "input {raw:?}");
    }

    for (raw, expected) in [
        ("0", "0"),
        ("-0", "-0"),
        ("0.0446", "4.46"),
        ("-0.0446", "-4.46"),
        ("0.5", "50"),
        ("12", "1200"),
        ("0.000001", "0.0001"),
        ("-0.000000001", "-0.0000001"),
        ("100", "10000"),
    ] {
        assert_eq!(multiply_decimal_by_100(raw), expected, "input {raw}");
    }
}

#[test]
fn terminal_timestamp_and_redaction_properties_hold() {
    assert_eq!(
        format_timestamp(Timestamp::from_millis(0)),
        "1970-01-01T00:00:00.000Z"
    );
    assert_eq!(
        format_timestamp(Timestamp::from_millis(1_700_000_000_000)),
        "2023-11-14T22:13:20.000Z"
    );
    assert_eq!(
        format_timestamp(Timestamp::from_millis(1_700_000_000_123)),
        "2023-11-14T22:13:20.123Z"
    );
    for millis in (-500_000..500_000).step_by(997) {
        let rendered = format_timestamp(Timestamp::from_millis(millis));
        assert_eq!(
            rendered.len(),
            24,
            "unexpected format for {millis}: {rendered}"
        );
        assert!(rendered.ends_with('Z'));
        assert_eq!(&rendered[4..5], "-");
        assert_eq!(&rendered[7..8], "-");
        assert_eq!(&rendered[10..11], "T");
        assert_eq!(&rendered[13..14], ":");
        assert_eq!(&rendered[16..17], ":");
        assert_eq!(&rendered[19..20], ".");
    }

    for raw in [
        "[11,22,33,44,55,66,77,88]",
        "1GMkH3brNXiNNs1tiFZHu4yZSRrzJwxi5wB9bHFtMinfCXNnR1adh8Vo8NTheK4evneedH4qmvjeqcBBNAefgS",
        "not-base58-0OIl",
        "1234",
        "",
    ] {
        let result = parse_address_input(raw);
        match result {
            kamino_agent_data::contracts::ProcessResult::Refused(error) => {
                assert!(!error.message.contains(raw) || raw.is_empty());
                assert_eq!(
                    error.message,
                    "invalid public address: provide a Solana Base58 public address (32 bytes), never a secret key"
                );
            }
            other => panic!("expected refused for {raw:?}, got {other:?}"),
        }
    }
}
