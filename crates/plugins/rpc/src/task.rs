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

kamino_agent_kernel::machine! {
    /// Complete position snapshot read: endpoint check -> network check ->
    /// full scan -> consistent batch -> terminal. No waiting or scheduling
    /// state lives in the table.
    pub position_read_flow {
        initial: Accepted;
        states {
            Accepted, EndpointCheck, NetworkCheck, Scanning, Batching, Finalizing
        }
        terminal {
            Complete, Unsupported, Refused, StoppedByBudget,
            StoppedDuplicateCursor, Unavailable, Failed
        }
        events {
            Accept, EndpointRejected, EndpointAccepted,
            NetworkRejected, NetworkStopped, NetworkVerified,
            ScanComplete, ScanStopped,
            BatchComplete, BatchStopped,
            ReachComplete, ReachUnsupported, ReachRefused, ReachBudget,
            ReachDuplicateCursor, ReachUnavailable, ReachFailed
        }
        open { Accepted, EndpointCheck, NetworkCheck, Scanning, Batching, Finalizing }
        transitions {
            Accepted {
                Accept => EndpointCheck,
            }
            EndpointCheck {
                EndpointRejected => Finalizing,
                EndpointAccepted => NetworkCheck,
            }
            NetworkCheck {
                NetworkRejected => Finalizing,
                NetworkStopped => Finalizing,
                NetworkVerified => Scanning,
            }
            Scanning {
                ScanComplete => Batching,
                ScanStopped => Finalizing,
            }
            Batching {
                BatchComplete => Finalizing,
                BatchStopped => Finalizing,
            }
            Finalizing {
                ReachComplete => Complete,
                ReachUnsupported => Unsupported,
                ReachRefused => Refused,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
                ReachUnavailable => Unavailable,
                ReachFailed => Failed,
            }
        }
    }
}

kamino_agent_kernel::machine! {
    /// Single final getMultipleAccounts batch: validate retained request ->
    /// one confirmed RPC exchange -> decode all accounts -> terminal. No
    /// scanning, retry, sleep, endpoint switch or scheduling state lives here.
    pub position_batch_flow {
        initial: Accepted;
        states { Accepted, Validating, Sending, Receiving, Decoding, Finalizing }
        terminal {
            Complete, Unsupported, Refused, StoppedByBudget,
            StoppedDuplicateCursor, Unavailable, Failed
        }
        events {
            Accept, RequestValid, RequestInvalid,
            Send, TransportTimedOut, TransportFailed,
            Receive, HttpRefused, UnsupportedQuery,
            Decode, DecodeFailed, BudgetExhausted,
            ReachComplete, ReachUnsupported, ReachRefused, ReachBudget,
            ReachDuplicateCursor, ReachUnavailable, ReachFailed
        }
        open { Accepted, Validating, Sending, Receiving, Decoding, Finalizing }
        transitions {
            Accepted {
                Accept => Validating,
            }
            Validating {
                RequestValid => Sending,
                RequestInvalid => Finalizing,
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
            }
            Finalizing {
                ReachComplete => Complete,
                ReachUnsupported => Unsupported,
                ReachRefused => Refused,
                ReachBudget => StoppedByBudget,
                ReachDuplicateCursor => StoppedDuplicateCursor,
                ReachUnavailable => Unavailable,
                ReachFailed => Failed,
            }
        }
    }
}

kamino_agent_kernel::data! {
    /// Terminal result classes exposed by the complete position read task.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum PositionReadResultClass {
        Complete,
        UnavailableTimeout,
        Refused,
        StoppedByBudget,
        StoppedDuplicateCursor,
        Failed,
        Unsupported,
    }
}

impl PositionReadResultClass {
    pub fn terminal_state(self) -> position_read_flow::State {
        match self {
            Self::Complete => position_read_flow::State::Complete,
            Self::UnavailableTimeout => position_read_flow::State::Unavailable,
            Self::Refused => position_read_flow::State::Refused,
            Self::StoppedByBudget => position_read_flow::State::StoppedByBudget,
            Self::StoppedDuplicateCursor => position_read_flow::State::StoppedDuplicateCursor,
            Self::Failed => position_read_flow::State::Failed,
            Self::Unsupported => position_read_flow::State::Unsupported,
        }
    }

    pub fn from_terminal(state: position_read_flow::State) -> Option<Self> {
        match state {
            position_read_flow::State::Complete => Some(Self::Complete),
            position_read_flow::State::Unavailable => Some(Self::UnavailableTimeout),
            position_read_flow::State::Refused => Some(Self::Refused),
            position_read_flow::State::StoppedByBudget => Some(Self::StoppedByBudget),
            position_read_flow::State::StoppedDuplicateCursor => Some(Self::StoppedDuplicateCursor),
            position_read_flow::State::Failed => Some(Self::Failed),
            position_read_flow::State::Unsupported => Some(Self::Unsupported),
            _ => None,
        }
    }
}
