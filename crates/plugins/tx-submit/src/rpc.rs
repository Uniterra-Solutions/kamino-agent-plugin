//! Private JSON-RPC encoding, parsing, response classification and one-call
//! state-machine execution for the tx-submit plugin.
//!
//! No function here sleeps, retries, polls or backs off. Timeout, retry and
//! polling scheduling stay in the Host outside this plugin; this plugin returns
//! typed result classes only, never a control retryable decision.

use std::collections::BTreeSet;

use base64::Engine as _;
use serde_json::{Value, json};
use uniclaviger_data::position::{MAX_ACCOUNT_DATA_BYTES, SimulatedAccountDiff, SimulationReceipt};
use uniclaviger_data::shapes::{AccountId, Network, Slot, WalletAddress};
use uniclaviger_data::write::{
    MAX_TRANSACTION_BYTES, SignatureBytes, SignedTransaction, SimulationOutcome, UnsignedMessage,
    WriteErrorCode,
};

use crate::task::{
    QuoteFeeOutcome, QuoteFeeRequest, QuoteRentOutcome, QuoteRentRequest, ReadBlockhashOutcome,
    SimulateOutcome, SimulateRequest, SimulationDiagnostic, TxSubmitOutcome, TxSubmitResultClass,
    quote_fee_flow, quote_rent_flow, read_blockhash_flow, simulate_flow, tx_submit_flow,
};
use crate::{
    Blockhash, Commitment, FeeQuote, RentExemption, RpcHttpRequest, RpcHttpResponse,
    RpcTransportError, SendOutcome, SignatureStatus, SignatureStatuses, SolanaRpcTransport,
    TxSubmitConfig, TxSubmitError, WalletBalance,
};

const RPC_ID: u64 = 1;
const ZERO_SIGNATURE: [u8; 64] = [0u8; 64];

fn step(state: tx_submit_flow::State, event: tx_submit_flow::Event) -> tx_submit_flow::State {
    state
        .step(event)
        .unwrap_or_else(|| panic!("tx_submit_flow has no cell from {state:?} on {event:?}"))
}

fn read_blockhash_step(
    state: read_blockhash_flow::State,
    event: read_blockhash_flow::Event,
) -> read_blockhash_flow::State {
    state
        .step(event)
        .unwrap_or_else(|| panic!("read_blockhash_flow has no cell from {state:?} on {event:?}"))
}

fn quote_fee_step(
    state: quote_fee_flow::State,
    event: quote_fee_flow::Event,
) -> quote_fee_flow::State {
    state
        .step(event)
        .unwrap_or_else(|| panic!("quote_fee_flow has no cell from {state:?} on {event:?}"))
}

fn quote_rent_step(
    state: quote_rent_flow::State,
    event: quote_rent_flow::Event,
) -> quote_rent_flow::State {
    state
        .step(event)
        .unwrap_or_else(|| panic!("quote_rent_flow has no cell from {state:?} on {event:?}"))
}

fn simulate_step(state: simulate_flow::State, event: simulate_flow::Event) -> simulate_flow::State {
    state
        .step(event)
        .unwrap_or_else(|| panic!("simulate_flow has no cell from {state:?} on {event:?}"))
}

fn reach_event(class: TxSubmitResultClass) -> tx_submit_flow::Event {
    match class {
        TxSubmitResultClass::Complete => tx_submit_flow::Event::ReachComplete,
        TxSubmitResultClass::UnsupportedNetwork => tx_submit_flow::Event::ReachUnsupported,
        TxSubmitResultClass::RateLimited => tx_submit_flow::Event::ReachRateLimited,
        TxSubmitResultClass::ServerError => tx_submit_flow::Event::ReachServerError,
        TxSubmitResultClass::TimedOut => tx_submit_flow::Event::ReachTimedOut,
        TxSubmitResultClass::ConnectionFailed => tx_submit_flow::Event::ReachConnectionFailed,
        TxSubmitResultClass::ConnectionReset => tx_submit_flow::Event::ReachConnectionReset,
        TxSubmitResultClass::Refused => tx_submit_flow::Event::ReachRefused,
        TxSubmitResultClass::Malformed => tx_submit_flow::Event::ReachMalformed,
        TxSubmitResultClass::Failed => tx_submit_flow::Event::ReachFailed,
    }
}

fn finish<T>(
    finalizing: tx_submit_flow::State,
    result_class: TxSubmitResultClass,
    result: Option<T>,
    error: Option<TxSubmitError>,
) -> TxSubmitOutcome<T> {
    let terminal = step(finalizing, reach_event(result_class));
    debug_assert_eq!(terminal, result_class.terminal_state());
    TxSubmitOutcome {
        terminal,
        result_class,
        result,
        error,
        diagnostic: None,
    }
}

pub(crate) fn class_for_error(error: TxSubmitError) -> TxSubmitResultClass {
    match error {
        TxSubmitError::UnsupportedNetwork => TxSubmitResultClass::UnsupportedNetwork,
        TxSubmitError::RateLimited => TxSubmitResultClass::RateLimited,
        TxSubmitError::ServerError => TxSubmitResultClass::ServerError,
        TxSubmitError::Timeout => TxSubmitResultClass::TimedOut,
        TxSubmitError::ConnectionFailed => TxSubmitResultClass::ConnectionFailed,
        TxSubmitError::ConnectionReset => TxSubmitResultClass::ConnectionReset,
        TxSubmitError::MalformedResponse => TxSubmitResultClass::Malformed,
        TxSubmitError::HttpRejected { .. }
        | TxSubmitError::JsonRpcError { .. }
        | TxSubmitError::BlockhashExpired => TxSubmitResultClass::Refused,
        TxSubmitError::InvalidRequest
        | TxSubmitError::FeeUnavailable
        | TxSubmitError::ResendMismatch
        | TxSubmitError::SignatureMismatch
        | TxSubmitError::FeeExceeded
        | TxSubmitError::RentExceeded
        | TxSubmitError::RetryLimitExceeded => TxSubmitResultClass::Failed,
    }
}

/// Outcome for a non-mainnet call: fixed error and zero transport requests.
pub(crate) fn unsupported_outcome<T>() -> TxSubmitOutcome<T> {
    let finalizing = step(
        tx_submit_flow::State::Accepted,
        tx_submit_flow::Event::RejectUnsupported,
    );
    finish(
        finalizing,
        TxSubmitResultClass::UnsupportedNetwork,
        None,
        Some(TxSubmitError::UnsupportedNetwork),
    )
}

/// Outcome for a local refusal before any transport request.
pub(crate) fn local_failure<T>(error: TxSubmitError) -> TxSubmitOutcome<T> {
    let dispatching = step(
        tx_submit_flow::State::Accepted,
        tx_submit_flow::Event::Accept,
    );
    let finalizing = step(dispatching, tx_submit_flow::Event::Refuse);
    let class = class_for_error(error);
    finish(finalizing, class, None, Some(error))
}

fn finish_read_blockhash_blockhash(
    finalizing: read_blockhash_flow::State,
    blockhash: Blockhash,
) -> ReadBlockhashOutcome {
    let terminal = read_blockhash_step(finalizing, read_blockhash_flow::Event::ReachBlockhash);
    debug_assert_eq!(terminal, read_blockhash_flow::State::Blockhash);
    ReadBlockhashOutcome {
        terminal,
        result_class: TxSubmitResultClass::Complete,
        blockhash: Some(blockhash),
        error: None,
    }
}

fn finish_read_blockhash_context_too_old(
    finalizing: read_blockhash_flow::State,
) -> ReadBlockhashOutcome {
    let terminal = read_blockhash_step(finalizing, read_blockhash_flow::Event::ReachContextTooOld);
    debug_assert_eq!(terminal, read_blockhash_flow::State::ContextTooOld);
    ReadBlockhashOutcome {
        terminal,
        result_class: TxSubmitResultClass::Malformed,
        blockhash: None,
        error: Some(TxSubmitError::MalformedResponse),
    }
}

fn finish_read_blockhash_chain_failed(
    finalizing: read_blockhash_flow::State,
    error: TxSubmitError,
) -> ReadBlockhashOutcome {
    let terminal = read_blockhash_step(finalizing, read_blockhash_flow::Event::ReachChainFailed);
    debug_assert_eq!(terminal, read_blockhash_flow::State::ChainFailed);
    ReadBlockhashOutcome {
        terminal,
        result_class: class_for_error(error),
        blockhash: None,
        error: Some(error),
    }
}

/// Execute the single ReadBlockhash operation through its declared state
/// machine: one mainnet-only `getLatestBlockhash` exchange with an explicit
/// optional minimum context floor. A response below the floor terminates as
/// `ContextTooOld`; every other failure terminates as `ChainFailed` with the
/// same typed result classification as the existing RPC exchange.
pub(crate) fn read_blockhash(
    transport: &dyn SolanaRpcTransport,
    config: &TxSubmitConfig,
    min_context_slot: Option<Slot>,
) -> ReadBlockhashOutcome {
    let mut state = read_blockhash_flow::State::Accepted;
    if config.network() != Network::MainnetBeta {
        state = read_blockhash_step(state, read_blockhash_flow::Event::RejectUnsupported);
        return finish_read_blockhash_chain_failed(state, TxSubmitError::UnsupportedNetwork);
    }
    state = read_blockhash_step(state, read_blockhash_flow::Event::Accept);
    if matches!(min_context_slot, Some(slot) if slot.get() == 0) {
        state = read_blockhash_step(state, read_blockhash_flow::Event::Refuse);
        return finish_read_blockhash_chain_failed(state, TxSubmitError::InvalidRequest);
    }
    let params = latest_blockhash_params(config.commitment(), min_context_slot);
    let body = encode_request("getLatestBlockhash", params);
    let request = RpcHttpRequest {
        url: config.rpc_url().to_string(),
        body,
    };
    match transport.post(&request) {
        Err(RpcTransportError::Timeout) => {
            state = read_blockhash_step(state, read_blockhash_flow::Event::TransportTimeout);
            finish_read_blockhash_chain_failed(state, TxSubmitError::Timeout)
        }
        Err(RpcTransportError::ConnectionFailed) => {
            state = read_blockhash_step(state, read_blockhash_flow::Event::TransportFailed);
            finish_read_blockhash_chain_failed(state, TxSubmitError::ConnectionFailed)
        }
        Err(RpcTransportError::ConnectionReset) => {
            state = read_blockhash_step(state, read_blockhash_flow::Event::TransportReset);
            finish_read_blockhash_chain_failed(state, TxSubmitError::ConnectionReset)
        }
        Ok(response) => {
            state = read_blockhash_step(state, read_blockhash_flow::Event::Dispatch);
            if let Some((event, error)) = classify_read_blockhash_http_status(&response) {
                state = read_blockhash_step(state, event);
                return finish_read_blockhash_chain_failed(state, error);
            }
            state = read_blockhash_step(state, read_blockhash_flow::Event::Receive);
            let root: Value = match serde_json::from_str(&response.body) {
                Ok(root) => root,
                Err(_) => {
                    state = read_blockhash_step(state, read_blockhash_flow::Event::DecodeFailed);
                    return finish_read_blockhash_chain_failed(
                        state,
                        TxSubmitError::MalformedResponse,
                    );
                }
            };
            let blockhash = match parse_latest_blockhash(&root) {
                Ok(blockhash) => blockhash,
                Err(error) => {
                    state = read_blockhash_step(state, read_blockhash_flow::Event::DecodeFailed);
                    return finish_read_blockhash_chain_failed(state, error);
                }
            };
            if let Some(floor) = min_context_slot
                && blockhash.context_slot.get() < floor.get()
            {
                state = read_blockhash_step(state, read_blockhash_flow::Event::DecodeContextTooOld);
                return finish_read_blockhash_context_too_old(state);
            }
            state = read_blockhash_step(state, read_blockhash_flow::Event::DecodeOk);
            finish_read_blockhash_blockhash(state, blockhash)
        }
    }
}

fn finish_quote_fee_fee(finalizing: quote_fee_flow::State, fee: FeeQuote) -> QuoteFeeOutcome {
    let terminal = quote_fee_step(finalizing, quote_fee_flow::Event::ReachFee);
    debug_assert_eq!(terminal, quote_fee_flow::State::Fee);
    QuoteFeeOutcome {
        terminal,
        result_class: TxSubmitResultClass::Complete,
        fee: Some(fee),
        error: None,
    }
}

fn finish_quote_fee_context_too_old(finalizing: quote_fee_flow::State) -> QuoteFeeOutcome {
    let terminal = quote_fee_step(finalizing, quote_fee_flow::Event::ReachContextTooOld);
    debug_assert_eq!(terminal, quote_fee_flow::State::ContextTooOld);
    QuoteFeeOutcome {
        terminal,
        result_class: TxSubmitResultClass::Malformed,
        fee: None,
        error: Some(TxSubmitError::MalformedResponse),
    }
}

fn finish_quote_fee_preflight(
    finalizing: quote_fee_flow::State,
    error: TxSubmitError,
) -> QuoteFeeOutcome {
    let terminal = quote_fee_step(finalizing, quote_fee_flow::Event::ReachPreflightRejected);
    debug_assert_eq!(terminal, quote_fee_flow::State::PreflightRejected);
    QuoteFeeOutcome {
        terminal,
        result_class: class_for_error(error),
        fee: None,
        error: Some(error),
    }
}

fn finish_quote_rent_rent(
    finalizing: quote_rent_flow::State,
    rent: RentExemption,
) -> QuoteRentOutcome {
    let terminal = quote_rent_step(finalizing, quote_rent_flow::Event::ReachRent);
    debug_assert_eq!(terminal, quote_rent_flow::State::Rent);
    QuoteRentOutcome {
        terminal,
        result_class: TxSubmitResultClass::Complete,
        rent: Some(rent),
        error: None,
    }
}

fn finish_quote_rent_context_too_old(finalizing: quote_rent_flow::State) -> QuoteRentOutcome {
    let terminal = quote_rent_step(finalizing, quote_rent_flow::Event::ReachContextTooOld);
    debug_assert_eq!(terminal, quote_rent_flow::State::ContextTooOld);
    QuoteRentOutcome {
        terminal,
        result_class: TxSubmitResultClass::Malformed,
        rent: None,
        error: Some(TxSubmitError::MalformedResponse),
    }
}

fn finish_quote_rent_preflight(
    finalizing: quote_rent_flow::State,
    error: TxSubmitError,
) -> QuoteRentOutcome {
    let terminal = quote_rent_step(finalizing, quote_rent_flow::Event::ReachPreflightRejected);
    debug_assert_eq!(terminal, quote_rent_flow::State::PreflightRejected);
    QuoteRentOutcome {
        terminal,
        result_class: class_for_error(error),
        rent: None,
        error: Some(error),
    }
}

fn quote_fee_http_failure(
    response: &RpcHttpResponse,
) -> Option<(quote_fee_flow::Event, TxSubmitError)> {
    Some(match classify_http_failure(response.status)? {
        HttpFailure::RateLimited => (
            quote_fee_flow::Event::HttpRateLimited,
            TxSubmitError::RateLimited,
        ),
        HttpFailure::ServerError => (
            quote_fee_flow::Event::HttpServerFailed,
            TxSubmitError::ServerError,
        ),
        HttpFailure::Refused(status) => (
            quote_fee_flow::Event::HttpRefused,
            TxSubmitError::HttpRejected { status },
        ),
    })
}

fn quote_rent_http_failure(
    response: &RpcHttpResponse,
) -> Option<(quote_rent_flow::Event, TxSubmitError)> {
    Some(match classify_http_failure(response.status)? {
        HttpFailure::RateLimited => (
            quote_rent_flow::Event::HttpRateLimited,
            TxSubmitError::RateLimited,
        ),
        HttpFailure::ServerError => (
            quote_rent_flow::Event::HttpServerFailed,
            TxSubmitError::ServerError,
        ),
        HttpFailure::Refused(status) => (
            quote_rent_flow::Event::HttpRefused,
            TxSubmitError::HttpRejected { status },
        ),
    })
}

/// Execute the single QuoteFee operation through its declared state machine:
/// one mainnet-only `getFeeForMessage` exchange for the exact v0 message with
/// an explicit optional context floor and optional lamport bound.
pub(crate) fn quote_fee(
    transport: &dyn SolanaRpcTransport,
    config: &TxSubmitConfig,
    request: &QuoteFeeRequest,
) -> QuoteFeeOutcome {
    let mut state = quote_fee_flow::State::Accepted;
    if config.network() != Network::MainnetBeta {
        state = quote_fee_step(state, quote_fee_flow::Event::RejectUnsupported);
        return finish_quote_fee_preflight(state, TxSubmitError::UnsupportedNetwork);
    }
    state = quote_fee_step(state, quote_fee_flow::Event::Accept);
    if matches!(request.min_context_slot, Some(slot) if slot.get() == 0) {
        state = quote_fee_step(state, quote_fee_flow::Event::Refuse);
        return finish_quote_fee_preflight(state, TxSubmitError::InvalidRequest);
    }
    let body = encode_request(
        "getFeeForMessage",
        fee_for_message_params(
            &request.message,
            config.commitment(),
            request.min_context_slot,
        ),
    );
    let http_request = RpcHttpRequest {
        url: config.rpc_url().to_string(),
        body,
    };
    match transport.post(&http_request) {
        Err(RpcTransportError::Timeout) => {
            state = quote_fee_step(state, quote_fee_flow::Event::TransportTimeout);
            finish_quote_fee_preflight(state, TxSubmitError::Timeout)
        }
        Err(RpcTransportError::ConnectionFailed) => {
            state = quote_fee_step(state, quote_fee_flow::Event::TransportFailed);
            finish_quote_fee_preflight(state, TxSubmitError::ConnectionFailed)
        }
        Err(RpcTransportError::ConnectionReset) => {
            state = quote_fee_step(state, quote_fee_flow::Event::TransportReset);
            finish_quote_fee_preflight(state, TxSubmitError::ConnectionReset)
        }
        Ok(response) => {
            state = quote_fee_step(state, quote_fee_flow::Event::Dispatch);
            if let Some((event, error)) = quote_fee_http_failure(&response) {
                state = quote_fee_step(state, event);
                return finish_quote_fee_preflight(state, error);
            }
            state = quote_fee_step(state, quote_fee_flow::Event::Receive);
            let root: Value = match serde_json::from_str(&response.body) {
                Ok(root) => root,
                Err(_) => {
                    state = quote_fee_step(state, quote_fee_flow::Event::DecodeFailed);
                    return finish_quote_fee_preflight(state, TxSubmitError::MalformedResponse);
                }
            };
            let quote = match parse_fee_for_message(&root) {
                Ok(quote) => quote,
                Err(error) => {
                    state = quote_fee_step(state, quote_fee_flow::Event::DecodeFailed);
                    return finish_quote_fee_preflight(state, error);
                }
            };
            if let Some(floor) = request.min_context_slot
                && quote.context_slot.get() < floor.get()
            {
                state = quote_fee_step(state, quote_fee_flow::Event::DecodeContextTooOld);
                return finish_quote_fee_context_too_old(state);
            }
            if let Some(max_lamports) = request.max_lamports
                && quote.lamports > max_lamports
            {
                state = quote_fee_step(state, quote_fee_flow::Event::DecodeFailed);
                return finish_quote_fee_preflight(state, TxSubmitError::FeeExceeded);
            }
            state = quote_fee_step(state, quote_fee_flow::Event::DecodeOk);
            finish_quote_fee_fee(state, quote)
        }
    }
}

/// Execute the single QuoteRent operation through its declared state machine:
/// one mainnet-only `getMinimumBalanceForRentExemption` exchange for one
/// account byte size with an optional context floor and optional lamport bound.
pub(crate) fn quote_rent(
    transport: &dyn SolanaRpcTransport,
    config: &TxSubmitConfig,
    request: &QuoteRentRequest,
) -> QuoteRentOutcome {
    let mut state = quote_rent_flow::State::Accepted;
    if config.network() != Network::MainnetBeta {
        state = quote_rent_step(state, quote_rent_flow::Event::RejectUnsupported);
        return finish_quote_rent_preflight(state, TxSubmitError::UnsupportedNetwork);
    }
    state = quote_rent_step(state, quote_rent_flow::Event::Accept);
    if request.bytes == 0 || matches!(request.min_context_slot, Some(slot) if slot.get() == 0) {
        state = quote_rent_step(state, quote_rent_flow::Event::Refuse);
        return finish_quote_rent_preflight(state, TxSubmitError::InvalidRequest);
    }
    let body = encode_request(
        "getMinimumBalanceForRentExemption",
        rent_exemption_params(request.bytes, config.commitment(), request.min_context_slot),
    );
    let http_request = RpcHttpRequest {
        url: config.rpc_url().to_string(),
        body,
    };
    match transport.post(&http_request) {
        Err(RpcTransportError::Timeout) => {
            state = quote_rent_step(state, quote_rent_flow::Event::TransportTimeout);
            finish_quote_rent_preflight(state, TxSubmitError::Timeout)
        }
        Err(RpcTransportError::ConnectionFailed) => {
            state = quote_rent_step(state, quote_rent_flow::Event::TransportFailed);
            finish_quote_rent_preflight(state, TxSubmitError::ConnectionFailed)
        }
        Err(RpcTransportError::ConnectionReset) => {
            state = quote_rent_step(state, quote_rent_flow::Event::TransportReset);
            finish_quote_rent_preflight(state, TxSubmitError::ConnectionReset)
        }
        Ok(response) => {
            state = quote_rent_step(state, quote_rent_flow::Event::Dispatch);
            if let Some((event, error)) = quote_rent_http_failure(&response) {
                state = quote_rent_step(state, event);
                return finish_quote_rent_preflight(state, error);
            }
            state = quote_rent_step(state, quote_rent_flow::Event::Receive);
            let root: Value = match serde_json::from_str(&response.body) {
                Ok(root) => root,
                Err(_) => {
                    state = quote_rent_step(state, quote_rent_flow::Event::DecodeFailed);
                    return finish_quote_rent_preflight(state, TxSubmitError::MalformedResponse);
                }
            };
            let (rent, context_slot) = match parse_rent_exemption_quote(&root, request.bytes) {
                Ok(parsed) => parsed,
                Err(error) => {
                    state = quote_rent_step(state, quote_rent_flow::Event::DecodeFailed);
                    return finish_quote_rent_preflight(state, error);
                }
            };
            if let (Some(floor), Some(observed)) = (request.min_context_slot, context_slot)
                && observed.get() < floor.get()
            {
                state = quote_rent_step(state, quote_rent_flow::Event::DecodeContextTooOld);
                return finish_quote_rent_context_too_old(state);
            }
            if rent.lamports == 0 {
                state = quote_rent_step(state, quote_rent_flow::Event::DecodeFailed);
                return finish_quote_rent_preflight(state, TxSubmitError::MalformedResponse);
            }
            if let Some(max_lamports) = request.max_lamports
                && rent.lamports > max_lamports
            {
                state = quote_rent_step(state, quote_rent_flow::Event::DecodeFailed);
                return finish_quote_rent_preflight(state, TxSubmitError::RentExceeded);
            }
            state = quote_rent_step(state, quote_rent_flow::Event::DecodeOk);
            finish_quote_rent_rent(state, rent)
        }
    }
}

fn finish_simulate_receipt(
    finalizing: simulate_flow::State,
    receipt: SimulationReceipt,
    diagnostic: Option<SimulationDiagnostic>,
) -> SimulateOutcome {
    let terminal = simulate_step(finalizing, simulate_flow::Event::ReachReceipt);
    debug_assert_eq!(terminal, simulate_flow::State::Receipt);
    SimulateOutcome {
        terminal,
        result_class: TxSubmitResultClass::Complete,
        simulation: Some(receipt.outcome().clone()),
        receipt: Some(receipt),
        error: None,
        diagnostic,
    }
}

fn finish_simulate_context_too_old(
    finalizing: simulate_flow::State,
    diagnostic: Option<SimulationDiagnostic>,
) -> SimulateOutcome {
    let terminal = simulate_step(finalizing, simulate_flow::Event::ReachContextTooOld);
    debug_assert_eq!(terminal, simulate_flow::State::ContextTooOld);
    SimulateOutcome {
        terminal,
        result_class: TxSubmitResultClass::Malformed,
        receipt: None,
        simulation: None,
        error: Some(TxSubmitError::MalformedResponse),
        diagnostic,
    }
}

fn finish_simulate_program_rejected(
    finalizing: simulate_flow::State,
    error: WriteErrorCode,
    units_consumed: Option<u64>,
    diagnostic: Option<SimulationDiagnostic>,
) -> SimulateOutcome {
    let terminal = simulate_step(finalizing, simulate_flow::Event::ReachProgramRejected);
    debug_assert_eq!(terminal, simulate_flow::State::ProgramRejected);
    SimulateOutcome {
        terminal,
        result_class: TxSubmitResultClass::Complete,
        receipt: None,
        simulation: Some(SimulationOutcome::failed(error, units_consumed)),
        error: None,
        diagnostic,
    }
}

fn finish_simulate_chain_failed(
    finalizing: simulate_flow::State,
    error: TxSubmitError,
    diagnostic: Option<SimulationDiagnostic>,
) -> SimulateOutcome {
    let terminal = simulate_step(finalizing, simulate_flow::Event::ReachChainFailed);
    debug_assert_eq!(terminal, simulate_flow::State::ChainFailed);
    SimulateOutcome {
        terminal,
        result_class: class_for_error(error),
        receipt: None,
        simulation: None,
        error: Some(error),
        diagnostic,
    }
}

fn simulate_http_failure(
    response: &RpcHttpResponse,
) -> Option<(simulate_flow::Event, TxSubmitError)> {
    Some(match classify_http_failure(response.status)? {
        HttpFailure::RateLimited => (
            simulate_flow::Event::HttpRateLimited,
            TxSubmitError::RateLimited,
        ),
        HttpFailure::ServerError => (
            simulate_flow::Event::HttpServerFailed,
            TxSubmitError::ServerError,
        ),
        HttpFailure::Refused(status) => (
            simulate_flow::Event::HttpRefused,
            TxSubmitError::HttpRejected { status },
        ),
    })
}

/// Execute the single Simulate operation through its declared state machine:
/// one mainnet-only `simulateTransaction` exchange over the complete unsigned
/// envelope with an explicit optional context floor and optional required post
/// accounts. A passed simulation answers `Receipt`; a response below the floor
/// answers `ContextTooOld`; a passed RPC envelope whose simulation `err` or
/// logs failed answers `ProgramRejected` with the unchanged write error
/// classification; every other refusal or chain failure answers `ChainFailed`.
pub(crate) fn simulate(
    transport: &dyn SolanaRpcTransport,
    config: &TxSubmitConfig,
    request: &SimulateRequest,
) -> SimulateOutcome {
    let mut state = simulate_flow::State::Accepted;
    if config.network() != Network::MainnetBeta {
        state = simulate_step(state, simulate_flow::Event::RejectUnsupported);
        return finish_simulate_chain_failed(state, TxSubmitError::UnsupportedNetwork, None);
    }
    state = simulate_step(state, simulate_flow::Event::Accept);
    if matches!(request.min_context_slot, Some(slot) if slot.get() == 0) {
        state = simulate_step(state, simulate_flow::Event::Refuse);
        return finish_simulate_chain_failed(state, TxSubmitError::InvalidRequest, None);
    }
    let addresses: Vec<AccountId> = request
        .before_accounts
        .iter()
        .map(|account| account.address().clone())
        .collect();
    let params = match simulate_params_with_floor(
        &request.message,
        config.commitment(),
        &addresses,
        request.min_context_slot,
    ) {
        Ok(params) => params,
        Err(error) => {
            state = simulate_step(state, simulate_flow::Event::Refuse);
            return finish_simulate_chain_failed(state, error, None);
        }
    };
    let body = encode_request("simulateTransaction", params);
    let http_request = RpcHttpRequest {
        url: config.rpc_url().to_string(),
        body,
    };
    match transport.post(&http_request) {
        Err(RpcTransportError::Timeout) => {
            state = simulate_step(state, simulate_flow::Event::TransportTimeout);
            finish_simulate_chain_failed(state, TxSubmitError::Timeout, None)
        }
        Err(RpcTransportError::ConnectionFailed) => {
            state = simulate_step(state, simulate_flow::Event::TransportFailed);
            finish_simulate_chain_failed(state, TxSubmitError::ConnectionFailed, None)
        }
        Err(RpcTransportError::ConnectionReset) => {
            state = simulate_step(state, simulate_flow::Event::TransportReset);
            finish_simulate_chain_failed(state, TxSubmitError::ConnectionReset, None)
        }
        Ok(response) => {
            state = simulate_step(state, simulate_flow::Event::Dispatch);
            if let Some((event, error)) = simulate_http_failure(&response) {
                state = simulate_step(state, event);
                return finish_simulate_chain_failed(state, error, None);
            }
            state = simulate_step(state, simulate_flow::Event::Receive);
            let root: Value = match serde_json::from_str(&response.body) {
                Ok(root) => root,
                Err(_) => {
                    state = simulate_step(state, simulate_flow::Event::DecodeFailed);
                    return finish_simulate_chain_failed(
                        state,
                        TxSubmitError::MalformedResponse,
                        None,
                    );
                }
            };
            let diagnostic = extract_simulation_diagnostic(&root);
            let parsed = match parse_simulation_detailed_inner(
                &root,
                &addresses,
                request.min_context_slot.is_some(),
            ) {
                Ok(parsed) => parsed,
                Err(error) => {
                    state = simulate_step(state, simulate_flow::Event::DecodeFailed);
                    return finish_simulate_chain_failed(state, error, diagnostic);
                }
            };
            if let Some(floor) = request.min_context_slot
                && parsed.context_slot.get() < floor.get()
            {
                state = simulate_step(state, simulate_flow::Event::DecodeContextTooOld);
                return finish_simulate_context_too_old(state, diagnostic);
            }
            let mut diffs = Vec::with_capacity(parsed.post_accounts.len());
            for (snapshot, after) in request
                .before_accounts
                .iter()
                .zip(parsed.post_accounts.iter())
            {
                let owner = if after.closed {
                    snapshot.owner().clone()
                } else {
                    match after.owner.clone() {
                        Some(owner) => owner,
                        None => {
                            state = simulate_step(state, simulate_flow::Event::DecodeFailed);
                            return finish_simulate_chain_failed(
                                state,
                                TxSubmitError::MalformedResponse,
                                diagnostic,
                            );
                        }
                    }
                };
                let lamports_after = if after.closed { 0 } else { after.lamports };
                let data_after = if after.closed {
                    Vec::new()
                } else {
                    after.data.clone()
                };
                let diff = match SimulatedAccountDiff::new(
                    snapshot.address().clone(),
                    owner,
                    snapshot.lamports(),
                    lamports_after,
                    snapshot.data().to_vec(),
                    data_after,
                ) {
                    Ok(diff) => diff,
                    Err(_) => {
                        state = simulate_step(state, simulate_flow::Event::DecodeFailed);
                        return finish_simulate_chain_failed(
                            state,
                            TxSubmitError::MalformedResponse,
                            diagnostic,
                        );
                    }
                };
                diffs.push(diff);
            }
            match parsed.outcome {
                SimulationOutcome::Failed {
                    error,
                    units_consumed,
                } => {
                    state = simulate_step(state, simulate_flow::Event::DecodeProgramRejected);
                    finish_simulate_program_rejected(state, error, units_consumed, diagnostic)
                }
                SimulationOutcome::Passed { units_consumed } => {
                    let receipt = match SimulationReceipt::new(
                        request.message.clone(),
                        request.message_digest,
                        parsed.context_slot,
                        SimulationOutcome::passed(units_consumed),
                        diffs,
                    ) {
                        Ok(receipt) => receipt,
                        Err(_) => {
                            state = simulate_step(state, simulate_flow::Event::DecodeFailed);
                            return finish_simulate_chain_failed(
                                state,
                                TxSubmitError::MalformedResponse,
                                diagnostic,
                            );
                        }
                    };
                    state = simulate_step(state, simulate_flow::Event::DecodeOk);
                    finish_simulate_receipt(state, receipt, diagnostic)
                }
            }
        }
    }
}

/// Execute one mainnet-only RPC call through the injected transport and state
/// machine. The request builder only runs after the network check, so a
/// non-mainnet configuration issues zero transport calls.
pub(crate) fn call<T>(
    transport: &dyn SolanaRpcTransport,
    config: &TxSubmitConfig,
    build: impl FnOnce() -> Result<(&'static str, Value), TxSubmitError>,
    parse: impl FnOnce(&Value) -> Result<T, TxSubmitError>,
) -> TxSubmitOutcome<T> {
    call_with_diagnostic(transport, config, build, parse, |_| None).0
}

/// Send call preserving bounded raw RPC error code/message/data on the
/// unchanged fixed outcome classification.
pub(crate) fn call_send(
    transport: &dyn SolanaRpcTransport,
    config: &TxSubmitConfig,
    build: impl FnOnce() -> Result<(&'static str, Value), TxSubmitError>,
    parse: impl FnOnce(&Value) -> Result<SendOutcome, TxSubmitError>,
) -> TxSubmitOutcome<SendOutcome> {
    call_with_diagnostic(
        transport,
        config,
        build,
        parse,
        extract_simulation_diagnostic,
    )
    .0
}

fn call_with_diagnostic<T>(
    transport: &dyn SolanaRpcTransport,
    config: &TxSubmitConfig,
    build: impl FnOnce() -> Result<(&'static str, Value), TxSubmitError>,
    parse: impl FnOnce(&Value) -> Result<T, TxSubmitError>,
    observe: impl FnOnce(&Value) -> Option<SimulationDiagnostic>,
) -> (TxSubmitOutcome<T>, Option<SimulationDiagnostic>) {
    if config.network() != Network::MainnetBeta {
        return (unsupported_outcome(), None);
    }
    let mut state = step(
        tx_submit_flow::State::Accepted,
        tx_submit_flow::Event::Accept,
    );
    let (method, params) = match build() {
        Ok(request) => request,
        Err(error) => {
            state = step(state, tx_submit_flow::Event::Refuse);
            let class = class_for_error(error);
            return (finish(state, class, None, Some(error)), None);
        }
    };
    let body = encode_request(method, params);
    let request = RpcHttpRequest {
        url: config.rpc_url().to_string(),
        body,
    };
    match transport.post(&request) {
        Err(RpcTransportError::Timeout) => {
            state = step(state, tx_submit_flow::Event::TransportTimeout);
            (
                finish(
                    state,
                    TxSubmitResultClass::TimedOut,
                    None,
                    Some(TxSubmitError::Timeout),
                ),
                None,
            )
        }
        Err(RpcTransportError::ConnectionFailed) => {
            state = step(state, tx_submit_flow::Event::TransportFailed);
            (
                finish(
                    state,
                    TxSubmitResultClass::ConnectionFailed,
                    None,
                    Some(TxSubmitError::ConnectionFailed),
                ),
                None,
            )
        }
        Err(RpcTransportError::ConnectionReset) => {
            state = step(state, tx_submit_flow::Event::TransportReset);
            (
                finish(
                    state,
                    TxSubmitResultClass::ConnectionReset,
                    None,
                    Some(TxSubmitError::ConnectionReset),
                ),
                None,
            )
        }
        Ok(response) => {
            state = step(state, tx_submit_flow::Event::Dispatch);
            if let Some((event, class, error)) = classify_http_status(&response) {
                state = step(state, event);
                return (finish(state, class, None, Some(error)), None);
            }
            state = step(state, tx_submit_flow::Event::Receive);
            let root: Value = match serde_json::from_str(&response.body) {
                Ok(root) => root,
                Err(_) => {
                    state = step(state, tx_submit_flow::Event::DecodeFailed);
                    return (
                        finish(
                            state,
                            TxSubmitResultClass::Malformed,
                            None,
                            Some(TxSubmitError::MalformedResponse),
                        ),
                        None,
                    );
                }
            };
            let diagnostic = observe(&root);
            match parse(&root) {
                Ok(result) => {
                    state = step(state, tx_submit_flow::Event::DecodeOk);
                    let mut outcome =
                        finish(state, TxSubmitResultClass::Complete, Some(result), None);
                    outcome.diagnostic = diagnostic.clone();
                    (outcome, diagnostic)
                }
                Err(error) => {
                    state = step(state, tx_submit_flow::Event::DecodeFailed);
                    let class = class_for_error(error);
                    let mut outcome = finish(state, class, None, Some(error));
                    outcome.diagnostic = diagnostic.clone();
                    (outcome, diagnostic)
                }
            }
        }
    }
}

enum HttpFailure {
    RateLimited,
    ServerError,
    Refused(u16),
}

fn classify_http_failure(status: u16) -> Option<HttpFailure> {
    match status {
        200..=299 => None,
        429 => Some(HttpFailure::RateLimited),
        500..=599 => Some(HttpFailure::ServerError),
        status => Some(HttpFailure::Refused(status)),
    }
}

fn classify_http_status(
    response: &RpcHttpResponse,
) -> Option<(tx_submit_flow::Event, TxSubmitResultClass, TxSubmitError)> {
    Some(match classify_http_failure(response.status)? {
        HttpFailure::RateLimited => (
            tx_submit_flow::Event::HttpRateLimited,
            TxSubmitResultClass::RateLimited,
            TxSubmitError::RateLimited,
        ),
        HttpFailure::ServerError => (
            tx_submit_flow::Event::HttpServerFailed,
            TxSubmitResultClass::ServerError,
            TxSubmitError::ServerError,
        ),
        HttpFailure::Refused(status) => (
            tx_submit_flow::Event::HttpRefused,
            TxSubmitResultClass::Refused,
            TxSubmitError::HttpRejected { status },
        ),
    })
}

fn classify_read_blockhash_http_status(
    response: &RpcHttpResponse,
) -> Option<(read_blockhash_flow::Event, TxSubmitError)> {
    Some(match classify_http_failure(response.status)? {
        HttpFailure::RateLimited => (
            read_blockhash_flow::Event::HttpRateLimited,
            TxSubmitError::RateLimited,
        ),
        HttpFailure::ServerError => (
            read_blockhash_flow::Event::HttpServerFailed,
            TxSubmitError::ServerError,
        ),
        HttpFailure::Refused(status) => (
            read_blockhash_flow::Event::HttpRefused,
            TxSubmitError::HttpRejected { status },
        ),
    })
}

fn encode_request(method: &str, params: Value) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": RPC_ID,
        "method": method,
        "params": params,
    })
    .to_string()
}

pub(crate) fn latest_blockhash_params(
    commitment: Commitment,
    min_context_slot: Option<Slot>,
) -> Value {
    let mut config = json!({ "commitment": commitment.as_str() });
    if let Some(floor) = min_context_slot {
        config["minContextSlot"] = json!(floor.get());
    }
    json!([config])
}

/// Read the required signer count from a serialized Solana message header.
/// Legacy messages start with `num_required_signatures`; v0 messages start
/// with the `0x80` version prefix followed by the same header byte.
fn message_required_signatures(message: &UnsignedMessage) -> Result<usize, TxSubmitError> {
    let bytes = message.bytes();
    let first = *bytes.first().ok_or(TxSubmitError::InvalidRequest)?;
    let required = if first & 0x80 == 0 {
        first
    } else {
        if first & 0x7f != 0 {
            return Err(TxSubmitError::InvalidRequest);
        }
        *bytes.get(1).ok_or(TxSubmitError::InvalidRequest)?
    };
    if required == 0 {
        return Err(TxSubmitError::InvalidRequest);
    }
    Ok(usize::from(required))
}

fn compact_u16_len(value: usize) -> usize {
    if value < 0x80 {
        1
    } else if value < 0x4000 {
        2
    } else {
        3
    }
}

fn encode_compact_u16(value: usize) -> Result<Vec<u8>, TxSubmitError> {
    let mut remaining = u16::try_from(value).map_err(|_| TxSubmitError::InvalidRequest)?;
    let mut out = Vec::with_capacity(3);
    loop {
        let mut byte = (remaining & 0x7f) as u8;
        remaining >>= 7;
        if remaining != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if remaining == 0 {
            break;
        }
    }
    Ok(out)
}

/// Build the complete placeholder transaction envelope for an unsigned legacy
/// or v0 message: compact-u16 signature count equal to the message header's
/// required signer count, that many all-zero 64-byte placeholder signatures,
/// then the exact message bytes. Simulation must never receive a bare message.
pub(crate) fn unsigned_transaction_bytes(
    message: &UnsignedMessage,
) -> Result<Vec<u8>, TxSubmitError> {
    if message.is_empty() {
        return Err(TxSubmitError::InvalidRequest);
    }
    let required = message_required_signatures(message)?;
    let signature_bytes = required
        .checked_mul(ZERO_SIGNATURE.len())
        .ok_or(TxSubmitError::InvalidRequest)?;
    let total = compact_u16_len(required)
        .checked_add(signature_bytes)
        .and_then(|size| size.checked_add(message.len()))
        .ok_or(TxSubmitError::InvalidRequest)?;
    if total > MAX_TRANSACTION_BYTES {
        return Err(TxSubmitError::InvalidRequest);
    }
    let prefix = encode_compact_u16(required)?;
    let mut bytes = Vec::with_capacity(total);
    bytes.extend_from_slice(&prefix);
    for _ in 0..required {
        bytes.extend_from_slice(&ZERO_SIGNATURE);
    }
    bytes.extend_from_slice(message.bytes());
    Ok(bytes)
}

pub(crate) fn simulate_params_with_floor(
    message: &UnsignedMessage,
    commitment: Commitment,
    post_accounts: &[AccountId],
    min_context_slot: Option<Slot>,
) -> Result<Value, TxSubmitError> {
    let envelope = unsigned_transaction_bytes(message)?;
    if post_accounts.len() > 256 {
        return Err(TxSubmitError::InvalidRequest);
    }
    let mut seen = BTreeSet::new();
    let mut addresses = Vec::with_capacity(post_accounts.len());
    for account in post_accounts {
        let canonical =
            WalletAddress::parse(account.as_str()).map_err(|_| TxSubmitError::InvalidRequest)?;
        if !seen.insert(canonical.as_str().to_string()) {
            return Err(TxSubmitError::InvalidRequest);
        }
        addresses.push(canonical.as_str().to_string());
    }
    let encoded = base64::engine::general_purpose::STANDARD.encode(envelope);
    let mut config = json!({
        "encoding": "base64",
        "sigVerify": false,
        "replaceRecentBlockhash": false,
        "commitment": commitment.as_str(),
    });
    if let Some(floor) = min_context_slot {
        config["minContextSlot"] = json!(floor.get());
    }
    if !addresses.is_empty() {
        config["accounts"] = json!({
            "encoding": "base64",
            "addresses": addresses,
        });
    }
    Ok(json!([encoded, config]))
}

pub(crate) fn balance_params(wallet: &WalletAddress, commitment: Commitment) -> Value {
    json!([wallet.as_str(), { "commitment": commitment.as_str() }])
}

pub(crate) fn send_params(signed: &SignedTransaction, commitment: Commitment) -> Value {
    let encoded = base64::engine::general_purpose::STANDARD.encode(signed.bytes());
    json!([
        encoded,
        {
            "encoding": "base64",
            "skipPreflight": false,
            "preflightCommitment": commitment.as_str(),
            "maxRetries": 0,
        }
    ])
}

pub(crate) fn signature_statuses_params(signatures: &[SignatureBytes]) -> Value {
    let encoded: Vec<String> = signatures
        .iter()
        .map(|signature| signature.to_base58())
        .collect();
    json!([
        encoded,
        { "searchTransactionHistory": true }
    ])
}

pub(crate) fn block_height_params(commitment: Commitment) -> Value {
    json!([{ "commitment": commitment.as_str() }])
}

pub(crate) fn rent_exemption_params(
    bytes: u32,
    commitment: Commitment,
    min_context_slot: Option<Slot>,
) -> Value {
    let mut config = json!({ "commitment": commitment.as_str() });
    if let Some(floor) = min_context_slot {
        config["minContextSlot"] = json!(floor.get());
    }
    json!([bytes, config])
}

pub(crate) fn fee_for_message_params(
    message: &UnsignedMessage,
    commitment: Commitment,
    min_context_slot: Option<Slot>,
) -> Value {
    let encoded = base64::engine::general_purpose::STANDARD.encode(message.bytes());
    let mut config = json!({ "encoding": "base64", "commitment": commitment.as_str() });
    if let Some(floor) = min_context_slot {
        config["minContextSlot"] = json!(floor.get());
    }
    json!([encoded, config])
}

fn rpc_object(root: &Value) -> Result<&serde_json::Map<String, Value>, TxSubmitError> {
    let object = root.as_object().ok_or(TxSubmitError::MalformedResponse)?;
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(TxSubmitError::MalformedResponse);
    }
    if object.get("id").and_then(Value::as_u64) != Some(RPC_ID) {
        return Err(TxSubmitError::MalformedResponse);
    }
    Ok(object)
}

fn get_result(root: &Value) -> Result<&Value, TxSubmitError> {
    let object = rpc_object(root)?;
    if let Some(error) = object.get("error")
        && !error.is_null()
    {
        return Err(classify_jsonrpc_error(error));
    }
    object.get("result").ok_or(TxSubmitError::MalformedResponse)
}

fn classify_jsonrpc_error(error: &Value) -> TxSubmitError {
    match error.get("code").and_then(Value::as_i64) {
        Some(code) => TxSubmitError::JsonRpcError { code },
        None => TxSubmitError::MalformedResponse,
    }
}

fn context_slot(result: &Value) -> Result<Slot, TxSubmitError> {
    let slot = result
        .get("context")
        .and_then(|context| context.get("slot"))
        .and_then(Value::as_u64)
        .ok_or(TxSubmitError::MalformedResponse)?;
    Ok(Slot(slot))
}

pub(crate) fn parse_latest_blockhash(root: &Value) -> Result<Blockhash, TxSubmitError> {
    let result = get_result(root)?;
    let context_slot = context_slot(result)?;
    let value = result
        .get("value")
        .and_then(Value::as_object)
        .ok_or(TxSubmitError::MalformedResponse)?;
    let blockhash = value
        .get("blockhash")
        .and_then(Value::as_str)
        .ok_or(TxSubmitError::MalformedResponse)?;
    WalletAddress::parse(blockhash).map_err(|_| TxSubmitError::MalformedResponse)?;
    let last_valid_block_height = value
        .get("lastValidBlockHeight")
        .and_then(Value::as_u64)
        .ok_or(TxSubmitError::MalformedResponse)?;
    Ok(Blockhash {
        blockhash: blockhash.to_string(),
        last_valid_block_height,
        context_slot,
    })
}

pub(crate) struct SimulationPostAccount {
    pub(crate) lamports: u64,
    pub(crate) owner: Option<AccountId>,
    pub(crate) data: Vec<u8>,
    pub(crate) closed: bool,
}

pub(crate) struct ParsedSimulation {
    pub(crate) context_slot: Slot,
    pub(crate) outcome: SimulationOutcome,
    pub(crate) post_accounts: Vec<SimulationPostAccount>,
}

fn extract_simulation_diagnostic(root: &Value) -> Option<SimulationDiagnostic> {
    let object = root.as_object()?;
    if let Some(error) = object.get("error").filter(|value| !value.is_null()) {
        let rpc_error_code = error.get("code").and_then(Value::as_i64);
        let rpc_error_message = error
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_string);
        let rpc_error_data = error
            .get("data")
            .filter(|value| !value.is_null())
            .map(|value| match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            });
        if rpc_error_code.is_none() && rpc_error_message.is_none() && rpc_error_data.is_none() {
            return None;
        }
        return Some(SimulationDiagnostic {
            rpc_error_code,
            rpc_error_message,
            rpc_error_data,
            simulation_err: None,
            logs: Vec::new(),
            units_consumed: None,
        });
    }
    let value = object.get("result")?.get("value")?.as_object()?;
    let simulation_err = value
        .get("err")
        .filter(|err| !err.is_null())
        .map(Value::to_string);
    let units_consumed = value.get("unitsConsumed").and_then(Value::as_u64);
    let logs: Vec<String> = value
        .get("logs")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if simulation_err.is_none() && !log_indicates_error(&logs) {
        return None;
    }
    Some(SimulationDiagnostic {
        rpc_error_code: None,
        rpc_error_message: None,
        rpc_error_data: None,
        simulation_err,
        logs,
        units_consumed,
    })
}

fn parse_simulation_detailed_inner(
    root: &Value,
    expected_accounts: &[AccountId],
    allow_closed: bool,
) -> Result<ParsedSimulation, TxSubmitError> {
    let result = get_result(root)?;
    let context_slot = context_slot(result)?;
    let value = result
        .get("value")
        .and_then(Value::as_object)
        .ok_or(TxSubmitError::MalformedResponse)?;
    let err_value = value.get("err").ok_or(TxSubmitError::MalformedResponse)?;
    let units_consumed = match value.get("unitsConsumed") {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.as_u64().ok_or(TxSubmitError::MalformedResponse)?),
    };
    let logs: Vec<String> = match value.get("logs") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => {
            let mut logs = Vec::with_capacity(items.len());
            for item in items {
                logs.push(
                    item.as_str()
                        .ok_or(TxSubmitError::MalformedResponse)?
                        .to_string(),
                );
            }
            logs
        }
        Some(_) => return Err(TxSubmitError::MalformedResponse),
    };

    let mut post_accounts = Vec::new();
    if !expected_accounts.is_empty() {
        let items = value
            .get("accounts")
            .and_then(Value::as_array)
            .ok_or(TxSubmitError::MalformedResponse)?;
        if items.len() != expected_accounts.len() {
            return Err(TxSubmitError::MalformedResponse);
        }
        for entry in items {
            if entry.is_null() {
                if allow_closed {
                    post_accounts.push(SimulationPostAccount {
                        lamports: 0,
                        owner: None,
                        data: Vec::new(),
                        closed: true,
                    });
                    continue;
                }
                return Err(TxSubmitError::MalformedResponse);
            }
            let object = entry.as_object().ok_or(TxSubmitError::MalformedResponse)?;
            let lamports = object
                .get("lamports")
                .and_then(Value::as_u64)
                .ok_or(TxSubmitError::MalformedResponse)?;
            let owner_text = object
                .get("owner")
                .and_then(Value::as_str)
                .ok_or(TxSubmitError::MalformedResponse)?;
            let owner =
                WalletAddress::parse(owner_text).map_err(|_| TxSubmitError::MalformedResponse)?;
            let data_array = object
                .get("data")
                .and_then(Value::as_array)
                .ok_or(TxSubmitError::MalformedResponse)?;
            if data_array.len() != 2 || data_array[1].as_str() != Some("base64") {
                return Err(TxSubmitError::MalformedResponse);
            }
            let data_text = data_array[0]
                .as_str()
                .ok_or(TxSubmitError::MalformedResponse)?;
            if data_text.len() > MAX_ACCOUNT_DATA_BYTES.saturating_mul(2) + 4 {
                return Err(TxSubmitError::MalformedResponse);
            }
            let data = base64::engine::general_purpose::STANDARD
                .decode(data_text)
                .map_err(|_| TxSubmitError::MalformedResponse)?;
            if data.len() > MAX_ACCOUNT_DATA_BYTES {
                return Err(TxSubmitError::MalformedResponse);
            }
            if let Some(executable) = object.get("executable")
                && !executable.is_boolean()
            {
                return Err(TxSubmitError::MalformedResponse);
            }
            post_accounts.push(SimulationPostAccount {
                lamports,
                owner: Some(AccountId::new(owner.as_str())),
                data,
                closed: false,
            });
        }
    } else if let Some(accounts) = value.get("accounts")
        && !accounts.is_null()
        && !accounts.is_array()
    {
        return Err(TxSubmitError::MalformedResponse);
    }

    let outcome = if !err_value.is_null() {
        let mut text = err_value.to_string();
        for log in &logs {
            text.push('\n');
            text.push_str(log);
        }
        SimulationOutcome::failed(classify_text(&text), units_consumed)
    } else if log_indicates_error(&logs) {
        SimulationOutcome::failed(classify_text(&logs.join("\n")), units_consumed)
    } else {
        SimulationOutcome::passed(units_consumed)
    };
    Ok(ParsedSimulation {
        context_slot,
        outcome,
        post_accounts,
    })
}

pub(crate) fn parse_balance(root: &Value) -> Result<WalletBalance, TxSubmitError> {
    let result = get_result(root)?;
    let context_slot = context_slot(result)?;
    let lamports = result
        .get("value")
        .and_then(Value::as_u64)
        .ok_or(TxSubmitError::MalformedResponse)?;
    Ok(WalletBalance {
        lamports,
        context_slot,
    })
}

pub(crate) fn parse_send(
    root: &Value,
    signed: &SignedTransaction,
) -> Result<SendOutcome, TxSubmitError> {
    let object = rpc_object(root)?;
    if let Some(error) = object.get("error")
        && !error.is_null()
    {
        return parse_send_error(error, signed);
    }
    let result = object
        .get("result")
        .ok_or(TxSubmitError::MalformedResponse)?;
    let signature_text = result.as_str().ok_or(TxSubmitError::MalformedResponse)?;
    let signature = SignatureBytes::parse_base58(signature_text)
        .map_err(|_| TxSubmitError::MalformedResponse)?;
    if signature != signed.signature() {
        return Err(TxSubmitError::SignatureMismatch);
    }
    Ok(SendOutcome::Accepted { signature })
}

fn parse_send_error(
    error: &Value,
    signed: &SignedTransaction,
) -> Result<SendOutcome, TxSubmitError> {
    let object = error.as_object().ok_or(TxSubmitError::MalformedResponse)?;
    let code = object.get("code").and_then(Value::as_i64);
    let text = error.to_string();
    let lower = text.to_ascii_lowercase();
    if lower.contains("already processed")
        || lower.contains("alreadyprocessed")
        || lower.contains("already been processed")
        || lower.contains("has already been processed")
        || lower.contains("already in ledger")
    {
        return Ok(SendOutcome::DuplicateAccepted {
            signature: signed.signature(),
        });
    }
    if lower.contains("blockhash not found")
        || lower.contains("blockhashnotfound")
        || lower.contains("blockhash expired")
        || lower.contains("blockhashexpired")
        || lower.contains("block height exceeded")
        || lower.contains("blockheightexceeded")
    {
        return Ok(SendOutcome::Rejected {
            code: WriteErrorCode::BlockhashExpired,
        });
    }
    let data_has_err = object
        .get("data")
        .and_then(|data| data.get("err"))
        .is_some_and(|value| !value.is_null());
    let preflight = code == Some(-32002) || lower.contains("simulation failed") || data_has_err;
    if preflight {
        return Ok(SendOutcome::Rejected {
            code: classify_text(&text),
        });
    }
    match code {
        Some(code) => Err(TxSubmitError::JsonRpcError { code }),
        None => Err(TxSubmitError::MalformedResponse),
    }
}

pub(crate) fn parse_signature_statuses(
    root: &Value,
    expected: usize,
) -> Result<SignatureStatuses, TxSubmitError> {
    let result = get_result(root)?;
    let context_slot = context_slot(result)?;
    let values = result
        .get("value")
        .and_then(Value::as_array)
        .ok_or(TxSubmitError::MalformedResponse)?;
    if values.len() != expected {
        return Err(TxSubmitError::MalformedResponse);
    }
    let mut statuses = Vec::with_capacity(values.len());
    for entry in values {
        if entry.is_null() {
            statuses.push(SignatureStatus::NotFound);
            continue;
        }
        let object = entry.as_object().ok_or(TxSubmitError::MalformedResponse)?;
        let slot = object
            .get("slot")
            .and_then(Value::as_u64)
            .ok_or(TxSubmitError::MalformedResponse)?;
        let err = object.get("err").ok_or(TxSubmitError::MalformedResponse)?;
        if !err.is_null() {
            statuses.push(SignatureStatus::Failed {
                slot: Slot(slot),
                error: classify_text(&err.to_string()),
            });
            continue;
        }
        let confirmations = match object.get("confirmations") {
            None | Some(Value::Null) => None,
            Some(value) => Some(value.as_u64().ok_or(TxSubmitError::MalformedResponse)?),
        };
        let status = match object.get("confirmationStatus") {
            Some(Value::String(text)) => match text.as_str() {
                "processed" => SignatureStatus::Processed {
                    slot: Slot(slot),
                    confirmations,
                },
                "confirmed" => SignatureStatus::Confirmed {
                    slot: Slot(slot),
                    confirmations,
                },
                "finalized" => SignatureStatus::Finalized {
                    slot: Slot(slot),
                    confirmations,
                },
                _ => SignatureStatus::Unknown {
                    slot: Some(Slot(slot)),
                },
            },
            None | Some(Value::Null) => SignatureStatus::Unknown {
                slot: Some(Slot(slot)),
            },
            Some(_) => return Err(TxSubmitError::MalformedResponse),
        };
        statuses.push(status);
    }
    Ok(SignatureStatuses {
        context_slot,
        statuses,
    })
}

pub(crate) fn parse_block_height(root: &Value) -> Result<u64, TxSubmitError> {
    get_result(root)?
        .as_u64()
        .ok_or(TxSubmitError::MalformedResponse)
}

pub(crate) fn parse_rent_exemption_quote(
    root: &Value,
    bytes: u32,
) -> Result<(RentExemption, Option<Slot>), TxSubmitError> {
    let result = get_result(root)?;
    if let Some(lamports) = result.as_u64() {
        return Ok((RentExemption { bytes, lamports }, None));
    }
    let lamports = result
        .get("value")
        .and_then(Value::as_u64)
        .ok_or(TxSubmitError::MalformedResponse)?;
    let context_slot = context_slot(result)?;
    Ok((RentExemption { bytes, lamports }, Some(context_slot)))
}

pub(crate) fn parse_fee_for_message(root: &Value) -> Result<FeeQuote, TxSubmitError> {
    let result = get_result(root)?;
    let context_slot = context_slot(result)?;
    let value = result
        .get("value")
        .ok_or(TxSubmitError::MalformedResponse)?;
    if value.is_null() {
        return Err(TxSubmitError::FeeUnavailable);
    }
    let lamports = value.as_u64().ok_or(TxSubmitError::MalformedResponse)?;
    Ok(FeeQuote {
        lamports,
        context_slot,
    })
}

fn log_indicates_error(logs: &[String]) -> bool {
    logs.iter().any(|log| {
        let lower = log.to_ascii_lowercase();
        lower.contains("program failed")
            || lower.contains("error code:")
            || lower.contains("error:")
            || lower.contains("panicked at")
            || lower.contains("custom program error")
    })
}

fn classify_text(text: &str) -> WriteErrorCode {
    let lower = text.to_ascii_lowercase();
    let has = |needle: &str| lower.contains(needle);

    if has("blockhash not found")
        || has("blockhashnotfound")
        || has("blockhash expired")
        || has("blockhashexpired")
        || has("block height exceeded")
        || has("blockheightexceeded")
    {
        return WriteErrorCode::BlockhashExpired;
    }
    if has("withdrawtoolarge")
        || has("withdrawtoosmall")
        || has("maximumwithdrawvaluezero")
        || has("withdrawwouldviolatehealth")
    {
        return WriteErrorCode::WithdrawWouldViolateHealth;
    }
    if has("netvalueremainingtoosmall") {
        return WriteErrorCode::NetValueRemainingTooSmall;
    }
    if has("liabilitiesbiggerthanassets") {
        return WriteErrorCode::LiabilitiesBiggerThanAssets;
    }
    if has("worseltvthanunhealthyltv") {
        return WriteErrorCode::WorseLtvThanUnhealthyLtv;
    }
    if has("obligationcollateralempty") {
        return WriteErrorCode::ObligationCollateralEmpty;
    }
    if has("obligationinobsoletereserve") {
        return WriteErrorCode::ObligationInObsoleteReserve;
    }
    if has("inconsistentelevationgroup") {
        return WriteErrorCode::InconsistentElevationGroup;
    }
    if has("worseltvblocked") {
        return WriteErrorCode::WorseLtvBlocked;
    }
    if has("depositlimitexceeded") {
        return WriteErrorCode::DepositLimitExceeded;
    }
    if has("depositdisabledoutsideelevationgroup") {
        return WriteErrorCode::DepositDisabledOutsideElevationGroup;
    }
    if has("sameelevationgroupmismatch") {
        return WriteErrorCode::SameElevationGroupMismatch;
    }
    if has("maxreservesascollateral") {
        return WriteErrorCode::MaxReservesAsCollateral;
    }
    if has("insufficientliquidity") {
        return WriteErrorCode::InsufficientLiquidity;
    }
    if has("withdrawqueuerequired") {
        return WriteErrorCode::WithdrawQueueRequired;
    }
    if has("withdrawalcapreached") {
        return WriteErrorCode::WithdrawalCapReached;
    }
    if has("collateralstakedinfarm") || has("farmaccountsmissing") {
        return WriteErrorCode::CollateralStakedInFarm;
    }
    if has("obligationpdaoccupied")
        || has("accountalreadyinitialized")
        || has("already in use")
        || has("alreadyinuse")
    {
        return WriteErrorCode::ObligationPdaOccupied;
    }
    if has("usermetadatainvalid") {
        return WriteErrorCode::UserMetadataInvalid;
    }
    if has("insufficientrentbalance") || has("insufficient funds") {
        return WriteErrorCode::InsufficientRentBalance;
    }
    if has("obligationstale") {
        return WriteErrorCode::ObligationStale;
    }
    if has("reservestale") {
        return WriteErrorCode::ReserveStale;
    }
    if has("reserveobsolete") || has("reservedeprecated") {
        return WriteErrorCode::ReserveObsolete;
    }
    if has("reserveversionmismatch") || has("reserveversion") {
        return WriteErrorCode::ReserveVersionMismatch;
    }
    if has("reserveemergencymode") {
        return WriteErrorCode::ReserveEmergencyMode;
    }
    if has("sourcetokenaccountmissing") {
        return WriteErrorCode::SourceTokenAccountMissing;
    }
    if has("destinationtokenaccountunavailable") {
        return WriteErrorCode::DestinationTokenAccountUnavailable;
    }
    WriteErrorCode::SimulationFailed
}
