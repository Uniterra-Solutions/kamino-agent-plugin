//! Shared bounded exhaustive walker for component task state machines.
//!
//! The walker explores every event from every reachable state up to a finite
//! depth, calling the machine's declared `step` lookup. It records reachable
//! states, traversed edges and ignored cells, and asserts the kernel-level
//! invariants after every step: targets are declared states, a missing cell is
//! never a declared edge, and terminals have no outgoing transitions.

use std::collections::BTreeSet;

#[derive(Debug, Default)]
pub(crate) struct WalkReport {
    pub(crate) reachable_states: BTreeSet<String>,
    pub(crate) reachable_edges: BTreeSet<(String, String, String)>,
    pub(crate) ignored_cells: BTreeSet<(String, String)>,
    pub(crate) paths: usize,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn walk_machine<S, E>(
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
