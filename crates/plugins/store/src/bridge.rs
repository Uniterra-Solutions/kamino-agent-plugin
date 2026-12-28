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
    BRIDGE_TRANSFER_NAMESPACE, BRIDGE_TRANSFER_SCHEMA_VERSION, BridgeStepRecord, BridgeStepState,
    BridgeTransferId, BridgeTransferRecord, BridgeTransferStatus, LastKnownFact,
};
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::shapes::{Revision, SafeError, SafeErrorCode, Timestamp};

use crate::LocalStore;
use crate::bridge_fs::{
    FileFault, WriteFault, acquire_lock, ensure_namespace, existing_namespace, read_file,
    write_atomic,
};

const RECORD_STORE_VERSION: &str = "bridge-transfer-record-store/v1";
const MAX_RECORD_FILE_BYTES: usize = 1024 * 1024;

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
    pub fn load(
        &self,
        transfer_id: &BridgeTransferId,
        now: Timestamp,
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
        let stored = match read_record(&dir, transfer_id) {
            Ok(Some(stored)) => stored,
            Ok(None) => return unavailable(RECORD_UNAVAILABLE),
            Err(fault) => return process_fault(fault),
        };
        if now < stored.record.updated_at() {
            return refused(SafeErrorCode::ContractViolation, RECORD_BACKWARDS);
        }
        ProcessResult::Completed((stored.revision, stored.record))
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
        let dir = match ensure_namespace(self.store, BRIDGE_TRANSFER_NAMESPACE) {
            Ok(dir) => dir,
            Err(fault) => return run_write_setup_fault(fault),
        };
        let _lock = match acquire_lock(&dir) {
            Ok(lock) => lock,
            Err(fault) => return run_write_setup_fault(fault),
        };
        let transfer_id = record.transfer_id().clone();
        let current = match read_record(&dir, &transfer_id) {
            Ok(current) => current,
            Err(fault) => return run_fault(fault),
        };
        let next_revision = match validate_record_change(
            current.as_ref(),
            &record,
            &transfer_id,
            expected_revision,
            now,
        ) {
            Ok(revision) => revision,
            Err(error) => return ProcessResult::Refused(error),
        };
        let stored = StoredBridgeTransferRecord {
            storage_version: RECORD_STORE_VERSION.to_string(),
            revision: next_revision,
            record: record.clone(),
        };
        let bytes = match encode_record(&stored) {
            Ok(bytes) => bytes,
            Err(error) => return ProcessResult::Refused(error),
        };
        let create_only = current.is_none();
        match write_atomic(
            &dir,
            &record_file_name(&transfer_id),
            transfer_id.as_str(),
            &bytes,
            create_only,
            MAX_RECORD_FILE_BYTES,
        ) {
            Ok(()) => ProcessResult::Completed(record),
            Err(WriteFault::Exists) => run_refused(SafeErrorCode::WriteConflict, RECORD_EXISTS),
            Err(WriteFault::NotPersisted) => ProcessResult::Failed(SafeError::new(
                SafeErrorCode::WriteNotSubmitted,
                RECORD_NOT_PERSISTED,
            )),
            Err(WriteFault::Uncertain) => ProcessResult::Unavailable(SafeError::new(
                SafeErrorCode::WriteUncertain,
                RECORD_UNCERTAIN,
            )),
        }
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

fn run_refused(code: SafeErrorCode, message: &'static str) -> ProcessResult<BridgeTransferRecord> {
    ProcessResult::Refused(SafeError::new(code, message))
}

fn run_fault(fault: FileFault) -> ProcessResult<BridgeTransferRecord> {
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

fn run_write_setup_fault(fault: FileFault) -> ProcessResult<BridgeTransferRecord> {
    match fault {
        FileFault::Corrupt | FileFault::InvalidVersion | FileFault::Insecure => run_fault(fault),
        FileFault::Unreadable => ProcessResult::Failed(SafeError::new(
            SafeErrorCode::WriteNotSubmitted,
            RECORD_NOT_PERSISTED,
        )),
    }
}

fn read_record(
    dir: &std::path::Path,
    transfer_id: &BridgeTransferId,
) -> Result<Option<StoredBridgeTransferRecord>, FileFault> {
    let bytes = match read_file(dir, &record_file_name(transfer_id), MAX_RECORD_FILE_BYTES)? {
        Some(bytes) => bytes,
        None => return Ok(None),
    };
    decode_record(transfer_id, &bytes).map(Some)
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
) -> Result<StoredBridgeTransferRecord, FileFault> {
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
    let stored: StoredBridgeTransferRecord =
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
    Ok(stored)
}

fn validate_record_change(
    current: Option<&StoredBridgeTransferRecord>,
    proposed: &BridgeTransferRecord,
    transfer_id: &BridgeTransferId,
    expected_revision: Revision,
    now: Timestamp,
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
            validate_progress(&current.record, proposed)?;
            Ok(current.revision.next())
        }
    }
}

fn invalid() -> SafeError {
    SafeError::new(SafeErrorCode::ContractViolation, RECORD_INVALID)
}

fn validate_progress(
    current: &BridgeTransferRecord,
    proposed: &BridgeTransferRecord,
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
    validate_step_progress(current.approve(), proposed.approve())?;
    validate_step_progress(current.burn(), proposed.burn())?;
    validate_step_progress(current.receive(), proposed.receive())?;
    validate_unknown_progress(current, proposed)?;
    validate_last_known(current.last_known(), proposed.last_known())?;
    Ok(())
}

fn validate_step_progress(
    current: &BridgeStepRecord,
    proposed: &BridgeStepRecord,
) -> Result<(), SafeError> {
    if proposed.step() != current.step() {
        return Err(invalid());
    }
    match current.state() {
        BridgeStepState::Confirmed => {
            if proposed.state() != BridgeStepState::Confirmed
                || proposed.tx() != current.tx()
                || proposed.step_digest() != current.step_digest()
            {
                return Err(invalid());
            }
        }
        BridgeStepState::Skipped => {
            if proposed.state() != BridgeStepState::Skipped
                || proposed.tx() != current.tx()
                || proposed.step_digest() != current.step_digest()
            {
                return Err(invalid());
            }
        }
        BridgeStepState::SubmitUnknown => {
            if proposed.tx() != current.tx() || proposed.step_digest() != current.step_digest() {
                return Err(invalid());
            }
            match proposed.state() {
                BridgeStepState::SubmitUnknown | BridgeStepState::ManualIntervention => {}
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
                || proposed.step_digest() != current.step_digest()
            {
                return Err(invalid());
            }
        }
        // Steps that have not reached a confirmed, skipped, unknown or manual
        // terminal fact may point at a fresh preview digest after an explicit
        // re-simulation; immutable preview bytes themselves are never edited.
        _ => {}
    }
    Ok(())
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
