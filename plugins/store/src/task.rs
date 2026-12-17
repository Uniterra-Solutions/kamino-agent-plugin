//! Conditional store write task state machine, pure write planning and
//! terminal result classes.
//!
//! The task advances through directory preparation, cross-process locking,
//! revision checking, temp-file write + atomic replacement (or cleared
//! revision marker), directory sync and verification. It never overwrites on
//! failure and reports only the four terminal store answers.

use kamino_agent_component_wallet_binding::binding::binding_is_bound;
use kamino_agent_data::contracts::{
    BindingChange, ConditionalWriteProposal, StoreWriteResult, WriteConflict,
};
use kamino_agent_data::shapes::{Binding, Revision};

kamino_agent_kernel::machine! {
    /// Conditional store write: lock -> check revision -> write/clear ->
    /// verify -> applied/conflict/not submitted/uncertain.
    pub store_write_flow {
        initial: Accepted;
        states {
            Accepted, Locking, ReadingVersion, CheckingRevision, Encoding,
            WritingTemp, Replacing, Verifying
        }
        terminal { Applied, Conflict, NotSubmitted, Uncertain }
        events {
            Begin, DirectoryFailed, LockAcquired, LockFailed, VersionRead,
            VersionReadFailed, RevisionCurrent, RevisionConflict, UnchangedNoop,
            Encoded, EncodeFailed, TempWritten, TempWriteFailed, Replaced,
            ClearedMarkerWritten, ReplaceFailed, Verified, VerifyFailed,
            DirectorySyncFailed
        }
        open {
            Accepted, Locking, ReadingVersion, CheckingRevision, Encoding,
            WritingTemp, Replacing, Verifying
        }
        transitions {
            Accepted {
                Begin => Locking,
                DirectoryFailed => NotSubmitted,
            }
            Locking {
                LockAcquired => ReadingVersion,
                LockFailed => NotSubmitted,
            }
            ReadingVersion {
                VersionRead => CheckingRevision,
                VersionReadFailed => NotSubmitted,
            }
            CheckingRevision {
                RevisionCurrent => Encoding,
                RevisionConflict => Conflict,
                UnchangedNoop => Applied,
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
                Verified => Applied,
                VerifyFailed => Uncertain,
                DirectorySyncFailed => Uncertain,
            }
        }
    }
}

kamino_agent_kernel::machine! {
    /// Read-binding task: accepted -> reading -> completed/error class.
    pub store_read_flow {
        initial: Accepted;
        states { Accepted, Reading }
        terminal { Completed, Unavailable, Failed }
        events { Begin, ReadOk, ReadUnavailable, ReadFailed }
        open { Accepted, Reading }
        transitions {
            Accepted {
                Begin => Reading,
            }
            Reading {
                ReadOk => Completed,
                ReadUnavailable => Unavailable,
                ReadFailed => Failed,
            }
        }
    }
}

/// Terminal outcome of one read-binding task invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreReadOutcome {
    pub terminal: store_read_flow::State,
    pub result: kamino_agent_data::contracts::ProcessResult<Binding>,
}

impl StoreReadOutcome {
    pub fn new(
        terminal: store_read_flow::State,
        result: kamino_agent_data::contracts::ProcessResult<Binding>,
    ) -> Self {
        Self { terminal, result }
    }
}

/// Pure plan for a conditional write given the current binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConditionalWritePlan {
    NoOp(Revision),
    Conflict(WriteConflict),
    Write(Binding),
}

pub fn plan_conditional_write(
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
        BindingChange::Clear if !binding_is_bound(current) => {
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

/// Terminal result classes exposed by the store conditional write task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StoreResultClass {
    Applied,
    Conflict,
    NotSubmitted,
    Uncertain,
}

impl StoreResultClass {
    pub fn terminal_state(self) -> store_write_flow::State {
        match self {
            Self::Applied => store_write_flow::State::Applied,
            Self::Conflict => store_write_flow::State::Conflict,
            Self::NotSubmitted => store_write_flow::State::NotSubmitted,
            Self::Uncertain => store_write_flow::State::Uncertain,
        }
    }

    pub fn from_terminal(state: store_write_flow::State) -> Option<Self> {
        match state {
            store_write_flow::State::Applied => Some(Self::Applied),
            store_write_flow::State::Conflict => Some(Self::Conflict),
            store_write_flow::State::NotSubmitted => Some(Self::NotSubmitted),
            store_write_flow::State::Uncertain => Some(Self::Uncertain),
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
    pub terminal: store_write_flow::State,
    pub result_class: StoreResultClass,
    pub result: StoreWriteResult,
}

impl StoreTaskOutcome {
    pub fn new(terminal: store_write_flow::State, result: StoreWriteResult) -> Self {
        let result_class = StoreResultClass::from_terminal(terminal)
            .expect("store task must terminate in a declared result class");
        debug_assert_eq!(
            result_class,
            StoreResultClass::from_result(&result),
            "store terminal state must match its result class"
        );
        Self {
            terminal,
            result_class,
            result,
        }
    }
}
