//! Exhaustive finite table checks for the T32 Scope decode task machine.

use uniclaviger_kernel::{IGNORE_TARGET, REJECT_TARGET};
use uniclaviger_scope::scope_decode_flow::{Event, State};

fn state_by_name(name: &str) -> State {
    *State::ALL
        .iter()
        .find(|state| state.name() == name)
        .unwrap_or_else(|| panic!("unknown state {name}"))
}

fn event_by_name(name: &str) -> Event {
    *Event::ALL
        .iter()
        .find(|event| event.name() == name)
        .unwrap_or_else(|| panic!("unknown event {name}"))
}

#[test]
fn every_state_event_cell_matches_the_declared_transition_table() {
    let spec = &uniclaviger_scope::scope_decode_flow::SPEC;
    uniclaviger_kernel::validate_machine(spec).unwrap();
    assert_eq!(
        spec.states,
        &[
            "Accepted",
            "CheckingFeed",
            "DecodingEntry",
            "Sealing",
            "Decoded",
            "InvalidRequest",
            "Incomplete",
            "WrongFeed",
            "UnsupportedFormat",
            "MissingPrice",
            "InvalidData",
        ]
    );
    assert_eq!(spec.open, &[] as &[&str]);
    assert_eq!(
        spec.terminal,
        &[
            "Decoded",
            "InvalidRequest",
            "Incomplete",
            "WrongFeed",
            "UnsupportedFormat",
            "MissingPrice",
            "InvalidData",
        ]
    );

    // Exhaust the full finite state x event product.
    for state in State::ALL {
        for event in Event::ALL {
            let declared = spec
                .transitions
                .iter()
                .find(|transition| {
                    transition.from == state.name() && transition.event == event.name()
                })
                .map(|transition| transition.target);
            if !spec.terminal.contains(&state.name()) {
                assert!(
                    declared.is_some(),
                    "missing explicit cell ({}, {})",
                    state.name(),
                    event.name()
                );
            }
            let expected = declared.and_then(|target| {
                if target == REJECT_TARGET || target == IGNORE_TARGET {
                    None
                } else {
                    Some(target)
                }
            });
            let actual = state.step(*event).map(State::name);
            assert_eq!(
                actual,
                expected,
                "cell ({}, {}) disagrees with declaration",
                state.name(),
                event.name()
            );
        }
    }
}

#[test]
fn terminals_are_closed_and_every_undeclared_event_is_explicitly_rejected() {
    let spec = &uniclaviger_scope::scope_decode_flow::SPEC;
    assert!(spec.open.is_empty());
    for state in State::ALL {
        let is_terminal = spec.terminal.contains(&state.name());
        if is_terminal {
            for event in Event::ALL {
                assert_eq!(
                    state.step(*event),
                    None,
                    "terminal state {} must reject {}",
                    state.name(),
                    event.name()
                );
            }
        } else {
            for event in Event::ALL {
                let declared = spec.transitions.iter().any(|transition| {
                    transition.from == state.name() && transition.event == event.name()
                });
                assert!(
                    declared,
                    "state {} event {} must be a declared transition or explicit reject",
                    state.name(),
                    event.name()
                );
            }
        }
    }

    // Specific legal edges from the architecture table.
    let accepted = state_by_name("Accepted");
    assert_eq!(
        accepted.step(event_by_name("RequestValid")),
        Some(state_by_name("CheckingFeed"))
    );
    assert_eq!(
        accepted.step(event_by_name("RequestInvalid")),
        Some(state_by_name("InvalidRequest"))
    );
    let checking = state_by_name("CheckingFeed");
    for (event, target) in [
        ("HeaderValid", "DecodingEntry"),
        ("MissingBytes", "Incomplete"),
        ("IdentityMismatch", "WrongFeed"),
        ("UnsupportedLayout", "UnsupportedFormat"),
        ("MalformedHeader", "InvalidData"),
    ] {
        assert_eq!(
            checking.step(event_by_name(event)),
            Some(state_by_name(target)),
            "{event}"
        );
    }
    let decoding = state_by_name("DecodingEntry");
    for (event, target) in [
        ("MoreEntries", "DecodingEntry"),
        ("FeedFinished", "CheckingFeed"),
        ("AllFinished", "Sealing"),
        ("BadIndex", "InvalidRequest"),
        ("EntryAbsent", "MissingPrice"),
        ("BadValue", "InvalidData"),
    ] {
        assert_eq!(
            decoding.step(event_by_name(event)),
            Some(state_by_name(target)),
            "{event}"
        );
    }
    let sealing = state_by_name("Sealing");
    assert_eq!(
        sealing.step(event_by_name("ExactCoverage")),
        Some(state_by_name("Decoded"))
    );
    assert_eq!(
        sealing.step(event_by_name("CoverageMismatch")),
        Some(state_by_name("Incomplete"))
    );

    // Illegal open-state events are refused by the same table.
    assert_eq!(accepted.step(event_by_name("HeaderValid")), None);
    assert_eq!(checking.step(event_by_name("MoreEntries")), None);
    assert_eq!(decoding.step(event_by_name("ExactCoverage")), None);
    assert_eq!(sealing.step(event_by_name("BadValue")), None);
}

#[test]
fn machine_has_no_scheduling_words_and_every_state_is_reachable() {
    let spec = &uniclaviger_scope::scope_decode_flow::SPEC;
    for name in spec
        .states
        .iter()
        .chain(spec.events.iter())
        .chain(std::iter::once(&spec.name))
    {
        let lower = name.to_ascii_lowercase();
        for forbidden in [
            "wait", "retry", "backoff", "sleep", "poll", "delay", "deadline", "schedule",
            "interval",
        ] {
            assert!(
                !lower.contains(forbidden),
                "scope decode machine has scheduling word {name}"
            );
        }
    }

    // BFS reachability from the declared initial state; loops for MoreEntries
    // and FeedFinished are table edges, bounded externally by consumed items.
    let initial = state_by_name(spec.initial);
    let mut visited = vec![initial];
    let mut frontier = vec![initial];
    while let Some(state) = frontier.pop() {
        for event in Event::ALL {
            if let Some(next) = state.step(*event)
                && !visited.contains(&next)
            {
                visited.push(next);
                frontier.push(next);
            }
        }
    }
    assert_eq!(visited.len(), State::ALL.len(), "some state is unreachable");
    for terminal in spec.terminal {
        assert!(
            visited.contains(&state_by_name(terminal)),
            "terminal {terminal} unreachable"
        );
    }
    // Only two table cycles exist: MoreEntries self-loop inside DecodingEntry
    // and FeedFinished returning from DecodingEntry to CheckingFeed.
    let mut back_edges = Vec::new();
    for state in State::ALL {
        for event in Event::ALL {
            if let Some(next) = state.step(*event) {
                let from_index = State::ALL.iter().position(|item| item == state).unwrap();
                let to_index = State::ALL.iter().position(|item| *item == next).unwrap();
                if to_index <= from_index {
                    back_edges.push((state.name(), event.name(), next.name()));
                }
            }
        }
    }
    back_edges.sort_unstable();
    assert_eq!(
        back_edges,
        vec![
            ("DecodingEntry", "FeedFinished", "CheckingFeed"),
            ("DecodingEntry", "MoreEntries", "DecodingEntry"),
        ]
    );
}
