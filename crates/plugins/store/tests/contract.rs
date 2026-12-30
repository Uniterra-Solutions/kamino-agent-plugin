//! Contract tests for the store plugin task machines.

use std::collections::{BTreeSet, VecDeque};
use std::fmt::Debug;
use std::sync::atomic::{AtomicU64, Ordering};

use uniclaviger_data::contracts::*;
use uniclaviger_data::shapes::*;
use uniclaviger_kernel::{MachineSpec, validate_machine};
use uniclaviger_store::{
    CommitBindingOutcome, LocalStore, ReadBindingOutcome, StoreReadTask, StoreWriteTask,
    commit_binding_flow, read_binding_flow,
};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-contract", Network::MainnetBeta)
}

fn assert_machine(name: &str, spec: &MachineSpec, path: &[&str], expected: &[&str]) {
    assert_eq!(spec.name, name);
    validate_machine(spec).unwrap_or_else(|error| panic!("{name} invalid: {error}"));
    let mut state = spec.initial;
    let mut visited = vec![state];
    for event in path {
        let transition = spec
            .transitions
            .iter()
            .find(|transition| transition.from == state && transition.event == *event)
            .unwrap_or_else(|| {
                panic!("{name}: no declared transition from {state} on event {event}")
            });
        state = transition.target;
        visited.push(state);
    }
    assert_eq!(visited, expected, "{name}: transition path mismatch");
}

#[test]
fn store_task_machine_has_declared_transition_paths() {
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &[
            "Start",
            "LockAcquired",
            "RevisionCurrent",
            "Encoded",
            "TempWritten",
            "Replaced",
            "Verified",
        ],
        &[
            "Requested",
            "Locking",
            "LockedCompareWrite",
            "Encoding",
            "WritingTemp",
            "Replacing",
            "Verifying",
            "Committed",
        ],
    );
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &[
            "Start",
            "LockAcquired",
            "RevisionCurrent",
            "Encoded",
            "TempWritten",
            "ClearedMarkerWritten",
            "Verified",
        ],
        &[
            "Requested",
            "Locking",
            "LockedCompareWrite",
            "Encoding",
            "WritingTemp",
            "Replacing",
            "Verifying",
            "Committed",
        ],
    );
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &["Start", "LockFailed"],
        &["Requested", "Locking", "NotSubmitted"],
    );
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &["Start", "LockAcquired", "RevisionConflict"],
        &[
            "Requested",
            "Locking",
            "LockedCompareWrite",
            "RevisionConflict",
        ],
    );
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &["Start", "LockAcquired", "UnchangedNoop"],
        &["Requested", "Locking", "LockedCompareWrite", "Committed"],
    );
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &["Start", "LockAcquired", "SettingCorrupt"],
        &["Requested", "Locking", "LockedCompareWrite", "Corrupt"],
    );
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &["Start", "LockAcquired", "SettingInvalidVersion"],
        &["Requested", "Locking", "LockedCompareWrite", "Corrupt"],
    );
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &["Start", "LockAcquired", "SettingInsecure"],
        &["Requested", "Locking", "LockedCompareWrite", "Insecure"],
    );
    assert_machine(
        "commit_binding_flow",
        &commit_binding_flow::SPEC,
        &[
            "Start",
            "LockAcquired",
            "RevisionCurrent",
            "Encoded",
            "TempWritten",
            "Replaced",
            "VerifyFailed",
        ],
        &[
            "Requested",
            "Locking",
            "LockedCompareWrite",
            "Encoding",
            "WritingTemp",
            "Replacing",
            "Verifying",
            "Uncertain",
        ],
    );
    assert!(commit_binding_flow::SPEC.open.is_empty());
    assert!(
        commit_binding_flow::State::Requested
            .step(commit_binding_flow::Event::LockAcquired)
            .is_none()
    );
    assert_machine(
        "read_binding_flow",
        &read_binding_flow::SPEC,
        &["Start", "LockSkipped", "ReadAbsent"],
        &["Requested", "Locking", "Reading", "Completed"],
    );
    assert_machine(
        "read_binding_flow",
        &read_binding_flow::SPEC,
        &["Start", "LockAcquired", "ReadPresent", "ContentValid"],
        &["Requested", "Locking", "Reading", "Validating", "Completed"],
    );
    assert_machine(
        "read_binding_flow",
        &read_binding_flow::SPEC,
        &["Start", "LockFailed"],
        &["Requested", "Locking", "Unavailable"],
    );
    assert_machine(
        "read_binding_flow",
        &read_binding_flow::SPEC,
        &["Start", "LockSkipped", "ReadFailed"],
        &["Requested", "Locking", "Reading", "Unavailable"],
    );
    assert_machine(
        "read_binding_flow",
        &read_binding_flow::SPEC,
        &["Start", "LockSkipped", "ReadPresent", "ContentCorrupt"],
        &["Requested", "Locking", "Reading", "Validating", "Corrupt"],
    );
    assert_machine(
        "read_binding_flow",
        &read_binding_flow::SPEC,
        &["Start", "LockSkipped", "ReadPresent", "VersionInvalid"],
        &[
            "Requested",
            "Locking",
            "Reading",
            "Validating",
            "InvalidVersion",
        ],
    );
    assert_machine(
        "read_binding_flow",
        &read_binding_flow::SPEC,
        &["Start", "LockSkipped", "ReadPresent", "IntegrityFailed"],
        &["Requested", "Locking", "Reading", "Validating", "Insecure"],
    );
}

fn assert_bounded_exhaustive<S, E>(
    spec: &MachineSpec,
    initial: S,
    states: &[S],
    events: &[E],
    state_name: impl Fn(S) -> &'static str,
    event_name: impl Fn(E) -> &'static str,
    step: impl Fn(S, E) -> Option<S>,
) where
    S: Copy + Debug,
    E: Copy,
{
    const MAX_DEPTH: usize = 12;

    validate_machine(spec).unwrap_or_else(|error| panic!("{} invalid: {error}", spec.name));
    let declared_states: BTreeSet<&'static str> = spec.states.iter().copied().collect();
    let declared_events: BTreeSet<&'static str> = spec.events.iter().copied().collect();
    let actual_states: BTreeSet<&'static str> =
        states.iter().map(|state| state_name(*state)).collect();
    let actual_events: BTreeSet<&'static str> =
        events.iter().map(|event| event_name(*event)).collect();
    assert_eq!(actual_states, declared_states);
    assert_eq!(actual_events, declared_events);
    assert_eq!(state_name(initial), spec.initial);

    let mut queue = VecDeque::from([(initial, 0usize)]);
    let mut visited: BTreeSet<&'static str> = BTreeSet::new();
    let mut traversed: BTreeSet<(&'static str, &'static str)> = BTreeSet::new();
    while let Some((state, depth)) = queue.pop_front() {
        let from = state_name(state);
        assert!(declared_states.contains(from));
        if !visited.insert(from) {
            continue;
        }
        let is_terminal = spec.terminal.contains(&from);
        for &event in events {
            let on = event_name(event);
            let declared = spec
                .transitions
                .iter()
                .find(|transition| transition.from == from && transition.event == on);
            let expected = declared.and_then(|transition| {
                if transition.target == uniclaviger_kernel::REJECT_TARGET {
                    None
                } else {
                    Some(transition.target)
                }
            });
            match (step(state, event), expected) {
                (Some(next), Some(target)) => {
                    assert!(
                        !is_terminal,
                        "{}: terminal state {from} must not advance on {on}",
                        spec.name
                    );
                    assert_eq!(state_name(next), target, "{}: {from} on {on}", spec.name);
                    assert!(declared_states.contains(target));
                    traversed.insert((from, on));
                    if depth + 1 < MAX_DEPTH {
                        queue.push_back((next, depth + 1));
                    }
                }
                (None, None) => {
                    if let Some(transition) = declared {
                        assert_eq!(
                            transition.target,
                            uniclaviger_kernel::REJECT_TARGET,
                            "{}: declared transition {from} on {on} -> {} was rejected",
                            spec.name,
                            transition.target
                        );
                    }
                }
                (Some(next), None) => panic!(
                    "{}: undeclared transition {from} on {on} -> {}",
                    spec.name,
                    state_name(next)
                ),
                (None, Some(target)) => panic!(
                    "{}: declared transition {from} on {on} -> {target} was rejected",
                    spec.name
                ),
            }
        }
    }

    assert_eq!(
        visited, declared_states,
        "{}: every state must be reachable within depth {MAX_DEPTH}",
        spec.name
    );
    let declared_edges: BTreeSet<(&'static str, &'static str)> = spec
        .transitions
        .iter()
        .filter(|transition| transition.target != uniclaviger_kernel::REJECT_TARGET)
        .map(|transition| (transition.from, transition.event))
        .collect();
    assert_eq!(
        traversed, declared_edges,
        "{}: every declared transition must be traversable",
        spec.name
    );
    for terminal in spec.terminal {
        assert!(
            visited.contains(terminal),
            "{}: terminal state {terminal} must be reachable",
            spec.name
        );
    }
}

#[test]
fn store_task_machines_match_declared_form_under_bounded_exhaustion() {
    assert_bounded_exhaustive(
        &commit_binding_flow::SPEC,
        commit_binding_flow::State::Requested,
        commit_binding_flow::State::ALL,
        commit_binding_flow::Event::ALL,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
    );
    assert_bounded_exhaustive(
        &read_binding_flow::SPEC,
        read_binding_flow::State::Requested,
        read_binding_flow::State::ALL,
        read_binding_flow::Event::ALL,
        |state| state.name(),
        |event| event.name(),
        |state, event| state.step(event),
    );
}

struct TempDir {
    path: std::path::PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "uniclavigers-contract-{label}-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn write_proposal(expected: Revision, wallet_text: &str) -> ConditionalWriteProposal {
    ConditionalWriteProposal {
        scope: scope(),
        expected_revision: expected,
        change: BindingChange::Set(wallet(wallet_text)),
    }
}

#[test]
fn store_task_contract_holds_across_two_independent_stores() {
    let first = TempDir::new("store-a");
    let second = TempDir::new("store-b");
    for dir in [&first, &second] {
        let store = LocalStore::new(&dir.path);
        let initial_read = StoreReadTask::new(&store).run(&scope());
        assert_eq!(initial_read.terminal, read_binding_flow::State::Completed);
        assert_eq!(initial_read.outcome, ReadBindingOutcome::Absent);
        assert_eq!(
            initial_read.result,
            ProcessResult::Completed(Binding::unbound(Revision::INITIAL))
        );
        let applied = StoreWriteTask::new(&store).run(&write_proposal(Revision(0), WALLET_A));
        assert_eq!(applied.terminal, commit_binding_flow::State::Committed);
        assert_eq!(applied.result_class.terminal_state(), applied.terminal);
        assert_eq!(applied.result, StoreWriteResult::Applied(Revision(1)));
        assert_eq!(
            applied.outcome,
            CommitBindingOutcome::Committed(Revision(1))
        );
        let bound_read = StoreReadTask::new(&store).run(&scope());
        assert_eq!(bound_read.terminal, read_binding_flow::State::Completed);
        assert_eq!(
            bound_read.outcome,
            ReadBindingOutcome::Binding(Binding::bound(Revision(1), wallet(WALLET_A)))
        );
        assert_eq!(
            bound_read.result,
            ProcessResult::Completed(Binding::bound(Revision(1), wallet(WALLET_A)))
        );

        let conflict = StoreWriteTask::new(&store).run(&write_proposal(Revision(0), WALLET_B));
        assert_eq!(
            conflict.terminal,
            commit_binding_flow::State::RevisionConflict
        );
        assert_eq!(
            conflict.result,
            StoreWriteResult::Conflict(WriteConflict {
                expected: Revision(0),
                actual: Revision(1)
            })
        );
        assert_eq!(
            conflict.outcome,
            CommitBindingOutcome::RevisionConflict(WriteConflict {
                expected: Revision(0),
                actual: Revision(1)
            })
        );

        let noop = StoreWriteTask::new(&store).run(&write_proposal(Revision(1), WALLET_A));
        assert_eq!(noop.terminal, commit_binding_flow::State::Committed);
        assert_eq!(noop.result, StoreWriteResult::Applied(Revision(1)));
        assert_eq!(noop.outcome, CommitBindingOutcome::Committed(Revision(1)));

        let cleared = StoreWriteTask::new(&store).run(&ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(1),
            change: BindingChange::Clear,
        });
        assert_eq!(cleared.terminal, commit_binding_flow::State::Committed);
        assert_eq!(cleared.result, StoreWriteResult::Applied(Revision(2)));
        assert_eq!(
            cleared.outcome,
            CommitBindingOutcome::Committed(Revision(2))
        );
    }
}
