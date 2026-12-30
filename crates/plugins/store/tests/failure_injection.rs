//! Failure injection for the store plugin.

use std::sync::atomic::{AtomicU64, Ordering};

use uniclaviger_data::contracts::*;
use uniclaviger_data::shapes::*;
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
    Scope::new("config-failure", Network::MainnetBeta)
}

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
            "uniclavigers-failure-{label}-{}-{}",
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
fn store_write_failure_never_overwrites_existing_setting() {
    let dir = TempDir::new("store");
    let store = LocalStore::new(&dir.path);
    let proposal_a = ConditionalWriteProposal {
        scope: scope(),
        expected_revision: Revision(0),
        change: BindingChange::Set(wallet(WALLET_A)),
    };
    assert_eq!(
        StoreWriteTask::new(&store).run(&proposal_a).result,
        StoreWriteResult::Applied(Revision(1))
    );
    let path = setting_path(&dir.path, &scope());
    let before = std::fs::read(&path).unwrap();

    // Root replaced by a regular file: directory preparation fails before any
    // lock, write, replace or removal.
    let blocked = TempDir::new("blocked");
    let blocked_root = blocked.path.join("not-a-directory");
    std::fs::write(&blocked_root, b"file").unwrap();
    let blocked_store = LocalStore::new(blocked_root);
    let blocked_proposal = ConditionalWriteProposal {
        scope: scope(),
        expected_revision: Revision(0),
        change: BindingChange::Set(wallet(WALLET_B)),
    };
    let outcome = StoreWriteTask::new(&blocked_store).run(&blocked_proposal);
    assert_eq!(outcome.terminal, commit_binding_flow::State::NotSubmitted);
    assert_eq!(outcome.result_class.terminal_state(), outcome.terminal);
    assert!(matches!(outcome.result, StoreWriteResult::NotSubmitted(_)));

    // A conflicting revision on the real store leaves the file byte-identical.
    let conflict = StoreWriteTask::new(&store).run(&ConditionalWriteProposal {
        scope: scope(),
        expected_revision: Revision(0),
        change: BindingChange::Set(wallet(WALLET_B)),
    });
    assert_eq!(
        conflict.terminal,
        commit_binding_flow::State::RevisionConflict
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);

    // Corrupt and insecure current settings refuse commit with their typed
    // terminals and preserve the stored bytes.
    let corrupt_dir = TempDir::new("write-corrupt");
    let corrupt_store = LocalStore::new(&corrupt_dir.path);
    let corrupt_path = setting_path(&corrupt_dir.path, &scope());
    std::fs::create_dir_all(corrupt_path.parent().unwrap()).unwrap();
    let corrupt_bytes = b"{not-json".to_vec();
    std::fs::write(&corrupt_path, &corrupt_bytes).unwrap();
    let corrupt = StoreWriteTask::new(&corrupt_store).run(&ConditionalWriteProposal {
        scope: scope(),
        expected_revision: Revision(0),
        change: BindingChange::Set(wallet(WALLET_B)),
    });
    assert_eq!(corrupt.terminal, commit_binding_flow::State::Corrupt);
    assert!(matches!(
        &corrupt.outcome,
        CommitBindingOutcome::Corrupt(error) if error.code == SafeErrorCode::SettingCorrupt
    ));
    assert!(matches!(
        &corrupt.result,
        StoreWriteResult::NotSubmitted(error) if error.code == SafeErrorCode::SettingCorrupt
    ));
    assert_eq!(std::fs::read(&corrupt_path).unwrap(), corrupt_bytes);

    let insecure_dir = TempDir::new("write-insecure");
    let insecure_store = LocalStore::new(&insecure_dir.path);
    let insecure_path = setting_path(&insecure_dir.path, &scope());
    std::fs::create_dir_all(&insecure_path).unwrap();
    let insecure = StoreWriteTask::new(&insecure_store).run(&ConditionalWriteProposal {
        scope: scope(),
        expected_revision: Revision(0),
        change: BindingChange::Set(wallet(WALLET_B)),
    });
    assert_eq!(insecure.terminal, commit_binding_flow::State::Insecure);
    assert!(matches!(
        &insecure.outcome,
        CommitBindingOutcome::Insecure(error) if error.code == SafeErrorCode::SettingUnreadable
    ));
    assert!(matches!(
        &insecure.result,
        StoreWriteResult::NotSubmitted(error) if error.code == SafeErrorCode::SettingUnreadable
    ));
    assert!(insecure_path.is_dir());
}

#[test]
fn store_read_answers_absent_corrupt_and_insecure_outcomes() {
    let absent_dir = TempDir::new("read-absent");
    let absent = StoreReadTask::new(&LocalStore::new(&absent_dir.path)).run(&scope());
    assert_eq!(absent.terminal, read_binding_flow::State::Completed);
    assert_eq!(absent.outcome, ReadBindingOutcome::Absent);
    assert_eq!(
        absent.result,
        ProcessResult::Completed(Binding::unbound(Revision::INITIAL))
    );

    let corrupt_dir = TempDir::new("read-corrupt");
    let corrupt_path = setting_path(&corrupt_dir.path, &scope());
    std::fs::create_dir_all(corrupt_path.parent().unwrap()).unwrap();
    std::fs::write(&corrupt_path, b"{not-json").unwrap();
    let corrupt = StoreReadTask::new(&LocalStore::new(&corrupt_dir.path)).run(&scope());
    assert_eq!(corrupt.terminal, read_binding_flow::State::Corrupt);
    assert!(matches!(
        &corrupt.outcome,
        ReadBindingOutcome::Corrupt(error) if error.code == SafeErrorCode::SettingCorrupt
    ));
    assert!(matches!(
        &corrupt.result,
        ProcessResult::Failed(error) if error.code == SafeErrorCode::SettingCorrupt
    ));

    let insecure_dir = TempDir::new("read-insecure");
    let insecure_path = setting_path(&insecure_dir.path, &scope());
    std::fs::create_dir_all(&insecure_path).unwrap();
    let insecure = StoreReadTask::new(&LocalStore::new(&insecure_dir.path)).run(&scope());
    assert_eq!(insecure.terminal, read_binding_flow::State::Insecure);
    assert!(matches!(
        &insecure.outcome,
        ReadBindingOutcome::Insecure(error) if error.code == SafeErrorCode::SettingUnreadable
    ));
    assert!(matches!(
        &insecure.result,
        ProcessResult::Failed(error) if error.code == SafeErrorCode::SettingUnreadable
    ));
}
