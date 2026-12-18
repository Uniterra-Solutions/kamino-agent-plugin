//! Portfolio read task state machine and terminal result classes.
//!
//! The plugin performs one GET request for all requested sections, translates
//! and checks the response sections, then reaches a terminal class. There is
//! no continuation state.

use kamino_agent_data::contracts::{EvidenceOutcome, ExternalEvidence, StopReason};

kamino_agent_kernel::machine! {
    /// Portfolio read task: accepted -> requesting -> translating -> terminal.
    pub portfolio_read_flow {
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
        open { Accepted, Requesting, Translating, Finalizing }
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
    pub fn terminal_state(self) -> portfolio_read_flow::State {
        match self {
            Self::CompleteEvidence => portfolio_read_flow::State::CompleteEvidence,
            Self::PartialEvidence => portfolio_read_flow::State::PartialEvidence,
            Self::Refused => portfolio_read_flow::State::Refused,
            Self::UnavailableTimeout => portfolio_read_flow::State::UnavailableTimeout,
            Self::Unsupported => portfolio_read_flow::State::Unsupported,
            Self::LimitReached => portfolio_read_flow::State::LimitReached,
            Self::Failed => portfolio_read_flow::State::Failed,
        }
    }

    pub fn from_terminal(state: portfolio_read_flow::State) -> Option<Self> {
        match state {
            portfolio_read_flow::State::CompleteEvidence => Some(Self::CompleteEvidence),
            portfolio_read_flow::State::PartialEvidence => Some(Self::PartialEvidence),
            portfolio_read_flow::State::Refused => Some(Self::Refused),
            portfolio_read_flow::State::UnavailableTimeout => Some(Self::UnavailableTimeout),
            portfolio_read_flow::State::Unsupported => Some(Self::Unsupported),
            portfolio_read_flow::State::LimitReached => Some(Self::LimitReached),
            portfolio_read_flow::State::Failed => Some(Self::Failed),
            _ => None,
        }
    }
}

/// Pure classification from the shared evidence outcome to the plugin's
/// terminal class and the event that reaches it.
pub(crate) fn classify_portfolio_outcome(
    outcome: EvidenceOutcome,
) -> (PortfolioResultClass, portfolio_read_flow::Event) {
    match outcome {
        EvidenceOutcome::Complete => (
            PortfolioResultClass::CompleteEvidence,
            portfolio_read_flow::Event::ReachComplete,
        ),
        EvidenceOutcome::Partial(_) => (
            PortfolioResultClass::PartialEvidence,
            portfolio_read_flow::Event::ReachPartial,
        ),
        EvidenceOutcome::Rejected => (
            PortfolioResultClass::Refused,
            portfolio_read_flow::Event::ReachRefused,
        ),
        EvidenceOutcome::TimedOut => (
            PortfolioResultClass::UnavailableTimeout,
            portfolio_read_flow::Event::ReachTimeout,
        ),
        EvidenceOutcome::Unsupported => (
            PortfolioResultClass::Unsupported,
            portfolio_read_flow::Event::ReachUnsupported,
        ),
        EvidenceOutcome::LimitReached => (
            PortfolioResultClass::LimitReached,
            portfolio_read_flow::Event::ReachLimitReached,
        ),
        EvidenceOutcome::Failed => (
            PortfolioResultClass::Failed,
            portfolio_read_flow::Event::ReachFailed,
        ),
        _ => (
            PortfolioResultClass::Failed,
            portfolio_read_flow::Event::ReachFailed,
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
    pub terminal: portfolio_read_flow::State,
    pub result_class: PortfolioResultClass,
    pub evidence: ExternalEvidence,
}

impl PortfolioTaskOutcome {
    pub fn new(terminal: portfolio_read_flow::State, evidence: ExternalEvidence) -> Self {
        let result_class = PortfolioResultClass::from_terminal(terminal)
            .expect("portfolio task must terminate in a declared result class");
        Self {
            terminal,
            result_class,
            evidence,
        }
    }
}
