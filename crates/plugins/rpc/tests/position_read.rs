//! Negative-first offline tests for the complete position read task and
//! single-endpoint isolation.

use std::cell::RefCell;
use std::collections::VecDeque;

use kamino_agent_data::contracts::StopReason;
use kamino_agent_data::shapes::{AccountId, Network, Slot, WalletAddress};
use kamino_agent_kernel::{MachineSpec, validate_machine};
use kamino_agent_plugin_rpc::{
    PositionReadEndpoint, PositionReadError, PositionReadOutcome, PositionReadRequest,
    PositionReadResultClass, PositionReadTask, RpcHttpRequest, RpcHttpResponse, RpcTransport,
    RpcTransportError, position_read_flow,
};
use serde_json::{Value, json};

const MAINNET_URL: &str = "https://rpc.position-test.invalid/rpc";
const KLEND_PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const MAINNET_GENESIS: &str = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";
const OWNER: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const ACCOUNT_A: &str = "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT";
const ACCOUNT_B: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const RESERVE: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";
const MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const OBLIGATION_DISCRIMINATOR: [u8; 8] = [168, 206, 141, 106, 88, 76, 172, 167];
const TRUNCATED_BODY: &str =
    r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":500},"value":[],"truncated":true}}"#;

#[derive(Clone)]
struct ScriptedTransport {
    responses: RefCell<VecDeque<Result<RpcHttpResponse, RpcTransportError>>>,
    requests: RefCell<Vec<RpcHttpRequest>>,
}

impl ScriptedTransport {
    fn new(
        responses: impl IntoIterator<Item = Result<RpcHttpResponse, RpcTransportError>>,
    ) -> Self {
        Self {
            responses: RefCell::new(responses.into_iter().collect()),
            requests: RefCell::new(Vec::new()),
        }
    }

    fn ok_bodies(bodies: impl IntoIterator<Item = String>) -> Self {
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

impl RpcTransport for ScriptedTransport {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        self.requests.borrow_mut().push(request.clone());
        self.responses
            .borrow_mut()
            .pop_front()
            .unwrap_or_else(|| panic!("unexpected extra RPC request: {}", request.body))
    }
}

struct PanicTransport;

impl RpcTransport for PanicTransport {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        panic!("transport must not be called: {}", request.body)
    }
}

fn endpoint() -> PositionReadEndpoint {
    PositionReadEndpoint::parse(MAINNET_URL).unwrap()
}

fn request_with(
    network: Network,
    batch: Vec<AccountId>,
    min_context_slot: Option<Slot>,
) -> PositionReadRequest {
    PositionReadRequest::new(
        endpoint(),
        network,
        WalletAddress::parse(OWNER).unwrap(),
        AccountId::new(MARKET),
        batch,
        min_context_slot,
    )
    .unwrap()
}

fn request() -> PositionReadRequest {
    request_with(
        Network::MainnetBeta,
        vec![AccountId::new(RESERVE), AccountId::new(MINT)],
        None,
    )
}

fn run(
    responses: impl IntoIterator<Item = Result<RpcHttpResponse, RpcTransportError>>,
    request: &PositionReadRequest,
) -> PositionReadOutcome {
    let transport = ScriptedTransport::new(responses);
    let outcome = PositionReadTask::new(&transport).run(request);
    let calls = transport.calls();
    assert!(
        calls.iter().all(|call| call.url == MAINNET_URL),
        "every request must use the single selected endpoint: {calls:?}"
    );
    assert_eq!(outcome.terminal, outcome.result_class.terminal_state());
    if outcome.result_class != PositionReadResultClass::Complete {
        assert!(outcome.scanned_accounts.is_empty());
        assert!(outcome.batch_accounts.is_empty());
        assert!(outcome.error.is_some());
        assert!(outcome.stop_reason.is_some());
    }
    outcome
}

fn run_bodies(
    bodies: impl IntoIterator<Item = String>,
    request: &PositionReadRequest,
) -> PositionReadOutcome {
    run(
        bodies
            .into_iter()
            .map(|body| Ok(RpcHttpResponse { status: 200, body })),
        request,
    )
}

fn genesis_body() -> String {
    json!({"jsonrpc": "2.0", "id": 1, "result": MAINNET_GENESIS}).to_string()
}

fn pubkey_bytes(text: &str) -> [u8; 32] {
    WalletAddress::parse(text).unwrap().bytes()
}

fn obligation_data(market: &str, owner: &str) -> Vec<u8> {
    let mut data = vec![0u8; 160];
    data[..8].copy_from_slice(&OBLIGATION_DISCRIMINATOR);
    data[32..64].copy_from_slice(&pubkey_bytes(market));
    data[64..96].copy_from_slice(&pubkey_bytes(owner));
    data
}

fn account_json(pubkey: &str, owner: &str, lamports: u64, data: &[u8]) -> Value {
    json!({
        "pubkey": pubkey,
        "account": {
            "owner": owner,
            "lamports": lamports,
            "data": [encode_base64(data), "base64"],
            "executable": false,
            "rentEpoch": 0,
        }
    })
}

fn scan_body(slot: u64, accounts: Vec<Value>, next_cursor: Option<&str>) -> String {
    let mut result = json!({
        "context": {"slot": slot},
        "value": accounts,
    });
    if let Some(cursor) = next_cursor {
        result["nextCursor"] = json!(cursor);
    }
    json!({"jsonrpc": "2.0", "id": 1, "result": result}).to_string()
}

fn scan_body_with_flags(slot: u64, key: &str, value: bool) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": {
            "context": {"slot": slot},
            "value": [],
            key: value,
        }
    })
    .to_string()
}

fn batch_account_json(owner: &str, lamports: u64, data: &[u8]) -> Value {
    json!({
        "owner": owner,
        "lamports": lamports,
        "data": [encode_base64(data), "base64"],
        "executable": false,
        "rentEpoch": 0,
    })
}

fn batch_body_with_slot(slot: Option<u64>, values: Vec<Value>) -> String {
    let mut result = json!({"value": values});
    if let Some(slot) = slot {
        result["context"] = json!({"slot": slot});
    }
    json!({"jsonrpc": "2.0", "id": 1, "result": result}).to_string()
}

fn http(status: u16, body: &str) -> Result<RpcHttpResponse, RpcTransportError> {
    Ok(RpcHttpResponse {
        status,
        body: body.to_string(),
    })
}

fn response_body(request: &RpcHttpRequest) -> Value {
    serde_json::from_str(&request.body).unwrap()
}

fn encode_base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut index = 0;
    while index < bytes.len() {
        let remaining = bytes.len() - index;
        let b0 = bytes[index];
        let b1 = if remaining > 1 { bytes[index + 1] } else { 0 };
        let b2 = if remaining > 2 { bytes[index + 2] } else { 0 };
        out.push(ALPHABET[(b0 >> 2) as usize] as char);
        out.push(ALPHABET[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if remaining > 1 {
            out.push(ALPHABET[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if remaining > 2 {
            out.push(ALPHABET[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        index += 3;
    }
    out
}

// ------------------------- negative cases first -------------------------

#[test]
fn invalid_urls_and_networks_are_rejected_before_any_transport_call() {
    let invalid = [
        "",
        "   ",
        "ftp://api.mainnet-beta.solana.com",
        "https://user:pass@rpc.example/rpc",
        "https://rpc.example/rpc#fragment",
        "https://api.devnet.solana.com",
        "https://api.testnet.solana.com",
        "https://rpc.example/rpc?cluster=devnet",
        "https:///rpc",
        "https://rpc.example:0/rpc",
        "https://rpc.example:99999/rpc",
        "https://rpc.example/r pc",
        "https://rpc.example\\rpc",
        "not-a-url",
    ];
    for raw in invalid {
        assert_eq!(
            PositionReadEndpoint::parse(raw),
            Err(PositionReadError::InvalidRpcUrl),
            "raw={raw:?}"
        );
    }
    let valid = PositionReadEndpoint::parse("  https://rpc.example:8443/rpc?key=secret  ").unwrap();
    assert_eq!(valid.as_str(), "https://rpc.example:8443/rpc?key=secret");
    let debug = format!("{valid:?}");
    assert!(debug.contains("<redacted>"));
    assert!(!debug.contains("secret"));

    for network in [Network::Devnet, Network::Testnet] {
        let request = request_with(network, vec![AccountId::new(RESERVE)], None);
        let transport = PanicTransport;
        let outcome = PositionReadTask::new(&transport).run(&request);
        assert_eq!(outcome.result_class, PositionReadResultClass::Unsupported);
        assert_eq!(outcome.error, Some(PositionReadError::UnsupportedNetwork));
        assert_eq!(outcome.stop_reason, Some(StopReason::Unsupported));
    }
}

#[test]
fn structurally_invalid_requests_are_refused_without_io() {
    let cases: Vec<(AccountId, Vec<AccountId>)> = vec![
        (
            AccountId::new("not-base58-0OIl"),
            vec![AccountId::new(RESERVE)],
        ),
        (AccountId::new(MARKET), Vec::new()),
        (
            AccountId::new(MARKET),
            vec![AccountId::new(RESERVE), AccountId::new(RESERVE)],
        ),
        (
            AccountId::new(MARKET),
            vec![AccountId::new(TEST_INVALID_ADDRESS)],
        ),
    ];
    for (market, batch) in cases {
        assert_eq!(
            PositionReadRequest::new(
                endpoint(),
                Network::MainnetBeta,
                WalletAddress::parse(OWNER).unwrap(),
                market,
                batch,
                None,
            ),
            Err(PositionReadError::InvalidRequest)
        );
    }
}

const TEST_INVALID_ADDRESS: &str = "0OIl";

#[test]
fn genesis_mismatch_and_malformed_genesis_never_start_the_scan() {
    let mismatch = run_bodies(
        [json!({"jsonrpc": "2.0", "id": 1, "result": OWNER}).to_string()],
        &request(),
    );
    assert_eq!(mismatch.result_class, PositionReadResultClass::Unsupported);
    assert_eq!(mismatch.error, Some(PositionReadError::NetworkMismatch));
    assert_eq!(mismatch.stop_reason, Some(StopReason::Unsupported));
    assert_eq!(mismatch.genesis_hash, Some(AccountId::new(OWNER)));

    let malformed = run_bodies(
        [json!({"jsonrpc": "2.0", "id": 1, "result": 7}).to_string()],
        &request(),
    );
    assert_eq!(malformed.result_class, PositionReadResultClass::Failed);
    assert_eq!(malformed.error, Some(PositionReadError::GenesisHashInvalid));
    assert_eq!(malformed.terminal, position_read_flow::State::Failed);
}

#[test]
fn interrupted_and_truncated_scans_are_never_treated_as_empty_sets() {
    let interrupted = run_bodies(
        [
            genesis_body(),
            scan_body_with_flags(500, "interrupted", true),
        ],
        &request(),
    );
    assert_eq!(interrupted.result_class, PositionReadResultClass::Failed);
    assert_eq!(
        interrupted.error,
        Some(PositionReadError::PaginationInterrupted)
    );
    assert_eq!(
        interrupted.stop_reason,
        Some(StopReason::PaginationInterrupted)
    );

    let pagination_interrupted = scan_body_with_flags(500, "paginationInterrupted", true);
    let outcome = run_bodies([genesis_body(), pagination_interrupted], &request());
    assert_eq!(
        outcome.error,
        Some(PositionReadError::PaginationInterrupted)
    );

    let truncated = run_bodies([genesis_body(), TRUNCATED_BODY.to_string()], &request());
    assert_eq!(
        truncated.result_class,
        PositionReadResultClass::StoppedByBudget
    );
    assert_eq!(truncated.error, Some(PositionReadError::PageLimitReached));
    assert_eq!(truncated.stop_reason, Some(StopReason::LimitReached));
}

#[test]
fn duplicate_and_empty_cursors_stop_without_requesting_another_page_or_batch() {
    let data = obligation_data(MARKET, OWNER);
    let page1 = scan_body(
        500,
        vec![account_json(ACCOUNT_A, KLEND_PROGRAM, 1, &data)],
        Some("page-2"),
    );
    let repeated = scan_body(500, vec![], Some("page-2"));
    let transport = ScriptedTransport::ok_bodies([genesis_body(), page1.clone(), repeated]);
    let outcome = PositionReadTask::new(&transport).run(&request());
    assert_eq!(
        outcome.result_class,
        PositionReadResultClass::StoppedDuplicateCursor
    );
    assert_eq!(outcome.error, Some(PositionReadError::DuplicateCursor));
    assert_eq!(outcome.stop_reason, Some(StopReason::DuplicateCursor));
    assert_eq!(transport.calls().len(), 3);
    assert_eq!(
        response_body(&transport.calls()[2])["params"][1]["cursor"],
        "page-2"
    );

    let empty_cursor = scan_body(500, vec![], Some(""));
    let transport = ScriptedTransport::ok_bodies([genesis_body(), empty_cursor]);
    let outcome = PositionReadTask::new(&transport).run(&request());
    assert_eq!(
        outcome.result_class,
        PositionReadResultClass::StoppedDuplicateCursor
    );
    assert_eq!(transport.calls().len(), 2);

    // Cycle back to an already-seen cursor after a third page.
    let page2 = scan_body(500, vec![], Some("page-3"));
    let page3 = scan_body(500, vec![], Some("page-2"));
    let transport = ScriptedTransport::ok_bodies([genesis_body(), page1, page2, page3]);
    let outcome = PositionReadTask::new(&transport).run(&request());
    assert_eq!(outcome.error, Some(PositionReadError::DuplicateCursor));
    assert_eq!(transport.calls().len(), 4);
}

#[test]
fn missing_wrong_and_low_context_slots_are_rejected() {
    let missing = run_bodies(
        [
            genesis_body(),
            json!({"jsonrpc":"2.0","id":1,"result":{"value":[]}}).to_string(),
        ],
        &request(),
    );
    assert_eq!(missing.result_class, PositionReadResultClass::Failed);
    assert_eq!(missing.error, Some(PositionReadError::SlotMissing));

    let mismatch = run_bodies(
        [
            genesis_body(),
            scan_body(500, vec![], Some("page-2")),
            scan_body(501, vec![], None),
        ],
        &request(),
    );
    assert_eq!(mismatch.error, Some(PositionReadError::SlotMismatch));
    assert_eq!(mismatch.context_slot, Some(Slot(500)));

    let below_floor = run_bodies(
        [genesis_body(), scan_body(400, vec![], None)],
        &request_with(
            Network::MainnetBeta,
            vec![AccountId::new(RESERVE)],
            Some(Slot(450)),
        ),
    );
    assert_eq!(below_floor.error, Some(PositionReadError::SlotBelowFloor));
    assert_eq!(below_floor.context_slot, Some(Slot(400)));
}

#[test]
fn each_scanned_account_is_verified_for_owner_discriminator_market_and_owner_field() {
    let mut bad_discriminator = obligation_data(MARKET, OWNER);
    bad_discriminator[0] ^= 0x01;
    let mut bad_market = obligation_data(MARKET, OWNER);
    bad_market[32..64].copy_from_slice(&pubkey_bytes(OWNER));
    let mut bad_owner = obligation_data(MARKET, OWNER);
    bad_owner[64..96].copy_from_slice(&pubkey_bytes(MARKET));
    let cases = vec![
        account_json(ACCOUNT_A, ACCOUNT_B, 1, &obligation_data(MARKET, OWNER)),
        account_json(ACCOUNT_A, KLEND_PROGRAM, 1, &bad_discriminator),
        account_json(ACCOUNT_A, KLEND_PROGRAM, 1, &bad_market),
        account_json(ACCOUNT_A, KLEND_PROGRAM, 1, &bad_owner),
        account_json(ACCOUNT_A, KLEND_PROGRAM, 1, &[0u8; 32]),
    ];
    for account in cases {
        let body = scan_body(500, vec![account], None);
        let transport = ScriptedTransport::ok_bodies([genesis_body(), body]);
        let outcome = PositionReadTask::new(&transport).run(&request());
        assert_eq!(outcome.result_class, PositionReadResultClass::Failed);
        assert_eq!(outcome.error, Some(PositionReadError::AccountMismatch));
        assert_eq!(
            transport.calls().len(),
            2,
            "batch must not be requested after a bad scan account"
        );
    }

    // A duplicate account address across pages is rejected rather than merged.
    let data = obligation_data(MARKET, OWNER);
    let page1 = scan_body(
        500,
        vec![account_json(ACCOUNT_A, KLEND_PROGRAM, 1, &data)],
        Some("page-2"),
    );
    let page2 = scan_body(
        500,
        vec![account_json(ACCOUNT_A, KLEND_PROGRAM, 1, &data)],
        None,
    );
    let transport = ScriptedTransport::ok_bodies([genesis_body(), page1, page2]);
    let outcome = PositionReadTask::new(&transport).run(&request());
    assert_eq!(outcome.error, Some(PositionReadError::DuplicateAccount));
    assert_eq!(transport.calls().len(), 3);
}

#[test]
fn malformed_scan_accounts_reject_without_partial_success() {
    let valid_data = obligation_data(MARKET, OWNER);
    let malformed_accounts = vec![
        json!({"pubkey": "0OIl", "account": {"owner": KLEND_PROGRAM, "lamports": 1, "data": [encode_base64(&valid_data), "base64"]}}),
        json!({"pubkey": ACCOUNT_A, "account": {"owner": KLEND_PROGRAM, "lamports": 1, "data": ["!!!not-base64!!!", "base64"]}}),
        json!({"pubkey": ACCOUNT_A, "account": {"owner": KLEND_PROGRAM, "data": [encode_base64(&valid_data), "base64"]}}),
        json!({"pubkey": ACCOUNT_A, "account": {"owner": "0OIl", "lamports": 1, "data": [encode_base64(&valid_data), "base64"]}}),
        json!({"pubkey": ACCOUNT_A, "account": {"owner": KLEND_PROGRAM, "lamports": 1, "data": [encode_base64(&valid_data), "base58"]}}),
    ];
    for account in malformed_accounts {
        let body = scan_body(500, vec![account], None);
        let outcome = run_bodies([genesis_body(), body], &request());
        assert_eq!(outcome.result_class, PositionReadResultClass::Failed);
        assert_eq!(outcome.error, Some(PositionReadError::MalformedResponse));
    }
}

#[test]
fn batch_context_slot_shape_and_account_validation_reject_inconsistent_batches() {
    let scan_ok = scan_body(500, vec![], None);
    let cases = vec![
        (
            batch_body_with_slot(None, vec![Value::Null, Value::Null]),
            PositionReadError::SlotMissing,
        ),
        (
            batch_body_with_slot(Some(501), vec![Value::Null, Value::Null]),
            PositionReadError::SlotMismatch,
        ),
        (
            batch_body_with_slot(Some(499), vec![Value::Null, Value::Null]),
            PositionReadError::SlotMismatch,
        ),
        (
            batch_body_with_slot(Some(500), vec![Value::Null]),
            PositionReadError::AccountMismatch,
        ),
        (
            batch_body_with_slot(
                Some(500),
                vec![
                    json!({"owner": KLEND_PROGRAM, "lamports": 1, "data": ["!!!!", "base64"]}),
                    Value::Null,
                ],
            ),
            PositionReadError::MalformedResponse,
        ),
        (
            batch_body_with_slot(
                Some(500),
                vec![
                    json!({"owner": KLEND_PROGRAM, "lamports": 1, "data": [encode_base64(&[1, 2]), "base64"]}),
                    json!({"lamports": 1, "data": ["AQ==", "base64"]}),
                ],
            ),
            PositionReadError::MalformedResponse,
        ),
    ];
    for (batch_body, expected_error) in cases {
        let transport = ScriptedTransport::ok_bodies([genesis_body(), scan_ok.clone(), batch_body]);
        let outcome = PositionReadTask::new(&transport).run(&request());
        assert_eq!(outcome.result_class, PositionReadResultClass::Failed);
        assert_eq!(outcome.error, Some(expected_error));
        assert!(outcome.batch_accounts.is_empty());
        assert_eq!(transport.calls().len(), 3);
    }
}

#[test]
fn transport_http_redirect_and_jsonrpc_faults_keep_their_result_classes() {
    let cases: Vec<(
        Result<RpcHttpResponse, RpcTransportError>,
        PositionReadResultClass,
        PositionReadError,
        StopReason,
    )> = vec![
        (
            Err(RpcTransportError::Timeout),
            PositionReadResultClass::UnavailableTimeout,
            PositionReadError::TransportTimeout,
            StopReason::Timeout,
        ),
        (
            Err(RpcTransportError::ConnectionFailed),
            PositionReadResultClass::Failed,
            PositionReadError::TransportFailed,
            StopReason::SourceFailed,
        ),
        (
            http(302, "{}"),
            PositionReadResultClass::Refused,
            PositionReadError::Redirected,
            StopReason::Rejected,
        ),
        (
            http(301, "{}"),
            PositionReadResultClass::Refused,
            PositionReadError::Redirected,
            StopReason::Rejected,
        ),
        (
            http(429, "{}"),
            PositionReadResultClass::StoppedByBudget,
            PositionReadError::RateLimited,
            StopReason::LimitReached,
        ),
        (
            http(408, "{}"),
            PositionReadResultClass::UnavailableTimeout,
            PositionReadError::TransportTimeout,
            StopReason::Timeout,
        ),
        (
            http(504, "{}"),
            PositionReadResultClass::UnavailableTimeout,
            PositionReadError::TransportTimeout,
            StopReason::Timeout,
        ),
        (
            http(400, "{}"),
            PositionReadResultClass::Refused,
            PositionReadError::HttpRejected,
            StopReason::Rejected,
        ),
        (
            http(503, "{}"),
            PositionReadResultClass::Failed,
            PositionReadError::ServerFailed,
            StopReason::SourceFailed,
        ),
        (
            http(
                200,
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"Invalid params"}}"#,
            ),
            PositionReadResultClass::Refused,
            PositionReadError::JsonRpcRejected,
            StopReason::Rejected,
        ),
        (
            http(
                200,
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"Method not found"}}"#,
            ),
            PositionReadResultClass::Unsupported,
            PositionReadError::UnsupportedMethod,
            StopReason::Unsupported,
        ),
        (
            http(
                200,
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32005,"message":"rate limit exceeded"}}"#,
            ),
            PositionReadResultClass::StoppedByBudget,
            PositionReadError::RateLimited,
            StopReason::LimitReached,
        ),
        (
            http(
                200,
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-1,"message":"pagination interrupted"}}"#,
            ),
            PositionReadResultClass::Failed,
            PositionReadError::PaginationInterrupted,
            StopReason::PaginationInterrupted,
        ),
        (
            http(
                200,
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-1,"message":"request timed out"}}"#,
            ),
            PositionReadResultClass::UnavailableTimeout,
            PositionReadError::TransportTimeout,
            StopReason::Timeout,
        ),
        (
            http(
                200,
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-1,"message":"maximum results exceeded"}}"#,
            ),
            PositionReadResultClass::StoppedByBudget,
            PositionReadError::PageLimitReached,
            StopReason::LimitReached,
        ),
        (
            http(
                200,
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-1,"message":"something else"}}"#,
            ),
            PositionReadResultClass::Failed,
            PositionReadError::ServerFailed,
            StopReason::SourceFailed,
        ),
        (
            http(
                200,
                r#"{"jsonrpc":"2.0","id":1,"result":"x","error":{"code":-32602,"message":"Invalid params"}}"#,
            ),
            PositionReadResultClass::Failed,
            PositionReadError::MalformedResponse,
            StopReason::SourceFailed,
        ),
    ];
    for (response, class, error, stop) in cases {
        let transport = ScriptedTransport::new([response]);
        let outcome = PositionReadTask::new(&transport).run(&request());
        assert_eq!(outcome.result_class, class, "{error:?}");
        assert_eq!(outcome.error, Some(error));
        assert_eq!(outcome.stop_reason, Some(stop));
        assert_eq!(transport.calls().len(), 1);
    }
}

#[test]
fn page_limit_is_bounded_and_stops_without_batch() {
    let mut bodies = vec![genesis_body()];
    for index in 1..=256u32 {
        bodies.push(scan_body(500, vec![], Some(&format!("page-{}", index + 1))));
    }
    let transport = ScriptedTransport::ok_bodies(bodies);
    let outcome = PositionReadTask::new(&transport).run(&request());
    assert_eq!(
        outcome.result_class,
        PositionReadResultClass::StoppedByBudget
    );
    assert_eq!(outcome.error, Some(PositionReadError::PageLimitReached));
    assert_eq!(transport.calls().len(), 257);
}

// ------------------------- positive evidence -------------------------

#[test]
fn complete_read_sends_exact_filters_context_floor_and_returns_scanned_and_batch_accounts() {
    let scan_data = obligation_data(MARKET, OWNER);
    let batch_data = vec![7, 8, 9];
    let transport = ScriptedTransport::ok_bodies([
        genesis_body(),
        scan_body(
            500,
            vec![account_json(ACCOUNT_A, KLEND_PROGRAM, 11, &scan_data)],
            Some("page-2"),
        ),
        scan_body(
            500,
            vec![account_json(ACCOUNT_B, KLEND_PROGRAM, 22, &scan_data)],
            None,
        ),
        batch_body_with_slot(
            Some(500),
            vec![
                batch_account_json(KLEND_PROGRAM, 33, &batch_data),
                Value::Null,
            ],
        ),
    ]);
    let request = request_with(
        Network::MainnetBeta,
        vec![AccountId::new(RESERVE), AccountId::new(MINT)],
        Some(Slot(450)),
    );
    let outcome = PositionReadTask::new(&transport).run(&request);

    assert_eq!(outcome.terminal, position_read_flow::State::Complete);
    assert_eq!(outcome.result_class, PositionReadResultClass::Complete);
    assert_eq!(outcome.context_slot, Some(Slot(500)));
    assert_eq!(outcome.min_context_slot, Some(Slot(500)));
    assert_eq!(outcome.genesis_hash, Some(AccountId::new(MAINNET_GENESIS)));
    assert_eq!(outcome.scan_pages, 2);
    assert_eq!(outcome.stop_reason, None);
    assert_eq!(outcome.error, None);
    assert_eq!(outcome.scanned_accounts.len(), 2);
    assert_eq!(
        outcome.scanned_accounts[0].address,
        AccountId::new(ACCOUNT_A)
    );
    assert_eq!(
        outcome.scanned_accounts[0].owner,
        AccountId::new(KLEND_PROGRAM)
    );
    assert_eq!(outcome.scanned_accounts[0].lamports, 11);
    assert_eq!(outcome.scanned_accounts[0].data, scan_data);
    assert_eq!(outcome.scanned_accounts[0].slot, Some(Slot(500)));
    assert_eq!(
        outcome.scanned_accounts[1].address,
        AccountId::new(ACCOUNT_B)
    );

    assert_eq!(outcome.batch_accounts.len(), 2);
    assert_eq!(outcome.batch_accounts[0].address, AccountId::new(RESERVE));
    let reserve = outcome.batch_accounts[0].account.as_ref().unwrap();
    assert_eq!(reserve.address, AccountId::new(RESERVE));
    assert_eq!(reserve.owner, AccountId::new(KLEND_PROGRAM));
    assert_eq!(reserve.lamports, 33);
    assert_eq!(reserve.data, batch_data);
    assert_eq!(reserve.slot, Some(Slot(500)));
    assert_eq!(outcome.batch_accounts[1].address, AccountId::new(MINT));
    assert!(outcome.batch_accounts[1].account.is_none());

    let calls = transport.calls();
    assert_eq!(calls.len(), 4);
    assert!(calls.iter().all(|call| call.url == MAINNET_URL));

    let genesis = response_body(&calls[0]);
    assert_eq!(genesis["method"], "getGenesisHash");
    assert_eq!(genesis["params"], json!([]));

    let first = response_body(&calls[1]);
    assert_eq!(first["method"], "getProgramAccounts");
    assert_eq!(first["params"][0], KLEND_PROGRAM);
    let config = &first["params"][1];
    assert_eq!(config["encoding"], "base64");
    assert_eq!(config["withContext"], true);
    assert_eq!(config["commitment"], "confirmed");
    assert_eq!(config["minContextSlot"], 450);
    assert!(config.get("cursor").is_none());
    let filters = config["filters"].as_array().unwrap();
    assert_eq!(filters.len(), 3);
    assert_eq!(filters[0]["memcmp"]["offset"], 0);
    assert_eq!(
        filters[0]["memcmp"]["bytes"],
        encode_base64(&OBLIGATION_DISCRIMINATOR)
    );
    assert_eq!(filters[1]["memcmp"]["offset"], 32);
    assert_eq!(
        filters[1]["memcmp"]["bytes"],
        encode_base64(&pubkey_bytes(MARKET))
    );
    assert_eq!(filters[2]["memcmp"]["offset"], 64);
    assert_eq!(
        filters[2]["memcmp"]["bytes"],
        encode_base64(&pubkey_bytes(OWNER))
    );
    for filter in filters {
        assert_eq!(filter["memcmp"]["encoding"], "base64");
    }

    let second = response_body(&calls[2]);
    assert_eq!(second["method"], "getProgramAccounts");
    assert_eq!(second["params"][1]["cursor"], "page-2");
    assert_eq!(second["params"][1]["minContextSlot"], 450);
    assert_eq!(second["params"][1]["filters"], config["filters"]);

    let batch = response_body(&calls[3]);
    assert_eq!(batch["method"], "getMultipleAccounts");
    assert_eq!(batch["params"][0], json!([RESERVE, MINT]));
    assert_eq!(batch["params"][1]["encoding"], "base64");
    assert_eq!(batch["params"][1]["commitment"], "confirmed");
    assert_eq!(batch["params"][1]["minContextSlot"], 500);
    assert!(batch["params"][1].get("cursor").is_none());
}

#[test]
fn read_machine_is_valid_and_every_result_class_maps_to_its_terminal() {
    let spec: &MachineSpec = &position_read_flow::SPEC;
    validate_machine(spec).unwrap();
    let classes = [
        PositionReadResultClass::Complete,
        PositionReadResultClass::UnavailableTimeout,
        PositionReadResultClass::Refused,
        PositionReadResultClass::StoppedByBudget,
        PositionReadResultClass::StoppedDuplicateCursor,
        PositionReadResultClass::Failed,
        PositionReadResultClass::Unsupported,
    ];
    for class in classes {
        let terminal = class.terminal_state();
        assert_eq!(
            PositionReadResultClass::from_terminal(terminal),
            Some(class)
        );
    }
    for open in [
        position_read_flow::State::Accepted,
        position_read_flow::State::EndpointCheck,
        position_read_flow::State::NetworkCheck,
        position_read_flow::State::Scanning,
        position_read_flow::State::Batching,
        position_read_flow::State::Finalizing,
    ] {
        assert_eq!(PositionReadResultClass::from_terminal(open), None);
    }
}
