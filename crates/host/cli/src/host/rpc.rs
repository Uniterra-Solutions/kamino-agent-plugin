//! Host-owned real RPC transport, retry/backoff scheduling and KLend source
//! adapter.
//!
//! The blocking HTTP client (ureq with TLS) is adapted to the RPC plugin's
//! [`RpcTransport`] boundary so third-party client types never leak. Timeout,
//! bounded retry and backoff live only here in the Host runner layer, outside
//! every declared task machine. Each retry dispatches a fresh [`RpcTask`].
//! ScanAccounts responses are mapped back to the KLend account-source
//! declarations by value, preserving context slot, cursor, result class and
//! stop reason; the Host forwards each scan page event explicitly.

use std::error::Error as StdError;
use std::io;
use std::time::Duration;

use serde_json::{Value, json};
use uniclaviger_data::contracts::StopReason;
use uniclaviger_data::position::{
    ObservedBatch, PositionBatchInput, PositionError, PositionTaskResult,
};
use uniclaviger_data::shapes::{AccountId, ChainAccount, Network, Slot, WalletAddress};
use uniclaviger_klend::{
    AccountResponse, AccountScanQuery, KlendAccountSource, KlendBatchSource, ScanPage,
};
use uniclaviger_rpc::{
    PositionBatchTask, PositionReadEndpoint, PositionReadError, PositionReadOutcome,
    PositionReadRequest, PositionReadResultClass, PositionReadTask, RpcCallOutcome, RpcCallRequest,
    RpcHttpRequest, RpcHttpResponse, RpcQuery, RpcResultClass, RpcTask, RpcTransport,
    RpcTransportError, ScanAccount, ScanAccountsOutcome, ScanAccountsRequest,
    ScanAccountsResultClass, ScanAccountsTask,
};
use uniclaviger_tx_submit::{
    Commitment, RpcHttpRequest as SolRpcHttpRequest, RpcHttpResponse as SolRpcHttpResponse,
    RpcTransportError as SolRpcTransportError, SolanaRpcTransport, TxSubmitConfig,
};

use super::endpoint;
use super::http::{self, HostEndpoint};
use super::{HostRetryPolicy, HostSleeper};

/// Bounded default socket/request timeout used when the CLI does not override it.
pub(super) const DEFAULT_RPC_TIMEOUT: Duration = Duration::from_secs(10);

/// Real blocking HTTPS/HTTP POST adapter for the RPC exchange plugin.
struct UreqRpcTransport {
    agent: ureq::Agent,
}

impl UreqRpcTransport {
    fn new(timeout: Duration) -> Self {
        let timeout = bounded_timeout(timeout);
        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(timeout)
            .timeout_read(timeout)
            .timeout_write(timeout)
            .timeout(timeout)
            .build();
        Self { agent }
    }
}

impl RpcTransport for UreqRpcTransport {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        if !http::is_valid_outbound_url(&request.url) {
            return Err(RpcTransportError::ConnectionFailed);
        }
        match self
            .agent
            .post(&request.url)
            .set("Content-Type", "application/json")
            .send_string(&request.body)
        {
            Ok(response) => {
                let status = response.status();
                response
                    .into_string()
                    .map(|body| RpcHttpResponse { status, body })
                    .map_err(|error| classify_io_error(&error))
            }
            Err(ureq::Error::Status(status, response)) => response
                .into_string()
                .map(|body| RpcHttpResponse { status, body })
                .map_err(|error| classify_io_error(&error)),
            Err(ureq::Error::Transport(transport)) => Err(classify_transport_error(&transport)),
        }
    }
}

fn bounded_timeout(timeout: Duration) -> Duration {
    if timeout.is_zero() {
        Duration::from_millis(1)
    } else {
        timeout
    }
}

fn classify_io_error(error: &io::Error) -> RpcTransportError {
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => RpcTransportError::Timeout,
        _ => RpcTransportError::ConnectionFailed,
    }
}

fn classify_transport_error(transport: &ureq::Transport) -> RpcTransportError {
    let mut source = transport.source();
    while let Some(error) = source {
        if let Some(io_error) = error.downcast_ref::<io::Error>()
            && matches!(
                io_error.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            )
        {
            return RpcTransportError::Timeout;
        }
        source = error.source();
    }
    let message = transport.to_string().to_ascii_lowercase();
    if message.contains("timed out") || message.contains("timeout") {
        RpcTransportError::Timeout
    } else {
        RpcTransportError::ConnectionFailed
    }
}

pub(super) fn ureq_transport(timeout: Duration) -> Box<dyn RpcTransport> {
    Box::new(UreqRpcTransport::new(timeout))
}

/// Solana JSON-RPC transport for the tx-submit plugin using the same bounded
/// blocking HTTPS adapter. The Host only schedules calls; the plugin owns
/// wire encoding and classification.
struct UreqSolanaRpcTransport {
    agent: ureq::Agent,
}

impl UreqSolanaRpcTransport {
    fn new(timeout: Duration) -> Self {
        let timeout = bounded_timeout(timeout);
        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(timeout)
            .timeout_read(timeout)
            .timeout_write(timeout)
            .timeout(timeout)
            .build();
        Self { agent }
    }
}

impl SolanaRpcTransport for UreqSolanaRpcTransport {
    fn post(
        &self,
        request: &SolRpcHttpRequest,
    ) -> Result<SolRpcHttpResponse, SolRpcTransportError> {
        if !http::is_valid_outbound_url(&request.url) {
            return Err(SolRpcTransportError::ConnectionFailed);
        }
        match self
            .agent
            .post(&request.url)
            .set("Content-Type", "application/json")
            .send_string(&request.body)
        {
            Ok(response) => {
                let status = response.status();
                response
                    .into_string()
                    .map(|body| SolRpcHttpResponse { status, body })
                    .map_err(|error| classify_sol_io_error(&error))
            }
            Err(ureq::Error::Status(status, response)) => response
                .into_string()
                .map(|body| SolRpcHttpResponse { status, body })
                .map_err(|error| classify_sol_io_error(&error)),
            Err(ureq::Error::Transport(transport)) => Err(classify_sol_transport_error(&transport)),
        }
    }
}

fn classify_sol_io_error(error: &io::Error) -> SolRpcTransportError {
    match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => SolRpcTransportError::Timeout,
        io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted => {
            SolRpcTransportError::ConnectionReset
        }
        _ => SolRpcTransportError::ConnectionFailed,
    }
}

fn classify_sol_transport_error(transport: &ureq::Transport) -> SolRpcTransportError {
    let mut source = transport.source();
    while let Some(error) = source {
        if let Some(io_error) = error.downcast_ref::<io::Error>() {
            match io_error.kind() {
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => {
                    return SolRpcTransportError::Timeout;
                }
                io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted => {
                    return SolRpcTransportError::ConnectionReset;
                }
                _ => {}
            }
        }
        source = error.source();
    }
    let message = transport.to_string().to_ascii_lowercase();
    if message.contains("timed out") || message.contains("timeout") {
        SolRpcTransportError::Timeout
    } else if message.contains("reset") {
        SolRpcTransportError::ConnectionReset
    } else {
        SolRpcTransportError::ConnectionFailed
    }
}

pub(super) fn ureq_solana_transport(timeout: Duration) -> Box<dyn SolanaRpcTransport> {
    Box::new(UreqSolanaRpcTransport::new(timeout))
}

struct SystemSleeper;

impl HostSleeper for SystemSleeper {
    fn sleep(&self, duration: Duration) {
        if !duration.is_zero() {
            std::thread::sleep(duration);
        }
    }
}

pub(super) fn system_sleeper() -> Box<dyn HostSleeper> {
    Box::new(SystemSleeper)
}

/// Host retry decision for one single-endpoint RPC read. Plugins return typed
/// result classes only; this Host table decides retry versus stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostRpcRetry {
    RetrySameEndpoint,
    Stop,
}

impl HostRpcRetry {
    fn retries(self) -> bool {
        matches!(self, Self::RetrySameEndpoint)
    }
}

/// Host-owned bounded retry loop shared by every single-endpoint RPC read.
/// Every attempt re-dispatches the same request to the same endpoint and the
/// final typed outcome is returned unchanged.
fn schedule_retry<T>(
    retry_policy: HostRetryPolicy,
    sleeper: &dyn HostSleeper,
    mut attempt_fn: impl FnMut() -> T,
    retry: impl Fn(&T) -> HostRpcRetry,
) -> (T, usize) {
    let max_attempts = retry_policy.max_attempts();
    let mut attempt = 1usize;
    loop {
        let outcome = attempt_fn();
        if !retry(&outcome).retries() || attempt >= max_attempts {
            return (outcome, attempt);
        }
        let delay = retry_policy.retry_delay(attempt - 1);
        sleeper.sleep(delay);
        attempt += 1;
    }
}

/// Host retry table for the generic RPC exchange outcomes. Only plausibly
/// transient failures are retried; refusals, unsupported queries, duplicate
/// cursors and complete answers stop immediately.
fn retry_rpc_exchange(outcome: &RpcCallOutcome) -> HostRpcRetry {
    match outcome.result_class {
        RpcResultClass::Complete
        | RpcResultClass::Refused
        | RpcResultClass::StoppedDuplicateCursor
        | RpcResultClass::Unsupported => HostRpcRetry::Stop,
        RpcResultClass::UnavailableTimeout => HostRpcRetry::RetrySameEndpoint,
        RpcResultClass::StoppedByBudget => {
            if matches!(outcome.stop_reason, Some(StopReason::LimitReached)) {
                HostRpcRetry::RetrySameEndpoint
            } else {
                HostRpcRetry::Stop
            }
        }
        RpcResultClass::Failed => {
            if matches!(
                outcome.stop_reason,
                Some(
                    StopReason::SourceFailed
                        | StopReason::PaginationInterrupted
                        | StopReason::Timeout
                )
            ) {
                HostRpcRetry::RetrySameEndpoint
            } else {
                HostRpcRetry::Stop
            }
        }
    }
}

/// Host retry table for ScanAccounts page outcomes. Only plausibly transient
/// failures are retried; refusals, unsupported scans, duplicate cursors and
/// complete pages stop immediately.
fn retry_scan_accounts(outcome: &ScanAccountsOutcome) -> HostRpcRetry {
    match outcome.result_class {
        ScanAccountsResultClass::Complete
        | ScanAccountsResultClass::Refused
        | ScanAccountsResultClass::StoppedDuplicateCursor
        | ScanAccountsResultClass::Unsupported => HostRpcRetry::Stop,
        ScanAccountsResultClass::UnavailableTimeout => HostRpcRetry::RetrySameEndpoint,
        ScanAccountsResultClass::StoppedByBudget => {
            if matches!(outcome.stop_reason, Some(StopReason::LimitReached)) {
                HostRpcRetry::RetrySameEndpoint
            } else {
                HostRpcRetry::Stop
            }
        }
        ScanAccountsResultClass::Failed => {
            if matches!(
                outcome.stop_reason,
                Some(
                    StopReason::SourceFailed
                        | StopReason::PaginationInterrupted
                        | StopReason::Timeout
                )
            ) {
                HostRpcRetry::RetrySameEndpoint
            } else {
                HostRpcRetry::Stop
            }
        }
    }
}

/// Host retry table for the complete position read and single final batch
/// outcomes. Both typed results share the same transient-failure classes.
fn retry_position_result(
    class: PositionReadResultClass,
    error: Option<PositionReadError>,
) -> HostRpcRetry {
    match class {
        PositionReadResultClass::Complete
        | PositionReadResultClass::Refused
        | PositionReadResultClass::StoppedDuplicateCursor
        | PositionReadResultClass::Unsupported => HostRpcRetry::Stop,
        PositionReadResultClass::UnavailableTimeout => HostRpcRetry::RetrySameEndpoint,
        PositionReadResultClass::StoppedByBudget => {
            if matches!(error, Some(PositionReadError::RateLimited)) {
                HostRpcRetry::RetrySameEndpoint
            } else {
                HostRpcRetry::Stop
            }
        }
        PositionReadResultClass::Failed => {
            if matches!(
                error,
                Some(PositionReadError::TransportFailed | PositionReadError::ServerFailed)
            ) {
                HostRpcRetry::RetrySameEndpoint
            } else {
                HostRpcRetry::Stop
            }
        }
    }
}

fn retry_raw_rpc(attempt: &RawRpcAttempt) -> HostRpcRetry {
    match attempt {
        RawRpcAttempt::Retryable => HostRpcRetry::RetrySameEndpoint,
        RawRpcAttempt::Result(_) | RawRpcAttempt::Failed => HostRpcRetry::Stop,
    }
}

/// One scheduled RPC dispatch result: final outcome plus the attempt count.
struct ScheduledRpcOutcome {
    outcome: RpcCallOutcome,
    #[allow(dead_code)]
    attempts: usize,
}

/// One scheduled ScanAccounts dispatch result plus the attempt count.
struct ScheduledScanOutcome {
    outcome: ScanAccountsOutcome,
    #[allow(dead_code)]
    attempts: usize,
}

/// Host-side KLend account source backed by the generic RPC task.
pub(super) struct HostKlendSource {
    endpoint: Result<HostEndpoint, StopReason>,
    transport: Box<dyn RpcTransport>,
    retry_policy: HostRetryPolicy,
    sleeper: Box<dyn HostSleeper>,
}

impl HostKlendSource {
    pub(super) fn new(
        endpoint: Result<HostEndpoint, StopReason>,
        transport: Box<dyn RpcTransport>,
        retry_policy: HostRetryPolicy,
        sleeper: Box<dyn HostSleeper>,
    ) -> Self {
        Self {
            endpoint,
            transport,
            retry_policy,
            sleeper,
        }
    }

    fn endpoint(&self) -> Result<&str, StopReason> {
        match &self.endpoint {
            Ok(endpoint) => Ok(endpoint.as_str()),
            Err(reason) => Err(*reason),
        }
    }

    /// Dispatch one RPC task with bounded retries and backoff for retryable
    /// result classes/stop reasons. Every retry constructs a new RPC task and
    /// re-dispatches the same request. The final result class and last stop
    /// reason are returned unchanged.
    fn schedule(&self, request: &RpcCallRequest) -> ScheduledRpcOutcome {
        schedule_rpc(
            self.transport.as_ref(),
            self.retry_policy,
            self.sleeper.as_ref(),
            request,
        )
    }

    fn schedule_scan(&self, request: &ScanAccountsRequest) -> ScheduledScanOutcome {
        schedule_scan(
            self.transport.as_ref(),
            self.retry_policy,
            self.sleeper.as_ref(),
            request,
        )
    }
}

fn schedule_rpc(
    transport: &dyn RpcTransport,
    retry_policy: HostRetryPolicy,
    sleeper: &dyn HostSleeper,
    request: &RpcCallRequest,
) -> ScheduledRpcOutcome {
    let (outcome, attempts) = schedule_retry(
        retry_policy,
        sleeper,
        || RpcTask::new(transport).run(request).outcome,
        retry_rpc_exchange,
    );
    ScheduledRpcOutcome { outcome, attempts }
}

fn schedule_scan(
    transport: &dyn RpcTransport,
    retry_policy: HostRetryPolicy,
    sleeper: &dyn HostSleeper,
    request: &ScanAccountsRequest,
) -> ScheduledScanOutcome {
    let (outcome, attempts) = schedule_retry(
        retry_policy,
        sleeper,
        || ScanAccountsTask::new(transport).run(request),
        retry_scan_accounts,
    );
    ScheduledScanOutcome { outcome, attempts }
}

impl KlendAccountSource for HostKlendSource {
    fn scan_program_accounts(&mut self, query: &AccountScanQuery) -> ScanPage {
        let url = match self.endpoint() {
            Ok(url) => url,
            Err(reason) => {
                return ScanPage::Failed {
                    reason,
                    context_slot: None,
                };
            }
        };
        let request = ScanAccountsRequest {
            url: url.to_string(),
            program_id: query.program_id.clone(),
            filters: query.filters.clone(),
            data_slice: None,
            cursor: query.cursor.clone(),
            min_context_slot: None,
            confirmed: false,
        };
        map_scan_page(self.schedule_scan(&request).outcome)
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        let url = match self.endpoint() {
            Ok(url) => url,
            Err(reason) => {
                return AccountResponse::Failed {
                    reason,
                    context_slot: None,
                };
            }
        };
        let request = RpcCallRequest {
            url: url.to_string(),
            query: RpcQuery::AccountInfo {
                address: address.clone(),
            },
        };
        map_account_response(self.schedule(&request).outcome)
    }
}

fn stop_reason_for(outcome: &RpcCallOutcome) -> StopReason {
    outcome.stop_reason.unwrap_or(match outcome.result_class {
        RpcResultClass::Complete => StopReason::SourceFailed,
        RpcResultClass::UnavailableTimeout => StopReason::Timeout,
        RpcResultClass::Refused => StopReason::Rejected,
        RpcResultClass::StoppedByBudget => StopReason::LimitReached,
        RpcResultClass::StoppedDuplicateCursor => StopReason::DuplicateCursor,
        RpcResultClass::Failed => StopReason::SourceFailed,
        RpcResultClass::Unsupported => StopReason::Unsupported,
    })
}

fn stop_reason_for_scan(outcome: &ScanAccountsOutcome) -> StopReason {
    outcome.stop_reason.unwrap_or(match outcome.result_class {
        ScanAccountsResultClass::Complete => StopReason::SourceFailed,
        ScanAccountsResultClass::UnavailableTimeout => StopReason::Timeout,
        ScanAccountsResultClass::Refused => StopReason::Rejected,
        ScanAccountsResultClass::StoppedByBudget => StopReason::LimitReached,
        ScanAccountsResultClass::StoppedDuplicateCursor => StopReason::DuplicateCursor,
        ScanAccountsResultClass::Failed => StopReason::SourceFailed,
        ScanAccountsResultClass::Unsupported => StopReason::Unsupported,
    })
}

fn chain_account_from_scan(account: ScanAccount) -> ChainAccount {
    ChainAccount {
        address: account.address,
        owner: account.owner,
        data: account.data,
        slot: account.slot,
    }
}

fn map_scan_page(outcome: ScanAccountsOutcome) -> ScanPage {
    if outcome.result_class == ScanAccountsResultClass::Complete {
        return ScanPage::Page {
            accounts: outcome
                .accounts
                .into_iter()
                .map(chain_account_from_scan)
                .collect(),
            next_cursor: outcome.next_cursor,
            context_slot: outcome.context_slot,
        };
    }
    let reason = stop_reason_for_scan(&outcome);
    let context_slot = outcome.context_slot;
    let accounts: Vec<ChainAccount> = outcome
        .accounts
        .into_iter()
        .map(chain_account_from_scan)
        .collect();
    if accounts.is_empty() {
        ScanPage::Failed {
            reason,
            context_slot,
        }
    } else {
        ScanPage::Interrupted {
            accounts,
            reason,
            context_slot,
        }
    }
}

fn map_account_response(outcome: RpcCallOutcome) -> AccountResponse {
    match outcome.result_class {
        RpcResultClass::Complete => match outcome.accounts.len() {
            0 => AccountResponse::NotFound {
                context_slot: outcome.context_slot,
            },
            1 => AccountResponse::Found(
                outcome
                    .accounts
                    .into_iter()
                    .next()
                    .expect("account info complete response has exactly one account"),
            ),
            _ => AccountResponse::Failed {
                reason: StopReason::SourceFailed,
                context_slot: outcome.context_slot,
            },
        },
        _ => AccountResponse::Failed {
            reason: stop_reason_for(&outcome),
            context_slot: outcome.context_slot,
        },
    }
}

const MAINNET_GENESIS_HASH: &str = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";

/// Typed classification of one raw Host RPC read attempt. The Host retry
/// table decides whether `Retryable` is re-dispatched on the same endpoint.
enum RawRpcAttempt {
    Result(Value),
    Retryable,
    Failed,
}

/// Host-owned position read adapter bound to one immutable endpoint.
///
/// Every retry re-dispatches the same request to the same endpoint with the
/// injected bounded policy and sleeper. Only idempotent read failures (timeout,
/// rate limit, transport/server failure) are retried; refusals, redirects,
/// unsupported networks, duplicate cursors, slot mismatches, malformed bodies
/// and interrupted/partial scans stop immediately with no fallback endpoint.
#[allow(dead_code)]
pub(super) struct HostPositionReader {
    endpoint: PositionReadEndpoint,
    transport: Box<dyn RpcTransport>,
    retry_policy: HostRetryPolicy,
    sleeper: Box<dyn HostSleeper>,
}

#[allow(dead_code)]
impl HostPositionReader {
    pub(super) fn new(
        endpoint: PositionReadEndpoint,
        transport: Box<dyn RpcTransport>,
        retry_policy: HostRetryPolicy,
        sleeper: Box<dyn HostSleeper>,
    ) -> Self {
        Self {
            endpoint,
            transport,
            retry_policy,
            sleeper,
        }
    }

    pub(super) fn endpoint(&self) -> &str {
        self.endpoint.as_str()
    }

    pub(super) fn request(
        &self,
        owner: WalletAddress,
        market: AccountId,
        batch_addresses: Vec<AccountId>,
        min_context_slot: Option<Slot>,
    ) -> Result<PositionReadRequest, PositionError> {
        PositionReadRequest::new(
            self.endpoint.clone(),
            Network::MainnetBeta,
            owner,
            market,
            batch_addresses,
            min_context_slot,
        )
        .map_err(|_| PositionError::UnsupportedConfiguration)
    }

    fn raw_rpc_attempt(&self, body: &str) -> RawRpcAttempt {
        match self.transport.post(&RpcHttpRequest {
            url: self.endpoint.as_str().to_string(),
            body: body.to_string(),
        }) {
            Ok(response) if (200..300).contains(&response.status) => {
                let Ok(value) = serde_json::from_str::<Value>(&response.body) else {
                    return RawRpcAttempt::Failed;
                };
                if value.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
                    || value.get("id").and_then(Value::as_u64) != Some(1)
                {
                    return RawRpcAttempt::Failed;
                }
                match value.get("error") {
                    Some(error) => {
                        if error.get("code").and_then(Value::as_i64) == Some(-32005) {
                            RawRpcAttempt::Retryable
                        } else {
                            RawRpcAttempt::Failed
                        }
                    }
                    None => match value.get("result") {
                        Some(result) => RawRpcAttempt::Result(result.clone()),
                        None => RawRpcAttempt::Failed,
                    },
                }
            }
            Ok(response) => {
                if response.status == 429
                    || response.status == 408
                    || response.status == 504
                    || (500..600).contains(&response.status)
                {
                    RawRpcAttempt::Retryable
                } else {
                    RawRpcAttempt::Failed
                }
            }
            Err(RpcTransportError::Timeout) | Err(RpcTransportError::ConnectionFailed) => {
                RawRpcAttempt::Retryable
            }
        }
    }

    fn raw_rpc_result(&self, method: &str, params: Value) -> Result<Value, PositionError> {
        let body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        })
        .to_string();
        let (attempt, _attempts) = schedule_retry(
            self.retry_policy,
            self.sleeper.as_ref(),
            || self.raw_rpc_attempt(&body),
            retry_raw_rpc,
        );
        match attempt {
            RawRpcAttempt::Result(result) => Ok(result),
            RawRpcAttempt::Retryable | RawRpcAttempt::Failed => {
                Err(PositionError::SnapshotIncomplete)
            }
        }
    }

    pub(super) fn genesis_hash(&self) -> Result<AccountId, PositionError> {
        let result = self.raw_rpc_result("getGenesisHash", json!([]))?;
        let text = result.as_str().ok_or(PositionError::SnapshotIncomplete)?;
        let address = AccountId::new(text.to_string());
        if address.as_str() != MAINNET_GENESIS_HASH {
            return Err(PositionError::UnsupportedConfiguration);
        }
        Ok(address)
    }

    pub(super) fn account_source(&self) -> HostPositionAccountSource<'_> {
        HostPositionAccountSource {
            reader: self,
            cache: std::cell::RefCell::new(std::collections::BTreeMap::new()),
        }
    }

    pub(super) fn batch_source(&self) -> HostPositionBatchSource<'_> {
        HostPositionBatchSource { reader: self }
    }

    pub(super) fn read(&self, request: &PositionReadRequest) -> PositionReadOutcome {
        if request.endpoint().as_str() != self.endpoint.as_str() {
            return PositionReadOutcome {
                terminal: PositionReadResultClass::Refused.terminal_state(),
                result_class: PositionReadResultClass::Refused,
                context_slot: None,
                min_context_slot: None,
                genesis_hash: None,
                scan_pages: 0,
                scanned_accounts: Vec::new(),
                batch_accounts: Vec::new(),
                stop_reason: Some(StopReason::Rejected),
                error: Some(PositionReadError::InvalidRpcUrl),
            };
        }
        let (outcome, _attempts) = schedule_retry(
            self.retry_policy,
            self.sleeper.as_ref(),
            || PositionReadTask::new(self.transport.as_ref()).run(request),
            |outcome| retry_position_result(outcome.result_class, outcome.error),
        );
        outcome
    }
}

/// Exploration account source backed by the same single read transport and
/// bounded retry policy used by the position reader. Its per-scan cache only
/// deduplicates exploration calls inside one round; it is never used to fill
/// the final batch snapshot, whose accounts come exclusively from Q's single
/// confirmed getMultipleAccounts response.
pub(super) struct HostPositionAccountSource<'a> {
    reader: &'a HostPositionReader,
    cache: std::cell::RefCell<std::collections::BTreeMap<String, AccountResponse>>,
}

/// Final single-batch port backed by Q's PositionBatchTask over the same
/// immutable endpoint and transport. Only transient failures are retried
/// within the Host policy bound; no endpoint fallback, splitting or cache fill
/// exists.
pub(super) struct HostPositionBatchSource<'a> {
    reader: &'a HostPositionReader,
}

impl KlendBatchSource for HostPositionBatchSource<'_> {
    fn read_batch(&mut self, input: PositionBatchInput) -> PositionTaskResult<ObservedBatch> {
        let (outcome, _attempts) = schedule_retry(
            self.reader.retry_policy,
            self.reader.sleeper.as_ref(),
            || {
                PositionBatchTask::new(self.reader.transport.as_ref())
                    .run(&self.reader.endpoint, &input)
            },
            |outcome| retry_position_result(outcome.result_class, outcome.error),
        );
        outcome.task_result()
    }
}

impl KlendAccountSource for HostPositionAccountSource<'_> {
    fn scan_program_accounts(&mut self, query: &AccountScanQuery) -> ScanPage {
        self.cache.borrow_mut().clear();
        let request = ScanAccountsRequest {
            url: self.reader.endpoint.as_str().to_string(),
            program_id: query.program_id.clone(),
            filters: query.filters.clone(),
            data_slice: None,
            cursor: query.cursor.clone(),
            min_context_slot: None,
            confirmed: false,
        };
        map_scan_page(
            schedule_scan(
                self.reader.transport.as_ref(),
                self.reader.retry_policy,
                self.reader.sleeper.as_ref(),
                &request,
            )
            .outcome,
        )
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        if let Some(cached) = self.cache.borrow().get(address.as_str()) {
            return cached.clone();
        }
        let response = self.raw_account(address);
        self.cache
            .borrow_mut()
            .insert(address.as_str().to_string(), response.clone());
        response
    }
}

impl HostPositionAccountSource<'_> {
    fn raw_account(&self, address: &AccountId) -> AccountResponse {
        let result = match self.reader.raw_rpc_result(
            "getAccountInfo",
            json!([
                address.as_str(),
                {"encoding": "base64", "commitment": "confirmed"}
            ]),
        ) {
            Ok(result) => result,
            Err(_) => {
                return AccountResponse::Failed {
                    reason: StopReason::SourceFailed,
                    context_slot: None,
                };
            }
        };
        let Some(object) = result.as_object() else {
            return AccountResponse::Failed {
                reason: StopReason::SourceFailed,
                context_slot: None,
            };
        };
        let context_slot = object
            .get("context")
            .and_then(|context| context.get("slot"))
            .and_then(Value::as_u64)
            .map(Slot);
        let value = object.get("value").cloned().unwrap_or(Value::Null);
        if value.is_null() {
            return AccountResponse::NotFound { context_slot };
        }
        if value.get("lamports").and_then(Value::as_u64).is_none() {
            return AccountResponse::Failed {
                reason: StopReason::SourceFailed,
                context_slot,
            };
        }
        let Some(owner) = value.get("owner").and_then(Value::as_str) else {
            return AccountResponse::Failed {
                reason: StopReason::SourceFailed,
                context_slot,
            };
        };
        let Some(encoded) = value
            .get("data")
            .and_then(Value::as_array)
            .and_then(|data| data.first())
            .and_then(Value::as_str)
        else {
            return AccountResponse::Failed {
                reason: StopReason::SourceFailed,
                context_slot,
            };
        };
        let Some(data) = decode_base64(encoded) else {
            return AccountResponse::Failed {
                reason: StopReason::SourceFailed,
                context_slot,
            };
        };
        AccountResponse::Found(ChainAccount {
            address: address.clone(),
            owner: AccountId::new(owner.to_string()),
            data,
            slot: context_slot,
        })
    }
}

fn decode_base64(text: &str) -> Option<Vec<u8>> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = text
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    if bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let mut index = 0usize;
    while index < bytes.len() {
        let mut values = [0u8; 4];
        let mut padding = 0usize;
        for slot in 0..4 {
            let byte = bytes[index + slot];
            if byte == b'=' {
                padding += 1;
                values[slot] = 0;
                continue;
            }
            if padding > 0 {
                return None;
            }
            let value = TABLE.iter().position(|candidate| *candidate == byte)? as u8;
            values[slot] = value;
        }
        out.push((values[0] << 2) | (values[1] >> 4));
        if padding < 2 {
            out.push((values[1] << 4) | (values[2] >> 2));
        }
        if padding < 1 {
            out.push((values[2] << 6) | values[3]);
        }
        index += 4;
    }
    Some(out)
}

/// Transaction transport paired with the same immutable endpoint used by the
/// position reader. Both transports are fully injected and can never drift to
/// a different endpoint; the tx config is derived from the same validated URL.
#[allow(dead_code)]
pub(super) struct HostPositionTransports {
    endpoint: PositionReadEndpoint,
    reader: HostPositionReader,
    tx_transport: Box<dyn SolanaRpcTransport>,
}

#[allow(dead_code)]
impl HostPositionTransports {
    pub(super) fn new(
        endpoint: PositionReadEndpoint,
        read_transport: Box<dyn RpcTransport>,
        tx_transport: Box<dyn SolanaRpcTransport>,
        retry_policy: HostRetryPolicy,
        sleeper: Box<dyn HostSleeper>,
    ) -> Self {
        let reader =
            HostPositionReader::new(endpoint.clone(), read_transport, retry_policy, sleeper);
        Self {
            endpoint,
            reader,
            tx_transport,
        }
    }

    pub(super) fn endpoint(&self) -> &str {
        self.endpoint.as_str()
    }

    pub(super) fn reader(&self) -> &HostPositionReader {
        &self.reader
    }

    pub(super) fn read(&self, request: &PositionReadRequest) -> PositionReadOutcome {
        self.reader.read(request)
    }

    pub(super) fn account_source(&self) -> HostPositionAccountSource<'_> {
        self.reader.account_source()
    }

    pub(super) fn batch_source(&self) -> HostPositionBatchSource<'_> {
        self.reader.batch_source()
    }

    pub(super) fn tx_config(&self) -> Result<TxSubmitConfig, PositionError> {
        TxSubmitConfig::new(
            Network::MainnetBeta,
            self.endpoint.as_str(),
            Commitment::Confirmed,
        )
        .map_err(|_| PositionError::UnsupportedConfiguration)
    }

    pub(super) fn tx_transport(&self) -> &dyn SolanaRpcTransport {
        self.tx_transport.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    use uniclaviger_data::shapes::{AccountFilter, ChainAccount, Slot};
    use uniclaviger_rpc::RpcTransport;

    use super::*;

    const ENDPOINT: &str = "https://rpc.mainnet.invalid/rpc";
    const PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
    const ACCOUNT_A: &str = "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT";
    const ACCOUNT_B: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";

    #[derive(Clone)]
    struct ScriptedRpcTransport {
        state: Rc<RefCell<TransportState>>,
    }

    struct TransportState {
        responses: VecDeque<Result<RpcHttpResponse, RpcTransportError>>,
        requests: Vec<RpcHttpRequest>,
    }

    impl ScriptedRpcTransport {
        fn new(
            responses: impl IntoIterator<Item = Result<RpcHttpResponse, RpcTransportError>>,
        ) -> Self {
            Self {
                state: Rc::new(RefCell::new(TransportState {
                    responses: responses.into_iter().collect(),
                    requests: Vec::new(),
                })),
            }
        }

        fn ok(body: impl Into<String>) -> Self {
            Self::new([Ok(RpcHttpResponse {
                status: 200,
                body: body.into(),
            })])
        }

        fn requests(&self) -> Vec<RpcHttpRequest> {
            self.state.borrow().requests.clone()
        }
    }

    impl RpcTransport for ScriptedRpcTransport {
        fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
            let mut state = self.state.borrow_mut();
            state.requests.push(request.clone());
            state
                .responses
                .pop_front()
                .unwrap_or(Err(RpcTransportError::ConnectionFailed))
        }
    }

    #[derive(Clone, Default)]
    struct RecordingSleeper {
        sleeps: Rc<RefCell<Vec<Duration>>>,
    }

    impl RecordingSleeper {
        fn new() -> Self {
            Self::default()
        }

        fn sleeps(&self) -> Vec<Duration> {
            self.sleeps.borrow().clone()
        }
    }

    impl HostSleeper for RecordingSleeper {
        fn sleep(&self, duration: Duration) {
            self.sleeps.borrow_mut().push(duration);
        }
    }

    fn program_query(cursor: Option<&str>) -> AccountScanQuery {
        AccountScanQuery {
            program_id: AccountId::new(PROGRAM_ID),
            filters: vec![AccountFilter {
                offset: 64,
                value: vec![0xaa, 0xbb, 0xcc],
            }],
            cursor: cursor.map(str::to_string),
        }
    }

    fn make_source(
        endpoint: Option<&str>,
        transport: ScriptedRpcTransport,
        policy: HostRetryPolicy,
        sleeper: RecordingSleeper,
    ) -> HostKlendSource {
        let endpoint = match endpoint {
            None => Err(StopReason::Unsupported),
            Some(raw) if raw.trim().is_empty() => Err(StopReason::Unsupported),
            Some(raw) => endpoint::rpc_endpoint_state(raw),
        };
        HostKlendSource::new(endpoint, Box::new(transport), policy, Box::new(sleeper))
    }

    fn program_page_body(slot: u64, next_cursor: Option<&str>) -> String {
        let cursor = next_cursor
            .map(|cursor| format!(r#","nextCursor":"{cursor}""#))
            .unwrap_or_default();
        format!(
            r#"{{"jsonrpc":"2.0","id":1,"result":{{"context":{{"slot":{slot}}},"value":[{{"pubkey":"{ACCOUNT_A}","account":{{"owner":"{PROGRAM_ID}","lamports":1,"executable":false,"data":["AQID","base64"]}}}}]{cursor}}}}}"#
        )
    }

    fn account_info_body(slot: u64, value: &str) -> String {
        format!(
            r#"{{"jsonrpc":"2.0","id":1,"result":{{"context":{{"slot":{slot}}},"value":{value}}}}}"#
        )
    }

    fn timeout_body() -> Result<RpcHttpResponse, RpcTransportError> {
        Err(RpcTransportError::Timeout)
    }

    fn status_response(status: u16, body: &str) -> Result<RpcHttpResponse, RpcTransportError> {
        Ok(RpcHttpResponse {
            status,
            body: body.to_string(),
        })
    }

    #[test]
    fn retry_schedule_retries_timeout_rate_limit_and_source_failure_with_backoff() {
        let transport = ScriptedRpcTransport::new([
            timeout_body(),
            status_response(429, "{}"),
            status_response(503, "{}"),
            Ok(RpcHttpResponse {
                status: 200,
                body: program_page_body(77, Some("page-2")),
            }),
        ]);
        let sleeper = RecordingSleeper::new();
        let policy =
            HostRetryPolicy::new(4, Duration::from_millis(100), Duration::from_millis(250));
        let mut source = make_source(Some(ENDPOINT), transport.clone(), policy, sleeper.clone());

        let page = source.scan_program_accounts(&program_query(Some("page-1")));

        assert_eq!(
            page,
            ScanPage::Page {
                accounts: vec![ChainAccount {
                    address: AccountId::new(ACCOUNT_A),
                    owner: AccountId::new(PROGRAM_ID),
                    data: vec![1, 2, 3],
                    slot: Some(Slot(77)),
                }],
                next_cursor: Some("page-2".to_string()),
                context_slot: Some(Slot(77)),
            }
        );
        // Four attempts in order; every retry re-dispatched the same request.
        let requests = transport.requests();
        assert_eq!(requests.len(), 4);
        assert!(requests.iter().all(|request| request.url == ENDPOINT));
        assert!(
            requests
                .iter()
                .all(|request| request.body == requests[0].body)
        );
        // Exponential bounded backoff: 100ms, 200ms, min(400ms, 250ms).
        assert_eq!(
            sleeper.sleeps(),
            vec![
                Duration::from_millis(100),
                Duration::from_millis(200),
                Duration::from_millis(250),
            ]
        );
    }

    #[test]
    fn retry_stops_at_bound_and_reports_final_result_class_and_last_stop_reason() {
        let transport = ScriptedRpcTransport::new([
            timeout_body(),
            status_response(503, "{}"),
            timeout_body(),
            timeout_body(),
        ]);
        let sleeper = RecordingSleeper::new();
        let policy = HostRetryPolicy::new(3, Duration::from_millis(10), Duration::from_millis(50));
        let mut source = make_source(Some(ENDPOINT), transport.clone(), policy, sleeper.clone());

        let page = source.scan_program_accounts(&program_query(None));
        assert_eq!(
            page,
            ScanPage::Failed {
                reason: StopReason::Timeout,
                context_slot: None,
            }
        );
        assert_eq!(transport.requests().len(), 3);
        assert_eq!(
            sleeper.sleeps(),
            vec![Duration::from_millis(10), Duration::from_millis(20)]
        );

        // The final outcome carries the final result class and last stop reason.
        let final_transport = ScriptedRpcTransport::new([
            timeout_body(),
            status_response(503, "{}"),
            status_response(503, "{}"),
        ]);
        let final_policy =
            HostRetryPolicy::new(3, Duration::from_millis(10), Duration::from_millis(50));
        let final_source = make_source(
            Some(ENDPOINT),
            final_transport.clone(),
            final_policy,
            RecordingSleeper::new(),
        );
        let Ok(url) = final_source.endpoint() else {
            panic!("configured endpoint");
        };
        let request = ScanAccountsRequest {
            url: url.to_string(),
            program_id: AccountId::new(PROGRAM_ID),
            filters: Vec::new(),
            data_slice: None,
            cursor: None,
            min_context_slot: None,
            confirmed: false,
        };
        let scheduled = final_source.schedule_scan(&request);
        assert_eq!(scheduled.attempts, 3);
        assert_eq!(
            scheduled.outcome.result_class,
            ScanAccountsResultClass::Failed
        );
        assert_eq!(
            scheduled.outcome.stop_reason,
            Some(StopReason::SourceFailed)
        );
        assert!(scheduled.outcome.accounts.is_empty());
    }

    #[test]
    fn non_retryable_outcomes_are_not_retried() {
        let cases = [
            (
                status_response(
                    200,
                    r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"Invalid params"}}"#,
                ),
                StopReason::Rejected,
            ),
            (
                status_response(
                    200,
                    r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"Method not found"}}"#,
                ),
                StopReason::Unsupported,
            ),
            (
                status_response(
                    200,
                    r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32603,"message":"invalid param: memcmp"}}"#,
                ),
                StopReason::Rejected,
            ),
        ];
        for (response, expected) in cases {
            let transport = ScriptedRpcTransport::new([response]);
            let sleeper = RecordingSleeper::new();
            let policy =
                HostRetryPolicy::new(4, Duration::from_millis(10), Duration::from_millis(50));
            let mut source =
                make_source(Some(ENDPOINT), transport.clone(), policy, sleeper.clone());
            let page = source.scan_program_accounts(&program_query(None));
            assert_eq!(
                page,
                ScanPage::Failed {
                    reason: expected,
                    context_slot: None,
                }
            );
            assert_eq!(transport.requests().len(), 1);
            assert!(sleeper.sleeps().is_empty());
        }

        // Duplicate cursor is a stopped-by-duplicate-cursor outcome, not retryable.
        let duplicate = host_duplicate_cursor_body();
        let transport = ScriptedRpcTransport::ok(duplicate);
        let sleeper = RecordingSleeper::new();
        let policy = HostRetryPolicy::new(4, Duration::from_millis(10), Duration::from_millis(50));
        let mut source = make_source(Some(ENDPOINT), transport.clone(), policy, sleeper.clone());
        assert_eq!(
            source.scan_program_accounts(&program_query(Some("page-1"))),
            ScanPage::Failed {
                reason: StopReason::DuplicateCursor,
                context_slot: Some(Slot(5)),
            }
        );
        assert_eq!(transport.requests().len(), 1);
        assert!(sleeper.sleeps().is_empty());
    }

    fn host_duplicate_cursor_body() -> String {
        r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":5},"value":[],"nextCursor":"page-1"}}"#
            .to_string()
    }

    #[test]
    fn truncated_and_interrupted_responses_map_to_stop_reasons_not_empty_pages() {
        let truncated = r#"{"jsonrpc":"2.0","id":1,"truncated":true,"result":{"context":{"slot":9},"value":[]}}"#;
        let transport = ScriptedRpcTransport::new([
            Ok(RpcHttpResponse {
                status: 200,
                body: truncated.to_string(),
            }),
            Ok(RpcHttpResponse {
                status: 200,
                body: truncated.to_string(),
            }),
        ]);
        let sleeper = RecordingSleeper::new();
        let policy = HostRetryPolicy::new(2, Duration::from_millis(10), Duration::from_millis(50));
        let mut source = make_source(Some(ENDPOINT), transport.clone(), policy, sleeper.clone());
        let page = source.scan_program_accounts(&program_query(None));
        assert_eq!(
            page,
            ScanPage::Failed {
                reason: StopReason::LimitReached,
                context_slot: Some(Slot(9)),
            }
        );
        assert_eq!(transport.requests().len(), 2);
        assert_eq!(sleeper.sleeps(), vec![Duration::from_millis(10)]);

        let interrupted = r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":11},"value":[],"paginationInterrupted":true}}"#;
        let transport = ScriptedRpcTransport::new([
            Ok(RpcHttpResponse {
                status: 200,
                body: interrupted.to_string(),
            }),
            Ok(RpcHttpResponse {
                status: 200,
                body: interrupted.to_string(),
            }),
        ]);
        let mut source = make_source(
            Some(ENDPOINT),
            transport,
            HostRetryPolicy::new(2, Duration::from_millis(10), Duration::from_millis(50)),
            RecordingSleeper::new(),
        );
        assert_eq!(
            source.scan_program_accounts(&program_query(None)),
            ScanPage::Failed {
                reason: StopReason::PaginationInterrupted,
                context_slot: Some(Slot(11)),
            }
        );
    }

    #[test]
    fn filters_cursor_context_slot_and_cursor_flow_unchanged_from_klend_to_rpc_and_back() {
        let transport = ScriptedRpcTransport::new([
            Ok(RpcHttpResponse {
                status: 200,
                body: program_page_body(4242, Some("page-2")),
            }),
            Ok(RpcHttpResponse {
                status: 200,
                body: program_page_body(4243, None),
            }),
            Ok(RpcHttpResponse {
                status: 200,
                body: account_info_body(
                    4242,
                    &format!(r#"{{"owner":"{PROGRAM_ID}","data":["BAUG","base64"]}}"#),
                ),
            }),
            Ok(RpcHttpResponse {
                status: 200,
                body: account_info_body(4242, "null"),
            }),
        ]);
        let sleeper = RecordingSleeper::new();
        let policy = HostRetryPolicy::new(2, Duration::from_millis(10), Duration::from_millis(50));
        let mut source = make_source(Some(ENDPOINT), transport.clone(), policy, sleeper);

        let page = source.scan_program_accounts(&program_query(Some("page-1")));
        assert_eq!(
            page,
            ScanPage::Page {
                accounts: vec![ChainAccount {
                    address: AccountId::new(ACCOUNT_A),
                    owner: AccountId::new(PROGRAM_ID),
                    data: vec![1, 2, 3],
                    slot: Some(Slot(4242)),
                }],
                next_cursor: Some("page-2".to_string()),
                context_slot: Some(Slot(4242)),
            }
        );
        let second = source.scan_program_accounts(&program_query(Some("page-2")));
        assert_eq!(second.context_slot(), Some(Slot(4243)));

        let found = source.get_account(&AccountId::new(ACCOUNT_B));
        assert_eq!(
            found,
            AccountResponse::Found(ChainAccount {
                address: AccountId::new(ACCOUNT_B),
                owner: AccountId::new(PROGRAM_ID),
                data: vec![4, 5, 6],
                slot: Some(Slot(4242)),
            })
        );
        let missing = source.get_account(&AccountId::new(ACCOUNT_B));
        assert_eq!(
            missing,
            AccountResponse::NotFound {
                context_slot: Some(Slot(4242))
            }
        );

        let requests = transport.requests();
        assert_eq!(requests.len(), 4);
        assert!(requests.iter().all(|request| request.url == ENDPOINT));
        let first_body = &requests[0].body;
        assert!(first_body.contains(r#""jsonrpc":"2.0""#));
        assert!(first_body.contains(r#""id":1"#));
        assert!(first_body.contains(r#""method":"getProgramAccounts""#));
        assert!(first_body.contains(&format!(r#""params":["{PROGRAM_ID}",{{"#)));
        assert!(first_body.contains(r#""encoding":"base64""#));
        assert!(first_body.contains(r#""withContext":true"#));
        assert!(first_body.contains(r#""offset":64"#));
        assert!(first_body.contains(r#""bytes":"qrvM""#));
        assert!(first_body.contains(r#""cursor":"page-1""#));
        assert!(!first_body.contains("dataSlice"));

        let second_body = &requests[1].body;
        assert!(second_body.contains(r#""cursor":"page-2""#));
        let get_body = &requests[2].body;
        assert!(get_body.contains(r#""method":"getAccountInfo""#));
        assert!(get_body.contains(&format!(r#""params":["{ACCOUNT_B}","#)));
        assert!(get_body.contains(r#""encoding":"base64""#));
    }

    trait ScanPageSlot {
        fn context_slot(&self) -> Option<Slot>;
    }

    impl ScanPageSlot for ScanPage {
        fn context_slot(&self) -> Option<Slot> {
            match self {
                ScanPage::Page { context_slot, .. }
                | ScanPage::Interrupted { context_slot, .. }
                | ScanPage::Failed { context_slot, .. } => *context_slot,
            }
        }
    }

    #[test]
    fn missing_or_blank_endpoint_is_unsupported_and_issues_zero_requests() {
        for endpoint in [None, Some(""), Some("   ")] {
            let transport = ScriptedRpcTransport::new([timeout_body()]);
            let sleeper = RecordingSleeper::new();
            let policy =
                HostRetryPolicy::new(3, Duration::from_millis(10), Duration::from_millis(50));
            let mut source = make_source(endpoint, transport.clone(), policy, sleeper.clone());
            assert_eq!(
                source.scan_program_accounts(&program_query(None)),
                ScanPage::Failed {
                    reason: StopReason::Unsupported,
                    context_slot: None,
                }
            );
            assert_eq!(
                source.get_account(&AccountId::new(ACCOUNT_B)),
                AccountResponse::Failed {
                    reason: StopReason::Unsupported,
                    context_slot: None,
                }
            );
            assert!(transport.requests().is_empty());
            assert!(sleeper.sleeps().is_empty());
        }
    }

    #[test]
    fn host_rejected_endpoints_issue_zero_requests_and_no_backoff() {
        for (endpoint, expected) in [
            ("ftp://rpc.example.invalid/rpc", StopReason::Unsupported),
            ("https://api.devnet.solana.com", StopReason::Unsupported),
            ("http://[", StopReason::SourceFailed),
        ] {
            let transport = ScriptedRpcTransport::new([timeout_body()]);
            let sleeper = RecordingSleeper::new();
            let policy =
                HostRetryPolicy::new(3, Duration::from_millis(10), Duration::from_millis(50));
            let mut source =
                make_source(Some(endpoint), transport.clone(), policy, sleeper.clone());
            assert_eq!(
                source.scan_program_accounts(&program_query(None)),
                ScanPage::Failed {
                    reason: expected,
                    context_slot: None,
                }
            );
            assert_eq!(
                source.get_account(&AccountId::new(ACCOUNT_B)),
                AccountResponse::Failed {
                    reason: expected,
                    context_slot: None,
                }
            );
            assert!(transport.requests().is_empty());
            assert!(sleeper.sleeps().is_empty());
        }
    }

    #[test]
    fn io_timeout_and_other_failures_map_to_transport_error_classes() {
        let timeout = io::Error::new(io::ErrorKind::TimedOut, "timed out");
        let would_block = io::Error::new(io::ErrorKind::WouldBlock, "would block");
        let refused = io::Error::new(io::ErrorKind::ConnectionRefused, "refused");
        let dns = io::Error::new(io::ErrorKind::NotFound, "dns");
        assert_eq!(classify_io_error(&timeout), RpcTransportError::Timeout);
        assert_eq!(classify_io_error(&would_block), RpcTransportError::Timeout);
        assert_eq!(
            classify_io_error(&refused),
            RpcTransportError::ConnectionFailed
        );
        assert_eq!(classify_io_error(&dns), RpcTransportError::ConnectionFailed);
        assert_eq!(bounded_timeout(Duration::ZERO), Duration::from_millis(1));
        assert_eq!(
            bounded_timeout(Duration::from_secs(3)),
            Duration::from_secs(3)
        );
    }
}

#[cfg(test)]
mod position_tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    use serde_json::json;
    use uniclaviger_data::position::{AccountDemand, ScanEvidence};
    use uniclaviger_rpc::{PositionReadError, PositionReadRequest, PositionReadResultClass};

    use super::*;

    const ENDPOINT: &str = "https://rpc.position-unit.invalid/rpc";
    const OTHER_ENDPOINT: &str = "https://rpc.position-other.invalid/rpc";
    const OWNER: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
    const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
    const RESERVE: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";
    const MAINNET_GENESIS: &str = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";

    #[derive(Clone)]
    struct ScriptedRead {
        responses: Rc<RefCell<VecDeque<Result<RpcHttpResponse, RpcTransportError>>>>,
        requests: Rc<RefCell<Vec<RpcHttpRequest>>>,
    }

    impl ScriptedRead {
        fn new(
            responses: impl IntoIterator<Item = Result<RpcHttpResponse, RpcTransportError>>,
        ) -> Self {
            Self {
                responses: Rc::new(RefCell::new(responses.into_iter().collect())),
                requests: Rc::new(RefCell::new(Vec::new())),
            }
        }

        fn ok(bodies: impl IntoIterator<Item = String>) -> Self {
            Self::new(
                bodies
                    .into_iter()
                    .map(|body| Ok(RpcHttpResponse { status: 200, body })),
            )
        }

        fn calls(&self) -> Vec<RpcHttpRequest> {
            self.requests.borrow().clone()
        }
    }

    impl RpcTransport for ScriptedRead {
        fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
            self.requests.borrow_mut().push(request.clone());
            self.responses
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| panic!("unexpected extra read request: {}", request.body))
        }
    }

    #[derive(Clone)]
    struct ScriptedTx {
        requests: Rc<RefCell<Vec<SolRpcHttpRequest>>>,
    }

    impl ScriptedTx {
        fn new() -> Self {
            Self {
                requests: Rc::new(RefCell::new(Vec::new())),
            }
        }

        fn calls(&self) -> Vec<SolRpcHttpRequest> {
            self.requests.borrow().clone()
        }
    }

    impl SolanaRpcTransport for ScriptedTx {
        fn post(
            &self,
            request: &SolRpcHttpRequest,
        ) -> Result<SolRpcHttpResponse, SolRpcTransportError> {
            self.requests.borrow_mut().push(request.clone());
            Ok(SolRpcHttpResponse {
                status: 200,
                body: json!({"jsonrpc": "2.0", "id": 1, "result": "ok"}).to_string(),
            })
        }
    }

    fn genesis() -> String {
        json!({"jsonrpc": "2.0", "id": 1, "result": MAINNET_GENESIS}).to_string()
    }

    fn scan_empty() -> String {
        json!({"jsonrpc": "2.0", "id": 1, "result": {"context": {"slot": 500}, "value": []}})
            .to_string()
    }

    fn batch_empty() -> String {
        json!({"jsonrpc": "2.0", "id": 1, "result": {"context": {"slot": 500}, "value": [null]}})
            .to_string()
    }

    fn https(status: u16, body: &str) -> Result<RpcHttpResponse, RpcTransportError> {
        Ok(RpcHttpResponse {
            status,
            body: body.to_string(),
        })
    }

    #[derive(Clone, Default)]
    struct Sleeper {
        sleeps: Rc<RefCell<Vec<Duration>>>,
    }

    impl HostSleeper for Sleeper {
        fn sleep(&self, duration: Duration) {
            self.sleeps.borrow_mut().push(duration);
        }
    }

    fn endpoint(text: &str) -> PositionReadEndpoint {
        PositionReadEndpoint::parse(text).unwrap()
    }

    fn request_for(reader: &HostPositionReader) -> PositionReadRequest {
        reader
            .request(
                WalletAddress::parse(OWNER).unwrap(),
                AccountId::new(MARKET),
                vec![AccountId::new(RESERVE)],
                Some(Slot(450)),
            )
            .unwrap()
    }

    #[test]
    fn position_reader_bounds_retries_and_rejects_redirect_or_other_endpoint_without_fallback() {
        // Two retryable failures followed by one complete read: all attempts
        // use the same endpoint; only the retryable failures consume backoff.
        let transport = ScriptedRead::new([
            https(429, "{}"),
            Err(RpcTransportError::Timeout),
            Ok(RpcHttpResponse {
                status: 200,
                body: genesis(),
            }),
            Ok(RpcHttpResponse {
                status: 200,
                body: scan_empty(),
            }),
            Ok(RpcHttpResponse {
                status: 200,
                body: batch_empty(),
            }),
        ]);
        let sleeper = Sleeper::default();
        let reader = HostPositionReader::new(
            endpoint(ENDPOINT),
            Box::new(transport.clone()),
            HostRetryPolicy::new(3, Duration::from_millis(100), Duration::from_millis(250)),
            Box::new(sleeper.clone()),
        );
        let request = request_for(&reader);
        let outcome = reader.read(&request);
        assert_eq!(outcome.result_class, PositionReadResultClass::Complete);
        assert_eq!(outcome.context_slot, Some(Slot(500)));
        assert_eq!(outcome.min_context_slot, Some(Slot(500)));
        let calls = transport.calls();
        assert_eq!(calls.len(), 5);
        assert!(calls.iter().all(|call| call.url == ENDPOINT));
        assert_eq!(calls[0].body, calls[1].body);
        assert_eq!(
            *sleeper.sleeps.borrow(),
            vec![Duration::from_millis(100), Duration::from_millis(200)]
        );

        // Exhausting the bounded retry returns the last retryable class and
        // issues exactly max_attempts requests to the same endpoint/body.
        let bounded = ScriptedRead::new([https(429, "{}"), https(429, "{}")]);
        let bound_sleeper = Sleeper::default();
        let bounded_reader = HostPositionReader::new(
            endpoint(ENDPOINT),
            Box::new(bounded.clone()),
            HostRetryPolicy::new(2, Duration::from_millis(10), Duration::from_millis(50)),
            Box::new(bound_sleeper.clone()),
        );
        let request = request_for(&bounded_reader);
        let outcome = bounded_reader.read(&request);
        assert_eq!(
            outcome.result_class,
            PositionReadResultClass::StoppedByBudget
        );
        assert_eq!(outcome.error, Some(PositionReadError::RateLimited));
        let calls = bounded.calls();
        assert_eq!(calls.len(), 2);
        assert!(calls.iter().all(|call| call.url == ENDPOINT));
        assert_eq!(calls[0].body, calls[1].body);
        assert_eq!(bound_sleeper.sleeps.borrow().len(), 1);

        // Redirects are non-retryable, never followed and never fall back.
        let redirect = ScriptedRead::new([https(302, "{}")]);
        let redirect_sleeper = Sleeper::default();
        let redirect_reader = HostPositionReader::new(
            endpoint(ENDPOINT),
            Box::new(redirect.clone()),
            HostRetryPolicy::new(4, Duration::from_millis(10), Duration::from_millis(50)),
            Box::new(redirect_sleeper.clone()),
        );
        let request = request_for(&redirect_reader);
        let outcome = redirect_reader.read(&request);
        assert_eq!(outcome.result_class, PositionReadResultClass::Refused);
        assert_eq!(outcome.error, Some(PositionReadError::Redirected));
        assert_eq!(redirect.calls().len(), 1);
        assert_eq!(redirect.calls()[0].url, ENDPOINT);
        assert!(redirect_sleeper.sleeps.borrow().is_empty());

        // A request naming another endpoint is refused locally with zero I/O.
        let untouched = ScriptedRead::new([https(200, &genesis())]);
        let reader = HostPositionReader::new(
            endpoint(ENDPOINT),
            Box::new(untouched.clone()),
            HostRetryPolicy::new(3, Duration::from_millis(10), Duration::from_millis(50)),
            Box::new(Sleeper::default()),
        );
        let foreign = PositionReadRequest::new(
            endpoint(OTHER_ENDPOINT),
            Network::MainnetBeta,
            WalletAddress::parse(OWNER).unwrap(),
            AccountId::new(MARKET),
            vec![AccountId::new(RESERVE)],
            None,
        )
        .unwrap();
        let outcome = reader.read(&foreign);
        assert_eq!(outcome.result_class, PositionReadResultClass::Refused);
        assert_eq!(outcome.error, Some(PositionReadError::InvalidRpcUrl));
        assert!(untouched.calls().is_empty());
    }

    #[test]
    fn position_transports_inject_read_and_tx_on_the_same_immutable_endpoint() {
        let read = ScriptedRead::ok([genesis(), scan_empty(), batch_empty()]);
        let tx = ScriptedTx::new();
        let transports = HostPositionTransports::new(
            endpoint(ENDPOINT),
            Box::new(read.clone()),
            Box::new(tx.clone()),
            HostRetryPolicy::new(1, Duration::from_millis(10), Duration::from_millis(50)),
            Box::new(Sleeper::default()),
        );
        assert_eq!(transports.endpoint(), ENDPOINT);
        let config = transports.tx_config().unwrap();
        assert_eq!(config.network(), Network::MainnetBeta);
        assert_eq!(config.commitment(), Commitment::Confirmed);
        assert_eq!(config.rpc_url(), ENDPOINT);

        let tx_response = transports
            .tx_transport()
            .post(&SolRpcHttpRequest {
                url: config.rpc_url().to_string(),
                body: json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "getLatestBlockhash",
                    "params": [{"commitment": "confirmed"}],
                })
                .to_string(),
            })
            .unwrap();
        assert_eq!(tx_response.status, 200);
        let tx_calls = tx.calls();
        assert_eq!(tx_calls.len(), 1);
        assert_eq!(tx_calls[0].url, ENDPOINT);
        assert!(tx_calls[0].body.contains("getLatestBlockhash"));

        let request = request_for(transports.reader());
        let outcome = transports.read(&request);
        assert_eq!(outcome.result_class, PositionReadResultClass::Complete);
        let read_calls = read.calls();
        assert_eq!(read_calls.len(), 3);
        assert!(read_calls.iter().all(|call| call.url == ENDPOINT));

        // The single final batch uses the same Host retry table: server
        // failure and timeout are retried on the same endpoint and body.
        let batch_read = ScriptedRead::new([
            https(500, "{}"),
            Err(RpcTransportError::Timeout),
            https(200, &batch_empty()),
        ]);
        let batch_sleeper = Sleeper::default();
        let batch_transports = HostPositionTransports::new(
            endpoint(ENDPOINT),
            Box::new(batch_read.clone()),
            Box::new(ScriptedTx::new()),
            HostRetryPolicy::new(3, Duration::from_millis(10), Duration::from_millis(50)),
            Box::new(batch_sleeper.clone()),
        );
        let scan = ScanEvidence::new(
            AccountId::new("KLend2g3cP87fffoy8q1mMqGKjrxjC8boSyAYavgmjD"),
            Slot(500),
            vec![Slot(500)],
            Vec::new(),
            Vec::new(),
            true,
            true,
        )
        .unwrap();
        let demand = AccountDemand::new(Some(Slot(450)), vec![AccountId::new(RESERVE)]).unwrap();
        let input =
            PositionBatchInput::new(scan, Some(Slot(500)), Some(Slot(450)), demand).unwrap();
        let mut batch_source = batch_transports.batch_source();
        assert!(matches!(
            batch_source.read_batch(input),
            PositionTaskResult::Completed(_)
        ));
        let batch_calls = batch_read.calls();
        assert_eq!(batch_calls.len(), 3);
        assert!(batch_calls.iter().all(|call| call.url == ENDPOINT));
        assert_eq!(batch_calls[0].body, batch_calls[1].body);
        assert_eq!(batch_calls[1].body, batch_calls[2].body);
        assert_eq!(
            *batch_sleeper.sleeps.borrow(),
            vec![Duration::from_millis(10), Duration::from_millis(20)]
        );
    }
}
