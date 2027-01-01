//! T09 preview record store acceptance tests: layout, permissions, locking,
//! CAS revisions, durable reopen, corruption/security rejection, expiry
//! reclaim and single-winner cross-process claim with injected Host time.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use uniclaviger_data::contracts::{
    BindingChange, ConditionalWriteProposal, ProcessResult, StoreWriteResult,
};
use uniclaviger_data::position::{PreviewRecord, PreviewState};
use uniclaviger_data::shapes::{
    Network, Revision, SafeErrorCode, Scope, Slot, Timestamp, WalletAddress,
};
use uniclaviger_data::write::{ConfirmationDigest, SignatureBytes};
use uniclaviger_store::{
    ClaimPositionPreviewOutcome, ClaimPositionPreviewTask, ClosePositionPreviewOutcome,
    ClosePositionPreviewTask, CreatePositionPreviewTask, LoadPositionPreviewOutcome,
    LoadPositionPreviewReason, LoadPositionPreviewTask, LocalStore, PreviewOutcome,
    PreviewSignatureStage, RecordPositionSignatureOutcome, RecordPositionSignatureTask,
    StoreWriteTask, claim_position_preview_flow, close_position_preview_flow,
    create_position_preview_flow, load_position_preview_flow, record_position_signature_flow,
};

const ISSUED: i64 = 1_000;
const EXPIRES: i64 = 301_000;
const NOW: i64 = 2_000;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "uniclaviger-preview-store-{label}-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn store(&self) -> LocalStore {
        LocalStore::new(&self.path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.path, fs::Permissions::from_mode(0o700));
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn digest(byte: u8) -> ConfirmationDigest {
    ConfirmationDigest::from_bytes([byte; 32])
}

fn record(digest: ConfirmationDigest, nonce: &str, revision: Revision) -> PreviewRecord {
    PreviewRecord::new(
        digest,
        br#"{"schemaVersion":"position-plan/v2","public":"plan"}"#.to_vec(),
        nonce,
        Timestamp::from_millis(ISSUED),
        Timestamp::from_millis(EXPIRES),
        revision,
        PreviewState::Available,
    )
    .unwrap()
}

fn now(millis: i64) -> Timestamp {
    Timestamp::from_millis(millis)
}

fn preview_root(root: &Path) -> PathBuf {
    root.join("position-previews")
}

fn preview_dir(root: &Path) -> PathBuf {
    preview_root(root).join("v2")
}

fn record_path(root: &Path, digest: ConfirmationDigest) -> PathBuf {
    preview_dir(root).join(format!("{}.json", digest.to_hex()))
}

fn lock_path(root: &Path) -> PathBuf {
    preview_dir(root).join(".lock")
}

fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().mode() & 0o777
}

fn assert_refused(result: ProcessResult<PreviewRecord>, code: SafeErrorCode) {
    match result {
        ProcessResult::Refused(error) => assert_eq!(error.code, code),
        other => panic!("expected refusal with {code:?}, got {other:?}"),
    }
}

fn assert_not_completed(result: ProcessResult<PreviewRecord>) {
    assert!(
        !matches!(result, ProcessResult::Completed(_)),
        "operation must not be accepted: {result:?}"
    );
}

fn create(
    store: &LocalStore,
    record: &PreviewRecord,
    expected_revision: Revision,
    now: Timestamp,
) -> ProcessResult<PreviewRecord> {
    CreatePositionPreviewTask::new(store)
        .create(record, expected_revision, now)
        .process_result()
}

fn preview_load(
    store: &LocalStore,
    digest: ConfirmationDigest,
    now: Timestamp,
) -> ProcessResult<PreviewRecord> {
    LoadPositionPreviewTask::new(store)
        .load(digest, now)
        .process_result()
}

fn preview_claim(
    store: &LocalStore,
    digest: ConfirmationDigest,
    expected_revision: Revision,
    now: Timestamp,
) -> ClaimPositionPreviewOutcome {
    ClaimPositionPreviewTask::new(store).claim(digest, expected_revision, now)
}

fn preview_record_signature(
    store: &LocalStore,
    digest: ConfirmationDigest,
    expected_revision: Revision,
    signature: SignatureBytes,
    stage: PreviewSignatureStage,
    now: Timestamp,
) -> ProcessResult<PreviewRecord> {
    RecordPositionSignatureTask::new(store)
        .record(digest, expected_revision, signature, stage, now)
        .process_result()
}

#[test]
fn preview_create_load_reopen_layout_permissions_and_binding_isolation() {
    let temp = TempDir::new("layout");
    let store = temp.store();
    let d = digest(0x11);
    let available = record(d, "nonce-layout", Revision::INITIAL);

    // Counterexamples first: missing load, expired create, backwards clock and
    // wrong initial revision are all refused before any file exists.
    let missing = LoadPositionPreviewTask::new(&store).load(d, now(NOW));
    assert_eq!(
        missing.terminal_state(),
        load_position_preview_flow::State::Missing
    );
    assert!(matches!(missing, LoadPositionPreviewOutcome::Missing(_)));
    assert!(matches!(
        missing.process_result(),
        ProcessResult::Unavailable(_)
    ));
    assert_refused(
        create(&store, &available, Revision::INITIAL, now(EXPIRES)),
        SafeErrorCode::ContractViolation,
    );
    assert_refused(
        create(&store, &available, Revision::INITIAL, now(ISSUED - 1)),
        SafeErrorCode::ContractViolation,
    );
    assert_refused(
        create(&store, &available, Revision(1), now(NOW)),
        SafeErrorCode::WriteConflict,
    );
    assert!(!record_path(&temp.path, d).exists());

    // Existing binding bytes must stay unchanged across all preview operations.
    let scope = Scope::new("config-preview", Network::MainnetBeta);
    let wallet = WalletAddress::parse("4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a").unwrap();
    let write = StoreWriteTask::new(&store).run(&ConditionalWriteProposal {
        scope: scope.clone(),
        expected_revision: Revision::INITIAL,
        change: BindingChange::Set(wallet),
    });
    assert_eq!(write.result, StoreWriteResult::Applied(Revision(1)));
    let binding_path = temp
        .path
        .join(scope.config_id.0.as_str())
        .join(format!("{}.json", scope.network.as_str()));
    let binding_before = fs::read(&binding_path).unwrap();

    // Positive create: completed at revision 0 and written in its own
    // namespace with private directories and owner-only files.
    let created = create(&store, &available, Revision::INITIAL, now(NOW));
    assert_eq!(created, ProcessResult::Completed(available.clone()));
    let file = record_path(&temp.path, d);
    assert!(file.exists());
    assert_eq!(mode(&preview_root(&temp.path)), 0o700);
    assert_eq!(mode(&preview_dir(&temp.path)), 0o700);
    assert_eq!(mode(&file), 0o600);
    assert_eq!(mode(&lock_path(&temp.path)), 0o600);

    // Stored JSON contains only the public preview record fields.
    let stored: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let mut keys: Vec<String> = stored.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(
        keys,
        vec![
            "canonicalPayload",
            "digest",
            "expiresAt",
            "issuedAt",
            "nonce",
            "revision",
            "schemaVersion",
            "state",
        ]
    );
    assert_eq!(stored["schemaVersion"], "position-preview/v2");

    // Duplicate create is refused and keeps the original bytes exactly.
    let before_duplicate = fs::read(&file).unwrap();
    let duplicate = PreviewRecord::new(
        d,
        b"different payload".to_vec(),
        "nonce-layout",
        now(ISSUED),
        now(EXPIRES),
        Revision::INITIAL,
        PreviewState::Available,
    )
    .unwrap();
    assert_refused(
        create(&store, &duplicate, Revision::INITIAL, now(NOW)),
        SafeErrorCode::WriteConflict,
    );
    assert_eq!(fs::read(&file).unwrap(), before_duplicate);

    // Fresh store over the same root reads the record back.
    let reopened = LocalStore::new(&temp.path);
    let loaded = LoadPositionPreviewTask::new(&reopened).load(d, now(NOW));
    assert_eq!(
        loaded.terminal_state(),
        load_position_preview_flow::State::Loaded
    );
    assert_eq!(loaded.process_result(), ProcessResult::Completed(available));
    assert_eq!(fs::read(&binding_path).unwrap(), binding_before);
}

#[test]
fn preview_symlink_corrupt_size_version_permissions_and_owner_checks_reject() {
    // Symlinked namespace directory is rejected before any write or read.
    let symlink_dir = TempDir::new("symlink-dir");
    let real = symlink_dir.path.join("real");
    fs::create_dir_all(&real).unwrap();
    symlink(&real, preview_root(&symlink_dir.path)).unwrap();
    let store = LocalStore::new(&symlink_dir.path);
    let d = digest(0x21);
    let available = record(d, "nonce-symlink-dir", Revision::INITIAL);
    assert_refused(
        create(&store, &available, Revision::INITIAL, now(NOW)),
        SafeErrorCode::SettingCorrupt,
    );
    assert_refused(
        preview_load(&store, d, now(NOW)),
        SafeErrorCode::SettingCorrupt,
    );

    let temp = TempDir::new("integrity");
    let store = temp.store();
    let d = digest(0xab);
    let available = record(d, "nonce-integrity", Revision::INITIAL);
    assert_eq!(
        create(&store, &available, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(available.clone())
    );
    let file = record_path(&temp.path, d);
    let original = fs::read(&file).unwrap();

    // Symlinked record file is rejected and its target stays untouched.
    let backup = temp.path.join("backup.json");
    fs::rename(&file, &backup).unwrap();
    symlink(&backup, &file).unwrap();
    assert_refused(
        preview_load(&store, d, now(NOW)),
        SafeErrorCode::SettingCorrupt,
    );
    assert_eq!(fs::read(&backup).unwrap(), original);
    fs::remove_file(&file).unwrap();
    fs::rename(&backup, &file).unwrap();

    // Symlinked lock file is rejected.
    let lock_backup = temp.path.join("lock-backup");
    fs::rename(lock_path(&temp.path), &lock_backup).unwrap();
    symlink(&lock_backup, lock_path(&temp.path)).unwrap();
    assert_refused(
        preview_load(&store, d, now(NOW)),
        SafeErrorCode::SettingCorrupt,
    );
    fs::remove_file(lock_path(&temp.path)).unwrap();
    fs::rename(&lock_backup, lock_path(&temp.path)).unwrap();

    // Wrong file mode is rejected and remains unaccepted after restore.
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    assert_refused(
        preview_load(&store, d, now(NOW)),
        SafeErrorCode::SettingCorrupt,
    );
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(
        preview_load(&store, d, now(NOW)),
        ProcessResult::Completed(available.clone())
    );

    // Wrong directory mode is rejected.
    fs::set_permissions(preview_dir(&temp.path), fs::Permissions::from_mode(0o755)).unwrap();
    assert_refused(
        preview_load(&store, d, now(NOW)),
        SafeErrorCode::SettingCorrupt,
    );
    fs::set_permissions(preview_dir(&temp.path), fs::Permissions::from_mode(0o700)).unwrap();

    // Corrupt bytes are rejected with the typed corrupt reason.
    fs::write(&file, b"{not json").unwrap();
    let corrupt = LoadPositionPreviewTask::new(&store).load(d, now(NOW));
    assert!(matches!(
        corrupt,
        LoadPositionPreviewOutcome::IllegalTransition {
            reason: LoadPositionPreviewReason::Corrupt,
            ..
        }
    ));
    assert_refused(corrupt.process_result(), SafeErrorCode::SettingCorrupt);

    // Unknown record version is rejected with the version code.
    let wrong_version = String::from_utf8(original.clone())
        .unwrap()
        .replace("position-preview/v2", "position-preview/v1");
    fs::write(&file, wrong_version.as_bytes()).unwrap();
    let bad_version = LoadPositionPreviewTask::new(&store).load(d, now(NOW));
    assert_eq!(
        bad_version.terminal_state(),
        load_position_preview_flow::State::BadVersion
    );
    assert_refused(
        bad_version.process_result(),
        SafeErrorCode::SettingInvalidVersion,
    );

    // Non-normalized uppercase digest text is rejected.
    let uppercase_digest = String::from_utf8(original.clone())
        .unwrap()
        .replace(&d.to_hex(), &d.to_hex().to_uppercase());
    assert_ne!(uppercase_digest.as_bytes(), original.as_slice());
    fs::write(&file, uppercase_digest.as_bytes()).unwrap();
    assert_refused(
        preview_load(&store, d, now(NOW)),
        SafeErrorCode::SettingCorrupt,
    );

    // A valid record stored under another digest path is corrupt.
    fs::write(&file, &original).unwrap();
    let other = digest(0x23);
    let other_record = record(other, "nonce-other", Revision::INITIAL);
    assert_eq!(
        create(&store, &other_record, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(other_record)
    );
    fs::write(record_path(&temp.path, other), &original).unwrap();
    assert_refused(
        preview_load(&store, other, now(NOW)),
        SafeErrorCode::SettingCorrupt,
    );

    // Abnormal file size is rejected before decode.
    fs::write(&file, vec![b'x'; 512 * 1024 + 1]).unwrap();
    assert_refused(
        preview_load(&store, d, now(NOW)),
        SafeErrorCode::SettingCorrupt,
    );

    // A directory at the record path is not a regular file.
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert_refused(
        preview_load(&store, d, now(NOW)),
        SafeErrorCode::SettingCorrupt,
    );
}

#[test]
fn preview_claim_cas_conflict_expiry_and_claimed_restart_never_reclaim() {
    let temp = TempDir::new("claim");
    let store = temp.store();
    let claim = ClaimPositionPreviewTask::new(&store);
    let d = digest(0x31);
    let available = record(d, "nonce-claim", Revision::INITIAL);
    assert_eq!(
        create(&store, &available, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(available)
    );
    let file = record_path(&temp.path, d);
    let original = fs::read(&file).unwrap();

    // Stale expected revision, backwards clock and expiry boundary are refused.
    let stale = claim.claim(d, Revision(1), now(NOW));
    assert_eq!(
        stale.terminal_state(),
        claim_position_preview_flow::State::RevisionConflict
    );
    assert_refused(stale.process_result(), SafeErrorCode::WriteConflict);
    let backwards = claim.claim(d, Revision::INITIAL, now(ISSUED - 1));
    assert_eq!(
        backwards.terminal_state(),
        claim_position_preview_flow::State::ExpiredAtClaim
    );
    assert_refused(backwards.process_result(), SafeErrorCode::ContractViolation);
    let expired = claim.claim(d, Revision::INITIAL, now(EXPIRES));
    assert_eq!(
        expired.terminal_state(),
        claim_position_preview_flow::State::ExpiredAtClaim
    );
    assert_refused(expired.process_result(), SafeErrorCode::ContractViolation);
    assert_eq!(fs::read(&file).unwrap(), original);

    // One CAS claim succeeds and advances revision 0 -> 1.
    let claimed = claim.claim(d, Revision::INITIAL, now(NOW));
    assert_eq!(
        claimed.terminal_state(),
        claim_position_preview_flow::State::Claimed
    );
    let claimed_record = match claimed.process_result() {
        ProcessResult::Completed(record) => record,
        other => panic!("expected claimed record, got {other:?}"),
    };
    assert_eq!(claimed_record.revision(), Revision(1));
    assert!(matches!(
        claimed_record.state(),
        PreviewState::Claimed { claimed_at } if *claimed_at == now(NOW)
    ));

    // Reopening never frees the claim: both a fresh claim and a stale CAS fail.
    let reopened = LocalStore::new(&temp.path);
    let reopened_claim = ClaimPositionPreviewTask::new(&reopened);
    assert_eq!(
        preview_load(&reopened, d, now(NOW + 100)),
        ProcessResult::Completed(claimed_record.clone())
    );
    let after_claim = fs::read(&file).unwrap();
    let repeated = reopened_claim.claim(d, Revision(1), now(NOW + 100));
    assert_eq!(
        repeated.terminal_state(),
        claim_position_preview_flow::State::IllegalTransition
    );
    assert_not_completed(repeated.process_result());
    let stale = reopened_claim.claim(d, Revision::INITIAL, now(NOW + 100));
    assert_eq!(
        stale.terminal_state(),
        claim_position_preview_flow::State::RevisionConflict
    );
    assert_refused(stale.process_result(), SafeErrorCode::WriteConflict);
    assert_eq!(fs::read(&file).unwrap(), after_claim);
}

#[test]
fn preview_signature_and_outcome_transitions_are_validated_and_preserve_signature() {
    let temp = TempDir::new("states");
    let store = temp.store();
    let task = ClosePositionPreviewTask::new(&store);
    let d = digest(0x41);
    let available = record(d, "nonce-states", Revision::INITIAL);
    assert_eq!(
        create(&store, &available, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(available)
    );
    let sig = SignatureBytes::from_bytes([0x5a; 64]);
    let other_sig = SignatureBytes::from_bytes([0x5b; 64]);

    // Cannot record a signature or outcome before claiming.
    let before_claim = RecordPositionSignatureTask::new(&store).record(
        d,
        Revision::INITIAL,
        sig,
        PreviewSignatureStage::SignedVerified,
        now(NOW),
    );
    assert_eq!(
        before_claim.terminal_state(),
        record_position_signature_flow::State::IllegalTransition
    );
    assert!(matches!(
        before_claim,
        RecordPositionSignatureOutcome::IllegalTransition(_)
    ));
    assert_not_completed(before_claim.process_result());
    let before_claim_close = task.close(d, Revision::INITIAL, PreviewOutcome::Unknown, now(NOW));
    assert_eq!(
        before_claim_close.terminal_state(),
        close_position_preview_flow::State::IllegalTransition
    );
    assert!(matches!(
        before_claim_close,
        ClosePositionPreviewOutcome::IllegalTransition(_)
    ));
    assert_not_completed(before_claim_close.process_result());

    let claimed = match preview_claim(&store, d, Revision::INITIAL, now(NOW)).process_result() {
        ProcessResult::Completed(record) => record,
        other => panic!("claim failed: {other:?}"),
    };
    let claimed_bytes = fs::read(record_path(&temp.path, d)).unwrap();
    assert_eq!(claimed.revision(), Revision(1));

    // Wrong order, wrong revision, wrong signature and backwards clock fail.
    assert_not_completed(preview_record_signature(
        &store,
        d,
        Revision(1),
        sig,
        PreviewSignatureStage::Frozen,
        now(NOW + 100),
    ));
    assert_not_completed(preview_record_signature(
        &store,
        d,
        Revision(1),
        sig,
        PreviewSignatureStage::Submitted,
        now(NOW + 100),
    ));
    let confirmed_before_submit = task.close(
        d,
        Revision(1),
        PreviewOutcome::Confirmed { slot: Slot(9) },
        now(NOW + 100),
    );
    assert_eq!(
        confirmed_before_submit.terminal_state(),
        close_position_preview_flow::State::IllegalTransition
    );
    assert!(matches!(
        confirmed_before_submit,
        ClosePositionPreviewOutcome::IllegalTransition(_)
    ));
    assert_not_completed(confirmed_before_submit.process_result());
    let backwards = RecordPositionSignatureTask::new(&store).record(
        d,
        Revision(1),
        sig,
        PreviewSignatureStage::SignedVerified,
        now(NOW - 1),
    );
    assert_eq!(
        backwards.terminal_state(),
        record_position_signature_flow::State::IllegalTransition
    );
    assert!(matches!(
        backwards,
        RecordPositionSignatureOutcome::IllegalTransition(_)
    ));
    assert_refused(backwards.process_result(), SafeErrorCode::ContractViolation);
    let conflict = RecordPositionSignatureTask::new(&store).record(
        d,
        Revision::INITIAL,
        sig,
        PreviewSignatureStage::SignedVerified,
        now(NOW + 100),
    );
    assert_eq!(
        conflict.terminal_state(),
        record_position_signature_flow::State::RevisionConflict
    );
    assert!(matches!(
        conflict,
        RecordPositionSignatureOutcome::RevisionConflict(_)
    ));
    assert_refused(conflict.process_result(), SafeErrorCode::WriteConflict);
    assert_eq!(fs::read(record_path(&temp.path, d)).unwrap(), claimed_bytes);

    // SignedVerified -> Frozen -> Submitted -> Confirmed, exact signature
    // equality and revision increments at every step.
    let signed_outcome = RecordPositionSignatureTask::new(&store).record(
        d,
        Revision(1),
        sig,
        PreviewSignatureStage::SignedVerified,
        now(NOW + 100),
    );
    assert_eq!(
        signed_outcome.terminal_state(),
        record_position_signature_flow::State::Recorded
    );
    let signed = match signed_outcome {
        RecordPositionSignatureOutcome::Recorded(record) => record,
        other => panic!("signature record failed: {other:?}"),
    };
    assert_eq!(signed.revision(), Revision(2));
    assert!(matches!(
        signed.state(),
        PreviewState::SignedVerified { signature, signed_at }
            if *signature == sig && *signed_at == now(NOW + 100)
    ));
    assert_not_completed(preview_record_signature(
        &store,
        d,
        Revision(2),
        sig,
        PreviewSignatureStage::SignedVerified,
        now(NOW + 150),
    ));
    assert_not_completed(preview_record_signature(
        &store,
        d,
        Revision(2),
        sig,
        PreviewSignatureStage::Submitted,
        now(NOW + 150),
    ));
    let mismatched_signature = RecordPositionSignatureTask::new(&store).record(
        d,
        Revision(2),
        other_sig,
        PreviewSignatureStage::Frozen,
        now(NOW + 150),
    );
    assert_eq!(
        mismatched_signature.terminal_state(),
        record_position_signature_flow::State::IllegalTransition
    );
    assert!(matches!(
        mismatched_signature,
        RecordPositionSignatureOutcome::IllegalTransition(_)
    ));
    assert_not_completed(mismatched_signature.process_result());
    let frozen_outcome = RecordPositionSignatureTask::new(&store).record(
        d,
        Revision(2),
        sig,
        PreviewSignatureStage::Frozen,
        now(NOW + 200),
    );
    assert_eq!(
        frozen_outcome.terminal_state(),
        record_position_signature_flow::State::Recorded
    );
    let frozen = match frozen_outcome {
        RecordPositionSignatureOutcome::Recorded(record) => record,
        other => panic!("frozen failed: {other:?}"),
    };
    assert_eq!(frozen.revision(), Revision(3));
    let submitted_outcome = RecordPositionSignatureTask::new(&store).record(
        d,
        Revision(3),
        sig,
        PreviewSignatureStage::Submitted,
        now(NOW + 300),
    );
    assert_eq!(
        submitted_outcome.terminal_state(),
        record_position_signature_flow::State::Recorded
    );
    let submitted = match submitted_outcome {
        RecordPositionSignatureOutcome::Recorded(record) => record,
        other => panic!("submitted failed: {other:?}"),
    };
    assert_eq!(submitted.revision(), Revision(4));
    let confirmed_outcome = task.close(
        d,
        Revision(4),
        PreviewOutcome::Confirmed { slot: Slot(42) },
        now(NOW + 400),
    );
    assert_eq!(
        confirmed_outcome.terminal_state(),
        close_position_preview_flow::State::Closed
    );
    let confirmed = match confirmed_outcome.process_result() {
        ProcessResult::Completed(record) => record,
        other => panic!("confirmed failed: {other:?}"),
    };
    assert_eq!(confirmed.revision(), Revision(5));
    assert!(matches!(
        confirmed.state(),
        PreviewState::Confirmed { signature, slot, confirmed_at }
            if *signature == sig && *slot == Slot(42) && *confirmed_at == now(NOW + 400)
    ));

    // Terminal states reject every further mutation.
    let terminal_bytes = fs::read(record_path(&temp.path, d)).unwrap();
    let terminal_close = task.close(d, Revision(5), PreviewOutcome::Unknown, now(NOW + 500));
    assert_eq!(
        terminal_close.terminal_state(),
        close_position_preview_flow::State::IllegalTransition
    );
    assert!(matches!(
        terminal_close,
        ClosePositionPreviewOutcome::IllegalTransition(_)
    ));
    assert_not_completed(terminal_close.process_result());
    let conflict_close = task.close(
        d,
        Revision::INITIAL,
        PreviewOutcome::Unknown,
        now(NOW + 500),
    );
    assert_eq!(
        conflict_close.terminal_state(),
        close_position_preview_flow::State::RevisionConflict
    );
    assert_refused(
        conflict_close.process_result(),
        SafeErrorCode::WriteConflict,
    );
    let terminal_record = RecordPositionSignatureTask::new(&store).record(
        d,
        Revision(5),
        sig,
        PreviewSignatureStage::Submitted,
        now(NOW + 500),
    );
    assert_eq!(
        terminal_record.terminal_state(),
        record_position_signature_flow::State::IllegalTransition
    );
    assert!(matches!(
        terminal_record,
        RecordPositionSignatureOutcome::IllegalTransition(_)
    ));
    assert_not_completed(terminal_record.process_result());
    assert_eq!(
        fs::read(record_path(&temp.path, d)).unwrap(),
        terminal_bytes
    );

    // Failed before signing keeps no signature; Unknown after Frozen keeps it.
    let failed_digest = digest(0x42);
    let failed_record = record(failed_digest, "nonce-failed", Revision::INITIAL);
    assert_eq!(
        create(&store, &failed_record, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(failed_record)
    );
    assert!(matches!(
        preview_claim(&store, failed_digest, Revision::INITIAL, now(NOW)).process_result(),
        ProcessResult::Completed(_)
    ));
    let failed = match task
        .close(
            failed_digest,
            Revision(1),
            PreviewOutcome::Failed,
            now(NOW + 100),
        )
        .process_result()
    {
        ProcessResult::Completed(record) => record,
        other => panic!("failed outcome failed: {other:?}"),
    };
    assert!(matches!(
        failed.state(),
        PreviewState::Failed { signature: None, failed_at }
            if *failed_at == now(NOW + 100)
    ));

    let unknown_digest = digest(0x43);
    let unknown_record = record(unknown_digest, "nonce-unknown", Revision::INITIAL);
    assert_eq!(
        create(&store, &unknown_record, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(unknown_record)
    );
    assert!(matches!(
        preview_claim(&store, unknown_digest, Revision::INITIAL, now(NOW)).process_result(),
        ProcessResult::Completed(_)
    ));
    assert!(matches!(
        preview_record_signature(
            &store,
            unknown_digest,
            Revision(1),
            sig,
            PreviewSignatureStage::SignedVerified,
            now(NOW + 100),
        ),
        ProcessResult::Completed(_)
    ));
    assert!(matches!(
        preview_record_signature(
            &store,
            unknown_digest,
            Revision(2),
            sig,
            PreviewSignatureStage::Frozen,
            now(NOW + 200),
        ),
        ProcessResult::Completed(_)
    ));
    let unknown = match task
        .close(
            unknown_digest,
            Revision(3),
            PreviewOutcome::Unknown,
            now(NOW + 300),
        )
        .process_result()
    {
        ProcessResult::Completed(record) => record,
        other => panic!("unknown outcome failed: {other:?}"),
    };
    assert!(matches!(
        unknown.state(),
        PreviewState::Unknown { signature: Some(stored), observed_at }
            if *stored == sig && *observed_at == now(NOW + 300)
    ));
    // Still queryable after the original 300 second lifetime.
    assert_eq!(
        preview_load(&store, unknown_digest, now(EXPIRES + 10)),
        ProcessResult::Completed(unknown)
    );
}

#[test]
fn preview_expiry_is_reclaimed_except_unknown_signature_is_retained() {
    let temp = TempDir::new("expiry");
    let store = temp.store();
    let task = ClosePositionPreviewTask::new(&store);

    // Expired available preview: refused at exactly 300 seconds and reclaimed.
    let expired_digest = digest(0x51);
    let expired = record(expired_digest, "nonce-expired", Revision::INITIAL);
    assert_eq!(
        create(&store, &expired, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(expired)
    );
    assert!(matches!(
        preview_load(&store, expired_digest, now(EXPIRES - 1)),
        ProcessResult::Completed(_)
    ));
    // Backwards clock is refused with the typed backwards reason and does not delete the record.
    let backwards = LoadPositionPreviewTask::new(&store).load(expired_digest, now(ISSUED - 1));
    assert!(matches!(
        backwards,
        LoadPositionPreviewOutcome::IllegalTransition {
            reason: LoadPositionPreviewReason::BackwardsClock,
            ..
        }
    ));
    assert_refused(backwards.process_result(), SafeErrorCode::ContractViolation);
    assert!(record_path(&temp.path, expired_digest).exists());
    let expired = LoadPositionPreviewTask::new(&store).load(expired_digest, now(EXPIRES));
    assert!(matches!(
        expired,
        LoadPositionPreviewOutcome::IllegalTransition {
            reason: LoadPositionPreviewReason::Expired,
            ..
        }
    ));
    assert_refused(expired.process_result(), SafeErrorCode::ContractViolation);
    assert!(!record_path(&temp.path, expired_digest).exists());

    // Expired claimed preview is also refused and reclaimed.
    let claimed_digest = digest(0x52);
    let claimed_record = record(claimed_digest, "nonce-expired-claim", Revision::INITIAL);
    assert_eq!(
        create(&store, &claimed_record, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(claimed_record)
    );
    assert!(matches!(
        preview_claim(&store, claimed_digest, Revision::INITIAL, now(NOW)).process_result(),
        ProcessResult::Completed(_)
    ));
    assert_refused(
        preview_load(&store, claimed_digest, now(EXPIRES)),
        SafeErrorCode::ContractViolation,
    );
    assert!(!record_path(&temp.path, claimed_digest).exists());

    // Unknown outcome retains its signature and file after expiry.
    let unknown_digest = digest(0x53);
    let unknown_record = record(unknown_digest, "nonce-expired-unknown", Revision::INITIAL);
    assert_eq!(
        create(&store, &unknown_record, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(unknown_record)
    );
    let sig = SignatureBytes::from_bytes([0x77; 64]);
    assert!(matches!(
        preview_claim(&store, unknown_digest, Revision::INITIAL, now(NOW)).process_result(),
        ProcessResult::Completed(_)
    ));
    assert!(matches!(
        preview_record_signature(
            &store,
            unknown_digest,
            Revision(1),
            sig,
            PreviewSignatureStage::SignedVerified,
            now(NOW + 100),
        ),
        ProcessResult::Completed(_)
    ));
    assert!(matches!(
        preview_record_signature(
            &store,
            unknown_digest,
            Revision(2),
            sig,
            PreviewSignatureStage::Frozen,
            now(NOW + 200),
        ),
        ProcessResult::Completed(_)
    ));
    let retained_outcome = task.close(
        unknown_digest,
        Revision(3),
        PreviewOutcome::Unknown,
        now(NOW + 300),
    );
    assert_eq!(
        retained_outcome.terminal_state(),
        close_position_preview_flow::State::Closed
    );
    assert!(matches!(
        retained_outcome.process_result(),
        ProcessResult::Completed(_)
    ));
    let retained = match preview_load(&store, unknown_digest, now(EXPIRES + 60_000)) {
        ProcessResult::Completed(record) => record,
        other => panic!("unknown record must stay queryable: {other:?}"),
    };
    assert!(matches!(
        retained.state(),
        PreviewState::Unknown { signature: Some(stored), .. } if *stored == sig
    ));
    assert!(record_path(&temp.path, unknown_digest).exists());
}

#[test]
fn preview_run_matches_tuple_contract_and_rejects_tampered_immutable_fields() {
    let temp = TempDir::new("run");
    let store = temp.store();
    let creator = CreatePositionPreviewTask::new(&store);
    let d = digest(0x61);
    let available = record(d, "nonce-run", Revision::INITIAL);

    let created = creator.create(&available, Revision::INITIAL, now(NOW));
    assert_eq!(
        created.terminal_state(),
        create_position_preview_flow::State::Created
    );
    assert_eq!(
        created.process_result(),
        ProcessResult::Completed(available.clone())
    );
    let claimed = match preview_claim(&store, d, Revision::INITIAL, now(NOW + 100)).process_result()
    {
        ProcessResult::Completed(record) => record,
        other => panic!("claim failed: {other:?}"),
    };
    assert_eq!(claimed.revision(), Revision(1));
    assert!(matches!(
        claimed.state(),
        PreviewState::Claimed { claimed_at } if *claimed_at == now(NOW + 100)
    ));

    // Tampered immutable payload, revision or clock is refused and old bytes stay.
    let before = fs::read(record_path(&temp.path, d)).unwrap();
    let tampered = PreviewRecord::new(
        d,
        b"tampered payload".to_vec(),
        "nonce-run",
        now(ISSUED),
        now(EXPIRES),
        Revision(2),
        PreviewState::Available,
    )
    .unwrap();
    let exists = creator.create(&tampered, Revision(1), now(NOW + 200));
    assert_eq!(
        exists.terminal_state(),
        create_position_preview_flow::State::Exists
    );
    assert_not_completed(exists.process_result());
    let wrong_revision = PreviewRecord::new(
        d,
        available.canonical_payload().to_vec(),
        available.nonce().to_string(),
        available.issued_at(),
        available.expires_at(),
        Revision(5),
        PreviewState::Available,
    )
    .unwrap();
    let conflict = creator.create(&wrong_revision, Revision(5), now(NOW + 200));
    assert_eq!(
        conflict.terminal_state(),
        create_position_preview_flow::State::RevisionConflict
    );
    assert_not_completed(conflict.process_result());
    let fresh = record(digest(0x62), "nonce-run-backwards", Revision::INITIAL);
    let backwards = creator.create(&fresh, Revision::INITIAL, now(ISSUED - 1));
    assert_eq!(
        backwards.terminal_state(),
        create_position_preview_flow::State::IllegalTransition
    );
    assert_not_completed(backwards.process_result());
    assert_eq!(fs::read(record_path(&temp.path, d)).unwrap(), before);
}

#[test]
fn preview_blocked_namespace_and_unwritable_dir_never_overwrite_existing_record() {
    // Root replaced by a regular file: setup fails without reporting success.
    let blocked = TempDir::new("blocked");
    let blocked_root = blocked.path.join("not-a-directory");
    fs::write(&blocked_root, b"file").unwrap();
    let blocked_store = LocalStore::new(&blocked_root);
    let d = digest(0x71);
    let available = record(d, "nonce-blocked", Revision::INITIAL);
    assert_not_completed(create(
        &blocked_store,
        &available,
        Revision::INITIAL,
        now(NOW),
    ));

    // An insecure directory is refused and leaves the existing record intact.
    let temp = TempDir::new("blocked-write");
    let store = temp.store();
    let d = digest(0x72);
    let available = record(d, "nonce-blocked-write", Revision::INITIAL);
    assert_eq!(
        create(&store, &available, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(available)
    );
    let file = record_path(&temp.path, d);
    let before = fs::read(&file).unwrap();
    fs::set_permissions(preview_dir(&temp.path), fs::Permissions::from_mode(0o500)).unwrap();
    assert_not_completed(
        preview_claim(&store, d, Revision::INITIAL, now(NOW + 100)).process_result(),
    );
    fs::set_permissions(preview_dir(&temp.path), fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(fs::read(&file).unwrap(), before);

    // Restored private directory allows the claim to proceed normally.
    assert!(matches!(
        preview_claim(&store, d, Revision::INITIAL, now(NOW + 100)).process_result(),
        ProcessResult::Completed(record)
            if record.revision() == Revision(1)
    ));
}

#[test]
fn preview_temp_collision_failure_never_reports_success_or_overwrites() {
    let temp = TempDir::new("temp-collision");
    let store = temp.store();
    let d = digest(0x76);
    let available = record(d, "nonce-temp-collision", Revision::INITIAL);
    assert_eq!(
        create(&store, &available, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(available)
    );
    let file = record_path(&temp.path, d);
    let before = fs::read(&file).unwrap();

    // Occupy every plausible next same-directory temporary name so the temp
    // write fails after locking and before replacing the existing record.
    let pid = std::process::id();
    let mut occupied = Vec::new();
    for counter in 0..512u64 {
        let path = preview_dir(&temp.path).join(format!(".{}.tmp-{pid}-{counter}", d.to_hex()));
        let mut options = fs::OpenOptions::new();
        options.create_new(true).write(true);
        let write = options.open(&path).and_then(|file| {
            use std::io::Write;
            let mut file = file;
            file.write_all(b"occupied")
        });
        if write.is_ok() {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
            occupied.push(path);
        }
    }
    assert!(!occupied.is_empty());
    let failed = preview_claim(&store, d, Revision::INITIAL, now(NOW + 100));
    assert_eq!(
        failed.terminal_state(),
        claim_position_preview_flow::State::IllegalTransition
    );
    match failed.process_result() {
        ProcessResult::Failed(error) => {
            assert_eq!(error.code, SafeErrorCode::WriteNotSubmitted)
        }
        other => panic!("expected persistence failure, got {other:?}"),
    }
    assert_eq!(fs::read(&file).unwrap(), before);
    for path in occupied {
        let _ = fs::remove_file(path);
    }

    // Once temporary creation can proceed again, the same CAS succeeds.
    assert!(matches!(
        preview_claim(&store, d, Revision::INITIAL, now(NOW + 100)).process_result(),
        ProcessResult::Completed(record)
            if record.revision() == Revision(1)
    ));
}

#[test]
fn cross_process_claim_child() {
    let Ok(root) = std::env::var("UNICLAVIGER_PREVIEW_RACE_CHILD_ROOT") else {
        return;
    };
    let digest_text = std::env::var("UNICLAVIGER_PREVIEW_RACE_CHILD_DIGEST").unwrap();
    let ready = std::env::var("UNICLAVIGER_PREVIEW_RACE_CHILD_READY").unwrap();
    let go = std::env::var("UNICLAVIGER_PREVIEW_RACE_CHILD_GO").unwrap();
    let digest = ConfirmationDigest::parse_hex(&digest_text).unwrap();
    let store = LocalStore::new(root);
    fs::write(&ready, b"ready").unwrap();
    let mut started = false;
    for _ in 0..2_000 {
        if Path::new(&go).exists() {
            started = true;
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(started, "race start barrier was not released");
    match preview_claim(&store, digest, Revision::INITIAL, now(NOW)) {
        ClaimPositionPreviewOutcome::Claimed(record) => {
            assert_eq!(record.revision(), Revision(1));
        }
        other => panic!("claim did not win: {other:?}"),
    }
}

#[test]
fn preview_two_processes_racing_to_claim_have_exactly_one_winner() {
    let temp = TempDir::new("race");
    let store = temp.store();
    let d = digest(0x81);
    let available = record(d, "nonce-race", Revision::INITIAL);
    assert_eq!(
        create(&store, &available, Revision::INITIAL, now(NOW)),
        ProcessResult::Completed(available)
    );
    let exe = std::env::current_exe().unwrap();
    let ready_one = temp.path.join("ready-one");
    let ready_two = temp.path.join("ready-two");
    let go = temp.path.join("go");
    let spawn = |ready: &Path| {
        Command::new(&exe)
            .arg("--exact")
            .arg("cross_process_claim_child")
            .arg("--nocapture")
            .env("UNICLAVIGER_PREVIEW_RACE_CHILD_ROOT", &temp.path)
            .env("UNICLAVIGER_PREVIEW_RACE_CHILD_DIGEST", d.to_hex())
            .env("UNICLAVIGER_PREVIEW_RACE_CHILD_READY", ready)
            .env("UNICLAVIGER_PREVIEW_RACE_CHILD_GO", &go)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    };
    let mut first = spawn(&ready_one);
    let mut second = spawn(&ready_two);
    let mut both_ready = false;
    for _ in 0..2_000 {
        if ready_one.exists() && ready_two.exists() {
            both_ready = true;
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(both_ready, "child processes did not reach the barrier");
    fs::write(&go, b"go").unwrap();
    let first_status = first.wait().unwrap();
    let second_status = second.wait().unwrap();
    let successes = [first_status.success(), second_status.success()]
        .into_iter()
        .filter(|success| *success)
        .count();
    assert_eq!(
        successes, 1,
        "exactly one process must win the claim; statuses {first_status:?} {second_status:?}"
    );

    let reopened = LocalStore::new(&temp.path);
    let stored = match preview_load(&reopened, d, now(NOW + 100)) {
        ProcessResult::Completed(record) => record,
        other => panic!("claimed record must persist: {other:?}"),
    };
    assert_eq!(stored.revision(), Revision(1));
    assert!(matches!(stored.state(), PreviewState::Claimed { .. }));
    let repeated = preview_claim(&reopened, d, Revision(1), now(NOW + 100));
    assert_eq!(
        repeated.terminal_state(),
        claim_position_preview_flow::State::IllegalTransition
    );
    assert_refused(repeated.process_result(), SafeErrorCode::ContractViolation);
}
