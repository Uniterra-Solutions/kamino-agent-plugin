//! Contract tests for the store plugin task machines.

use std::sync::atomic::{AtomicU64, Ordering};

use kamino_agent_data::contracts::*;
use kamino_agent_data::shapes::*;
use kamino_agent_kernel::{MachineSpec, validate_machine};
use kamino_agent_plugin_store::{
    LocalStore, StoreReadTask, StoreWriteTask, store_read_flow, store_write_flow,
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
        "store_write_flow",
        &store_write_flow::SPEC,
        &[
            "Begin",
            "LockAcquired",
            "VersionRead",
            "RevisionCurrent",
            "Encoded",
            "TempWritten",
            "Replaced",
            "Verified",
        ],
        &[
            "Accepted",
            "Locking",
            "ReadingVersion",
            "CheckingRevision",
            "Encoding",
            "WritingTemp",
            "Replacing",
            "Verifying",
            "Applied",
        ],
    );
    assert_machine(
        "store_write_flow",
        &store_write_flow::SPEC,
        &[
            "Begin",
            "LockAcquired",
            "VersionRead",
            "RevisionCurrent",
            "Encoded",
            "TempWritten",
            "ClearedMarkerWritten",
            "Verified",
        ],
        &[
            "Accepted",
            "Locking",
            "ReadingVersion",
            "CheckingRevision",
            "Encoding",
            "WritingTemp",
            "Replacing",
            "Verifying",
            "Applied",
        ],
    );
    assert_machine(
        "store_write_flow",
        &store_write_flow::SPEC,
        &["Begin", "LockFailed"],
        &["Accepted", "Locking", "NotSubmitted"],
    );
    assert_machine(
        "store_write_flow",
        &store_write_flow::SPEC,
        &["Begin", "LockAcquired", "VersionRead", "RevisionConflict"],
        &[
            "Accepted",
            "Locking",
            "ReadingVersion",
            "CheckingRevision",
            "Conflict",
        ],
    );
    assert_machine(
        "store_write_flow",
        &store_write_flow::SPEC,
        &[
            "Begin",
            "LockAcquired",
            "VersionRead",
            "RevisionCurrent",
            "Encoded",
            "TempWritten",
            "Replaced",
            "VerifyFailed",
        ],
        &[
            "Accepted",
            "Locking",
            "ReadingVersion",
            "CheckingRevision",
            "Encoding",
            "WritingTemp",
            "Replacing",
            "Verifying",
            "Uncertain",
        ],
    );
    assert_machine(
        "store_read_flow",
        &store_read_flow::SPEC,
        &["Begin", "ReadOk"],
        &["Accepted", "Reading", "Completed"],
    );
    assert_machine(
        "store_read_flow",
        &store_read_flow::SPEC,
        &["Begin", "ReadFailed"],
        &["Accepted", "Reading", "Failed"],
    );
}

struct TempDir {
    path: std::path::PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "kamino-agent-plugins-contract-{label}-{}-{}",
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
        assert_eq!(initial_read.terminal, store_read_flow::State::Completed);
        assert_eq!(
            initial_read.result,
            ProcessResult::Completed(Binding::unbound(Revision::INITIAL))
        );
        let applied = StoreWriteTask::new(&store).run(&write_proposal(Revision(0), WALLET_A));
        assert_eq!(applied.terminal, store_write_flow::State::Applied);
        assert_eq!(applied.result_class.terminal_state(), applied.terminal);
        assert_eq!(applied.result, StoreWriteResult::Applied(Revision(1)));

        let conflict = StoreWriteTask::new(&store).run(&write_proposal(Revision(0), WALLET_B));
        assert_eq!(conflict.terminal, store_write_flow::State::Conflict);
        assert_eq!(
            conflict.result,
            StoreWriteResult::Conflict(WriteConflict {
                expected: Revision(0),
                actual: Revision(1)
            })
        );

        let noop = StoreWriteTask::new(&store).run(&write_proposal(Revision(1), WALLET_A));
        assert_eq!(noop.terminal, store_write_flow::State::Applied);
        assert_eq!(noop.result, StoreWriteResult::Applied(Revision(1)));

        let cleared = StoreWriteTask::new(&store).run(&ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(1),
            change: BindingChange::Clear,
        });
        assert_eq!(cleared.terminal, store_write_flow::State::Applied);
        assert_eq!(cleared.result, StoreWriteResult::Applied(Revision(2)));
    }
}
