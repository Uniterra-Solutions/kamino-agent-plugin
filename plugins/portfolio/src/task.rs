//! Portfolio read task state machine and terminal result classes.
//!
//! The plugin advances only through declared table cells while reading
//! sections and pagination internally. External callers receive the terminal
//! state, result class and shared evidence shape without knowing transport,
//! pagination or HTTP details.

use kamino_agent_data::contracts::{EvidenceOutcome, ExternalEvidence, StopReason};

kamino_agent_kernel::machine! {
    /// Portfolio read task: accepted -> reading sections/pages -> terminal class.
    pub portfolio_read_flow {
        initial: Accepted;
        states { Accepted, ReadingSections, ReadingPages, Finalizing }
        terminal {
            CompleteEvidence, PartialEvidence, Refused, UnavailableTimeout,
            Unsupported, StoppedByBudget, StoppedDuplicateCursor, Failed
        }
        events {
            Begin, NetworkUnsupported, BeginSection, PageLoaded, NextPage,
            SectionEnded, SectionFailed, DuplicateCursorStop, BudgetExhausted,
            Finalize, ReachComplete, ReachPartial, ReachRefused, ReachTimeout,
            ReachUnsupported, ReachBudget, ReachDuplicateCursor, ReachFailed
        }
        open { Accepted, ReadingSections, ReadingPages, Finalizing }
        transitions {
            Accepted {
                Begin => ReadingSections,
                NetworkUnsupported => Unsupported,
            }
            ReadingSections {
                BeginSection => ReadingPages,
                SectionEnded => ReadingSections,
                SectionFailed => ReadingSections,
                Finalize => Finalizing,
                ReachComplete => CompleteEvidence,
                ReachPartial => PartialEvidence,
                ReachRefused => Refused,
                ReachTimeout => UnavailableTimeout,
                ReachUnsupported => Unsupported,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
                ReachFailed => Failed,
            }
            ReadingPages {
                PageLoaded => ReadingPages,
                NextPage => ReadingPages,
                SectionEnded => ReadingSections,
                SectionFailed => ReadingSections,
                DuplicateCursorStop => ReadingSections,
                BudgetExhausted => ReadingSections,
                Finalize => Finalizing,
                ReachComplete => CompleteEvidence,
                ReachPartial => PartialEvidence,
                ReachRefused => Refused,
                ReachTimeout => UnavailableTimeout,
                ReachUnsupported => Unsupported,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
                ReachFailed => Failed,
            }
            Finalizing {
                ReachComplete => CompleteEvidence,
                ReachPartial => PartialEvidence,
                ReachRefused => Refused,
                ReachTimeout => UnavailableTimeout,
                ReachUnsupported => Unsupported,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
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
    StoppedByBudget,
    StoppedDuplicateCursor,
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
            Self::StoppedByBudget => portfolio_read_flow::State::StoppedByBudget,
            Self::StoppedDuplicateCursor => portfolio_read_flow::State::StoppedDuplicateCursor,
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
            portfolio_read_flow::State::StoppedByBudget => Some(Self::StoppedByBudget),
            portfolio_read_flow::State::StoppedDuplicateCursor => {
                Some(Self::StoppedDuplicateCursor)
            }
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
            PortfolioResultClass::StoppedByBudget,
            portfolio_read_flow::Event::ReachBudget,
        ),
        EvidenceOutcome::DuplicateCursor => (
            PortfolioResultClass::StoppedDuplicateCursor,
            portfolio_read_flow::Event::ReachDuplicateCursor,
        ),
        EvidenceOutcome::Failed => (
            PortfolioResultClass::Failed,
            portfolio_read_flow::Event::ReachFailed,
        ),
    }
}

/// Pure aggregation of stop reasons and gap evidence into the final outcome.
/// This mirrors the existing classification rules exactly.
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
                StopReason::DuplicateCursor => EvidenceOutcome::DuplicateCursor,
                StopReason::Unsupported => EvidenceOutcome::Unsupported,
                StopReason::SourceFailed => EvidenceOutcome::Failed,
                StopReason::PaginationInterrupted => EvidenceOutcome::Partial(first),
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
