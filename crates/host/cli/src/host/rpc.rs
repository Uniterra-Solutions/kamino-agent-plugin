//! Host-owned real RPC transport, retry/backoff scheduling and KLend source
//! adapter.
//!
//! The blocking HTTP client (ureq with TLS) is adapted to the RPC plugin's
//! [`RpcTransport`] boundary so third-party client types never leak. Timeout,
//! bounded retry and backoff live only here in the Host runner layer, outside
//! every declared task machine. Each retry dispatches a fresh [`RpcTask`].
//! Responses are mapped back to the KLend account-source declarations by
//! value, preserving context slot, cursor, result class and stop reason.

use std::error::Error as StdError;
use std::io;
use std::time::Duration;

use kamino_agent_data::contracts::StopReason;
use kamino_agent_data::shapes::AccountId;
use kamino_agent_plugin_klend::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};
use kamino_agent_plugin_rpc::{
    RpcCallOutcome, RpcCallRequest, RpcHttpRequest, RpcHttpResponse, RpcQuery, RpcResultClass,
    RpcTask, RpcTransport, RpcTransportError,
};
use kamino_agent_plugin_tx_submit::{
    RpcHttpRequest as SolRpcHttpRequest, RpcHttpResponse as SolRpcHttpResponse,
    RpcTransportError as SolRpcTransportError, SolanaRpcTransport,
};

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

/// One scheduled RPC dispatch result: final outcome plus the attempt count.
struct ScheduledRpcOutcome {
    outcome: RpcCallOutcome,
    #[allow(dead_code)]
    attempts: usize,
}

/// Host-side KLend account source backed by the generic RPC task.
pub(super) struct HostKlendSource {
    endpoint: Option<String>,
    transport: Box<dyn RpcTransport>,
    retry_policy: HostRetryPolicy,
    sleeper: Box<dyn HostSleeper>,
}

impl HostKlendSource {
    pub(super) fn new(
        endpoint: Option<String>,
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
        self.endpoint
            .as_deref()
            .map(str::trim)
            .filter(|endpoint| !endpoint.is_empty())
            .ok_or(StopReason::Unsupported)
    }

    /// Dispatch one RPC task with bounded retries and backoff for retryable
    /// result classes/stop reasons. Every retry constructs a new RPC task and
    /// re-dispatches the same request. The final result class and last stop
    /// reason are returned unchanged.
    fn schedule(&self, request: &RpcCallRequest) -> ScheduledRpcOutcome {
        let max_attempts = self.retry_policy.max_attempts();
        let mut attempt = 1usize;
        loop {
            let outcome = RpcTask::new(self.transport.as_ref()).run(request).outcome;
            if !is_retryable(&outcome) || attempt >= max_attempts {
                return ScheduledRpcOutcome {
                    outcome,
                    attempts: attempt,
                };
            }
            let delay = self.retry_policy.retry_delay(attempt - 1);
            self.sleeper.sleep(delay);
            attempt += 1;
        }
    }
}

impl KlendAccountSource for HostKlendSource {
    fn scan_program_accounts(&mut self, query: &AccountScanQuery) -> ScanPage {
        let Ok(url) = self.endpoint() else {
            return ScanPage::Failed {
                reason: StopReason::Unsupported,
                context_slot: None,
            };
        };
        let request = RpcCallRequest {
            url: url.to_string(),
            query: RpcQuery::ProgramAccounts {
                program_id: query.program_id.clone(),
                filters: query.filters.clone(),
                data_slice: None,
                cursor: query.cursor.clone(),
            },
        };
        map_scan_page(self.schedule(&request).outcome)
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        let Ok(url) = self.endpoint() else {
            return AccountResponse::Failed {
                reason: StopReason::Unsupported,
                context_slot: None,
            };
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

/// Retry table: only failures that are plausibly transient are retried.
/// Refusals, unsupported queries, duplicate cursors and complete answers are
/// returned immediately.
fn is_retryable(outcome: &RpcCallOutcome) -> bool {
    match outcome.result_class {
        RpcResultClass::Complete
        | RpcResultClass::Refused
        | RpcResultClass::StoppedDuplicateCursor
        | RpcResultClass::Unsupported => false,
        RpcResultClass::UnavailableTimeout => true,
        RpcResultClass::StoppedByBudget => {
            matches!(outcome.stop_reason, Some(StopReason::LimitReached))
        }
        RpcResultClass::Failed => matches!(
            outcome.stop_reason,
            Some(
                StopReason::SourceFailed | StopReason::PaginationInterrupted | StopReason::Timeout
            )
        ),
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

fn map_scan_page(outcome: RpcCallOutcome) -> ScanPage {
    match outcome.result_class {
        RpcResultClass::Complete => ScanPage::Page {
            accounts: outcome.accounts,
            next_cursor: outcome.next_cursor,
            context_slot: outcome.context_slot,
        },
        _ => {
            let reason = stop_reason_for(&outcome);
            if outcome.accounts.is_empty() {
                ScanPage::Failed {
                    reason,
                    context_slot: outcome.context_slot,
                }
            } else {
                ScanPage::Interrupted {
                    accounts: outcome.accounts,
                    reason,
                    context_slot: outcome.context_slot,
                }
            }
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

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    use kamino_agent_data::shapes::{AccountFilter, ChainAccount, Slot};
    use kamino_agent_plugin_rpc::RpcTransport;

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
        HostKlendSource::new(
            endpoint.map(str::to_string),
            Box::new(transport),
            policy,
            Box::new(sleeper),
        )
    }

    fn program_page_body(slot: u64, next_cursor: Option<&str>) -> String {
        let cursor = next_cursor
            .map(|cursor| format!(r#","nextCursor":"{cursor}""#))
            .unwrap_or_default();
        format!(
            r#"{{"jsonrpc":"2.0","id":1,"result":{{"context":{{"slot":{slot}}},"value":[{{"pubkey":"{ACCOUNT_A}","account":{{"owner":"{PROGRAM_ID}","data":["AQID","base64"]}}}}]{cursor}}}}}"#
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
        let request = RpcCallRequest {
            url: url.to_string(),
            query: RpcQuery::ProgramAccounts {
                program_id: AccountId::new(PROGRAM_ID),
                filters: Vec::new(),
                data_slice: None,
                cursor: None,
            },
        };
        let scheduled = final_source.schedule(&request);
        assert_eq!(scheduled.attempts, 3);
        assert_eq!(scheduled.outcome.result_class, RpcResultClass::Failed);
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
