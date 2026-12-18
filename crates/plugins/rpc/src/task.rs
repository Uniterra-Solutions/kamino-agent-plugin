//! RPC exchange task state machine and terminal result classes.
//!
//! The machine advances from acceptance through sending, receiving, decoding
//! and finalizing to a terminal class. It contains no waiting, retry or backoff
//! state; timeout, retry and backoff are Host scheduling outside the machine.

use crate::RpcCallOutcome;

kamino_agent_kernel::machine! {
    /// Generic RPC exchange: accepted -> send -> receive -> decode -> terminal.
    pub rpc_exchange_flow {
        initial: Accepted;
        states { Accepted, Sending, Receiving, Decoding, Finalizing }
        terminal {
            Complete, UnavailableTimeout, Refused, StoppedByBudget,
            StoppedDuplicateCursor, Failed, Unsupported
        }
        events {
            Accept, Send, Receive, Decode, TransportTimedOut, TransportFailed,
            HttpRefused, BudgetExhausted, DuplicateCursorStop, DecodeFailed,
            UnsupportedQuery, ReachComplete, ReachTimeout, ReachRefused,
            ReachBudget, ReachDuplicateCursor, ReachFailed, ReachUnsupported
        }
        open { Accepted, Sending, Receiving, Decoding, Finalizing }
        transitions {
            Accepted {
                Accept => Sending,
            }
            Sending {
                Send => Receiving,
                TransportTimedOut => Receiving,
                TransportFailed => Receiving,
            }
            Receiving {
                Receive => Decoding,
                HttpRefused => Decoding,
                UnsupportedQuery => Decoding,
            }
            Decoding {
                Decode => Finalizing,
                DecodeFailed => Finalizing,
                BudgetExhausted => Finalizing,
                DuplicateCursorStop => Finalizing,
            }
            Finalizing {
                ReachComplete => Complete,
                ReachTimeout => UnavailableTimeout,
                ReachRefused => Refused,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
                ReachFailed => Failed,
                ReachUnsupported => Unsupported,
            }
        }
    }
}

kamino_agent_kernel::data! {
    /// Terminal result classes exposed by the RPC exchange task.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum RpcResultClass {
        Complete,
        UnavailableTimeout,
        Refused,
        StoppedByBudget,
        StoppedDuplicateCursor,
        Failed,
        Unsupported,
    }
}

impl RpcResultClass {
    pub fn terminal_state(self) -> rpc_exchange_flow::State {
        match self {
            Self::Complete => rpc_exchange_flow::State::Complete,
            Self::UnavailableTimeout => rpc_exchange_flow::State::UnavailableTimeout,
            Self::Refused => rpc_exchange_flow::State::Refused,
            Self::StoppedByBudget => rpc_exchange_flow::State::StoppedByBudget,
            Self::StoppedDuplicateCursor => rpc_exchange_flow::State::StoppedDuplicateCursor,
            Self::Failed => rpc_exchange_flow::State::Failed,
            Self::Unsupported => rpc_exchange_flow::State::Unsupported,
        }
    }

    pub fn from_terminal(state: rpc_exchange_flow::State) -> Option<Self> {
        match state {
            rpc_exchange_flow::State::Complete => Some(Self::Complete),
            rpc_exchange_flow::State::UnavailableTimeout => Some(Self::UnavailableTimeout),
            rpc_exchange_flow::State::Refused => Some(Self::Refused),
            rpc_exchange_flow::State::StoppedByBudget => Some(Self::StoppedByBudget),
            rpc_exchange_flow::State::StoppedDuplicateCursor => Some(Self::StoppedDuplicateCursor),
            rpc_exchange_flow::State::Failed => Some(Self::Failed),
            rpc_exchange_flow::State::Unsupported => Some(Self::Unsupported),
            _ => None,
        }
    }
}

/// Terminal outcome of one RPC exchange task invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcTaskOutcome {
    pub terminal: rpc_exchange_flow::State,
    pub result_class: RpcResultClass,
    pub outcome: RpcCallOutcome,
}

impl RpcTaskOutcome {
    pub fn new(terminal: rpc_exchange_flow::State, outcome: RpcCallOutcome) -> Self {
        let result_class = RpcResultClass::from_terminal(terminal)
            .expect("rpc exchange task must terminate in a declared result class");
        Self {
            terminal,
            result_class,
            outcome,
        }
    }
}
