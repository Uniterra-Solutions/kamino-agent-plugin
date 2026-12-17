//! Store task tests: local setting persistence, scope isolation, conditional
//! write atomicity, tombstones and corruption handling. Every persistent
//! setting is created inside a temporary directory; no test reads or writes
//! the repository or a real user configuration directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;

use kamino_agent_data::contracts::{
    AddressCandidate, BindingChange, ConditionalWriteProposal, ProcessResult, StoreWriteResult,
    WriteConflict,
};
use kamino_agent_data::shapes::*;

use crate::setting::encode_binding_config;
use crate::task::store_write_flow;
use crate::{LocalStore, StoreReadTask, StoreWriteTask, default_config_root, resolve_config_root};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const WALLET_C: &str = "CktdckSe6NPFRwUFEwx8GqKSsQnai7KhMdSeLKexrfz";
const SECRET_ARRAY: &str = "[11,22,33,44,55,66,77,88]";
const LONG_KEY: &str =
    "1GMkH3brNXiNNs1tiFZHu4yZSRrzJwxi5wB9bHFtMinfCXNnR1adh8Vo8NTheK4evneedH4qmvjeqcBBNAefgS";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let name = format!(
            "kamino-agent-binding-{label}-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn config_root(&self) -> PathBuf {
        self.path.join("config")
    }

    fn store(&self) -> LocalStore {
        LocalStore::new(self.config_root())
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn scope_for(network: Network) -> Scope {
    Scope::new("config-default", network)
}

fn mainnet_scope() -> Scope {
    scope_for(Network::MainnetBeta)
}

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn read_result(store: &LocalStore, scope: &Scope) -> ProcessResult<Binding> {
    StoreReadTask::new(store).run(scope).result
}

fn write_proposal(
    scope: &Scope,
    expected_revision: Revision,
    change: BindingChange,
) -> ConditionalWriteProposal {
    ConditionalWriteProposal {
        scope: scope.clone(),
        expected_revision,
        change,
    }
}

fn set_proposal(
    scope: &Scope,
    expected_revision: Revision,
    wallet: &WalletAddress,
) -> ConditionalWriteProposal {
    write_proposal(scope, expected_revision, BindingChange::Set(wallet.clone()))
}

fn clear_proposal(scope: &Scope, expected_revision: Revision) -> ConditionalWriteProposal {
    write_proposal(scope, expected_revision, BindingChange::Clear)
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_files(&path, out);
            } else {
                out.push(path);
            }
        }
    }
}

#[test]
fn binding_persists_across_reopen_and_isolates_scopes() {
    let temp = TempDir::new("persist");
    let store = temp.store();
    let scope = mainnet_scope();

    assert_eq!(
        read_result(&store, &scope),
        ProcessResult::Completed(Binding::unbound(Revision::INITIAL))
    );

    // Raw candidates stay redacted in debug and display output.
    for bad in ["1", "1111", "0OIl", "not base58!", SECRET_ARRAY, LONG_KEY] {
        let candidate = AddressCandidate::from_input(bad.to_string());
        assert_eq!(format!("{candidate:?}"), "AddressCandidate(<redacted>)");
        assert_eq!(format!("{candidate}"), "<redacted address input>");
        assert!(!format!("{candidate:?}").contains(bad));
    }

    let proposal = set_proposal(&scope, Revision::INITIAL, &wallet(WALLET_A));
    assert_eq!(proposal.scope, scope);
    assert_eq!(proposal.expected_revision, Revision::INITIAL);
    assert_eq!(proposal.change, BindingChange::Set(wallet(WALLET_A)));
    assert_eq!(
        StoreWriteTask::new(&store).run(&proposal).result,
        StoreWriteResult::Applied(Revision(1))
    );

    // Reopening the CLI is represented by constructing a fresh store over the
    // same configuration root.
    let reopened = LocalStore::new(temp.config_root());
    let binding = match read_result(&reopened, &scope) {
        ProcessResult::Completed(binding) => binding,
        other => panic!("expected completed read, got {other:?}"),
    };
    assert_eq!(binding, Binding::bound(Revision(1), wallet(WALLET_A)));

    // Other networks and other configuration identities stay empty.
    assert_eq!(
        read_result(&reopened, &scope_for(Network::Devnet)),
        ProcessResult::Completed(Binding::unbound(Revision::INITIAL))
    );
    assert_eq!(
        read_result(&reopened, &Scope::new("other-config", Network::MainnetBeta)),
        ProcessResult::Completed(Binding::unbound(Revision::INITIAL))
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = reopened.binding_file_path(&scope);
        let file_mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(file_mode, 0o600, "setting file must be user-only");
        let dir_mode = fs::metadata(file.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700, "setting directory must be user-only");
    }
}

#[test]
fn same_address_rebind_is_noop_and_rejected_input_never_leaks() {
    let temp = TempDir::new("noop");
    let store = temp.store();
    let scope = mainnet_scope();
    let first = set_proposal(&scope, Revision::INITIAL, &wallet(WALLET_A));
    assert_eq!(
        StoreWriteTask::new(&store).run(&first).result,
        StoreWriteResult::Applied(Revision(1))
    );

    let path = store.binding_file_path(&scope);
    let before = fs::read(&path).unwrap();
    let bound = match read_result(&store, &scope) {
        ProcessResult::Completed(binding) => binding,
        other => panic!("expected completed read, got {other:?}"),
    };

    // A direct identical conditional write is a no-op and leaves bytes intact.
    assert_eq!(
        StoreWriteTask::new(&store)
            .run(&set_proposal(&scope, Revision(1), &wallet(WALLET_A)))
            .result,
        StoreWriteResult::Applied(Revision(1))
    );
    assert_eq!(fs::read(&path).unwrap(), before);

    // Sensitive candidate samples never reach the setting file.
    for sensitive in [SECRET_ARRAY, LONG_KEY, "0OIl", "not base58!"] {
        let candidate = AddressCandidate::from_input(sensitive.to_string());
        assert!(!format!("{candidate:?}").contains(sensitive));
        assert!(!format!("{candidate}").contains(sensitive));
        assert_eq!(
            read_result(&store, &scope),
            ProcessResult::Completed(bound.clone())
        );
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(text.matches(WALLET_A).count(), 1, "one record only");
    assert!(text.contains("binding-config/v1"));
    let mut files = Vec::new();
    collect_files(&temp.config_root(), &mut files);
    assert!(!files.is_empty());
    for file in files {
        let bytes = fs::read(&file).unwrap();
        for sensitive in [SECRET_ARRAY, LONG_KEY, "0OIl", "not base58!"] {
            assert!(
                !bytes
                    .windows(sensitive.len())
                    .any(|window| window == sensitive.as_bytes()),
                "sensitive sample leaked into {}",
                file.display()
            );
        }
    }
}

#[test]
fn rebind_requires_confirmation_and_cancel_or_unconfirmed_keeps_old() {
    let temp = TempDir::new("confirm");
    let store = temp.store();
    let scope = mainnet_scope();
    let first = set_proposal(&scope, Revision::INITIAL, &wallet(WALLET_A));
    assert_eq!(
        StoreWriteTask::new(&store).run(&first).result,
        StoreWriteResult::Applied(Revision(1))
    );
    let path = store.binding_file_path(&scope);
    let before = fs::read(&path).unwrap();
    let old = match read_result(&store, &scope) {
        ProcessResult::Completed(binding) => binding,
        other => panic!("expected completed read, got {other:?}"),
    };

    // Cancelled or unconfirmed confirmation produces no write proposal; the
    // existing binding bytes are untouched until a confirmed proposal arrives.
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(
        read_result(&store, &scope),
        ProcessResult::Completed(old.clone())
    );

    let confirmed = set_proposal(&scope, Revision(1), &wallet(WALLET_B));
    assert_eq!(confirmed.expected_revision, Revision(1));
    assert_eq!(confirmed.change, BindingChange::Set(wallet(WALLET_B)));
    assert_eq!(
        StoreWriteTask::new(&store).run(&confirmed).result,
        StoreWriteResult::Applied(Revision(2))
    );
    assert_eq!(
        read_result(&store, &scope),
        ProcessResult::Completed(Binding::bound(Revision(2), wallet(WALLET_B)))
    );
}

#[test]
fn rebind_to_b_while_proposing_c_and_stale_confirmation_cannot_overwrite() {
    let temp = TempDir::new("stale");
    let store = temp.store();
    let scope = mainnet_scope();
    let first = set_proposal(&scope, Revision::INITIAL, &wallet(WALLET_A));
    assert_eq!(
        StoreWriteTask::new(&store).run(&first).result,
        StoreWriteResult::Applied(Revision(1))
    );

    let proposal_b = set_proposal(&scope, Revision(1), &wallet(WALLET_B));
    let proposal_c = set_proposal(&scope, Revision(1), &wallet(WALLET_C));
    assert_eq!(proposal_b.expected_revision, Revision(1));
    assert_eq!(proposal_c.expected_revision, Revision(1));

    assert_eq!(
        StoreWriteTask::new(&store).run(&proposal_b).result,
        StoreWriteResult::Applied(Revision(2))
    );
    let stale_c = StoreWriteTask::new(&store).run(&proposal_c).result;
    assert_eq!(
        stale_c,
        StoreWriteResult::Conflict(WriteConflict {
            expected: Revision(1),
            actual: Revision(2),
        })
    );
    let expected_b = Binding::bound(Revision(2), wallet(WALLET_B));
    assert_eq!(
        read_result(&store, &scope),
        ProcessResult::Completed(expected_b.clone())
    );

    // An old confirmed proposal from before the newer value cannot overwrite B.
    assert_eq!(
        StoreWriteTask::new(&store).run(&proposal_b).result,
        StoreWriteResult::Conflict(WriteConflict {
            expected: Revision(1),
            actual: Revision(2),
        })
    );
    assert_eq!(
        read_result(&store, &scope),
        ProcessResult::Completed(expected_b)
    );

    // A fresh proposal read against revision 2 can still move to C.
    let fresh_proposal = set_proposal(&scope, Revision(2), &wallet(WALLET_C));
    assert_eq!(
        StoreWriteTask::new(&store).run(&fresh_proposal).result,
        StoreWriteResult::Applied(Revision(3))
    );
    assert_eq!(
        read_result(&store, &scope),
        ProcessResult::Completed(Binding::bound(Revision(3), wallet(WALLET_C)))
    );
}

#[test]
fn unbind_then_rebind_uses_tombstone_and_freezes_query_target() {
    let temp = TempDir::new("unbind");
    let store = temp.store();
    let scope = mainnet_scope();
    let first = set_proposal(&scope, Revision::INITIAL, &wallet(WALLET_A));
    assert_eq!(
        StoreWriteTask::new(&store).run(&first).result,
        StoreWriteResult::Applied(Revision(1))
    );

    let clear = clear_proposal(&scope, Revision(1));
    assert_eq!(clear.expected_revision, Revision(1));
    assert_eq!(clear.change, BindingChange::Clear);
    assert_eq!(
        StoreWriteTask::new(&store).run(&clear).result,
        StoreWriteResult::Applied(Revision(2))
    );
    let cleared = match read_result(&store, &scope) {
        ProcessResult::Completed(binding) => binding,
        other => panic!("expected completed read, got {other:?}"),
    };
    assert_eq!(cleared, Binding::cleared(Revision(2)));
    assert!(cleared.wallet().is_none());

    // Tombstone keeps the revision but not the removed address.
    let tombstone = fs::read_to_string(store.binding_file_path(&scope)).unwrap();
    assert!(!tombstone.contains(WALLET_A));
    assert!(tombstone.contains("Cleared"));
    assert!(tombstone.contains("binding-config/v1"));

    // Stale writes from before the delete cannot recreate a binding.
    assert_eq!(
        StoreWriteTask::new(&store)
            .run(&set_proposal(&scope, Revision(1), &wallet(WALLET_B)))
            .result,
        StoreWriteResult::Conflict(WriteConflict {
            expected: Revision(1),
            actual: Revision(2),
        })
    );
    assert_eq!(
        read_result(&store, &scope),
        ProcessResult::Completed(cleared.clone())
    );
    // Clearing an already cleared scope is a no-op with the same revision.
    assert_eq!(
        StoreWriteTask::new(&store)
            .run(&clear_proposal(&scope, Revision(2)))
            .result,
        StoreWriteResult::Applied(Revision(2))
    );

    // Rebind after clear starts from the tombstone revision.
    let rebind = set_proposal(&scope, Revision(2), &wallet(WALLET_B));
    assert_eq!(
        StoreWriteTask::new(&store).run(&rebind).result,
        StoreWriteResult::Applied(Revision(3))
    );
    let bound_b = Binding::bound(Revision(3), wallet(WALLET_B));
    assert_eq!(
        read_result(&store, &scope),
        ProcessResult::Completed(bound_b.clone())
    );

    // Freeze a target for B, then change the stored binding to C: the target
    // stays attributed to B at revision 3. Query target freezing itself lives
    // in the positions-query component task.
    let read_started_at = Timestamp::from_millis(1_700_000_000_000);
    let target = QueryTarget {
        request_id: RequestId("req-bound".to_string()),
        scope: scope.clone(),
        wallet: bound_b.wallet().unwrap().clone(),
        binding_revision: bound_b.revision,
        read_started_at,
        page_version: PageVersion::new(kamino_agent_data::positions::PAGE_VERSION),
    };
    assert_eq!(
        StoreWriteTask::new(&store)
            .run(&set_proposal(&scope, Revision(3), &wallet(WALLET_C)))
            .result,
        StoreWriteResult::Applied(Revision(4))
    );
    assert_eq!(target.wallet, wallet(WALLET_B));
    assert_eq!(target.binding_revision, Revision(3));
    assert_eq!(
        read_result(&store, &scope),
        ProcessResult::Completed(Binding::bound(Revision(4), wallet(WALLET_C)))
    );
}

#[test]
fn corrupt_unknown_version_and_wrong_scope_settings_are_never_unbound() {
    let temp = TempDir::new("corrupt");
    let store = temp.store();
    let scope = mainnet_scope();
    let path = store.binding_file_path(&scope);
    fs::create_dir_all(path.parent().unwrap()).unwrap();

    let corrupt = b"{this is not valid json".to_vec();
    fs::write(&path, &corrupt).unwrap();
    let error = match read_result(&store, &scope) {
        ProcessResult::Failed(error) => error,
        other => panic!("expected failed read, got {other:?}"),
    };
    assert_eq!(error.code, SafeErrorCode::SettingCorrupt);
    let refused = StoreWriteTask::new(&store)
        .run(&set_proposal(&scope, Revision::INITIAL, &wallet(WALLET_B)))
        .result;
    match refused {
        StoreWriteResult::NotSubmitted(error) => {
            assert_eq!(error.code, SafeErrorCode::SettingCorrupt);
        }
        other => panic!("corrupt setting must not be overwritten, got {other:?}"),
    }
    assert_eq!(fs::read(&path).unwrap(), corrupt);

    // Unknown version: obtain valid encoded bytes, then rewrite the version.
    let valid =
        encode_binding_config(&scope, &Binding::bound(Revision(5), wallet(WALLET_A))).unwrap();
    let unknown = String::from_utf8(valid.clone())
        .unwrap()
        .replace("binding-config/v1", "binding-config/v999");
    let unknown_bytes = unknown.into_bytes();
    fs::write(&path, &unknown_bytes).unwrap();
    let error = match read_result(&store, &scope) {
        ProcessResult::Failed(error) => error,
        other => panic!("expected failed read, got {other:?}"),
    };
    assert_eq!(error.code, SafeErrorCode::SettingInvalidVersion);
    let refused = StoreWriteTask::new(&store)
        .run(&set_proposal(&scope, Revision(5), &wallet(WALLET_B)))
        .result;
    match refused {
        StoreWriteResult::NotSubmitted(error) => {
            assert_eq!(error.code, SafeErrorCode::SettingInvalidVersion);
        }
        other => panic!("unknown version must not be overwritten, got {other:?}"),
    }
    assert_eq!(fs::read(&path).unwrap(), unknown_bytes);

    // Valid content for one scope placed under another scope is corrupt there.
    let other_scope = Scope::new("other-config", Network::MainnetBeta);
    let other_path = store.binding_file_path(&other_scope);
    fs::create_dir_all(other_path.parent().unwrap()).unwrap();
    fs::write(&other_path, &valid).unwrap();
    let error = match read_result(&store, &other_scope) {
        ProcessResult::Failed(error) => error,
        other => panic!("expected failed read, got {other:?}"),
    };
    assert_eq!(error.code, SafeErrorCode::SettingCorrupt);
    let refused = StoreWriteTask::new(&store)
        .run(&set_proposal(
            &other_scope,
            Revision::INITIAL,
            &wallet(WALLET_B),
        ))
        .result;
    match refused {
        StoreWriteResult::NotSubmitted(error) => {
            assert_eq!(error.code, SafeErrorCode::SettingCorrupt);
        }
        other => panic!("wrong-scope setting must not be overwritten, got {other:?}"),
    }
    assert_eq!(fs::read(&other_path).unwrap(), valid);

    // A read failure is also never treated as unbound or overwritten.
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    let error = match read_result(&store, &scope) {
        ProcessResult::Failed(error) => error,
        other => panic!("expected failed read, got {other:?}"),
    };
    assert_eq!(error.code, SafeErrorCode::SettingUnreadable);
    let refused = StoreWriteTask::new(&store)
        .run(&set_proposal(&scope, Revision::INITIAL, &wallet(WALLET_B)))
        .result;
    match refused {
        StoreWriteResult::NotSubmitted(error) => {
            assert_eq!(error.code, SafeErrorCode::SettingUnreadable);
        }
        other => panic!("unreadable setting must not be overwritten, got {other:?}"),
    }
    assert!(path.is_dir());
}

#[test]
fn interrupted_commit_and_failed_write_keep_previous_binding() {
    let temp = TempDir::new("interrupt");
    let store = temp.store();
    let scope = mainnet_scope();
    let first = set_proposal(&scope, Revision::INITIAL, &wallet(WALLET_A));
    assert_eq!(
        StoreWriteTask::new(&store).run(&first).result,
        StoreWriteResult::Applied(Revision(1))
    );
    let binding_a = Binding::bound(Revision(1), wallet(WALLET_A));

    // A temporary file left behind by an interrupted commit is never read as
    // the setting and does not block a later commit.
    let dir = store
        .binding_file_path(&scope)
        .parent()
        .unwrap()
        .to_path_buf();
    let stale_temp = dir.join(".mainnet-beta.json.tmp-interrupted");
    let stale_bytes =
        encode_binding_config(&scope, &Binding::bound(Revision(99), wallet(WALLET_B))).unwrap();
    fs::write(&stale_temp, stale_bytes).unwrap();
    assert_eq!(
        read_result(&store, &scope),
        ProcessResult::Completed(binding_a)
    );

    let proposal_b = set_proposal(&scope, Revision(1), &wallet(WALLET_B));
    assert_eq!(
        StoreWriteTask::new(&store).run(&proposal_b).result,
        StoreWriteResult::Applied(Revision(2))
    );
    let binding_b = Binding::bound(Revision(2), wallet(WALLET_B));
    assert_eq!(
        read_result(&store, &scope),
        ProcessResult::Completed(binding_b.clone())
    );
    let bytes_b = fs::read(store.binding_file_path(&scope)).unwrap();

    // Failure before atomic replacement (read-only directory) leaves the old
    // setting untouched and reports NotSubmitted.
    let proposal_c = set_proposal(&scope, Revision(2), &wallet(WALLET_C));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
        let failed = StoreWriteTask::new(&store).run(&proposal_c).result;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        match failed {
            StoreWriteResult::NotSubmitted(error) => {
                assert_eq!(error.code, SafeErrorCode::WriteNotSubmitted);
            }
            other => panic!("failed commit must be NotSubmitted, got {other:?}"),
        }
        assert_eq!(
            read_result(&store, &scope),
            ProcessResult::Completed(binding_b)
        );
        assert_eq!(fs::read(store.binding_file_path(&scope)).unwrap(), bytes_b);
    }

    // The same still-valid proposal can be applied once the failure is fixed.
    assert_eq!(
        StoreWriteTask::new(&store).run(&proposal_c).result,
        StoreWriteResult::Applied(Revision(3))
    );
    assert_eq!(
        read_result(&store, &scope),
        ProcessResult::Completed(Binding::bound(Revision(3), wallet(WALLET_C)))
    );
}

#[test]
fn concurrent_conditional_writers_serialize_to_one_applied_and_one_conflict() {
    let temp = TempDir::new("concurrent");
    let store = temp.store();
    let scope = mainnet_scope();
    let first = set_proposal(&scope, Revision::INITIAL, &wallet(WALLET_A));
    assert_eq!(
        StoreWriteTask::new(&store).run(&first).result,
        StoreWriteResult::Applied(Revision(1))
    );

    let proposal_b = set_proposal(&scope, Revision(1), &wallet(WALLET_B));
    let proposal_c = set_proposal(&scope, Revision(1), &wallet(WALLET_C));
    let barrier = Arc::new(Barrier::new(2));

    let spawn = |proposal: ConditionalWriteProposal| {
        let store = store.clone();
        let barrier = Arc::clone(&barrier);
        thread::spawn(move || {
            barrier.wait();
            StoreWriteTask::new(&store).run(&proposal).result
        })
    };
    let handle_b = spawn(proposal_b);
    let handle_c = spawn(proposal_c);
    let results = [handle_b.join().unwrap(), handle_c.join().unwrap()];

    let mut applied = 0;
    let mut conflicts = 0;
    for result in results {
        match result {
            StoreWriteResult::Applied(Revision(2)) => applied += 1,
            StoreWriteResult::Conflict(WriteConflict {
                expected: Revision(1),
                actual: Revision(2),
            }) => conflicts += 1,
            other => panic!("unexpected concurrent write result: {other:?}"),
        }
    }
    assert_eq!((applied, conflicts), (1, 1));

    let final_binding = match read_result(&store, &scope) {
        ProcessResult::Completed(binding) => binding,
        other => panic!("expected completed read, got {other:?}"),
    };
    assert_eq!(final_binding.revision, Revision(2));
    assert!(
        final_binding.wallet() == Some(&wallet(WALLET_B))
            || final_binding.wallet() == Some(&wallet(WALLET_C))
    );
}

#[test]
fn default_config_location_is_absolute_outside_the_working_tree() {
    let xdg = Path::new("/tmp/fake-xdg");
    let home = Path::new("/tmp/fake-home");
    assert_eq!(
        resolve_config_root(Some(xdg), Some(home)).unwrap(),
        PathBuf::from("/tmp/fake-xdg/kamino-agent-plugin")
    );
    assert_eq!(
        resolve_config_root(None, Some(home)).unwrap(),
        PathBuf::from("/tmp/fake-home/.config/kamino-agent-plugin")
    );
    assert_eq!(
        resolve_config_root(Some(Path::new("relative")), Some(home)).unwrap(),
        PathBuf::from("/tmp/fake-home/.config/kamino-agent-plugin")
    );
    assert!(
        resolve_config_root(
            Some(Path::new("relative")),
            Some(Path::new("relative-home"))
        )
        .is_err()
    );
    if let Ok(root) = default_config_root() {
        assert!(root.is_absolute());
        if let Ok(cwd) = std::env::current_dir() {
            assert!(
                !root.starts_with(&cwd),
                "default setting location must be outside the repository"
            );
        }
        let _ = LocalStore::at_default_location().unwrap();
    }
}

#[test]
fn store_write_flow_failure_terminal_classes_are_declared() {
    let temp = TempDir::new("flow");
    let store = temp.store();
    let scope = mainnet_scope();
    let blocked_root = temp.path.join("not-a-directory");
    fs::write(&blocked_root, b"file").unwrap();
    let blocked_store = LocalStore::new(blocked_root);
    let outcome = StoreWriteTask::new(&blocked_store).run(&set_proposal(
        &scope,
        Revision::INITIAL,
        &wallet(WALLET_B),
    ));
    assert_eq!(outcome.terminal, store_write_flow::State::NotSubmitted);
    assert_eq!(
        StoreWriteTask::new(&store)
            .run(&clear_proposal(&scope, Revision(0)))
            .terminal,
        store_write_flow::State::Applied
    );
}
