//! Conditional store commit task state machine, pure write planning and
//! typed outcomes.
//!
//! The CommitBinding task advances through directory preparation, cross-process
//! locking, the locked read/compare/write permit, temp-file write plus atomic
//! replacement (or cleared revision marker), directory sync and verification.
//! It never overwrites on failure and answers only typed terminal outcomes.
//! Every non-terminal cell is declared or explicitly rejected; there are no
//! open states.

use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::contracts::{
    BindingChange, ConditionalWriteProposal, StoreWriteResult, WriteConflict,
};
use uniclaviger_data::shapes::{Binding, BindingState, Revision, SafeError};

uniclaviger_kernel::machine! {
    /// CommitBinding operation machine: Requested -> Locking ->
    /// LockedCompareWrite -> (Encoding -> WritingTemp -> Replacing ->
    /// Verifying), answering Committed, Corrupt, Insecure, RevisionConflict,
    /// NotSubmitted or Uncertain. Every non-terminal cell is declared or
    /// explicitly rejected; there are no open states.
    pub commit_binding_flow {
        initial: Requested;
        states {
            Requested, Locking, LockedCompareWrite, Encoding, WritingTemp,
            Replacing, Verifying
        }
        terminal {
            Committed, Corrupt, Insecure, RevisionConflict, NotSubmitted,
            Uncertain
        }
        events {
            Start, DirectoryFailed, LockAcquired, LockFailed, RevisionCurrent,
            RevisionConflict, UnchangedNoop, SettingCorrupt,
            SettingInvalidVersion, SettingInsecure, SettingUnavailable,
            Encoded, EncodeFailed, TempWritten, TempWriteFailed, Replaced,
            ClearedMarkerWritten, ReplaceFailed, Verified, VerifyFailed,
            DirectorySyncFailed
        }
        open {}
        transitions {
            Requested {
                Start => Locking,
                DirectoryFailed => NotSubmitted,
            }
            Locking {
                LockAcquired => LockedCompareWrite,
                LockFailed => NotSubmitted,
            }
            LockedCompareWrite {
                RevisionCurrent => Encoding,
                RevisionConflict => RevisionConflict,
                UnchangedNoop => Committed,
                SettingCorrupt => Corrupt,
                SettingInvalidVersion => Corrupt,
                SettingInsecure => Insecure,
                SettingUnavailable => NotSubmitted,
            }
            Encoding {
                Encoded => WritingTemp,
                EncodeFailed => NotSubmitted,
            }
            WritingTemp {
                TempWritten => Replacing,
                TempWriteFailed => NotSubmitted,
            }
            Replacing {
                Replaced => Verifying,
                ClearedMarkerWritten => Verifying,
                ReplaceFailed => NotSubmitted,
            }
            Verifying {
                Verified => Committed,
                VerifyFailed => Uncertain,
                DirectorySyncFailed => Uncertain,
            }
        }
        reject {
            Requested {
                LockAcquired, LockFailed, RevisionCurrent, RevisionConflict,
                UnchangedNoop, SettingCorrupt, SettingInvalidVersion,
                SettingInsecure, SettingUnavailable, Encoded, EncodeFailed,
                TempWritten, TempWriteFailed, Replaced, ClearedMarkerWritten,
                ReplaceFailed, Verified, VerifyFailed, DirectorySyncFailed
            }
            Locking {
                Start, DirectoryFailed, RevisionCurrent, RevisionConflict,
                UnchangedNoop, SettingCorrupt, SettingInvalidVersion,
                SettingInsecure, SettingUnavailable, Encoded, EncodeFailed,
                TempWritten, TempWriteFailed, Replaced, ClearedMarkerWritten,
                ReplaceFailed, Verified, VerifyFailed, DirectorySyncFailed
            }
            LockedCompareWrite {
                Start, DirectoryFailed, LockAcquired, LockFailed, Encoded,
                EncodeFailed, TempWritten, TempWriteFailed, Replaced,
                ClearedMarkerWritten, ReplaceFailed, Verified, VerifyFailed,
                DirectorySyncFailed
            }
            Encoding {
                Start, DirectoryFailed, LockAcquired, LockFailed,
                RevisionCurrent, RevisionConflict, UnchangedNoop,
                SettingCorrupt, SettingInvalidVersion, SettingInsecure,
                SettingUnavailable, TempWritten, TempWriteFailed, Replaced,
                ClearedMarkerWritten, ReplaceFailed, Verified, VerifyFailed,
                DirectorySyncFailed
            }
            WritingTemp {
                Start, DirectoryFailed, LockAcquired, LockFailed,
                RevisionCurrent, RevisionConflict, UnchangedNoop,
                SettingCorrupt, SettingInvalidVersion, SettingInsecure,
                SettingUnavailable, Encoded, EncodeFailed, Replaced,
                ClearedMarkerWritten, ReplaceFailed, Verified, VerifyFailed,
                DirectorySyncFailed
            }
            Replacing {
                Start, DirectoryFailed, LockAcquired, LockFailed,
                RevisionCurrent, RevisionConflict, UnchangedNoop,
                SettingCorrupt, SettingInvalidVersion, SettingInsecure,
                SettingUnavailable, Encoded, EncodeFailed, TempWritten,
                TempWriteFailed, Verified, VerifyFailed, DirectorySyncFailed
            }
            Verifying {
                Start, DirectoryFailed, LockAcquired, LockFailed,
                RevisionCurrent, RevisionConflict, UnchangedNoop,
                SettingCorrupt, SettingInvalidVersion, SettingInsecure,
                SettingUnavailable, Encoded, EncodeFailed, TempWritten,
                TempWriteFailed, Replaced, ClearedMarkerWritten, ReplaceFailed
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// ReadBinding operation machine: Requested -> Locking -> Reading ->
    /// Validating, answering the single typed binding result.
    ///
    /// A missing setting is Absent, a valid version-decoded binding is
    /// Completed, and corrupt bytes, unknown versions, insecure files and
    /// unreadable settings each have their own terminal answer. Every
    /// non-terminal cell is declared or explicitly rejected; there are no open
    /// states.
    pub read_binding_flow {
        initial: Requested;
        states { Requested, Locking, Reading, Validating }
        terminal { Completed, Corrupt, InvalidVersion, Insecure, Unavailable }
        events {
            Start, LockAcquired, LockSkipped, LockFailed,
            ReadPresent, ReadAbsent, ReadFailed,
            ContentValid, ContentCorrupt, VersionInvalid, IntegrityFailed
        }
        open {}
        transitions {
            Requested {
                Start => Locking,
            }
            Locking {
                LockAcquired => Reading,
                LockSkipped => Reading,
                LockFailed => Unavailable,
            }
            Reading {
                ReadPresent => Validating,
                ReadAbsent => Completed,
                ReadFailed => Unavailable,
            }
            Validating {
                ContentValid => Completed,
                ContentCorrupt => Corrupt,
                VersionInvalid => InvalidVersion,
                IntegrityFailed => Insecure,
            }
        }
        reject {
            Requested {
                LockAcquired, LockSkipped, LockFailed, ReadPresent, ReadAbsent,
                ReadFailed, ContentValid, ContentCorrupt, VersionInvalid,
                IntegrityFailed
            }
            Locking {
                Start, ReadPresent, ReadAbsent, ReadFailed, ContentValid,
                ContentCorrupt, VersionInvalid, IntegrityFailed
            }
            Reading {
                Start, LockAcquired, LockSkipped, LockFailed, ContentValid,
                ContentCorrupt, VersionInvalid, IntegrityFailed
            }
            Validating {
                Start, LockAcquired, LockSkipped, LockFailed, ReadPresent,
                ReadAbsent, ReadFailed
            }
        }
    }
}

/// Typed answer of the store ReadBinding operation. The store alone decides
/// whether a scope has a binding, is absent, or failed because the setting is
/// corrupt, of an unsupported version, insecure or unreadable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadBindingOutcome {
    Binding(Binding),
    Absent,
    Corrupt(SafeError),
    InvalidVersion(SafeError),
    Insecure(SafeError),
    Unavailable(SafeError),
}

impl ReadBindingOutcome {
    pub(crate) fn terminal_state(&self) -> read_binding_flow::State {
        match self {
            Self::Binding(_) | Self::Absent => read_binding_flow::State::Completed,
            Self::Corrupt(_) => read_binding_flow::State::Corrupt,
            Self::InvalidVersion(_) => read_binding_flow::State::InvalidVersion,
            Self::Insecure(_) => read_binding_flow::State::Insecure,
            Self::Unavailable(_) => read_binding_flow::State::Unavailable,
        }
    }

    pub(crate) fn process_result(&self) -> ProcessResult<Binding> {
        match self {
            Self::Binding(binding) => ProcessResult::Completed(binding.clone()),
            Self::Absent => ProcessResult::Completed(Binding::unbound(Revision::INITIAL)),
            Self::Corrupt(error)
            | Self::InvalidVersion(error)
            | Self::Insecure(error)
            | Self::Unavailable(error) => ProcessResult::Failed(error.clone()),
        }
    }
}

/// Terminal outcome of one read-binding task invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreReadOutcome {
    pub terminal: read_binding_flow::State,
    pub outcome: ReadBindingOutcome,
    pub result: ProcessResult<Binding>,
}

impl StoreReadOutcome {
    pub fn new(outcome: ReadBindingOutcome) -> Self {
        let terminal = outcome.terminal_state();
        let result = outcome.process_result();
        Self {
            terminal,
            outcome,
            result,
        }
    }
}

/// Pure plan for a conditional write given the current binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConditionalWritePlan {
    NoOp(Revision),
    Conflict(WriteConflict),
    Write(Binding),
}

pub(crate) fn plan_conditional_write(
    current: &Binding,
    proposal: &ConditionalWriteProposal,
) -> ConditionalWritePlan {
    if proposal.expected_revision != current.revision {
        return ConditionalWritePlan::Conflict(WriteConflict {
            expected: proposal.expected_revision,
            actual: current.revision,
        });
    }
    match &proposal.change {
        BindingChange::Set(wallet) if current.wallet() == Some(wallet) => {
            ConditionalWritePlan::NoOp(current.revision)
        }
        BindingChange::Clear if !matches!(current.state, BindingState::Bound(_)) => {
            ConditionalWritePlan::NoOp(current.revision)
        }
        BindingChange::Set(wallet) => {
            ConditionalWritePlan::Write(Binding::bound(current.revision.next(), wallet.clone()))
        }
        BindingChange::Clear => {
            ConditionalWritePlan::Write(Binding::cleared(current.revision.next()))
        }
    }
}

/// Typed answer of the store CommitBinding operation. The store alone answers
/// committed revisions, revision conflicts, corrupt or unsupported current
/// settings, insecure files, non-submitted writes and uncertain verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitBindingOutcome {
    Committed(Revision),
    Corrupt(SafeError),
    Insecure(SafeError),
    RevisionConflict(WriteConflict),
    NotSubmitted(SafeError),
    Uncertain(SafeError),
}

impl CommitBindingOutcome {
    pub(crate) fn terminal_state(&self) -> commit_binding_flow::State {
        match self {
            Self::Committed(_) => commit_binding_flow::State::Committed,
            Self::Corrupt(_) => commit_binding_flow::State::Corrupt,
            Self::Insecure(_) => commit_binding_flow::State::Insecure,
            Self::RevisionConflict(_) => commit_binding_flow::State::RevisionConflict,
            Self::NotSubmitted(_) => commit_binding_flow::State::NotSubmitted,
            Self::Uncertain(_) => commit_binding_flow::State::Uncertain,
        }
    }

    pub(crate) fn store_write_result(&self) -> StoreWriteResult {
        match self {
            Self::Committed(revision) => StoreWriteResult::Applied(*revision),
            Self::Corrupt(error) | Self::Insecure(error) | Self::NotSubmitted(error) => {
                StoreWriteResult::NotSubmitted(error.clone())
            }
            Self::RevisionConflict(conflict) => StoreWriteResult::Conflict(conflict.clone()),
            Self::Uncertain(error) => StoreWriteResult::Uncertain(error.clone()),
        }
    }
}

/// Terminal result classes exposed by the store conditional write task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StoreResultClass {
    Applied,
    Conflict,
    NotSubmitted,
    Uncertain,
}

impl StoreResultClass {
    pub fn terminal_state(self) -> commit_binding_flow::State {
        match self {
            Self::Applied => commit_binding_flow::State::Committed,
            Self::Conflict => commit_binding_flow::State::RevisionConflict,
            Self::NotSubmitted => commit_binding_flow::State::NotSubmitted,
            Self::Uncertain => commit_binding_flow::State::Uncertain,
        }
    }

    pub fn from_terminal(state: commit_binding_flow::State) -> Option<Self> {
        match state {
            commit_binding_flow::State::Committed => Some(Self::Applied),
            commit_binding_flow::State::RevisionConflict => Some(Self::Conflict),
            commit_binding_flow::State::Corrupt
            | commit_binding_flow::State::Insecure
            | commit_binding_flow::State::NotSubmitted => Some(Self::NotSubmitted),
            commit_binding_flow::State::Uncertain => Some(Self::Uncertain),
            _ => None,
        }
    }

    pub fn from_result(result: &StoreWriteResult) -> Self {
        match result {
            StoreWriteResult::Applied(_) => Self::Applied,
            StoreWriteResult::Conflict(_) => Self::Conflict,
            StoreWriteResult::NotSubmitted(_) => Self::NotSubmitted,
            StoreWriteResult::Uncertain(_) => Self::Uncertain,
        }
    }
}

/// Terminal outcome of one conditional store write task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreTaskOutcome {
    pub terminal: commit_binding_flow::State,
    pub outcome: CommitBindingOutcome,
    pub result_class: StoreResultClass,
    pub result: StoreWriteResult,
}

impl StoreTaskOutcome {
    pub fn new(outcome: CommitBindingOutcome) -> Self {
        let terminal = outcome.terminal_state();
        let result = outcome.store_write_result();
        let result_class = StoreResultClass::from_terminal(terminal)
            .expect("store task must terminate in a declared result class");
        debug_assert_eq!(
            result_class,
            StoreResultClass::from_result(&result),
            "store terminal state must match its result class"
        );
        Self {
            terminal,
            outcome,
            result_class,
            result,
        }
    }
}
