//! Integration tests for the binding component and local conditional store.
//!
//! Every persistent setting is created inside a temporary directory; no test
//! reads or writes the repository or a real user configuration directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use kamino_agent_component_wallet_binding::binding::binding_is_unbound;
use kamino_agent_component_wallet_binding::binding::{
    BindingDecision, BindingIntent, PendingRebind, READ_ONLY_PURPOSE, answer_confirmation,
    binding_flow, create_query_target, decide_binding, encode_binding_config, parse_public_address,
};
use kamino_agent_data::contracts::{
    AddressCandidate, BindingChange, ConditionalWriteProposal, ConfirmationOutcome, ProcessResult,
    QueryTargetRequest, RebindConfirmation, StoreWriteResult, WriteConflict,
};
use kamino_agent_data::positions::PAGE_VERSION;
use kamino_agent_data::shapes::*;
use kamino_agent_plugin_store::{LocalStore, default_config_root, resolve_config_root};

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
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let name = format!(
            "kamino-agent-binding-{label}-{}-{nanos}-{}",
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
    match store.read_binding(scope) {
        Ok(binding) => ProcessResult::Completed(binding),
        Err(error) => ProcessResult::Failed(error),
    }
}

fn decide_from_store(store: &LocalStore, scope: &Scope, intent: BindingIntent) -> BindingDecision {
    decide_binding(scope.clone(), intent, read_result(store, scope))
}

fn start_bind(store: &LocalStore, scope: &Scope, raw: &str) -> BindingDecision {
    match parse_public_address(raw.to_string()) {
        ProcessResult::Completed(parsed) => {
            decide_from_store(store, scope, BindingIntent::Bind(parsed))
        }
        ProcessResult::Refused(error)
        | ProcessResult::Unavailable(error)
        | ProcessResult::Failed(error) => BindingDecision::Rejected(error),
    }
}

fn expect_proposal(decision: BindingDecision) -> ConditionalWriteProposal {
    match decision {
        BindingDecision::SubmitProposal(proposal) => proposal,
        other => panic!("expected proposal, got {other:?}"),
    }
}

fn expect_pending(decision: BindingDecision) -> PendingRebind {
    match decision {
        BindingDecision::AwaitConfirmation(pending) => pending,
        other => panic!("expected confirmation, got {other:?}"),
    }
}

fn set_proposal(
    scope: &Scope,
    expected_revision: Revision,
    wallet: &WalletAddress,
) -> ConditionalWriteProposal {
    ConditionalWriteProposal {
        scope: scope.clone(),
        expected_revision,
        change: BindingChange::Set(wallet.clone()),
    }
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
        decide_from_store(&store, &scope, BindingIntent::View),
        BindingDecision::Current(Binding::unbound(Revision::INITIAL))
    );

    for bad in [
        "1",
        "1111",
        "0OIl",
        "not base58!",
        SECRET_ARRAY,
        LONG_KEY,
        "",
    ] {
        let candidate = AddressCandidate::from_input(bad.to_string());
        assert_eq!(
            format!("{candidate:?}"),
            "AddressCandidate(<redacted>)",
            "debug output must redact candidate"
        );
        let decision = start_bind(&store, &scope, bad);
        match decision {
            BindingDecision::Rejected(error) => {
                assert_eq!(error.code, SafeErrorCode::InvalidInput);
                assert!(error.message.contains("invalid public address"));
                if !bad.is_empty() {
                    assert!(!error.message.contains(bad));
                }
            }
            other => panic!("invalid input {bad:?} must be rejected, got {other:?}"),
        }
        assert!(binding_is_unbound(&store.read_binding(&scope).unwrap()));
    }

    let proposal = expect_proposal(start_bind(&store, &scope, WALLET_A));
    assert_eq!(proposal.scope, scope);
    assert_eq!(proposal.expected_revision, Revision::INITIAL);
    assert_eq!(proposal.change, BindingChange::Set(wallet(WALLET_A)));
    assert_eq!(
        store.apply_conditional(&proposal),
        StoreWriteResult::Applied(Revision(1))
    );

    // Reopening the CLI is represented by constructing a fresh store over the
    // same configuration root.
    let reopened = LocalStore::new(temp.config_root());
    let binding = reopened.read_binding(&scope).unwrap();
    assert_eq!(binding, Binding::bound(Revision(1), wallet(WALLET_A)));
    let view = decide_from_store(&reopened, &scope, BindingIntent::View);
    assert_eq!(view, BindingDecision::Current(binding.clone()));
    assert_eq!(view.machine_state(), binding_flow::State::Current);
    assert!(READ_ONLY_PURPOSE.contains("read-only"));
    assert!(READ_ONLY_PURPOSE.contains("does not prove ownership"));

    // Other networks and other configuration identities stay empty.
    assert!(binding_is_unbound(
        &reopened.read_binding(&scope_for(Network::Devnet)).unwrap(),
    ));
    assert!(binding_is_unbound(
        &reopened
            .read_binding(&Scope::new("other-config", Network::MainnetBeta))
            .unwrap(),
    ));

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
    let first = expect_proposal(start_bind(&store, &scope, WALLET_A));
    assert_eq!(
        store.apply_conditional(&first),
        StoreWriteResult::Applied(Revision(1))
    );

    let path = store.binding_file_path(&scope);
    let before = fs::read(&path).unwrap();
    let bound = store.read_binding(&scope).unwrap();

    // Re-entering the same address returns the current binding without a
    // proposal, and a direct identical conditional write is also a no-op.
    let same = start_bind(&store, &scope, WALLET_A);
    assert_eq!(same, BindingDecision::Current(bound.clone()));
    assert_eq!(
        store.apply_conditional(&set_proposal(&scope, Revision(1), &wallet(WALLET_A))),
        StoreWriteResult::Applied(Revision(1))
    );
    assert_eq!(fs::read(&path).unwrap(), before);

    for sensitive in [SECRET_ARRAY, LONG_KEY, "0OIl", "not base58!"] {
        let decision = start_bind(&store, &scope, sensitive);
        match decision {
            BindingDecision::Rejected(error) => {
                assert!(!error.message.contains(sensitive));
                assert!(!format!("{error:?}").contains(sensitive));
            }
            other => panic!("expected rejection for sensitive sample, got {other:?}"),
        }
        assert_eq!(store.read_binding(&scope).unwrap(), bound);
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
    let first = expect_proposal(start_bind(&store, &scope, WALLET_A));
    assert_eq!(
        store.apply_conditional(&first),
        StoreWriteResult::Applied(Revision(1))
    );
    let path = store.binding_file_path(&scope);
    let before = fs::read(&path).unwrap();
    let old = store.read_binding(&scope).unwrap();

    let pending = expect_pending(start_bind(&store, &scope, WALLET_B));
    assert_eq!(
        pending.confirmation,
        RebindConfirmation {
            scope: scope.clone(),
            current: wallet(WALLET_A),
            proposed: wallet(WALLET_B),
        }
    );
    assert_eq!(pending.expected_revision, Revision(1));

    let cancelled = pending.answer(ConfirmationOutcome::Cancelled);
    assert_eq!(cancelled, BindingDecision::Current(old.clone()));
    assert_eq!(cancelled.machine_state(), binding_flow::State::Current);
    let unconfirmed = answer_confirmation(
        &pending,
        ProcessResult::Completed(ConfirmationOutcome::Unconfirmed),
    );
    assert_eq!(unconfirmed, BindingDecision::Current(old.clone()));
    let failed_confirmation = answer_confirmation(
        &pending,
        ProcessResult::Failed(SafeError::new(
            SafeErrorCode::TimedOut,
            "confirmation did not arrive",
        )),
    );
    assert_eq!(failed_confirmation, BindingDecision::Current(old.clone()));
    assert_eq!(store.read_binding(&scope).unwrap(), old);
    assert_eq!(fs::read(&path).unwrap(), before);

    let confirmed = answer_confirmation(
        &pending,
        ProcessResult::Completed(ConfirmationOutcome::Confirmed),
    );
    assert_eq!(
        confirmed.machine_state(),
        binding_flow::State::SubmitProposal
    );
    let proposal = expect_proposal(confirmed);
    assert_eq!(proposal.expected_revision, Revision(1));
    assert_eq!(proposal.change, BindingChange::Set(wallet(WALLET_B)));
    assert_eq!(
        store.apply_conditional(&proposal),
        StoreWriteResult::Applied(Revision(2))
    );
    assert_eq!(
        store.read_binding(&scope).unwrap(),
        Binding::bound(Revision(2), wallet(WALLET_B))
    );
}

#[test]
fn rebind_to_b_while_proposing_c_and_stale_confirmation_cannot_overwrite() {
    let temp = TempDir::new("stale");
    let store = temp.store();
    let scope = mainnet_scope();
    let first = expect_proposal(start_bind(&store, &scope, WALLET_A));
    assert_eq!(
        store.apply_conditional(&first),
        StoreWriteResult::Applied(Revision(1))
    );

    // Both B and C were proposed against revision 1 while A was stored.
    let pending_b = expect_pending(start_bind(&store, &scope, WALLET_B));
    let pending_c = expect_pending(start_bind(&store, &scope, WALLET_C));
    let proposal_b = expect_proposal(pending_b.answer(ConfirmationOutcome::Confirmed));
    let proposal_c = expect_proposal(pending_c.answer(ConfirmationOutcome::Confirmed));
    assert_eq!(proposal_b.expected_revision, Revision(1));
    assert_eq!(proposal_c.expected_revision, Revision(1));

    assert_eq!(
        store.apply_conditional(&proposal_b),
        StoreWriteResult::Applied(Revision(2))
    );
    let stale_c = store.apply_conditional(&proposal_c);
    assert_eq!(
        stale_c,
        StoreWriteResult::Conflict(WriteConflict {
            expected: Revision(1),
            actual: Revision(2),
        })
    );
    let expected_b = Binding::bound(Revision(2), wallet(WALLET_B));
    assert_eq!(store.read_binding(&scope).unwrap(), expected_b);

    // An old confirmed proposal from before the newer value cannot overwrite B.
    assert_eq!(
        store.apply_conditional(&proposal_b),
        StoreWriteResult::Conflict(WriteConflict {
            expected: Revision(1),
            actual: Revision(2),
        })
    );
    assert_eq!(store.read_binding(&scope).unwrap(), expected_b);

    // A fresh proposal read against revision 2 can still move to C.
    let pending_c_fresh = expect_pending(start_bind(&store, &scope, WALLET_C));
    assert_eq!(pending_c_fresh.expected_revision, Revision(2));
    let fresh_proposal = expect_proposal(pending_c_fresh.answer(ConfirmationOutcome::Confirmed));
    assert_eq!(
        store.apply_conditional(&fresh_proposal),
        StoreWriteResult::Applied(Revision(3))
    );
    assert_eq!(
        store.read_binding(&scope).unwrap(),
        Binding::bound(Revision(3), wallet(WALLET_C))
    );
}

#[test]
fn unbind_then_rebind_uses_tombstone_and_freezes_query_target() {
    let temp = TempDir::new("unbind");
    let store = temp.store();
    let scope = mainnet_scope();
    let first = expect_proposal(start_bind(&store, &scope, WALLET_A));
    assert_eq!(
        store.apply_conditional(&first),
        StoreWriteResult::Applied(Revision(1))
    );

    let clear = expect_proposal(decide_from_store(&store, &scope, BindingIntent::Unbind));
    assert_eq!(clear.expected_revision, Revision(1));
    assert_eq!(clear.change, BindingChange::Clear);
    assert_eq!(
        store.apply_conditional(&clear),
        StoreWriteResult::Applied(Revision(2))
    );
    let cleared = store.read_binding(&scope).unwrap();
    assert_eq!(cleared, Binding::cleared(Revision(2)));
    assert!(cleared.wallet().is_none());
    assert!(binding_is_unbound(&cleared));

    // Tombstone keeps the revision but not the removed address.
    let tombstone = fs::read_to_string(store.binding_file_path(&scope)).unwrap();
    assert!(!tombstone.contains(WALLET_A));
    assert!(tombstone.contains("Cleared"));
    assert!(tombstone.contains("binding-config/v1"));

    // Stale writes from before the delete cannot recreate a binding.
    assert_eq!(
        store.apply_conditional(&set_proposal(&scope, Revision(1), &wallet(WALLET_B))),
        StoreWriteResult::Conflict(WriteConflict {
            expected: Revision(1),
            actual: Revision(2),
        })
    );
    assert_eq!(store.read_binding(&scope).unwrap(), cleared);
    // Unbinding an already cleared scope is current with no proposal.
    assert_eq!(
        decide_from_store(&store, &scope, BindingIntent::Unbind),
        BindingDecision::Current(cleared.clone())
    );

    // Unbound/cleared scopes produce no query target and no query request.
    let unbound_request = QueryTargetRequest {
        request_id: RequestId("req-unbound".to_string()),
        scope: scope.clone(),
        binding: cleared.clone(),
        page_version: PageVersion::new(PAGE_VERSION),
        read_started_at: Timestamp::from_millis(1_700_000_000_000),
    };
    match create_query_target(unbound_request) {
        ProcessResult::Refused(error) => {
            assert_eq!(error.code, SafeErrorCode::Unbound);
            assert_eq!(error.message, "bind a public address first");
        }
        other => panic!("unbound query target must be refused, got {other:?}"),
    }

    // Rebind after clear starts from the tombstone revision without treating
    // the cleared setting as an old address that needs confirmation.
    let rebind = decide_from_store(&store, &scope, BindingIntent::Bind(wallet(WALLET_B)));
    let proposal = expect_proposal(rebind);
    assert_eq!(proposal.expected_revision, Revision(2));
    assert_eq!(proposal.change, BindingChange::Set(wallet(WALLET_B)));
    assert_eq!(
        store.apply_conditional(&proposal),
        StoreWriteResult::Applied(Revision(3))
    );
    let bound_b = store.read_binding(&scope).unwrap();
    assert_eq!(bound_b, Binding::bound(Revision(3), wallet(WALLET_B)));

    // Freeze a target for B, then change the stored binding to C: the target
    // stays attributed to B at revision 3.
    let read_started_at = Timestamp::from_millis(1_700_000_000_000);
    let target = match create_query_target(QueryTargetRequest {
        request_id: RequestId("req-bound".to_string()),
        scope: scope.clone(),
        binding: bound_b.clone(),
        page_version: PageVersion::new(PAGE_VERSION),
        read_started_at,
    }) {
        ProcessResult::Completed(target) => target,
        other => panic!("bound query target failed: {other:?}"),
    };
    assert_eq!(target.wallet, wallet(WALLET_B));
    assert_eq!(target.binding_revision, Revision(3));
    assert_eq!(target.scope, scope);
    assert_eq!(target.read_started_at, read_started_at);
    assert_eq!(target.page_version, PageVersion::new(PAGE_VERSION));

    let pending_c = expect_pending(start_bind(&store, &scope, WALLET_C));
    let proposal_c = expect_proposal(pending_c.answer(ConfirmationOutcome::Confirmed));
    assert_eq!(
        store.apply_conditional(&proposal_c),
        StoreWriteResult::Applied(Revision(4))
    );
    assert_eq!(target.wallet, wallet(WALLET_B));
    assert_eq!(target.binding_revision, Revision(3));
    assert_eq!(
        store.read_binding(&scope).unwrap(),
        Binding::bound(Revision(4), wallet(WALLET_C))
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
    let error = store.read_binding(&scope).unwrap_err();
    assert_eq!(error.code, SafeErrorCode::SettingCorrupt);
    assert_eq!(
        decide_from_store(&store, &scope, BindingIntent::Bind(wallet(WALLET_B))),
        BindingDecision::SettingError(SafeError::new(
            SafeErrorCode::SettingCorrupt,
            "local binding setting is corrupt",
        ))
    );
    let refused =
        store.apply_conditional(&set_proposal(&scope, Revision::INITIAL, &wallet(WALLET_B)));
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
    let error = store.read_binding(&scope).unwrap_err();
    assert_eq!(error.code, SafeErrorCode::SettingInvalidVersion);
    assert_eq!(
        decide_from_store(&store, &scope, BindingIntent::View),
        BindingDecision::SettingError(error)
    );
    let refused = store.apply_conditional(&set_proposal(&scope, Revision(5), &wallet(WALLET_B)));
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
    let error = store.read_binding(&other_scope).unwrap_err();
    assert_eq!(error.code, SafeErrorCode::SettingCorrupt);
    let refused = store.apply_conditional(&set_proposal(
        &other_scope,
        Revision::INITIAL,
        &wallet(WALLET_B),
    ));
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
    let error = store.read_binding(&scope).unwrap_err();
    assert_eq!(error.code, SafeErrorCode::SettingUnreadable);
    assert_eq!(
        decide_from_store(&store, &scope, BindingIntent::Bind(wallet(WALLET_B))),
        BindingDecision::SettingError(SafeError::new(
            SafeErrorCode::SettingUnreadable,
            "local binding setting could not be read",
        ))
    );
    let refused =
        store.apply_conditional(&set_proposal(&scope, Revision::INITIAL, &wallet(WALLET_B)));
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
    let first = expect_proposal(start_bind(&store, &scope, WALLET_A));
    assert_eq!(
        store.apply_conditional(&first),
        StoreWriteResult::Applied(Revision(1))
    );
    let binding_a = store.read_binding(&scope).unwrap();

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
    assert_eq!(store.read_binding(&scope).unwrap(), binding_a);

    let pending_b = expect_pending(start_bind(&store, &scope, WALLET_B));
    let proposal_b = expect_proposal(pending_b.answer(ConfirmationOutcome::Confirmed));
    assert_eq!(
        store.apply_conditional(&proposal_b),
        StoreWriteResult::Applied(Revision(2))
    );
    let binding_b = Binding::bound(Revision(2), wallet(WALLET_B));
    assert_eq!(store.read_binding(&scope).unwrap(), binding_b);
    let bytes_b = fs::read(store.binding_file_path(&scope)).unwrap();

    // Failure before atomic replacement (read-only directory) leaves the old
    // setting untouched and reports NotSubmitted.
    let pending_c = expect_pending(start_bind(&store, &scope, WALLET_C));
    let proposal_c = expect_proposal(pending_c.answer(ConfirmationOutcome::Confirmed));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
        let failed = store.apply_conditional(&proposal_c);
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        match failed {
            StoreWriteResult::NotSubmitted(error) => {
                assert_eq!(error.code, SafeErrorCode::WriteNotSubmitted);
            }
            other => panic!("failed commit must be NotSubmitted, got {other:?}"),
        }
        assert_eq!(store.read_binding(&scope).unwrap(), binding_b);
        assert_eq!(fs::read(store.binding_file_path(&scope)).unwrap(), bytes_b);
    }

    // The same still-valid proposal can be applied once the failure is fixed.
    assert_eq!(
        store.apply_conditional(&proposal_c),
        StoreWriteResult::Applied(Revision(3))
    );
    assert_eq!(
        store.read_binding(&scope).unwrap(),
        Binding::bound(Revision(3), wallet(WALLET_C))
    );
}

#[test]
fn concurrent_conditional_writers_serialize_to_one_applied_and_one_conflict() {
    let temp = TempDir::new("concurrent");
    let store = temp.store();
    let scope = mainnet_scope();
    let first = expect_proposal(start_bind(&store, &scope, WALLET_A));
    assert_eq!(
        store.apply_conditional(&first),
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
            store.apply_conditional(&proposal)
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

    let final_binding = store.read_binding(&scope).unwrap();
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
