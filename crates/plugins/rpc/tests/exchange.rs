//! Offline replay and fault-injection tests for the RPC exchange plugin.

use std::cell::RefCell;

use serde_json::Value;
use uniclaviger_data::contracts::StopReason;
use uniclaviger_data::shapes::{AccountFilter, AccountId, ChainAccount, Slot};
use uniclaviger_rpc::{
    DataSlice, RpcCallRequest, RpcHttpRequest, RpcHttpResponse, RpcQuery, RpcResultClass, RpcTask,
    RpcTaskOutcome, RpcTransport, RpcTransportError, ScanAccount, ScanAccountsOutcome,
    ScanAccountsRequest, ScanAccountsResultClass, ScanAccountsTask, scan_accounts_flow,
};

const PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const ACCOUNT_A: &str = "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT";
const MAINNET_URL: &str = "https://api.mainnet-beta.solana.com";

const PROGRAM_ACCOUNTS_PAGE: &str = include_str!("fixtures/program_accounts_page.json");
const PROGRAM_ACCOUNTS_EMPTY_COMPLETE: &str =
    include_str!("fixtures/program_accounts_empty_complete.json");
const ACCOUNT_INFO_FOUND: &str = include_str!("fixtures/account_info_found.json");
const ACCOUNT_INFO_MISSING: &str = include_str!("fixtures/account_info_missing.json");
const PROGRAM_ACCOUNTS_TRUNCATED_EMPTY: &str =
    include_str!("fixtures/program_accounts_truncated_empty.json");

struct ScriptedTransport {
    response: Result<RpcHttpResponse, RpcTransportError>,
    requests: RefCell<Vec<RpcHttpRequest>>,
}

impl ScriptedTransport {
    fn new(response: Result<RpcHttpResponse, RpcTransportError>) -> Self {
        Self {
            response,
            requests: RefCell::new(Vec::new()),
        }
    }

    fn ok(body: &str) -> Self {
        Self::new(Ok(RpcHttpResponse {
            status: 200,
            body: body.to_string(),
        }))
    }

    fn status(status: u16, body: &str) -> Self {
        Self::new(Ok(RpcHttpResponse {
            status,
            body: body.to_string(),
        }))
    }

    fn calls(&self) -> usize {
        self.requests.borrow().len()
    }

    fn only_request(&self) -> RpcHttpRequest {
        let requests = self.requests.borrow();
        assert_eq!(requests.len(), 1, "expected exactly one transport call");
        requests[0].clone()
    }
}

impl RpcTransport for ScriptedTransport {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        self.requests.borrow_mut().push(request.clone());
        self.response.clone()
    }
}

fn base_request(query: RpcQuery) -> RpcCallRequest {
    RpcCallRequest {
        url: MAINNET_URL.to_string(),
        query,
    }
}

fn scan_request(cursor: Option<&str>) -> ScanAccountsRequest {
    ScanAccountsRequest {
        url: MAINNET_URL.to_string(),
        program_id: AccountId::new(PROGRAM_ID),
        filters: vec![AccountFilter {
            offset: 64,
            value: vec![0xaa, 0xbb, 0xcc],
        }],
        data_slice: Some(DataSlice {
            offset: 0,
            length: 96,
        }),
        cursor: cursor.map(str::to_string),
        min_context_slot: None,
        confirmed: false,
    }
}

fn account_info_query() -> RpcQuery {
    RpcQuery::AccountInfo {
        address: AccountId::new(ACCOUNT_A),
    }
}

fn run(request: &RpcCallRequest, transport: &dyn RpcTransport) -> RpcTaskOutcome {
    let outcome = RpcTask::new(transport).run(request);
    assert_eq!(
        outcome.terminal,
        outcome.result_class.terminal_state(),
        "terminal state must match result class"
    );
    assert_eq!(
        outcome.outcome.result_class, outcome.result_class,
        "outcome class must match task result class"
    );
    outcome
}

fn run_scan(request: &ScanAccountsRequest, transport: &dyn RpcTransport) -> ScanAccountsOutcome {
    let outcome = ScanAccountsTask::new(transport).run(request);
    assert_eq!(
        outcome.terminal,
        outcome.result_class.terminal_state(),
        "terminal state must match result class"
    );
    outcome
}

fn outcome_body(body: &str) -> ScanAccountsOutcome {
    let transport = ScriptedTransport::ok(body);
    run_scan(&scan_request(None), &transport)
}

#[test]
fn captured_program_accounts_page_replays_into_chain_account_and_cursor() {
    let transport = ScriptedTransport::ok(PROGRAM_ACCOUNTS_PAGE);
    let request = scan_request(None);
    let outcome = run_scan(&request, &transport);

    assert_eq!(outcome.terminal, scan_accounts_flow::State::Complete);
    assert_eq!(outcome.result_class, ScanAccountsResultClass::Complete);
    assert_eq!(outcome.context_slot, Some(Slot(4242)));
    assert_eq!(outcome.stop_reason, None);
    assert_eq!(outcome.next_cursor.as_deref(), Some("page-2"));
    assert_eq!(
        outcome.accounts,
        vec![ScanAccount {
            address: AccountId::new(ACCOUNT_A),
            owner: AccountId::new(PROGRAM_ID),
            lamports: 2039280,
            executable: false,
            data: vec![1, 2, 3, 4],
            slot: Some(Slot(4242)),
        }]
    );
    assert_eq!(transport.calls(), 1);

    let sent = transport.only_request();
    assert_eq!(sent.url, MAINNET_URL);
    let body: Value = serde_json::from_str(&sent.body).unwrap();
    assert_eq!(body["jsonrpc"], "2.0");
    assert_eq!(body["id"], 1);
    assert_eq!(body["method"], "getProgramAccounts");
    assert_eq!(body["params"][0], PROGRAM_ID);
    let config = &body["params"][1];
    assert_eq!(config["encoding"], "base64");
    assert_eq!(config["withContext"], true);
    assert_eq!(config["filters"][0]["memcmp"]["offset"], 64);
    assert_eq!(config["filters"][0]["memcmp"]["bytes"], "qrvM");
    assert_eq!(config["filters"][0]["memcmp"]["encoding"], "base64");
    assert_eq!(config["dataSlice"]["offset"], 0);
    assert_eq!(config["dataSlice"]["length"], 96);
}
#[test]
fn captured_empty_program_accounts_page_is_complete_only_with_context_slot() {
    let transport = ScriptedTransport::ok(PROGRAM_ACCOUNTS_EMPTY_COMPLETE);
    let outcome = run_scan(&scan_request(None), &transport);
    assert_eq!(outcome.result_class, ScanAccountsResultClass::Complete);
    assert_eq!(outcome.context_slot, Some(Slot(5000)));
    assert!(outcome.accounts.is_empty());
    assert_eq!(outcome.stop_reason, None);
    assert_eq!(outcome.next_cursor, None);

    // The same empty result without a context slot is a gap, never a proven
    // empty set.
    let missing_slot = r#"{"jsonrpc":"2.0","id":1,"result":{"value":[]}}"#;
    let outcome = outcome_body(missing_slot);
    assert_eq!(outcome.result_class, ScanAccountsResultClass::Failed);
    assert_eq!(outcome.stop_reason, Some(StopReason::SourceFailed));
    assert_eq!(outcome.context_slot, None);
    assert!(outcome.accounts.is_empty());
}

#[test]
fn captured_account_info_replays_found_and_missing_answers() {
    let transport = ScriptedTransport::ok(ACCOUNT_INFO_FOUND);
    let outcome = run(&base_request(account_info_query()), &transport);
    assert_eq!(outcome.result_class, RpcResultClass::Complete);
    assert_eq!(outcome.outcome.context_slot, Some(Slot(77)));
    assert_eq!(
        outcome.outcome.accounts,
        vec![ChainAccount {
            address: AccountId::new(ACCOUNT_A),
            owner: AccountId::new(PROGRAM_ID),
            data: vec![7, 8, 9],
            slot: Some(Slot(77)),
        }]
    );
    let sent = transport.only_request();
    let body: Value = serde_json::from_str(&sent.body).unwrap();
    assert_eq!(body["method"], "getAccountInfo");
    assert_eq!(body["params"][0], ACCOUNT_A);
    assert_eq!(body["params"][1]["encoding"], "base64");

    let transport = ScriptedTransport::ok(ACCOUNT_INFO_MISSING);
    let outcome = run(&base_request(account_info_query()), &transport);
    assert_eq!(outcome.result_class, RpcResultClass::Complete);
    assert_eq!(outcome.outcome.context_slot, Some(Slot(77)));
    assert!(outcome.outcome.accounts.is_empty());
    assert_eq!(outcome.outcome.stop_reason, None);
}

#[test]
fn transport_faults_inject_timeout_and_connection_failure() {
    let transport = ScriptedTransport::new(Err(RpcTransportError::Timeout));
    let outcome = run_scan(&scan_request(None), &transport);
    assert_eq!(
        outcome.terminal,
        scan_accounts_flow::State::UnavailableTimeout
    );
    assert_eq!(
        outcome.result_class,
        ScanAccountsResultClass::UnavailableTimeout
    );
    assert_eq!(outcome.stop_reason, Some(StopReason::Timeout));
    assert_eq!(transport.calls(), 1);

    let transport = ScriptedTransport::new(Err(RpcTransportError::ConnectionFailed));
    let outcome = run_scan(&scan_request(None), &transport);
    assert_eq!(outcome.terminal, scan_accounts_flow::State::Failed);
    assert_eq!(outcome.result_class, ScanAccountsResultClass::Failed);
    assert_eq!(outcome.stop_reason, Some(StopReason::SourceFailed));
    assert_eq!(transport.calls(), 1);
}

#[test]
fn http_status_faults_inject_429_timeouts_rejections_and_server_failures() {
    let cases: &[(u16, ScanAccountsResultClass, StopReason)] = &[
        (
            429,
            ScanAccountsResultClass::StoppedByBudget,
            StopReason::LimitReached,
        ),
        (
            408,
            ScanAccountsResultClass::UnavailableTimeout,
            StopReason::Timeout,
        ),
        (
            504,
            ScanAccountsResultClass::UnavailableTimeout,
            StopReason::Timeout,
        ),
        (400, ScanAccountsResultClass::Refused, StopReason::Rejected),
        (403, ScanAccountsResultClass::Refused, StopReason::Rejected),
        (
            500,
            ScanAccountsResultClass::Failed,
            StopReason::SourceFailed,
        ),
        (
            503,
            ScanAccountsResultClass::Failed,
            StopReason::SourceFailed,
        ),
    ];
    for (status, class, stop) in cases {
        let transport = ScriptedTransport::status(*status, "{}");
        let outcome = run_scan(&scan_request(None), &transport);
        assert_eq!(outcome.result_class, *class, "status {status}");
        assert_eq!(outcome.stop_reason, Some(*stop), "status {status}");
        assert_eq!(transport.calls(), 1);
        assert!(outcome.accounts.is_empty());
    }
}

#[test]
fn jsonrpc_error_faults_classify_into_stop_reasons() {
    let cases: &[(&str, ScanAccountsResultClass, StopReason)] = &[
        (
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"Invalid params"}}"#,
            ScanAccountsResultClass::Refused,
            StopReason::Rejected,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"Method not found"}}"#,
            ScanAccountsResultClass::Unsupported,
            StopReason::Unsupported,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32005,"message":"limit exceeded"}}"#,
            ScanAccountsResultClass::StoppedByBudget,
            StopReason::LimitReached,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32002,"message":"filter not supported"}}"#,
            ScanAccountsResultClass::Refused,
            StopReason::Rejected,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32001,"message":"request timed out"}}"#,
            ScanAccountsResultClass::UnavailableTimeout,
            StopReason::Timeout,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"server error"}}"#,
            ScanAccountsResultClass::Failed,
            StopReason::SourceFailed,
        ),
    ];
    for (body, class, stop) in cases {
        let transport = ScriptedTransport::ok(body);
        let outcome = run_scan(&scan_request(None), &transport);
        assert_eq!(outcome.result_class, *class, "{body}");
        assert_eq!(outcome.stop_reason, Some(*stop), "{body}");
        assert_eq!(outcome.terminal, class.terminal_state(), "{body}");
        assert_eq!(transport.calls(), 1);
    }
}

#[test]
fn body_faults_inject_bad_json_bad_base64_and_bad_addresses() {
    let bad_json = ScriptedTransport::ok("{not json");
    let outcome = run_scan(&scan_request(None), &bad_json);
    assert_eq!(outcome.result_class, ScanAccountsResultClass::Failed);
    assert_eq!(outcome.stop_reason, Some(StopReason::SourceFailed));

    let bad_base64 = ScriptedTransport::ok(
        r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[{"pubkey":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","account":{"owner":"KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD","lamports":1,"executable":false,"data":["!!!not-base64!!!","base64"]}}]}}"#,
    );
    let outcome = run_scan(&scan_request(None), &bad_base64);
    assert_eq!(outcome.result_class, ScanAccountsResultClass::Failed);
    assert_eq!(outcome.stop_reason, Some(StopReason::SourceFailed));
    assert!(outcome.accounts.is_empty());

    let bad_owner = ScriptedTransport::ok(
        r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[{"pubkey":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","account":{"owner":"O0Il","lamports":1,"executable":false,"data":["AQ==","base64"]}}]}}"#,
    );
    let outcome = run_scan(&scan_request(None), &bad_owner);
    assert_eq!(outcome.result_class, ScanAccountsResultClass::Failed);
    assert_eq!(outcome.stop_reason, Some(StopReason::SourceFailed));
}

#[test]
fn provider_truncation_never_becomes_a_complete_empty_set() {
    let transport = ScriptedTransport::ok(PROGRAM_ACCOUNTS_TRUNCATED_EMPTY);
    let outcome = run_scan(&scan_request(None), &transport);
    assert_eq!(
        outcome.result_class,
        ScanAccountsResultClass::StoppedByBudget
    );
    assert_eq!(outcome.terminal, scan_accounts_flow::State::StoppedByBudget);
    assert_eq!(outcome.stop_reason, Some(StopReason::LimitReached));
    assert_eq!(outcome.context_slot, Some(Slot(4242)));
    assert!(outcome.accounts.is_empty());

    // Truncated page with accounts keeps the partial accounts and stops.
    let truncated_with_account = r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":4242},"value":[{"pubkey":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","account":{"owner":"KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD","lamports":1,"executable":false,"data":["AQID","base64"]}}],"truncated":true}}"#;
    let outcome = outcome_body(truncated_with_account);
    assert_eq!(
        outcome.result_class,
        ScanAccountsResultClass::StoppedByBudget
    );
    assert_eq!(outcome.stop_reason, Some(StopReason::LimitReached));
    assert_eq!(outcome.accounts.len(), 1);

    let interrupted = r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":4242},"value":[],"interrupted":true}}"#;
    let outcome = outcome_body(interrupted);
    assert_eq!(outcome.result_class, ScanAccountsResultClass::Failed);
    assert_eq!(outcome.stop_reason, Some(StopReason::PaginationInterrupted));
}

#[test]
fn missing_context_slot_is_a_gap_even_when_accounts_decoded() {
    let no_slot_with_account = r#"{"jsonrpc":"2.0","id":1,"result":{"context":{},"value":[{"pubkey":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","account":{"owner":"KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD","lamports":1,"executable":false,"data":["AQID","base64"]}}]}}"#;
    let outcome = outcome_body(no_slot_with_account);
    assert_eq!(outcome.result_class, ScanAccountsResultClass::Failed);
    assert_eq!(outcome.stop_reason, Some(StopReason::SourceFailed));
    assert_eq!(outcome.context_slot, None);
    assert_eq!(outcome.accounts.len(), 1);
    assert_eq!(outcome.accounts[0].slot, None);

    let array_without_context = r#"{"jsonrpc":"2.0","id":1,"result":[]}"#;
    let outcome = outcome_body(array_without_context);
    assert_eq!(outcome.result_class, ScanAccountsResultClass::Failed);
    assert_eq!(outcome.stop_reason, Some(StopReason::SourceFailed));
    assert!(!matches!(
        outcome.result_class,
        ScanAccountsResultClass::Complete
    ));
}

#[test]
fn duplicate_cursor_is_detected_and_reported_without_waiting() {
    let repeated = r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":10},"value":[],"nextCursor":"page-1"}}"#;
    let transport = ScriptedTransport::ok(repeated);
    let outcome = run_scan(&scan_request(Some("page-1")), &transport);
    assert_eq!(
        outcome.result_class,
        ScanAccountsResultClass::StoppedDuplicateCursor
    );
    assert_eq!(
        outcome.terminal,
        scan_accounts_flow::State::StoppedDuplicateCursor
    );
    assert_eq!(outcome.stop_reason, Some(StopReason::DuplicateCursor));
    assert_eq!(outcome.next_cursor.as_deref(), Some("page-1"));
    let sent = transport.only_request();
    let body: Value = serde_json::from_str(&sent.body).unwrap();
    assert_eq!(body["params"][1]["cursor"], "page-1");

    let empty_cursor =
        r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":10},"value":[],"nextCursor":""}}"#;
    let transport = ScriptedTransport::ok(empty_cursor);
    let outcome = run_scan(&scan_request(Some("page-1")), &transport);
    assert_eq!(
        outcome.result_class,
        ScanAccountsResultClass::StoppedDuplicateCursor
    );
    assert_eq!(outcome.stop_reason, Some(StopReason::DuplicateCursor));

    let next_page = r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":10},"value":[],"nextCursor":"page-3"}}"#;
    let transport = ScriptedTransport::ok(next_page);
    let outcome = run_scan(&scan_request(Some("page-2")), &transport);
    assert_eq!(outcome.result_class, ScanAccountsResultClass::Complete);
    assert_eq!(outcome.stop_reason, None);
    assert_eq!(outcome.next_cursor.as_deref(), Some("page-3"));
}

#[test]
fn unsupported_network_and_invalid_params_stop_before_transport() {
    let mut devnet = scan_request(None);
    devnet.url = "https://api.devnet.solana.com".to_string();
    let transport = ScriptedTransport::ok(PROGRAM_ACCOUNTS_PAGE);
    let outcome = run_scan(&devnet, &transport);
    assert_eq!(outcome.result_class, ScanAccountsResultClass::Unsupported);
    assert_eq!(outcome.terminal, scan_accounts_flow::State::Unsupported);
    assert_eq!(outcome.stop_reason, Some(StopReason::Unsupported));
    assert_eq!(transport.calls(), 0);

    let mut testnet = scan_request(None);
    testnet.url = "https://api.testnet.solana.com".to_string();
    let outcome = run_scan(&testnet, &transport);
    assert_eq!(outcome.result_class, ScanAccountsResultClass::Unsupported);
    assert_eq!(transport.calls(), 0);

    let bad_address = RpcCallRequest {
        url: MAINNET_URL.to_string(),
        query: RpcQuery::AccountInfo {
            address: AccountId::new("0OIl"),
        },
    };
    let outcome = run(&bad_address, &transport);
    assert_eq!(outcome.result_class, RpcResultClass::Refused);
    assert_eq!(outcome.outcome.stop_reason, Some(StopReason::Rejected));
    assert_eq!(transport.calls(), 0);
}

#[test]
fn every_invocation_issues_exactly_one_transport_call() {
    let cases = [
        PROGRAM_ACCOUNTS_PAGE,
        PROGRAM_ACCOUNTS_EMPTY_COMPLETE,
        PROGRAM_ACCOUNTS_TRUNCATED_EMPTY,
        r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"Invalid params"}}"#,
        "{not json",
    ];
    for body in cases {
        let transport = ScriptedTransport::ok(body);
        let _ = run_scan(&scan_request(None), &transport);
        assert_eq!(transport.calls(), 1, "{body}");
    }
    // Retryable-looking failure classes remain a single plugin observation:
    // the plugin never retries; the Host retry table owns that decision.
    for status in [408u16, 429, 500, 503, 504] {
        let transport = ScriptedTransport::status(status, "{}");
        let outcome = run_scan(&scan_request(None), &transport);
        assert_eq!(transport.calls(), 1, "status {status}");
        assert_ne!(outcome.result_class, ScanAccountsResultClass::Complete);
    }
    for error in [
        RpcTransportError::Timeout,
        RpcTransportError::ConnectionFailed,
    ] {
        let transport = ScriptedTransport::new(Err(error));
        let outcome = run_scan(&scan_request(None), &transport);
        assert_eq!(transport.calls(), 1, "{error:?}");
        assert_ne!(outcome.result_class, ScanAccountsResultClass::Complete);
    }
}
