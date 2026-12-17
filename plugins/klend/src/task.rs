//! KLend read task state machine and terminal result classes.
//!
//! Scanning pages, decoding obligations, validating ownership and converting
//! reserves all advance through declared table cells. The caller receives only
//! the terminal state, result class and shared evidence.

use kamino_agent_data::contracts::{EvidenceOutcome, ExternalEvidence};

kamino_agent_kernel::machine! {
    /// KLend read task: accepted -> scan/decode/validate/convert -> terminal.
    pub klend_read_flow {
        initial: Accepted;
        states { Accepted, ScanningPages, Decoding, Validating, Converting, Finalizing }
        terminal {
            EvidenceComplete, EvidenceWithDifferences, Undecidable, Failed,
            Refused, UnavailableTimeout, StoppedByBudget, StoppedDuplicateCursor,
            Unsupported
        }
        events {
            Accept, ScanPage, NextPage, ScanComplete, ScanInterrupted, ScanFailed,
            CursorRepeated, ScanLimitReached, AccountReceived, DecodeSucceeded,
            DecodeFailed, OwnerValidated, OwnerRejected, ReserveLoaded,
            ReserveFailed, ConversionDone, ConversionFailed, Finalize,
            ReachEvidence, ReachDifferences, ReachUndecidable, ReachFailed,
            ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
            ReachUnsupported
        }
        open { Accepted, ScanningPages, Decoding, Validating, Converting, Finalizing }
        transitions {
            Accepted {
                Accept => ScanningPages,
            }
            ScanningPages {
                ScanPage => ScanningPages,
                NextPage => ScanningPages,
                ScanComplete => Decoding,
                ScanInterrupted => Decoding,
                ScanFailed => Decoding,
                CursorRepeated => Decoding,
                ScanLimitReached => Decoding,
            }
            Decoding {
                AccountReceived => Decoding,
                DecodeSucceeded => Validating,
                DecodeFailed => Validating,
                OwnerValidated => Validating,
                OwnerRejected => Validating,
                Finalize => Finalizing,
            }
            Validating {
                AccountReceived => Decoding,
                DecodeSucceeded => Validating,
                DecodeFailed => Validating,
                OwnerValidated => Validating,
                OwnerRejected => Validating,
                ReserveLoaded => Converting,
                ReserveFailed => Converting,
                ConversionDone => Validating,
                ConversionFailed => Validating,
                Finalize => Finalizing,
            }
            Converting {
                ReserveLoaded => Converting,
                ReserveFailed => Converting,
                ConversionDone => Validating,
                ConversionFailed => Validating,
                AccountReceived => Decoding,
                Finalize => Finalizing,
            }
            Finalizing {
                ReachEvidence => EvidenceComplete,
                ReachDifferences => EvidenceWithDifferences,
                ReachUndecidable => Undecidable,
                ReachFailed => Failed,
                ReachRefused => Refused,
                ReachTimeout => UnavailableTimeout,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
                ReachUnsupported => Unsupported,
            }
        }
    }
}

/// Terminal result classes exposed by the KLend read task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KlendResultClass {
    EvidenceComplete,
    EvidenceWithDifferences,
    Undecidable,
    Failed,
    Refused,
    UnavailableTimeout,
    StoppedByBudget,
    StoppedDuplicateCursor,
    Unsupported,
}

impl KlendResultClass {
    pub fn terminal_state(self) -> klend_read_flow::State {
        match self {
            Self::EvidenceComplete => klend_read_flow::State::EvidenceComplete,
            Self::EvidenceWithDifferences => klend_read_flow::State::EvidenceWithDifferences,
            Self::Undecidable => klend_read_flow::State::Undecidable,
            Self::Failed => klend_read_flow::State::Failed,
            Self::Refused => klend_read_flow::State::Refused,
            Self::UnavailableTimeout => klend_read_flow::State::UnavailableTimeout,
            Self::StoppedByBudget => klend_read_flow::State::StoppedByBudget,
            Self::StoppedDuplicateCursor => klend_read_flow::State::StoppedDuplicateCursor,
            Self::Unsupported => klend_read_flow::State::Unsupported,
        }
    }

    pub fn from_terminal(state: klend_read_flow::State) -> Option<Self> {
        match state {
            klend_read_flow::State::EvidenceComplete => Some(Self::EvidenceComplete),
            klend_read_flow::State::EvidenceWithDifferences => Some(Self::EvidenceWithDifferences),
            klend_read_flow::State::Undecidable => Some(Self::Undecidable),
            klend_read_flow::State::Failed => Some(Self::Failed),
            klend_read_flow::State::Refused => Some(Self::Refused),
            klend_read_flow::State::UnavailableTimeout => Some(Self::UnavailableTimeout),
            klend_read_flow::State::StoppedByBudget => Some(Self::StoppedByBudget),
            klend_read_flow::State::StoppedDuplicateCursor => Some(Self::StoppedDuplicateCursor),
            klend_read_flow::State::Unsupported => Some(Self::Unsupported),
            _ => None,
        }
    }
}

/// Pure classification from shared evidence outcome to terminal class/event.
/// `processing_undecidable` distinguishes a completed scan whose only accounts
/// failed decoding/validation (undecidable evidence) from a source failure.
pub(crate) fn classify_klend_outcome(
    outcome: EvidenceOutcome,
    processing_undecidable: bool,
) -> (KlendResultClass, klend_read_flow::Event) {
    match outcome {
        EvidenceOutcome::Complete => (
            KlendResultClass::EvidenceComplete,
            klend_read_flow::Event::ReachEvidence,
        ),
        EvidenceOutcome::Partial(_) => (
            KlendResultClass::EvidenceWithDifferences,
            klend_read_flow::Event::ReachDifferences,
        ),
        EvidenceOutcome::Failed if processing_undecidable => (
            KlendResultClass::Undecidable,
            klend_read_flow::Event::ReachUndecidable,
        ),
        EvidenceOutcome::Failed => (
            KlendResultClass::Failed,
            klend_read_flow::Event::ReachFailed,
        ),
        EvidenceOutcome::Rejected => (
            KlendResultClass::Refused,
            klend_read_flow::Event::ReachRefused,
        ),
        EvidenceOutcome::TimedOut => (
            KlendResultClass::UnavailableTimeout,
            klend_read_flow::Event::ReachTimeout,
        ),
        EvidenceOutcome::LimitReached => (
            KlendResultClass::StoppedByBudget,
            klend_read_flow::Event::ReachBudget,
        ),
        EvidenceOutcome::DuplicateCursor => (
            KlendResultClass::StoppedDuplicateCursor,
            klend_read_flow::Event::ReachDuplicateCursor,
        ),
        EvidenceOutcome::Unsupported => (
            KlendResultClass::Unsupported,
            klend_read_flow::Event::ReachUnsupported,
        ),
    }
}

/// Terminal outcome of one KLend read task invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KlendTaskOutcome {
    pub terminal: klend_read_flow::State,
    pub result_class: KlendResultClass,
    pub evidence: ExternalEvidence,
}

impl KlendTaskOutcome {
    pub fn new(terminal: klend_read_flow::State, evidence: ExternalEvidence) -> Self {
        let result_class = KlendResultClass::from_terminal(terminal)
            .expect("klend task must terminate in a declared result class");
        Self {
            terminal,
            result_class,
            evidence,
        }
    }
}
