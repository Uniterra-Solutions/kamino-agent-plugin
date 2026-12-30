//! Integration contract tests for the declared binding task state machine.
//!
//! These tests drive only the frozen outward contract: the public
//! `binding_flow` machine and the public address validation task. Private pure
//! helpers are exercised only by crate-internal unit tests.

use std::collections::BTreeSet;

use uniclaviger_component_wallet_binding::binding_flow;
use uniclaviger_component_wallet_binding::{
    ValidateAddressInput, ValidateAddressOutcome, ValidateAddressSession,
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
                    // A missing cell may only be an ignored event in an open
                    // state, never a declared transition silently dropped.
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

fn state_from_spec(name: &str) -> binding_flow::State {
    binding_flow::State::ALL
        .iter()
        .copied()
        .find(|state| state.name() == name)
        .unwrap_or_else(|| panic!("unknown binding state {name}"))
}

fn event_from_spec(name: &str) -> binding_flow::Event {
    binding_flow::Event::ALL
        .iter()
        .copied()
        .find(|event| event.name() == name)
        .unwrap_or_else(|| panic!("unknown binding event {name}"))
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
        .map(|transition| {
            (
                state_from_spec(transition.from),
                event_from_spec(transition.event),
                state_from_spec(transition.target),
            )
        })
        .collect();
    walk_machine(
        state_from_spec(spec.initial),
        binding_flow::State::ALL,
        spec.terminal,
        binding_flow::Event::ALL,
        &declared,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
        16,
    )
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
        (State::ViewReadBinding, Event::BindingViewed, State::Current),
        (
            State::UnbindReadBinding,
            Event::UnbindBound,
            State::SubmitProposal,
        ),
        (
            State::UnbindReadBinding,
            Event::UnbindAlreadyUnbound,
            State::Current,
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

    // Invalid input is refused through the public ValidateAddress task machine
    // and never produces a binding answer.
    let refused = ValidateAddressSession::new().advance(ValidateAddressInput::Start(
        AddressCandidate::from_input("[1,2,3,4]".to_string()),
    ));
    assert!(matches!(refused, ValidateAddressOutcome::Refused(_)));
}
