//! Portfolio ReadSections operation machine and terminal result classes.
//!
//! The plugin performs one GET request for all requested sections, translates
//! and checks the response sections, then reaches a terminal answer. Complete
//! evidence is `Sections`; partial evidence, bad shapes and missing sections
//! map onto the existing result classes without changing evidence. Every
//! non-terminal cell is declared or explicitly rejected; there are no open
//! states.

use uniclaviger_data::contracts::{EvidenceOutcome, ExternalEvidence, StopReason};

uniclaviger_kernel::machine! {
    /// Portfolio read task: accepted -> requesting -> translating -> terminal.
    pub read_sections_flow {
        initial: Accepted;
        states { Accepted, Requesting, Translating, Finalizing }
        terminal {
            CompleteEvidence, PartialEvidence, Refused, UnavailableTimeout,
            Unsupported, LimitReached, Failed
        }
        events {
            Begin, NetworkUnsupported, ResponseReceived, RequestFailed,
            SectionsChecked, Finalize, ReachComplete, ReachPartial, ReachRefused,
            ReachTimeout, ReachUnsupported, ReachLimitReached, ReachFailed
        }
        open {}
        transitions {
            Accepted {
                Begin => Requesting,
                NetworkUnsupported => Unsupported,
            }
            Requesting {
                ResponseReceived => Translating,
                RequestFailed => Finalizing,
            }
            Translating {
                SectionsChecked => Finalizing,
            }
            Finalizing {
                Finalize => Finalizing,
                ReachComplete => CompleteEvidence,
                ReachPartial => PartialEvidence,
                ReachRefused => Refused,
                ReachTimeout => UnavailableTimeout,
                ReachUnsupported => Unsupported,
                ReachLimitReached => LimitReached,
                ReachFailed => Failed,
            }
        }
        reject {
            Accepted {
                ResponseReceived, RequestFailed, SectionsChecked, Finalize,
                ReachComplete, ReachPartial, ReachRefused, ReachTimeout,
                ReachUnsupported, ReachLimitReached, ReachFailed
            }
            Requesting {
                Begin, NetworkUnsupported, SectionsChecked, Finalize,
                ReachComplete, ReachPartial, ReachRefused, ReachTimeout,
                ReachUnsupported, ReachLimitReached, ReachFailed
            }
            Translating {
                Begin, NetworkUnsupported, ResponseReceived, RequestFailed,
                Finalize, ReachComplete, ReachPartial, ReachRefused,
                ReachTimeout, ReachUnsupported, ReachLimitReached, ReachFailed
            }
            Finalizing {
                Begin, NetworkUnsupported, ResponseReceived, RequestFailed,
                SectionsChecked
            }
        }
    }
}

/// Terminal result classes exposed by the portfolio read task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PortfolioResultClass {
    CompleteEvidence,
    PartialEvidence,
    Refused,
    UnavailableTimeout,
    Unsupported,
    LimitReached,
    Failed,
}

impl PortfolioResultClass {
    pub fn terminal_state(self) -> read_sections_flow::State {
        match self {
            Self::CompleteEvidence => read_sections_flow::State::CompleteEvidence,
            Self::PartialEvidence => read_sections_flow::State::PartialEvidence,
            Self::Refused => read_sections_flow::State::Refused,
            Self::UnavailableTimeout => read_sections_flow::State::UnavailableTimeout,
            Self::Unsupported => read_sections_flow::State::Unsupported,
            Self::LimitReached => read_sections_flow::State::LimitReached,
            Self::Failed => read_sections_flow::State::Failed,
        }
    }

    pub fn from_terminal(state: read_sections_flow::State) -> Option<Self> {
        match state {
            read_sections_flow::State::CompleteEvidence => Some(Self::CompleteEvidence),
            read_sections_flow::State::PartialEvidence => Some(Self::PartialEvidence),
            read_sections_flow::State::Refused => Some(Self::Refused),
            read_sections_flow::State::UnavailableTimeout => Some(Self::UnavailableTimeout),
            read_sections_flow::State::Unsupported => Some(Self::Unsupported),
            read_sections_flow::State::LimitReached => Some(Self::LimitReached),
            read_sections_flow::State::Failed => Some(Self::Failed),
            _ => None,
        }
    }
}

/// Pure classification from the shared evidence outcome to the plugin's
/// terminal class and the event that reaches it.
pub(crate) fn classify_portfolio_outcome(
    outcome: EvidenceOutcome,
) -> (PortfolioResultClass, read_sections_flow::Event) {
    match outcome {
        EvidenceOutcome::Complete => (
            PortfolioResultClass::CompleteEvidence,
            read_sections_flow::Event::ReachComplete,
        ),
        EvidenceOutcome::Partial(_) => (
            PortfolioResultClass::PartialEvidence,
            read_sections_flow::Event::ReachPartial,
        ),
        EvidenceOutcome::Rejected => (
            PortfolioResultClass::Refused,
            read_sections_flow::Event::ReachRefused,
        ),
        EvidenceOutcome::TimedOut => (
            PortfolioResultClass::UnavailableTimeout,
            read_sections_flow::Event::ReachTimeout,
        ),
        EvidenceOutcome::Unsupported => (
            PortfolioResultClass::Unsupported,
            read_sections_flow::Event::ReachUnsupported,
        ),
        EvidenceOutcome::LimitReached => (
            PortfolioResultClass::LimitReached,
            read_sections_flow::Event::ReachLimitReached,
        ),
        EvidenceOutcome::Failed => (
            PortfolioResultClass::Failed,
            read_sections_flow::Event::ReachFailed,
        ),
        _ => (
            PortfolioResultClass::Failed,
            read_sections_flow::Event::ReachFailed,
        ),
    }
}

/// Pure aggregation of stop reasons and gap evidence into the final outcome.
pub(crate) fn aggregate_portfolio_outcome(
    first_stop: Option<StopReason>,
    all_stops_equal: bool,
    had_responded: bool,
    had_gap_issue: bool,
) -> EvidenceOutcome {
    if let Some(first) = first_stop {
        if had_responded {
            return EvidenceOutcome::Partial(first);
        }
        if all_stops_equal {
            match first {
                StopReason::Timeout => EvidenceOutcome::TimedOut,
                StopReason::Rejected => EvidenceOutcome::Rejected,
                StopReason::LimitReached => EvidenceOutcome::LimitReached,
                StopReason::Unsupported => EvidenceOutcome::Unsupported,
                StopReason::SourceFailed => EvidenceOutcome::Failed,
                _ => EvidenceOutcome::Partial(first),
            }
        } else {
            EvidenceOutcome::Partial(first)
        }
    } else if had_gap_issue {
        EvidenceOutcome::Partial(StopReason::SourceFailed)
    } else {
        EvidenceOutcome::Complete
    }
}

/// Terminal outcome of one portfolio read task invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortfolioTaskOutcome {
    pub terminal: read_sections_flow::State,
    pub result_class: PortfolioResultClass,
    pub evidence: ExternalEvidence,
}

impl PortfolioTaskOutcome {
    pub fn new(terminal: read_sections_flow::State, evidence: ExternalEvidence) -> Self {
        let result_class = PortfolioResultClass::from_terminal(terminal)
            .expect("portfolio task must terminate in a declared result class");
        Self {
            terminal,
            result_class,
            evidence,
        }
    }
}
