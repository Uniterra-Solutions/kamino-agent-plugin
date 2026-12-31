//! ReadAccount, ScanAccounts, CheckNetwork and ReadTransaction task handles
//! plus private JSON-RPC 2.0 wire implementation.
//!
//! This module encodes JSON-RPC 2.0 POST requests, classifies transport, HTTP
//! and JSON-RPC failures as pure functions, decodes Solana account data and
//! drives the declared `read_account_flow`/`scan_accounts_flow` state
//! machines. It never reads a clock, waits, sleeps, retries or backs off;
//! timeout, retry and backoff scheduling belong to the Host outside every task.
//! It returns typed result classes only, never a control retryable decision.
//!
//! Standard Solana `getProgramAccounts` has no cursor option. When a scan
//! request carries a cursor, the cursor is encoded as a provider pagination
//! extension (`cursor` option inside the `getProgramAccounts` config object)
//! for providers that offer a cursor-paginated equivalent; the plugin never
//! assumes that a plain standard node paginates. Providers that do not support
//! the extension reject the config (mapped to `Rejected`), and a continuation
//! cursor is only read from provider response fields (`nextCursor` /
//! `next_cursor`), never invented.

use serde_json::{Map, Value, json};
use uniclaviger_data::contracts::StopReason;
use uniclaviger_data::position::{
    MAX_ACCOUNT_DATA_BYTES, ObservedAccount, ObservedAccountEntry, ObservedBatch,
    PositionAccountSnapshot, PositionBatchInput, PositionError, PositionFailure,
    PositionTaskResult,
};
use uniclaviger_data::shapes::{AccountFilter, AccountId, ChainAccount, Slot, WalletAddress};

use crate::task::{
    CheckNetworkResultClass, ReadAccountResultClass, ReadBatchResultClass,
    ReadTransactionResultClass, ScanAccountsResultClass, check_network_flow, read_account_flow,
    read_batch_flow, read_transaction_flow, scan_accounts_flow,
};
use crate::{
    CheckNetworkError, CheckNetworkRequest, ReadAccountError, ReadAccountRequest, ReadBatchError,
    ReadBatchRequest, ReadTransaction, ReadTransactionError, ReadTransactionInstruction,
    ReadTransactionRequest, RpcHttpRequest, RpcTransport, RpcTransportError, ScanAccount,
    ScanAccountsError, ScanAccountsRequest, decode_base64, encode_base64,
};

const RPC_ID: u64 = 1;
const MAX_BATCH_ACCOUNTS: usize = 100;
const MAINNET_GENESIS_HASH: &str = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";
const TRUNCATED_KEYS: &[&str] = &[
    "truncated",
    "isTruncated",
    "is_truncated",
    "limitReached",
    "limit_reached",
    "capped",
];
const INTERRUPTED_KEYS: &[&str] = &[
    "interrupted",
    "paginationInterrupted",
    "pagination_interrupted",
];
const CURSOR_KEYS: &[&str] = &["next_cursor", "nextCursor"];

/// One decoded account-scan page outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanAccountsOutcome {
    pub terminal: scan_accounts_flow::State,
    pub result_class: ScanAccountsResultClass,
    pub context_slot: Option<Slot>,
    pub min_context_slot: Option<Slot>,
    pub accounts: Vec<ScanAccount>,
    pub next_cursor: Option<String>,
    pub stop_reason: Option<StopReason>,
    pub error: Option<ScanAccountsError>,
}

impl ScanAccountsOutcome {
    fn finish(
        decoding_state: scan_accounts_flow::State,
        result_class: ScanAccountsResultClass,
        context_slot: Option<Slot>,
        min_context_slot: Option<Slot>,
        accounts: Vec<ScanAccount>,
        next_cursor: Option<String>,
        stop_reason: Option<StopReason>,
        error: Option<ScanAccountsError>,
    ) -> Self {
        let decoding_event = match result_class {
            ScanAccountsResultClass::Complete => scan_accounts_flow::Event::Decode,
            ScanAccountsResultClass::StoppedByBudget => scan_accounts_flow::Event::BudgetExhausted,
            ScanAccountsResultClass::StoppedDuplicateCursor => {
                scan_accounts_flow::Event::DuplicateCursorStop
            }
            ScanAccountsResultClass::UnavailableTimeout
            | ScanAccountsResultClass::Refused
            | ScanAccountsResultClass::Failed
            | ScanAccountsResultClass::Unsupported => scan_accounts_flow::Event::DecodeFailed,
        };
        let reach_event = match result_class {
            ScanAccountsResultClass::Complete => scan_accounts_flow::Event::ReachComplete,
            ScanAccountsResultClass::UnavailableTimeout => scan_accounts_flow::Event::ReachTimeout,
            ScanAccountsResultClass::Refused => scan_accounts_flow::Event::ReachRefused,
            ScanAccountsResultClass::StoppedByBudget => scan_accounts_flow::Event::ReachBudget,
            ScanAccountsResultClass::StoppedDuplicateCursor => {
                scan_accounts_flow::Event::ReachDuplicateCursor
            }
            ScanAccountsResultClass::Failed => scan_accounts_flow::Event::ReachFailed,
            ScanAccountsResultClass::Unsupported => scan_accounts_flow::Event::ReachUnsupported,
        };
        let finalizing = scan_step(scan_step(decoding_state, decoding_event), reach_event);
        debug_assert_eq!(finalizing, result_class.terminal_state());
        Self {
            terminal: finalizing,
            result_class,
            context_slot,
            min_context_slot,
            accounts,
            next_cursor,
            stop_reason,
            error,
        }
    }

    fn failure(decoding_state: scan_accounts_flow::State, error: ScanAccountsError) -> Self {
        let class = scan_class_for_error(error);
        Self::finish(
            decoding_state,
            class,
            None,
            None,
            Vec::new(),
            None,
            Some(generic_stop_for_error(error)),
            Some(error),
        )
    }
}

/// One decoded ReadAccount outcome: account content or explicit absence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadAccountOutcome {
    pub terminal: read_account_flow::State,
    pub result_class: ReadAccountResultClass,
    pub context_slot: Option<Slot>,
    pub account: Option<ChainAccount>,
    pub stop_reason: Option<StopReason>,
    pub error: Option<ReadAccountError>,
}

impl ReadAccountOutcome {
    fn failure(decoding_state: read_account_flow::State, error: ScanAccountsError) -> Self {
        let read_error = read_error_from_scan(error);
        finish_read_account(
            decoding_state,
            failure_outcome(
                rpc_class_for_error(error),
                generic_stop_for_error(error),
                read_error,
            ),
        )
    }

    fn http_failure(decoding_state: read_account_flow::State, stop: StopReason) -> Self {
        finish_read_account(
            decoding_state,
            failure_outcome(class_for_stop(stop), stop, http_error_for_stop(stop)),
        )
    }
}

/// ReadAccount task wrapper over an injected transport. One invocation
/// performs one `getAccountInfo` exchange and returns the account content or
/// explicit absence evidence plus typed result classification.
pub struct ReadAccountTask<'a> {
    transport: &'a dyn RpcTransport,
}

impl<'a> ReadAccountTask<'a> {
    pub fn new(transport: &'a dyn RpcTransport) -> Self {
        Self { transport }
    }

    /// Run one ReadAccount operation through its declared state machine.
    pub fn run(&self, request: &ReadAccountRequest) -> ReadAccountOutcome {
        let mut state = transition(
            read_account_flow::State::Accepted,
            read_account_flow::Event::Accept,
        );
        let body = match encode_read_account_request(request) {
            Ok(body) => body,
            Err(error) => {
                state = transition(state, read_account_flow::Event::Send);
                let unsupported = matches!(
                    error,
                    ScanAccountsError::WrongNetwork | ScanAccountsError::UnsupportedMethod
                );
                state = transition(
                    state,
                    if unsupported {
                        read_account_flow::Event::UnsupportedQuery
                    } else {
                        read_account_flow::Event::HttpRefused
                    },
                );
                return ReadAccountOutcome::failure(state, error);
            }
        };

        match self.transport.post(&RpcHttpRequest {
            url: request.url.clone(),
            body,
        }) {
            Err(RpcTransportError::Timeout) => {
                state = transition(state, read_account_flow::Event::TransportTimedOut);
                state = transition(state, read_account_flow::Event::Receive);
                ReadAccountOutcome::failure(state, ScanAccountsError::TransportTimeout)
            }
            Err(RpcTransportError::ConnectionFailed) => {
                state = transition(state, read_account_flow::Event::TransportFailed);
                state = transition(state, read_account_flow::Event::Receive);
                ReadAccountOutcome::failure(state, ScanAccountsError::TransportFailed)
            }
            Ok(response) => {
                state = transition(state, read_account_flow::Event::Send);
                if let Some(stop) = classify_http_status(response.status) {
                    state = transition(state, read_account_flow::Event::HttpRefused);
                    return ReadAccountOutcome::http_failure(state, stop);
                }
                state = transition(state, read_account_flow::Event::Receive);

                let parsed = match parse_rpc_response_detailed(&response.body, RPC_ID) {
                    Ok(parsed) => parsed,
                    Err(error) => return ReadAccountOutcome::failure(state, error),
                };
                let decoded = match decode_account_info_detailed(&parsed.result, &request.address) {
                    Ok(decoded) => decoded,
                    Err(error) => return ReadAccountOutcome::failure(state, error),
                };

                let (class, stop_reason, error) = if parsed.truncated {
                    (
                        ReadAccountResultClass::StoppedByBudget,
                        Some(StopReason::LimitReached),
                        Some(ReadAccountError::Truncated),
                    )
                } else if parsed.interrupted {
                    (
                        ReadAccountResultClass::Failed,
                        Some(StopReason::PaginationInterrupted),
                        Some(ReadAccountError::PaginationInterrupted),
                    )
                } else if decoded.context_slot.is_none() {
                    (
                        ReadAccountResultClass::Failed,
                        Some(StopReason::SourceFailed),
                        Some(ReadAccountError::SlotMissing),
                    )
                } else {
                    (ReadAccountResultClass::Complete, None, None)
                };
                let outcome = ReadAccountOutcome {
                    terminal: read_account_flow::State::Finalizing,
                    result_class: class,
                    context_slot: decoded.context_slot,
                    account: decoded.accounts.into_iter().next(),
                    stop_reason,
                    error,
                };
                finish_read_account(state, outcome)
            }
        }
    }
}

/// Complete or explicitly failed ReadBatch outcome. It carries the frozen
/// single-batch observed value on success and the typed error/result class on
/// failure without ever retrying, splitting or switching endpoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadBatchOutcome {
    pub terminal: read_batch_flow::State,
    pub result_class: ReadBatchResultClass,
    pub context_slot: Option<Slot>,
    pub min_context_slot: Slot,
    pub batch: Option<ObservedBatch>,
    pub stop_reason: Option<StopReason>,
    pub error: Option<ReadBatchError>,
}

impl ReadBatchOutcome {
    /// Typed single-batch result. Failure detail is preserved on this outcome;
    /// this projection maps only the fixed class and named error into the
    /// shared typed failure.
    pub fn task_result(&self) -> PositionTaskResult<ObservedBatch> {
        match &self.batch {
            Some(batch) => PositionTaskResult::Completed(batch.clone()),
            None => {
                let class = self.result_class;
                let error = self.error.unwrap_or(ReadBatchError::MalformedResponse);
                PositionTaskResult::Failed(PositionFailure::new(position_error_for_batch(
                    class, error,
                )))
            }
        }
    }
}

/// ReadBatch single final batch task wrapper over one injected transport. It
/// accepts the retained scan evidence S, exploration high slot, caller floor
/// and unique ordered demand, and makes exactly one confirmed
/// `getMultipleAccounts` request at minContextSlot=F=max(callerFloor,S,
/// explorationHighSlot). It never scans, calls getGenesisHash, retries, sleeps,
/// switches endpoints or uses an exploration cache.
pub struct ReadBatchTask<'a> {
    transport: &'a dyn RpcTransport,
}

impl<'a> ReadBatchTask<'a> {
    pub fn new(transport: &'a dyn RpcTransport) -> Self {
        Self { transport }
    }

    /// Run one ReadBatch operation through its declared state machine.
    pub fn run(&self, request: &ReadBatchRequest) -> ReadBatchOutcome {
        let floor = request.input.min_context_slot();
        let mut state = read_batch_step(
            read_batch_flow::State::Accepted,
            read_batch_flow::Event::Accept,
        );
        if request.input.demand().addresses().len() > MAX_BATCH_ACCOUNTS {
            state = read_batch_step(state, read_batch_flow::Event::RequestInvalid);
            return read_batch_finish(
                state,
                read_batch_failure_outcome(
                    ReadBatchResultClass::Unsupported,
                    ReadBatchError::BatchLimitExceeded,
                    None,
                    floor,
                ),
            );
        }
        state = read_batch_step(state, read_batch_flow::Event::RequestValid);

        let body = match encode_read_batch_request(request, floor) {
            Ok(body) => body,
            Err(error) => {
                let class = read_batch_class_for_error(error);
                state = read_batch_step(state, read_batch_flow::Event::Send);
                state = read_batch_step(state, read_batch_decoding_event(class));
                state = read_batch_step(state, read_batch_flow::Event::DecodeFailed);
                return read_batch_finish(
                    state,
                    read_batch_failure_from(class, error, None, floor),
                );
            }
        };

        let response = match self.transport.post(&RpcHttpRequest {
            url: request.url.clone(),
            body,
        }) {
            Ok(response) => {
                state = read_batch_step(state, read_batch_flow::Event::Send);
                response
            }
            Err(RpcTransportError::Timeout) => {
                state = read_batch_step(state, read_batch_flow::Event::TransportTimedOut);
                let failure = read_batch_failure_from(
                    ReadBatchResultClass::UnavailableTimeout,
                    ReadBatchError::TransportTimeout,
                    None,
                    floor,
                );
                state = read_batch_step(
                    state,
                    read_batch_decoding_event(ReadBatchResultClass::UnavailableTimeout),
                );
                state = read_batch_step(state, read_batch_flow::Event::DecodeFailed);
                return read_batch_finish(state, failure);
            }
            Err(RpcTransportError::ConnectionFailed) => {
                state = read_batch_step(state, read_batch_flow::Event::TransportFailed);
                let failure = read_batch_failure_from(
                    ReadBatchResultClass::Failed,
                    ReadBatchError::TransportFailed,
                    None,
                    floor,
                );
                state = read_batch_step(
                    state,
                    read_batch_decoding_event(ReadBatchResultClass::Failed),
                );
                state = read_batch_step(state, read_batch_flow::Event::DecodeFailed);
                return read_batch_finish(state, failure);
            }
        };

        if let Some(error) = classify_scan_http_status(response.status) {
            let error = read_batch_error_from_scan(error);
            let class = read_batch_class_for_error(error);
            state = read_batch_step(state, read_batch_decoding_event(class));
            state = read_batch_step(state, read_batch_flow::Event::DecodeFailed);
            return read_batch_finish(state, read_batch_failure_from(class, error, None, floor));
        }

        let parsed = match parse_rpc_response_detailed(&response.body, RPC_ID) {
            Ok(parsed) => parsed,
            Err(error) => {
                let error = read_batch_error_from_scan(error);
                let class = read_batch_class_for_error(error);
                state = read_batch_step(state, read_batch_decoding_event(class));
                state = read_batch_step(state, read_batch_flow::Event::DecodeFailed);
                return read_batch_finish(
                    state,
                    read_batch_failure_from(class, error, None, floor),
                );
            }
        };
        if parsed.interrupted {
            let class = ReadBatchResultClass::Failed;
            state = read_batch_step(state, read_batch_decoding_event(class));
            state = read_batch_step(state, read_batch_flow::Event::DecodeFailed);
            return read_batch_finish(
                state,
                read_batch_failure_from(class, ReadBatchError::PaginationInterrupted, None, floor),
            );
        }
        if parsed.truncated {
            let class = ReadBatchResultClass::StoppedByBudget;
            state = read_batch_step(state, read_batch_decoding_event(class));
            state = read_batch_step(state, read_batch_flow::Event::DecodeFailed);
            return read_batch_finish(
                state,
                read_batch_failure_from(class, ReadBatchError::Truncated, None, floor),
            );
        }

        match decode_read_batch_reply(&request.input, floor, &parsed.result) {
            Ok((batch, slot)) => {
                state = read_batch_step(state, read_batch_flow::Event::Receive);
                state = read_batch_step(state, read_batch_flow::Event::Decode);
                let outcome = ReadBatchOutcome {
                    terminal: read_batch_flow::State::Finalizing,
                    result_class: ReadBatchResultClass::Complete,
                    context_slot: Some(slot),
                    min_context_slot: floor,
                    batch: Some(batch),
                    stop_reason: None,
                    error: None,
                };
                read_batch_finish(state, outcome)
            }
            Err(failure) => {
                state = read_batch_step(state, read_batch_decoding_event(failure.class));
                state = read_batch_step(state, read_batch_flow::Event::DecodeFailed);
                read_batch_finish(state, failure.into_outcome(floor))
            }
        }
    }
}

/// ScanAccounts page task wrapper over an injected transport. One invocation
/// performs one `getProgramAccounts` page exchange and returns the typed page,
/// cursor, context slot/floor and complete or absent evidence classification.
pub struct ScanAccountsTask<'a> {
    transport: &'a dyn RpcTransport,
}

impl<'a> ScanAccountsTask<'a> {
    pub fn new(transport: &'a dyn RpcTransport) -> Self {
        Self { transport }
    }

    /// Run one ScanAccounts page operation through the closed scan machine.
    pub fn run(&self, request: &ScanAccountsRequest) -> ScanAccountsOutcome {
        let min_context_slot = request.min_context_slot;
        let mut state = scan_step(
            scan_accounts_flow::State::Requested,
            scan_accounts_flow::Event::Start,
        );
        let body = match encode_scan_request(request) {
            Ok(body) => body,
            Err(error) => {
                state = scan_step(state, scan_accounts_flow::Event::Send);
                let unsupported = matches!(
                    error,
                    ScanAccountsError::WrongNetwork | ScanAccountsError::UnsupportedMethod
                );
                state = scan_step(
                    state,
                    if unsupported {
                        scan_accounts_flow::Event::UnsupportedQuery
                    } else {
                        scan_accounts_flow::Event::HttpRefused
                    },
                );
                return ScanAccountsOutcome::failure(state, error);
            }
        };

        match self.transport.post(&RpcHttpRequest {
            url: request.url.clone(),
            body,
        }) {
            Err(RpcTransportError::Timeout) => {
                state = scan_step(state, scan_accounts_flow::Event::TransportTimedOut);
                state = scan_step(state, scan_accounts_flow::Event::Receive);
                ScanAccountsOutcome::failure(state, ScanAccountsError::TransportTimeout)
            }
            Err(RpcTransportError::ConnectionFailed) => {
                state = scan_step(state, scan_accounts_flow::Event::TransportFailed);
                state = scan_step(state, scan_accounts_flow::Event::Receive);
                ScanAccountsOutcome::failure(state, ScanAccountsError::TransportFailed)
            }
            Ok(response) => {
                state = scan_step(state, scan_accounts_flow::Event::Send);
                if let Some(error) = classify_scan_http_status(response.status) {
                    state = scan_step(state, scan_accounts_flow::Event::HttpRefused);
                    return ScanAccountsOutcome::failure(state, error);
                }
                state = scan_step(state, scan_accounts_flow::Event::Receive);

                let parsed = match parse_rpc_response_detailed(&response.body, RPC_ID) {
                    Ok(parsed) => parsed,
                    Err(error) => return ScanAccountsOutcome::failure(state, error),
                };
                let decoded = match decode_scan_response(&parsed.result) {
                    Ok(decoded) => decoded,
                    Err(error) => return ScanAccountsOutcome::failure(state, error),
                };
                let context_slot = decoded.context_slot;
                let accounts = decoded.accounts;
                let next_cursor = parsed.next_cursor.clone();
                let requested_cursor = request.cursor.as_deref();

                let (class, stop_reason, error) = if parsed.interrupted {
                    (
                        ScanAccountsResultClass::Failed,
                        Some(StopReason::PaginationInterrupted),
                        Some(ScanAccountsError::PaginationInterrupted),
                    )
                } else if parsed.truncated {
                    (
                        ScanAccountsResultClass::StoppedByBudget,
                        Some(StopReason::LimitReached),
                        Some(ScanAccountsError::Truncated),
                    )
                } else if context_slot.is_none() {
                    (
                        ScanAccountsResultClass::Failed,
                        Some(StopReason::SourceFailed),
                        Some(ScanAccountsError::SlotMissing),
                    )
                } else if let Some(floor) = request.min_context_slot
                    && context_slot.is_some_and(|slot| slot < floor)
                {
                    (
                        ScanAccountsResultClass::Failed,
                        Some(StopReason::SourceFailed),
                        Some(ScanAccountsError::SlotBelowFloor),
                    )
                } else if cursor_is_duplicate(requested_cursor, next_cursor.as_deref()) {
                    (
                        ScanAccountsResultClass::StoppedDuplicateCursor,
                        Some(StopReason::DuplicateCursor),
                        Some(ScanAccountsError::DuplicateCursor),
                    )
                } else {
                    (ScanAccountsResultClass::Complete, None, None)
                };
                ScanAccountsOutcome::finish(
                    state,
                    class,
                    context_slot,
                    min_context_slot,
                    accounts,
                    next_cursor,
                    stop_reason,
                    error,
                )
            }
        }
    }
}

/// One CheckNetwork outcome: verified mainnet genesis hash or typed failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckNetworkOutcome {
    pub terminal: check_network_flow::State,
    pub result_class: CheckNetworkResultClass,
    pub genesis_hash: Option<AccountId>,
    pub stop_reason: Option<StopReason>,
    pub error: Option<CheckNetworkError>,
}

/// CheckNetwork task wrapper over an injected transport. One invocation
/// performs one `getGenesisHash` exchange, verifies mainnet and returns the
/// observed genesis hash or typed result classification.
pub struct CheckNetworkTask<'a> {
    transport: &'a dyn RpcTransport,
}

impl<'a> CheckNetworkTask<'a> {
    pub fn new(transport: &'a dyn RpcTransport) -> Self {
        Self { transport }
    }

    /// Run one CheckNetwork operation through its declared state machine.
    pub fn run(&self, request: &CheckNetworkRequest) -> CheckNetworkOutcome {
        let mut state = check_network_step(
            check_network_flow::State::Accepted,
            check_network_flow::Event::Accept,
        );
        let body = match encode_check_network_request(request) {
            Ok(body) => body,
            Err(error) => {
                state = check_network_step(state, check_network_flow::Event::Send);
                let unsupported = matches!(
                    error,
                    CheckNetworkError::WrongNetwork | CheckNetworkError::UnsupportedMethod
                );
                state = check_network_step(
                    state,
                    if unsupported {
                        check_network_flow::Event::UnsupportedQuery
                    } else {
                        check_network_flow::Event::HttpRefused
                    },
                );
                return check_network_failure(state, error);
            }
        };
        match self.transport.post(&RpcHttpRequest {
            url: request.url.clone(),
            body,
        }) {
            Err(RpcTransportError::Timeout) => {
                state = check_network_step(state, check_network_flow::Event::TransportTimedOut);
                state = check_network_step(state, check_network_flow::Event::Receive);
                check_network_failure(state, CheckNetworkError::TransportTimeout)
            }
            Err(RpcTransportError::ConnectionFailed) => {
                state = check_network_step(state, check_network_flow::Event::TransportFailed);
                state = check_network_step(state, check_network_flow::Event::Receive);
                check_network_failure(state, CheckNetworkError::TransportFailed)
            }
            Ok(response) => {
                state = check_network_step(state, check_network_flow::Event::Send);
                if let Some(error) = classify_scan_http_status(response.status) {
                    state = check_network_step(state, check_network_flow::Event::HttpRefused);
                    return check_network_failure(state, check_network_error_from_scan(error));
                }
                state = check_network_step(state, check_network_flow::Event::Receive);
                let parsed = match parse_rpc_response_detailed(&response.body, RPC_ID) {
                    Ok(parsed) => parsed,
                    Err(error) => {
                        return check_network_failure(state, check_network_error_from_scan(error));
                    }
                };
                let genesis_hash = match decode_genesis_hash(&parsed.result) {
                    Ok(genesis_hash) => genesis_hash,
                    Err(error) => return check_network_failure(state, error),
                };
                if genesis_hash.as_str() != MAINNET_GENESIS_HASH {
                    let outcome = CheckNetworkOutcome {
                        terminal: check_network_flow::State::Finalizing,
                        result_class: CheckNetworkResultClass::Unsupported,
                        genesis_hash: Some(genesis_hash),
                        stop_reason: Some(StopReason::Unsupported),
                        error: Some(CheckNetworkError::NetworkMismatch),
                    };
                    return check_network_finish(state, outcome);
                }
                let outcome = CheckNetworkOutcome {
                    terminal: check_network_flow::State::Finalizing,
                    result_class: CheckNetworkResultClass::Complete,
                    genesis_hash: Some(genesis_hash),
                    stop_reason: None,
                    error: None,
                };
                check_network_finish(state, outcome)
            }
        }
    }
}

/// One ReadTransaction outcome: decoded transaction content, explicit absent
/// transaction, or typed failure classification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadTransactionOutcome {
    pub terminal: read_transaction_flow::State,
    pub result_class: ReadTransactionResultClass,
    pub transaction: Option<ReadTransaction>,
    pub stop_reason: Option<StopReason>,
    pub error: Option<ReadTransactionError>,
}

/// ReadTransaction task wrapper over an injected transport. One invocation
/// performs one `getTransaction` exchange and decodes the transaction result;
/// it never constructs, signs, sends or retries a transaction.
pub struct ReadTransactionTask<'a> {
    transport: &'a dyn RpcTransport,
}

impl<'a> ReadTransactionTask<'a> {
    pub fn new(transport: &'a dyn RpcTransport) -> Self {
        Self { transport }
    }

    /// Run one ReadTransaction operation through its declared state machine.
    pub fn run(&self, request: &ReadTransactionRequest) -> ReadTransactionOutcome {
        let mut state = read_transaction_step(
            read_transaction_flow::State::Accepted,
            read_transaction_flow::Event::Accept,
        );
        let body = match encode_read_transaction_request(request) {
            Ok(body) => body,
            Err(error) => {
                state = read_transaction_step(state, read_transaction_flow::Event::Send);
                let unsupported = matches!(
                    error,
                    ReadTransactionError::WrongNetwork | ReadTransactionError::UnsupportedMethod
                );
                state = read_transaction_step(
                    state,
                    if unsupported {
                        read_transaction_flow::Event::UnsupportedQuery
                    } else {
                        read_transaction_flow::Event::HttpRefused
                    },
                );
                return read_transaction_failure(state, error);
            }
        };
        match self.transport.post(&RpcHttpRequest {
            url: request.url.clone(),
            body,
        }) {
            Err(RpcTransportError::Timeout) => {
                state =
                    read_transaction_step(state, read_transaction_flow::Event::TransportTimedOut);
                state = read_transaction_step(state, read_transaction_flow::Event::Receive);
                read_transaction_failure(state, ReadTransactionError::TransportTimeout)
            }
            Err(RpcTransportError::ConnectionFailed) => {
                state = read_transaction_step(state, read_transaction_flow::Event::TransportFailed);
                state = read_transaction_step(state, read_transaction_flow::Event::Receive);
                read_transaction_failure(state, ReadTransactionError::TransportFailed)
            }
            Ok(response) => {
                state = read_transaction_step(state, read_transaction_flow::Event::Send);
                if let Some(error) = classify_scan_http_status(response.status) {
                    state = read_transaction_step(state, read_transaction_flow::Event::HttpRefused);
                    return read_transaction_failure(
                        state,
                        read_transaction_error_from_scan(error),
                    );
                }
                state = read_transaction_step(state, read_transaction_flow::Event::Receive);
                let parsed = match parse_transaction_result(&response.body) {
                    Ok(parsed) => parsed,
                    Err(error) => {
                        return read_transaction_failure(
                            state,
                            read_transaction_error_from_scan(error),
                        );
                    }
                };
                let Some(result) = parsed else {
                    let outcome = ReadTransactionOutcome {
                        terminal: read_transaction_flow::State::Finalizing,
                        result_class: ReadTransactionResultClass::Complete,
                        transaction: None,
                        stop_reason: None,
                        error: None,
                    };
                    return read_transaction_finish(state, outcome);
                };
                let transaction = match decode_read_transaction(&result) {
                    Ok(transaction) => transaction,
                    Err(error) => return read_transaction_failure(state, error),
                };
                let outcome = ReadTransactionOutcome {
                    terminal: read_transaction_flow::State::Finalizing,
                    result_class: ReadTransactionResultClass::Complete,
                    transaction: Some(transaction),
                    stop_reason: None,
                    error: None,
                };
                read_transaction_finish(state, outcome)
            }
        }
    }
}

fn check_network_step(
    state: check_network_flow::State,
    event: check_network_flow::Event,
) -> check_network_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "check_network_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

fn read_transaction_step(
    state: read_transaction_flow::State,
    event: read_transaction_flow::Event,
) -> read_transaction_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "read_transaction_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

fn check_network_finish(
    state: check_network_flow::State,
    mut outcome: CheckNetworkOutcome,
) -> CheckNetworkOutcome {
    let class = outcome.result_class;
    let decoding_event = match class {
        CheckNetworkResultClass::Complete => check_network_flow::Event::Decode,
        CheckNetworkResultClass::StoppedByBudget => check_network_flow::Event::BudgetExhausted,
        CheckNetworkResultClass::UnavailableTimeout
        | CheckNetworkResultClass::Refused
        | CheckNetworkResultClass::Failed
        | CheckNetworkResultClass::Unsupported => check_network_flow::Event::DecodeFailed,
    };
    let reach_event = match class {
        CheckNetworkResultClass::Complete => check_network_flow::Event::ReachComplete,
        CheckNetworkResultClass::UnavailableTimeout => check_network_flow::Event::ReachTimeout,
        CheckNetworkResultClass::Refused => check_network_flow::Event::ReachRefused,
        CheckNetworkResultClass::StoppedByBudget => check_network_flow::Event::ReachBudget,
        CheckNetworkResultClass::Failed => check_network_flow::Event::ReachFailed,
        CheckNetworkResultClass::Unsupported => check_network_flow::Event::ReachUnsupported,
    };
    let finalizing = check_network_step(check_network_step(state, decoding_event), reach_event);
    debug_assert_eq!(finalizing, class.terminal_state());
    outcome.terminal = finalizing;
    outcome
}

fn check_network_failure(
    state: check_network_flow::State,
    error: CheckNetworkError,
) -> CheckNetworkOutcome {
    let class = check_network_class_for_error(error);
    let outcome = CheckNetworkOutcome {
        terminal: check_network_flow::State::Finalizing,
        result_class: class,
        genesis_hash: None,
        stop_reason: Some(check_network_stop_reason(class, error)),
        error: Some(error),
    };
    check_network_finish(state, outcome)
}

fn read_transaction_finish(
    state: read_transaction_flow::State,
    mut outcome: ReadTransactionOutcome,
) -> ReadTransactionOutcome {
    let class = outcome.result_class;
    let decoding_event = match class {
        ReadTransactionResultClass::Complete => read_transaction_flow::Event::Decode,
        ReadTransactionResultClass::StoppedByBudget => {
            read_transaction_flow::Event::BudgetExhausted
        }
        ReadTransactionResultClass::UnavailableTimeout
        | ReadTransactionResultClass::Refused
        | ReadTransactionResultClass::Failed
        | ReadTransactionResultClass::Unsupported => read_transaction_flow::Event::DecodeFailed,
    };
    let reach_event = match class {
        ReadTransactionResultClass::Complete => read_transaction_flow::Event::ReachComplete,
        ReadTransactionResultClass::UnavailableTimeout => {
            read_transaction_flow::Event::ReachTimeout
        }
        ReadTransactionResultClass::Refused => read_transaction_flow::Event::ReachRefused,
        ReadTransactionResultClass::StoppedByBudget => read_transaction_flow::Event::ReachBudget,
        ReadTransactionResultClass::Failed => read_transaction_flow::Event::ReachFailed,
        ReadTransactionResultClass::Unsupported => read_transaction_flow::Event::ReachUnsupported,
    };
    let finalizing =
        read_transaction_step(read_transaction_step(state, decoding_event), reach_event);
    debug_assert_eq!(finalizing, class.terminal_state());
    outcome.terminal = finalizing;
    outcome
}

fn read_transaction_failure(
    state: read_transaction_flow::State,
    error: ReadTransactionError,
) -> ReadTransactionOutcome {
    let class = read_transaction_class_for_error(error);
    let outcome = ReadTransactionOutcome {
        terminal: read_transaction_flow::State::Finalizing,
        result_class: class,
        transaction: None,
        stop_reason: Some(read_transaction_stop_reason(class, error)),
        error: Some(error),
    };
    read_transaction_finish(state, outcome)
}

fn encode_check_network_request(
    request: &CheckNetworkRequest,
) -> Result<String, CheckNetworkError> {
    validate_url_detailed(&request.url).map_err(check_network_error_from_scan)?;
    let body = json!({
        "jsonrpc": "2.0",
        "id": RPC_ID,
        "method": "getGenesisHash",
        "params": [],
    });
    serde_json::to_string(&body).map_err(|_| CheckNetworkError::MalformedResponse)
}

fn encode_read_transaction_request(
    request: &ReadTransactionRequest,
) -> Result<String, ReadTransactionError> {
    validate_url_detailed(&request.url).map_err(read_transaction_error_from_scan)?;
    let body = json!({
        "jsonrpc": "2.0",
        "id": RPC_ID,
        "method": "getTransaction",
        "params": [
            request.signature.to_base58(),
            {"encoding": "json", "maxSupportedTransactionVersion": 0}
        ],
    });
    serde_json::to_string(&body).map_err(|_| ReadTransactionError::MalformedResponse)
}

fn decode_genesis_hash(result: &Value) -> Result<AccountId, CheckNetworkError> {
    let text = result
        .as_str()
        .ok_or(CheckNetworkError::GenesisHashInvalid)?;
    let wallet = WalletAddress::parse(text).map_err(|_| CheckNetworkError::GenesisHashInvalid)?;
    Ok(AccountId::new(wallet.as_str()))
}

fn parse_transaction_result(body: &str) -> Result<Option<Value>, ScanAccountsError> {
    let value: Value =
        serde_json::from_str(body).map_err(|_| ScanAccountsError::MalformedResponse)?;
    let object = value
        .as_object()
        .ok_or(ScanAccountsError::MalformedResponse)?;
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
        || object.get("id").and_then(Value::as_u64) != Some(RPC_ID)
    {
        return Err(ScanAccountsError::MalformedResponse);
    }
    let error = object.get("error").filter(|value| !value.is_null());
    if let Some(error) = error {
        let error_object = error
            .as_object()
            .ok_or(ScanAccountsError::MalformedResponse)?;
        let code = error_object
            .get("code")
            .and_then(Value::as_i64)
            .ok_or(ScanAccountsError::MalformedResponse)?;
        let message = error_object
            .get("message")
            .and_then(Value::as_str)
            .ok_or(ScanAccountsError::MalformedResponse)?;
        return Err(classify_jsonrpc_error_detailed(code, message));
    }
    match object.get("result") {
        None | Some(Value::Null) => Ok(None),
        Some(result) => Ok(Some(result.clone())),
    }
}

fn decode_read_transaction(value: &Value) -> Result<ReadTransaction, ReadTransactionError> {
    let slot = value.get("slot").and_then(Value::as_u64).map(Slot);
    let meta = value
        .get("meta")
        .ok_or(ReadTransactionError::MetadataUnavailable)?;
    if meta.get("err").is_some_and(|error| !error.is_null()) {
        return Ok(ReadTransaction {
            slot,
            failed: true,
            account_keys: Vec::new(),
            instructions: Vec::new(),
        });
    }
    let message = value
        .get("transaction")
        .and_then(|transaction| transaction.get("message"))
        .ok_or(ReadTransactionError::MessageUnavailable)?;
    let account_keys = message
        .get("accountKeys")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    item.as_str().map(str::to_string).or_else(|| {
                        item.get("pubkey")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let mut instructions = Vec::new();
    for instruction in message
        .get("instructions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(program_id_index) = instruction.get("programIdIndex").and_then(Value::as_u64)
        else {
            continue;
        };
        let Some(accounts) = instruction.get("accounts").and_then(Value::as_array) else {
            continue;
        };
        instructions.push(ReadTransactionInstruction {
            program_id_index,
            accounts: accounts.iter().map(Value::as_u64).collect(),
        });
    }
    Ok(ReadTransaction {
        slot,
        failed: false,
        account_keys,
        instructions,
    })
}

fn check_network_error_from_scan(error: ScanAccountsError) -> CheckNetworkError {
    match error {
        ScanAccountsError::InvalidEndpoint => CheckNetworkError::InvalidEndpoint,
        ScanAccountsError::WrongNetwork => CheckNetworkError::WrongNetwork,
        ScanAccountsError::InvalidRequest => CheckNetworkError::InvalidRequest,
        ScanAccountsError::Redirected => CheckNetworkError::Redirected,
        ScanAccountsError::TransportTimeout => CheckNetworkError::TransportTimeout,
        ScanAccountsError::TransportFailed => CheckNetworkError::TransportFailed,
        ScanAccountsError::HttpRejected => CheckNetworkError::HttpRejected,
        ScanAccountsError::JsonRpcRejected => CheckNetworkError::JsonRpcRejected,
        ScanAccountsError::UnsupportedMethod => CheckNetworkError::UnsupportedMethod,
        ScanAccountsError::RateLimited => CheckNetworkError::RateLimited,
        ScanAccountsError::ServerFailed => CheckNetworkError::ServerFailed,
        ScanAccountsError::PaginationInterrupted => CheckNetworkError::PaginationInterrupted,
        ScanAccountsError::Truncated => CheckNetworkError::Truncated,
        ScanAccountsError::DuplicateCursor
        | ScanAccountsError::SlotMissing
        | ScanAccountsError::SlotBelowFloor
        | ScanAccountsError::MalformedResponse => CheckNetworkError::MalformedResponse,
    }
}

fn read_transaction_error_from_scan(error: ScanAccountsError) -> ReadTransactionError {
    match error {
        ScanAccountsError::InvalidEndpoint => ReadTransactionError::InvalidEndpoint,
        ScanAccountsError::WrongNetwork => ReadTransactionError::WrongNetwork,
        ScanAccountsError::InvalidRequest => ReadTransactionError::InvalidRequest,
        ScanAccountsError::Redirected => ReadTransactionError::Redirected,
        ScanAccountsError::TransportTimeout => ReadTransactionError::TransportTimeout,
        ScanAccountsError::TransportFailed => ReadTransactionError::TransportFailed,
        ScanAccountsError::HttpRejected => ReadTransactionError::HttpRejected,
        ScanAccountsError::JsonRpcRejected => ReadTransactionError::JsonRpcRejected,
        ScanAccountsError::UnsupportedMethod => ReadTransactionError::UnsupportedMethod,
        ScanAccountsError::RateLimited => ReadTransactionError::RateLimited,
        ScanAccountsError::ServerFailed => ReadTransactionError::ServerFailed,
        ScanAccountsError::PaginationInterrupted => ReadTransactionError::PaginationInterrupted,
        ScanAccountsError::Truncated => ReadTransactionError::Truncated,
        ScanAccountsError::DuplicateCursor
        | ScanAccountsError::SlotMissing
        | ScanAccountsError::SlotBelowFloor
        | ScanAccountsError::MalformedResponse => ReadTransactionError::MalformedResponse,
    }
}

fn check_network_class_for_error(error: CheckNetworkError) -> CheckNetworkResultClass {
    match error {
        CheckNetworkError::InvalidEndpoint
        | CheckNetworkError::InvalidRequest
        | CheckNetworkError::Redirected
        | CheckNetworkError::HttpRejected
        | CheckNetworkError::JsonRpcRejected => CheckNetworkResultClass::Refused,
        CheckNetworkError::WrongNetwork
        | CheckNetworkError::UnsupportedMethod
        | CheckNetworkError::NetworkMismatch => CheckNetworkResultClass::Unsupported,
        CheckNetworkError::TransportTimeout => CheckNetworkResultClass::UnavailableTimeout,
        CheckNetworkError::RateLimited | CheckNetworkError::Truncated => {
            CheckNetworkResultClass::StoppedByBudget
        }
        CheckNetworkError::TransportFailed
        | CheckNetworkError::ServerFailed
        | CheckNetworkError::PaginationInterrupted
        | CheckNetworkError::GenesisHashInvalid
        | CheckNetworkError::MalformedResponse => CheckNetworkResultClass::Failed,
    }
}

fn read_transaction_class_for_error(error: ReadTransactionError) -> ReadTransactionResultClass {
    match error {
        ReadTransactionError::InvalidEndpoint
        | ReadTransactionError::InvalidRequest
        | ReadTransactionError::Redirected
        | ReadTransactionError::HttpRejected
        | ReadTransactionError::JsonRpcRejected => ReadTransactionResultClass::Refused,
        ReadTransactionError::WrongNetwork | ReadTransactionError::UnsupportedMethod => {
            ReadTransactionResultClass::Unsupported
        }
        ReadTransactionError::TransportTimeout => ReadTransactionResultClass::UnavailableTimeout,
        ReadTransactionError::RateLimited | ReadTransactionError::Truncated => {
            ReadTransactionResultClass::StoppedByBudget
        }
        ReadTransactionError::TransportFailed
        | ReadTransactionError::ServerFailed
        | ReadTransactionError::PaginationInterrupted
        | ReadTransactionError::MetadataUnavailable
        | ReadTransactionError::MessageUnavailable
        | ReadTransactionError::MalformedResponse => ReadTransactionResultClass::Failed,
    }
}

fn check_network_stop_reason(
    class: CheckNetworkResultClass,
    error: CheckNetworkError,
) -> StopReason {
    match error {
        CheckNetworkError::TransportTimeout => StopReason::Timeout,
        CheckNetworkError::RateLimited | CheckNetworkError::Truncated => StopReason::LimitReached,
        CheckNetworkError::PaginationInterrupted => StopReason::PaginationInterrupted,
        CheckNetworkError::InvalidEndpoint
        | CheckNetworkError::Redirected
        | CheckNetworkError::HttpRejected
        | CheckNetworkError::JsonRpcRejected => StopReason::Rejected,
        CheckNetworkError::WrongNetwork
        | CheckNetworkError::UnsupportedMethod
        | CheckNetworkError::NetworkMismatch => StopReason::Unsupported,
        _ => match class {
            CheckNetworkResultClass::UnavailableTimeout => StopReason::Timeout,
            CheckNetworkResultClass::StoppedByBudget => StopReason::LimitReached,
            CheckNetworkResultClass::Refused => StopReason::Rejected,
            CheckNetworkResultClass::Unsupported => StopReason::Unsupported,
            CheckNetworkResultClass::Complete | CheckNetworkResultClass::Failed => {
                StopReason::SourceFailed
            }
        },
    }
}

fn read_transaction_stop_reason(
    class: ReadTransactionResultClass,
    error: ReadTransactionError,
) -> StopReason {
    match error {
        ReadTransactionError::TransportTimeout => StopReason::Timeout,
        ReadTransactionError::RateLimited | ReadTransactionError::Truncated => {
            StopReason::LimitReached
        }
        ReadTransactionError::PaginationInterrupted => StopReason::PaginationInterrupted,
        ReadTransactionError::InvalidEndpoint
        | ReadTransactionError::Redirected
        | ReadTransactionError::HttpRejected
        | ReadTransactionError::JsonRpcRejected => StopReason::Rejected,
        ReadTransactionError::WrongNetwork | ReadTransactionError::UnsupportedMethod => {
            StopReason::Unsupported
        }
        _ => match class {
            ReadTransactionResultClass::UnavailableTimeout => StopReason::Timeout,
            ReadTransactionResultClass::StoppedByBudget => StopReason::LimitReached,
            ReadTransactionResultClass::Refused => StopReason::Rejected,
            ReadTransactionResultClass::Unsupported => StopReason::Unsupported,
            ReadTransactionResultClass::Complete | ReadTransactionResultClass::Failed => {
                StopReason::SourceFailed
            }
        },
    }
}

struct ReadBatchFailure {
    class: ReadBatchResultClass,
    error: ReadBatchError,
    context_slot: Option<Slot>,
}

impl ReadBatchFailure {
    fn new(class: ReadBatchResultClass, error: ReadBatchError, context_slot: Option<Slot>) -> Self {
        Self {
            class,
            error,
            context_slot,
        }
    }

    fn into_outcome(self, min_context_slot: Slot) -> ReadBatchOutcome {
        read_batch_failure_outcome(self.class, self.error, self.context_slot, min_context_slot)
    }
}

fn read_batch_step(
    state: read_batch_flow::State,
    event: read_batch_flow::Event,
) -> read_batch_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "read_batch_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

fn read_batch_reach_event(class: ReadBatchResultClass) -> read_batch_flow::Event {
    match class {
        ReadBatchResultClass::Complete => read_batch_flow::Event::ReachComplete,
        ReadBatchResultClass::Unsupported => read_batch_flow::Event::ReachUnsupported,
        ReadBatchResultClass::Refused => read_batch_flow::Event::ReachRefused,
        ReadBatchResultClass::StoppedByBudget => read_batch_flow::Event::ReachBudget,
        ReadBatchResultClass::StoppedDuplicateCursor => {
            read_batch_flow::Event::ReachDuplicateCursor
        }
        ReadBatchResultClass::UnavailableTimeout => read_batch_flow::Event::ReachUnavailable,
        ReadBatchResultClass::Failed => read_batch_flow::Event::ReachFailed,
    }
}

fn read_batch_terminal_for(class: ReadBatchResultClass) -> read_batch_flow::State {
    match class {
        ReadBatchResultClass::Complete => read_batch_flow::State::Complete,
        ReadBatchResultClass::Unsupported => read_batch_flow::State::Unsupported,
        ReadBatchResultClass::Refused => read_batch_flow::State::Refused,
        ReadBatchResultClass::StoppedByBudget => read_batch_flow::State::StoppedByBudget,
        ReadBatchResultClass::StoppedDuplicateCursor => {
            read_batch_flow::State::StoppedDuplicateCursor
        }
        ReadBatchResultClass::UnavailableTimeout => read_batch_flow::State::Unavailable,
        ReadBatchResultClass::Failed => read_batch_flow::State::Failed,
    }
}

fn read_batch_decoding_event(class: ReadBatchResultClass) -> read_batch_flow::Event {
    match class {
        ReadBatchResultClass::Unsupported => read_batch_flow::Event::UnsupportedQuery,
        ReadBatchResultClass::Refused | ReadBatchResultClass::StoppedByBudget => {
            read_batch_flow::Event::HttpRefused
        }
        _ => read_batch_flow::Event::Receive,
    }
}

fn read_batch_failure_outcome(
    class: ReadBatchResultClass,
    error: ReadBatchError,
    context_slot: Option<Slot>,
    min_context_slot: Slot,
) -> ReadBatchOutcome {
    ReadBatchOutcome {
        terminal: read_batch_flow::State::Finalizing,
        result_class: class,
        context_slot,
        min_context_slot,
        batch: None,
        stop_reason: Some(read_batch_stop_reason(class, error)),
        error: Some(error),
    }
}

fn read_batch_failure_from(
    class: ReadBatchResultClass,
    error: ReadBatchError,
    context_slot: Option<Slot>,
    floor: Slot,
) -> ReadBatchOutcome {
    read_batch_failure_outcome(class, error, context_slot, floor)
}

fn read_batch_finish(
    finalizing: read_batch_flow::State,
    mut outcome: ReadBatchOutcome,
) -> ReadBatchOutcome {
    let class = outcome.result_class;
    let terminal = read_batch_step(finalizing, read_batch_reach_event(class));
    debug_assert_eq!(terminal, read_batch_terminal_for(class));
    outcome.terminal = terminal;
    outcome
}

fn encode_read_batch_request(
    request: &ReadBatchRequest,
    floor: Slot,
) -> Result<String, ReadBatchError> {
    validate_url_detailed(&request.url).map_err(read_batch_error_from_scan)?;
    let addresses: Vec<&str> = request
        .input
        .demand()
        .addresses()
        .iter()
        .map(AccountId::as_str)
        .collect();
    let body = json!({
        "jsonrpc": "2.0",
        "id": RPC_ID,
        "method": "getMultipleAccounts",
        "params": [
            addresses,
            {
                "encoding": "base64",
                "commitment": "confirmed",
                "minContextSlot": floor.get(),
            }
        ],
    });
    serde_json::to_string(&body).map_err(|_| ReadBatchError::MalformedResponse)
}

fn decode_read_batch_reply(
    input: &PositionBatchInput,
    floor: Slot,
    result: &Value,
) -> Result<(ObservedBatch, Slot), ReadBatchFailure> {
    let result_object = result.as_object().ok_or_else(|| {
        ReadBatchFailure::new(
            ReadBatchResultClass::Failed,
            ReadBatchError::MalformedResponse,
            None,
        )
    })?;
    let slot = extract_context_slot_detailed(result)
        .map_err(|_| {
            ReadBatchFailure::new(
                ReadBatchResultClass::Failed,
                ReadBatchError::MalformedResponse,
                None,
            )
        })?
        .ok_or_else(|| {
            ReadBatchFailure::new(
                ReadBatchResultClass::Failed,
                ReadBatchError::SlotMissing,
                None,
            )
        })?;
    if slot < floor {
        return Err(ReadBatchFailure::new(
            ReadBatchResultClass::Failed,
            ReadBatchError::SlotBelowFloor,
            Some(slot),
        ));
    }
    let values = result_object
        .get("value")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ReadBatchFailure::new(
                ReadBatchResultClass::Failed,
                ReadBatchError::MalformedResponse,
                Some(slot),
            )
        })?;
    if values.len() != input.demand().addresses().len() {
        return Err(ReadBatchFailure::new(
            ReadBatchResultClass::Failed,
            ReadBatchError::AccountMismatch,
            Some(slot),
        ));
    }
    let mut observed = Vec::with_capacity(values.len());
    for (address, value) in input.demand().addresses().iter().zip(values) {
        if value.is_null() {
            let observation = ObservedAccountEntry::absent(address.clone()).map_err(|_| {
                ReadBatchFailure::new(
                    ReadBatchResultClass::Failed,
                    ReadBatchError::MalformedResponse,
                    Some(slot),
                )
            })?;
            observed.push(observation);
            continue;
        }
        let snapshot = decode_read_batch_account(value, address.clone(), slot)?;
        let observation =
            ObservedAccountEntry::new(address.clone(), ObservedAccount::Present(snapshot))
                .map_err(|_| {
                    ReadBatchFailure::new(
                        ReadBatchResultClass::Failed,
                        ReadBatchError::MalformedResponse,
                        Some(slot),
                    )
                })?;
        observed.push(observation);
    }
    let draft = ObservedBatch::new(
        input.demand().clone(),
        input.scan().scan_slot(),
        input.exploration_high_slot(),
        slot,
        floor,
        observed,
    )
    .map_err(|_| {
        ReadBatchFailure::new(
            ReadBatchResultClass::Failed,
            ReadBatchError::MalformedResponse,
            Some(slot),
        )
    })?;
    Ok((draft, slot))
}

fn decode_read_batch_account(
    value: &Value,
    address: AccountId,
    slot: Slot,
) -> Result<PositionAccountSnapshot, ReadBatchFailure> {
    let malformed = || {
        ReadBatchFailure::new(
            ReadBatchResultClass::Failed,
            ReadBatchError::MalformedResponse,
            Some(slot),
        )
    };
    let object = value.as_object().ok_or_else(malformed)?;
    let owner_raw = object
        .get("owner")
        .and_then(Value::as_str)
        .ok_or_else(malformed)?;
    let owner = parse_address(owner_raw).map_err(|_| malformed())?;
    let lamports = object
        .get("lamports")
        .and_then(Value::as_u64)
        .ok_or_else(malformed)?;
    let executable = object
        .get("executable")
        .and_then(Value::as_bool)
        .ok_or_else(malformed)?;
    let data = match object.get("data") {
        Some(value) => decode_data_field_detailed(value).map_err(|error| {
            let error = read_batch_error_from_scan(error);
            ReadBatchFailure::new(read_batch_class_for_error(error), error, Some(slot))
        })?,
        None => return Err(malformed()),
    };
    if data.len() > MAX_ACCOUNT_DATA_BYTES {
        return Err(ReadBatchFailure::new(
            ReadBatchResultClass::StoppedByBudget,
            ReadBatchError::DataLimitExceeded,
            Some(slot),
        ));
    }
    PositionAccountSnapshot::with_executable(address, owner, lamports, executable, data)
        .map_err(|_| malformed())
}

fn read_batch_error_from_scan(error: ScanAccountsError) -> ReadBatchError {
    match error {
        ScanAccountsError::InvalidEndpoint => ReadBatchError::InvalidEndpoint,
        ScanAccountsError::WrongNetwork => ReadBatchError::WrongNetwork,
        ScanAccountsError::InvalidRequest => ReadBatchError::InvalidRequest,
        ScanAccountsError::Redirected => ReadBatchError::Redirected,
        ScanAccountsError::TransportTimeout => ReadBatchError::TransportTimeout,
        ScanAccountsError::TransportFailed => ReadBatchError::TransportFailed,
        ScanAccountsError::HttpRejected => ReadBatchError::HttpRejected,
        ScanAccountsError::JsonRpcRejected => ReadBatchError::JsonRpcRejected,
        ScanAccountsError::UnsupportedMethod => ReadBatchError::UnsupportedMethod,
        ScanAccountsError::RateLimited => ReadBatchError::RateLimited,
        ScanAccountsError::ServerFailed => ReadBatchError::ServerFailed,
        ScanAccountsError::PaginationInterrupted => ReadBatchError::PaginationInterrupted,
        ScanAccountsError::Truncated => ReadBatchError::Truncated,
        ScanAccountsError::DuplicateCursor => ReadBatchError::MalformedResponse,
        ScanAccountsError::SlotMissing => ReadBatchError::SlotMissing,
        ScanAccountsError::SlotBelowFloor => ReadBatchError::SlotBelowFloor,
        ScanAccountsError::MalformedResponse => ReadBatchError::MalformedResponse,
    }
}

fn read_batch_class_for_error(error: ReadBatchError) -> ReadBatchResultClass {
    match error {
        ReadBatchError::InvalidEndpoint
        | ReadBatchError::InvalidRequest
        | ReadBatchError::Redirected
        | ReadBatchError::HttpRejected
        | ReadBatchError::JsonRpcRejected => ReadBatchResultClass::Refused,
        ReadBatchError::WrongNetwork | ReadBatchError::UnsupportedMethod => {
            ReadBatchResultClass::Unsupported
        }
        ReadBatchError::TransportTimeout => ReadBatchResultClass::UnavailableTimeout,
        ReadBatchError::RateLimited | ReadBatchError::Truncated => {
            ReadBatchResultClass::StoppedByBudget
        }
        ReadBatchError::BatchLimitExceeded => ReadBatchResultClass::Unsupported,
        ReadBatchError::TransportFailed
        | ReadBatchError::ServerFailed
        | ReadBatchError::PaginationInterrupted
        | ReadBatchError::SlotMissing
        | ReadBatchError::SlotBelowFloor
        | ReadBatchError::AccountMismatch
        | ReadBatchError::MalformedResponse => ReadBatchResultClass::Failed,
        ReadBatchError::DataLimitExceeded => ReadBatchResultClass::StoppedByBudget,
    }
}

fn read_batch_stop_reason(class: ReadBatchResultClass, error: ReadBatchError) -> StopReason {
    match error {
        ReadBatchError::TransportTimeout => StopReason::Timeout,
        ReadBatchError::RateLimited
        | ReadBatchError::Truncated
        | ReadBatchError::DataLimitExceeded => StopReason::LimitReached,
        ReadBatchError::PaginationInterrupted => StopReason::PaginationInterrupted,
        ReadBatchError::InvalidEndpoint
        | ReadBatchError::Redirected
        | ReadBatchError::HttpRejected
        | ReadBatchError::JsonRpcRejected => StopReason::Rejected,
        ReadBatchError::WrongNetwork
        | ReadBatchError::UnsupportedMethod
        | ReadBatchError::BatchLimitExceeded => StopReason::Unsupported,
        _ => match class {
            ReadBatchResultClass::UnavailableTimeout => StopReason::Timeout,
            ReadBatchResultClass::StoppedByBudget => StopReason::LimitReached,
            ReadBatchResultClass::StoppedDuplicateCursor => StopReason::DuplicateCursor,
            ReadBatchResultClass::Refused => StopReason::Rejected,
            ReadBatchResultClass::Unsupported => StopReason::Unsupported,
            ReadBatchResultClass::Complete | ReadBatchResultClass::Failed => {
                StopReason::SourceFailed
            }
        },
    }
}

fn position_error_for_batch(class: ReadBatchResultClass, error: ReadBatchError) -> PositionError {
    match error {
        ReadBatchError::InvalidEndpoint => PositionError::InvalidRpcUrl,
        ReadBatchError::WrongNetwork | ReadBatchError::UnsupportedMethod => {
            PositionError::UnsupportedConfiguration
        }
        _ => {
            if class == ReadBatchResultClass::Unsupported {
                PositionError::UnsupportedConfiguration
            } else {
                PositionError::SnapshotIncomplete
            }
        }
    }
}

fn scan_step(
    state: scan_accounts_flow::State,
    event: scan_accounts_flow::Event,
) -> scan_accounts_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "scan_accounts_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

fn transition(
    state: read_account_flow::State,
    event: read_account_flow::Event,
) -> read_account_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "read_account_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

fn finish_read_account(
    state: read_account_flow::State,
    mut outcome: ReadAccountOutcome,
) -> ReadAccountOutcome {
    let class = outcome.result_class;
    let decoding_event = match class {
        ReadAccountResultClass::Complete => read_account_flow::Event::Decode,
        ReadAccountResultClass::StoppedByBudget => read_account_flow::Event::BudgetExhausted,
        ReadAccountResultClass::StoppedDuplicateCursor => {
            read_account_flow::Event::DuplicateCursorStop
        }
        ReadAccountResultClass::UnavailableTimeout
        | ReadAccountResultClass::Refused
        | ReadAccountResultClass::Failed
        | ReadAccountResultClass::Unsupported => read_account_flow::Event::DecodeFailed,
    };
    let reach_event = match class {
        ReadAccountResultClass::Complete => read_account_flow::Event::ReachComplete,
        ReadAccountResultClass::UnavailableTimeout => read_account_flow::Event::ReachTimeout,
        ReadAccountResultClass::Refused => read_account_flow::Event::ReachRefused,
        ReadAccountResultClass::StoppedByBudget => read_account_flow::Event::ReachBudget,
        ReadAccountResultClass::StoppedDuplicateCursor => {
            read_account_flow::Event::ReachDuplicateCursor
        }
        ReadAccountResultClass::Failed => read_account_flow::Event::ReachFailed,
        ReadAccountResultClass::Unsupported => read_account_flow::Event::ReachUnsupported,
    };
    let finalizing = transition(transition(state, decoding_event), reach_event);
    debug_assert_eq!(finalizing, class.terminal_state());
    outcome.terminal = finalizing;
    outcome
}

fn failure_outcome(
    class: ReadAccountResultClass,
    stop: StopReason,
    error: ReadAccountError,
) -> ReadAccountOutcome {
    ReadAccountOutcome {
        terminal: read_account_flow::State::Finalizing,
        result_class: class,
        context_slot: None,
        account: None,
        stop_reason: Some(stop),
        error: Some(error),
    }
}

fn read_error_from_scan(error: ScanAccountsError) -> ReadAccountError {
    match error {
        ScanAccountsError::InvalidEndpoint => ReadAccountError::InvalidEndpoint,
        ScanAccountsError::WrongNetwork => ReadAccountError::WrongNetwork,
        ScanAccountsError::InvalidRequest => ReadAccountError::InvalidRequest,
        ScanAccountsError::Redirected => ReadAccountError::Redirected,
        ScanAccountsError::TransportTimeout => ReadAccountError::TransportTimeout,
        ScanAccountsError::TransportFailed => ReadAccountError::TransportFailed,
        ScanAccountsError::HttpRejected => ReadAccountError::HttpRejected,
        ScanAccountsError::JsonRpcRejected => ReadAccountError::JsonRpcRejected,
        ScanAccountsError::UnsupportedMethod => ReadAccountError::UnsupportedMethod,
        ScanAccountsError::RateLimited => ReadAccountError::JsonRpcRateLimited,
        ScanAccountsError::ServerFailed => ReadAccountError::ServerFailed,
        ScanAccountsError::PaginationInterrupted => ReadAccountError::PaginationInterrupted,
        ScanAccountsError::Truncated => ReadAccountError::Truncated,
        ScanAccountsError::SlotMissing => ReadAccountError::SlotMissing,
        ScanAccountsError::MalformedResponse
        | ScanAccountsError::DuplicateCursor
        | ScanAccountsError::SlotBelowFloor => ReadAccountError::MalformedResponse,
    }
}

fn http_error_for_stop(stop: StopReason) -> ReadAccountError {
    match stop {
        StopReason::Timeout => ReadAccountError::TransportTimeout,
        StopReason::LimitReached => ReadAccountError::RateLimited,
        StopReason::Rejected => ReadAccountError::HttpRejected,
        StopReason::Unsupported => ReadAccountError::UnsupportedMethod,
        StopReason::DuplicateCursor => ReadAccountError::MalformedResponse,
        StopReason::SourceFailed | StopReason::PaginationInterrupted => {
            ReadAccountError::ServerFailed
        }
    }
}

fn class_for_stop(stop: StopReason) -> ReadAccountResultClass {
    match stop {
        StopReason::LimitReached => ReadAccountResultClass::StoppedByBudget,
        StopReason::DuplicateCursor => ReadAccountResultClass::StoppedDuplicateCursor,
        StopReason::Timeout => ReadAccountResultClass::UnavailableTimeout,
        StopReason::Rejected => ReadAccountResultClass::Refused,
        StopReason::Unsupported => ReadAccountResultClass::Unsupported,
        StopReason::SourceFailed | StopReason::PaginationInterrupted => {
            ReadAccountResultClass::Failed
        }
    }
}

fn rpc_class_for_error(error: ScanAccountsError) -> ReadAccountResultClass {
    match error {
        ScanAccountsError::InvalidEndpoint
        | ScanAccountsError::InvalidRequest
        | ScanAccountsError::Redirected
        | ScanAccountsError::HttpRejected
        | ScanAccountsError::JsonRpcRejected => ReadAccountResultClass::Refused,
        ScanAccountsError::WrongNetwork | ScanAccountsError::UnsupportedMethod => {
            ReadAccountResultClass::Unsupported
        }
        ScanAccountsError::TransportTimeout => ReadAccountResultClass::UnavailableTimeout,
        ScanAccountsError::RateLimited | ScanAccountsError::Truncated => {
            ReadAccountResultClass::StoppedByBudget
        }
        ScanAccountsError::DuplicateCursor => ReadAccountResultClass::StoppedDuplicateCursor,
        ScanAccountsError::TransportFailed
        | ScanAccountsError::ServerFailed
        | ScanAccountsError::PaginationInterrupted
        | ScanAccountsError::SlotMissing
        | ScanAccountsError::SlotBelowFloor
        | ScanAccountsError::MalformedResponse => ReadAccountResultClass::Failed,
    }
}

fn generic_stop_for_error(error: ScanAccountsError) -> StopReason {
    match error {
        ScanAccountsError::InvalidEndpoint
        | ScanAccountsError::InvalidRequest
        | ScanAccountsError::Redirected
        | ScanAccountsError::HttpRejected
        | ScanAccountsError::JsonRpcRejected => StopReason::Rejected,
        ScanAccountsError::WrongNetwork | ScanAccountsError::UnsupportedMethod => {
            StopReason::Unsupported
        }
        ScanAccountsError::TransportTimeout => StopReason::Timeout,
        ScanAccountsError::RateLimited | ScanAccountsError::Truncated => StopReason::LimitReached,
        ScanAccountsError::DuplicateCursor => StopReason::DuplicateCursor,
        ScanAccountsError::PaginationInterrupted => StopReason::PaginationInterrupted,
        ScanAccountsError::TransportFailed
        | ScanAccountsError::ServerFailed
        | ScanAccountsError::SlotMissing
        | ScanAccountsError::SlotBelowFloor
        | ScanAccountsError::MalformedResponse => StopReason::SourceFailed,
    }
}

fn scan_class_for_error(error: ScanAccountsError) -> ScanAccountsResultClass {
    match error {
        ScanAccountsError::InvalidEndpoint
        | ScanAccountsError::InvalidRequest
        | ScanAccountsError::Redirected
        | ScanAccountsError::HttpRejected
        | ScanAccountsError::JsonRpcRejected => ScanAccountsResultClass::Refused,
        ScanAccountsError::WrongNetwork | ScanAccountsError::UnsupportedMethod => {
            ScanAccountsResultClass::Unsupported
        }
        ScanAccountsError::TransportTimeout => ScanAccountsResultClass::UnavailableTimeout,
        ScanAccountsError::RateLimited | ScanAccountsError::Truncated => {
            ScanAccountsResultClass::StoppedByBudget
        }
        ScanAccountsError::DuplicateCursor => ScanAccountsResultClass::StoppedDuplicateCursor,
        ScanAccountsError::TransportFailed
        | ScanAccountsError::ServerFailed
        | ScanAccountsError::PaginationInterrupted
        | ScanAccountsError::SlotMissing
        | ScanAccountsError::SlotBelowFloor
        | ScanAccountsError::MalformedResponse => ScanAccountsResultClass::Failed,
    }
}

fn validate_url_detailed(url: &str) -> Result<(), ScanAccountsError> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(ScanAccountsError::InvalidEndpoint);
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err(ScanAccountsError::WrongNetwork);
    }
    // Only mainnet is supported. A devnet or testnet endpoint is reported as
    // unsupported and never silently mapped to a mainnet endpoint.
    if lower.contains("devnet") || lower.contains("testnet") {
        return Err(ScanAccountsError::WrongNetwork);
    }
    Ok(())
}

fn validate_scan_request(request: &ScanAccountsRequest) -> Result<(), ScanAccountsError> {
    validate_url_detailed(&request.url)?;
    WalletAddress::parse(request.program_id.as_str())
        .map_err(|_| ScanAccountsError::InvalidRequest)?;
    Ok(())
}

/// Encode one JSON-RPC 2.0 ReadAccount request.
fn encode_read_account_request(request: &ReadAccountRequest) -> Result<String, ScanAccountsError> {
    validate_url_detailed(&request.url)?;
    WalletAddress::parse(request.address.as_str())
        .map_err(|_| ScanAccountsError::InvalidRequest)?;
    let mut config = Map::new();
    config.insert("encoding".to_string(), json!("base64"));
    if request.confirmed {
        config.insert("commitment".to_string(), json!("confirmed"));
    }
    let body = json!({
        "jsonrpc": "2.0",
        "id": RPC_ID,
        "method": "getAccountInfo",
        "params": [request.address.as_str(), Value::Object(config)],
    });
    serde_json::to_string(&body).map_err(|_| ScanAccountsError::MalformedResponse)
}

/// Encode one getProgramAccounts page request with base64 filters and account
/// data. Optional confirmed commitment and minContextSlot are emitted exactly
/// when requested; cursor is placed in the provider extension field.
fn encode_scan_request(request: &ScanAccountsRequest) -> Result<String, ScanAccountsError> {
    validate_scan_request(request)?;
    let encoded_filters: Vec<Value> = request
        .filters
        .iter()
        .map(|AccountFilter { offset, value }| {
            json!({
                "memcmp": {
                    "offset": offset,
                    "bytes": encode_base64(value),
                    "encoding": "base64",
                }
            })
        })
        .collect();
    let mut config = Map::new();
    config.insert("encoding".to_string(), json!("base64"));
    config.insert("withContext".to_string(), json!(true));
    if request.confirmed {
        config.insert("commitment".to_string(), json!("confirmed"));
    }
    config.insert("filters".to_string(), Value::Array(encoded_filters));
    if let Some(slice) = request.data_slice {
        config.insert(
            "dataSlice".to_string(),
            json!({ "offset": slice.offset, "length": slice.length }),
        );
    }
    if let Some(floor) = request.min_context_slot {
        config.insert("minContextSlot".to_string(), json!(floor.get()));
    }
    if let Some(cursor) = &request.cursor {
        config.insert("cursor".to_string(), json!(cursor));
    }
    let body = json!({
        "jsonrpc": "2.0",
        "id": RPC_ID,
        "method": "getProgramAccounts",
        "params": [request.program_id.as_str(), Value::Object(config)],
    });
    serde_json::to_string(&body).map_err(|_| ScanAccountsError::MalformedResponse)
}

fn classify_http_status(status: u16) -> Option<StopReason> {
    if (200..300).contains(&status) {
        return None;
    }
    Some(match status {
        408 | 504 => StopReason::Timeout,
        429 => StopReason::LimitReached,
        400..=499 => StopReason::Rejected,
        500..=599 => StopReason::SourceFailed,
        _ => StopReason::SourceFailed,
    })
}

fn classify_scan_http_status(status: u16) -> Option<ScanAccountsError> {
    if (200..300).contains(&status) {
        return None;
    }
    Some(match status {
        300..=399 => ScanAccountsError::Redirected,
        429 => ScanAccountsError::RateLimited,
        408 | 504 => ScanAccountsError::TransportTimeout,
        400..=499 => ScanAccountsError::HttpRejected,
        500..=599 => ScanAccountsError::ServerFailed,
        _ => ScanAccountsError::ServerFailed,
    })
}

fn classify_jsonrpc_error_detailed(code: i64, message: &str) -> ScanAccountsError {
    let lower = message.to_ascii_lowercase();
    if code == -32601 {
        return ScanAccountsError::UnsupportedMethod;
    }
    if code == -32600 || code == -32602 {
        return ScanAccountsError::JsonRpcRejected;
    }
    if code == -32005 || code == -32007 {
        return ScanAccountsError::RateLimited;
    }
    if lower.contains("pagination interrupted") || lower.contains("interrupted") {
        return ScanAccountsError::PaginationInterrupted;
    }
    if lower.contains("timeout") || lower.contains("timed out") || lower.contains("time out") {
        return ScanAccountsError::TransportTimeout;
    }
    if lower.contains("truncated")
        || lower.contains("max results")
        || lower.contains("maximum results")
        || lower.contains("result limit")
    {
        return ScanAccountsError::Truncated;
    }
    if lower.contains("rate limit")
        || lower.contains("too many request")
        || lower.contains("limit exceeded")
        || lower.contains("request limit")
    {
        return ScanAccountsError::RateLimited;
    }
    if lower.contains("filter")
        && (lower.contains("not supported")
            || lower.contains("unsupported")
            || lower.contains("invalid")
            || lower.contains("rejected"))
    {
        return ScanAccountsError::JsonRpcRejected;
    }
    if lower.contains("method not found")
        || lower.contains("unsupported method")
        || lower.contains("method is not supported")
        || lower.contains("unsupported")
    {
        return ScanAccountsError::UnsupportedMethod;
    }
    if lower.contains("invalid param")
        || lower.contains("invalid request")
        || lower.contains("unsupported encoding")
        || lower.contains("rejected")
        || lower.contains("forbidden")
        || lower.contains("denied")
    {
        return ScanAccountsError::JsonRpcRejected;
    }
    ScanAccountsError::ServerFailed
}

#[cfg(test)]
fn classify_jsonrpc_error(code: i64, message: &str) -> StopReason {
    generic_stop_for_error(classify_jsonrpc_error_detailed(code, message))
}

struct ParsedResponse {
    result: Value,
    next_cursor: Option<String>,
    truncated: bool,
    interrupted: bool,
}

fn parse_rpc_response_detailed(
    body: &str,
    expected_id: u64,
) -> Result<ParsedResponse, ScanAccountsError> {
    let value: Value =
        serde_json::from_str(body).map_err(|_| ScanAccountsError::MalformedResponse)?;
    let object = value
        .as_object()
        .ok_or(ScanAccountsError::MalformedResponse)?;
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(ScanAccountsError::MalformedResponse);
    }
    if object.get("id").and_then(Value::as_u64) != Some(expected_id) {
        return Err(ScanAccountsError::MalformedResponse);
    }
    let error = object.get("error").filter(|value| !value.is_null());
    let result = object.get("result");
    if let Some(error) = error {
        if result.is_some_and(|result| !result.is_null()) {
            return Err(ScanAccountsError::MalformedResponse);
        }
        let error_object = error
            .as_object()
            .ok_or(ScanAccountsError::MalformedResponse)?;
        let code = error_object
            .get("code")
            .and_then(Value::as_i64)
            .ok_or(ScanAccountsError::MalformedResponse)?;
        let message = error_object
            .get("message")
            .and_then(Value::as_str)
            .ok_or(ScanAccountsError::MalformedResponse)?;
        if let Some(data) = error_object.get("data")
            && data
                .get("truncated")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        {
            return Err(ScanAccountsError::Truncated);
        }
        return Err(classify_jsonrpc_error_detailed(code, message));
    }
    let result = result.ok_or(ScanAccountsError::MalformedResponse)?;
    let mut maps = vec![object];
    if let Some(result_object) = result.as_object() {
        maps.push(result_object);
    }
    let truncated = read_flag(&maps, TRUNCATED_KEYS)?;
    let interrupted = read_flag(&maps, INTERRUPTED_KEYS)?;
    let next_cursor = read_cursor(&maps)?;
    Ok(ParsedResponse {
        result: result.clone(),
        next_cursor,
        truncated,
        interrupted,
    })
}

#[cfg(test)]
fn parse_rpc_response(body: &str, expected_id: u64) -> Result<ParsedResponse, StopReason> {
    parse_rpc_response_detailed(body, expected_id).map_err(generic_stop_for_error)
}

fn read_flag(maps: &[&Map<String, Value>], keys: &[&str]) -> Result<bool, ScanAccountsError> {
    let mut flag = false;
    for map in maps {
        for key in keys {
            if let Some(value) = map.get(*key) {
                if value.is_null() {
                    continue;
                }
                let value = value
                    .as_bool()
                    .ok_or(ScanAccountsError::MalformedResponse)?;
                flag |= value;
            }
        }
        if let Some(status) = map.get("status").and_then(Value::as_str) {
            let lower = status.to_ascii_lowercase();
            if lower == "truncated" || lower == "limit_reached" || lower == "limitreached" {
                flag = true;
            }
        }
    }
    Ok(flag)
}

fn read_cursor(maps: &[&Map<String, Value>]) -> Result<Option<String>, ScanAccountsError> {
    let mut cursor: Option<String> = None;
    for map in maps {
        for key in CURSOR_KEYS {
            if let Some(value) = map.get(*key) {
                if value.is_null() {
                    continue;
                }
                let parsed = value.as_str().ok_or(ScanAccountsError::MalformedResponse)?;
                if let Some(existing) = &cursor {
                    if existing != parsed {
                        return Err(ScanAccountsError::MalformedResponse);
                    }
                } else {
                    cursor = Some(parsed.to_string());
                }
            }
        }
    }
    Ok(cursor)
}

fn extract_context_slot_detailed(result: &Value) -> Result<Option<Slot>, ScanAccountsError> {
    let object = result
        .as_object()
        .ok_or(ScanAccountsError::MalformedResponse)?;
    let Some(context) = object.get("context") else {
        return Ok(None);
    };
    if context.is_null() {
        return Ok(None);
    }
    let context_object = context
        .as_object()
        .ok_or(ScanAccountsError::MalformedResponse)?;
    match context_object.get("slot") {
        None | Some(Value::Null) => Ok(None),
        Some(slot) => slot
            .as_u64()
            .map(|slot| Some(Slot(slot)))
            .ok_or(ScanAccountsError::MalformedResponse),
    }
}

fn parse_address(raw: &str) -> Result<AccountId, ScanAccountsError> {
    let wallet = WalletAddress::parse(raw).map_err(|_| ScanAccountsError::MalformedResponse)?;
    Ok(AccountId::new(wallet.as_str()))
}

fn decode_data_field_detailed(value: &Value) -> Result<Vec<u8>, ScanAccountsError> {
    let array = value
        .as_array()
        .ok_or(ScanAccountsError::MalformedResponse)?;
    if array.len() != 2 {
        return Err(ScanAccountsError::MalformedResponse);
    }
    let encoded = array[0]
        .as_str()
        .ok_or(ScanAccountsError::MalformedResponse)?;
    let encoding = array[1]
        .as_str()
        .ok_or(ScanAccountsError::MalformedResponse)?;
    if encoding != "base64" {
        return Err(ScanAccountsError::MalformedResponse);
    }
    decode_base64(encoded).map_err(|_| ScanAccountsError::MalformedResponse)
}

struct DecodedScanResponse {
    context_slot: Option<Slot>,
    accounts: Vec<ScanAccount>,
}

fn decode_scan_response(result: &Value) -> Result<DecodedScanResponse, ScanAccountsError> {
    let result_object = result
        .as_object()
        .ok_or(ScanAccountsError::MalformedResponse)?;
    let context_slot = extract_context_slot_detailed(result)?;
    let entries = result_object
        .get("value")
        .and_then(Value::as_array)
        .ok_or(ScanAccountsError::MalformedResponse)?;
    let mut accounts = Vec::with_capacity(entries.len());
    for entry in entries {
        let object = entry
            .as_object()
            .ok_or(ScanAccountsError::MalformedResponse)?;
        let pubkey = object
            .get("pubkey")
            .and_then(Value::as_str)
            .ok_or(ScanAccountsError::MalformedResponse)?;
        let address = parse_address(pubkey)?;
        let account = object
            .get("account")
            .and_then(Value::as_object)
            .ok_or(ScanAccountsError::MalformedResponse)?;
        let owner_raw = account
            .get("owner")
            .and_then(Value::as_str)
            .ok_or(ScanAccountsError::MalformedResponse)?;
        let owner = parse_address(owner_raw)?;
        let lamports = account
            .get("lamports")
            .and_then(Value::as_u64)
            .ok_or(ScanAccountsError::MalformedResponse)?;
        let executable = account
            .get("executable")
            .and_then(Value::as_bool)
            .ok_or(ScanAccountsError::MalformedResponse)?;
        let data = account
            .get("data")
            .map(decode_data_field_detailed)
            .transpose()?
            .ok_or(ScanAccountsError::MalformedResponse)?;
        accounts.push(ScanAccount {
            address,
            owner,
            lamports,
            executable,
            data,
            slot: context_slot,
        });
    }
    Ok(DecodedScanResponse {
        context_slot,
        accounts,
    })
}

#[cfg(test)]
fn decode_program_accounts(result: &Value) -> Result<DecodedResponse, StopReason> {
    let decoded = decode_scan_response(result).map_err(generic_stop_for_error)?;
    Ok(DecodedResponse {
        context_slot: decoded.context_slot,
        accounts: decoded
            .accounts
            .into_iter()
            .map(|account| ChainAccount {
                address: account.address,
                owner: account.owner,
                data: account.data,
                slot: account.slot,
            })
            .collect(),
    })
}

struct DecodedResponse {
    context_slot: Option<Slot>,
    accounts: Vec<ChainAccount>,
}

fn decode_account_object(
    account: &Value,
    address: AccountId,
    slot: Option<Slot>,
) -> Result<ChainAccount, ScanAccountsError> {
    let object = account
        .as_object()
        .ok_or(ScanAccountsError::MalformedResponse)?;
    let owner = object
        .get("owner")
        .and_then(Value::as_str)
        .ok_or(ScanAccountsError::MalformedResponse)?;
    let owner = parse_address(owner)?;
    let data = object
        .get("data")
        .map(decode_data_field_detailed)
        .transpose()?
        .ok_or(ScanAccountsError::MalformedResponse)?;
    Ok(ChainAccount {
        address,
        owner,
        data,
        slot,
    })
}

fn decode_account_info_detailed(
    result: &Value,
    requested_address: &AccountId,
) -> Result<DecodedResponse, ScanAccountsError> {
    if result.is_null() {
        return Ok(DecodedResponse {
            context_slot: None,
            accounts: Vec::new(),
        });
    }
    let object = result
        .as_object()
        .ok_or(ScanAccountsError::MalformedResponse)?;
    let has_context = object.contains_key("context");
    let has_value = object.contains_key("value");
    let (context_slot, value) = if has_context {
        let context_slot = extract_context_slot_detailed(result)?;
        let value = object
            .get("value")
            .ok_or(ScanAccountsError::MalformedResponse)?;
        (context_slot, value)
    } else if has_value {
        (
            None,
            object
                .get("value")
                .ok_or(ScanAccountsError::MalformedResponse)?,
        )
    } else if object.contains_key("data") || object.contains_key("owner") {
        (None, result)
    } else {
        return Err(ScanAccountsError::MalformedResponse);
    };
    if value.is_null() {
        return Ok(DecodedResponse {
            context_slot,
            accounts: Vec::new(),
        });
    }
    let account = decode_account_object(value, requested_address.clone(), context_slot)?;
    Ok(DecodedResponse {
        context_slot,
        accounts: vec![account],
    })
}

#[cfg(test)]
fn decode_account_info(
    result: &Value,
    requested_address: &AccountId,
) -> Result<DecodedResponse, StopReason> {
    decode_account_info_detailed(result, requested_address).map_err(generic_stop_for_error)
}

fn cursor_is_duplicate(requested: Option<&str>, next: Option<&str>) -> bool {
    match next {
        None => false,
        Some("") => true,
        Some(next) => match requested {
            Some(requested) => requested == next,
            None => false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DataSlice;

    const PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
    const ACCOUNT_A: &str = "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT";
    const ACCOUNT_B: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
    const MAINNET_URL: &str = "https://api.mainnet-beta.solana.com";

    fn read_request(address: AccountId) -> ReadAccountRequest {
        ReadAccountRequest {
            url: MAINNET_URL.to_string(),
            address,
            confirmed: false,
        }
    }

    fn scan_request(cursor: Option<&str>) -> ScanAccountsRequest {
        ScanAccountsRequest {
            url: MAINNET_URL.to_string(),
            program_id: AccountId::new(PROGRAM_ID),
            filters: vec![AccountFilter {
                offset: 64,
                value: vec![1, 2, 3],
            }],
            data_slice: Some(DataSlice {
                offset: 8,
                length: 32,
            }),
            cursor: cursor.map(str::to_string),
            min_context_slot: None,
            confirmed: false,
        }
    }

    #[test]
    fn base64_table_covers_valid_and_invalid_inputs() {
        let valid: &[(&str, &[u8])] = &[
            ("", b""),
            ("AQID", &[1, 2, 3]),
            ("AQ==", &[1]),
            ("AQI=", &[1, 2]),
            ("AQI", &[1, 2]),
            ("AQ", &[1]),
            ("Zm9vYmFy", b"foobar"),
            ("+/8=", &[251, 255]),
        ];
        for (encoded, expected) in valid {
            assert_eq!(
                decode_base64(encoded).as_deref(),
                Ok(*expected),
                "{encoded}"
            );
        }
        let invalid = [
            "A", "AQ=", "A===", "AAAA=", "AA=A", "====", "!!!!", "AQ=A", "AB==", "AAB=", "AQID\n",
            "AQID ", "AQ-_", "AQI==",
        ];
        for encoded in invalid {
            assert!(decode_base64(encoded).is_err(), "{encoded}");
        }
        for bytes in [
            Vec::new(),
            vec![0],
            vec![1, 2],
            vec![1, 2, 3],
            vec![0, 255, 128, 7, 9],
        ] {
            let encoded = encode_base64(&bytes);
            assert_eq!(decode_base64(&encoded), Ok(bytes));
        }
    }

    #[test]
    fn http_status_table_maps_every_class() {
        let cases: &[(u16, Option<StopReason>)] = &[
            (200, None),
            (201, None),
            (204, None),
            (299, None),
            (408, Some(StopReason::Timeout)),
            (504, Some(StopReason::Timeout)),
            (429, Some(StopReason::LimitReached)),
            (400, Some(StopReason::Rejected)),
            (401, Some(StopReason::Rejected)),
            (403, Some(StopReason::Rejected)),
            (404, Some(StopReason::Rejected)),
            (405, Some(StopReason::Rejected)),
            (413, Some(StopReason::Rejected)),
            (422, Some(StopReason::Rejected)),
            (499, Some(StopReason::Rejected)),
            (500, Some(StopReason::SourceFailed)),
            (502, Some(StopReason::SourceFailed)),
            (503, Some(StopReason::SourceFailed)),
            (505, Some(StopReason::SourceFailed)),
            (599, Some(StopReason::SourceFailed)),
            (300, Some(StopReason::SourceFailed)),
            (101, Some(StopReason::SourceFailed)),
        ];
        for (status, expected) in cases {
            assert_eq!(classify_http_status(*status), *expected, "status {status}");
        }
    }

    #[test]
    fn jsonrpc_error_table_maps_codes_and_messages() {
        let cases: &[(i64, &str, StopReason)] = &[
            (-32601, "Method not found", StopReason::Unsupported),
            (-32600, "Invalid Request", StopReason::Rejected),
            (-32602, "Invalid params", StopReason::Rejected),
            (-32603, "Internal error", StopReason::SourceFailed),
            (-32005, "Node is unhealthy", StopReason::LimitReached),
            (-32007, "Rate limit", StopReason::LimitReached),
            (-32000, "Server error", StopReason::SourceFailed),
            (-32001, "Node is behind", StopReason::SourceFailed),
            (-1, "Too many requests", StopReason::LimitReached),
            (-1, "rate limit exceeded", StopReason::LimitReached),
            (-1, "result truncated by provider", StopReason::LimitReached),
            (-1, "maximum results exceeded", StopReason::LimitReached),
            (
                -1,
                "pagination interrupted",
                StopReason::PaginationInterrupted,
            ),
            (-1, "request timed out", StopReason::Timeout),
            (-1, "timeout", StopReason::Timeout),
            (-1, "filter not supported", StopReason::Rejected),
            (-1, "unsupported filter", StopReason::Rejected),
            (-1, "invalid param: memcmp", StopReason::Rejected),
            (-1, "access forbidden", StopReason::Rejected),
            (-1, "method not found", StopReason::Unsupported),
            (-1, "unsupported method", StopReason::Unsupported),
            (-1, "something else", StopReason::SourceFailed),
        ];
        for (code, message, expected) in cases {
            assert_eq!(
                classify_jsonrpc_error(*code, message),
                *expected,
                "code {code} message {message}"
            );
        }
    }

    #[test]
    fn cursor_table_classifies_continue_and_duplicate() {
        let cases: &[(Option<&str>, Option<&str>, bool)] = &[
            (None, None, false),
            (None, Some("page-2"), false),
            (None, Some(""), true),
            (Some("page-1"), None, false),
            (Some("page-1"), Some("page-2"), false),
            (Some("page-1"), Some("page-1"), true),
            (Some("page-1"), Some(""), true),
            (Some(""), Some(""), true),
        ];
        for (requested, next, expected) in cases {
            assert_eq!(
                cursor_is_duplicate(*requested, *next),
                *expected,
                "{requested:?} {next:?}"
            );
        }
    }

    #[test]
    fn request_encoding_includes_jsonrpc_fields_filters_slice_and_cursor() {
        let body = encode_scan_request(&scan_request(None)).unwrap();
        let value: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["jsonrpc"], "2.0");
        assert_eq!(value["id"], 1);
        assert_eq!(value["method"], "getProgramAccounts");
        assert_eq!(value["params"][0], PROGRAM_ID);
        let config = &value["params"][1];
        assert_eq!(config["encoding"], "base64");
        assert_eq!(config["withContext"], true);
        assert_eq!(config["filters"][0]["memcmp"]["offset"], 64);
        assert_eq!(config["filters"][0]["memcmp"]["bytes"], "AQID");
        assert_eq!(config["filters"][0]["memcmp"]["encoding"], "base64");
        assert_eq!(config["dataSlice"]["offset"], 8);
        assert_eq!(config["dataSlice"]["length"], 32);
        assert!(config.get("cursor").is_none());

        let body = encode_scan_request(&scan_request(Some("page-2"))).unwrap();
        let value: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["params"][1]["cursor"], "page-2");

        let mut empty = scan_request(None);
        empty.filters = Vec::new();
        empty.data_slice = None;
        let body = encode_scan_request(&empty).unwrap();
        let value: Value = serde_json::from_str(&body).unwrap();
        assert!(value["params"][1].get("dataSlice").is_none());
        assert_eq!(value["params"][1]["filters"], json!([]));
    }

    #[test]
    fn request_encoding_uses_account_info_with_base64() {
        let body = encode_read_account_request(&read_request(AccountId::new(ACCOUNT_A))).unwrap();
        let value: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["jsonrpc"], "2.0");
        assert_eq!(value["id"], 1);
        assert_eq!(value["method"], "getAccountInfo");
        assert_eq!(value["params"][0], ACCOUNT_A);
        assert_eq!(value["params"][1]["encoding"], "base64");
        assert_eq!(value["params"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn request_validation_rejects_bad_urls_networks_and_addresses() {
        let mut bad_url = scan_request(None);
        bad_url.url = "   ".to_string();
        assert_eq!(
            encode_scan_request(&bad_url),
            Err(ScanAccountsError::InvalidEndpoint)
        );

        for url in [
            "https://api.devnet.solana.com",
            "https://api.testnet.solana.com",
            "https://rpc.example.invalid/?cluster=devnet",
            "ftp://api.mainnet-beta.solana.com",
        ] {
            let mut request = scan_request(None);
            request.url = url.to_string();
            assert_eq!(
                encode_scan_request(&request),
                Err(ScanAccountsError::WrongNetwork),
                "{url}"
            );
        }

        let mut bad_program = scan_request(None);
        bad_program.program_id = AccountId::new("not-base58-0OIl");
        assert_eq!(
            encode_scan_request(&bad_program),
            Err(ScanAccountsError::InvalidRequest)
        );

        let bad_address = read_request(AccountId::new("0OIl"));
        assert_eq!(
            encode_read_account_request(&bad_address),
            Err(ScanAccountsError::InvalidRequest)
        );
    }

    #[test]
    fn response_parsing_classifies_envelope_faults() {
        let bad_bodies = [
            "not json",
            "[]",
            "{}",
            r#"{"jsonrpc":"1.0","id":1,"result":null}"#,
            r#"{"jsonrpc":"2.0","id":2,"result":null}"#,
            r#"{"jsonrpc":"2.0","id":"1","result":null}"#,
            r#"{"jsonrpc":"2.0","id":1}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":[],"error":{"code":-32602,"message":"Invalid params"}}"#,
            r#"{"jsonrpc":"2.0","id":1,"error":{"message":"Invalid params"}}"#,
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602}}"#,
        ];
        for body in bad_bodies {
            assert_eq!(
                parse_rpc_response(body, 1).err(),
                Some(StopReason::SourceFailed),
                "{body}"
            );
        }
        assert_eq!(
            parse_rpc_response(
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"Invalid params"}}"#,
                1
            )
            .err(),
            Some(StopReason::Rejected)
        );
        assert_eq!(
            parse_rpc_response(
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32005,"message":"limit"}}"#,
                1
            )
            .err(),
            Some(StopReason::LimitReached)
        );
        assert_eq!(
            parse_rpc_response(
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-1,"message":"bad","data":{"truncated":true}}}"#,
                1
            )
            .err(),
            Some(StopReason::LimitReached)
        );
        assert_eq!(
            parse_rpc_response(
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"Method not found"}}"#,
                1
            )
            .err(),
            Some(StopReason::Unsupported)
        );
    }

    #[test]
    fn program_accounts_decode_handles_wrapper_context_data_and_slot() {
        let body = r#"{
          "jsonrpc": "2.0",
          "id": 1,
          "result": {
            "context": {"slot": 4242},
            "value": [
              {
                "pubkey": "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
                "account": {
                  "data": ["AQID", "base64"],
                  "owner": "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD",
                  "lamports": 1,
                  "executable": false
                }
              }
            ],
            "nextCursor": "page-2"
          }
        }"#;
        let parsed = parse_rpc_response(body, 1).unwrap();
        assert_eq!(parsed.next_cursor.as_deref(), Some("page-2"));
        assert!(!parsed.truncated);
        assert!(!parsed.interrupted);
        let decoded = decode_program_accounts(&parsed.result).unwrap();
        assert_eq!(decoded.context_slot, Some(Slot(4242)));
        assert_eq!(
            decoded.accounts,
            vec![ChainAccount {
                address: AccountId::new(ACCOUNT_A),
                owner: AccountId::new(PROGRAM_ID),
                data: vec![1, 2, 3],
                slot: Some(Slot(4242)),
            }]
        );
    }

    #[test]
    fn account_info_decode_handles_found_missing_and_direct_objects() {
        let found = parse_rpc_response(
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":9},"value":{"owner":"KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD","data":["AQI=","base64"]}}}"#,
            1,
        )
        .unwrap();
        let decoded = decode_account_info(&found.result, &AccountId::new(ACCOUNT_A)).unwrap();
        assert_eq!(decoded.context_slot, Some(Slot(9)));
        assert_eq!(decoded.accounts.len(), 1);
        assert_eq!(decoded.accounts[0].address, AccountId::new(ACCOUNT_A));
        assert_eq!(decoded.accounts[0].data, vec![1, 2]);

        let missing = parse_rpc_response(
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":9},"value":null}}"#,
            1,
        )
        .unwrap();
        let decoded = decode_account_info(&missing.result, &AccountId::new(ACCOUNT_A)).unwrap();
        assert_eq!(decoded.context_slot, Some(Slot(9)));
        assert!(decoded.accounts.is_empty());

        let no_context = parse_rpc_response(
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{},"value":{"owner":"KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD","data":["","base64"]}}}"#,
            1,
        )
        .unwrap();
        let decoded = decode_account_info(&no_context.result, &AccountId::new(ACCOUNT_A)).unwrap();
        assert_eq!(decoded.context_slot, None);
        assert_eq!(decoded.accounts[0].slot, None);
    }

    #[test]
    fn response_flags_and_cursor_fields_are_extracted_from_both_scopes() {
        for body in [
            r#"{"jsonrpc":"2.0","id":1,"truncated":true,"result":{"context":{"slot":1},"value":[]}}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[],"truncated":true}}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[],"status":"truncated"}}"#,
        ] {
            let parsed = parse_rpc_response(body, 1).unwrap();
            assert!(parsed.truncated, "{body}");
        }
        for body in [
            r#"{"jsonrpc":"2.0","id":1,"interrupted":true,"result":{"context":{"slot":1},"value":[]}}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[],"pagination_interrupted":true}}"#,
        ] {
            let parsed = parse_rpc_response(body, 1).unwrap();
            assert!(parsed.interrupted, "{body}");
        }
        for body in [
            r#"{"jsonrpc":"2.0","id":1,"next_cursor":"a","result":{"context":{"slot":1},"value":[]}}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[],"nextCursor":"a"}}"#,
        ] {
            let parsed = parse_rpc_response(body, 1).unwrap();
            assert_eq!(parsed.next_cursor.as_deref(), Some("a"), "{body}");
        }
        let conflicting = r#"{"jsonrpc":"2.0","id":1,"nextCursor":"a","result":{"context":{"slot":1},"value":[],"nextCursor":"b"}}"#;
        assert_eq!(
            parse_rpc_response(conflicting, 1).err(),
            Some(StopReason::SourceFailed)
        );
    }

    #[test]
    fn decode_rejects_bad_base64_wrong_owner_and_malformed_accounts() {
        let bad_base64 = parse_rpc_response(
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[{"pubkey":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","account":{"owner":"KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD","lamports":1,"executable":false,"data":["!!!!","base64"]}}]}}"#,
            1,
        )
        .unwrap();
        assert_eq!(
            decode_program_accounts(&bad_base64.result).err(),
            Some(StopReason::SourceFailed)
        );

        let bad_owner = parse_rpc_response(
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[{"pubkey":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","account":{"owner":"0OIl","lamports":1,"executable":false,"data":["","base64"]}}]}}"#,
            1,
        )
        .unwrap();
        assert_eq!(
            decode_program_accounts(&bad_owner.result).err(),
            Some(StopReason::SourceFailed)
        );

        let bad_pubkey = parse_rpc_response(
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[{"pubkey":"0OIl","account":{"owner":"KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD","lamports":1,"executable":false,"data":["","base64"]}}]}}"#,
            1,
        )
        .unwrap();
        assert_eq!(
            decode_program_accounts(&bad_pubkey.result).err(),
            Some(StopReason::SourceFailed)
        );

        let wrong_encoding = parse_rpc_response(
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[{"pubkey":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","account":{"owner":"KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD","lamports":1,"executable":false,"data":["AQID","base58"]}}]}}"#,
            1,
        )
        .unwrap();
        assert_eq!(
            decode_program_accounts(&wrong_encoding.result).err(),
            Some(StopReason::SourceFailed)
        );

        let bad_slot = parse_rpc_response(
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":-1},"value":[]}}"#,
            1,
        )
        .unwrap();
        assert_eq!(
            decode_program_accounts(&bad_slot.result).err(),
            Some(StopReason::SourceFailed)
        );
    }

    #[test]
    fn stop_reason_table_maps_every_class() {
        let cases: &[(StopReason, ReadAccountResultClass)] = &[
            (
                StopReason::LimitReached,
                ReadAccountResultClass::StoppedByBudget,
            ),
            (
                StopReason::DuplicateCursor,
                ReadAccountResultClass::StoppedDuplicateCursor,
            ),
            (
                StopReason::Timeout,
                ReadAccountResultClass::UnavailableTimeout,
            ),
            (StopReason::Rejected, ReadAccountResultClass::Refused),
            (StopReason::Unsupported, ReadAccountResultClass::Unsupported),
            (StopReason::SourceFailed, ReadAccountResultClass::Failed),
            (
                StopReason::PaginationInterrupted,
                ReadAccountResultClass::Failed,
            ),
        ];
        for (stop, class) in cases {
            assert_eq!(class_for_stop(*stop), *class);
            let outcome = failure_outcome(*class, *stop, http_error_for_stop(*stop));
            assert_eq!(outcome.result_class, *class);
            assert_eq!(outcome.stop_reason, Some(*stop));
            assert!(outcome.account.is_none());
            assert_eq!(outcome.context_slot, None);
        }
        let _ = ACCOUNT_B;
    }
}
