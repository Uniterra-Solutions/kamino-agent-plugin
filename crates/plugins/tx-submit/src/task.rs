//! RPC transaction-submit task state machine and result classes.
//!
//! The machine accepts discrete events only. It has no sleep, retry, polling
//! or backoff state: timeout, retry and backoff scheduling belong to the Host
//! outside this task. Plugins return only these typed result classes, never a
//! control retryable decision; the Host retry table selects retry versus stop.
//! Every failure terminates with a fixed result class and never turns into an
//! empty success.

use uniclaviger_data::bridge::{
    BRIDGE_DIAGNOSTIC_MAX_ERROR_DATA_CHARS, BRIDGE_DIAGNOSTIC_MAX_LOG_CHARS,
    BRIDGE_DIAGNOSTIC_MAX_LOG_TOTAL_CHARS, BRIDGE_DIAGNOSTIC_MAX_LOGS,
    BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS, BridgeSimulationDiagnosticCategory,
    BridgeSimulationDiagnostics,
};
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::position::{PositionAccountSnapshot, SimulationReceipt};
use uniclaviger_data::shapes::Slot;
use uniclaviger_data::write::{
    MessageDigest, SignatureBytes, SignedTransaction, SimulationOutcome, UnsignedMessage,
    WriteErrorCode,
};
use uniclaviger_kernel::machine;

use crate::{
    Blockhash, FeeQuote, RentExemption, SendOutcome, SignatureStatuses, SolanaRpcTransport,
    TxSubmitConfig, TxSubmitError,
};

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
    /// SendFrozen operation: one mainnet sendTransaction exchange of the exact
    /// frozen signed transaction. It is the single owner of the broadcast
    /// response classification: accepted, duplicate, possibly-sent,
    /// rejected (known preflight write code), chain-failed (local refusal) or
    /// known-reject (provider JSON-RPC error response). It never retries,
    /// resends, rebuilds bytes or decides Host resend budgets. Every other cell
    /// is an explicit reject returning `None`.
    pub send_frozen_flow {
        initial: Requested;
        states { Requested, Sending }
        terminal {
            Accepted, Duplicate, PossiblySent, Rejected, ChainFailed, KnownReject
        }
        events {
            Begin, Accepted, Duplicate, PossiblySent, Rejected, ChainFailed,
            KnownReject
        }
        open {}
        transitions {
            Requested {
                Begin => Sending,
            }
            Sending {
                Accepted => Accepted,
                Duplicate => Duplicate,
                PossiblySent => PossiblySent,
                Rejected => Rejected,
                ChainFailed => ChainFailed,
                KnownReject => KnownReject,
            }
        }
        reject {
            Requested {
                Accepted, Duplicate, PossiblySent, Rejected, ChainFailed,
                KnownReject
            }
            Sending { Begin }
        }
    }
}

machine! {
    /// QuerySignature operation: one mainnet getSignatureStatuses exchange for
    /// the supplied signatures preserving answer order. It never retries,
    /// polls, backs off or classifies delivery scheduling. Every other cell is
    /// an explicit reject returning `None`.
    pub query_signature_flow {
        initial: Requested;
        states { Requested, Querying }
        terminal { Queried, ChainFailed }
        events { Begin, Queried, Failed }
        open {}
        transitions {
            Requested {
                Begin => Querying,
            }
            Querying {
                Queried => Queried,
                Failed => ChainFailed,
            }
        }
        reject {
            Requested { Queried, Failed }
            Querying { Begin }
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

/// Outcome of one SendFrozen operation with unchanged result classification
/// and bounded raw diagnostic for the Host projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendFrozenOutcome {
    pub terminal: send_frozen_flow::State,
    pub result_class: TxSubmitResultClass,
    pub result: Option<SendOutcome>,
    pub error: Option<TxSubmitError>,
    pub diagnostic: Option<SimulationDiagnostic>,
}

impl SendFrozenOutcome {
    pub fn into_result(self) -> Result<SendOutcome, TxSubmitError> {
        match (self.result, self.error) {
            (Some(result), _) => Ok(result),
            (None, Some(error)) => Err(error),
            (None, None) => Err(TxSubmitError::MalformedResponse),
        }
    }
}

impl SendFrozenOutcome {
    /// Bounded bridge diagnostic projection owned by this Solana RPC adapter.
    pub fn bridge_diagnostics(&self) -> Option<BridgeSimulationDiagnostics> {
        use BridgeSimulationDiagnosticCategory as C;
        let raw = self.diagnostic.as_ref();
        let (category, fallback) = if let Some(SendOutcome::Rejected { code }) = self.result {
            let category = match code {
                WriteErrorCode::BlockhashExpired | WriteErrorCode::InsufficientRentBalance => {
                    C::Precondition
                }
                _ => C::ProgramRejected,
            };
            (category, code.as_str())
        } else {
            let error = self.error?;
            match error {
                TxSubmitError::JsonRpcError { .. } => {
                    (C::RpcRejected, "Solana RPC rejected the request")
                }
                TxSubmitError::Timeout => (C::Timeout, "Solana RPC request timed out"),
                TxSubmitError::ConnectionFailed
                | TxSubmitError::ConnectionReset
                | TxSubmitError::ServerError
                | TxSubmitError::RateLimited => {
                    (C::TransportError, "Solana RPC service or transport failed")
                }
                TxSubmitError::HttpRejected { .. } => {
                    (C::HttpRejected, "Solana RPC rejected the HTTP request")
                }
                TxSubmitError::MalformedResponse => {
                    (C::MalformedResponse, "Solana RPC response was malformed")
                }
                TxSubmitError::UnsupportedNetwork => {
                    (C::Precondition, "Solana network is not mainnet-beta")
                }
                _ => (C::LocalValidation, "Solana request failed local validation"),
            }
        };
        let message = raw
            .and_then(|value| value.rpc_error_message.as_deref())
            .and_then(|text| sanitize_diagnostic_text(text, BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS))
            .or_else(|| sanitize_diagnostic_text(fallback, BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS));
        let rpc_code = raw
            .and_then(|value| value.rpc_error_code)
            .or(match self.error {
                Some(TxSubmitError::JsonRpcError { code }) => Some(code),
                _ => None,
            });
        let http_status = match self.error {
            Some(TxSubmitError::HttpRejected { status }) => Some(status),
            _ => None,
        };
        let mut diagnostics =
            BridgeSimulationDiagnostics::new(category, rpc_code, message, Vec::new(), None).ok()?;
        if let Some(status) = http_status {
            diagnostics = diagnostics.with_http_status(status);
        }
        if let Some(data) = raw
            .and_then(|value| value.rpc_error_data.as_deref())
            .and_then(|text| sanitize_diagnostic_text(text, BRIDGE_DIAGNOSTIC_MAX_ERROR_DATA_CHARS))
        {
            diagnostics = diagnostics.with_rpc_error_data(data);
        }
        Some(diagnostics)
    }
}

fn sanitize_diagnostic_text(raw: &str, max_chars: usize) -> Option<String> {
    let mut out = String::new();
    let mut pending_space = false;
    for token in raw.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        let sensitive = token.contains("://")
            || token.contains('@')
            || token.contains('?')
            || token.contains('&')
            || token.contains('=')
            || lower.contains("authorization")
            || lower.contains("bearer");
        let token = if sensitive { "[redacted]" } else { token };
        if pending_space && !out.is_empty() {
            out.push(' ');
        }
        pending_space = false;
        if out.chars().count() >= max_chars {
            break;
        }
        let remaining = max_chars - out.chars().count();
        let piece: String = token
            .chars()
            .filter(|ch| !ch.is_control())
            .take(remaining)
            .collect();
        if !piece.is_empty() {
            out.push_str(&piece);
            pending_space = true;
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn classify_simulation_diagnostic(
    raw: &SimulationDiagnostic,
) -> BridgeSimulationDiagnosticCategory {
    if raw.rpc_error_code.is_some() || raw.rpc_error_message.is_some() {
        return BridgeSimulationDiagnosticCategory::RpcRequestError;
    }
    let text = format!(
        "{}\n{}",
        raw.simulation_err.as_deref().unwrap_or(""),
        raw.logs.join("\n")
    )
    .to_ascii_lowercase();
    let has = |needle: &str| text.contains(needle);
    if has("accountnotfound")
        || has("account not found")
        || has("insufficient funds")
        || has("insufficient lamports")
        || has("insufficient rent")
        || has("rent exempt")
        || has("blockhash not found")
        || has("blockhash expired")
    {
        BridgeSimulationDiagnosticCategory::Precondition
    } else if raw.simulation_err.is_some() || !raw.logs.is_empty() {
        BridgeSimulationDiagnosticCategory::ProgramRejected
    } else {
        BridgeSimulationDiagnosticCategory::Other
    }
}

fn bridge_simulation_diagnostics(
    raw: &SimulationDiagnostic,
) -> Option<BridgeSimulationDiagnostics> {
    if raw.is_empty() {
        return None;
    }
    let category = classify_simulation_diagnostic(raw);
    let raw_message = raw
        .rpc_error_message
        .as_deref()
        .or(raw.simulation_err.as_deref());
    let message = raw_message
        .and_then(|text| sanitize_diagnostic_text(text, BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS));
    let mut logs = Vec::new();
    let mut total = 0usize;
    for line in raw.logs.iter().take(BRIDGE_DIAGNOSTIC_MAX_LOGS) {
        let Some(clean) = sanitize_diagnostic_text(line, BRIDGE_DIAGNOSTIC_MAX_LOG_CHARS) else {
            continue;
        };
        let chars = clean.chars().count();
        if total.saturating_add(chars) > BRIDGE_DIAGNOSTIC_MAX_LOG_TOTAL_CHARS {
            break;
        }
        total += chars;
        logs.push(clean);
    }
    let diagnostics = BridgeSimulationDiagnostics::new(
        category,
        raw.rpc_error_code,
        message,
        logs,
        raw.units_consumed,
    )
    .ok()?;
    Some(
        match raw
            .rpc_error_data
            .as_deref()
            .and_then(|text| sanitize_diagnostic_text(text, BRIDGE_DIAGNOSTIC_MAX_ERROR_DATA_CHARS))
        {
            Some(data) => diagnostics.with_rpc_error_data(data),
            None => diagnostics,
        },
    )
}

fn bridge_simulation_diagnostics_from_tx_error(
    error: TxSubmitError,
    raw: Option<&SimulationDiagnostic>,
) -> Option<BridgeSimulationDiagnostics> {
    if let Some(raw) = raw
        && let Some(diagnostics) = bridge_simulation_diagnostics(raw)
    {
        return Some(diagnostics);
    }
    let (category, message) = match error {
        TxSubmitError::JsonRpcError { .. } => (
            BridgeSimulationDiagnosticCategory::RpcRequestError,
            "Solana RPC rejected the simulation request",
        ),
        TxSubmitError::InvalidRequest => (
            BridgeSimulationDiagnosticCategory::RpcRequestError,
            "local simulate transaction request was invalid",
        ),
        TxSubmitError::MalformedResponse => (
            BridgeSimulationDiagnosticCategory::RpcRequestError,
            "Solana RPC returned a malformed simulateTransaction response",
        ),
        TxSubmitError::Timeout
        | TxSubmitError::ConnectionFailed
        | TxSubmitError::ConnectionReset
        | TxSubmitError::ServerError
        | TxSubmitError::RateLimited
        | TxSubmitError::HttpRejected { .. } => (
            BridgeSimulationDiagnosticCategory::RpcUnavailable,
            "Solana RPC transport failed during simulation",
        ),
        _ => (
            BridgeSimulationDiagnosticCategory::Other,
            "simulation failed before a structured RPC response was available",
        ),
    };
    let code = match error {
        TxSubmitError::JsonRpcError { code } => Some(code),
        _ => None,
    };
    BridgeSimulationDiagnostics::new(category, code, Some(message.to_string()), Vec::new(), None)
        .ok()
}

fn bridge_simulation_diagnostics_from_write_error(
    error: WriteErrorCode,
    units_consumed: Option<u64>,
    raw: Option<&SimulationDiagnostic>,
) -> Option<BridgeSimulationDiagnostics> {
    if let Some(raw) = raw
        && let Some(diagnostics) = bridge_simulation_diagnostics(raw)
    {
        let units = diagnostics.units_consumed().or(units_consumed);
        let rebuilt = BridgeSimulationDiagnostics::new(
            diagnostics.category(),
            diagnostics.rpc_error_code(),
            diagnostics.message().map(str::to_string),
            diagnostics.logs().to_vec(),
            units,
        )
        .ok()?;
        return Some(match diagnostics.rpc_error_data() {
            Some(data) => rebuilt.with_rpc_error_data(data.to_string()),
            None => rebuilt,
        });
    }
    let category = match error {
        WriteErrorCode::BlockhashExpired | WriteErrorCode::InsufficientRentBalance => {
            BridgeSimulationDiagnosticCategory::Precondition
        }
        _ => BridgeSimulationDiagnosticCategory::ProgramRejected,
    };
    BridgeSimulationDiagnostics::new(
        category,
        None,
        Some(error.as_str().to_string()),
        Vec::new(),
        units_consumed,
    )
    .ok()
}

/// The single public SendFrozen operation handle: one closed machine sends the
/// exact frozen signed transaction once.
pub struct SendFrozenTask<'a> {
    transport: &'a dyn SolanaRpcTransport,
    config: &'a TxSubmitConfig,
}

impl<'a> SendFrozenTask<'a> {
    pub fn new(transport: &'a dyn SolanaRpcTransport, config: &'a TxSubmitConfig) -> Self {
        Self { transport, config }
    }

    pub fn run(&self, signed: &SignedTransaction) -> SendFrozenOutcome {
        let state = send_frozen_flow::State::Requested
            .step(send_frozen_flow::Event::Begin)
            .expect("send_frozen_flow accepts Begin from Requested");
        let commitment = self.config.commitment();
        let signed_for_build = signed.clone();
        let signed_for_parse = signed.clone();
        let outcome = crate::rpc::call_send(
            self.transport,
            self.config,
            move || {
                Ok((
                    "sendTransaction",
                    crate::rpc::send_params(&signed_for_build, commitment),
                ))
            },
            move |root| crate::rpc::parse_send(root, &signed_for_parse),
        );
        let (event, terminal) = classify_send_frozen(&outcome);
        let terminal_state = state
            .step(event)
            .expect("send_frozen_flow declares the classified terminal");
        debug_assert_eq!(terminal_state, terminal);
        SendFrozenOutcome {
            terminal,
            result_class: outcome.result_class,
            result: outcome.result,
            error: outcome.error,
            diagnostic: outcome.diagnostic,
        }
    }
}

fn classify_send_frozen(
    outcome: &TxSubmitOutcome<SendOutcome>,
) -> (send_frozen_flow::Event, send_frozen_flow::State) {
    match &outcome.result {
        Some(SendOutcome::Accepted { .. }) => (
            send_frozen_flow::Event::Accepted,
            send_frozen_flow::State::Accepted,
        ),
        Some(SendOutcome::DuplicateAccepted { .. }) => (
            send_frozen_flow::Event::Duplicate,
            send_frozen_flow::State::Duplicate,
        ),
        Some(SendOutcome::Rejected { .. }) => (
            send_frozen_flow::Event::Rejected,
            send_frozen_flow::State::Rejected,
        ),
        None => match outcome.error {
            Some(TxSubmitError::JsonRpcError { .. }) => (
                send_frozen_flow::Event::KnownReject,
                send_frozen_flow::State::KnownReject,
            ),
            Some(
                TxSubmitError::Timeout
                | TxSubmitError::ConnectionFailed
                | TxSubmitError::ConnectionReset
                | TxSubmitError::RateLimited
                | TxSubmitError::ServerError
                | TxSubmitError::HttpRejected { .. }
                | TxSubmitError::MalformedResponse
                | TxSubmitError::SignatureMismatch,
            ) => (
                send_frozen_flow::Event::PossiblySent,
                send_frozen_flow::State::PossiblySent,
            ),
            _ => (
                send_frozen_flow::Event::ChainFailed,
                send_frozen_flow::State::ChainFailed,
            ),
        },
    }
}

/// Outcome of one QuerySignature operation with unchanged result
/// classification and bounded raw diagnostic for the Host projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuerySignatureOutcome {
    pub terminal: query_signature_flow::State,
    pub result_class: TxSubmitResultClass,
    pub result: Option<SignatureStatuses>,
    pub error: Option<TxSubmitError>,
    pub diagnostic: Option<SimulationDiagnostic>,
}

impl QuerySignatureOutcome {
    pub fn into_result(self) -> Result<SignatureStatuses, TxSubmitError> {
        match (self.result, self.error) {
            (Some(result), _) => Ok(result),
            (None, Some(error)) => Err(error),
            (None, None) => Err(TxSubmitError::MalformedResponse),
        }
    }
}

/// The single public QuerySignature operation handle: one closed machine reads
/// signature statuses for the supplied signatures once.
pub struct QuerySignatureTask<'a> {
    transport: &'a dyn SolanaRpcTransport,
    config: &'a TxSubmitConfig,
}

impl<'a> QuerySignatureTask<'a> {
    pub fn new(transport: &'a dyn SolanaRpcTransport, config: &'a TxSubmitConfig) -> Self {
        Self { transport, config }
    }

    pub fn run(&self, signatures: &[SignatureBytes]) -> QuerySignatureOutcome {
        let state = query_signature_flow::State::Requested
            .step(query_signature_flow::Event::Begin)
            .expect("query_signature_flow accepts Begin from Requested");
        let expected = signatures.len();
        let outcome = crate::rpc::call(
            self.transport,
            self.config,
            move || {
                if signatures.is_empty() || signatures.len() > 256 {
                    return Err(TxSubmitError::InvalidRequest);
                }
                Ok((
                    "getSignatureStatuses",
                    crate::rpc::signature_statuses_params(signatures),
                ))
            },
            move |root| crate::rpc::parse_signature_statuses(root, expected),
        );
        let (event, terminal) = if outcome.result.is_some() {
            (
                query_signature_flow::Event::Queried,
                query_signature_flow::State::Queried,
            )
        } else {
            (
                query_signature_flow::Event::Failed,
                query_signature_flow::State::ChainFailed,
            )
        };
        let terminal_state = state
            .step(event)
            .expect("query_signature_flow declares the classified terminal");
        debug_assert_eq!(terminal_state, terminal);
        QuerySignatureOutcome {
            terminal,
            result_class: outcome.result_class,
            result: outcome.result,
            error: outcome.error,
            diagnostic: outcome.diagnostic,
        }
    }
}

machine! {
    /// QuoteFee operation: one mainnet getFeeForMessage exchange for the exact
    /// v0 message with an explicit optional context floor and optional lamport
    /// bound. A response context below the floor is ContextTooOld; every other
    /// refusal or chain failure is PreflightRejected with the unchanged typed
    /// result classification. Every other cell is an explicit reject returning
    /// `None`.
    pub quote_fee_flow {
        initial: Accepted;
        states { Accepted, Dispatching, Receiving, Decoding, Finalizing }
        terminal { Fee, ContextTooOld, PreflightRejected }
        events {
            Accept, RejectUnsupported, Refuse, Dispatch, Receive, DecodeOk,
            DecodeFailed, DecodeContextTooOld, HttpRateLimited,
            HttpServerFailed, HttpRefused, TransportTimeout, TransportFailed,
            TransportReset, ReachFee, ReachContextTooOld, ReachPreflightRejected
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
                ReachFee => Fee,
                ReachContextTooOld => ContextTooOld,
                ReachPreflightRejected => PreflightRejected,
            }
        }
        reject {
            Accepted {
                Refuse, Dispatch, Receive, DecodeOk, DecodeFailed,
                DecodeContextTooOld, HttpRateLimited, HttpServerFailed,
                HttpRefused, TransportTimeout, TransportFailed, TransportReset,
                ReachFee, ReachContextTooOld, ReachPreflightRejected
            }
            Dispatching {
                Accept, RejectUnsupported, Receive, DecodeOk, DecodeFailed,
                DecodeContextTooOld, HttpRateLimited, HttpServerFailed,
                HttpRefused, ReachFee, ReachContextTooOld, ReachPreflightRejected
            }
            Receiving {
                Accept, RejectUnsupported, Refuse, Dispatch, DecodeOk,
                DecodeFailed, DecodeContextTooOld, TransportTimeout,
                TransportFailed, TransportReset, ReachFee, ReachContextTooOld,
                ReachPreflightRejected
            }
            Decoding {
                Accept, RejectUnsupported, Refuse, Dispatch, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused,
                TransportTimeout, TransportFailed, TransportReset, ReachFee,
                ReachContextTooOld, ReachPreflightRejected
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

machine! {
    /// QuoteRent operation: one mainnet getMinimumBalanceForRentExemption
    /// exchange for one account byte size with an optional context floor and
    /// optional lamport bound. A response carrying a context below the floor is
    /// ContextTooOld; every other refusal or chain failure is PreflightRejected
    /// with the unchanged typed classification. Every other cell is an explicit
    /// reject returning `None`.
    pub quote_rent_flow {
        initial: Accepted;
        states { Accepted, Dispatching, Receiving, Decoding, Finalizing }
        terminal { Rent, ContextTooOld, PreflightRejected }
        events {
            Accept, RejectUnsupported, Refuse, Dispatch, Receive, DecodeOk,
            DecodeFailed, DecodeContextTooOld, HttpRateLimited,
            HttpServerFailed, HttpRefused, TransportTimeout, TransportFailed,
            TransportReset, ReachRent, ReachContextTooOld, ReachPreflightRejected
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
                ReachRent => Rent,
                ReachContextTooOld => ContextTooOld,
                ReachPreflightRejected => PreflightRejected,
            }
        }
        reject {
            Accepted {
                Refuse, Dispatch, Receive, DecodeOk, DecodeFailed,
                DecodeContextTooOld, HttpRateLimited, HttpServerFailed,
                HttpRefused, TransportTimeout, TransportFailed, TransportReset,
                ReachRent, ReachContextTooOld, ReachPreflightRejected
            }
            Dispatching {
                Accept, RejectUnsupported, Receive, DecodeOk, DecodeFailed,
                DecodeContextTooOld, HttpRateLimited, HttpServerFailed,
                HttpRefused, ReachRent, ReachContextTooOld, ReachPreflightRejected
            }
            Receiving {
                Accept, RejectUnsupported, Refuse, Dispatch, DecodeOk,
                DecodeFailed, DecodeContextTooOld, TransportTimeout,
                TransportFailed, TransportReset, ReachRent, ReachContextTooOld,
                ReachPreflightRejected
            }
            Decoding {
                Accept, RejectUnsupported, Refuse, Dispatch, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused,
                TransportTimeout, TransportFailed, TransportReset, ReachRent,
                ReachContextTooOld, ReachPreflightRejected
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

machine! {
    /// Simulate operation: one mainnet simulateTransaction exchange for the
    /// complete unsigned transaction envelope with an explicit optional
    /// minimum context floor and optional required post accounts. A passed
    /// simulation answers Receipt with the bound receipt and account diffs; a
    /// response context below the floor answers ContextTooOld; a passed RPC
    /// envelope whose simulation `err` or logs indicate failure answers
    /// ProgramRejected with the unchanged write error classification; every
    /// other refusal or chain failure answers ChainFailed with the unchanged
    /// typed classification. Every other cell is an explicit reject returning
    /// `None`.
    pub simulate_flow {
        initial: Accepted;
        states { Accepted, Dispatching, Receiving, Decoding, Finalizing }
        terminal { Receipt, ContextTooOld, ProgramRejected, ChainFailed }
        events {
            Accept, RejectUnsupported, Refuse, Dispatch, Receive, DecodeOk,
            DecodeFailed, DecodeContextTooOld, DecodeProgramRejected,
            HttpRateLimited, HttpServerFailed, HttpRefused, TransportTimeout,
            TransportFailed, TransportReset, ReachReceipt, ReachContextTooOld,
            ReachProgramRejected, ReachChainFailed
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
                DecodeProgramRejected => Finalizing,
            }
            Finalizing {
                ReachReceipt => Receipt,
                ReachContextTooOld => ContextTooOld,
                ReachProgramRejected => ProgramRejected,
                ReachChainFailed => ChainFailed,
            }
        }
        reject {
            Accepted {
                Refuse, Dispatch, Receive, DecodeOk, DecodeFailed,
                DecodeContextTooOld, DecodeProgramRejected, HttpRateLimited,
                HttpServerFailed, HttpRefused, TransportTimeout,
                TransportFailed, TransportReset, ReachReceipt, ReachContextTooOld,
                ReachProgramRejected, ReachChainFailed
            }
            Dispatching {
                Accept, RejectUnsupported, Receive, DecodeOk, DecodeFailed,
                DecodeContextTooOld, DecodeProgramRejected, HttpRateLimited,
                HttpServerFailed, HttpRefused, ReachReceipt, ReachContextTooOld,
                ReachProgramRejected, ReachChainFailed
            }
            Receiving {
                Accept, RejectUnsupported, Refuse, Dispatch, DecodeOk,
                DecodeFailed, DecodeContextTooOld, DecodeProgramRejected,
                TransportTimeout, TransportFailed, TransportReset, ReachReceipt,
                ReachContextTooOld, ReachProgramRejected, ReachChainFailed
            }
            Decoding {
                Accept, RejectUnsupported, Refuse, Dispatch, Receive,
                HttpRateLimited, HttpServerFailed, HttpRefused, TransportTimeout,
                TransportFailed, TransportReset, ReachReceipt, ReachContextTooOld,
                ReachProgramRejected, ReachChainFailed
            }
            Finalizing {
                Accept, RejectUnsupported, Refuse, Dispatch, Receive, DecodeOk,
                DecodeFailed, DecodeContextTooOld, DecodeProgramRejected,
                HttpRateLimited, HttpServerFailed, HttpRefused, TransportTimeout,
                TransportFailed, TransportReset
            }
        }
    }
}

/// Input to one QuoteFee operation: the exact v0 message, optional minimum
/// context floor (`None` keeps the legacy request free of `minContextSlot`,
/// `Some(0)` is refused locally) and optional lamport bound. The position
/// request constructor applies the unchanged 5,000 lamport ceiling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuoteFeeRequest {
    pub message: UnsignedMessage,
    pub min_context_slot: Option<Slot>,
    pub max_lamports: Option<u64>,
}

/// Outcome of one QuoteFee operation. The terminal state answers `Fee`,
/// `ContextTooOld` or `PreflightRejected`; `result_class` and `error` retain
/// the unchanged typed classification for the Host retry table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuoteFeeOutcome {
    pub terminal: quote_fee_flow::State,
    pub result_class: TxSubmitResultClass,
    pub fee: Option<FeeQuote>,
    pub error: Option<TxSubmitError>,
}

impl QuoteFeeOutcome {
    pub fn result_class(&self) -> TxSubmitResultClass {
        self.result_class
    }

    pub fn into_result(self) -> Result<FeeQuote, TxSubmitError> {
        match (self.fee, self.error) {
            (Some(fee), _) => Ok(fee),
            (None, Some(error)) => Err(error),
            (None, None) => Err(TxSubmitError::MalformedResponse),
        }
    }

    pub fn into_process_result(self) -> ProcessResult<FeeQuote> {
        match (self.fee, self.error) {
            (Some(fee), _) => ProcessResult::Completed(fee),
            (None, Some(error)) => error.into_process_result(),
            (None, None) => TxSubmitError::MalformedResponse.into_process_result(),
        }
    }
}

/// The single public QuoteFee operation handle: one closed machine performs
/// one `getFeeForMessage` exchange and answers `Fee`, `ContextTooOld` or
/// `PreflightRejected`.
pub struct QuoteFeeTask<'a> {
    transport: &'a dyn SolanaRpcTransport,
    config: &'a TxSubmitConfig,
}

impl<'a> QuoteFeeTask<'a> {
    pub fn new(transport: &'a dyn SolanaRpcTransport, config: &'a TxSubmitConfig) -> Self {
        Self { transport, config }
    }

    /// Execute one QuoteFee operation through its declared state machine.
    pub fn run(&self, request: &QuoteFeeRequest) -> QuoteFeeOutcome {
        crate::rpc::quote_fee(self.transport, self.config, request)
    }
}

/// Input to one QuoteRent operation: the requested account byte size, optional
/// minimum context floor and optional lamport bound. The position request
/// constructor applies the unchanged 10,000,000 lamport ceiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct QuoteRentRequest {
    pub bytes: u32,
    pub min_context_slot: Option<Slot>,
    pub max_lamports: Option<u64>,
}

/// Outcome of one QuoteRent operation. The terminal state answers `Rent`,
/// `ContextTooOld` or `PreflightRejected`; `result_class` and `error` retain
/// the unchanged typed classification for the Host retry table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuoteRentOutcome {
    pub terminal: quote_rent_flow::State,
    pub result_class: TxSubmitResultClass,
    pub rent: Option<RentExemption>,
    pub error: Option<TxSubmitError>,
}

impl QuoteRentOutcome {
    pub fn result_class(&self) -> TxSubmitResultClass {
        self.result_class
    }

    pub fn into_result(self) -> Result<RentExemption, TxSubmitError> {
        match (self.rent, self.error) {
            (Some(rent), _) => Ok(rent),
            (None, Some(error)) => Err(error),
            (None, None) => Err(TxSubmitError::MalformedResponse),
        }
    }

    pub fn into_process_result(self) -> ProcessResult<RentExemption> {
        match (self.rent, self.error) {
            (Some(rent), _) => ProcessResult::Completed(rent),
            (None, Some(error)) => error.into_process_result(),
            (None, None) => TxSubmitError::MalformedResponse.into_process_result(),
        }
    }
}

/// The single public QuoteRent operation handle: one closed machine performs
/// one `getMinimumBalanceForRentExemption` exchange and answers `Rent`,
/// `ContextTooOld` or `PreflightRejected`.
pub struct QuoteRentTask<'a> {
    transport: &'a dyn SolanaRpcTransport,
    config: &'a TxSubmitConfig,
}

impl<'a> QuoteRentTask<'a> {
    pub fn new(transport: &'a dyn SolanaRpcTransport, config: &'a TxSubmitConfig) -> Self {
        Self { transport, config }
    }

    /// Execute one QuoteRent operation through its declared state machine.
    pub fn run(&self, request: &QuoteRentRequest) -> QuoteRentOutcome {
        crate::rpc::quote_rent(self.transport, self.config, request)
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

/// Input to one Simulate operation: the exact unsigned message, the digest
/// bound to its receipt and optional required post accounts with explicit
/// optional minimum context floor. Position requests supply the bound digest
/// and before snapshots; bridge requests carry the compiled digest with no
/// post accounts. `Some(0)` floor is refused locally before any request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimulateRequest {
    pub message: UnsignedMessage,
    pub message_digest: MessageDigest,
    pub before_accounts: Vec<PositionAccountSnapshot>,
    pub min_context_slot: Option<Slot>,
}

/// Outcome of one Simulate operation. The terminal state answers `Receipt`,
/// `ContextTooOld`, `ProgramRejected` or `ChainFailed`; `receipt` carries the
/// bound passed receipt and diffs, `simulation` carries the unchanged passed
/// or failed simulation outcome, `error` carries the unchanged chain failure
/// classification and `diagnostic` carries bounded raw RPC details when the
/// response supplied structured error/log fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimulateOutcome {
    pub terminal: simulate_flow::State,
    pub result_class: TxSubmitResultClass,
    pub receipt: Option<SimulationReceipt>,
    pub simulation: Option<SimulationOutcome>,
    pub error: Option<TxSubmitError>,
    pub diagnostic: Option<SimulationDiagnostic>,
}

impl SimulateOutcome {
    /// Bounded bridge diagnostic projection for a bridge simulation outcome.
    /// The Host copies this value into the report without reclassifying it.
    pub fn bridge_diagnostics(&self) -> Option<BridgeSimulationDiagnostics> {
        match self.terminal {
            simulate_flow::State::ProgramRejected => match self.simulation.as_ref()? {
                SimulationOutcome::Failed {
                    error,
                    units_consumed,
                } => bridge_simulation_diagnostics_from_write_error(
                    *error,
                    *units_consumed,
                    self.diagnostic.as_ref(),
                ),
                SimulationOutcome::Passed { .. } => None,
            },
            simulate_flow::State::ContextTooOld | simulate_flow::State::ChainFailed => {
                let error = self.error?;
                bridge_simulation_diagnostics_from_tx_error(error, self.diagnostic.as_ref())
            }
            _ => None,
        }
    }

    pub fn result_class(&self) -> TxSubmitResultClass {
        self.result_class
    }

    pub fn into_result(self) -> Result<SimulationOutcome, TxSubmitError> {
        match (self.simulation, self.error) {
            (Some(simulation), _) => Ok(simulation),
            (None, Some(error)) => Err(error),
            (None, None) => Err(TxSubmitError::MalformedResponse),
        }
    }

    pub fn into_process_result(self) -> ProcessResult<SimulationOutcome> {
        match (self.simulation, self.error) {
            (Some(simulation), _) => ProcessResult::Completed(simulation),
            (None, Some(error)) => error.into_process_result(),
            (None, None) => TxSubmitError::MalformedResponse.into_process_result(),
        }
    }
}

/// The single public Simulate operation handle: one closed machine performs
/// one `simulateTransaction` exchange over the complete unsigned envelope and
/// answers `Receipt`, `ContextTooOld`, `ProgramRejected` or `ChainFailed`.
pub struct SimulateTask<'a> {
    transport: &'a dyn SolanaRpcTransport,
    config: &'a TxSubmitConfig,
}

impl<'a> SimulateTask<'a> {
    pub fn new(transport: &'a dyn SolanaRpcTransport, config: &'a TxSubmitConfig) -> Self {
        Self { transport, config }
    }

    /// Execute one Simulate operation through its declared state machine.
    pub fn run(&self, request: &SimulateRequest) -> SimulateOutcome {
        crate::rpc::simulate(self.transport, self.config, request)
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
