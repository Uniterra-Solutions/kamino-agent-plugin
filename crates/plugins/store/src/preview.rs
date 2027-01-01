//! Host-exclusive local v2 position preview record store.
//!
//! Records live in their own namespace under the `LocalStore` root at
//! `position-previews/v2/<digest>.json`, separate from wallet bindings. The
//! managed directories are private (`0700`), records and lock files are
//! owner-only (`0600`), and every mutation runs under a cross-process lock with
//! revision-checked CAS and atomic replacement. Only the public preview record
//! fields, its state and queryable signature are stored; no key material or
//! complete signed transaction is accepted by the shape.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::position::{
    MAX_PREVIEW_PAYLOAD_BYTES, POSITION_PREVIEW_SCHEMA_VERSION, PreviewRecord, PreviewState,
};
use uniclaviger_data::shapes::{Revision, SafeError, SafeErrorCode, Slot, Timestamp};
use uniclaviger_data::write::{ConfirmationDigest, SignatureBytes};

use crate::LocalStore;

const PREVIEW_NAMESPACE: &str = "position-previews";
const PREVIEW_VERSION_NAMESPACE: &str = "v2";
const PREVIEW_LOCK_FILE: &str = ".lock";
const MAX_PREVIEW_FILE_BYTES: usize = 512 * 1024;

const PREVIEW_UNAVAILABLE: &str = "position preview is unavailable";
const PREVIEW_UNREADABLE: &str = "position preview could not be read";
const PREVIEW_CORRUPT: &str = "position preview is corrupt";
const PREVIEW_INVALID_VERSION: &str = "position preview version is not supported";
const PREVIEW_INSECURE: &str = "position preview failed integrity checks";
const PREVIEW_CONFLICT: &str = "position preview revision conflict";
const PREVIEW_EXISTS: &str = "position preview already exists";
const PREVIEW_NOT_PERSISTED: &str = "position preview was not persisted";
const PREVIEW_UNCERTAIN: &str = "position preview write could not be verified";
const PREVIEW_EXPIRED: &str = "position preview has expired";
const PREVIEW_BACKWARDS: &str = "position preview clock is before its issue time";
const PREVIEW_CLOCK_ORDER: &str = "position preview clock moved backwards";
const PREVIEW_INVALID_RECORD: &str = "position preview record is invalid";
const PREVIEW_INVALID_TRANSITION: &str = "position preview state transition is not allowed";

static PREVIEW_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Signature-bearing progress step for a claimed preview record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewSignatureStage {
    SignedVerified,
    Frozen,
    Submitted,
}

/// Terminal outcome recorded for a claimed preview record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewOutcome {
    Confirmed { slot: Slot },
    Failed,
    Unknown,
}

uniclaviger_kernel::machine! {
    /// CreatePositionPreview operation machine: Create -> Created / Exists /
    /// RevisionConflict / IllegalTransition. One locked create-only write
    /// checks the initial revision and immutable bounds, persists atomically
    /// in `position-previews/v2` and verifies the stored bytes. Every event
    /// maps to a declared terminal and there are no open states.
    pub create_position_preview_flow {
        initial: Create;
        states { Create }
        terminal { Created, Exists, RevisionConflict, IllegalTransition }
        events { Created, Exists, RevisionConflict, IllegalTransition }
        open {}
        transitions {
            Create {
                Created => Created,
                Exists => Exists,
                RevisionConflict => RevisionConflict,
                IllegalTransition => IllegalTransition,
            }
        }
    }
}

/// Typed answer of the single CreatePositionPreview operation. `Created`
/// carries the stored record; `Exists`, `RevisionConflict` and
/// `IllegalTransition` carry the unchanged safe error classification for the
/// create-only lock-in conditions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreatePositionPreviewOutcome {
    Created(PreviewRecord),
    Exists(SafeError),
    RevisionConflict(SafeError),
    IllegalTransition(SafeError),
}

impl CreatePositionPreviewOutcome {
    pub fn terminal_state(&self) -> create_position_preview_flow::State {
        match self {
            Self::Created(_) => create_position_preview_flow::State::Created,
            Self::Exists(_) => create_position_preview_flow::State::Exists,
            Self::RevisionConflict(_) => create_position_preview_flow::State::RevisionConflict,
            Self::IllegalTransition(_) => create_position_preview_flow::State::IllegalTransition,
        }
    }

    pub fn process_result(&self) -> ProcessResult<PreviewRecord> {
        match self {
            Self::Created(record) => ProcessResult::Completed(record.clone()),
            Self::Exists(error) | Self::RevisionConflict(error) => {
                ProcessResult::Refused(error.clone())
            }
            Self::IllegalTransition(error) => classify_error(error.clone()),
        }
    }
}

/// The single CreatePositionPreview operation entry. The file is created
/// exclusively in the private `position-previews/v2` namespace and must not
/// already exist; the Host injects the timestamp and initial revision.
pub struct CreatePositionPreviewTask<'a> {
    store: &'a LocalStore,
}

impl<'a> CreatePositionPreviewTask<'a> {
    pub fn new(store: &'a LocalStore) -> Self {
        Self { store }
    }

    /// Execute one CreatePositionPreview operation through its declared
    /// state machine.
    pub fn create(
        &self,
        record: &PreviewRecord,
        expected_revision: Revision,
        now: Timestamp,
    ) -> CreatePositionPreviewOutcome {
        use create_position_preview_flow::{Event, State};
        let proposed = record.clone();
        let applied = apply_proposed_result(
            self.store,
            record.digest(),
            expected_revision,
            now,
            move |_| Ok(proposed),
        );
        let outcome = match applied {
            Ok(created) => CreatePositionPreviewOutcome::Created(created),
            Err(ApplyError::Change(ChangeFault::Exists)) => {
                CreatePositionPreviewOutcome::Exists(ChangeFault::Exists.error())
            }
            Err(ApplyError::Change(ChangeFault::Conflict)) => {
                CreatePositionPreviewOutcome::RevisionConflict(ChangeFault::Conflict.error())
            }
            Err(ApplyError::Change(fault)) => {
                CreatePositionPreviewOutcome::IllegalTransition(fault.error())
            }
            Err(ApplyError::Process(ProcessResult::Completed(_))) => {
                unreachable!("process failure cannot be completed")
            }
            Err(ApplyError::Process(
                ProcessResult::Refused(error)
                | ProcessResult::Unavailable(error)
                | ProcessResult::Failed(error),
            )) => CreatePositionPreviewOutcome::IllegalTransition(error),
        };
        let terminal = outcome.terminal_state();
        let event = match terminal {
            State::Created => Event::Created,
            State::Exists => Event::Exists,
            State::RevisionConflict => Event::RevisionConflict,
            State::IllegalTransition => Event::IllegalTransition,
            State::Create => unreachable!("create operation must terminate"),
        };
        let reached = State::Create.step(event).expect("declared create cell");
        debug_assert_eq!(reached, terminal);
        outcome
    }
}

uniclaviger_kernel::machine! {
    /// LoadPositionPreview operation machine: Read -> Loaded / Missing /
    /// BadVersion / IllegalTransition. One locked read validates the private
    /// namespace, file permissions and record version, rejects backwards or
    /// expired clocks, reclaims expired non-unknown records and keeps unknown
    /// signatures queryable after expiry. Every event maps to a declared
    /// terminal and there are no open states.
    pub load_position_preview_flow {
        initial: Read;
        states { Read }
        terminal { Loaded, Missing, BadVersion, IllegalTransition }
        events { Loaded, Missing, BadVersion, IllegalTransition }
        open {}
        transitions {
            Read {
                Loaded => Loaded,
                Missing => Missing,
                BadVersion => BadVersion,
                IllegalTransition => IllegalTransition,
            }
        }
    }
}

/// Typed reason for a LoadPositionPreview `IllegalTransition` terminal. The
/// owner decides whether the failure is an expired or backwards clock, a
/// corrupt/insecure record or an unreadable file; callers map this typed
/// reason instead of inspecting error message text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadPositionPreviewReason {
    Expired,
    BackwardsClock,
    Corrupt,
    Insecure,
    Unreadable,
}

/// Typed answer of the single LoadPositionPreview operation. `Loaded` carries
/// the record; `Missing`, `BadVersion` and `IllegalTransition` carry the
/// unchanged safe error classification plus the owner-typed reason for
/// illegal transitions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadPositionPreviewOutcome {
    Loaded(PreviewRecord),
    Missing(SafeError),
    BadVersion(SafeError),
    IllegalTransition {
        reason: LoadPositionPreviewReason,
        error: SafeError,
    },
}

impl LoadPositionPreviewOutcome {
    pub fn terminal_state(&self) -> load_position_preview_flow::State {
        match self {
            Self::Loaded(_) => load_position_preview_flow::State::Loaded,
            Self::Missing(_) => load_position_preview_flow::State::Missing,
            Self::BadVersion(_) => load_position_preview_flow::State::BadVersion,
            Self::IllegalTransition { .. } => load_position_preview_flow::State::IllegalTransition,
        }
    }

    pub fn process_result(&self) -> ProcessResult<PreviewRecord> {
        match self {
            Self::Loaded(record) => ProcessResult::Completed(record.clone()),
            Self::Missing(error) => ProcessResult::Unavailable(error.clone()),
            Self::BadVersion(error) => ProcessResult::Refused(error.clone()),
            Self::IllegalTransition { error, .. } => classify_error(error.clone()),
        }
    }
}

/// The single LoadPositionPreview operation entry. The Host injects the
/// timestamp; the store alone decides missing, bad-version, expired,
/// backwards-clock, corrupt, insecure and unreadable outcomes.
pub struct LoadPositionPreviewTask<'a> {
    store: &'a LocalStore,
}

impl<'a> LoadPositionPreviewTask<'a> {
    pub fn new(store: &'a LocalStore) -> Self {
        Self { store }
    }

    /// Execute one LoadPositionPreview operation through its declared state
    /// machine.
    pub fn load(&self, digest: ConfirmationDigest, now: Timestamp) -> LoadPositionPreviewOutcome {
        use load_position_preview_flow::{Event, State};
        let outcome = self.load_outcome(digest, now);
        let terminal = outcome.terminal_state();
        let event = match terminal {
            State::Loaded => Event::Loaded,
            State::Missing => Event::Missing,
            State::BadVersion => Event::BadVersion,
            State::IllegalTransition => Event::IllegalTransition,
            State::Read => unreachable!("load operation must terminate"),
        };
        let reached = State::Read.step(event).expect("declared load cell");
        debug_assert_eq!(reached, terminal);
        outcome
    }

    fn load_outcome(
        &self,
        digest: ConfirmationDigest,
        now: Timestamp,
    ) -> LoadPositionPreviewOutcome {
        let dir = match existing_preview_namespace(self.store) {
            Ok(Some(dir)) => dir,
            Ok(None) => return missing_preview(),
            Err(fault) => return load_fault(fault),
        };
        let _lock = match acquire_preview_lock(&dir) {
            Ok(lock) => lock,
            Err(fault) => return load_fault(fault),
        };
        let record = match read_record(&dir, digest) {
            Ok(Some(record)) => record,
            Ok(None) => return missing_preview(),
            Err(fault) => return load_fault(fault),
        };
        if now < record.issued_at() {
            return illegal_transition(
                LoadPositionPreviewReason::BackwardsClock,
                SafeError::new(SafeErrorCode::ContractViolation, PREVIEW_BACKWARDS),
            );
        }
        if now >= record.expires_at() {
            if matches!(record.state(), PreviewState::Unknown { .. }) {
                return LoadPositionPreviewOutcome::Loaded(record);
            }
            let path = preview_file_path(&digest, &dir);
            let _ = fs::remove_file(path);
            let _ = sync_directory(&dir);
            return illegal_transition(
                LoadPositionPreviewReason::Expired,
                SafeError::new(SafeErrorCode::ContractViolation, PREVIEW_EXPIRED),
            );
        }
        LoadPositionPreviewOutcome::Loaded(record)
    }
}

fn missing_preview() -> LoadPositionPreviewOutcome {
    LoadPositionPreviewOutcome::Missing(SafeError::new(
        SafeErrorCode::SettingUnreadable,
        PREVIEW_UNAVAILABLE,
    ))
}

fn illegal_transition(
    reason: LoadPositionPreviewReason,
    error: SafeError,
) -> LoadPositionPreviewOutcome {
    LoadPositionPreviewOutcome::IllegalTransition { reason, error }
}

fn load_fault(fault: FileFault) -> LoadPositionPreviewOutcome {
    match fault {
        FileFault::InvalidVersion => LoadPositionPreviewOutcome::BadVersion(fault_error(fault)),
        FileFault::Unreadable => {
            illegal_transition(LoadPositionPreviewReason::Unreadable, fault_error(fault))
        }
        FileFault::Corrupt => {
            illegal_transition(LoadPositionPreviewReason::Corrupt, fault_error(fault))
        }
        FileFault::Insecure => {
            illegal_transition(LoadPositionPreviewReason::Insecure, fault_error(fault))
        }
    }
}

fn existing_preview_namespace(store: &LocalStore) -> Result<Option<PathBuf>, FileFault> {
    let preview_root = store.root.join(PREVIEW_NAMESPACE);
    match fs::symlink_metadata(&preview_root) {
        Ok(meta) => validate_private_dir(&meta)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(FileFault::Unreadable),
    }
    let version_root = preview_root.join(PREVIEW_VERSION_NAMESPACE);
    match fs::symlink_metadata(&version_root) {
        Ok(meta) => validate_private_dir(&meta)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(FileFault::Unreadable),
    }
    Ok(Some(version_root))
}

uniclaviger_kernel::machine! {
    /// ClaimPositionPreview operation machine: CompareClaim -> Claimed /
    /// ExpiredAtClaim / RevisionConflict / IllegalTransition. One locked
    /// compare-claim CAS transitions an available record to claimed at the
    /// Host-injected time; only one cross-process caller can win. Every event
    /// maps to a declared terminal and there are no open states.
    pub claim_position_preview_flow {
        initial: CompareClaim;
        states { CompareClaim }
        terminal { Claimed, ExpiredAtClaim, RevisionConflict, IllegalTransition }
        events { Claimed, ExpiredAtClaim, RevisionConflict, IllegalTransition }
        open {}
        transitions {
            CompareClaim {
                Claimed => Claimed,
                ExpiredAtClaim => ExpiredAtClaim,
                RevisionConflict => RevisionConflict,
                IllegalTransition => IllegalTransition,
            }
        }
    }
}

/// Typed answer of the single ClaimPositionPreview operation. `Claimed`
/// carries the stored record; `ExpiredAtClaim`, `RevisionConflict` and
/// `IllegalTransition` carry the unchanged safe error classification for the
/// expiry/clock window, the revision CAS conflict and the remaining lock-in
/// conditions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimPositionPreviewOutcome {
    Claimed(PreviewRecord),
    ExpiredAtClaim(SafeError),
    RevisionConflict(SafeError),
    IllegalTransition(SafeError),
}

impl ClaimPositionPreviewOutcome {
    pub fn terminal_state(&self) -> claim_position_preview_flow::State {
        match self {
            Self::Claimed(_) => claim_position_preview_flow::State::Claimed,
            Self::ExpiredAtClaim(_) => claim_position_preview_flow::State::ExpiredAtClaim,
            Self::RevisionConflict(_) => claim_position_preview_flow::State::RevisionConflict,
            Self::IllegalTransition(_) => claim_position_preview_flow::State::IllegalTransition,
        }
    }

    pub fn process_result(&self) -> ProcessResult<PreviewRecord> {
        match self {
            Self::Claimed(record) => ProcessResult::Completed(record.clone()),
            Self::ExpiredAtClaim(error) | Self::RevisionConflict(error) => {
                ProcessResult::Refused(error.clone())
            }
            Self::IllegalTransition(error) => classify_error(error.clone()),
        }
    }
}

/// The single ClaimPositionPreview operation entry. The Host injects the
/// expected revision and timestamp; the store alone decides claimed, expiry at
/// claim, revision conflict and illegal-transition outcomes under one
/// cross-process lock and CAS.
pub struct ClaimPositionPreviewTask<'a> {
    store: &'a LocalStore,
}

impl<'a> ClaimPositionPreviewTask<'a> {
    pub fn new(store: &'a LocalStore) -> Self {
        Self { store }
    }

    /// Execute one ClaimPositionPreview operation through its declared state
    /// machine.
    pub fn claim(
        &self,
        digest: ConfirmationDigest,
        expected_revision: Revision,
        now: Timestamp,
    ) -> ClaimPositionPreviewOutcome {
        use claim_position_preview_flow::{Event, State};
        let outcome = self.claim_outcome(digest, expected_revision, now);
        let terminal = outcome.terminal_state();
        let event = match terminal {
            State::Claimed => Event::Claimed,
            State::ExpiredAtClaim => Event::ExpiredAtClaim,
            State::RevisionConflict => Event::RevisionConflict,
            State::IllegalTransition => Event::IllegalTransition,
            State::CompareClaim => unreachable!("claim operation must terminate"),
        };
        let reached = State::CompareClaim
            .step(event)
            .expect("declared claim cell");
        debug_assert_eq!(reached, terminal);
        outcome
    }

    fn claim_outcome(
        &self,
        digest: ConfirmationDigest,
        expected_revision: Revision,
        now: Timestamp,
    ) -> ClaimPositionPreviewOutcome {
        let applied =
            apply_proposed_result(self.store, digest, expected_revision, now, |current| {
                let Some(current) = current else {
                    return Err(SafeError::new(
                        SafeErrorCode::SettingUnreadable,
                        PREVIEW_UNAVAILABLE,
                    ));
                };
                let next_revision = next_revision(current.revision())?;
                rebuild_record(
                    current,
                    next_revision,
                    PreviewState::Claimed { claimed_at: now },
                )
            });
        match applied {
            Ok(claimed) => ClaimPositionPreviewOutcome::Claimed(claimed),
            Err(ApplyError::Change(fault)) => match fault {
                ChangeFault::Expired | ChangeFault::Backwards | ChangeFault::ClockOrder => {
                    ClaimPositionPreviewOutcome::ExpiredAtClaim(fault.error())
                }
                ChangeFault::Conflict => {
                    ClaimPositionPreviewOutcome::RevisionConflict(fault.error())
                }
                fault => ClaimPositionPreviewOutcome::IllegalTransition(fault.error()),
            },
            Err(ApplyError::Process(ProcessResult::Completed(_))) => {
                unreachable!("process failure cannot be completed")
            }
            Err(ApplyError::Process(
                ProcessResult::Refused(error)
                | ProcessResult::Unavailable(error)
                | ProcessResult::Failed(error),
            )) => ClaimPositionPreviewOutcome::IllegalTransition(error),
        }
    }
}

uniclaviger_kernel::machine! {
    /// RecordPositionSignature operation machine: CompareAppend -> Recorded /
    /// RevisionConflict / IllegalTransition. One locked compare-append CAS
    /// appends the next verified signature progress state at the Host-injected
    /// time while preserving the record's immutable fields and signature
    /// consistency. Every event maps to a declared terminal and there are no
    /// open states.
    pub record_position_signature_flow {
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

/// Typed answer of the single RecordPositionSignature operation. `Recorded`
/// carries the stored record; `RevisionConflict` and `IllegalTransition` carry
/// the unchanged safe error classification for the revision CAS conflict and
/// the remaining signature-progress refusal conditions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordPositionSignatureOutcome {
    Recorded(PreviewRecord),
    RevisionConflict(SafeError),
    IllegalTransition(SafeError),
}

impl RecordPositionSignatureOutcome {
    pub fn terminal_state(&self) -> record_position_signature_flow::State {
        match self {
            Self::Recorded(_) => record_position_signature_flow::State::Recorded,
            Self::RevisionConflict(_) => record_position_signature_flow::State::RevisionConflict,
            Self::IllegalTransition(_) => record_position_signature_flow::State::IllegalTransition,
        }
    }

    pub fn process_result(&self) -> ProcessResult<PreviewRecord> {
        match self {
            Self::Recorded(record) => ProcessResult::Completed(record.clone()),
            Self::RevisionConflict(error) => ProcessResult::Refused(error.clone()),
            Self::IllegalTransition(error) => classify_error(error.clone()),
        }
    }
}

/// The single RecordPositionSignature operation entry. A signature is first
/// recorded only after the local verification step; later stages must
/// preserve the same signature bytes and the record's immutable fields.
pub struct RecordPositionSignatureTask<'a> {
    store: &'a LocalStore,
}

impl<'a> RecordPositionSignatureTask<'a> {
    pub fn new(store: &'a LocalStore) -> Self {
        Self { store }
    }

    /// Execute one RecordPositionSignature operation through its declared
    /// state machine.
    pub fn record(
        &self,
        digest: ConfirmationDigest,
        expected_revision: Revision,
        signature: SignatureBytes,
        stage: PreviewSignatureStage,
        now: Timestamp,
    ) -> RecordPositionSignatureOutcome {
        use record_position_signature_flow::{Event, State};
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
        digest: ConfirmationDigest,
        expected_revision: Revision,
        signature: SignatureBytes,
        stage: PreviewSignatureStage,
        now: Timestamp,
    ) -> RecordPositionSignatureOutcome {
        let applied =
            apply_proposed_result(self.store, digest, expected_revision, now, |current| {
                let Some(current) = current else {
                    return Err(SafeError::new(
                        SafeErrorCode::SettingUnreadable,
                        PREVIEW_UNAVAILABLE,
                    ));
                };
                let next_revision = next_revision(current.revision())?;
                let state = match stage {
                    PreviewSignatureStage::SignedVerified => PreviewState::SignedVerified {
                        signature,
                        signed_at: now,
                    },
                    PreviewSignatureStage::Frozen => PreviewState::Frozen {
                        signature,
                        frozen_at: now,
                    },
                    PreviewSignatureStage::Submitted => PreviewState::Submitted {
                        signature,
                        submitted_at: now,
                    },
                };
                rebuild_record(current, next_revision, state)
            });
        match applied {
            Ok(record) => RecordPositionSignatureOutcome::Recorded(record),
            Err(ApplyError::Change(ChangeFault::Conflict)) => {
                RecordPositionSignatureOutcome::RevisionConflict(ChangeFault::Conflict.error())
            }
            Err(ApplyError::Change(fault)) => {
                RecordPositionSignatureOutcome::IllegalTransition(fault.error())
            }
            Err(ApplyError::Process(ProcessResult::Completed(_))) => {
                unreachable!("process failure cannot be completed")
            }
            Err(ApplyError::Process(
                ProcessResult::Refused(error)
                | ProcessResult::Unavailable(error)
                | ProcessResult::Failed(error),
            )) => RecordPositionSignatureOutcome::IllegalTransition(error),
        }
    }
}

uniclaviger_kernel::machine! {
    /// ClosePositionPreview operation machine: CompareClose -> Closed /
    /// RevisionConflict / IllegalTransition. One locked compare-close CAS
    /// records a terminal outcome at the Host-injected time while preserving
    /// the record's immutable fields, queryable signature and terminal-state
    /// history. Every event maps to a declared terminal and there are no open
    /// states.
    pub close_position_preview_flow {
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

/// Typed answer of the single ClosePositionPreview operation. `Closed` carries
/// the stored record; `RevisionConflict` and `IllegalTransition` carry the
/// unchanged safe error classification for the revision CAS conflict and the
/// remaining terminal-transition refusal conditions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClosePositionPreviewOutcome {
    Closed(PreviewRecord),
    RevisionConflict(SafeError),
    IllegalTransition(SafeError),
}

impl ClosePositionPreviewOutcome {
    pub fn terminal_state(&self) -> close_position_preview_flow::State {
        match self {
            Self::Closed(_) => close_position_preview_flow::State::Closed,
            Self::RevisionConflict(_) => close_position_preview_flow::State::RevisionConflict,
            Self::IllegalTransition(_) => close_position_preview_flow::State::IllegalTransition,
        }
    }

    pub fn process_result(&self) -> ProcessResult<PreviewRecord> {
        match self {
            Self::Closed(record) => ProcessResult::Completed(record.clone()),
            Self::RevisionConflict(error) => ProcessResult::Refused(error.clone()),
            Self::IllegalTransition(error) => classify_error(error.clone()),
        }
    }
}

/// The single ClosePositionPreview operation entry. The Host injects the
/// expected revision and timestamp; the store alone decides the closed,
/// revision-conflict and illegal-transition outcomes under one lock and CAS.
pub struct ClosePositionPreviewTask<'a> {
    store: &'a LocalStore,
}

impl<'a> ClosePositionPreviewTask<'a> {
    pub fn new(store: &'a LocalStore) -> Self {
        Self { store }
    }

    /// Execute one ClosePositionPreview operation through its declared state
    /// machine.
    pub fn close(
        &self,
        digest: ConfirmationDigest,
        expected_revision: Revision,
        outcome: PreviewOutcome,
        now: Timestamp,
    ) -> ClosePositionPreviewOutcome {
        use close_position_preview_flow::{Event, State};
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
        digest: ConfirmationDigest,
        expected_revision: Revision,
        outcome: PreviewOutcome,
        now: Timestamp,
    ) -> ClosePositionPreviewOutcome {
        let applied =
            apply_proposed_result(self.store, digest, expected_revision, now, |current| {
                let Some(current) = current else {
                    return Err(SafeError::new(
                        SafeErrorCode::SettingUnreadable,
                        PREVIEW_UNAVAILABLE,
                    ));
                };
                let next_revision = next_revision(current.revision())?;
                let existing_signature = state_signature(current.state());
                let state = match outcome {
                    PreviewOutcome::Confirmed { slot } => {
                        let Some(signature) = existing_signature else {
                            return Err(SafeError::new(
                                SafeErrorCode::ContractViolation,
                                PREVIEW_INVALID_TRANSITION,
                            ));
                        };
                        PreviewState::Confirmed {
                            signature,
                            slot,
                            confirmed_at: now,
                        }
                    }
                    PreviewOutcome::Failed => PreviewState::Failed {
                        signature: existing_signature,
                        failed_at: now,
                    },
                    PreviewOutcome::Unknown => PreviewState::Unknown {
                        signature: existing_signature,
                        observed_at: now,
                    },
                };
                rebuild_record(current, next_revision, state)
            });
        match applied {
            Ok(record) => ClosePositionPreviewOutcome::Closed(record),
            Err(ApplyError::Change(ChangeFault::Conflict)) => {
                ClosePositionPreviewOutcome::RevisionConflict(ChangeFault::Conflict.error())
            }
            Err(ApplyError::Change(fault)) => {
                ClosePositionPreviewOutcome::IllegalTransition(fault.error())
            }
            Err(ApplyError::Process(ProcessResult::Completed(_))) => {
                unreachable!("process failure cannot be completed")
            }
            Err(ApplyError::Process(
                ProcessResult::Refused(error)
                | ProcessResult::Unavailable(error)
                | ProcessResult::Failed(error),
            )) => ClosePositionPreviewOutcome::IllegalTransition(error),
        }
    }
}

#[derive(Clone, Copy)]
enum ChangeFault {
    InvalidRecord,
    Conflict,
    Exists,
    Backwards,
    Expired,
    ClockOrder,
    InvalidTransition,
}

impl ChangeFault {
    fn error(self) -> SafeError {
        match self {
            Self::InvalidRecord => {
                SafeError::new(SafeErrorCode::ContractViolation, PREVIEW_INVALID_RECORD)
            }
            Self::Conflict => SafeError::new(SafeErrorCode::WriteConflict, PREVIEW_CONFLICT),
            Self::Exists => SafeError::new(SafeErrorCode::WriteConflict, PREVIEW_EXISTS),
            Self::Backwards => SafeError::new(SafeErrorCode::ContractViolation, PREVIEW_BACKWARDS),
            Self::Expired => SafeError::new(SafeErrorCode::ContractViolation, PREVIEW_EXPIRED),
            Self::ClockOrder => {
                SafeError::new(SafeErrorCode::ContractViolation, PREVIEW_CLOCK_ORDER)
            }
            Self::InvalidTransition => {
                SafeError::new(SafeErrorCode::ContractViolation, PREVIEW_INVALID_TRANSITION)
            }
        }
    }
}

enum ApplyError {
    Process(ProcessResult<PreviewRecord>),
    Change(ChangeFault),
}

fn classify_error(error: SafeError) -> ProcessResult<PreviewRecord> {
    match error.code {
        SafeErrorCode::WriteNotSubmitted => ProcessResult::Failed(error),
        SafeErrorCode::SettingUnreadable | SafeErrorCode::WriteUncertain => {
            ProcessResult::Unavailable(error)
        }
        _ => ProcessResult::Refused(error),
    }
}

fn apply_proposed_result<F>(
    store: &LocalStore,
    digest: ConfirmationDigest,
    expected_revision: Revision,
    now: Timestamp,
    prepare: F,
) -> Result<PreviewRecord, ApplyError>
where
    F: FnOnce(Option<&PreviewRecord>) -> Result<PreviewRecord, SafeError>,
{
    let dir = match ensure_preview_namespace(store) {
        Ok(dir) => dir,
        Err(fault) => return Err(ApplyError::Process(process_write_setup_fault(fault))),
    };
    let _lock = match acquire_preview_lock(&dir) {
        Ok(lock) => lock,
        Err(fault) => return Err(ApplyError::Process(process_write_setup_fault(fault))),
    };
    let current = match read_record(&dir, digest) {
        Ok(current) => current,
        Err(fault) => return Err(ApplyError::Process(process_fault(fault))),
    };
    let proposed = match prepare(current.as_ref()) {
        Ok(proposed) => proposed,
        Err(error) if error.code == SafeErrorCode::SettingUnreadable => {
            return Err(ApplyError::Process(ProcessResult::Unavailable(error)));
        }
        Err(error) => return Err(ApplyError::Process(ProcessResult::Refused(error))),
    };
    let next = match validate_change(current.as_ref(), proposed, digest, expected_revision, now) {
        Ok(next) => next,
        Err(fault) => return Err(ApplyError::Change(fault)),
    };
    let bytes = match encode_preview_record(&next) {
        Ok(bytes) => bytes,
        Err(error) => return Err(ApplyError::Process(ProcessResult::Refused(error))),
    };
    let create_only = current.is_none();
    match write_record_atomic(&dir, digest, &bytes, create_only) {
        Ok(()) => Ok(next),
        Err(WriteFault::Exists) => Err(ApplyError::Change(ChangeFault::Exists)),
        Err(WriteFault::NotPersisted) => Err(ApplyError::Process(ProcessResult::Failed(
            SafeError::new(SafeErrorCode::WriteNotSubmitted, PREVIEW_NOT_PERSISTED),
        ))),
        Err(WriteFault::Uncertain) => Err(ApplyError::Process(ProcessResult::Unavailable(
            SafeError::new(SafeErrorCode::WriteUncertain, PREVIEW_UNCERTAIN),
        ))),
    }
}

fn next_revision(current: Revision) -> Result<Revision, SafeError> {
    if current.get() == u64::MAX {
        return Err(SafeError::new(
            SafeErrorCode::ContractViolation,
            PREVIEW_INVALID_RECORD,
        ));
    }
    Ok(current.next())
}

fn rebuild_record(
    current: &PreviewRecord,
    next_revision: Revision,
    state: PreviewState,
) -> Result<PreviewRecord, SafeError> {
    PreviewRecord::new(
        current.digest(),
        current.canonical_payload().to_vec(),
        current.nonce().to_string(),
        current.issued_at(),
        current.expires_at(),
        next_revision,
        state,
    )
    .map_err(|_| SafeError::new(SafeErrorCode::ContractViolation, PREVIEW_INVALID_RECORD))
}

fn encode_preview_record(record: &PreviewRecord) -> Result<Vec<u8>, SafeError> {
    let mut bytes = serde_json::to_vec(record)
        .map_err(|_| SafeError::new(SafeErrorCode::ContractViolation, PREVIEW_INVALID_RECORD))?;
    bytes.push(b'\n');
    if bytes.len() > MAX_PREVIEW_FILE_BYTES {
        return Err(SafeError::new(
            SafeErrorCode::ContractViolation,
            PREVIEW_INVALID_RECORD,
        ));
    }
    Ok(bytes)
}

fn validate_change(
    current: Option<&PreviewRecord>,
    proposed: PreviewRecord,
    digest: ConfirmationDigest,
    expected_revision: Revision,
    now: Timestamp,
) -> Result<PreviewRecord, ChangeFault> {
    if proposed.digest() != digest {
        return Err(ChangeFault::InvalidRecord);
    }
    match current {
        None => {
            if expected_revision != Revision::INITIAL || proposed.revision() != Revision::INITIAL {
                return Err(ChangeFault::Conflict);
            }
            if !matches!(proposed.state(), PreviewState::Available) {
                return Err(ChangeFault::InvalidRecord);
            }
            if now < proposed.issued_at() {
                return Err(ChangeFault::Backwards);
            }
            if now >= proposed.expires_at() {
                return Err(ChangeFault::Expired);
            }
            Ok(proposed)
        }
        Some(current) => {
            if expected_revision != current.revision() {
                return Err(ChangeFault::Conflict);
            }
            if matches!(proposed.state(), PreviewState::Available) {
                return Err(ChangeFault::Exists);
            }
            let expected_next =
                next_revision(current.revision()).map_err(|_| ChangeFault::InvalidRecord)?;
            if proposed.revision() != expected_next {
                return Err(ChangeFault::InvalidRecord);
            }
            if proposed.canonical_payload() != current.canonical_payload()
                || proposed.nonce() != current.nonce()
                || proposed.issued_at() != current.issued_at()
                || proposed.expires_at() != current.expires_at()
                || proposed.schema_version() != current.schema_version()
            {
                return Err(ChangeFault::InvalidRecord);
            }
            if now < current.issued_at() {
                return Err(ChangeFault::Backwards);
            }
            if let Some(previous_timestamp) = state_timestamp(current.state()) {
                if now < previous_timestamp {
                    return Err(ChangeFault::ClockOrder);
                }
            }
            if matches!(current.state(), PreviewState::Available)
                && matches!(proposed.state(), PreviewState::Claimed { .. })
                && now >= current.expires_at()
            {
                return Err(ChangeFault::Expired);
            }
            validate_transition(current, &proposed, now)?;
            Ok(proposed)
        }
    }
}

fn validate_transition(
    current: &PreviewRecord,
    proposed: &PreviewRecord,
    now: Timestamp,
) -> Result<(), ChangeFault> {
    let invalid = || ChangeFault::InvalidTransition;
    let current_signature = state_signature(current.state());
    match (current.state(), proposed.state()) {
        (PreviewState::Available, PreviewState::Claimed { claimed_at }) => {
            if *claimed_at != now || now >= current.expires_at() {
                return Err(invalid());
            }
            Ok(())
        }
        (
            PreviewState::Claimed { .. },
            PreviewState::SignedVerified {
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
            PreviewState::SignedVerified { signature, .. },
            PreviewState::Frozen {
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
            PreviewState::Frozen { signature, .. },
            PreviewState::Submitted {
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
            PreviewState::Submitted { signature, .. },
            PreviewState::Confirmed {
                signature: next_signature,
                slot: _,
                confirmed_at,
            },
        ) => {
            if *confirmed_at != now || next_signature != signature {
                return Err(invalid());
            }
            Ok(())
        }
        (
            PreviewState::Claimed { .. }
            | PreviewState::SignedVerified { .. }
            | PreviewState::Frozen { .. }
            | PreviewState::Submitted { .. },
            PreviewState::Failed {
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
            PreviewState::Claimed { .. }
            | PreviewState::SignedVerified { .. }
            | PreviewState::Frozen { .. }
            | PreviewState::Submitted { .. },
            PreviewState::Unknown {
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

fn state_signature(state: &PreviewState) -> Option<SignatureBytes> {
    match state {
        PreviewState::Available | PreviewState::Claimed { .. } => None,
        PreviewState::SignedVerified { signature, .. }
        | PreviewState::Frozen { signature, .. }
        | PreviewState::Submitted { signature, .. }
        | PreviewState::Confirmed { signature, .. } => Some(*signature),
        PreviewState::Failed { signature, .. } | PreviewState::Unknown { signature, .. } => {
            *signature
        }
    }
}

fn state_timestamp(state: &PreviewState) -> Option<Timestamp> {
    match state {
        PreviewState::Available => None,
        PreviewState::Claimed { claimed_at } => Some(*claimed_at),
        PreviewState::SignedVerified { signed_at, .. } => Some(*signed_at),
        PreviewState::Frozen { frozen_at, .. } => Some(*frozen_at),
        PreviewState::Submitted { submitted_at, .. } => Some(*submitted_at),
        PreviewState::Confirmed { confirmed_at, .. } => Some(*confirmed_at),
        PreviewState::Failed { failed_at, .. } => Some(*failed_at),
        PreviewState::Unknown { observed_at, .. } => Some(*observed_at),
    }
}

fn preview_file_path(digest: &ConfirmationDigest, dir: &Path) -> PathBuf {
    dir.join(format!("{}.json", digest.to_hex()))
}

fn ensure_preview_namespace(store: &LocalStore) -> Result<PathBuf, FileFault> {
    let root = &store.root;
    match fs::symlink_metadata(root) {
        Ok(meta) => {
            if !meta.file_type().is_dir() {
                return Err(FileFault::Unreadable);
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(root).map_err(|_| FileFault::Unreadable)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(root, fs::Permissions::from_mode(0o700))
                    .map_err(|_| FileFault::Unreadable)?;
            }
        }
        Err(_) => return Err(FileFault::Unreadable),
    }
    let preview_root = root.join(PREVIEW_NAMESPACE);
    ensure_private_dir(&preview_root)?;
    let version_root = preview_root.join(PREVIEW_VERSION_NAMESPACE);
    ensure_private_dir(&version_root)?;
    Ok(version_root)
}

fn ensure_private_dir(path: &Path) -> Result<(), FileFault> {
    match fs::symlink_metadata(path) {
        Ok(meta) => validate_private_dir(&meta),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(path) {
                Ok(()) => {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
                            .map_err(|_| FileFault::Unreadable)?;
                    }
                    let meta = fs::symlink_metadata(path).map_err(|_| FileFault::Unreadable)?;
                    validate_private_dir(&meta)
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    let meta = fs::symlink_metadata(path).map_err(|_| FileFault::Unreadable)?;
                    validate_private_dir(&meta)
                }
                Err(_) => Err(FileFault::Unreadable),
            }
        }
        Err(_) => Err(FileFault::Unreadable),
    }
}

#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
#[cfg(unix)]
use std::os::unix::io::AsRawFd;

#[cfg(unix)]
const O_NOFOLLOW: i32 = if cfg!(target_os = "macos") {
    0x0100
} else {
    0o400000
};

#[cfg(unix)]
const LOCK_EX: i32 = 2;
#[cfg(unix)]
const LOCK_UN: i32 = 8;

#[cfg(unix)]
unsafe extern "C" {
    fn flock(fd: i32, operation: i32) -> i32;
    fn geteuid() -> u32;
}

#[cfg(unix)]
fn current_euid() -> u32 {
    unsafe { geteuid() }
}

#[cfg(unix)]
fn owner_matches(meta: &fs::Metadata, expected_uid: u32) -> bool {
    meta.uid() == expected_uid
}

fn validate_private_dir(meta: &fs::Metadata) -> Result<(), FileFault> {
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Err(FileFault::Insecure);
    }
    #[cfg(unix)]
    {
        if !owner_matches(meta, current_euid()) || (meta.mode() & 0o777) != 0o700 {
            return Err(FileFault::Insecure);
        }
    }
    Ok(())
}

fn validate_private_file(meta: &fs::Metadata) -> Result<(), FileFault> {
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(FileFault::Insecure);
    }
    if meta.len() > MAX_PREVIEW_FILE_BYTES as u64 {
        return Err(FileFault::Insecure);
    }
    #[cfg(unix)]
    {
        if !owner_matches(meta, current_euid()) || (meta.mode() & 0o777) != 0o600 {
            return Err(FileFault::Insecure);
        }
    }
    Ok(())
}

fn validate_lock_file(meta: &fs::Metadata) -> Result<(), FileFault> {
    validate_private_file(meta)?;
    if meta.len() > 4096 {
        return Err(FileFault::Insecure);
    }
    Ok(())
}

struct PreviewLock {
    file: File,
}

impl Drop for PreviewLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        unsafe {
            flock(self.file.as_raw_fd(), LOCK_UN);
        }
        let _ = &self.file;
    }
}

fn acquire_preview_lock(dir: &Path) -> Result<PreviewLock, FileFault> {
    let path = dir.join(PREVIEW_LOCK_FILE);
    for _ in 0..2 {
        match fs::symlink_metadata(&path) {
            Ok(meta) => validate_lock_file(&meta)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let mut options = OpenOptions::new();
                options.create_new(true).read(true).write(true);
                #[cfg(unix)]
                {
                    options.mode(0o600);
                    options.custom_flags(O_NOFOLLOW);
                }
                match options.open(&path) {
                    Ok(file) => {
                        #[cfg(unix)]
                        file.set_permissions(fs::Permissions::from_mode(0o600))
                            .map_err(|_| FileFault::Unreadable)?;
                        let meta = file.metadata().map_err(|_| FileFault::Unreadable)?;
                        validate_lock_file(&meta)?;
                        lock_exclusive(&file)?;
                        return Ok(PreviewLock { file });
                    }
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(_) => return Err(FileFault::Unreadable),
                }
            }
            Err(_) => return Err(FileFault::Unreadable),
        }
        let mut options = OpenOptions::new();
        options.read(true).write(true);
        #[cfg(unix)]
        options.custom_flags(O_NOFOLLOW);
        let file = options.open(&path).map_err(|_| FileFault::Insecure)?;
        let meta = file.metadata().map_err(|_| FileFault::Unreadable)?;
        validate_lock_file(&meta)?;
        lock_exclusive(&file)?;
        return Ok(PreviewLock { file });
    }
    Err(FileFault::Unreadable)
}

#[cfg(unix)]
fn lock_exclusive(file: &File) -> Result<(), FileFault> {
    loop {
        let result = unsafe { flock(file.as_raw_fd(), LOCK_EX) };
        if result == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return Err(FileFault::Unreadable);
    }
}

#[cfg(not(unix))]
fn lock_exclusive(_file: &File) -> Result<(), FileFault> {
    Ok(())
}

enum FileFault {
    Unreadable,
    Corrupt,
    InvalidVersion,
    Insecure,
}

fn fault_error(fault: FileFault) -> SafeError {
    match fault {
        FileFault::Unreadable => {
            SafeError::new(SafeErrorCode::SettingUnreadable, PREVIEW_UNREADABLE)
        }
        FileFault::Corrupt => SafeError::new(SafeErrorCode::SettingCorrupt, PREVIEW_CORRUPT),
        FileFault::InvalidVersion => SafeError::new(
            SafeErrorCode::SettingInvalidVersion,
            PREVIEW_INVALID_VERSION,
        ),
        FileFault::Insecure => SafeError::new(SafeErrorCode::SettingCorrupt, PREVIEW_INSECURE),
    }
}

fn process_fault(fault: FileFault) -> ProcessResult<PreviewRecord> {
    match fault {
        FileFault::Unreadable => ProcessResult::Unavailable(fault_error(fault)),
        FileFault::Corrupt | FileFault::InvalidVersion | FileFault::Insecure => {
            ProcessResult::Refused(fault_error(fault))
        }
    }
}

fn process_write_setup_fault(fault: FileFault) -> ProcessResult<PreviewRecord> {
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

fn read_record(dir: &Path, digest: ConfirmationDigest) -> Result<Option<PreviewRecord>, FileFault> {
    let path = preview_file_path(&digest, dir);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(FileFault::Unreadable),
    };
    validate_private_file(&meta)?;
    let bytes = read_private_file(&path)?;
    let record = decode_preview_record(digest, &bytes)?;
    Ok(Some(record))
}

fn read_private_file(path: &Path) -> Result<Vec<u8>, FileFault> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(O_NOFOLLOW);
    let file = options.open(path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            FileFault::Unreadable
        } else {
            FileFault::Insecure
        }
    })?;
    let meta = file.metadata().map_err(|_| FileFault::Unreadable)?;
    validate_private_file(&meta)?;
    let mut limited = file.take((MAX_PREVIEW_FILE_BYTES as u64) + 1);
    let mut bytes = Vec::new();
    limited
        .read_to_end(&mut bytes)
        .map_err(|_| FileFault::Unreadable)?;
    if bytes.len() > MAX_PREVIEW_FILE_BYTES {
        return Err(FileFault::Insecure);
    }
    Ok(bytes)
}

fn decode_preview_record(
    digest: ConfirmationDigest,
    bytes: &[u8],
) -> Result<PreviewRecord, FileFault> {
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| FileFault::Corrupt)?;
    let version = value
        .get("schemaVersion")
        .and_then(|value| value.as_str())
        .ok_or(FileFault::Corrupt)?;
    if version != POSITION_PREVIEW_SCHEMA_VERSION {
        return Err(FileFault::InvalidVersion);
    }
    let digest_text = value
        .get("digest")
        .and_then(|value| value.as_str())
        .ok_or(FileFault::Corrupt)?;
    if digest_text != digest.to_hex() {
        return Err(FileFault::Corrupt);
    }
    let record: PreviewRecord = serde_json::from_value(value).map_err(|_| FileFault::Corrupt)?;
    if record.schema_version().as_str() != POSITION_PREVIEW_SCHEMA_VERSION {
        return Err(FileFault::InvalidVersion);
    }
    if record.digest() != digest {
        return Err(FileFault::Corrupt);
    }
    if record.canonical_payload().is_empty()
        || record.canonical_payload().len() > MAX_PREVIEW_PAYLOAD_BYTES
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

enum WriteFault {
    Exists,
    NotPersisted,
    Uncertain,
}

fn write_record_atomic(
    dir: &Path,
    digest: ConfirmationDigest,
    bytes: &[u8],
    create_only: bool,
) -> Result<(), WriteFault> {
    let target = preview_file_path(&digest, dir);
    let temp_name = format!(
        ".{}.tmp-{}-{}",
        digest.to_hex(),
        std::process::id(),
        PREVIEW_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let temp_path = dir.join(temp_name);
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        options.mode(0o600);
        options.custom_flags(O_NOFOLLOW);
    }
    let mut file = match options.open(&temp_path) {
        Ok(file) => file,
        Err(_) => return Err(WriteFault::NotPersisted),
    };
    if file
        .set_permissions(fs::Permissions::from_mode(0o600))
        .is_err()
    {
        let _ = fs::remove_file(&temp_path);
        return Err(WriteFault::NotPersisted);
    }
    if file.write_all(bytes).is_err() {
        let _ = fs::remove_file(&temp_path);
        return Err(WriteFault::NotPersisted);
    }
    if file.sync_all().is_err() {
        let _ = fs::remove_file(&temp_path);
        return Err(WriteFault::NotPersisted);
    }
    drop(file);
    if create_only {
        match fs::symlink_metadata(&target) {
            Ok(_) => {
                let _ = fs::remove_file(&temp_path);
                return Err(WriteFault::Exists);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => {
                let _ = fs::remove_file(&temp_path);
                return Err(WriteFault::NotPersisted);
            }
        }
    }
    if fs::rename(&temp_path, &target).is_err() {
        let _ = fs::remove_file(&temp_path);
        return Err(WriteFault::NotPersisted);
    }
    if sync_directory(dir).is_err() {
        return Err(WriteFault::Uncertain);
    }
    match read_private_file(&target) {
        Ok(actual) if actual == bytes => Ok(()),
        _ => Err(WriteFault::Uncertain),
    }
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

#[cfg(not(unix))]
fn sync_directory(path: &Path) -> io::Result<()> {
    let _ = path;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn owner_check_rejects_mismatched_owner_uid() {
        let path = std::env::temp_dir().join(format!(
            "uniclaviger-preview-owner-{}-{}",
            std::process::id(),
            PREVIEW_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::write(&path, b"x").unwrap();
        let meta = fs::metadata(&path).unwrap();
        let expected = current_euid();
        assert!(owner_matches(&meta, expected));
        assert!(!owner_matches(&meta, expected.wrapping_add(1)));
        let _ = fs::remove_file(&path);
    }
}
