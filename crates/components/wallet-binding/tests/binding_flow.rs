//! Integration contract tests for the declared binding task state machines.
//!
//! These tests drive only the frozen outward contract: the public
//! `binding_flow`/`bind_flow`/`view_flow`/`unbind_flow`/`resolve_wallet_flow`
//! machines and the public address validation task. Private pure helpers are exercised only by
//! crate-internal unit tests.

use std::collections::BTreeSet;

use uniclaviger_component_wallet_binding::{
    ValidateAddressInput, ValidateAddressOutcome, ValidateAddressSession,
};
use uniclaviger_component_wallet_binding::{
    bind_flow, binding_flow, resolve_wallet_flow, unbind_flow, view_flow,
};
use uniclaviger_data::contracts::AddressCandidate;
use uniclaviger_kernel::{MachineSpec, validate_machine};

#[derive(Debug, Default)]
struct WalkReport {
    reachable_states: BTreeSet<String>,
    reachable_edges: BTreeSet<(String, String, String)>,
    ignored_cells: BTreeSet<(String, String)>,
    paths: usize,
}

#[allow(clippy::too_many_arguments)]
fn walk_machine<S, E>(
    initial: S,
    states: &[S],
    terminal_names: &[&str],
    events: &[E],
    declared: &[(S, E, S)],
    state_name: impl Fn(S) -> &'static str,
    event_name: impl Fn(E) -> &'static str,
    step: impl Fn(S, E) -> Option<S>,
    max_depth: usize,
) -> WalkReport
where
    S: Copy + PartialEq + Eq,
    E: Copy + PartialEq,
{
    fn walk<S, E>(
        current: S,
        depth: usize,
        max_depth: usize,
        states: &[S],
        terminal_names: &[&str],
        events: &[E],
        declared: &[(S, E, S)],
        state_name: &impl Fn(S) -> &'static str,
        event_name: &impl Fn(E) -> &'static str,
        step: &impl Fn(S, E) -> Option<S>,
        report: &mut WalkReport,
    ) where
        S: Copy + PartialEq + Eq,
        E: Copy + PartialEq,
    {
        let current_name = state_name(current);
        report.reachable_states.insert(current_name.to_string());
        report.paths += 1;

        // Step-by-step invariant: a terminal state never has an outgoing
        // transition, so every event is ignored there.
        if terminal_names.contains(&current_name) {
            for &event in events {
                assert!(
                    step(current, event).is_none(),
                    "terminal state {current_name} accepted {}",
                    event_name(event)
                );
            }
            return;
        }

        if depth == max_depth {
            return;
        }

        for &event in events {
            match step(current, event) {
                Some(next) => {
                    assert!(
                        states.contains(&next),
                        "step landed outside declared states from {current_name}"
                    );
                    report.reachable_edges.insert((
                        current_name.to_string(),
                        event_name(event).to_string(),
                        state_name(next).to_string(),
                    ));
                    walk(
                        next,
                        depth + 1,
                        max_depth,
                        states,
                        terminal_names,
                        events,
                        declared,
                        state_name,
                        event_name,
                        step,
                        report,
                    );
                }
                None => {
                    // A missing cell may only be an explicit reject cell,
                    // never a declared transition silently dropped.
                    let declared_edge = declared
                        .iter()
                        .any(|(from, on, _)| *from == current && *on == event);
                    assert!(
                        !declared_edge,
                        "declared edge {current_name} --{}--> was not returned by step",
                        event_name(event)
                    );
                    report
                        .ignored_cells
                        .insert((current_name.to_string(), event_name(event).to_string()));
                }
            }
        }
    }

    let mut report = WalkReport::default();
    walk(
        initial,
        0,
        max_depth,
        states,
        terminal_names,
        events,
        declared,
        &state_name,
        &event_name,
        &step,
        &mut report,
    );
    report
}

fn binding_state_from_spec(name: &str) -> binding_flow::State {
    binding_flow::State::ALL
        .iter()
        .copied()
        .find(|state| state.name() == name)
        .unwrap_or_else(|| panic!("unknown binding state {name}"))
}

fn binding_event_from_spec(name: &str) -> binding_flow::Event {
    binding_flow::Event::ALL
        .iter()
        .copied()
        .find(|event| event.name() == name)
        .unwrap_or_else(|| panic!("unknown binding event {name}"))
}

fn bind_state_from_spec(name: &str) -> bind_flow::State {
    bind_flow::State::ALL
        .iter()
        .copied()
        .find(|state| state.name() == name)
        .unwrap_or_else(|| panic!("unknown bind state {name}"))
}

fn bind_event_from_spec(name: &str) -> bind_flow::Event {
    bind_flow::Event::ALL
        .iter()
        .copied()
        .find(|event| event.name() == name)
        .unwrap_or_else(|| panic!("unknown bind event {name}"))
}

fn unbind_state_from_spec(name: &str) -> unbind_flow::State {
    unbind_flow::State::ALL
        .iter()
        .copied()
        .find(|state| state.name() == name)
        .unwrap_or_else(|| panic!("unknown unbind state {name}"))
}

fn unbind_event_from_spec(name: &str) -> unbind_flow::Event {
    unbind_flow::Event::ALL
        .iter()
        .copied()
        .find(|event| event.name() == name)
        .unwrap_or_else(|| panic!("unknown unbind event {name}"))
}

fn view_state_from_spec(name: &str) -> view_flow::State {
    view_flow::State::ALL
        .iter()
        .copied()
        .find(|state| state.name() == name)
        .unwrap_or_else(|| panic!("unknown view state {name}"))
}

fn view_event_from_spec(name: &str) -> view_flow::Event {
    view_flow::Event::ALL
        .iter()
        .copied()
        .find(|event| event.name() == name)
        .unwrap_or_else(|| panic!("unknown view event {name}"))
}

fn resolve_state_from_spec(name: &str) -> resolve_wallet_flow::State {
    resolve_wallet_flow::State::ALL
        .iter()
        .copied()
        .find(|state| state.name() == name)
        .unwrap_or_else(|| panic!("unknown resolve wallet state {name}"))
}

fn resolve_event_from_spec(name: &str) -> resolve_wallet_flow::Event {
    resolve_wallet_flow::Event::ALL
        .iter()
        .copied()
        .find(|event| event.name() == name)
        .unwrap_or_else(|| panic!("unknown resolve wallet event {name}"))
}

fn reject_cells(spec: &MachineSpec) -> BTreeSet<(String, String)> {
    spec.transitions
        .iter()
        .filter(|transition| {
            transition.target == uniclaviger_kernel::REJECT_TARGET
                || transition.target == uniclaviger_kernel::IGNORE_TARGET
        })
        .map(|transition| (transition.from.to_string(), transition.event.to_string()))
        .collect()
}

fn walk_binding_machine() -> WalkReport {
    let spec: &MachineSpec = &binding_flow::SPEC;
    let declared: Vec<(
        binding_flow::State,
        binding_flow::Event,
        binding_flow::State,
    )> = spec
        .transitions
        .iter()
        .filter(|transition| {
            transition.target != uniclaviger_kernel::REJECT_TARGET
                && transition.target != uniclaviger_kernel::IGNORE_TARGET
        })
        .map(|transition| {
            (
                binding_state_from_spec(transition.from),
                binding_event_from_spec(transition.event),
                binding_state_from_spec(transition.target),
            )
        })
        .collect();
    let report = walk_machine(
        binding_state_from_spec(spec.initial),
        binding_flow::State::ALL,
        spec.terminal,
        binding_flow::Event::ALL,
        &declared,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
        16,
    );
    assert!(
        spec.open.is_empty(),
        "binding_flow must not use open states"
    );
    assert_eq!(
        report.ignored_cells,
        reject_cells(spec),
        "every non-declared binding cell must be an explicit reject"
    );
    report
}

fn walk_bind_machine() -> WalkReport {
    let spec: &MachineSpec = &bind_flow::SPEC;
    let declared: Vec<(bind_flow::State, bind_flow::Event, bind_flow::State)> = spec
        .transitions
        .iter()
        .filter(|transition| {
            transition.target != uniclaviger_kernel::REJECT_TARGET
                && transition.target != uniclaviger_kernel::IGNORE_TARGET
        })
        .map(|transition| {
            (
                bind_state_from_spec(transition.from),
                bind_event_from_spec(transition.event),
                bind_state_from_spec(transition.target),
            )
        })
        .collect();
    let report = walk_machine(
        bind_state_from_spec(spec.initial),
        bind_flow::State::ALL,
        spec.terminal,
        bind_flow::Event::ALL,
        &declared,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
        16,
    );
    assert!(spec.open.is_empty(), "bind_flow must not use open states");
    assert_eq!(
        report.ignored_cells,
        reject_cells(spec),
        "every non-declared bind cell must be an explicit reject"
    );
    report
}

fn walk_unbind_machine() -> WalkReport {
    let spec: &MachineSpec = &unbind_flow::SPEC;
    let declared: Vec<(unbind_flow::State, unbind_flow::Event, unbind_flow::State)> = spec
        .transitions
        .iter()
        .filter(|transition| {
            transition.target != uniclaviger_kernel::REJECT_TARGET
                && transition.target != uniclaviger_kernel::IGNORE_TARGET
        })
        .map(|transition| {
            (
                unbind_state_from_spec(transition.from),
                unbind_event_from_spec(transition.event),
                unbind_state_from_spec(transition.target),
            )
        })
        .collect();
    let report = walk_machine(
        unbind_state_from_spec(spec.initial),
        unbind_flow::State::ALL,
        spec.terminal,
        unbind_flow::Event::ALL,
        &declared,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
        16,
    );
    assert!(spec.open.is_empty(), "unbind_flow must not use open states");
    assert_eq!(
        report.ignored_cells,
        reject_cells(spec),
        "every non-declared unbind cell must be an explicit reject"
    );
    report
}

fn walk_view_machine() -> WalkReport {
    let spec: &MachineSpec = &view_flow::SPEC;
    let declared: Vec<(view_flow::State, view_flow::Event, view_flow::State)> = spec
        .transitions
        .iter()
        .filter(|transition| {
            transition.target != uniclaviger_kernel::REJECT_TARGET
                && transition.target != uniclaviger_kernel::IGNORE_TARGET
        })
        .map(|transition| {
            (
                view_state_from_spec(transition.from),
                view_event_from_spec(transition.event),
                view_state_from_spec(transition.target),
            )
        })
        .collect();
    let report = walk_machine(
        view_state_from_spec(spec.initial),
        view_flow::State::ALL,
        spec.terminal,
        view_flow::Event::ALL,
        &declared,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
        16,
    );
    assert!(spec.open.is_empty(), "view_flow must not use open states");
    assert_eq!(
        report.ignored_cells,
        reject_cells(spec),
        "every non-declared view cell must be an explicit reject"
    );
    report
}

#[test]
fn binding_flow_is_bounded_exhaustively_reachable() {
    assert_eq!(validate_machine(&binding_flow::SPEC), Ok(()));
    let report = walk_binding_machine();

    let expected_states: BTreeSet<String> = binding_flow::State::ALL
        .iter()
        .map(|state| state.name().to_string())
        .collect();
    assert_eq!(report.reachable_states, expected_states);

    let declared_edges: BTreeSet<(String, String, String)> = binding_flow::SPEC
        .transitions
        .iter()
        .filter(|transition| {
            transition.target != uniclaviger_kernel::REJECT_TARGET
                && transition.target != uniclaviger_kernel::IGNORE_TARGET
        })
        .map(|transition| {
            (
                transition.from.to_string(),
                transition.event.to_string(),
                transition.target.to_string(),
            )
        })
        .collect();
    assert_eq!(report.reachable_edges, declared_edges);
    assert!(report.paths > 0);

    // Every non-terminal state accepts at least one declared event; every
    // terminal state has no outgoing edge. The walker already checked the
    // latter at every step, this checks the former for all reachable states.
    for state in binding_flow::State::ALL {
        let has_outgoing = binding_flow::Event::ALL
            .iter()
            .any(|event| state.step(*event).is_some());
        let is_terminal = binding_flow::SPEC.terminal.contains(&state.name());
        assert_eq!(
            has_outgoing,
            !is_terminal,
            "state {} terminal={is_terminal} outgoing={has_outgoing}",
            state.name()
        );
    }
}

#[test]
fn bind_flow_is_bounded_exhaustively_closed_with_typed_results() {
    assert_eq!(validate_machine(&bind_flow::SPEC), Ok(()));
    let report = walk_bind_machine();

    let expected_states: BTreeSet<String> = bind_flow::State::ALL
        .iter()
        .map(|state| state.name().to_string())
        .collect();
    assert_eq!(report.reachable_states, expected_states);

    let declared_edges: BTreeSet<(String, String, String)> = bind_flow::SPEC
        .transitions
        .iter()
        .filter(|transition| {
            transition.target != uniclaviger_kernel::REJECT_TARGET
                && transition.target != uniclaviger_kernel::IGNORE_TARGET
        })
        .map(|transition| {
            (
                transition.from.to_string(),
                transition.event.to_string(),
                transition.target.to_string(),
            )
        })
        .collect();
    assert_eq!(report.reachable_edges, declared_edges);
    assert!(report.paths > 0);
    assert_eq!(
        bind_flow::SPEC.terminal,
        &[
            "Bound",
            "Unchanged",
            "Declined",
            "InvalidInput",
            "StaleRevision",
            "WriteFailed"
        ]
    );
    for state in bind_flow::State::ALL {
        let has_outgoing = bind_flow::Event::ALL
            .iter()
            .any(|event| state.step(*event).is_some());
        let is_terminal = bind_flow::SPEC.terminal.contains(&state.name());
        assert_eq!(
            has_outgoing,
            !is_terminal,
            "state {} terminal={is_terminal} outgoing={has_outgoing}",
            state.name()
        );
    }
}

#[test]
fn view_flow_is_bounded_exhaustively_closed_without_write_permission() {
    assert_eq!(validate_machine(&view_flow::SPEC), Ok(()));
    let report = walk_view_machine();

    let expected_states: BTreeSet<String> = view_flow::State::ALL
        .iter()
        .map(|state| state.name().to_string())
        .collect();
    assert_eq!(report.reachable_states, expected_states);
    let declared_edges: BTreeSet<(String, String, String)> = view_flow::SPEC
        .transitions
        .iter()
        .filter(|transition| {
            transition.target != uniclaviger_kernel::REJECT_TARGET
                && transition.target != uniclaviger_kernel::IGNORE_TARGET
        })
        .map(|transition| {
            (
                transition.from.to_string(),
                transition.event.to_string(),
                transition.target.to_string(),
            )
        })
        .collect();
    assert_eq!(report.reachable_edges, declared_edges);
    assert_eq!(
        view_flow::SPEC.terminal,
        &["Found", "Unbound", "SettingUnreadable"]
    );
    assert_eq!(
        view_flow::SPEC.events,
        &["Start", "ReadFound", "ReadUnbound", "ReadFailed"]
    );
    for forbidden in ["Store", "Commit", "StoreApplied", "Confirmed"] {
        assert!(
            !view_flow::SPEC.states.contains(&forbidden)
                && !view_flow::SPEC.events.contains(&forbidden),
            "View must have no write/commit permit: {forbidden}"
        );
    }
    for state in view_flow::State::ALL {
        let has_outgoing = view_flow::Event::ALL
            .iter()
            .any(|event| state.step(*event).is_some());
        let is_terminal = view_flow::SPEC.terminal.contains(&state.name());
        assert_eq!(
            has_outgoing,
            !is_terminal,
            "state {} terminal={is_terminal} outgoing={has_outgoing}",
            state.name()
        );
    }
}

#[test]
fn unbind_flow_is_bounded_exhaustively_closed_with_typed_results() {
    assert_eq!(validate_machine(&unbind_flow::SPEC), Ok(()));
    let report = walk_unbind_machine();

    let expected_states: BTreeSet<String> = unbind_flow::State::ALL
        .iter()
        .map(|state| state.name().to_string())
        .collect();
    assert_eq!(report.reachable_states, expected_states);
    let declared_edges: BTreeSet<(String, String, String)> = unbind_flow::SPEC
        .transitions
        .iter()
        .filter(|transition| {
            transition.target != uniclaviger_kernel::REJECT_TARGET
                && transition.target != uniclaviger_kernel::IGNORE_TARGET
        })
        .map(|transition| {
            (
                transition.from.to_string(),
                transition.event.to_string(),
                transition.target.to_string(),
            )
        })
        .collect();
    assert_eq!(report.reachable_edges, declared_edges);
    assert_eq!(
        unbind_flow::SPEC.terminal,
        &["Cleared", "Unbound", "Conflict", "WriteFailed"]
    );
    assert_eq!(unbind_flow::SPEC.initial, "Requested");
    assert!(report.paths > 0);
    for state in unbind_flow::State::ALL {
        let has_outgoing = unbind_flow::Event::ALL
            .iter()
            .any(|event| state.step(*event).is_some());
        let is_terminal = unbind_flow::SPEC.terminal.contains(&state.name());
        assert_eq!(
            has_outgoing,
            !is_terminal,
            "state {} terminal={is_terminal} outgoing={has_outgoing}",
            state.name()
        );
    }
}

fn walk_resolve_machine() -> WalkReport {
    let spec: &MachineSpec = &resolve_wallet_flow::SPEC;
    let declared: Vec<(
        resolve_wallet_flow::State,
        resolve_wallet_flow::Event,
        resolve_wallet_flow::State,
    )> = spec
        .transitions
        .iter()
        .filter(|transition| {
            transition.target != uniclaviger_kernel::REJECT_TARGET
                && transition.target != uniclaviger_kernel::IGNORE_TARGET
        })
        .map(|transition| {
            (
                resolve_state_from_spec(transition.from),
                resolve_event_from_spec(transition.event),
                resolve_state_from_spec(transition.target),
            )
        })
        .collect();
    let report = walk_machine(
        resolve_state_from_spec(spec.initial),
        resolve_wallet_flow::State::ALL,
        spec.terminal,
        resolve_wallet_flow::Event::ALL,
        &declared,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
        16,
    );
    assert!(
        spec.open.is_empty(),
        "resolve_wallet_flow must not use open states"
    );
    assert_eq!(
        report.ignored_cells,
        reject_cells(spec),
        "every non-declared resolve wallet cell must be an explicit reject"
    );
    report
}

#[test]
fn resolve_wallet_flow_is_bounded_exhaustively_closed_with_typed_results() {
    assert_eq!(validate_machine(&resolve_wallet_flow::SPEC), Ok(()));
    let report = walk_resolve_machine();
    let expected_states: BTreeSet<String> = resolve_wallet_flow::State::ALL
        .iter()
        .map(|state| state.name().to_string())
        .collect();
    assert_eq!(report.reachable_states, expected_states);
    let declared_edges: BTreeSet<(String, String, String)> = resolve_wallet_flow::SPEC
        .transitions
        .iter()
        .filter(|transition| {
            transition.target != uniclaviger_kernel::REJECT_TARGET
                && transition.target != uniclaviger_kernel::IGNORE_TARGET
        })
        .map(|transition| {
            (
                transition.from.to_string(),
                transition.event.to_string(),
                transition.target.to_string(),
            )
        })
        .collect();
    assert_eq!(report.reachable_edges, declared_edges);
    assert_eq!(resolve_wallet_flow::SPEC.initial, "Requested");
    assert_eq!(
        resolve_wallet_flow::SPEC.terminal,
        &["Selected", "Unbound", "SettingUnreadable"]
    );
    for state in ["Requested", "Classifying", "Select", "Read"] {
        assert!(
            resolve_wallet_flow::SPEC.states.contains(&state),
            "resolve_wallet_flow must declare state {state}"
        );
    }
    assert_eq!(
        resolve_wallet_flow::SPEC.events,
        &[
            "Start",
            "ExplicitProvided",
            "ExplicitAbsent",
            "SelectExplicit",
            "ReadSelected",
            "ReadUnbound",
            "ReadFailed"
        ]
    );
    for forbidden in [
        "Commit",
        "Store",
        "StoreApplied",
        "Clear",
        "Confirmed",
        "Write",
    ] {
        assert!(
            !resolve_wallet_flow::SPEC.states.contains(&forbidden)
                && !resolve_wallet_flow::SPEC.events.contains(&forbidden),
            "ResolveWallet must have no write permit: {forbidden}"
        );
    }
    for state in resolve_wallet_flow::State::ALL {
        let has_outgoing = resolve_wallet_flow::Event::ALL
            .iter()
            .any(|event| state.step(*event).is_some());
        let is_terminal = resolve_wallet_flow::SPEC.terminal.contains(&state.name());
        assert_eq!(
            has_outgoing,
            !is_terminal,
            "state {} terminal={is_terminal} outgoing={has_outgoing}",
            state.name()
        );
    }
}

#[test]
fn binding_flow_golden_paths_cover_every_answer_class() {
    use binding_flow::{Event, State};

    fn assert_steps(steps: &[(State, Event, State)]) {
        for (from, event, to) in steps {
            assert_eq!(
                from.step(*event),
                Some(*to),
                "golden step {} --{}--> {}",
                from.name(),
                event.name(),
                to.name()
            );
        }
    }

    assert_steps(&[
        (State::CheckInput, Event::InputRejected, State::Rejected),
        (State::CheckInput, Event::InputValid, State::ReadBinding),
        (
            State::ReadBinding,
            Event::BindingUnreadable,
            State::SettingError,
        ),
        (State::ReadBinding, Event::BindingCurrent, State::Current),
        (
            State::ReadBinding,
            Event::BindingClearedOrAbsent,
            State::SubmitProposal,
        ),
        (
            State::ReadBinding,
            Event::BindingDifferent,
            State::AwaitConfirmation,
        ),
        (
            State::AwaitConfirmation,
            Event::Confirmed,
            State::SubmitProposal,
        ),
        (State::AwaitConfirmation, Event::Cancelled, State::Current),
        (State::AwaitConfirmation, Event::Unconfirmed, State::Current),
        (
            State::AwaitConfirmation,
            Event::ConfirmationRefused,
            State::Current,
        ),
        (
            State::AwaitConfirmation,
            Event::ConfirmationUnavailable,
            State::Current,
        ),
        (
            State::AwaitConfirmation,
            Event::ConfirmationFailed,
            State::Current,
        ),
    ]);

    // View is its own closed machine: one Read permit leading to Found,
    // Unbound or SettingUnreadable, with no store/commit event in the table.
    use view_flow::{Event as ViewEvent, State as ViewState};
    for (from, event, to) in [
        (ViewState::Requested, ViewEvent::Start, ViewState::Read),
        (ViewState::Read, ViewEvent::ReadFound, ViewState::Found),
        (ViewState::Read, ViewEvent::ReadUnbound, ViewState::Unbound),
        (
            ViewState::Read,
            ViewEvent::ReadFailed,
            ViewState::SettingUnreadable,
        ),
    ] {
        assert_eq!(
            from.step(event),
            Some(to),
            "view_flow step {} --{}--> {}",
            from.name(),
            event.name(),
            to.name()
        );
    }
    for (state, event) in [
        (ViewState::Requested, ViewEvent::ReadFound),
        (ViewState::Requested, ViewEvent::ReadUnbound),
        (ViewState::Requested, ViewEvent::ReadFailed),
        (ViewState::Read, ViewEvent::Start),
        (ViewState::Found, ViewEvent::Start),
        (ViewState::Unbound, ViewEvent::ReadFailed),
        (ViewState::SettingUnreadable, ViewEvent::ReadFound),
    ] {
        assert!(
            state.step(event).is_none(),
            "illegal view cell {} --{}--> must reject",
            state.name(),
            event.name()
        );
    }

    // Unbind is its own closed machine: Read -> (Commit) -> (Reread) with
    // typed Cleared / Unbound / Conflict / WriteFailed terminals.
    use unbind_flow::{Event as UnbindEvent, State as UnbindState};
    for (from, event, to) in [
        (
            UnbindState::Requested,
            UnbindEvent::Start,
            UnbindState::Read,
        ),
        (
            UnbindState::Read,
            UnbindEvent::ReadBound,
            UnbindState::Commit,
        ),
        (
            UnbindState::Read,
            UnbindEvent::ReadUnbound,
            UnbindState::Unbound,
        ),
        (
            UnbindState::Read,
            UnbindEvent::ReadFailed,
            UnbindState::WriteFailed,
        ),
        (
            UnbindState::Commit,
            UnbindEvent::StoreApplied,
            UnbindState::Cleared,
        ),
        (
            UnbindState::Commit,
            UnbindEvent::StoreConflict,
            UnbindState::Reread,
        ),
        (
            UnbindState::Commit,
            UnbindEvent::StoreUncertain,
            UnbindState::Reread,
        ),
        (
            UnbindState::Commit,
            UnbindEvent::StoreNotSubmitted,
            UnbindState::WriteFailed,
        ),
        (
            UnbindState::Reread,
            UnbindEvent::ConflictRereadSettled,
            UnbindState::Conflict,
        ),
        (
            UnbindState::Reread,
            UnbindEvent::UncertainRereadSettled,
            UnbindState::WriteFailed,
        ),
    ] {
        assert_eq!(
            from.step(event),
            Some(to),
            "unbind_flow step {} --{}--> {}",
            from.name(),
            event.name(),
            to.name()
        );
    }
    for (state, event) in [
        (UnbindState::Requested, UnbindEvent::ReadBound),
        (UnbindState::Requested, UnbindEvent::StoreApplied),
        (UnbindState::Read, UnbindEvent::Start),
        (UnbindState::Read, UnbindEvent::StoreApplied),
        (UnbindState::Commit, UnbindEvent::ReadBound),
        (UnbindState::Commit, UnbindEvent::ConflictRereadSettled),
        (UnbindState::Reread, UnbindEvent::StoreApplied),
        (UnbindState::Cleared, UnbindEvent::Start),
        (UnbindState::Unbound, UnbindEvent::ReadFailed),
        (UnbindState::Conflict, UnbindEvent::ReadBound),
        (UnbindState::WriteFailed, UnbindEvent::Start),
    ] {
        assert!(
            state.step(event).is_none(),
            "illegal unbind cell {} --{}--> must reject",
            state.name(),
            event.name()
        );
    }

    // ResolveWallet is its own closed machine: explicit wallet is pure Select
    // with no read, otherwise one Read permit leads to Selected / Unbound /
    // SettingUnreadable.
    use resolve_wallet_flow::{Event as ResolveEvent, State as ResolveState};
    for (from, event, to) in [
        (
            ResolveState::Requested,
            ResolveEvent::Start,
            ResolveState::Classifying,
        ),
        (
            ResolveState::Classifying,
            ResolveEvent::ExplicitProvided,
            ResolveState::Select,
        ),
        (
            ResolveState::Select,
            ResolveEvent::SelectExplicit,
            ResolveState::Selected,
        ),
        (
            ResolveState::Classifying,
            ResolveEvent::ExplicitAbsent,
            ResolveState::Read,
        ),
        (
            ResolveState::Read,
            ResolveEvent::ReadSelected,
            ResolveState::Selected,
        ),
        (
            ResolveState::Read,
            ResolveEvent::ReadUnbound,
            ResolveState::Unbound,
        ),
        (
            ResolveState::Read,
            ResolveEvent::ReadFailed,
            ResolveState::SettingUnreadable,
        ),
    ] {
        assert_eq!(
            from.step(event),
            Some(to),
            "resolve_wallet_flow step {} --{}--> {}",
            from.name(),
            event.name(),
            to.name()
        );
    }
    for (state, event) in [
        (ResolveState::Requested, ResolveEvent::ExplicitProvided),
        (ResolveState::Requested, ResolveEvent::ReadSelected),
        (ResolveState::Classifying, ResolveEvent::SelectExplicit),
        (ResolveState::Select, ResolveEvent::ExplicitProvided),
        (ResolveState::Select, ResolveEvent::ReadUnbound),
        (ResolveState::Read, ResolveEvent::Start),
        (ResolveState::Read, ResolveEvent::SelectExplicit),
        (ResolveState::Selected, ResolveEvent::Start),
        (ResolveState::Unbound, ResolveEvent::ReadFailed),
        (ResolveState::SettingUnreadable, ResolveEvent::ReadSelected),
    ] {
        assert!(
            state.step(event).is_none(),
            "illegal resolve wallet cell {} --{}--> must reject",
            state.name(),
            event.name()
        );
    }

    // Invalid input is refused through the public ValidateAddress task machine
    // and never produces a binding answer.
    let refused = ValidateAddressSession::new().advance(ValidateAddressInput::Start(
        AddressCandidate::from_input("[1,2,3,4]".to_string()),
    ));
    assert!(matches!(refused, ValidateAddressOutcome::Refused(_)));
}

#[test]
fn bind_flow_golden_paths_cover_every_typed_result() {
    use bind_flow::{Event, State};

    fn assert_steps(steps: &[(State, Event, State)]) {
        for (from, event, to) in steps {
            assert_eq!(
                from.step(*event),
                Some(*to),
                "golden step {} --{}--> {}",
                from.name(),
                event.name(),
                to.name()
            );
        }
    }

    assert_steps(&[
        (State::Input, Event::Start, State::Input),
        (State::Input, Event::AddressInputCompleted, State::Validate),
        (State::Input, Event::AddressInputFailed, State::InvalidInput),
        (State::Validate, Event::ValidationSucceeded, State::Read),
        (
            State::Validate,
            Event::ValidationRefused,
            State::InvalidInput,
        ),
        (State::Validate, Event::ValidationFailed, State::WriteFailed),
        (State::Read, Event::ReadSameAddress, State::Unchanged),
        (State::Read, Event::ReadUnboundOrCleared, State::Commit),
        (State::Read, Event::ReadDifferentAddress, State::Confirm),
        (State::Read, Event::ReadFailed, State::WriteFailed),
        (State::Confirm, Event::Confirmed, State::Commit),
        (State::Confirm, Event::Declined, State::Declined),
        (State::Commit, Event::StoreApplied, State::Bound),
        (State::Commit, Event::StoreConflict, State::Reread),
        (State::Commit, Event::StoreUncertain, State::Reread),
        (State::Commit, Event::StoreNotSubmitted, State::WriteFailed),
        (
            State::Reread,
            Event::StaleRereadSettled,
            State::StaleRevision,
        ),
        (
            State::Reread,
            Event::UncertainRereadSettled,
            State::WriteFailed,
        ),
    ]);

    // Illegal cells are explicit rejects returning None rather than self-loops.
    for (state, event) in [
        (State::Bound, Event::Start),
        (State::Unchanged, Event::ReadSameAddress),
        (State::Declined, Event::Confirmed),
        (State::InvalidInput, Event::Start),
        (State::StaleRevision, Event::ReadFailed),
        (State::WriteFailed, Event::Start),
        (State::Input, Event::StoreApplied),
        (State::Validate, Event::ReadDifferentAddress),
        (State::Read, Event::Confirmed),
        (State::Confirm, Event::StoreApplied),
        (State::Commit, Event::Confirmed),
        (State::Reread, Event::StoreApplied),
    ] {
        assert!(
            state.step(event).is_none(),
            "illegal cell {} --{}--> must reject",
            state.name(),
            event.name()
        );
    }
}
