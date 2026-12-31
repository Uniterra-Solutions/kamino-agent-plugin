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
    BridgePreviewState, BridgeSignature, BridgeTransactionIdentity, BridgeTransferRecord,
    BridgeWriteStep, MAX_BRIDGE_PREVIEW_PAYLOAD_BYTES,
};
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::shapes::{Revision, SafeError, SafeErrorCode, Timestamp};

use crate::LocalStore;
use crate::bridge::{PreviewClaimRecordFault, judge_preview_claim_record};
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
const PREVIEW_STALE_POINTER: &str = "bridge preview pointer is stale";
const PREVIEW_POINTER_MISMATCH: &str = "bridge preview does not match the transfer record";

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

/// Host-exclusive one-step bridge preview task: create and load the
/// immutable preview record; signature progress and terminal closing are
/// answered only by their dedicated store operations.
pub struct BridgePreviewTask<'a> {
    store: &'a LocalStore,
}

impl<'a> BridgePreviewTask<'a> {
    pub fn new(store: &'a LocalStore) -> Self {
        Self { store }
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
        match apply_preview_change(self.store, digest, expected_revision, now, prepare) {
            Ok(record) => ProcessResult::Completed(record),
            Err(PreviewApplyError::Change(fault)) => ProcessResult::Refused(fault.error()),
            Err(PreviewApplyError::Process(result)) => result,
        }
    }
}

uniclaviger_kernel::machine! {
    /// RecordStepSignature operation machine: CompareAppend -> Recorded /
    /// RevisionConflict / IllegalTransition. One locked compare-append CAS
    /// records the next verified signature progress state at the Host-injected
    /// time while preserving the preview's immutable fields and signature
    /// consistency. Every event maps to a declared terminal and there are no
    /// open states.
    pub record_step_signature_flow {
        initial: CompareAppend;
        states { CompareAppend }
        terminal { Recorded, RevisionConflict, IllegalTransition }
        events { Recorded, RevisionConflict, IllegalTransition }
        open {}
        transitions {
            CompareAppend {
                Recorded => Recorded,
                RevisionConflict => RevisionConflict,
                IllegalTransition => IllegalTransition,
            }
        }
    }
}

/// Typed answer of the single RecordStepSignature operation. `Recorded`
/// carries the stored preview record; `RevisionConflict` and
/// `IllegalTransition` carry the unchanged safe error classification for the
/// revision CAS conflict and the remaining signature-progress refusal
/// conditions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordStepSignatureOutcome {
    Recorded(BridgePreviewRecord),
    RevisionConflict(SafeError),
    IllegalTransition(SafeError),
}

impl RecordStepSignatureOutcome {
    pub fn terminal_state(&self) -> record_step_signature_flow::State {
        match self {
            Self::Recorded(_) => record_step_signature_flow::State::Recorded,
            Self::RevisionConflict(_) => record_step_signature_flow::State::RevisionConflict,
            Self::IllegalTransition(_) => record_step_signature_flow::State::IllegalTransition,
        }
    }

    pub fn process_result(&self) -> ProcessResult<BridgePreviewRecord> {
        match self {
            Self::Recorded(record) => ProcessResult::Completed(record.clone()),
            Self::RevisionConflict(error) => ProcessResult::Refused(error.clone()),
            Self::IllegalTransition(error) => classify_claim_error(error.clone()),
        }
    }
}

/// The single RecordStepSignature operation entry. A signature is first
/// recorded only after local verification; later stages must preserve the
/// same chain-bound signature bytes and the preview's immutable fields.
pub struct RecordStepSignatureTask<'a> {
    store: &'a LocalStore,
}

impl<'a> RecordStepSignatureTask<'a> {
    pub fn new(store: &'a LocalStore) -> Self {
        Self { store }
    }

    /// Execute one RecordStepSignature operation through its declared state
    /// machine.
    pub fn record(
        &self,
        digest: BridgeDigest,
        expected_revision: Revision,
        signature: BridgeSignature,
        stage: BridgePreviewSignatureStage,
        now: Timestamp,
    ) -> RecordStepSignatureOutcome {
        use record_step_signature_flow::{Event, State};
        let outcome = self.record_outcome(digest, expected_revision, signature, stage, now);
        let terminal = outcome.terminal_state();
        let event = match terminal {
            State::Recorded => Event::Recorded,
            State::RevisionConflict => Event::RevisionConflict,
            State::IllegalTransition => Event::IllegalTransition,
            State::CompareAppend => unreachable!("record operation must terminate"),
        };
        let reached = State::CompareAppend
            .step(event)
            .expect("declared record cell");
        debug_assert_eq!(reached, terminal);
        outcome
    }

    fn record_outcome(
        &self,
        digest: BridgeDigest,
        expected_revision: Revision,
        signature: BridgeSignature,
        stage: BridgePreviewSignatureStage,
        now: Timestamp,
    ) -> RecordStepSignatureOutcome {
        let applied = apply_preview_change(self.store, digest, expected_revision, now, |current| {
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
        });
        match applied {
            Ok(record) => RecordStepSignatureOutcome::Recorded(record),
            Err(PreviewApplyError::Change(PreviewChangeFault::Conflict)) => {
                RecordStepSignatureOutcome::RevisionConflict(
                    PreviewChangeFault::Conflict.error(),
                )
            }
            Err(PreviewApplyError::Change(fault)) => {
                RecordStepSignatureOutcome::IllegalTransition(fault.error())
            }
            Err(PreviewApplyError::Process(ProcessResult::Completed(_))) => {
                unreachable!("process failure cannot be completed")
            }
            Err(PreviewApplyError::Process(
                ProcessResult::Refused(error)
                | ProcessResult::Unavailable(error)
                | ProcessResult::Failed(error),
            )) => RecordStepSignatureOutcome::IllegalTransition(error),
        }
    }
}

uniclaviger_kernel::machine! {
    /// CloseStepPreview operation machine: CompareClose -> Closed /
    /// RevisionConflict / IllegalTransition. One locked compare-close CAS
    /// records a terminal outcome at the Host-injected time while preserving
    /// the preview's immutable fields, queryable signature and terminal-state
    /// history. Every event maps to a declared terminal and there are no open
    /// states.
    pub close_step_preview_flow {
        initial: CompareClose;
        states { CompareClose }
        terminal { Closed, RevisionConflict, IllegalTransition }
        events { Closed, RevisionConflict, IllegalTransition }
        open {}
        transitions {
            CompareClose {
                Closed => Closed,
                RevisionConflict => RevisionConflict,
                IllegalTransition => IllegalTransition,
            }
        }
    }
}

/// Typed answer of the single CloseStepPreview operation. `Closed` carries the
/// stored preview record; `RevisionConflict` and `IllegalTransition` carry the
/// unchanged safe error classification for the revision CAS conflict and the
/// remaining terminal-transition refusal conditions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CloseStepPreviewOutcome {
    Closed(BridgePreviewRecord),
    RevisionConflict(SafeError),
    IllegalTransition(SafeError),
}

impl CloseStepPreviewOutcome {
    pub fn terminal_state(&self) -> close_step_preview_flow::State {
        match self {
            Self::Closed(_) => close_step_preview_flow::State::Closed,
            Self::RevisionConflict(_) => close_step_preview_flow::State::RevisionConflict,
            Self::IllegalTransition(_) => close_step_preview_flow::State::IllegalTransition,
        }
    }

    pub fn process_result(&self) -> ProcessResult<BridgePreviewRecord> {
        match self {
            Self::Closed(record) => ProcessResult::Completed(record.clone()),
            Self::RevisionConflict(error) => ProcessResult::Refused(error.clone()),
            Self::IllegalTransition(error) => classify_claim_error(error.clone()),
        }
    }
}

/// The single CloseStepPreview operation entry. The Host injects the expected
/// revision and timestamp; the store alone decides the closed,
/// revision-conflict and illegal-transition outcomes under one lock and CAS.
pub struct CloseStepPreviewTask<'a> {
    store: &'a LocalStore,
}

impl<'a> CloseStepPreviewTask<'a> {
    pub fn new(store: &'a LocalStore) -> Self {
        Self { store }
    }

    /// Execute one CloseStepPreview operation through its declared state
    /// machine.
    pub fn close(
        &self,
        digest: BridgeDigest,
        expected_revision: Revision,
        outcome: BridgePreviewOutcome,
        now: Timestamp,
    ) -> CloseStepPreviewOutcome {
        use close_step_preview_flow::{Event, State};
        let closed = self.close_outcome(digest, expected_revision, outcome, now);
        let terminal = closed.terminal_state();
        let event = match terminal {
            State::Closed => Event::Closed,
            State::RevisionConflict => Event::RevisionConflict,
            State::IllegalTransition => Event::IllegalTransition,
            State::CompareClose => unreachable!("close operation must terminate"),
        };
        let reached = State::CompareClose
            .step(event)
            .expect("declared close cell");
        debug_assert_eq!(reached, terminal);
        closed
    }

    fn close_outcome(
        &self,
        digest: BridgeDigest,
        expected_revision: Revision,
        outcome: BridgePreviewOutcome,
        now: Timestamp,
    ) -> CloseStepPreviewOutcome {
        let applied = apply_preview_change(self.store, digest, expected_revision, now, |current| {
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
        });
        match applied {
            Ok(record) => CloseStepPreviewOutcome::Closed(record),
            Err(PreviewApplyError::Change(PreviewChangeFault::Conflict)) => {
                CloseStepPreviewOutcome::RevisionConflict(
                    PreviewChangeFault::Conflict.error(),
                )
            }
            Err(PreviewApplyError::Change(fault)) => {
                CloseStepPreviewOutcome::IllegalTransition(fault.error())
            }
            Err(PreviewApplyError::Process(ProcessResult::Completed(_))) => {
                unreachable!("process failure cannot be completed")
            }
            Err(PreviewApplyError::Process(
                ProcessResult::Refused(error)
                | ProcessResult::Unavailable(error)
                | ProcessResult::Failed(error),
            )) => CloseStepPreviewOutcome::IllegalTransition(error),
        }
    }
}

uniclaviger_kernel::machine! {
    /// ClaimStepPreview operation machine: CompareClaim -> Claimed /
    /// AlreadyClaimed / ExpiredAtClaim / StalePointer / PointerMismatch /
    /// RevisionConflict / IllegalTransition. One locked compare-claim CAS
    /// transitions an available record to claimed at the Host-injected time;
    /// only one cross-process caller can win. Every event maps to a declared
    /// terminal and there are no open states.
    pub claim_step_preview_flow {
        initial: CompareClaim;
        states { CompareClaim }
        terminal {
            Claimed, AlreadyClaimed, ExpiredAtClaim, StalePointer,
            PointerMismatch, RevisionConflict, IllegalTransition,
        }
        events {
            Claimed, AlreadyClaimed, ExpiredAtClaim, StalePointer,
            PointerMismatch, RevisionConflict, IllegalTransition,
        }
        open {}
        transitions {
            CompareClaim {
                Claimed => Claimed,
                AlreadyClaimed => AlreadyClaimed,
                ExpiredAtClaim => ExpiredAtClaim,
                StalePointer => StalePointer,
                PointerMismatch => PointerMismatch,
                RevisionConflict => RevisionConflict,
                IllegalTransition => IllegalTransition,
            }
        }
    }
}

/// Typed answer of the single ClaimStepPreview operation. `Claimed` carries
/// the stored claimed preview record; `AlreadyClaimed`, `ExpiredAtClaim`,
/// `StalePointer`, `PointerMismatch`, `RevisionConflict` and
/// `IllegalTransition` carry the unchanged safe error classification for the
/// repeated claim, expiry/clock window, stale record pointer, record binding
/// mismatch, revision CAS conflict and remaining lock-in conditions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimStepPreviewOutcome {
    Claimed(BridgePreviewRecord),
    AlreadyClaimed(SafeError),
    ExpiredAtClaim(SafeError),
    StalePointer(SafeError),
    PointerMismatch(SafeError),
    RevisionConflict(SafeError),
    IllegalTransition(SafeError),
}

impl ClaimStepPreviewOutcome {
    pub fn terminal_state(&self) -> claim_step_preview_flow::State {
        match self {
            Self::Claimed(_) => claim_step_preview_flow::State::Claimed,
            Self::AlreadyClaimed(_) => claim_step_preview_flow::State::AlreadyClaimed,
            Self::ExpiredAtClaim(_) => claim_step_preview_flow::State::ExpiredAtClaim,
            Self::StalePointer(_) => claim_step_preview_flow::State::StalePointer,
            Self::PointerMismatch(_) => claim_step_preview_flow::State::PointerMismatch,
            Self::RevisionConflict(_) => claim_step_preview_flow::State::RevisionConflict,
            Self::IllegalTransition(_) => claim_step_preview_flow::State::IllegalTransition,
        }
    }

    pub fn error(&self) -> Option<&SafeError> {
        match self {
            Self::Claimed(_) => None,
            Self::AlreadyClaimed(error)
            | Self::ExpiredAtClaim(error)
            | Self::StalePointer(error)
            | Self::PointerMismatch(error)
            | Self::RevisionConflict(error)
            | Self::IllegalTransition(error) => Some(error),
        }
    }

    pub fn process_result(&self) -> ProcessResult<BridgePreviewRecord> {
        match self {
            Self::Claimed(record) => ProcessResult::Completed(record.clone()),
            Self::AlreadyClaimed(error)
            | Self::ExpiredAtClaim(error)
            | Self::StalePointer(error)
            | Self::PointerMismatch(error)
            | Self::RevisionConflict(error) => ProcessResult::Refused(error.clone()),
            Self::IllegalTransition(error) => classify_claim_error(error.clone()),
        }
    }
}

fn classify_claim_error(error: SafeError) -> ProcessResult<BridgePreviewRecord> {
    match error.code {
        SafeErrorCode::WriteNotSubmitted => ProcessResult::Failed(error),
        SafeErrorCode::SettingUnreadable | SafeErrorCode::WriteUncertain => {
            ProcessResult::Unavailable(error)
        }
        _ => ProcessResult::Refused(error),
    }
}

/// The single ClaimStepPreview operation entry. The store owns the locked
/// compare-claim CAS, expiry/revision/state checks and the record pointer and
/// binding comparison; the Host injects the record snapshot, expected preview
/// revision and timestamp.
pub struct ClaimStepPreviewTask<'a> {
    store: &'a LocalStore,
}

impl<'a> ClaimStepPreviewTask<'a> {
    pub fn new(store: &'a LocalStore) -> Self {
        Self { store }
    }

    /// Execute one ClaimStepPreview operation through its declared state
    /// machine.
    pub fn claim(
        &self,
        record: &BridgeTransferRecord,
        step: BridgeWriteStep,
        digest: BridgeDigest,
        expected_revision: Revision,
        now: Timestamp,
    ) -> ClaimStepPreviewOutcome {
        let outcome = self.claim_outcome(record, step, digest, expected_revision, now);
        let terminal = outcome.terminal_state();
        let event = match terminal {
            claim_step_preview_flow::State::Claimed => claim_step_preview_flow::Event::Claimed,
            claim_step_preview_flow::State::AlreadyClaimed => {
                claim_step_preview_flow::Event::AlreadyClaimed
            }
            claim_step_preview_flow::State::ExpiredAtClaim => {
                claim_step_preview_flow::Event::ExpiredAtClaim
            }
            claim_step_preview_flow::State::StalePointer => {
                claim_step_preview_flow::Event::StalePointer
            }
            claim_step_preview_flow::State::PointerMismatch => {
                claim_step_preview_flow::Event::PointerMismatch
            }
            claim_step_preview_flow::State::RevisionConflict => {
                claim_step_preview_flow::Event::RevisionConflict
            }
            claim_step_preview_flow::State::IllegalTransition => {
                claim_step_preview_flow::Event::IllegalTransition
            }
            claim_step_preview_flow::State::CompareClaim => {
                unreachable!("claim operation must terminate")
            }
        };
        let reached = claim_step_preview_flow::State::CompareClaim
            .step(event)
            .expect("declared claim cell");
        debug_assert_eq!(reached, terminal);
        outcome
    }

    fn claim_outcome(
        &self,
        record: &BridgeTransferRecord,
        step: BridgeWriteStep,
        digest: BridgeDigest,
        expected_revision: Revision,
        now: Timestamp,
    ) -> ClaimStepPreviewOutcome {
        let dir = match ensure_namespace(self.store, BRIDGE_PREVIEW_NAMESPACE) {
            Ok(dir) => dir,
            Err(fault) => {
                return ClaimStepPreviewOutcome::IllegalTransition(claim_write_setup_error(
                    fault,
                ));
            }
        };
        let _lock = match acquire_lock(&dir) {
            Ok(lock) => lock,
            Err(fault) => {
                return ClaimStepPreviewOutcome::IllegalTransition(claim_write_setup_error(
                    fault,
                ));
            }
        };
        let current = match read_preview(&dir, digest) {
            Ok(Some(record)) => record,
            Ok(None) => {
                return ClaimStepPreviewOutcome::IllegalTransition(unavailable_error());
            }
            Err(fault) => {
                return ClaimStepPreviewOutcome::IllegalTransition(claim_read_error(fault));
            }
        };
        if expected_revision != current.revision() {
            return ClaimStepPreviewOutcome::RevisionConflict(SafeError::new(
                SafeErrorCode::WriteConflict,
                PREVIEW_CONFLICT,
            ));
        }
        if now < current.issued_at() {
            return ClaimStepPreviewOutcome::ExpiredAtClaim(SafeError::new(
                SafeErrorCode::ContractViolation,
                PREVIEW_BACKWARDS,
            ));
        }
        if let Some(previous) = state_timestamp(current.state()) {
            if now < previous {
                return ClaimStepPreviewOutcome::ExpiredAtClaim(SafeError::new(
                    SafeErrorCode::ContractViolation,
                    PREVIEW_CLOCK_ORDER,
                ));
            }
        }
        match current.state() {
            BridgePreviewState::Available => {
                if now >= current.expires_at() {
                    return ClaimStepPreviewOutcome::ExpiredAtClaim(SafeError::new(
                        SafeErrorCode::ContractViolation,
                        PREVIEW_EXPIRED,
                    ));
                }
                match judge_preview_claim_record(record, step, &current, digest) {
                    Ok(()) => {}
                    Err(PreviewClaimRecordFault::StalePointer) => {
                        return ClaimStepPreviewOutcome::StalePointer(SafeError::new(
                            SafeErrorCode::ContractViolation,
                            PREVIEW_STALE_POINTER,
                        ));
                    }
                    Err(PreviewClaimRecordFault::PointerMismatch) => {
                        return ClaimStepPreviewOutcome::PointerMismatch(SafeError::new(
                            SafeErrorCode::ContractViolation,
                            PREVIEW_POINTER_MISMATCH,
                        ));
                    }
                }
            }
            BridgePreviewState::Superseded { .. } | BridgePreviewState::Stale { .. } => {
                return ClaimStepPreviewOutcome::StalePointer(SafeError::new(
                    SafeErrorCode::ContractViolation,
                    PREVIEW_STALE_POINTER,
                ));
            }
            _ => {
                return ClaimStepPreviewOutcome::AlreadyClaimed(invalid_transition());
            }
        }
        let next = match next_revision(current.revision()).and_then(|revision| {
            rebuild(
                &current,
                revision,
                BridgePreviewState::Claimed { claimed_at: now },
            )
        }) {
            Ok(next) => next,
            Err(error) => return ClaimStepPreviewOutcome::IllegalTransition(error),
        };
        let bytes = match encode_preview(&next) {
            Ok(bytes) => bytes,
            Err(error) => return ClaimStepPreviewOutcome::IllegalTransition(error),
        };
        match write_atomic(
            &dir,
            &preview_file_name(digest),
            &digest.to_hex(),
            &bytes,
            false,
            MAX_PREVIEW_FILE_BYTES,
        ) {
            Ok(()) => ClaimStepPreviewOutcome::Claimed(next),
            Err(WriteFault::Exists) => ClaimStepPreviewOutcome::IllegalTransition(
                SafeError::new(SafeErrorCode::WriteConflict, PREVIEW_EXISTS),
            ),
            Err(WriteFault::NotPersisted) => ClaimStepPreviewOutcome::IllegalTransition(
                SafeError::new(SafeErrorCode::WriteNotSubmitted, PREVIEW_NOT_PERSISTED),
            ),
            Err(WriteFault::Uncertain) => ClaimStepPreviewOutcome::IllegalTransition(
                SafeError::new(SafeErrorCode::WriteUncertain, PREVIEW_UNCERTAIN),
            ),
        }
    }
}

fn claim_read_error(fault: FileFault) -> SafeError {
    match fault {
        FileFault::Unreadable => unavailable_error(),
        FileFault::Corrupt => SafeError::new(SafeErrorCode::SettingCorrupt, PREVIEW_CORRUPT),
        FileFault::InvalidVersion => SafeError::new(
            SafeErrorCode::SettingInvalidVersion,
            PREVIEW_INVALID_VERSION,
        ),
        FileFault::Insecure => SafeError::new(SafeErrorCode::SettingCorrupt, PREVIEW_INSECURE),
    }
}

fn claim_write_setup_error(fault: FileFault) -> SafeError {
    match fault {
        FileFault::Corrupt | FileFault::InvalidVersion | FileFault::Insecure => {
            claim_read_error(fault)
        }
        FileFault::Unreadable => SafeError::new(
            SafeErrorCode::WriteNotSubmitted,
            PREVIEW_NOT_PERSISTED,
        ),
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

#[derive(Clone, Copy)]
enum PreviewChangeFault {
    InvalidRecord,
    Conflict,
    Exists,
    Backwards,
    Expired,
    ClockOrder,
    InvalidTransition,
}

impl PreviewChangeFault {
    fn error(self) -> SafeError {
        match self {
            Self::InvalidRecord => invalid_record(),
            Self::Conflict => SafeError::new(SafeErrorCode::WriteConflict, PREVIEW_CONFLICT),
            Self::Exists => SafeError::new(SafeErrorCode::WriteConflict, PREVIEW_EXISTS),
            Self::Backwards => {
                SafeError::new(SafeErrorCode::ContractViolation, PREVIEW_BACKWARDS)
            }
            Self::Expired => SafeError::new(SafeErrorCode::ContractViolation, PREVIEW_EXPIRED),
            Self::ClockOrder => {
                SafeError::new(SafeErrorCode::ContractViolation, PREVIEW_CLOCK_ORDER)
            }
            Self::InvalidTransition => invalid_transition(),
        }
    }
}

enum PreviewApplyError {
    Process(ProcessResult<BridgePreviewRecord>),
    Change(PreviewChangeFault),
}

fn apply_preview_change<F>(
    store: &LocalStore,
    digest: BridgeDigest,
    expected_revision: Revision,
    now: Timestamp,
    prepare: F,
) -> Result<BridgePreviewRecord, PreviewApplyError>
where
    F: FnOnce(Option<&BridgePreviewRecord>) -> Result<BridgePreviewRecord, SafeError>,
{
    let dir = match ensure_namespace(store, BRIDGE_PREVIEW_NAMESPACE) {
        Ok(dir) => dir,
        Err(fault) => return Err(PreviewApplyError::Process(process_write_setup_fault(fault))),
    };
    let _lock = match acquire_lock(&dir) {
        Ok(lock) => lock,
        Err(fault) => return Err(PreviewApplyError::Process(process_write_setup_fault(fault))),
    };
    let current = match read_preview(&dir, digest) {
        Ok(current) => current,
        Err(fault) => return Err(PreviewApplyError::Process(process_fault(fault))),
    };
    let proposed = match prepare(current.as_ref()) {
        Ok(proposed) => proposed,
        Err(error) if error.code == SafeErrorCode::SettingUnreadable => {
            return Err(PreviewApplyError::Process(ProcessResult::Unavailable(error)));
        }
        Err(error) => return Err(PreviewApplyError::Process(ProcessResult::Refused(error))),
    };
    let next = match validate_change(current.as_ref(), proposed, digest, expected_revision, now) {
        Ok(next) => next,
        Err(fault) => return Err(PreviewApplyError::Change(fault)),
    };
    let bytes = match encode_preview(&next) {
        Ok(bytes) => bytes,
        Err(error) => return Err(PreviewApplyError::Process(ProcessResult::Refused(error))),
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
        Ok(()) => Ok(next),
        Err(WriteFault::Exists) => Err(PreviewApplyError::Change(PreviewChangeFault::Exists)),
        Err(WriteFault::NotPersisted) => Err(PreviewApplyError::Process(ProcessResult::Failed(
            SafeError::new(SafeErrorCode::WriteNotSubmitted, PREVIEW_NOT_PERSISTED),
        ))),
        Err(WriteFault::Uncertain) => Err(PreviewApplyError::Process(
            ProcessResult::Unavailable(SafeError::new(
                SafeErrorCode::WriteUncertain,
                PREVIEW_UNCERTAIN,
            )),
        )),
    }
}

fn validate_change(
    current: Option<&BridgePreviewRecord>,
    proposed: BridgePreviewRecord,
    digest: BridgeDigest,
    expected_revision: Revision,
    now: Timestamp,
) -> Result<BridgePreviewRecord, PreviewChangeFault> {
    if proposed.digest() != digest {
        return Err(PreviewChangeFault::InvalidRecord);
    }
    match current {
        None => {
            if expected_revision != Revision::INITIAL || proposed.revision() != Revision::INITIAL {
                return Err(PreviewChangeFault::Conflict);
            }
            if !matches!(proposed.state(), BridgePreviewState::Available) {
                return Err(PreviewChangeFault::InvalidRecord);
            }
            if now < proposed.issued_at() {
                return Err(PreviewChangeFault::Backwards);
            }
            if now >= proposed.expires_at() {
                return Err(PreviewChangeFault::Expired);
            }
            Ok(proposed)
        }
        Some(current) => {
            if expected_revision != current.revision() {
                return Err(PreviewChangeFault::Conflict);
            }
            if matches!(proposed.state(), BridgePreviewState::Available) {
                return Err(PreviewChangeFault::Exists);
            }
            let expected_next =
                next_revision(current.revision()).map_err(|_| PreviewChangeFault::InvalidRecord)?;
            if proposed.revision() != expected_next {
                return Err(PreviewChangeFault::InvalidRecord);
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
                return Err(PreviewChangeFault::InvalidRecord);
            }
            if now < current.issued_at() {
                return Err(PreviewChangeFault::Backwards);
            }
            if let Some(previous_timestamp) = state_timestamp(current.state()) {
                if now < previous_timestamp {
                    return Err(PreviewChangeFault::ClockOrder);
                }
            }
            if matches!(current.state(), BridgePreviewState::Available)
                && matches!(proposed.state(), BridgePreviewState::Claimed { .. })
                && now >= current.expires_at()
            {
                return Err(PreviewChangeFault::Expired);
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
) -> Result<(), PreviewChangeFault> {
    let invalid = || PreviewChangeFault::InvalidTransition;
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
        .map_err(|_| PreviewChangeFault::InvalidRecord)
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
        Err(fault) => return ProcessResult::Refused(fault.error()),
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
