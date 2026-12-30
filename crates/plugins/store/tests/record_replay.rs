//! Record-and-replay tests for the store plugin.

use std::sync::atomic::{AtomicU64, Ordering};

use uniclaviger_data::contracts::*;
use uniclaviger_data::shapes::*;
use uniclaviger_store::{
    LocalStore, StoreReadTask, StoreWriteTask, commit_binding_flow, read_binding_flow,
};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-replay", Network::MainnetBeta)
}

// ---------------------------------------------------------------------------
// Store replay: identical recorded interaction in two fresh temp directories
// ---------------------------------------------------------------------------

fn setting_path(root: &std::path::Path, scope: &Scope) -> std::path::PathBuf {
    root.join(scope.config_id.0.as_str())
        .join(format!("{}.json", scope.network.as_str()))
}

struct TempDir {
    path: std::path::PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "uniclavigers-replay-{label}-{}-{}",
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

#[test]
fn store_replays_recorded_interaction_in_fresh_temporary_stores() {
    let first = TempDir::new("store-a");
    let second = TempDir::new("store-b");
    let run = |dir: &TempDir| {
        let store = LocalStore::new(&dir.path);
        let mut outcomes = Vec::new();
        let read = StoreReadTask::new(&store).run(&scope());
        assert_eq!(read.terminal, read_binding_flow::State::Completed);
        let set_a = StoreWriteTask::new(&store).run(&ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(0),
            change: BindingChange::Set(wallet(WALLET_A)),
        });
        assert_eq!(set_a.terminal, commit_binding_flow::State::Committed);
        outcomes.push(set_a.result);
        let stale = StoreWriteTask::new(&store).run(&ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(0),
            change: BindingChange::Set(wallet(WALLET_B)),
        });
        assert_eq!(stale.terminal, commit_binding_flow::State::RevisionConflict);
        outcomes.push(stale.result);
        let set_b = StoreWriteTask::new(&store).run(&ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(1),
            change: BindingChange::Set(wallet(WALLET_B)),
        });
        assert_eq!(set_b.terminal, commit_binding_flow::State::Committed);
        outcomes.push(set_b.result);
        let cleared = StoreWriteTask::new(&store).run(&ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(2),
            change: BindingChange::Clear,
        });
        assert_eq!(cleared.terminal, commit_binding_flow::State::Committed);
        outcomes.push(cleared.result);
        (
            outcomes,
            std::fs::read(setting_path(&dir.path, &scope())).unwrap(),
        )
    };
    let (first_outcomes, first_bytes) = run(&first);
    let (second_outcomes, second_bytes) = run(&second);
    assert_eq!(first_outcomes, second_outcomes);
    assert_eq!(first_bytes, second_bytes);
    assert_eq!(
        first_outcomes,
        vec![
            StoreWriteResult::Applied(Revision(1)),
            StoreWriteResult::Conflict(WriteConflict {
                expected: Revision(0),
                actual: Revision(1)
            }),
            StoreWriteResult::Applied(Revision(2)),
            StoreWriteResult::Applied(Revision(3)),
        ]
    );
}
