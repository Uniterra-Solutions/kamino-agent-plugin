//! RPC transaction-submit task state machine and result classes.
//!
//! The machine accepts discrete events only. It has no sleep, retry, polling
//! or backoff state: timeout, retry and backoff scheduling belong to the Host
//! outside this task. Plugins return only these typed result classes, never a
//! control retryable decision; the Host retry table selects retry versus stop.
//! Every failure terminates with a fixed result class and never turns into an
//! empty success.

use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::shapes::Slot;
use uniclaviger_data::write::SimulationOutcome;
use uniclaviger_kernel::machine;

use crate::{Blockhash, SolanaRpcTransport, TxSubmitConfig, TxSubmitError};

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
        open {}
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
        reject {
            Accepted {
                Dispatch, Refuse, Receive, DecodeOk, DecodeFailed,
                HttpRateLimited, HttpServerFailed, HttpRefused,
                TransportTimeout, TransportFailed, TransportReset,
                ReachComplete, ReachUnsupported, ReachRateLimited,
                ReachServerError, ReachTimedOut, ReachConnectionFailed,
                ReachConnectionReset, ReachRefused, ReachMalformed, ReachFailed
            }
            Dispatching {
                Accept, RejectUnsupported, Receive, DecodeOk, DecodeFailed,
                HttpRateLimited, HttpServerFailed, HttpRefused,
                ReachComplete, ReachUnsupported, ReachRateLimited,
                ReachServerError, ReachTimedOut, ReachConnectionFailed,
                ReachConnectionReset, ReachRefused, ReachMalformed, ReachFailed
            }
            Receiving {
                Accept, RejectUnsupported, Dispatch, Refuse, DecodeOk,
                DecodeFailed, TransportTimeout, TransportFailed, TransportReset,
                ReachComplete, ReachUnsupported, ReachRateLimited,
                ReachServerError, ReachTimedOut, ReachConnectionFailed,
                ReachConnectionReset, ReachRefused, ReachMalformed, ReachFailed
            }
            Decoding {
                Accept, RejectUnsupported, Dispatch, Refuse, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused,
                TransportTimeout, TransportFailed, TransportReset,
                ReachComplete, ReachUnsupported, ReachRateLimited,
                ReachServerError, ReachTimedOut, ReachConnectionFailed,
                ReachConnectionReset, ReachRefused, ReachMalformed, ReachFailed
            }
            Finalizing {
                Accept, RejectUnsupported, Dispatch, Refuse, Receive, DecodeOk,
                DecodeFailed, HttpRateLimited, HttpServerFailed, HttpRefused,
                TransportTimeout, TransportFailed, TransportReset
            }
        }
    }
}

machine! {
    /// ReadBlockhash operation: one mainnet getLatestBlockhash exchange with
    /// an explicit optional minimum context floor. Non-mainnet stops before
    /// any dispatch; a response context below the floor is ContextTooOld and
    /// every other chain/transport/decode failure is ChainFailed with the
    /// unchanged typed result classification. Every other cell is an explicit
    /// reject returning `None`.
    pub read_blockhash_flow {
        initial: Accepted;
        states { Accepted, Dispatching, Receiving, Decoding, Finalizing }
        terminal { Blockhash, ContextTooOld, ChainFailed }
        events {
            Accept, RejectUnsupported, Refuse, Dispatch, Receive, DecodeOk,
            DecodeFailed, DecodeContextTooOld, HttpRateLimited,
            HttpServerFailed, HttpRefused, TransportTimeout, TransportFailed,
            TransportReset, ReachBlockhash, ReachContextTooOld, ReachChainFailed
        }
        open {}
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
                DecodeContextTooOld => Finalizing,
            }
            Finalizing {
                ReachBlockhash => Blockhash,
                ReachContextTooOld => ContextTooOld,
                ReachChainFailed => ChainFailed,
            }
        }
        reject {
            Accepted {
                Refuse, Dispatch, Receive, DecodeOk, DecodeFailed,
                DecodeContextTooOld, HttpRateLimited, HttpServerFailed,
                HttpRefused, TransportTimeout, TransportFailed, TransportReset,
                ReachBlockhash, ReachContextTooOld, ReachChainFailed
            }
            Dispatching {
                Accept, RejectUnsupported, Receive, DecodeOk, DecodeFailed,
                DecodeContextTooOld, HttpRateLimited, HttpServerFailed,
                HttpRefused, ReachBlockhash, ReachContextTooOld, ReachChainFailed
            }
            Receiving {
                Accept, RejectUnsupported, Refuse, Dispatch, DecodeOk,
                DecodeFailed, DecodeContextTooOld, TransportTimeout,
                TransportFailed, TransportReset, ReachBlockhash,
                ReachContextTooOld, ReachChainFailed
            }
            Decoding {
                Accept, RejectUnsupported, Refuse, Dispatch, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused,
                TransportTimeout, TransportFailed, TransportReset,
                ReachBlockhash, ReachContextTooOld, ReachChainFailed
            }
            Finalizing {
                Accept, RejectUnsupported, Refuse, Dispatch, Receive, DecodeOk,
                DecodeFailed, DecodeContextTooOld, HttpRateLimited,
                HttpServerFailed, HttpRefused, TransportTimeout,
                TransportFailed, TransportReset
            }
        }
    }
}

/// Input to one ReadBlockhash operation. The minimum context floor is
/// explicit: `None` requests no `minContextSlot` (bridge path), `Some(slot)`
/// carries the floor and rejects a zero slot locally before any request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReadBlockhashRequest {
    pub min_context_slot: Option<Slot>,
}

/// Outcome of one ReadBlockhash operation. The terminal state answers
/// `Blockhash`, `ContextTooOld` or `ChainFailed`; `result_class` and `error`
/// retain the unchanged typed classification for the Host retry table and
/// surrounding error mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadBlockhashOutcome {
    pub terminal: read_blockhash_flow::State,
    pub result_class: TxSubmitResultClass,
    pub blockhash: Option<Blockhash>,
    pub error: Option<TxSubmitError>,
}

impl ReadBlockhashOutcome {
    pub fn result_class(&self) -> TxSubmitResultClass {
        self.result_class
    }

    pub fn into_result(self) -> Result<Blockhash, TxSubmitError> {
        match (self.blockhash, self.error) {
            (Some(blockhash), _) => Ok(blockhash),
            (None, Some(error)) => Err(error),
            (None, None) => Err(TxSubmitError::MalformedResponse),
        }
    }

    pub fn into_process_result(self) -> ProcessResult<Blockhash> {
        match (self.blockhash, self.error) {
            (Some(blockhash), _) => ProcessResult::Completed(blockhash),
            (None, Some(error)) => error.into_process_result(),
            (None, None) => TxSubmitError::MalformedResponse.into_process_result(),
        }
    }
}

/// The single public ReadBlockhash operation handle: one closed machine
/// performs one `getLatestBlockhash` exchange with an explicit context floor
/// and answers `Blockhash`, `ContextTooOld` or `ChainFailed`.
pub struct ReadBlockhashTask<'a> {
    transport: &'a dyn SolanaRpcTransport,
    config: &'a TxSubmitConfig,
}

impl<'a> ReadBlockhashTask<'a> {
    pub fn new(transport: &'a dyn SolanaRpcTransport, config: &'a TxSubmitConfig) -> Self {
        Self { transport, config }
    }

    /// Execute one ReadBlockhash operation through its declared state machine.
    pub fn run(&self, request: &ReadBlockhashRequest) -> ReadBlockhashOutcome {
        crate::rpc::read_blockhash(self.transport, self.config, request.min_context_slot)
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

/// Bounded raw diagnostic extracted from one Solana simulateTransaction
/// response. Carries only what the RPC returned for this call; Host layers
/// sanitize, bound and classify it before projecting any outward diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SimulationDiagnostic {
    pub rpc_error_code: Option<i64>,
    pub rpc_error_message: Option<String>,
    pub rpc_error_data: Option<String>,
    pub simulation_err: Option<String>,
    pub logs: Vec<String>,
    pub units_consumed: Option<u64>,
}

impl SimulationDiagnostic {
    pub fn is_empty(&self) -> bool {
        self.rpc_error_code.is_none()
            && self.rpc_error_message.is_none()
            && self.rpc_error_data.is_none()
            && self.simulation_err.is_none()
            && self.logs.is_empty()
            && self.units_consumed.is_none()
    }
}

/// Result of one detailed simulation call: the unchanged fixed outcome plus an
/// optional diagnostic when the RPC returned structured error/log details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimulationCallOutcome {
    pub outcome: TxSubmitOutcome<SimulationOutcome>,
    pub diagnostic: Option<SimulationDiagnostic>,
}

/// Outcome of one tx-submit RPC call. A success carries `result`; every failure
/// carries `error` and never fabricates an empty result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxSubmitOutcome<T> {
    pub terminal: tx_submit_flow::State,
    pub result_class: TxSubmitResultClass,
    pub result: Option<T>,
    pub error: Option<TxSubmitError>,
    pub diagnostic: Option<SimulationDiagnostic>,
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
