//! Bounded exhaustive contract check for the RPC exchange state machine.

use uniclaviger_data::contracts::StopReason;
use uniclaviger_kernel::{IGNORE_TARGET, MachineSpec, REJECT_TARGET};
use uniclaviger_rpc::read_account_flow::{Event, State};
use uniclaviger_rpc::{
    ReadAccountOutcome, ReadAccountResultClass, ReadBatchResultClass, ScanAccountsResultClass,
    check_network_flow, position_read_flow, read_account_flow, read_batch_flow,
    read_transaction_flow, scan_accounts_flow,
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
    let spec = &read_account_flow::SPEC;
    uniclaviger_kernel::validate_machine(spec).unwrap();
    assert!(
        spec.open.is_empty(),
        "read_account_flow must close open states"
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
    let spec = &read_account_flow::SPEC;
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
    let spec = &read_account_flow::SPEC;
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
        let spec = &read_account_flow::SPEC;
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
        (ReadAccountResultClass::Complete, None),
        (
            ReadAccountResultClass::UnavailableTimeout,
            Some(StopReason::Timeout),
        ),
        (ReadAccountResultClass::Refused, Some(StopReason::Rejected)),
        (
            ReadAccountResultClass::StoppedByBudget,
            Some(StopReason::LimitReached),
        ),
        (
            ReadAccountResultClass::StoppedDuplicateCursor,
            Some(StopReason::DuplicateCursor),
        ),
        (
            ReadAccountResultClass::Failed,
            Some(StopReason::SourceFailed),
        ),
        (
            ReadAccountResultClass::Unsupported,
            Some(StopReason::Unsupported),
        ),
    ];
    for (class, stop_reason) in cases {
        let terminal = state_by_name(class.terminal_state().name());
        let _ = event_by_name("Accept");
        let outcome = ReadAccountOutcome {
            terminal,
            result_class: class,
            context_slot: None,
            account: None,
            stop_reason,
            error: None,
        };
        assert_eq!(outcome.terminal, terminal);
        assert_eq!(outcome.result_class, class);
        assert_eq!(outcome.stop_reason, stop_reason);
    }
}

#[test]
fn read_batch_machine_is_exhaustively_bounded_and_closed() {
    use read_batch_flow::{Event as BatchEvent, State as BatchState};

    let spec = &read_batch_flow::SPEC;
    uniclaviger_kernel::validate_machine(spec).unwrap();
    assert!(
        spec.open.is_empty(),
        "read_batch_flow must close open states"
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
        let spec = &read_batch_flow::SPEC;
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
        "read_batch_flow must not use open states"
    );

    for class in [
        ReadBatchResultClass::Complete,
        ReadBatchResultClass::UnavailableTimeout,
        ReadBatchResultClass::Refused,
        ReadBatchResultClass::StoppedByBudget,
        ReadBatchResultClass::StoppedDuplicateCursor,
        ReadBatchResultClass::Failed,
        ReadBatchResultClass::Unsupported,
    ] {
        let terminal = class.terminal_state();
        assert_eq!(ReadBatchResultClass::from_terminal(terminal), Some(class));
    }
    for nonterminal_state in [
        read_batch_flow::State::Accepted,
        read_batch_flow::State::Validating,
        read_batch_flow::State::Sending,
        read_batch_flow::State::Receiving,
        read_batch_flow::State::Decoding,
        read_batch_flow::State::Finalizing,
    ] {
        assert_eq!(ReadBatchResultClass::from_terminal(nonterminal_state), None);
    }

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

#[test]
fn check_network_and_read_transaction_machines_are_exhaustively_closed_and_bounded() {
    use check_network_flow::{Event as NetworkEvent, State as NetworkState};
    use read_transaction_flow::{Event as TransactionEvent, State as TransactionState};

    macro_rules! verify_closed_machine {
        ($label:literal, $flow:ident, $state:ty, $event:ty, $classes:expr, $from:path) => {{
            let spec = &$flow::SPEC;
            uniclaviger_kernel::validate_machine(spec).unwrap();
            assert!(spec.open.is_empty(), "{} must close open states", $label);
            for state in <$state>::ALL {
                for event in <$event>::ALL {
                    let declared = declared_target(spec, state.name(), event.name());
                    if !spec.terminal.contains(&state.name()) {
                        assert!(
                            declared.is_some(),
                            "{} missing explicit cell ({}, {})",
                            $label,
                            state.name(),
                            event.name()
                        );
                    }
                    assert_eq!(
                        state.step(*event).map(<$state>::name),
                        declared.and_then(declared_step),
                        "{} cell ({}, {}) disagrees with declaration",
                        $label,
                        state.name(),
                        event.name()
                    );
                    for forbidden in ["wait", "retry", "backoff", "sleep", "poll", "schedule"] {
                        assert!(
                            !state.name().to_ascii_lowercase().contains(forbidden),
                            "{} state {}",
                            $label,
                            state.name()
                        );
                        assert!(
                            !event.name().to_ascii_lowercase().contains(forbidden),
                            "{} event {}",
                            $label,
                            event.name()
                        );
                    }
                }
                if spec.terminal.contains(&state.name()) {
                    for event in <$event>::ALL {
                        assert_eq!(
                            state.step(*event),
                            None,
                            "{} terminal state {} must reject {}",
                            $label,
                            state.name(),
                            event.name()
                        );
                    }
                }
            }
            let initial = <$state>::ALL
                .iter()
                .copied()
                .find(|state| state.name() == spec.initial)
                .unwrap();
            let events: Vec<&'static str> =
                <$event>::ALL.iter().map(|event| event.name()).collect();
            fn walk<S: Copy + PartialEq + std::fmt::Debug>(
                spec: &MachineSpec,
                label: &'static str,
                current: S,
                name: &dyn Fn(S) -> &'static str,
                step: &dyn Fn(S, &str) -> Option<S>,
                events: &[&str],
                path: &mut Vec<S>,
                visited: &mut Vec<S>,
                terminal_paths: &mut usize,
                max_depth: &mut usize,
                depth: usize,
            ) {
                assert!(!path.contains(&current), "{label} cycle detected");
                if !visited.contains(&current) {
                    visited.push(current);
                }
                if spec.terminal.contains(&name(current)) {
                    *terminal_paths += 1;
                    *max_depth = (*max_depth).max(depth);
                    return;
                }
                path.push(current);
                for event in events {
                    if let Some(next) = step(current, event) {
                        walk(
                            spec,
                            label,
                            next,
                            name,
                            step,
                            events,
                            path,
                            visited,
                            terminal_paths,
                            max_depth,
                            depth + 1,
                        );
                    }
                }
                path.pop();
            }
            let mut path = Vec::new();
            let mut visited = Vec::new();
            let mut terminal_paths = 0usize;
            let mut max_depth = 0usize;
            walk(
                spec,
                $label,
                initial,
                &|state: $state| state.name(),
                &|state: $state, event: &str| {
                    <$event>::ALL
                        .iter()
                        .copied()
                        .find(|candidate| candidate.name() == event)
                        .and_then(|candidate| state.step(candidate))
                },
                &events,
                &mut path,
                &mut visited,
                &mut terminal_paths,
                &mut max_depth,
                0,
            );
            assert_eq!(visited.len(), <$state>::ALL.len(), "{} unreachable", $label);
            for terminal in spec.terminal {
                assert!(
                    visited.iter().any(|state| state.name() == *terminal),
                    "{} terminal {} unreachable",
                    $label,
                    terminal
                );
            }
            assert!(terminal_paths > 0);
            assert!(max_depth <= <$state>::ALL.len());
            for class in $classes {
                let terminal = class.terminal_state();
                assert_eq!($from(terminal), Some(class));
            }
        }};
    }

    verify_closed_machine!(
        "check_network_flow",
        check_network_flow,
        NetworkState,
        NetworkEvent,
        [
            uniclaviger_rpc::CheckNetworkResultClass::Complete,
            uniclaviger_rpc::CheckNetworkResultClass::UnavailableTimeout,
            uniclaviger_rpc::CheckNetworkResultClass::Refused,
            uniclaviger_rpc::CheckNetworkResultClass::StoppedByBudget,
            uniclaviger_rpc::CheckNetworkResultClass::Failed,
            uniclaviger_rpc::CheckNetworkResultClass::Unsupported,
        ],
        uniclaviger_rpc::CheckNetworkResultClass::from_terminal
    );
    verify_closed_machine!(
        "read_transaction_flow",
        read_transaction_flow,
        TransactionState,
        TransactionEvent,
        [
            uniclaviger_rpc::ReadTransactionResultClass::Complete,
            uniclaviger_rpc::ReadTransactionResultClass::UnavailableTimeout,
            uniclaviger_rpc::ReadTransactionResultClass::Refused,
            uniclaviger_rpc::ReadTransactionResultClass::StoppedByBudget,
            uniclaviger_rpc::ReadTransactionResultClass::Failed,
            uniclaviger_rpc::ReadTransactionResultClass::Unsupported,
        ],
        uniclaviger_rpc::ReadTransactionResultClass::from_terminal
    );
}
