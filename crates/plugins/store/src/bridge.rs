//! Host-exclusive durable bridge transfer record store.
//!
//! Records live in their own namespace under the `LocalStore` root at
//! `bridge-transfers/v1/<transfer-id>.json`, separate from wallet bindings,
//! position previews and one-step bridge previews. Managed directories are
//! private (`0700`), records and lock files are owner-only (`0600`), and every
//! mutation runs under a cross-process lock with revision-checked CAS and
//! atomic replacement. Durable records keep per-step states, last-known facts
//! and completed steps across sessions; they never store key material, never
//! rewrite an unknown outcome into failed or completed, and cannot be created
//! or advanced through the preview task.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uniclaviger_data::bridge::{
    BRIDGE_TRANSFER_NAMESPACE, BRIDGE_TRANSFER_SCHEMA_VERSION, BridgeDigest, BridgePreviewRecord,
    BridgePreviewReference, BridgePreviewState, BridgeStepRecord, BridgeStepState,
    BridgeTransactionIdentity, BridgeTransferId, BridgeTransferRecord, BridgeTransferStatus,
    BridgeWriteStep, LastKnownFact, MessageId,
};
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::shapes::{Revision, SafeError, SafeErrorCode, Timestamp};

use crate::LocalStore;
use crate::bridge_fs::{
    FileFault, WriteFault, acquire_lock, ensure_namespace, existing_namespace, read_file,
    write_atomic,
};
use crate::bridge_preview::{
    PreviewSupersedeLookup, load_preview_snapshot, lookup_preview_for_supersede,
    supersede_preview_record,
};

const RECORD_STORE_VERSION: &str = "bridge-transfer-record-store/v1";
const MAX_RECORD_FILE_BYTES: usize = 1024 * 1024;
/// Legacy complete-signed-transaction fact keys removed from older records.
/// They are dropped in memory on read and before any accepted atomic write; a
/// read rewrites the sanitized record only with the Host's explicit
/// `LegacyCleanupPermission::Permitted` inside the same record lock while all
/// other facts, fields, stored revision and time remain unchanged.
const LEGACY_SIGNED_TRANSACTION_FACT_KEYS: &[&str] = &["eventFrozenSignedBytes"];

const RECORD_UNAVAILABLE: &str = "bridge transfer record is unavailable";
const RECORD_UNREADABLE: &str = "bridge transfer record could not be read";
const RECORD_CORRUPT: &str = "bridge transfer record is corrupt";
const RECORD_INVALID_VERSION: &str = "bridge transfer record version is not supported";
const RECORD_INSECURE: &str = "bridge transfer record failed integrity checks";
const RECORD_CONFLICT: &str = "bridge transfer record revision conflict";
const RECORD_EXISTS: &str = "bridge transfer record already exists";
const RECORD_NOT_PERSISTED: &str = "bridge transfer record was not persisted";
const RECORD_UNCERTAIN: &str = "bridge transfer record write could not be verified";
const RECORD_INVALID: &str = "bridge transfer record is invalid";
const RECORD_BACKWARDS: &str = "bridge transfer record clock moved backwards";
const RECORD_UNKNOWN_REWRITE: &str =
    "bridge transfer record cannot rewrite an unknown outcome as failed or completed";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredBridgeTransferRecord {
    storage_version: String,
    revision: Revision,
    record: BridgeTransferRecord,
}

struct DecodedBridgeTransferRecord {
    stored: StoredBridgeTransferRecord,
    legacy_cleaned: bool,
}

/// Host-granted permission for a locked durable record read to persist the
/// best-effort cleanup of a legacy signed-transaction fact. The store never
/// decides cleanup on its own: `Permitted` allows the existing locked read
/// critical section to rewrite the sanitized record under the same lock, while
/// `Denied` leaves the stored bytes untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyCleanupPermission {
    Denied,
    Permitted,
}

/// Host-exclusive durable transfer record task: load a record for status or
/// resume and apply revision-checked create/update CAS with Host time.
pub struct BridgeRecordTask<'a> {
    store: &'a LocalStore,
}

impl<'a> BridgeRecordTask<'a> {
    pub fn new(store: &'a LocalStore) -> Self {
        Self { store }
    }

    /// Read a durable transfer record by its checked transfer id. Missing,
    /// corrupt, insecure or unknown-version records are reported explicitly;
    /// the task never reconstructs a record from a preview or guesses one.
    /// `cleanup` is the Host's explicit permission for a same-lock best-effort
    /// rewrite of a legacy record; the store never decides cleanup alone.
    pub fn load(
        &self,
        transfer_id: &BridgeTransferId,
        now: Timestamp,
        cleanup: LegacyCleanupPermission,
    ) -> ProcessResult<(Revision, BridgeTransferRecord)> {
        let dir = match existing_namespace(self.store, BRIDGE_TRANSFER_NAMESPACE) {
            Ok(Some(dir)) => dir,
            Ok(None) => return unavailable(RECORD_UNAVAILABLE),
            Err(fault) => return process_fault(fault),
        };
        let _lock = match acquire_lock(&dir) {
            Ok(lock) => lock,
            Err(fault) => return process_fault(fault),
        };
        let decoded = match read_record(&dir, transfer_id) {
            Ok(Some(decoded)) => decoded,
            Ok(None) => return unavailable(RECORD_UNAVAILABLE),
            Err(fault) => return process_fault(fault),
        };
        let stored =
            if cleanup == LegacyCleanupPermission::Permitted && decoded.legacy_cleaned {
                persist_legacy_cleanup(&dir, transfer_id, &decoded)
            } else {
                decoded.stored
            };
        if now < stored.record.updated_at() {
            return refused(SafeErrorCode::ContractViolation, RECORD_BACKWARDS);
        }
        ProcessResult::Completed((stored.revision, stored.record))
    }

    /// Read-only lookup of one durable record by its persisted per-step
    /// source transaction identity (`approve.tx`, `burn.tx` or top-level
    /// `burnTx`). Used by status/resume source-tx lookup so a legacy
    /// burn_unknown record whose top-level `burnTx` is null still resolves.
    /// `cleanup` is the Host's explicit permission for a same-lock best-effort
    /// rewrite of the matched legacy record; the store never decides alone.
    pub fn find_by_source_transaction(
        &self,
        transaction: &BridgeTransactionIdentity,
        now: Timestamp,
        cleanup: LegacyCleanupPermission,
    ) -> ProcessResult<Option<(Revision, BridgeTransferRecord)>> {
        let dir = match existing_namespace(self.store, BRIDGE_TRANSFER_NAMESPACE) {
            Ok(Some(dir)) => dir,
            Ok(None) => return ProcessResult::Completed(None),
            Err(fault) => return process_fault_optional(fault),
        };
        let _lock = match acquire_lock(&dir) {
            Ok(lock) => lock,
            Err(fault) => return process_fault_optional(fault),
        };
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => return process_fault_optional(FileFault::Unreadable),
        };
        let mut names: Vec<String> = Vec::new();
        for entry in entries {
            let Ok(entry) = entry else {
                return process_fault_optional(FileFault::Unreadable);
            };
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if name.starts_with('.') || !name.ends_with(".json") {
                continue;
            }
            names.push(name.to_string());
        }
        names.sort();
        for name in names {
            let Some(stem) = name.strip_suffix(".json") else {
                continue;
            };
            let Ok(transfer_id) = BridgeTransferId::parse(stem) else {
                continue;
            };
            let decoded = match read_record(&dir, &transfer_id) {
                Ok(Some(decoded)) => decoded,
                Ok(None) => continue,
                Err(fault) => return process_fault_optional(fault),
            };
            let matches = decoded.stored.record.burn_tx() == Some(transaction)
                || decoded.stored.record.burn().tx() == Some(transaction)
                || decoded.stored.record.approve().tx() == Some(transaction);
            if !matches {
                continue;
            }
            let stored =
                if cleanup == LegacyCleanupPermission::Permitted && decoded.legacy_cleaned {
                    persist_legacy_cleanup(&dir, &transfer_id, &decoded)
                } else {
                    decoded.stored
                };
            if now < stored.record.updated_at() {
                return ProcessResult::Refused(SafeError::new(
                    SafeErrorCode::ContractViolation,
                    RECORD_BACKWARDS,
                ));
            }
            return ProcessResult::Completed(Some((stored.revision, stored.record)));
        }
        ProcessResult::Completed(None)
    }

    /// Apply one create or CAS update to the durable record. The proposed
    /// record's `updated_at` must equal the Host-observed `now`; the expected
    /// revision must match the stored revision (absent initially at revision
    /// zero), and every accepted create or update stores the next revision.
    pub fn run(
        &self,
        record: BridgeTransferRecord,
        expected_revision: Revision,
        now: Timestamp,
    ) -> ProcessResult<BridgeTransferRecord> {
        match apply_record_write(self.store, record, expected_revision, now, false) {
            Ok(record) => ProcessResult::Completed(record),
            Err(RecordWriteFailure::RevisionConflict(error)) => ProcessResult::Refused(error),
            Err(RecordWriteFailure::IllegalTransition(error)) => classify_store_error(error),
        }
    }
}

uniclaviger_kernel::machine! {
    /// RecordStepProgress operation machine: CompareProgress -> Recorded /
    /// RevisionConflict / IllegalTransition. One locked compare-CAS update
    /// persists one per-step transfer record progress change at the
    /// Host-injected time while the store alone answers revision conflicts and
    /// progress/immutability refusals. Every event maps to a declared terminal
    /// and there are no open states.
    pub record_step_progress_flow {
        initial: CompareProgress;
        states { CompareProgress }
        terminal { Recorded, RevisionConflict, IllegalTransition }
        events { Recorded, RevisionConflict, IllegalTransition }
        open {}
        transitions {
            CompareProgress {
                Recorded => Recorded,
                RevisionConflict => RevisionConflict,
                IllegalTransition => IllegalTransition,
            }
        }
    }
}

/// Typed answer of the single RecordStepProgress operation. `Recorded` carries
/// the stored transfer record; `RevisionConflict` and `IllegalTransition`
/// carry the unchanged safe error classification for the record revision CAS
/// conflict and the remaining progress/immutability refusal conditions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordStepProgressOutcome {
    Recorded(BridgeTransferRecord),
    RevisionConflict(SafeError),
    IllegalTransition(SafeError),
}

impl RecordStepProgressOutcome {
    pub fn terminal_state(&self) -> record_step_progress_flow::State {
        match self {
            Self::Recorded(_) => record_step_progress_flow::State::Recorded,
            Self::RevisionConflict(_) => record_step_progress_flow::State::RevisionConflict,
            Self::IllegalTransition(_) => record_step_progress_flow::State::IllegalTransition,
        }
    }

    pub fn process_result(&self) -> ProcessResult<BridgeTransferRecord> {
        match self {
            Self::Recorded(record) => ProcessResult::Completed(record.clone()),
            Self::RevisionConflict(error) => ProcessResult::Refused(error.clone()),
            Self::IllegalTransition(error) => classify_store_error(error.clone()),
        }
    }
}

/// The single RecordStepProgress operation entry. The Host injects the
/// proposed record progress snapshot, expected revision and timestamp; the
/// store alone performs the locked compare/CAS and answers progress validity.
pub struct RecordStepProgressTask<'a> {
    store: &'a LocalStore,
}

impl<'a> RecordStepProgressTask<'a> {
    pub fn new(store: &'a LocalStore) -> Self {
        Self { store }
    }

    /// Execute one RecordStepProgress operation through its declared state
    /// machine.
    pub fn record(
        &self,
        record: BridgeTransferRecord,
        expected_revision: Revision,
        now: Timestamp,
    ) -> RecordStepProgressOutcome {
        use record_step_progress_flow::{Event, State};
        let outcome = self.record_outcome(record, expected_revision, now);
        let terminal = outcome.terminal_state();
        let event = match terminal {
            State::Recorded => Event::Recorded,
            State::RevisionConflict => Event::RevisionConflict,
            State::IllegalTransition => Event::IllegalTransition,
            State::CompareProgress => unreachable!("record progress operation must terminate"),
        };
        let reached = State::CompareProgress
            .step(event)
            .expect("declared progress cell");
        debug_assert_eq!(reached, terminal);
        outcome
    }

    fn record_outcome(
        &self,
        record: BridgeTransferRecord,
        expected_revision: Revision,
        now: Timestamp,
    ) -> RecordStepProgressOutcome {
        match apply_record_write(self.store, record, expected_revision, now, true) {
            Ok(record) => RecordStepProgressOutcome::Recorded(record),
            Err(RecordWriteFailure::RevisionConflict(error)) => {
                RecordStepProgressOutcome::RevisionConflict(error)
            }
            Err(RecordWriteFailure::IllegalTransition(error)) => {
                RecordStepProgressOutcome::IllegalTransition(error)
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// SupersedeStepPreview operation machine: CompareSupersede -> Replaceable /
    /// Superseded / PointerMismatch / NotReplaceable / RevisionConflict /
    /// IllegalTransition. The single store owner of the immutable preview
    /// replaceability check, the transfer record pointer/history CAS, the old
    /// preview supersede and the record-CAS-failure compensation. Every event
    /// maps to a declared terminal and there are no open states.
    pub supersede_step_preview_flow {
        initial: CompareSupersede;
        states { CompareSupersede }
        terminal {
            Replaceable, Superseded, PointerMismatch, NotReplaceable,
            RevisionConflict, IllegalTransition,
        }
        events {
            Replaceable, Superseded, PointerMismatch, NotReplaceable,
            RevisionConflict, IllegalTransition,
        }
        open {}
        transitions {
            CompareSupersede {
                Replaceable => Replaceable,
                Superseded => Superseded,
                PointerMismatch => PointerMismatch,
                NotReplaceable => NotReplaceable,
                RevisionConflict => RevisionConflict,
                IllegalTransition => IllegalTransition,
            }
        }
    }
}

/// Typed reason for a SupersedeStepPreview `NotReplaceable` answer. The Host
/// maps each reason to its existing refusal without reading error text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupersedeStepPreviewRefusal {
    AlreadyClaimed,
    ClaimedAuthorityExpired,
    ClaimedAuthorityUnavailable,
}

/// Typed answer of the single SupersedeStepPreview operation. `Replaceable`
/// answers the locked compare before a new preview is simulated;
/// `Superseded` carries the stored record after pointer/history CAS and old
/// preview supersede; the remaining terminals carry the unchanged safe error
/// classification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SupersedeStepPreviewOutcome {
    Replaceable,
    Superseded(BridgeTransferRecord),
    PointerMismatch(SafeError),
    NotReplaceable {
        reason: SupersedeStepPreviewRefusal,
        error: SafeError,
    },
    RevisionConflict(SafeError),
    IllegalTransition(SafeError),
}

impl SupersedeStepPreviewOutcome {
    pub fn terminal_state(&self) -> supersede_step_preview_flow::State {
        match self {
            Self::Replaceable => supersede_step_preview_flow::State::Replaceable,
            Self::Superseded(_) => supersede_step_preview_flow::State::Superseded,
            Self::PointerMismatch(_) => supersede_step_preview_flow::State::PointerMismatch,
            Self::NotReplaceable { .. } => supersede_step_preview_flow::State::NotReplaceable,
            Self::RevisionConflict(_) => supersede_step_preview_flow::State::RevisionConflict,
            Self::IllegalTransition(_) => supersede_step_preview_flow::State::IllegalTransition,
        }
    }

    pub fn error(&self) -> Option<&SafeError> {
        match self {
            Self::Replaceable | Self::Superseded(_) => None,
            Self::PointerMismatch(error)
            | Self::NotReplaceable { error, .. }
            | Self::RevisionConflict(error)
            | Self::IllegalTransition(error) => Some(error),
        }
    }

    pub fn process_result(&self) -> ProcessResult<BridgeTransferRecord> {
        match self {
            Self::Superseded(record) => ProcessResult::Completed(record.clone()),
            Self::Replaceable => ProcessResult::Refused(SafeError::new(
                SafeErrorCode::ContractViolation,
                RECORD_INVALID,
            )),
            Self::PointerMismatch(error) | Self::RevisionConflict(error) => {
                ProcessResult::Refused(error.clone())
            }
            Self::NotReplaceable { error, .. } => ProcessResult::Refused(error.clone()),
            Self::IllegalTransition(error) => classify_store_error(error.clone()),
        }
    }
}

fn classify_store_error(error: SafeError) -> ProcessResult<BridgeTransferRecord> {
    match error.code {
        SafeErrorCode::WriteNotSubmitted => ProcessResult::Failed(error),
        SafeErrorCode::SettingUnreadable | SafeErrorCode::WriteUncertain => {
            ProcessResult::Unavailable(error)
        }
        _ => ProcessResult::Refused(error),
    }
}

/// The single SupersedeStepPreview operation entry. The store owns the locked
/// replaceability compare and the recorded pointer/history CAS; the two
/// namespace writes remain separate atomic writes with the original
/// compensation, never one cross-file atomic operation.
pub struct SupersedeStepPreviewTask<'a> {
    store: &'a LocalStore,
}

impl<'a> SupersedeStepPreviewTask<'a> {
    pub fn new(store: &'a LocalStore) -> Self {
        Self { store }
    }

    /// Locked replaceability compare for the record's current step pointer.
    /// No record or preview bytes are rewritten except the existing expired
    /// non-history reclaim behaviour.
    pub fn compare(
        &self,
        record: &BridgeTransferRecord,
        step: BridgeWriteStep,
        now: Timestamp,
    ) -> SupersedeStepPreviewOutcome {
        let outcome = self.compare_outcome(record, step, now);
        self.drive(outcome)
    }

    /// Persist one proposed record pointer/history change with record CAS and
    /// the record_revision token, supersede the old preview when the pointer
    /// moved, and compensate a failed record CAS by superseding the new
    /// preview. Preview and record writes remain separate locks/writes.
    pub fn commit(
        &self,
        record: BridgeTransferRecord,
        expected_revision: Revision,
        record_revision: Revision,
        step: BridgeWriteStep,
        now: Timestamp,
    ) -> SupersedeStepPreviewOutcome {
        let outcome = self.commit_outcome(record, expected_revision, record_revision, step, now);
        self.drive(outcome)
    }

    fn drive(&self, outcome: SupersedeStepPreviewOutcome) -> SupersedeStepPreviewOutcome {
        use supersede_step_preview_flow::{Event, State};
        let terminal = outcome.terminal_state();
        let event = match terminal {
            State::Replaceable => Event::Replaceable,
            State::Superseded => Event::Superseded,
            State::PointerMismatch => Event::PointerMismatch,
            State::NotReplaceable => Event::NotReplaceable,
            State::RevisionConflict => Event::RevisionConflict,
            State::IllegalTransition => Event::IllegalTransition,
            State::CompareSupersede => unreachable!("supersede operation must terminate"),
        };
        let reached = State::CompareSupersede
            .step(event)
            .expect("declared supersede cell");
        debug_assert_eq!(reached, terminal);
        outcome
    }

    fn compare_outcome(
        &self,
        record: &BridgeTransferRecord,
        step: BridgeWriteStep,
        now: Timestamp,
    ) -> SupersedeStepPreviewOutcome {
        let step_record = step_record_of(record, step);
        if step_record.current_preview_digest().is_none() {
            return SupersedeStepPreviewOutcome::Replaceable;
        }
        match judge_pointer_replaceable(self.store, step_record, now) {
            PointerReplaceability::Replaceable => SupersedeStepPreviewOutcome::Replaceable,
            PointerReplaceability::NotReplaceable(reason) => {
                SupersedeStepPreviewOutcome::NotReplaceable {
                    reason,
                    error: invalid(),
                }
            }
            PointerReplaceability::Illegal(error) => {
                SupersedeStepPreviewOutcome::IllegalTransition(error)
            }
        }
    }

    fn commit_outcome(
        &self,
        record: BridgeTransferRecord,
        expected_revision: Revision,
        record_revision: Revision,
        step: BridgeWriteStep,
        now: Timestamp,
    ) -> SupersedeStepPreviewOutcome {
        let transfer_id = record.transfer_id().clone();
        let new_pointer = step_record_of(&record, step).current_preview_digest();
        let locked_result: Result<(Option<BridgeDigest>, BridgeTransferRecord), SupersedeStepPreviewOutcome> = (|| {
            let dir = ensure_namespace(self.store, BRIDGE_TRANSFER_NAMESPACE)
                .map_err(|fault| {
                    SupersedeStepPreviewOutcome::IllegalTransition(write_setup_fault_error(fault))
                })?;
            let _lock = acquire_lock(&dir).map_err(|fault| {
                SupersedeStepPreviewOutcome::IllegalTransition(write_setup_fault_error(fault))
            })?;
            let current = match read_record(&dir, &transfer_id) {
                Ok(Some(decoded)) => decoded.stored,
                Ok(None) => {
                    return Err(SupersedeStepPreviewOutcome::IllegalTransition(
                        SafeError::new(SafeErrorCode::SettingUnreadable, RECORD_UNAVAILABLE),
                    ));
                }
                Err(fault) => {
                    return Err(SupersedeStepPreviewOutcome::IllegalTransition(
                        record_read_fault_error(fault),
                    ));
                }
            };
            let proposed = match sanitize_legacy_record(&record) {
                Ok(Some(cleaned)) => cleaned,
                Ok(None) => record,
                Err(error) => return Err(SupersedeStepPreviewOutcome::PointerMismatch(error)),
            };
            if expected_revision != current.revision {
                return Err(SupersedeStepPreviewOutcome::RevisionConflict(SafeError::new(
                    SafeErrorCode::WriteConflict,
                    RECORD_CONFLICT,
                )));
            }
            if current.revision.get() == u64::MAX {
                return Err(SupersedeStepPreviewOutcome::PointerMismatch(invalid()));
            }
            let next_revision = current.revision.next();
            if record_revision != next_revision {
                return Err(SupersedeStepPreviewOutcome::PointerMismatch(invalid()));
            }
            let stamped_step = match step_record_of(&proposed, step)
                .with_record_revision(record_revision)
            {
                Ok(step) => step,
                Err(_) => return Err(SupersedeStepPreviewOutcome::PointerMismatch(invalid())),
            };
            let proposed = match proposed.with_step_record(stamped_step, proposed.updated_at()) {
                Ok(record) => record,
                Err(_) => return Err(SupersedeStepPreviewOutcome::PointerMismatch(invalid())),
            };
            let current_step = step_record_of(&current.record, step).clone();
            match judge_pointer_replaceable(self.store, &current_step, now) {
                PointerReplaceability::Replaceable => {}
                PointerReplaceability::NotReplaceable(reason) => {
                    return Err(SupersedeStepPreviewOutcome::NotReplaceable {
                        reason,
                        error: invalid(),
                    });
                }
                PointerReplaceability::Illegal(error) => {
                    return Err(SupersedeStepPreviewOutcome::IllegalTransition(error));
                }
            }
            let next_revision = match validate_supersede_record_change(
                Some(&current),
                &proposed,
                &transfer_id,
                expected_revision,
                now,
                self.store,
            ) {
                Ok(revision) => revision,
                Err(error) => {
                    let outcome = if error.code == SafeErrorCode::WriteConflict {
                        SupersedeStepPreviewOutcome::RevisionConflict(error)
                    } else {
                        SupersedeStepPreviewOutcome::PointerMismatch(error)
                    };
                    return Err(outcome);
                }
            };
            let stored = StoredBridgeTransferRecord {
                storage_version: RECORD_STORE_VERSION.to_string(),
                revision: next_revision,
                record: proposed.clone(),
            };
            let bytes = match encode_record(&stored) {
                Ok(bytes) => bytes,
                Err(error) => {
                    return Err(SupersedeStepPreviewOutcome::IllegalTransition(error));
                }
            };
            match write_atomic(
                &dir,
                &record_file_name(&transfer_id),
                transfer_id.as_str(),
                &bytes,
                false,
                MAX_RECORD_FILE_BYTES,
            ) {
                Ok(()) => {
                    let old_pointer =
                        step_record_of(&current.record, step).current_preview_digest();
                    Ok((old_pointer, proposed))
                }
                Err(WriteFault::Exists) => Err(SupersedeStepPreviewOutcome::PointerMismatch(
                    SafeError::new(SafeErrorCode::WriteConflict, RECORD_EXISTS),
                )),
                Err(WriteFault::NotPersisted) => {
                    Err(SupersedeStepPreviewOutcome::IllegalTransition(SafeError::new(
                        SafeErrorCode::WriteNotSubmitted,
                        RECORD_NOT_PERSISTED,
                    )))
                }
                Err(WriteFault::Uncertain) => {
                    Err(SupersedeStepPreviewOutcome::IllegalTransition(SafeError::new(
                        SafeErrorCode::WriteUncertain,
                        RECORD_UNCERTAIN,
                    )))
                }
            }
        })();
        match locked_result {
            Ok((old_pointer, stored)) => {
                let new_pointer = step_record_of(&stored, step).current_preview_digest();
                if let Some(old) = old_pointer
                    && Some(old) != new_pointer
                {
                    let _ = supersede_preview_record(self.store, old, now);
                }
                SupersedeStepPreviewOutcome::Superseded(stored)
            }
            Err(outcome) => self.failure(new_pointer, outcome, now),
        }
    }

    fn failure(
        &self,
        new_pointer: Option<BridgeDigest>,
        outcome: SupersedeStepPreviewOutcome,
        now: Timestamp,
    ) -> SupersedeStepPreviewOutcome {
        if let Some(new_pointer) = new_pointer {
            let _ = supersede_preview_record(self.store, new_pointer, now);
        }
        outcome
    }
}

enum PointerReplaceability {
    Replaceable,
    NotReplaceable(SupersedeStepPreviewRefusal),
    Illegal(SafeError),
}

fn judge_pointer_replaceable(
    store: &LocalStore,
    step_record: &BridgeStepRecord,
    now: Timestamp,
) -> PointerReplaceability {
    let Some(digest) = step_record.current_preview_digest() else {
        return PointerReplaceability::Replaceable;
    };
    let initial_or_failed = step_record.preview_revision() == Revision::INITIAL
        || matches!(
            step_record.state(),
            BridgeStepState::Failed | BridgeStepState::Rejected
        );
    match lookup_preview_for_supersede(store, digest, now) {
        PreviewSupersedeLookup::Replaceable => PointerReplaceability::Replaceable,
        PreviewSupersedeLookup::AlreadyClaimed => {
            PointerReplaceability::NotReplaceable(SupersedeStepPreviewRefusal::AlreadyClaimed)
        }
        PreviewSupersedeLookup::Missing => {
            if initial_or_failed {
                PointerReplaceability::Replaceable
            } else {
                PointerReplaceability::NotReplaceable(
                    SupersedeStepPreviewRefusal::ClaimedAuthorityUnavailable,
                )
            }
        }
        PreviewSupersedeLookup::Expired | PreviewSupersedeLookup::Backwards => {
            if initial_or_failed {
                PointerReplaceability::Replaceable
            } else {
                PointerReplaceability::NotReplaceable(
                    SupersedeStepPreviewRefusal::ClaimedAuthorityExpired,
                )
            }
        }
        PreviewSupersedeLookup::Fault(fault) => {
            PointerReplaceability::Illegal(record_read_fault_error(fault))
        }
    }
}

fn write_setup_fault_error(fault: FileFault) -> SafeError {
    match fault {
        FileFault::Unreadable => SafeError::new(SafeErrorCode::WriteNotSubmitted, RECORD_NOT_PERSISTED),
        FileFault::Corrupt => SafeError::new(SafeErrorCode::SettingCorrupt, RECORD_CORRUPT),
        FileFault::InvalidVersion => {
            SafeError::new(SafeErrorCode::SettingInvalidVersion, RECORD_INVALID_VERSION)
        }
        FileFault::Insecure => SafeError::new(SafeErrorCode::SettingCorrupt, RECORD_INSECURE),
    }
}

fn record_read_fault_error(fault: FileFault) -> SafeError {
    match fault {
        FileFault::Unreadable => {
            SafeError::new(SafeErrorCode::SettingUnreadable, RECORD_UNREADABLE)
        }
        FileFault::Corrupt => SafeError::new(SafeErrorCode::SettingCorrupt, RECORD_CORRUPT),
        FileFault::InvalidVersion => {
            SafeError::new(SafeErrorCode::SettingInvalidVersion, RECORD_INVALID_VERSION)
        }
        FileFault::Insecure => SafeError::new(SafeErrorCode::SettingCorrupt, RECORD_INSECURE),
    }
}

fn unavailable(message: &'static str) -> ProcessResult<(Revision, BridgeTransferRecord)> {
    ProcessResult::Unavailable(SafeError::new(SafeErrorCode::SettingUnreadable, message))
}

fn refused(
    code: SafeErrorCode,
    message: &'static str,
) -> ProcessResult<(Revision, BridgeTransferRecord)> {
    ProcessResult::Refused(SafeError::new(code, message))
}

fn record_file_name(transfer_id: &BridgeTransferId) -> String {
    format!("{}.json", transfer_id.as_str())
}

fn process_fault_optional(
    fault: FileFault,
) -> ProcessResult<Option<(Revision, BridgeTransferRecord)>> {
    match fault {
        FileFault::Unreadable => ProcessResult::Unavailable(SafeError::new(
            SafeErrorCode::SettingUnreadable,
            RECORD_UNREADABLE,
        )),
        FileFault::Corrupt => ProcessResult::Refused(SafeError::new(
            SafeErrorCode::SettingCorrupt,
            RECORD_CORRUPT,
        )),
        FileFault::InvalidVersion => ProcessResult::Refused(SafeError::new(
            SafeErrorCode::SettingInvalidVersion,
            RECORD_INVALID_VERSION,
        )),
        FileFault::Insecure => ProcessResult::Refused(SafeError::new(
            SafeErrorCode::SettingCorrupt,
            RECORD_INSECURE,
        )),
    }
}

fn process_fault(fault: FileFault) -> ProcessResult<(Revision, BridgeTransferRecord)> {
    match fault {
        FileFault::Unreadable => unavailable(RECORD_UNREADABLE),
        FileFault::Corrupt => ProcessResult::Refused(SafeError::new(
            SafeErrorCode::SettingCorrupt,
            RECORD_CORRUPT,
        )),
        FileFault::InvalidVersion => ProcessResult::Refused(SafeError::new(
            SafeErrorCode::SettingInvalidVersion,
            RECORD_INVALID_VERSION,
        )),
        FileFault::Insecure => ProcessResult::Refused(SafeError::new(
            SafeErrorCode::SettingCorrupt,
            RECORD_INSECURE,
        )),
    }
}

fn read_record(
    dir: &std::path::Path,
    transfer_id: &BridgeTransferId,
) -> Result<Option<DecodedBridgeTransferRecord>, FileFault> {
    let bytes = match read_file(dir, &record_file_name(transfer_id), MAX_RECORD_FILE_BYTES)? {
        Some(bytes) => bytes,
        None => return Ok(None),
    };
    decode_record(transfer_id, &bytes).map(Some)
}

fn persist_legacy_cleanup(
    dir: &std::path::Path,
    transfer_id: &BridgeTransferId,
    decoded: &DecodedBridgeTransferRecord,
) -> StoredBridgeTransferRecord {
    let Ok(bytes) = encode_record(&decoded.stored) else {
        return decoded.stored.clone();
    };
    // Called only with explicit Host permission inside the record read's
    // existing lock critical section (never after releasing and reacquiring
    // the lock). The stored revision, update time and every non-legacy field
    // are unchanged; the rewrite only removes the legacy signed-transaction
    // fact. Cleanup is best-effort so status/read paths keep working even when
    // the store is temporarily unwritable; the sanitized record is still
    // returned and every later accepted write persists the clean form.
    let _ = write_atomic(
        dir,
        &record_file_name(transfer_id),
        transfer_id.as_str(),
        &bytes,
        false,
        MAX_RECORD_FILE_BYTES,
    );
    decoded.stored.clone()
}

fn sanitize_legacy_record(
    record: &BridgeTransferRecord,
) -> Result<Option<BridgeTransferRecord>, SafeError> {
    let mut kept = Vec::with_capacity(record.last_known().len());
    let mut removed = false;
    for fact in record.last_known() {
        if LEGACY_SIGNED_TRANSACTION_FACT_KEYS.contains(&fact.key()) {
            removed = true;
            continue;
        }
        kept.push(fact.clone());
    }
    if !removed {
        return Ok(None);
    }
    BridgeTransferRecord::new(
        record.transfer_id().clone(),
        record.route(),
        record.source_request_id().clone(),
        record.payer().clone(),
        record.recipient().clone(),
        record.amount(),
        record.mode(),
        record.fee_bound(),
        record.status(),
        record.next_step(),
        record.burn_tx().cloned(),
        record.message_id(),
        record.verified().cloned(),
        record.approve().clone(),
        record.burn().clone(),
        record.receive().clone(),
        kept,
        record.updated_at(),
    )
    .map(Some)
    .map_err(|_| SafeError::new(SafeErrorCode::ContractViolation, RECORD_INVALID))
}

fn encode_record(stored: &StoredBridgeTransferRecord) -> Result<Vec<u8>, SafeError> {
    let mut bytes = serde_json::to_vec_pretty(stored)
        .map_err(|_| SafeError::new(SafeErrorCode::ContractViolation, RECORD_INVALID))?;
    bytes.push(b'\n');
    if bytes.len() > MAX_RECORD_FILE_BYTES {
        return Err(SafeError::new(
            SafeErrorCode::ContractViolation,
            RECORD_INVALID,
        ));
    }
    Ok(bytes)
}

fn decode_record(
    transfer_id: &BridgeTransferId,
    bytes: &[u8],
) -> Result<DecodedBridgeTransferRecord, FileFault> {
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| FileFault::Corrupt)?;
    let storage_version = value
        .get("storageVersion")
        .and_then(|value| value.as_str())
        .ok_or(FileFault::Corrupt)?;
    if storage_version != RECORD_STORE_VERSION {
        return Err(FileFault::InvalidVersion);
    }
    let record_value = value.get("record").ok_or(FileFault::Corrupt)?;
    let schema_version = record_value
        .get("schemaVersion")
        .and_then(|value| value.as_str())
        .ok_or(FileFault::Corrupt)?;
    if schema_version != BRIDGE_TRANSFER_SCHEMA_VERSION {
        return Err(FileFault::InvalidVersion);
    }
    let mut stored: StoredBridgeTransferRecord =
        serde_json::from_value(value).map_err(|_| FileFault::Corrupt)?;
    if stored.storage_version != RECORD_STORE_VERSION {
        return Err(FileFault::InvalidVersion);
    }
    if stored.record.schema_version().as_str() != BRIDGE_TRANSFER_SCHEMA_VERSION {
        return Err(FileFault::InvalidVersion);
    }
    if stored.record.transfer_id() != transfer_id {
        return Err(FileFault::Corrupt);
    }
    let legacy_cleaned = match sanitize_legacy_record(&stored.record) {
        Ok(Some(cleaned)) => {
            stored.record = cleaned;
            true
        }
        Ok(None) => false,
        Err(_) => return Err(FileFault::Corrupt),
    };
    Ok(DecodedBridgeTransferRecord {
        stored,
        legacy_cleaned,
    })
}

enum RecordWriteFailure {
    RevisionConflict(SafeError),
    IllegalTransition(SafeError),
}

fn apply_record_write(
    store: &LocalStore,
    record: BridgeTransferRecord,
    expected_revision: Revision,
    now: Timestamp,
    require_existing: bool,
) -> Result<BridgeTransferRecord, RecordWriteFailure> {
    let dir = ensure_namespace(store, BRIDGE_TRANSFER_NAMESPACE)
        .map_err(|fault| RecordWriteFailure::IllegalTransition(write_setup_fault_error(fault)))?;
    let _lock = acquire_lock(&dir)
        .map_err(|fault| RecordWriteFailure::IllegalTransition(write_setup_fault_error(fault)))?;
    let transfer_id = record.transfer_id().clone();
    let current = match read_record(&dir, &transfer_id) {
        Ok(current) => current.map(|decoded| decoded.stored),
        Err(fault) => {
            return Err(RecordWriteFailure::IllegalTransition(
                record_read_fault_error(fault),
            ));
        }
    };
    if require_existing && current.is_none() {
        return Err(RecordWriteFailure::IllegalTransition(SafeError::new(
            SafeErrorCode::SettingUnreadable,
            RECORD_UNAVAILABLE,
        )));
    }
    let record = match sanitize_legacy_record(&record) {
        Ok(Some(cleaned)) => cleaned,
        Ok(None) => record,
        Err(error) => return Err(RecordWriteFailure::IllegalTransition(error)),
    };
    let next_revision = match validate_record_change(
        current.as_ref(),
        &record,
        &transfer_id,
        expected_revision,
        now,
        store,
    ) {
        Ok(revision) => revision,
        Err(error) if error.code == SafeErrorCode::WriteConflict => {
            return Err(RecordWriteFailure::RevisionConflict(error));
        }
        Err(error) => return Err(RecordWriteFailure::IllegalTransition(error)),
    };
    let stored = StoredBridgeTransferRecord {
        storage_version: RECORD_STORE_VERSION.to_string(),
        revision: next_revision,
        record: record.clone(),
    };
    let bytes = encode_record(&stored)
        .map_err(RecordWriteFailure::IllegalTransition)?;
    let create_only = current.is_none();
    match write_atomic(
        &dir,
        &record_file_name(&transfer_id),
        transfer_id.as_str(),
        &bytes,
        create_only,
        MAX_RECORD_FILE_BYTES,
    ) {
        Ok(()) => Ok(record),
        Err(WriteFault::Exists) => Err(RecordWriteFailure::IllegalTransition(
            SafeError::new(SafeErrorCode::WriteConflict, RECORD_EXISTS),
        )),
        Err(WriteFault::NotPersisted) => Err(RecordWriteFailure::IllegalTransition(
            SafeError::new(SafeErrorCode::WriteNotSubmitted, RECORD_NOT_PERSISTED),
        )),
        Err(WriteFault::Uncertain) => Err(RecordWriteFailure::IllegalTransition(
            SafeError::new(SafeErrorCode::WriteUncertain, RECORD_UNCERTAIN),
        )),
    }
}

fn validate_record_change(
    current: Option<&StoredBridgeTransferRecord>,
    proposed: &BridgeTransferRecord,
    transfer_id: &BridgeTransferId,
    expected_revision: Revision,
    now: Timestamp,
    store: &LocalStore,
) -> Result<Revision, SafeError> {
    validate_record_change_with(
        current,
        proposed,
        transfer_id,
        expected_revision,
        now,
        store,
        false,
    )
}

fn validate_supersede_record_change(
    current: Option<&StoredBridgeTransferRecord>,
    proposed: &BridgeTransferRecord,
    transfer_id: &BridgeTransferId,
    expected_revision: Revision,
    now: Timestamp,
    store: &LocalStore,
) -> Result<Revision, SafeError> {
    validate_record_change_with(
        current,
        proposed,
        transfer_id,
        expected_revision,
        now,
        store,
        true,
    )
}

fn validate_record_change_with(
    current: Option<&StoredBridgeTransferRecord>,
    proposed: &BridgeTransferRecord,
    transfer_id: &BridgeTransferId,
    expected_revision: Revision,
    now: Timestamp,
    store: &LocalStore,
    allow_pointer_change: bool,
) -> Result<Revision, SafeError> {
    if proposed.transfer_id() != transfer_id {
        return Err(invalid());
    }
    if proposed.updated_at() != now {
        return Err(invalid());
    }
    match current {
        None => {
            if expected_revision != Revision::INITIAL {
                return Err(SafeError::new(
                    SafeErrorCode::WriteConflict,
                    RECORD_CONFLICT,
                ));
            }
            Ok(Revision::INITIAL.next())
        }
        Some(current) => {
            if expected_revision != current.revision {
                return Err(SafeError::new(
                    SafeErrorCode::WriteConflict,
                    RECORD_CONFLICT,
                ));
            }
            if current.revision.get() == u64::MAX {
                return Err(invalid());
            }
            if now < current.record.updated_at() {
                return Err(SafeError::new(
                    SafeErrorCode::ContractViolation,
                    RECORD_BACKWARDS,
                ));
            }
            if proposed.schema_version() != current.record.schema_version() {
                return Err(invalid());
            }
            if proposed.transfer_id() != current.record.transfer_id()
                || proposed.route() != current.record.route()
                || proposed.source_request_id() != current.record.source_request_id()
                || proposed.payer() != current.record.payer()
                || proposed.recipient() != current.record.recipient()
                || proposed.amount() != current.record.amount()
                || proposed.mode() != current.record.mode()
                || proposed.fee_bound() != current.record.fee_bound()
            {
                return Err(invalid());
            }
            let next_revision = current.revision.next();
            validate_progress(
                &current.record,
                proposed,
                next_revision,
                store,
                allow_pointer_change,
            )?;
            Ok(next_revision)
        }
    }
}

fn invalid() -> SafeError {
    SafeError::new(SafeErrorCode::ContractViolation, RECORD_INVALID)
}

fn validate_progress(
    current: &BridgeTransferRecord,
    proposed: &BridgeTransferRecord,
    next_revision: Revision,
    store: &LocalStore,
    allow_pointer_change: bool,
) -> Result<(), SafeError> {
    // Burn identity, message identity and verified facts are one-way durable
    // facts: once recorded they never move to a different transaction/message.
    if let Some(burn_tx) = current.burn_tx() {
        if proposed.burn_tx() != Some(burn_tx) {
            return Err(invalid());
        }
    }
    if let Some(message_id) = current.message_id() {
        if proposed.message_id() != Some(message_id) {
            return Err(invalid());
        }
    }
    if let Some(verified) = current.verified() {
        if proposed.verified() != Some(verified) {
            return Err(invalid());
        }
    }
    if current.status() == BridgeTransferStatus::Completed
        && proposed.status() != BridgeTransferStatus::Completed
    {
        return Err(invalid());
    }
    validate_step_pointer(
        current,
        proposed,
        BridgeWriteStep::Approve,
        current.approve(),
        proposed.approve(),
        next_revision,
        store,
        allow_pointer_change,
    )?;
    validate_step_pointer(
        current,
        proposed,
        BridgeWriteStep::Burn,
        current.burn(),
        proposed.burn(),
        next_revision,
        store,
        allow_pointer_change,
    )?;
    validate_step_pointer(
        current,
        proposed,
        BridgeWriteStep::Receive,
        current.receive(),
        proposed.receive(),
        next_revision,
        store,
        allow_pointer_change,
    )?;
    validate_unknown_progress(current, proposed)?;
    validate_last_known(current.last_known(), proposed.last_known())?;
    Ok(())
}

fn validate_step_pointer(
    record_current: &BridgeTransferRecord,
    record_proposed: &BridgeTransferRecord,
    step: BridgeWriteStep,
    current: &BridgeStepRecord,
    proposed: &BridgeStepRecord,
    next_revision: Revision,
    store: &LocalStore,
    allow_pointer_change: bool,
) -> Result<(), SafeError> {
    if proposed.step() != current.step() {
        return Err(invalid());
    }
    let current_pointer = current.current_preview_digest();
    let proposed_pointer = proposed.current_preview_digest();
    if current_pointer != proposed_pointer {
        if !allow_pointer_change {
            let provenance_first_binding = current_pointer.is_none()
                && proposed_pointer.is_some()
                && matches!(
                    proposed.state(),
                    BridgeStepState::Confirmed
                        | BridgeStepState::Skipped
                        | BridgeStepState::SubmitUnknown
                        | BridgeStepState::ManualIntervention
                )
                && proposed.preview_history() == current.preview_history();
            if provenance_first_binding {
                return Ok(());
            }
            return Err(invalid());
        }
        validate_pointer_change(
            record_current,
            record_proposed,
            step,
            current,
            proposed,
            next_revision,
            store,
        )?;
    } else {
        // Same preview pointer: history is immutable and the preview lifecycle
        // revision only moves forward.
        if proposed.preview_history() != current.preview_history()
            || proposed.preview_revision() < current.preview_revision()
        {
            return Err(invalid());
        }
    }
    match current.state() {
        BridgeStepState::Confirmed => {
            if proposed.state() != BridgeStepState::Confirmed
                || proposed.tx() != current.tx()
                || proposed.current_preview_digest() != current.current_preview_digest()
                || proposed.preview_history() != current.preview_history()
                || proposed.preview_revision() != current.preview_revision()
            {
                return Err(invalid());
            }
        }
        BridgeStepState::Skipped => {
            if proposed.state() != BridgeStepState::Skipped
                || proposed.tx() != current.tx()
                || proposed.current_preview_digest() != current.current_preview_digest()
                || proposed.preview_history() != current.preview_history()
                || proposed.preview_revision() != current.preview_revision()
            {
                return Err(invalid());
            }
        }
        BridgeStepState::SubmitUnknown => {
            if proposed.tx() != current.tx()
                || proposed.current_preview_digest() != current.current_preview_digest()
                || proposed.preview_history() != current.preview_history()
                || proposed.preview_revision() < current.preview_revision()
            {
                return Err(invalid());
            }
            match proposed.state() {
                // Successful on-chain reconciliation may confirm the exact
                // previously unknown transaction; it never rewrites unknown
                // into failed/completed without confirmed receipt evidence.
                BridgeStepState::SubmitUnknown
                | BridgeStepState::ManualIntervention
                | BridgeStepState::Confirmed => {}
                _ => {
                    return Err(SafeError::new(
                        SafeErrorCode::ContractViolation,
                        RECORD_UNKNOWN_REWRITE,
                    ));
                }
            }
        }
        BridgeStepState::ManualIntervention => {
            if proposed.state() != BridgeStepState::ManualIntervention
                || proposed.tx() != current.tx()
                || proposed.current_preview_digest() != current.current_preview_digest()
                || proposed.preview_history() != current.preview_history()
                || proposed.preview_revision() < current.preview_revision()
            {
                return Err(invalid());
            }
        }
        BridgeStepState::NotStarted
        | BridgeStepState::Simulated
        | BridgeStepState::Failed
        | BridgeStepState::Rejected => {}
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn validate_pointer_change(
    record_current: &BridgeTransferRecord,
    record_proposed: &BridgeTransferRecord,
    step: BridgeWriteStep,
    current: &BridgeStepRecord,
    proposed: &BridgeStepRecord,
    next_revision: Revision,
    store: &LocalStore,
) -> Result<(), SafeError> {
    let old_pointer = current.current_preview_digest();
    let new_pointer = proposed.current_preview_digest();
    // Recording provenance on a terminal/unknown step that had no preview
    // pointer yet is a first binding, not pointer replacement.
    if old_pointer.is_none()
        && new_pointer.is_some()
        && matches!(
            proposed.state(),
            BridgeStepState::Confirmed
                | BridgeStepState::Skipped
                | BridgeStepState::SubmitUnknown
                | BridgeStepState::ManualIntervention
        )
    {
        if proposed.preview_history() != current.preview_history() {
            return Err(invalid());
        }
        return Ok(());
    }
    // New re-simulation pointer registration.
    let Some(new_pointer) = new_pointer else {
        return Err(invalid());
    };
    if proposed.state() != BridgeStepState::Simulated
        || proposed.preview_revision() != Revision::INITIAL
    {
        return Err(invalid());
    }
    if proposed.record_revision() != next_revision {
        return Err(invalid());
    }
    if !matches!(
        current.state(),
        BridgeStepState::NotStarted
            | BridgeStepState::Simulated
            | BridgeStepState::Failed
            | BridgeStepState::Rejected
    ) {
        return Err(invalid());
    }
    if matches!(
        record_current.status(),
        BridgeTransferStatus::Completed
            | BridgeTransferStatus::ManualIntervention
            | BridgeTransferStatus::BurnUnknown
            | BridgeTransferStatus::ReceiveUnknown
            | BridgeTransferStatus::SubmitUnknown
    ) {
        return Err(invalid());
    }
    let mut expected_history = current.preview_history().to_vec();
    match old_pointer {
        Some(old_digest) => {
            let old_preview = load_preview_snapshot(store, old_digest).map_err(|_| invalid())?;
            match old_preview {
                Some(old_preview) => {
                    let failed = match old_preview.state() {
                        BridgePreviewState::Available
                        | BridgePreviewState::Superseded { .. }
                        | BridgePreviewState::Stale { .. } => false,
                        BridgePreviewState::Failed { .. } => true,
                        BridgePreviewState::Claimed { .. }
                        | BridgePreviewState::SignedVerified { .. }
                        | BridgePreviewState::Frozen { .. }
                        | BridgePreviewState::Submitted { .. }
                        | BridgePreviewState::Confirmed { .. }
                        | BridgePreviewState::Unknown { .. } => return Err(invalid()),
                    };
                    if current.preview_revision() != Revision::INITIAL {
                        // Pointer replacement after a claim is allowed only
                        // for a definite terminal preview failure; claimed,
                        // signed, broadcast and unknown previews stay history.
                        if !failed
                            || !matches!(
                                current.state(),
                                BridgeStepState::Failed | BridgeStepState::Rejected
                            )
                        {
                            return Err(invalid());
                        }
                    }
                }
                None => {
                    // Missing old preview: only an unclaimed/unstarted step or
                    // a definitely failed step may move its pointer.
                    if current.preview_revision() != Revision::INITIAL
                        && !matches!(
                            current.state(),
                            BridgeStepState::Failed | BridgeStepState::Rejected
                        )
                    {
                        return Err(invalid());
                    }
                }
            }
            expected_history.push(BridgePreviewReference::new(
                old_digest,
                current.preview_revision(),
            ));
        }
        None => {
            if current.preview_revision() != Revision::INITIAL {
                return Err(invalid());
            }
        }
    }
    if proposed.preview_history() != expected_history {
        return Err(invalid());
    }
    let new_preview = load_preview_snapshot(store, new_pointer).map_err(|_| invalid())?;
    let Some(new_preview) = new_preview else {
        return Err(invalid());
    };
    if !matches!(new_preview.state(), BridgePreviewState::Available) {
        return Err(invalid());
    }
    validate_preview_binds_record(record_proposed, step, &new_preview)?;
    Ok(())
}

fn validate_preview_binds_record(
    record: &BridgeTransferRecord,
    step: BridgeWriteStep,
    preview: &BridgePreviewRecord,
) -> Result<(), SafeError> {
    if preview.digest()
        != step_record_of(record, step)
            .current_preview_digest()
            .ok_or_else(invalid)?
        || preview.transfer_id() != record.transfer_id()
        || preview.step() != step
        || preview.source_request_id() != record.source_request_id()
        || preview.route() != record.route()
        || preview.amount() != record.amount()
        || preview.mode() != record.mode()
        || preview.fee_bound() != record.fee_bound()
        || preview.recipient() != record.recipient()
    {
        return Err(invalid());
    }
    match step {
        BridgeWriteStep::Approve => {
            if preview.message_id().is_some() {
                return Err(invalid());
            }
        }
        BridgeWriteStep::Burn => {
            if preview.message_id().is_none() {
                return Err(invalid());
            }
            if let Some(recorded) = record.message_id() {
                if preview.message_id() != Some(recorded) {
                    return Err(invalid());
                }
            }
        }
        BridgeWriteStep::Receive => {
            let recorded = effective_message_id(record).ok_or_else(invalid)?;
            if preview.message_id() != Some(recorded) {
                return Err(invalid());
            }
        }
    }
    Ok(())
}

/// Outcome of comparing a step preview with the durable transfer record
/// pointer and binding facts for the single ClaimStepPreview claim operation.
pub(crate) enum PreviewClaimRecordFault {
    StalePointer,
    PointerMismatch,
}

/// Judge whether the preview being claimed is still the record's current
/// simulated step pointer and binds the record's frozen transfer facts. The
/// preview lock is held by the store claim operation while this comparison
/// runs, so stale pointers and mismatched bindings never rewrite preview bytes.
pub(crate) fn judge_preview_claim_record(
    record: &BridgeTransferRecord,
    step: BridgeWriteStep,
    preview: &BridgePreviewRecord,
    digest: BridgeDigest,
) -> Result<(), PreviewClaimRecordFault> {
    let step_record = step_record_of(record, step);
    if step_record.current_preview_digest() != Some(digest) {
        return Err(PreviewClaimRecordFault::StalePointer);
    }
    if step_record.state() != BridgeStepState::Simulated
        || is_unknown_status(record.status())
        || has_unknown_step(record)
    {
        return Err(PreviewClaimRecordFault::PointerMismatch);
    }
    validate_preview_binds_record(record, step, preview)
        .map_err(|_| PreviewClaimRecordFault::PointerMismatch)
}

fn effective_message_id(record: &BridgeTransferRecord) -> Option<MessageId> {
    record
        .last_known()
        .iter()
        .find(|fact| fact.key() == "attestedMessageId")
        .and_then(|fact| MessageId::parse_hex(fact.value()).ok())
        .or_else(|| record.message_id())
}

fn step_record_of(record: &BridgeTransferRecord, step: BridgeWriteStep) -> &BridgeStepRecord {
    match step {
        BridgeWriteStep::Approve => record.approve(),
        BridgeWriteStep::Burn => record.burn(),
        BridgeWriteStep::Receive => record.receive(),
    }
}

fn is_unknown_status(status: BridgeTransferStatus) -> bool {
    matches!(
        status,
        BridgeTransferStatus::BurnUnknown
            | BridgeTransferStatus::ReceiveUnknown
            | BridgeTransferStatus::SubmitUnknown
    )
}

fn has_unknown_step(record: &BridgeTransferRecord) -> bool {
    matches!(record.approve().state(), BridgeStepState::SubmitUnknown)
        || matches!(record.burn().state(), BridgeStepState::SubmitUnknown)
        || matches!(record.receive().state(), BridgeStepState::SubmitUnknown)
}

fn validate_unknown_progress(
    current: &BridgeTransferRecord,
    proposed: &BridgeTransferRecord,
) -> Result<(), SafeError> {
    if !is_unknown_status(current.status()) && !has_unknown_step(current) {
        return Ok(());
    }
    match proposed.status() {
        BridgeTransferStatus::BurnUnknown
        | BridgeTransferStatus::ReceiveUnknown
        | BridgeTransferStatus::SubmitUnknown
        | BridgeTransferStatus::ManualIntervention => Ok(()),
        // Confirmed receipt reconciliation may advance the exact unknown step
        // to its confirmed status; unknown is still never rewritten as
        // failed/rejected or completed without a confirmed receive step.
        BridgeTransferStatus::ApproveConfirmed
            if current.approve().state() == BridgeStepState::SubmitUnknown
                && proposed.approve().state() == BridgeStepState::Confirmed =>
        {
            Ok(())
        }
        BridgeTransferStatus::BurnConfirmed
        | BridgeTransferStatus::AttestationPending
        | BridgeTransferStatus::AttestationExpired
        | BridgeTransferStatus::AttestationReady
            if current.burn().state() == BridgeStepState::SubmitUnknown
                && proposed.burn().state() == BridgeStepState::Confirmed =>
        {
            Ok(())
        }
        BridgeTransferStatus::ReceiveConfirmed | BridgeTransferStatus::Completed
            if current.receive().state() == BridgeStepState::SubmitUnknown
                && proposed.receive().state() == BridgeStepState::Confirmed =>
        {
            Ok(())
        }
        _ => Err(SafeError::new(
            SafeErrorCode::ContractViolation,
            RECORD_UNKNOWN_REWRITE,
        )),
    }
}

fn validate_last_known(
    current: &[LastKnownFact],
    proposed: &[LastKnownFact],
) -> Result<(), SafeError> {
    if current.is_empty() {
        return Ok(());
    }
    let proposed_by_key: BTreeMap<&str, &LastKnownFact> =
        proposed.iter().map(|fact| (fact.key(), fact)).collect();
    for fact in current {
        let Some(next) = proposed_by_key.get(fact.key()) else {
            return Err(invalid());
        };
        if next.observed_at() < fact.observed_at() {
            return Err(invalid());
        }
    }
    Ok(())
}

#[allow(dead_code)]
fn record_file_path(dir: &std::path::Path, transfer_id: &BridgeTransferId) -> std::path::PathBuf {
    dir.join(record_file_name(transfer_id))
}
