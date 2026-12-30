//! Metrics read task state machine and terminal result classes.
//!
//! The task advances from request intake through per-key field lookup and
//! aggregation to a terminal class. Field answer quality (known, partial,
//! unavailable, undetermined/missing) stays in the typed answers while the
//! task machine reports only process state and result class.

use uniclaviger_data::contracts::ExternalEvidence;

use super::MetricsCollection;

uniclaviger_kernel::machine! {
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
        open {}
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
        reject {
            Accepted {
                BeginRequest, KnownAnswer, PartialAnswer, UndeterminedAnswer,
                UnavailableAnswer, Finalize, ReachComplete, ReachPartial,
                ReachUnsupported, ReachRefused, ReachTimeout, ReachBudget,
                ReachDuplicateCursor, ReachFailed
            }
            Requesting {
                Accept, KnownAnswer, PartialAnswer, UndeterminedAnswer,
                UnavailableAnswer, ReachComplete, ReachPartial, ReachUnsupported,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachFailed
            }
            LookingUp {
                Accept, ReachComplete, ReachPartial, ReachUnsupported,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachFailed
            }
            Aggregating {
                Accept, BeginRequest, KnownAnswer, PartialAnswer,
                UndeterminedAnswer, UnavailableAnswer, ReachComplete,
                ReachPartial, ReachUnsupported, ReachRefused, ReachTimeout,
                ReachBudget, ReachDuplicateCursor, ReachFailed
            }
            Finalizing {
                Accept, BeginRequest, KnownAnswer, PartialAnswer,
                UndeterminedAnswer, UnavailableAnswer, Finalize
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Metrics ReadObligationPnl operation: request -> one GET -> field
    /// interpretation -> terminal answer. Field, pricing and quality
    /// judgement stay in this owner; every non-terminal cell is declared and
    /// `open` is empty so illegal events keep returning `None`.
    pub read_obligation_pnl_flow {
        initial: Requested;
        states { Requested, Fetching, Deciding, Finalizing }
        terminal {
            Fields, NotProvided, WrongUnit, UnknownPeriod, BadShape,
            Refused, UnavailableTimeout, StoppedByBudget,
            StoppedDuplicateCursor, Unsupported, Failed
        }
        events {
            Get, SkipGet, LookupComplete, Decide, ReachFields,
            ReachNotProvided, ReachWrongUnit, ReachUnknownPeriod,
            ReachBadShape, ReachRefused, ReachTimeout, ReachBudget,
            ReachDuplicateCursor, ReachUnsupported, ReachFailed
        }
        open {}
        transitions {
            Requested {
                Get => Fetching,
                SkipGet => Deciding,
            }
            Fetching {
                LookupComplete => Deciding,
            }
            Deciding {
                Decide => Finalizing,
            }
            Finalizing {
                ReachFields => Fields,
                ReachNotProvided => NotProvided,
                ReachWrongUnit => WrongUnit,
                ReachUnknownPeriod => UnknownPeriod,
                ReachBadShape => BadShape,
                ReachRefused => Refused,
                ReachTimeout => UnavailableTimeout,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
                ReachUnsupported => Unsupported,
                ReachFailed => Failed,
            }
        }
        reject {
            Requested {
                LookupComplete, Decide, ReachFields, ReachNotProvided,
                ReachWrongUnit, ReachUnknownPeriod, ReachBadShape,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachUnsupported, ReachFailed
            }
            Fetching {
                Get, SkipGet, Decide, ReachFields, ReachNotProvided,
                ReachWrongUnit, ReachUnknownPeriod, ReachBadShape,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachUnsupported, ReachFailed
            }
            Deciding {
                Get, SkipGet, LookupComplete, ReachFields, ReachNotProvided,
                ReachWrongUnit, ReachUnknownPeriod, ReachBadShape,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachUnsupported, ReachFailed
            }
            Finalizing {
                Get, SkipGet, LookupComplete, Decide
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Metrics ReadVaultPnl operation: request -> one GET -> field
    /// interpretation -> terminal answer. Field, pricing and quality
    /// judgement stay in this owner; every non-terminal cell is declared and
    /// `open` is empty so illegal events keep returning `None`.
    pub read_vault_pnl_flow {
        initial: Requested;
        states { Requested, Fetching, Deciding, Finalizing }
        terminal {
            Fields, NotProvided, WrongUnit, UnknownPeriod, BadShape,
            Refused, UnavailableTimeout, StoppedByBudget,
            StoppedDuplicateCursor, Unsupported, Failed
        }
        events {
            Get, SkipGet, LookupComplete, Decide, ReachFields,
            ReachNotProvided, ReachWrongUnit, ReachUnknownPeriod,
            ReachBadShape, ReachRefused, ReachTimeout, ReachBudget,
            ReachDuplicateCursor, ReachUnsupported, ReachFailed
        }
        open {}
        transitions {
            Requested {
                Get => Fetching,
                SkipGet => Deciding,
            }
            Fetching {
                LookupComplete => Deciding,
            }
            Deciding {
                Decide => Finalizing,
            }
            Finalizing {
                ReachFields => Fields,
                ReachNotProvided => NotProvided,
                ReachWrongUnit => WrongUnit,
                ReachUnknownPeriod => UnknownPeriod,
                ReachBadShape => BadShape,
                ReachRefused => Refused,
                ReachTimeout => UnavailableTimeout,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
                ReachUnsupported => Unsupported,
                ReachFailed => Failed,
            }
        }
        reject {
            Requested {
                LookupComplete, Decide, ReachFields, ReachNotProvided,
                ReachWrongUnit, ReachUnknownPeriod, ReachBadShape,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachUnsupported, ReachFailed
            }
            Fetching {
                Get, SkipGet, Decide, ReachFields, ReachNotProvided,
                ReachWrongUnit, ReachUnknownPeriod, ReachBadShape,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachUnsupported, ReachFailed
            }
            Deciding {
                Get, SkipGet, LookupComplete, ReachFields, ReachNotProvided,
                ReachWrongUnit, ReachUnknownPeriod, ReachBadShape,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachUnsupported, ReachFailed
            }
            Finalizing {
                Get, SkipGet, LookupComplete, Decide
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Metrics ReadVaultMetrics operation: request -> one GET -> field
    /// interpretation -> terminal answer. Field, pricing and quality
    /// judgement stay in this owner; every non-terminal cell is declared and
    /// `open` is empty so illegal events keep returning `None`.
    pub read_vault_metrics_flow {
        initial: Requested;
        states { Requested, Fetching, Deciding, Finalizing }
        terminal {
            Fields, NotProvided, WrongUnit, UnknownPeriod, BadShape,
            Refused, UnavailableTimeout, StoppedByBudget,
            StoppedDuplicateCursor, Unsupported, Failed
        }
        events {
            Get, SkipGet, LookupComplete, Decide, ReachFields,
            ReachNotProvided, ReachWrongUnit, ReachUnknownPeriod,
            ReachBadShape, ReachRefused, ReachTimeout, ReachBudget,
            ReachDuplicateCursor, ReachUnsupported, ReachFailed
        }
        open {}
        transitions {
            Requested {
                Get => Fetching,
                SkipGet => Deciding,
            }
            Fetching {
                LookupComplete => Deciding,
            }
            Deciding {
                Decide => Finalizing,
            }
            Finalizing {
                ReachFields => Fields,
                ReachNotProvided => NotProvided,
                ReachWrongUnit => WrongUnit,
                ReachUnknownPeriod => UnknownPeriod,
                ReachBadShape => BadShape,
                ReachRefused => Refused,
                ReachTimeout => UnavailableTimeout,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
                ReachUnsupported => Unsupported,
                ReachFailed => Failed,
            }
        }
        reject {
            Requested {
                LookupComplete, Decide, ReachFields, ReachNotProvided,
                ReachWrongUnit, ReachUnknownPeriod, ReachBadShape,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachUnsupported, ReachFailed
            }
            Fetching {
                Get, SkipGet, Decide, ReachFields, ReachNotProvided,
                ReachWrongUnit, ReachUnknownPeriod, ReachBadShape,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachUnsupported, ReachFailed
            }
            Deciding {
                Get, SkipGet, LookupComplete, ReachFields, ReachNotProvided,
                ReachWrongUnit, ReachUnknownPeriod, ReachBadShape,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachUnsupported, ReachFailed
            }
            Finalizing {
                Get, SkipGet, LookupComplete, Decide
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Metrics ReadLiquidityPnl operation: request -> one GET -> field
    /// interpretation -> terminal answer. Field, pricing and quality
    /// judgement stay in this owner; every non-terminal cell is declared and
    /// `open` is empty so illegal events keep returning `None`.
    pub read_liquidity_pnl_flow {
        initial: Requested;
        states { Requested, Fetching, Deciding, Finalizing }
        terminal {
            Fields, NotProvided, WrongUnit, UnknownPeriod, BadShape,
            Refused, UnavailableTimeout, StoppedByBudget,
            StoppedDuplicateCursor, Unsupported, Failed
        }
        events {
            Get, SkipGet, LookupComplete, Decide, ReachFields,
            ReachNotProvided, ReachWrongUnit, ReachUnknownPeriod,
            ReachBadShape, ReachRefused, ReachTimeout, ReachBudget,
            ReachDuplicateCursor, ReachUnsupported, ReachFailed
        }
        open {}
        transitions {
            Requested {
                Get => Fetching,
                SkipGet => Deciding,
            }
            Fetching {
                LookupComplete => Deciding,
            }
            Deciding {
                Decide => Finalizing,
            }
            Finalizing {
                ReachFields => Fields,
                ReachNotProvided => NotProvided,
                ReachWrongUnit => WrongUnit,
                ReachUnknownPeriod => UnknownPeriod,
                ReachBadShape => BadShape,
                ReachRefused => Refused,
                ReachTimeout => UnavailableTimeout,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
                ReachUnsupported => Unsupported,
                ReachFailed => Failed,
            }
        }
        reject {
            Requested {
                LookupComplete, Decide, ReachFields, ReachNotProvided,
                ReachWrongUnit, ReachUnknownPeriod, ReachBadShape,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachUnsupported, ReachFailed
            }
            Fetching {
                Get, SkipGet, Decide, ReachFields, ReachNotProvided,
                ReachWrongUnit, ReachUnknownPeriod, ReachBadShape,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachUnsupported, ReachFailed
            }
            Deciding {
                Get, SkipGet, LookupComplete, ReachFields, ReachNotProvided,
                ReachWrongUnit, ReachUnknownPeriod, ReachBadShape,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachUnsupported, ReachFailed
            }
            Finalizing {
                Get, SkipGet, LookupComplete, Decide
            }
        }
    }
}

uniclaviger_kernel::machine! {
    /// Metrics ReadStrategyMetrics operation: request -> one GET -> field
    /// interpretation -> terminal answer. Field, pricing and quality
    /// judgement stay in this owner; every non-terminal cell is declared and
    /// `open` is empty so illegal events keep returning `None`.
    pub read_strategy_metrics_flow {
        initial: Requested;
        states { Requested, Fetching, Deciding, Finalizing }
        terminal {
            Fields, NotProvided, WrongUnit, UnknownPeriod, BadShape,
            Refused, UnavailableTimeout, StoppedByBudget,
            StoppedDuplicateCursor, Unsupported, Failed
        }
        events {
            Get, SkipGet, LookupComplete, Decide, ReachFields,
            ReachNotProvided, ReachWrongUnit, ReachUnknownPeriod,
            ReachBadShape, ReachRefused, ReachTimeout, ReachBudget,
            ReachDuplicateCursor, ReachUnsupported, ReachFailed
        }
        open {}
        transitions {
            Requested {
                Get => Fetching,
                SkipGet => Deciding,
            }
            Fetching {
                LookupComplete => Deciding,
            }
            Deciding {
                Decide => Finalizing,
            }
            Finalizing {
                ReachFields => Fields,
                ReachNotProvided => NotProvided,
                ReachWrongUnit => WrongUnit,
                ReachUnknownPeriod => UnknownPeriod,
                ReachBadShape => BadShape,
                ReachRefused => Refused,
                ReachTimeout => UnavailableTimeout,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
                ReachUnsupported => Unsupported,
                ReachFailed => Failed,
            }
        }
        reject {
            Requested {
                LookupComplete, Decide, ReachFields, ReachNotProvided,
                ReachWrongUnit, ReachUnknownPeriod, ReachBadShape,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachUnsupported, ReachFailed
            }
            Fetching {
                Get, SkipGet, Decide, ReachFields, ReachNotProvided,
                ReachWrongUnit, ReachUnknownPeriod, ReachBadShape,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachUnsupported, ReachFailed
            }
            Deciding {
                Get, SkipGet, LookupComplete, ReachFields, ReachNotProvided,
                ReachWrongUnit, ReachUnknownPeriod, ReachBadShape,
                ReachRefused, ReachTimeout, ReachBudget, ReachDuplicateCursor,
                ReachUnsupported, ReachFailed
            }
            Finalizing {
                Get, SkipGet, LookupComplete, Decide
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
