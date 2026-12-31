//! Bounded exhaustive contract check for the RPC exchange state machine.

use uniclaviger_data::contracts::StopReason;
use uniclaviger_kernel::{IGNORE_TARGET, MachineSpec, REJECT_TARGET};
use uniclaviger_rpc::rpc_exchange_flow::{Event, State};
use uniclaviger_rpc::{
    RpcCallOutcome, RpcResultClass, RpcTaskOutcome, ScanAccountsResultClass, position_batch_flow,
    position_read_flow, rpc_exchange_flow, scan_accounts_flow,
};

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

fn declared_target<'a>(spec: &'a MachineSpec, state: &str, event: &str) -> Option<&'a str> {
    spec.transitions
        .iter()
        .find(|transition| transition.from == state && transition.event == event)
        .map(|transition| transition.target)
}

fn declared_step(target: &str) -> Option<&str> {
    if target == REJECT_TARGET || target == IGNORE_TARGET {
        None
    } else {
        Some(target)
    }
}

#[test]
fn every_state_event_cell_matches_the_declared_transition_table() {
    let spec = &rpc_exchange_flow::SPEC;
    uniclaviger_kernel::validate_machine(spec).unwrap();
    assert!(
        spec.open.is_empty(),
        "rpc_exchange_flow must close open states"
    );
    // Exhaust the full finite state x event product.
    for state in State::ALL {
        for event in Event::ALL {
            let declared = declared_target(spec, state.name(), event.name());
            if !spec.terminal.contains(&state.name()) {
                assert!(
                    declared.is_some(),
                    "missing explicit cell ({}, {})",
                    state.name(),
                    event.name()
                );
            }
            let actual = state.step(*event).map(State::name);
            assert_eq!(
                actual,
                declared.and_then(declared_step),
                "cell ({}, {}) disagrees with declaration",
                state.name(),
                event.name()
            );
        }
    }
}

#[test]
fn terminal_states_accept_no_events_and_no_event_waits_or_repeats() {
    let spec = &rpc_exchange_flow::SPEC;
    let terminals = spec.terminal;
    for state in State::ALL {
        for event in Event::ALL {
            if terminals.contains(&state.name()) {
                assert_eq!(
                    state.step(*event),
                    None,
                    "terminal state {} must not accept {}",
                    state.name(),
                    event.name()
                );
            }
            let lower_state = state.name().to_ascii_lowercase();
            let lower_event = event.name().to_ascii_lowercase();
            for forbidden in ["wait", "retry", "backoff", "sleep", "poll"] {
                assert!(!lower_state.contains(forbidden), "{}", state.name());
                assert!(!lower_event.contains(forbidden), "{}", event.name());
            }
        }
    }
}

#[test]
fn all_declared_paths_are_acyclic_bounded_and_reach_every_state() {
    let spec = &rpc_exchange_flow::SPEC;
    let initial = state_by_name(spec.initial);
    let mut visited = Vec::new();
    let mut terminal_paths = 0usize;
    let mut max_depth = 0usize;

    fn walk(
        state: State,
        depth: usize,
        path: &mut Vec<State>,
        visited: &mut Vec<State>,
        terminal_paths: &mut usize,
        max_depth: &mut usize,
    ) {
        let spec = &rpc_exchange_flow::SPEC;
        let is_terminal = spec.terminal.contains(&state.name());
        // No cycles: a state may not repeat on a path.
        assert!(
            !path.contains(&state),
            "cycle detected at {} in {:?}",
            state.name(),
            path.iter().map(|state| state.name()).collect::<Vec<_>>()
        );
        if !visited.contains(&state) {
            visited.push(state);
        }
        if is_terminal {
            *terminal_paths += 1;
            *max_depth = (*max_depth).max(depth);
            return;
        }
        path.push(state);
        for event in Event::ALL {
            if let Some(next) = state.step(*event) {
                walk(next, depth + 1, path, visited, terminal_paths, max_depth);
            }
        }
        path.pop();
    }

    let mut path = Vec::new();
    walk(
        initial,
        0,
        &mut path,
        &mut visited,
        &mut terminal_paths,
        &mut max_depth,
    );

    assert_eq!(visited.len(), State::ALL.len(), "some state is unreachable");
    for terminal in spec.terminal {
        assert!(
            visited.contains(&state_by_name(terminal)),
            "terminal {terminal} unreachable"
        );
    }
    assert!(terminal_paths > 0);
    assert!(
        max_depth <= State::ALL.len(),
        "path length {max_depth} is not bounded by state count"
    );
    assert_eq!(max_depth, 5, "declared machine has fixed five-stage depth");
}

#[test]
fn every_result_class_survives_outcome_construction() {
    let cases = [
        (
            RpcResultClass::Complete,
            RpcCallOutcome {
                result_class: RpcResultClass::Complete,
                context_slot: None,
                accounts: Vec::new(),
                next_cursor: None,
                stop_reason: None,
            },
        ),
        (
            RpcResultClass::UnavailableTimeout,
            RpcCallOutcome {
                result_class: RpcResultClass::UnavailableTimeout,
                context_slot: None,
                accounts: Vec::new(),
                next_cursor: None,
                stop_reason: Some(StopReason::Timeout),
            },
        ),
        (
            RpcResultClass::Refused,
            RpcCallOutcome {
                result_class: RpcResultClass::Refused,
                context_slot: None,
                accounts: Vec::new(),
                next_cursor: None,
                stop_reason: Some(StopReason::Rejected),
            },
        ),
        (
            RpcResultClass::StoppedByBudget,
            RpcCallOutcome {
                result_class: RpcResultClass::StoppedByBudget,
                context_slot: None,
                accounts: Vec::new(),
                next_cursor: None,
                stop_reason: Some(StopReason::LimitReached),
            },
        ),
        (
            RpcResultClass::StoppedDuplicateCursor,
            RpcCallOutcome {
                result_class: RpcResultClass::StoppedDuplicateCursor,
                context_slot: None,
                accounts: Vec::new(),
                next_cursor: None,
                stop_reason: Some(StopReason::DuplicateCursor),
            },
        ),
        (
            RpcResultClass::Failed,
            RpcCallOutcome {
                result_class: RpcResultClass::Failed,
                context_slot: None,
                accounts: Vec::new(),
                next_cursor: None,
                stop_reason: Some(StopReason::SourceFailed),
            },
        ),
        (
            RpcResultClass::Unsupported,
            RpcCallOutcome {
                result_class: RpcResultClass::Unsupported,
                context_slot: None,
                accounts: Vec::new(),
                next_cursor: None,
                stop_reason: Some(StopReason::Unsupported),
            },
        ),
    ];
    for (class, outcome) in cases {
        let terminal = state_by_name(class.terminal_state().name());
        let _ = event_by_name("Accept");
        let task = RpcTaskOutcome::new(terminal, outcome.clone());
        assert_eq!(task.terminal, terminal);
        assert_eq!(task.result_class, class);
        assert_eq!(task.outcome, outcome);
    }
}

#[test]
fn t31_position_batch_machine_is_exhaustively_bounded_and_closed() {
    use position_batch_flow::{Event as BatchEvent, State as BatchState};

    let spec = &position_batch_flow::SPEC;
    uniclaviger_kernel::validate_machine(spec).unwrap();
    assert!(
        spec.open.is_empty(),
        "position_batch_flow must close open states"
    );
    // Exhaust the full finite state x event product against the declaration.
    for state in BatchState::ALL {
        for event in BatchEvent::ALL {
            let declared = declared_target(spec, state.name(), event.name());
            if !spec.terminal.contains(&state.name()) {
                assert!(
                    declared.is_some(),
                    "missing explicit cell ({}, {})",
                    state.name(),
                    event.name()
                );
            }
            let actual = state.step(*event).map(BatchState::name);
            assert_eq!(
                actual,
                declared.and_then(declared_step),
                "cell ({}, {}) disagrees with declaration",
                state.name(),
                event.name()
            );
            for forbidden in ["wait", "retry", "backoff", "sleep", "poll", "schedule"] {
                assert!(
                    !state.name().to_ascii_lowercase().contains(forbidden),
                    "{}",
                    state.name()
                );
                assert!(
                    !event.name().to_ascii_lowercase().contains(forbidden),
                    "{}",
                    event.name()
                );
            }
        }
    }
    for state in BatchState::ALL {
        if spec.terminal.contains(&state.name()) {
            for event in BatchEvent::ALL {
                assert_eq!(
                    state.step(*event),
                    None,
                    "terminal state {} must reject {}",
                    state.name(),
                    event.name()
                );
            }
        }
    }

    fn walk(
        state: BatchState,
        depth: usize,
        path: &mut Vec<BatchState>,
        visited: &mut Vec<BatchState>,
        terminal_paths: &mut usize,
        max_depth: &mut usize,
    ) {
        let spec = &position_batch_flow::SPEC;
        assert!(!path.contains(&state), "cycle detected at {}", state.name());
        if !visited.contains(&state) {
            visited.push(state);
        }
        if spec.terminal.contains(&state.name()) {
            *terminal_paths += 1;
            *max_depth = (*max_depth).max(depth);
            return;
        }
        path.push(state);
        for event in BatchEvent::ALL {
            if let Some(next) = state.step(*event) {
                walk(next, depth + 1, path, visited, terminal_paths, max_depth);
            }
        }
        path.pop();
    }

    let initial = BatchState::ALL
        .iter()
        .copied()
        .find(|state| state.name() == spec.initial)
        .unwrap();
    let mut path = Vec::new();
    let mut visited = Vec::new();
    let mut terminal_paths = 0usize;
    let mut max_depth = 0usize;
    walk(
        initial,
        0,
        &mut path,
        &mut visited,
        &mut terminal_paths,
        &mut max_depth,
    );

    assert_eq!(visited.len(), BatchState::ALL.len(), "unreachable state");
    for terminal in spec.terminal {
        assert!(
            visited.iter().any(|state| state.name() == *terminal),
            "terminal {terminal} unreachable"
        );
    }
    assert!(terminal_paths > 0);
    assert!(max_depth <= BatchState::ALL.len());
    assert!(
        spec.open.is_empty(),
        "position_batch_flow must not use open states"
    );

    // The read flow remains valid alongside the batch flow; result classes map
    // to their declared read terminals without overlap confusion.
    let read_spec = &position_read_flow::SPEC;
    uniclaviger_kernel::validate_machine(read_spec).unwrap();
    assert!(
        read_spec.open.is_empty(),
        "position_read_flow must close open states"
    );
    for state in position_read_flow::State::ALL {
        if read_spec.terminal.contains(&state.name()) {
            continue;
        }
        for event in position_read_flow::Event::ALL {
            let declared = declared_target(read_spec, state.name(), event.name());
            assert!(
                declared.is_some(),
                "missing explicit read cell ({}, {})",
                state.name(),
                event.name()
            );
            assert_eq!(
                state.step(*event).map(position_read_flow::State::name),
                declared.and_then(declared_step),
                "read cell ({}, {}) disagrees with declaration",
                state.name(),
                event.name()
            );
        }
    }
}

#[test]
fn scan_accounts_machine_is_exhaustively_closed_and_bounded() {
    use scan_accounts_flow::{Event as ScanEvent, State as ScanState};

    let spec = &scan_accounts_flow::SPEC;
    uniclaviger_kernel::validate_machine(spec).unwrap();
    assert!(
        spec.open.is_empty(),
        "scan_accounts_flow must close open states"
    );
    for state in ScanState::ALL {
        for event in ScanEvent::ALL {
            let declared = declared_target(spec, state.name(), event.name());
            if !spec.terminal.contains(&state.name()) {
                assert!(
                    declared.is_some(),
                    "missing explicit scan cell ({}, {})",
                    state.name(),
                    event.name()
                );
            }
            assert_eq!(
                state.step(*event).map(ScanState::name),
                declared.and_then(declared_step),
                "scan cell ({}, {}) disagrees with declaration",
                state.name(),
                event.name()
            );
            for forbidden in ["wait", "retry", "backoff", "sleep", "poll", "schedule"] {
                assert!(
                    !state.name().to_ascii_lowercase().contains(forbidden),
                    "{}",
                    state.name()
                );
                assert!(
                    !event.name().to_ascii_lowercase().contains(forbidden),
                    "{}",
                    event.name()
                );
            }
        }
        if spec.terminal.contains(&state.name()) {
            for event in ScanEvent::ALL {
                assert_eq!(
                    state.step(*event),
                    None,
                    "terminal scan state {} must reject {}",
                    state.name(),
                    event.name()
                );
            }
        }
    }
    let classes = [
        ScanAccountsResultClass::Complete,
        ScanAccountsResultClass::UnavailableTimeout,
        ScanAccountsResultClass::Refused,
        ScanAccountsResultClass::StoppedByBudget,
        ScanAccountsResultClass::StoppedDuplicateCursor,
        ScanAccountsResultClass::Failed,
        ScanAccountsResultClass::Unsupported,
    ];
    for class in classes {
        let terminal = class.terminal_state();
        assert_eq!(
            ScanAccountsResultClass::from_terminal(terminal),
            Some(class)
        );
    }

    fn walk(
        state: ScanState,
        depth: usize,
        path: &mut Vec<ScanState>,
        visited: &mut Vec<ScanState>,
        terminal_paths: &mut usize,
        max_depth: &mut usize,
    ) {
        let spec = &scan_accounts_flow::SPEC;
        assert!(!path.contains(&state), "cycle detected at {}", state.name());
        if !visited.contains(&state) {
            visited.push(state);
        }
        if spec.terminal.contains(&state.name()) {
            *terminal_paths += 1;
            *max_depth = (*max_depth).max(depth);
            return;
        }
        path.push(state);
        for event in ScanEvent::ALL {
            if let Some(next) = state.step(*event) {
                walk(next, depth + 1, path, visited, terminal_paths, max_depth);
            }
        }
        path.pop();
    }

    let initial = ScanState::ALL
        .iter()
        .copied()
        .find(|state| state.name() == spec.initial)
        .unwrap();
    let mut path = Vec::new();
    let mut visited = Vec::new();
    let mut terminal_paths = 0usize;
    let mut max_depth = 0usize;
    walk(
        initial,
        0,
        &mut path,
        &mut visited,
        &mut terminal_paths,
        &mut max_depth,
    );
    assert_eq!(
        visited.len(),
        ScanState::ALL.len(),
        "unreachable scan state"
    );
    for terminal in spec.terminal {
        assert!(
            visited.iter().any(|state| state.name() == *terminal),
            "terminal {terminal} unreachable"
        );
    }
    assert!(terminal_paths > 0);
    assert!(max_depth <= ScanState::ALL.len());
    assert_eq!(max_depth, 5, "scan machine has fixed five-stage depth");
}
