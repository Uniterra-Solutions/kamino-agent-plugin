//! RPC transaction-submit task state machine and result classes.
//!
//! The machine accepts discrete events only. It has no sleep, retry, polling
//! or backoff state: timeout, retry and backoff scheduling belong to the Host
//! outside this task. Every failure terminates with a fixed result class and
//! never turns into an empty success.

use kamino_agent_data::contracts::ProcessResult;
use kamino_agent_kernel::machine;

use crate::TxSubmitError;

machine! {
    /// One mainnet RPC call: accepted -> dispatch -> receive -> decode ->
    /// terminal. Non-mainnet configurations stop before any dispatch.
    pub tx_submit_flow {
        initial: Accepted;
        states { Accepted, Dispatching, Receiving, Decoding, Finalizing }
        terminal {
            Complete, UnsupportedNetwork, RateLimited, ServerError, TimedOut,
            ConnectionFailed, ConnectionReset, Refused, Malformed, Failed
        }
        events {
            Accept, RejectUnsupported, Dispatch, Refuse, Receive, DecodeOk,
            DecodeFailed, HttpRateLimited, HttpServerFailed, HttpRefused,
            TransportTimeout, TransportFailed, TransportReset, ReachComplete,
            ReachUnsupported, ReachRateLimited, ReachServerError, ReachTimedOut,
            ReachConnectionFailed, ReachConnectionReset, ReachRefused,
            ReachMalformed, ReachFailed
        }
        open { Accepted, Dispatching, Receiving, Decoding, Finalizing }
        transitions {
            Accepted {
                Accept => Dispatching,
                RejectUnsupported => Finalizing,
            }
            Dispatching {
                Dispatch => Receiving,
                Refuse => Finalizing,
                TransportTimeout => Finalizing,
                TransportFailed => Finalizing,
                TransportReset => Finalizing,
            }
            Receiving {
                Receive => Decoding,
                HttpRateLimited => Finalizing,
                HttpServerFailed => Finalizing,
                HttpRefused => Finalizing,
            }
            Decoding {
                DecodeOk => Finalizing,
                DecodeFailed => Finalizing,
            }
            Finalizing {
                ReachComplete => Complete,
                ReachUnsupported => UnsupportedNetwork,
                ReachRateLimited => RateLimited,
                ReachServerError => ServerError,
                ReachTimedOut => TimedOut,
                ReachConnectionFailed => ConnectionFailed,
                ReachConnectionReset => ConnectionReset,
                ReachRefused => Refused,
                ReachMalformed => Malformed,
                ReachFailed => Failed,
            }
        }
    }
}

/// Terminal result classes for one RPC transaction-submit call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TxSubmitResultClass {
    Complete,
    UnsupportedNetwork,
    RateLimited,
    ServerError,
    TimedOut,
    ConnectionFailed,
    ConnectionReset,
    Refused,
    Malformed,
    Failed,
}

impl TxSubmitResultClass {
    pub fn terminal_state(self) -> tx_submit_flow::State {
        match self {
            Self::Complete => tx_submit_flow::State::Complete,
            Self::UnsupportedNetwork => tx_submit_flow::State::UnsupportedNetwork,
            Self::RateLimited => tx_submit_flow::State::RateLimited,
            Self::ServerError => tx_submit_flow::State::ServerError,
            Self::TimedOut => tx_submit_flow::State::TimedOut,
            Self::ConnectionFailed => tx_submit_flow::State::ConnectionFailed,
            Self::ConnectionReset => tx_submit_flow::State::ConnectionReset,
            Self::Refused => tx_submit_flow::State::Refused,
            Self::Malformed => tx_submit_flow::State::Malformed,
            Self::Failed => tx_submit_flow::State::Failed,
        }
    }

    pub fn from_terminal(state: tx_submit_flow::State) -> Option<Self> {
        match state {
            tx_submit_flow::State::Complete => Some(Self::Complete),
            tx_submit_flow::State::UnsupportedNetwork => Some(Self::UnsupportedNetwork),
            tx_submit_flow::State::RateLimited => Some(Self::RateLimited),
            tx_submit_flow::State::ServerError => Some(Self::ServerError),
            tx_submit_flow::State::TimedOut => Some(Self::TimedOut),
            tx_submit_flow::State::ConnectionFailed => Some(Self::ConnectionFailed),
            tx_submit_flow::State::ConnectionReset => Some(Self::ConnectionReset),
            tx_submit_flow::State::Refused => Some(Self::Refused),
            tx_submit_flow::State::Malformed => Some(Self::Malformed),
            tx_submit_flow::State::Failed => Some(Self::Failed),
            _ => None,
        }
    }
}

/// Outcome of one tx-submit RPC call. A success carries `result`; every failure
/// carries `error` and never fabricates an empty result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxSubmitOutcome<T> {
    pub terminal: tx_submit_flow::State,
    pub result_class: TxSubmitResultClass,
    pub result: Option<T>,
    pub error: Option<TxSubmitError>,
}

impl<T> TxSubmitOutcome<T> {
    pub fn into_result(self) -> Result<T, TxSubmitError> {
        match (self.result, self.error) {
            (Some(result), _) => Ok(result),
            (None, Some(error)) => Err(error),
            (None, None) => Err(TxSubmitError::MalformedResponse),
        }
    }

    pub fn into_process_result(self) -> ProcessResult<T> {
        match (self.result, self.error) {
            (Some(result), _) => ProcessResult::Completed(result),
            (None, Some(error)) => error.into_process_result(),
            (None, None) => TxSubmitError::MalformedResponse.into_process_result(),
        }
    }
}
