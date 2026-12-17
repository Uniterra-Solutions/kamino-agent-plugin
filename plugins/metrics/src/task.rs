//! Metrics read task state machine and terminal result classes.
//!
//! The task advances from request intake through per-key field lookup and
//! aggregation to a terminal class. Field answer quality (known, partial,
//! unavailable, undetermined/missing) stays in the typed answers while the
//! task machine reports only process state and result class.

use kamino_agent_data::contracts::{EvidenceOutcome, ExternalEvidence, StopReason};

use super::MetricsCollection;

kamino_agent_kernel::machine! {
    /// Metrics read task: request -> per-key lookup -> terminal answers class.
    pub metrics_read_flow {
        initial: Accepted;
        states { Accepted, Requesting, LookingUp, Aggregating, Finalizing }
        terminal {
            CompleteAnswers, PartialAnswers, Unsupported, Refused,
            UnavailableTimeout, StoppedByBudget, StoppedDuplicateCursor, Failed
        }
        events {
            Accept, BeginRequest, KnownAnswer, PartialAnswer, UndeterminedAnswer,
            UnavailableAnswer, Finalize, ReachComplete, ReachPartial,
            ReachUnsupported, ReachRefused, ReachTimeout, ReachBudget,
            ReachDuplicateCursor, ReachFailed
        }
        open { Accepted, Requesting, LookingUp, Aggregating, Finalizing }
        transitions {
            Accepted {
                Accept => Requesting,
            }
            Requesting {
                BeginRequest => LookingUp,
                Finalize => Aggregating,
            }
            LookingUp {
                BeginRequest => LookingUp,
                KnownAnswer => LookingUp,
                PartialAnswer => LookingUp,
                UndeterminedAnswer => LookingUp,
                UnavailableAnswer => LookingUp,
                Finalize => Aggregating,
            }
            Aggregating {
                Finalize => Finalizing,
            }
            Finalizing {
                ReachComplete => CompleteAnswers,
                ReachPartial => PartialAnswers,
                ReachUnsupported => Unsupported,
                ReachRefused => Refused,
                ReachTimeout => UnavailableTimeout,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
                ReachFailed => Failed,
            }
        }
    }
}

/// Terminal result classes exposed by the metrics read task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MetricsResultClass {
    CompleteAnswers,
    PartialAnswers,
    Unsupported,
    Refused,
    UnavailableTimeout,
    StoppedByBudget,
    StoppedDuplicateCursor,
    Failed,
}

impl MetricsResultClass {
    pub fn terminal_state(self) -> metrics_read_flow::State {
        match self {
            Self::CompleteAnswers => metrics_read_flow::State::CompleteAnswers,
            Self::PartialAnswers => metrics_read_flow::State::PartialAnswers,
            Self::Unsupported => metrics_read_flow::State::Unsupported,
            Self::Refused => metrics_read_flow::State::Refused,
            Self::UnavailableTimeout => metrics_read_flow::State::UnavailableTimeout,
            Self::StoppedByBudget => metrics_read_flow::State::StoppedByBudget,
            Self::StoppedDuplicateCursor => metrics_read_flow::State::StoppedDuplicateCursor,
            Self::Failed => metrics_read_flow::State::Failed,
        }
    }

    pub fn from_terminal(state: metrics_read_flow::State) -> Option<Self> {
        match state {
            metrics_read_flow::State::CompleteAnswers => Some(Self::CompleteAnswers),
            metrics_read_flow::State::PartialAnswers => Some(Self::PartialAnswers),
            metrics_read_flow::State::Unsupported => Some(Self::Unsupported),
            metrics_read_flow::State::Refused => Some(Self::Refused),
            metrics_read_flow::State::UnavailableTimeout => Some(Self::UnavailableTimeout),
            metrics_read_flow::State::StoppedByBudget => Some(Self::StoppedByBudget),
            metrics_read_flow::State::StoppedDuplicateCursor => Some(Self::StoppedDuplicateCursor),
            metrics_read_flow::State::Failed => Some(Self::Failed),
            _ => None,
        }
    }
}

/// Pure aggregation of per-field stop reasons and usable facts into the
/// evidence outcome, preserving the existing rules.
pub(crate) fn aggregate_metrics_outcome(
    first_stop: Option<StopReason>,
    usable_fact: bool,
) -> EvidenceOutcome {
    match first_stop {
        None => EvidenceOutcome::Complete,
        Some(stop) if usable_fact => EvidenceOutcome::Partial(stop),
        Some(stop) => evidence_outcome(stop),
    }
}

pub(crate) fn evidence_outcome(stop: StopReason) -> EvidenceOutcome {
    match stop {
        StopReason::Timeout => EvidenceOutcome::TimedOut,
        StopReason::Rejected => EvidenceOutcome::Rejected,
        StopReason::LimitReached => EvidenceOutcome::LimitReached,
        StopReason::DuplicateCursor => EvidenceOutcome::DuplicateCursor,
        StopReason::Unsupported => EvidenceOutcome::Unsupported,
        StopReason::PaginationInterrupted | StopReason::SourceFailed => EvidenceOutcome::Failed,
    }
}

/// Pure classification from shared evidence outcome to terminal class/event.
pub(crate) fn classify_metrics_outcome(
    outcome: EvidenceOutcome,
) -> (MetricsResultClass, metrics_read_flow::Event) {
    match outcome {
        EvidenceOutcome::Complete => (
            MetricsResultClass::CompleteAnswers,
            metrics_read_flow::Event::ReachComplete,
        ),
        EvidenceOutcome::Partial(_) => (
            MetricsResultClass::PartialAnswers,
            metrics_read_flow::Event::ReachPartial,
        ),
        EvidenceOutcome::Unsupported => (
            MetricsResultClass::Unsupported,
            metrics_read_flow::Event::ReachUnsupported,
        ),
        EvidenceOutcome::Rejected => (
            MetricsResultClass::Refused,
            metrics_read_flow::Event::ReachRefused,
        ),
        EvidenceOutcome::TimedOut => (
            MetricsResultClass::UnavailableTimeout,
            metrics_read_flow::Event::ReachTimeout,
        ),
        EvidenceOutcome::LimitReached => (
            MetricsResultClass::StoppedByBudget,
            metrics_read_flow::Event::ReachBudget,
        ),
        EvidenceOutcome::DuplicateCursor => (
            MetricsResultClass::StoppedDuplicateCursor,
            metrics_read_flow::Event::ReachDuplicateCursor,
        ),
        EvidenceOutcome::Failed => (
            MetricsResultClass::Failed,
            metrics_read_flow::Event::ReachFailed,
        ),
    }
}

/// Terminal outcome of one metrics read task invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricsTaskOutcome {
    pub terminal: metrics_read_flow::State,
    pub result_class: MetricsResultClass,
    pub collection: MetricsCollection,
}

impl MetricsTaskOutcome {
    pub fn new(terminal: metrics_read_flow::State, collection: MetricsCollection) -> Self {
        let result_class = MetricsResultClass::from_terminal(terminal)
            .expect("metrics task must terminate in a declared result class");
        Self {
            terminal,
            result_class,
            collection,
        }
    }

    pub fn evidence(&self) -> &ExternalEvidence {
        &self.collection.evidence
    }
}
