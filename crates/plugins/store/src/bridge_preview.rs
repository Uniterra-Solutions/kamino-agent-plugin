//! Host-exclusive local one-step bridge preview record store.
//!
//! Previews live in their own namespace under the `LocalStore` root at
//! `bridge-previews/v1/<digest>.json`, separate from wallet bindings, position
//! previews and durable bridge transfer records. Managed directories are
//! private (`0700`), records and lock files are owner-only (`0600`), and every
//! mutation runs under a cross-process lock with revision-checked CAS and
//! atomic replacement. A preview preserves one step binding (transfer id,
//! step, route, amount, mode, fee bound, recipient, message id and canonical
//! payload); cross-step reuse, expiry, corrupt bytes and post-restart claims
//! are rejected, while an unknown terminal outcome keeps its local signature
//! and lookup clues readable beyond the original 300-second lifetime.

use std::path::{Path, PathBuf};

use uniclaviger_data::bridge::{
    BRIDGE_PREVIEW_NAMESPACE, BRIDGE_PREVIEW_SCHEMA_VERSION, BridgeDigest, BridgePreviewRecord,
    BridgePreviewState, BridgeSignature, BridgeTransactionIdentity,
    MAX_BRIDGE_PREVIEW_PAYLOAD_BYTES,
};
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::shapes::{Revision, SafeError, SafeErrorCode, Timestamp};

use crate::LocalStore;
use crate::bridge_fs::{
    FileFault, WriteFault, acquire_lock, ensure_namespace, existing_namespace, read_file,
    remove_file, write_atomic,
};

const MAX_PREVIEW_FILE_BYTES: usize = 512 * 1024;

const PREVIEW_UNAVAILABLE: &str = "bridge preview is unavailable";
const PREVIEW_UNREADABLE: &str = "bridge preview could not be read";
const PREVIEW_CORRUPT: &str = "bridge preview is corrupt";
const PREVIEW_INVALID_VERSION: &str = "bridge preview version is not supported";
const PREVIEW_INSECURE: &str = "bridge preview failed integrity checks";
const PREVIEW_CONFLICT: &str = "bridge preview revision conflict";
const PREVIEW_EXISTS: &str = "bridge preview already exists";
const PREVIEW_NOT_PERSISTED: &str = "bridge preview was not persisted";
const PREVIEW_UNCERTAIN: &str = "bridge preview write could not be verified";
const PREVIEW_EXPIRED: &str = "bridge preview has expired";
const PREVIEW_BACKWARDS: &str = "bridge preview clock is before its issue time";
const PREVIEW_CLOCK_ORDER: &str = "bridge preview clock moved backwards";
const PREVIEW_INVALID_RECORD: &str = "bridge preview record is invalid";
const PREVIEW_INVALID_TRANSITION: &str = "bridge preview state transition is not allowed";

/// Signature-bearing progress stage for a claimed bridge preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgePreviewSignatureStage {
    SignedVerified,
    Frozen,
    Submitted,
}

/// Terminal outcome recorded for a claimed bridge preview. `Unknown` is a
/// terminal local record that preserves any existing signature for lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgePreviewOutcome {
    Confirmed { tx: BridgeTransactionIdentity },
    Failed,
    Unknown,
}

/// Host-exclusive one-step bridge preview task: create, load, claim, record a
/// verified/frozen signature stage and record the terminal outcome.
pub struct BridgePreviewTask<'a> {
    store: &'a LocalStore,
}

impl<'a> BridgePreviewTask<'a> {
    pub fn new(store: &'a LocalStore) -> Self {
        Self { store }
    }

    /// Apply a proposed record with CAS. The proposed state selects create
    /// (`Available` with no existing file), claim, signature progress or
    /// terminal outcome; the Host-injected time must match every new state
    /// timestamp and gates claim expiry.
    pub fn run(
        &self,
        record: BridgePreviewRecord,
        expected_revision: Revision,
        now: Timestamp,
    ) -> ProcessResult<BridgePreviewRecord> {
        let digest = record.digest();
        self.apply_proposed(digest, expected_revision, now, move |_| Ok(record))
    }

    /// Create a new available preview record. The file is created exclusively
    /// in the private namespace and must not already exist.
    pub fn create(
        &self,
        record: &BridgePreviewRecord,
        expected_revision: Revision,
        now: Timestamp,
    ) -> ProcessResult<BridgePreviewRecord> {
        let proposed = record.clone();
        self.apply_proposed(record.digest(), expected_revision, now, move |_| {
            Ok(proposed)
        })
    }

    /// Load a record by digest using the Host-injected time. Missing, corrupt,
    /// insecure, unknown-version or expired records are rejected; an unknown
    /// outcome is still readable after expiry so its signature remains
    /// queryable. Expired non-unknown records are reclaimed.
    pub fn load(&self, digest: BridgeDigest, now: Timestamp) -> ProcessResult<BridgePreviewRecord> {
        let dir = match existing_namespace(self.store, BRIDGE_PREVIEW_NAMESPACE) {
            Ok(Some(dir)) => dir,
            Ok(None) => return unavailable(PREVIEW_UNAVAILABLE),
            Err(fault) => return process_fault(fault),
        };
        let _lock = match acquire_lock(&dir) {
            Ok(lock) => lock,
            Err(fault) => return process_fault(fault),
        };
        let record = match read_preview(&dir, digest) {
            Ok(Some(record)) => record,
            Ok(None) => return unavailable(PREVIEW_UNAVAILABLE),
            Err(fault) => return process_fault(fault),
        };
        if now < record.issued_at() {
            return refused(SafeErrorCode::ContractViolation, PREVIEW_BACKWARDS);
        }
        if now >= record.expires_at() {
            if matches!(
                record.state(),
                BridgePreviewState::Unknown { .. }
                    | BridgePreviewState::Superseded { .. }
                    | BridgePreviewState::Stale { .. }
            ) {
                return ProcessResult::Completed(record);
            }
            remove_file(&dir, &preview_file_name(digest));
            return refused(SafeErrorCode::ContractViolation, PREVIEW_EXPIRED);
        }
        ProcessResult::Completed(record)
    }

    /// CAS-transition an available record to claimed at the Host-injected
    /// time. Only one cross-process caller can succeed; the lock is held while
    /// the expiry and revision are rechecked.
    pub fn claim(
        &self,
        digest: BridgeDigest,
        expected_revision: Revision,
        now: Timestamp,
    ) -> ProcessResult<BridgePreviewRecord> {
        self.apply_proposed(digest, expected_revision, now, |current| {
            let Some(current) = current else {
                return Err(unavailable_error());
            };
            let next_revision = next_revision(current.revision())?;
            rebuild(
                current,
                next_revision,
                BridgePreviewState::Claimed { claimed_at: now },
            )
        })
    }

    /// CAS-record a verified/frozen/submitted signature progress state. A
    /// signature is first recorded only after local verification; later
    /// states must preserve the same chain-bound signature bytes.
    pub fn record_signature(
        &self,
        digest: BridgeDigest,
        expected_revision: Revision,
        signature: BridgeSignature,
        stage: BridgePreviewSignatureStage,
        now: Timestamp,
    ) -> ProcessResult<BridgePreviewRecord> {
        self.apply_proposed(digest, expected_revision, now, |current| {
            let Some(current) = current else {
                return Err(unavailable_error());
            };
            let next_revision = next_revision(current.revision())?;
            let state = match stage {
                BridgePreviewSignatureStage::SignedVerified => BridgePreviewState::SignedVerified {
                    signature,
                    signed_at: now,
                },
                BridgePreviewSignatureStage::Frozen => BridgePreviewState::Frozen {
                    signature,
                    frozen_at: now,
                },
                BridgePreviewSignatureStage::Submitted => BridgePreviewState::Submitted {
                    signature,
                    submitted_at: now,
                },
            };
            rebuild(current, next_revision, state)
        })
    }

    /// CAS-record a terminal outcome. Failed and unknown outcomes inherit the
    /// current queryable signature when one exists; confirmation requires a
    /// previously submitted signature and a chain-bound transaction identity.
    pub fn outcome(
        &self,
        digest: BridgeDigest,
        expected_revision: Revision,
        outcome: BridgePreviewOutcome,
        now: Timestamp,
    ) -> ProcessResult<BridgePreviewRecord> {
        self.apply_proposed(digest, expected_revision, now, |current| {
            let Some(current) = current else {
                return Err(unavailable_error());
            };
            let next_revision = next_revision(current.revision())?;
            let existing_signature = state_signature(current.state());
            let state = match outcome {
                BridgePreviewOutcome::Confirmed { tx } => {
                    let Some(signature) = existing_signature else {
                        return Err(invalid_transition());
                    };
                    BridgePreviewState::Confirmed {
                        signature,
                        tx,
                        confirmed_at: now,
                    }
                }
                BridgePreviewOutcome::Failed => BridgePreviewState::Failed {
                    signature: existing_signature,
                    failed_at: now,
                },
                BridgePreviewOutcome::Unknown => BridgePreviewState::Unknown {
                    signature: existing_signature,
                    observed_at: now,
                },
            };
            rebuild(current, next_revision, state)
        })
    }

    fn apply_proposed<F>(
        &self,
        digest: BridgeDigest,
        expected_revision: Revision,
        now: Timestamp,
        prepare: F,
    ) -> ProcessResult<BridgePreviewRecord>
    where
        F: FnOnce(Option<&BridgePreviewRecord>) -> Result<BridgePreviewRecord, SafeError>,
    {
        let dir = match ensure_namespace(self.store, BRIDGE_PREVIEW_NAMESPACE) {
            Ok(dir) => dir,
            Err(fault) => return process_write_setup_fault(fault),
        };
        let _lock = match acquire_lock(&dir) {
            Ok(lock) => lock,
            Err(fault) => return process_write_setup_fault(fault),
        };
        let current = match read_preview(&dir, digest) {
            Ok(current) => current,
            Err(fault) => return process_fault(fault),
        };
        let proposed = match prepare(current.as_ref()) {
            Ok(proposed) => proposed,
            Err(error) if error.code == SafeErrorCode::SettingUnreadable => {
                return ProcessResult::Unavailable(error);
            }
            Err(error) => return ProcessResult::Refused(error),
        };
        let next = match validate_change(current.as_ref(), proposed, digest, expected_revision, now)
        {
            Ok(next) => next,
            Err(error) => return ProcessResult::Refused(error),
        };
        let bytes = match encode_preview(&next) {
            Ok(bytes) => bytes,
            Err(error) => return ProcessResult::Refused(error),
        };
        let create_only = current.is_none();
        match write_atomic(
            &dir,
            &preview_file_name(digest),
            &digest.to_hex(),
            &bytes,
            create_only,
            MAX_PREVIEW_FILE_BYTES,
        ) {
            Ok(()) => ProcessResult::Completed(next),
            Err(WriteFault::Exists) => refused(SafeErrorCode::WriteConflict, PREVIEW_EXISTS),
            Err(WriteFault::NotPersisted) => ProcessResult::Failed(SafeError::new(
                SafeErrorCode::WriteNotSubmitted,
                PREVIEW_NOT_PERSISTED,
            )),
            Err(WriteFault::Uncertain) => ProcessResult::Unavailable(SafeError::new(
                SafeErrorCode::WriteUncertain,
                PREVIEW_UNCERTAIN,
            )),
        }
    }
}

fn unavailable(message: &'static str) -> ProcessResult<BridgePreviewRecord> {
    ProcessResult::Unavailable(SafeError::new(SafeErrorCode::SettingUnreadable, message))
}

fn unavailable_error() -> SafeError {
    SafeError::new(SafeErrorCode::SettingUnreadable, PREVIEW_UNAVAILABLE)
}

fn refused(code: SafeErrorCode, message: &'static str) -> ProcessResult<BridgePreviewRecord> {
    ProcessResult::Refused(SafeError::new(code, message))
}

fn invalid_transition() -> SafeError {
    SafeError::new(SafeErrorCode::ContractViolation, PREVIEW_INVALID_TRANSITION)
}

fn invalid_record() -> SafeError {
    SafeError::new(SafeErrorCode::ContractViolation, PREVIEW_INVALID_RECORD)
}

fn next_revision(current: Revision) -> Result<Revision, SafeError> {
    if current.get() == u64::MAX {
        return Err(invalid_record());
    }
    Ok(current.next())
}

fn preview_file_name(digest: BridgeDigest) -> String {
    format!("{}.json", digest.to_hex())
}

#[allow(dead_code)]
fn preview_file_path(dir: &Path, digest: BridgeDigest) -> PathBuf {
    dir.join(preview_file_name(digest))
}

fn rebuild(
    current: &BridgePreviewRecord,
    revision: Revision,
    state: BridgePreviewState,
) -> Result<BridgePreviewRecord, SafeError> {
    BridgePreviewRecord::new(
        current.digest(),
        current.transfer_id().clone(),
        current.source_request_id().clone(),
        current.step(),
        current.route(),
        current.amount(),
        current.mode(),
        current.fee_bound(),
        current.recipient().clone(),
        current.message_id(),
        current.canonical_payload().to_vec(),
        current.nonce().to_string(),
        current.issued_at(),
        current.expires_at(),
        revision,
        state,
    )
    .map_err(|_| invalid_record())
}

fn encode_preview(record: &BridgePreviewRecord) -> Result<Vec<u8>, SafeError> {
    let mut bytes = serde_json::to_vec(record).map_err(|_| invalid_record())?;
    bytes.push(b'\n');
    if bytes.len() > MAX_PREVIEW_FILE_BYTES {
        return Err(invalid_record());
    }
    Ok(bytes)
}

fn validate_change(
    current: Option<&BridgePreviewRecord>,
    proposed: BridgePreviewRecord,
    digest: BridgeDigest,
    expected_revision: Revision,
    now: Timestamp,
) -> Result<BridgePreviewRecord, SafeError> {
    if proposed.digest() != digest {
        return Err(invalid_record());
    }
    match current {
        None => {
            if expected_revision != Revision::INITIAL || proposed.revision() != Revision::INITIAL {
                return Err(SafeError::new(
                    SafeErrorCode::WriteConflict,
                    PREVIEW_CONFLICT,
                ));
            }
            if !matches!(proposed.state(), BridgePreviewState::Available) {
                return Err(invalid_record());
            }
            if now < proposed.issued_at() {
                return Err(SafeError::new(
                    SafeErrorCode::ContractViolation,
                    PREVIEW_BACKWARDS,
                ));
            }
            if now >= proposed.expires_at() {
                return Err(SafeError::new(
                    SafeErrorCode::ContractViolation,
                    PREVIEW_EXPIRED,
                ));
            }
            Ok(proposed)
        }
        Some(current) => {
            if expected_revision != current.revision() {
                return Err(SafeError::new(
                    SafeErrorCode::WriteConflict,
                    PREVIEW_CONFLICT,
                ));
            }
            if matches!(proposed.state(), BridgePreviewState::Available) {
                return Err(SafeError::new(SafeErrorCode::WriteConflict, PREVIEW_EXISTS));
            }
            let expected_next = next_revision(current.revision())?;
            if proposed.revision() != expected_next {
                return Err(invalid_record());
            }
            if proposed.digest() != current.digest()
                || proposed.schema_version() != current.schema_version()
                || proposed.transfer_id() != current.transfer_id()
                || proposed.source_request_id() != current.source_request_id()
                || proposed.step() != current.step()
                || proposed.route() != current.route()
                || proposed.amount() != current.amount()
                || proposed.mode() != current.mode()
                || proposed.fee_bound() != current.fee_bound()
                || proposed.recipient() != current.recipient()
                || proposed.message_id() != current.message_id()
                || proposed.canonical_payload() != current.canonical_payload()
                || proposed.nonce() != current.nonce()
                || proposed.issued_at() != current.issued_at()
                || proposed.expires_at() != current.expires_at()
            {
                return Err(invalid_record());
            }
            if now < current.issued_at() {
                return Err(SafeError::new(
                    SafeErrorCode::ContractViolation,
                    PREVIEW_BACKWARDS,
                ));
            }
            if let Some(previous_timestamp) = state_timestamp(current.state()) {
                if now < previous_timestamp {
                    return Err(SafeError::new(
                        SafeErrorCode::ContractViolation,
                        PREVIEW_CLOCK_ORDER,
                    ));
                }
            }
            if matches!(current.state(), BridgePreviewState::Available)
                && matches!(proposed.state(), BridgePreviewState::Claimed { .. })
                && now >= current.expires_at()
            {
                return Err(SafeError::new(
                    SafeErrorCode::ContractViolation,
                    PREVIEW_EXPIRED,
                ));
            }
            validate_transition(current, &proposed, now)?;
            Ok(proposed)
        }
    }
}

fn validate_transition(
    current: &BridgePreviewRecord,
    proposed: &BridgePreviewRecord,
    now: Timestamp,
) -> Result<(), SafeError> {
    let invalid = invalid_transition;
    let current_signature = state_signature(current.state());
    match (current.state(), proposed.state()) {
        (BridgePreviewState::Available, BridgePreviewState::Superseded { superseded_at }) => {
            if *superseded_at != now {
                return Err(invalid());
            }
            Ok(())
        }
        (BridgePreviewState::Available, BridgePreviewState::Stale { stale_at }) => {
            if *stale_at != now {
                return Err(invalid());
            }
            Ok(())
        }
        (BridgePreviewState::Available, BridgePreviewState::Claimed { claimed_at }) => {
            if *claimed_at != now || now >= current.expires_at() {
                return Err(invalid());
            }
            Ok(())
        }
        (
            BridgePreviewState::Claimed { .. },
            BridgePreviewState::SignedVerified {
                signature: _,
                signed_at,
            },
        ) => {
            if *signed_at != now {
                return Err(invalid());
            }
            Ok(())
        }
        (
            BridgePreviewState::SignedVerified { signature, .. },
            BridgePreviewState::Frozen {
                signature: next_signature,
                frozen_at,
            },
        ) => {
            if *frozen_at != now || next_signature != signature {
                return Err(invalid());
            }
            Ok(())
        }
        (
            BridgePreviewState::Frozen { signature, .. },
            BridgePreviewState::Submitted {
                signature: next_signature,
                submitted_at,
            },
        ) => {
            if *submitted_at != now || next_signature != signature {
                return Err(invalid());
            }
            Ok(())
        }
        (
            BridgePreviewState::Submitted { signature, .. },
            BridgePreviewState::Confirmed {
                signature: next_signature,
                tx: _,
                confirmed_at,
            },
        ) => {
            if *confirmed_at != now || next_signature != signature {
                return Err(invalid());
            }
            Ok(())
        }
        (
            BridgePreviewState::Claimed { .. }
            | BridgePreviewState::SignedVerified { .. }
            | BridgePreviewState::Frozen { .. }
            | BridgePreviewState::Submitted { .. },
            BridgePreviewState::Failed {
                signature,
                failed_at,
            },
        ) => {
            if *failed_at != now || *signature != current_signature {
                return Err(invalid());
            }
            Ok(())
        }
        (
            BridgePreviewState::Claimed { .. }
            | BridgePreviewState::SignedVerified { .. }
            | BridgePreviewState::Frozen { .. }
            | BridgePreviewState::Submitted { .. },
            BridgePreviewState::Unknown {
                signature,
                observed_at,
            },
        ) => {
            if *observed_at != now || *signature != current_signature {
                return Err(invalid());
            }
            Ok(())
        }
        _ => Err(invalid()),
    }
}

fn state_signature(state: &BridgePreviewState) -> Option<BridgeSignature> {
    match state {
        BridgePreviewState::Available
        | BridgePreviewState::Superseded { .. }
        | BridgePreviewState::Stale { .. }
        | BridgePreviewState::Claimed { .. } => None,
        BridgePreviewState::SignedVerified { signature, .. }
        | BridgePreviewState::Frozen { signature, .. }
        | BridgePreviewState::Submitted { signature, .. }
        | BridgePreviewState::Confirmed { signature, .. } => Some(signature.clone()),
        BridgePreviewState::Failed { signature, .. }
        | BridgePreviewState::Unknown { signature, .. } => signature.clone(),
    }
}

fn state_timestamp(state: &BridgePreviewState) -> Option<Timestamp> {
    match state {
        BridgePreviewState::Available => None,
        BridgePreviewState::Superseded { superseded_at } => Some(*superseded_at),
        BridgePreviewState::Stale { stale_at } => Some(*stale_at),
        BridgePreviewState::Claimed { claimed_at } => Some(*claimed_at),
        BridgePreviewState::SignedVerified { signed_at, .. } => Some(*signed_at),
        BridgePreviewState::Frozen { frozen_at, .. } => Some(*frozen_at),
        BridgePreviewState::Submitted { submitted_at, .. } => Some(*submitted_at),
        BridgePreviewState::Confirmed { confirmed_at, .. } => Some(*confirmed_at),
        BridgePreviewState::Failed { failed_at, .. } => Some(*failed_at),
        BridgePreviewState::Unknown { observed_at, .. } => Some(*observed_at),
    }
}

fn process_fault(fault: FileFault) -> ProcessResult<BridgePreviewRecord> {
    match fault {
        FileFault::Unreadable => unavailable(PREVIEW_UNREADABLE),
        FileFault::Corrupt => refused(SafeErrorCode::SettingCorrupt, PREVIEW_CORRUPT),
        FileFault::InvalidVersion => refused(
            SafeErrorCode::SettingInvalidVersion,
            PREVIEW_INVALID_VERSION,
        ),
        FileFault::Insecure => refused(SafeErrorCode::SettingCorrupt, PREVIEW_INSECURE),
    }
}

fn process_write_setup_fault(fault: FileFault) -> ProcessResult<BridgePreviewRecord> {
    match fault {
        FileFault::Corrupt | FileFault::InvalidVersion | FileFault::Insecure => {
            process_fault(fault)
        }
        FileFault::Unreadable => ProcessResult::Failed(SafeError::new(
            SafeErrorCode::WriteNotSubmitted,
            PREVIEW_NOT_PERSISTED,
        )),
    }
}

/// Classification of the current preview record for a step pointer
/// replacement decision. The preview lock is held while the record is read,
/// expiry is reclaimed for non-history states, and every condition is judged
/// inside the store lock.
pub(crate) enum PreviewSupersedeLookup {
    Replaceable,
    AlreadyClaimed,
    Missing,
    Expired,
    Backwards,
    Fault(FileFault),
}

/// Read the current step preview under its namespace lock for a supersede
/// compare. Available, Superseded, Stale and Failed previews are replaceable;
/// claimed, signed, frozen, submitted, confirmed and unknown previews are not.
pub(crate) fn lookup_preview_for_supersede(
    store: &LocalStore,
    digest: BridgeDigest,
    now: Timestamp,
) -> PreviewSupersedeLookup {
    let dir = match existing_namespace(store, BRIDGE_PREVIEW_NAMESPACE) {
        Ok(Some(dir)) => dir,
        Ok(None) => return PreviewSupersedeLookup::Missing,
        Err(fault) => return PreviewSupersedeLookup::Fault(fault),
    };
    let _lock = match acquire_lock(&dir) {
        Ok(lock) => lock,
        Err(fault) => return PreviewSupersedeLookup::Fault(fault),
    };
    let record = match read_preview(&dir, digest) {
        Ok(Some(record)) => record,
        Ok(None) => return PreviewSupersedeLookup::Missing,
        Err(fault) => return PreviewSupersedeLookup::Fault(fault),
    };
    if now < record.issued_at() {
        return PreviewSupersedeLookup::Backwards;
    }
    if now >= record.expires_at() {
        if matches!(record.state(), BridgePreviewState::Unknown { .. }) {
            return PreviewSupersedeLookup::AlreadyClaimed;
        }
        if matches!(
            record.state(),
            BridgePreviewState::Superseded { .. } | BridgePreviewState::Stale { .. }
        ) {
            return PreviewSupersedeLookup::Replaceable;
        }
        remove_file(&dir, &preview_file_name(digest));
        return PreviewSupersedeLookup::Expired;
    }
    match record.state() {
        BridgePreviewState::Available
        | BridgePreviewState::Superseded { .. }
        | BridgePreviewState::Stale { .. }
        | BridgePreviewState::Failed { .. } => PreviewSupersedeLookup::Replaceable,
        BridgePreviewState::Claimed { .. }
        | BridgePreviewState::SignedVerified { .. }
        | BridgePreviewState::Frozen { .. }
        | BridgePreviewState::Submitted { .. }
        | BridgePreviewState::Confirmed { .. }
        | BridgePreviewState::Unknown { .. } => PreviewSupersedeLookup::AlreadyClaimed,
    }
}

/// Mark an available step preview as superseded under its namespace lock.
/// Non-available previews are left untouched (no-op), preserving immutable
/// content and history. Used by the single SupersedeStepPreview operation for
/// old-preview supersede and record-CAS compensation.
pub(crate) fn supersede_preview_record(
    store: &LocalStore,
    digest: BridgeDigest,
    now: Timestamp,
) -> ProcessResult<BridgePreviewRecord> {
    let dir = match ensure_namespace(store, BRIDGE_PREVIEW_NAMESPACE) {
        Ok(dir) => dir,
        Err(fault) => return process_write_setup_fault(fault),
    };
    let _lock = match acquire_lock(&dir) {
        Ok(lock) => lock,
        Err(fault) => return process_write_setup_fault(fault),
    };
    let current = match read_preview(&dir, digest) {
        Ok(Some(current)) => current,
        Ok(None) => return unavailable(PREVIEW_UNAVAILABLE),
        Err(fault) => return process_fault(fault),
    };
    if !matches!(current.state(), BridgePreviewState::Available) {
        return ProcessResult::Completed(current);
    }
    let next = match next_revision(current.revision())
        .and_then(|revision| {
            rebuild(
                &current,
                revision,
                BridgePreviewState::Superseded {
                    superseded_at: now,
                },
            )
        })
        .and_then(|proposed| {
            validate_change(
                Some(&current),
                proposed,
                digest,
                current.revision(),
                now,
            )
        }) {
        Ok(next) => next,
        Err(error) => return ProcessResult::Refused(error),
    };
    let bytes = match encode_preview(&next) {
        Ok(bytes) => bytes,
        Err(error) => return ProcessResult::Refused(error),
    };
    match write_atomic(
        &dir,
        &preview_file_name(digest),
        &digest.to_hex(),
        &bytes,
        false,
        MAX_PREVIEW_FILE_BYTES,
    ) {
        Ok(()) => ProcessResult::Completed(next),
        Err(WriteFault::Exists) => refused(SafeErrorCode::WriteConflict, PREVIEW_EXISTS),
        Err(WriteFault::NotPersisted) => ProcessResult::Failed(SafeError::new(
            SafeErrorCode::WriteNotSubmitted,
            PREVIEW_NOT_PERSISTED,
        )),
        Err(WriteFault::Uncertain) => ProcessResult::Unavailable(SafeError::new(
            SafeErrorCode::WriteUncertain,
            PREVIEW_UNCERTAIN,
        )),
    }
}

/// Read one immutable preview record without changing its namespace. The
/// transfer-record CAS layer uses this only to verify the pointer target's
/// checked facts relation and that the previous preview has not been claimed,
/// signed or broadcast.
pub(crate) fn load_preview_snapshot(
    store: &LocalStore,
    digest: BridgeDigest,
) -> Result<Option<BridgePreviewRecord>, FileFault> {
    let dir = match existing_namespace(store, BRIDGE_PREVIEW_NAMESPACE)? {
        Some(dir) => dir,
        None => return Ok(None),
    };
    read_preview(&dir, digest)
}

fn read_preview(
    dir: &Path,
    digest: BridgeDigest,
) -> Result<Option<BridgePreviewRecord>, FileFault> {
    let bytes = match read_file(dir, &preview_file_name(digest), MAX_PREVIEW_FILE_BYTES)? {
        Some(bytes) => bytes,
        None => return Ok(None),
    };
    decode_preview(digest, &bytes).map(Some)
}

fn decode_preview(digest: BridgeDigest, bytes: &[u8]) -> Result<BridgePreviewRecord, FileFault> {
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| FileFault::Corrupt)?;
    let version = value
        .get("schemaVersion")
        .and_then(|value| value.as_str())
        .ok_or(FileFault::Corrupt)?;
    if version != BRIDGE_PREVIEW_SCHEMA_VERSION {
        return Err(FileFault::InvalidVersion);
    }
    let digest_text = value
        .get("digest")
        .and_then(|value| value.as_str())
        .ok_or(FileFault::Corrupt)?;
    if digest_text != digest.to_hex() {
        return Err(FileFault::Corrupt);
    }
    let record: BridgePreviewRecord =
        serde_json::from_value(value).map_err(|_| FileFault::Corrupt)?;
    if record.schema_version().as_str() != BRIDGE_PREVIEW_SCHEMA_VERSION {
        return Err(FileFault::InvalidVersion);
    }
    if record.digest() != digest {
        return Err(FileFault::Corrupt);
    }
    if record.canonical_payload().is_empty()
        || record.canonical_payload().len() > MAX_BRIDGE_PREVIEW_PAYLOAD_BYTES
    {
        return Err(FileFault::Corrupt);
    }
    if let Some(timestamp) = state_timestamp(record.state()) {
        if timestamp < record.issued_at() {
            return Err(FileFault::Corrupt);
        }
    }
    Ok(record)
}
