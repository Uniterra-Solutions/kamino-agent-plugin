//! Negative-first offline tests for the complete position read task and
//! single-endpoint isolation.

use std::cell::RefCell;
use std::collections::VecDeque;

use serde_json::{Value, json};
use uniclaviger_data::contracts::StopReason;
use uniclaviger_data::position::{
    AccountDemand, MAX_ACCOUNT_DATA_BYTES, PositionBatchInput, ScanEvidence,
};
use uniclaviger_data::shapes::{AccountId, Network, Slot, WalletAddress};
use uniclaviger_kernel::{MachineSpec, validate_machine};
use uniclaviger_rpc::{
    PositionReadEndpoint, PositionReadError, PositionReadOutcome, PositionReadRequest,
    PositionReadResultClass, PositionReadTask, ReadBatchError, ReadBatchOutcome, ReadBatchRequest,
    ReadBatchResultClass, ReadBatchTask, RpcHttpRequest, RpcHttpResponse, RpcTransport,
    RpcTransportError, position_read_flow, read_batch_flow,
};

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
            batch_body_with_slot(Some(499), vec![Value::Null, Value::Null]),
            PositionReadError::SlotBelowFloor,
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
    assert!(
        spec.open.is_empty(),
        "position_read_flow must close open states"
    );
    for state in position_read_flow::State::ALL {
        if spec.terminal.contains(&state.name()) {
            continue;
        }
        for event in position_read_flow::Event::ALL {
            assert!(
                spec.transitions.iter().any(|transition| {
                    transition.from == state.name() && transition.event == event.name()
                }),
                "position_read_flow missing explicit cell ({}, {})",
                state.name(),
                event.name()
            );
        }
    }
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

// ------------------------- T22 slot, absence and packet evidence -------------------------

#[test]
fn batch_slot_may_equal_or_advance_past_scan_slot_and_preserves_real_s_f_b() {
    let data = obligation_data(MARKET, OWNER);
    let batch_data = vec![4, 5, 6];
    let cases = [
        (500u64, None, 500u64, 500u64),
        (500u64, Some(450u64), 501u64, 500u64),
        (485_888_222u64, None, 485_888_225u64, 485_888_222u64),
    ];
    for (scan_slot, caller_floor, batch_slot, expected_floor) in cases {
        let transport = ScriptedTransport::ok_bodies([
            genesis_body(),
            scan_body(
                scan_slot,
                vec![account_json(ACCOUNT_A, KLEND_PROGRAM, 11, &data)],
                Some("page-2"),
            ),
            scan_body(
                scan_slot,
                vec![account_json(ACCOUNT_B, KLEND_PROGRAM, 22, &data)],
                None,
            ),
            batch_body_with_slot(
                Some(batch_slot),
                vec![
                    batch_account_json(KLEND_PROGRAM, 33, &batch_data),
                    Value::Null,
                ],
            ),
        ]);
        let request = request_with(
            Network::MainnetBeta,
            vec![AccountId::new(RESERVE), AccountId::new(MINT)],
            caller_floor.map(Slot),
        );
        let outcome = PositionReadTask::new(&transport).run(&request);
        assert_eq!(
            outcome.result_class,
            PositionReadResultClass::Complete,
            "scan={scan_slot} batch={batch_slot} floor={caller_floor:?} error={:?}",
            outcome.error
        );
        // Real B, F and S are retained separately:
        // B on outcome.context_slot and batch entries, F on min_context_slot,
        // S on scanned entries and page evidence.
        assert_eq!(outcome.context_slot, Some(Slot(batch_slot)));
        assert_eq!(outcome.min_context_slot, Some(Slot(expected_floor)));
        assert_eq!(outcome.scan_pages, 2);
        assert_eq!(outcome.scanned_accounts.len(), 2);
        assert!(
            outcome
                .scanned_accounts
                .iter()
                .all(|account| account.slot == Some(Slot(scan_slot)))
        );
        let reserve = outcome.batch_accounts[0].account.as_ref().unwrap();
        assert_eq!(reserve.slot, Some(Slot(batch_slot)));
        assert_eq!(reserve.data, batch_data);
        assert!(outcome.batch_accounts[1].account.is_none());

        let calls = transport.calls();
        assert!(calls.iter().all(|call| call.url == MAINNET_URL));
        for page in [&calls[1], &calls[2]] {
            let body = response_body(page);
            assert_eq!(body["method"], "getProgramAccounts");
            assert_eq!(body["params"][1]["commitment"], "confirmed");
            if let Some(floor) = caller_floor {
                assert_eq!(body["params"][1]["minContextSlot"], floor);
            } else {
                assert!(body["params"][1].get("minContextSlot").is_none());
            }
        }
        let batch = response_body(&calls[3]);
        assert_eq!(batch["method"], "getMultipleAccounts");
        assert_eq!(batch["params"][1]["commitment"], "confirmed");
        assert_eq!(batch["params"][1]["minContextSlot"], expected_floor);
    }
}

#[test]
fn cross_page_scan_slot_change_is_still_rejected_before_batch() {
    let transport = ScriptedTransport::ok_bodies([
        genesis_body(),
        scan_body(500, vec![], Some("page-2")),
        scan_body(501, vec![], None),
    ]);
    let outcome = PositionReadTask::new(&transport).run(&request());
    assert_eq!(outcome.result_class, PositionReadResultClass::Failed);
    assert_eq!(outcome.error, Some(PositionReadError::SlotMismatch));
    assert_eq!(transport.calls().len(), 3, "batch must not be requested");
}

#[test]
fn batch_slot_below_floor_and_scan_slot_below_caller_floor_are_rejected() {
    let batch_low = run_bodies(
        [
            genesis_body(),
            scan_body(500, vec![], None),
            batch_body_with_slot(Some(499), vec![Value::Null, Value::Null]),
        ],
        &request(),
    );
    assert_eq!(batch_low.result_class, PositionReadResultClass::Failed);
    assert_eq!(batch_low.error, Some(PositionReadError::SlotBelowFloor));
    assert_eq!(batch_low.context_slot, Some(Slot(499)));
    assert_eq!(batch_low.stop_reason, Some(StopReason::SourceFailed));

    let batch_low_with_floor = run_bodies(
        [
            genesis_body(),
            scan_body(500, vec![], None),
            batch_body_with_slot(Some(550), vec![Value::Null, Value::Null]),
        ],
        &request_with(
            Network::MainnetBeta,
            vec![AccountId::new(RESERVE), AccountId::new(MINT)],
            Some(Slot(551)),
        ),
    );
    // Scan page 500 itself is below the caller floor 551, so it stops there.
    assert_eq!(
        batch_low_with_floor.error,
        Some(PositionReadError::SlotBelowFloor)
    );
    assert_eq!(batch_low_with_floor.context_slot, Some(Slot(500)));

    // Scan slot satisfies caller floor 450 but batch 499 is below max(450, 500).
    let transport = ScriptedTransport::ok_bodies([
        genesis_body(),
        scan_body(500, vec![], None),
        batch_body_with_slot(Some(499), vec![Value::Null, Value::Null]),
    ]);
    let request = request_with(
        Network::MainnetBeta,
        vec![AccountId::new(RESERVE), AccountId::new(MINT)],
        Some(Slot(450)),
    );
    let outcome = PositionReadTask::new(&transport).run(&request);
    assert_eq!(outcome.error, Some(PositionReadError::SlotBelowFloor));
    assert_eq!(
        response_body(&transport.calls()[2])["params"][1]["minContextSlot"],
        500
    );
}

#[test]
fn batch_length_mismatch_is_locatable_and_never_merged() {
    for values in [
        vec![Value::Null],
        vec![Value::Null, Value::Null, Value::Null],
        vec![],
    ] {
        let transport = ScriptedTransport::ok_bodies([
            genesis_body(),
            scan_body(500, vec![], None),
            batch_body_with_slot(Some(500), values),
        ]);
        let outcome = PositionReadTask::new(&transport).run(&request());
        assert_eq!(outcome.result_class, PositionReadResultClass::Failed);
        assert_eq!(outcome.error, Some(PositionReadError::AccountMismatch));
        assert_eq!(outcome.context_slot, Some(Slot(500)));
        assert!(outcome.batch_accounts.is_empty());
    }
}

#[test]
fn all_null_batch_is_complete_explicit_absence_and_distinct_from_no_response() {
    // Every requested address explicitly null at slot B is a complete read with
    // explicit absence entries, not an unread or failed response.
    let transport = ScriptedTransport::ok_bodies([
        genesis_body(),
        scan_body(500, vec![], None),
        batch_body_with_slot(Some(500), vec![Value::Null, Value::Null]),
    ]);
    let outcome = PositionReadTask::new(&transport).run(&request());
    assert_eq!(outcome.result_class, PositionReadResultClass::Complete);
    assert_eq!(outcome.context_slot, Some(Slot(500)));
    assert_eq!(outcome.batch_accounts.len(), 2);
    assert!(
        outcome
            .batch_accounts
            .iter()
            .all(|entry| entry.account.is_none())
    );
    assert_eq!(outcome.error, None);
    assert_eq!(outcome.stop_reason, None);

    // Missing/empty/null responses are failures and cannot look like all-null.
    let missing_cases = [
        r#"{"jsonrpc":"2.0","id":1}"#.to_string(),
        r#"{"jsonrpc":"2.0","id":1,"result":null}"#.to_string(),
        r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":500}}}"#.to_string(),
        String::new(),
    ];
    for body in missing_cases {
        let outcome = run_bodies(
            [genesis_body(), scan_body(500, vec![], None), body.clone()],
            &request(),
        );
        assert_eq!(
            outcome.result_class,
            PositionReadResultClass::Failed,
            "{body:?}"
        );
        assert_eq!(
            outcome.error,
            Some(PositionReadError::MalformedResponse),
            "{body:?}"
        );
        assert!(outcome.batch_accounts.is_empty());
    }

    // No response at transport level is a temporary unavailability class,
    // distinct from both all-null completion and malformed responses.
    let timeout = run(
        [
            http(200, &genesis_body()),
            http(200, &scan_body(500, vec![], None)),
            Err(RpcTransportError::Timeout),
        ],
        &request(),
    );
    assert_eq!(
        timeout.result_class,
        PositionReadResultClass::UnavailableTimeout
    );
    assert_eq!(timeout.error, Some(PositionReadError::TransportTimeout));
    assert_ne!(timeout.result_class, outcome.result_class);
}

#[test]
fn result_classes_distinguish_unavailable_incomplete_and_unsupported_configuration() {
    // Temporary unavailability.
    let unavailable = run([Err(RpcTransportError::Timeout)], &request());
    assert_eq!(
        unavailable.result_class,
        PositionReadResultClass::UnavailableTimeout
    );
    assert_eq!(unavailable.error, Some(PositionReadError::TransportTimeout));
    assert_eq!(unavailable.stop_reason, Some(StopReason::Timeout));

    // Integrity insufficiency: partial/corrupt observations never claim complete.
    let truncated = run_bodies([genesis_body(), TRUNCATED_BODY.to_string()], &request());
    assert_eq!(
        truncated.result_class,
        PositionReadResultClass::StoppedByBudget
    );
    assert_eq!(truncated.error, Some(PositionReadError::PageLimitReached));
    let duplicate = run_bodies(
        [
            genesis_body(),
            scan_body(500, vec![], Some("page-2")),
            scan_body(500, vec![], Some("page-2")),
        ],
        &request(),
    );
    assert_eq!(
        duplicate.result_class,
        PositionReadResultClass::StoppedDuplicateCursor
    );
    assert_eq!(duplicate.error, Some(PositionReadError::DuplicateCursor));
    let below = run_bodies(
        [genesis_body(), scan_body(499, vec![], None)],
        &request_with(
            Network::MainnetBeta,
            vec![AccountId::new(RESERVE), AccountId::new(MINT)],
            Some(Slot(500)),
        ),
    );
    assert_eq!(below.result_class, PositionReadResultClass::Failed);
    assert_eq!(below.error, Some(PositionReadError::SlotBelowFloor));

    // Unsupported configuration: network/genesis/method are Unsupported, not
    // temporary availability or incomplete snapshot failures.
    let unsupported_method = run_bodies(
        [
            genesis_body(),
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"Method not found"}}"#
                .to_string(),
        ],
        &request(),
    );
    assert_eq!(
        unsupported_method.result_class,
        PositionReadResultClass::Unsupported
    );
    assert_eq!(
        unsupported_method.error,
        Some(PositionReadError::UnsupportedMethod)
    );
    let wrong_genesis = run_bodies(
        [json!({"jsonrpc": "2.0", "id": 1, "result": OWNER}).to_string()],
        &request(),
    );
    assert_eq!(
        wrong_genesis.result_class,
        PositionReadResultClass::Unsupported
    );
    assert_eq!(
        wrong_genesis.error,
        Some(PositionReadError::NetworkMismatch)
    );
    let devnet_request = request_with(Network::Devnet, vec![AccountId::new(RESERVE)], None);
    let devnet = PositionReadTask::new(&PanicTransport).run(&devnet_request);
    assert_eq!(devnet.result_class, PositionReadResultClass::Unsupported);
    assert_eq!(devnet.error, Some(PositionReadError::UnsupportedNetwork));

    for outcome in [&truncated, &duplicate, &below] {
        assert_ne!(
            outcome.result_class,
            PositionReadResultClass::UnavailableTimeout
        );
        assert_ne!(outcome.result_class, PositionReadResultClass::Unsupported);
    }
}

#[test]
fn fixture_scenarios_cover_equal_advanced_and_below_floor_batch_slots() {
    let fixture: Value = serde_json::from_str(
        &std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../fixtures/rpc/position-script.json"
        ))
        .unwrap(),
    )
    .unwrap();
    let endpoint = PositionReadEndpoint::parse(fixture["endpoint"].as_str().unwrap()).unwrap();
    let genesis = fixture["genesisHash"].as_str().unwrap();
    let scenarios = fixture["positionReadScenarios"].as_array().unwrap();
    assert_eq!(scenarios.len(), 4);
    let data = obligation_data(MARKET, OWNER);
    for scenario in scenarios {
        let name = scenario["name"].as_str().unwrap();
        let scan_slots: Vec<u64> = scenario["scanPageSlots"]
            .as_array()
            .unwrap()
            .iter()
            .map(|slot| slot.as_u64().unwrap())
            .collect();
        let caller_floor = scenario["callerFloor"].as_u64();
        let batch_slot = scenario["batchSlot"].as_u64();
        let mut bodies = vec![json!({"jsonrpc":"2.0","id":1,"result":genesis}).to_string()];
        for (index, slot) in scan_slots.iter().enumerate() {
            let accounts = if index == 0 {
                vec![account_json(ACCOUNT_A, KLEND_PROGRAM, 1, &data)]
            } else {
                vec![]
            };
            let cursor = if index + 1 < scan_slots.len() {
                Some(format!("page-{}", index + 2))
            } else {
                None
            };
            bodies.push(scan_body(*slot, accounts, cursor.as_deref()));
        }
        if let Some(batch_slot) = batch_slot {
            bodies.push(batch_body_with_slot(Some(batch_slot), vec![Value::Null]));
        }
        let transport = ScriptedTransport::ok_bodies(bodies);
        let request = PositionReadRequest::new(
            endpoint.clone(),
            Network::MainnetBeta,
            WalletAddress::parse(OWNER).unwrap(),
            AccountId::new(MARKET),
            vec![AccountId::new(RESERVE)],
            caller_floor.map(Slot),
        )
        .unwrap();
        let outcome = PositionReadTask::new(&transport).run(&request);
        assert!(
            transport
                .calls()
                .iter()
                .all(|call| call.url == endpoint.as_str()),
            "{name}: endpoint mismatch"
        );
        let expected_error = scenario["expectedError"].as_str();
        match expected_error {
            None => {
                assert_eq!(
                    outcome.result_class,
                    PositionReadResultClass::Complete,
                    "{name}: {:?}",
                    outcome.error
                );
                assert_eq!(
                    outcome.context_slot,
                    scenario["expectedBatchSlot"].as_u64().map(Slot),
                    "{name}"
                );
                assert_eq!(
                    outcome.min_context_slot,
                    scenario["expectedFloor"].as_u64().map(Slot),
                    "{name}"
                );
                assert_eq!(
                    outcome.scanned_accounts[0].slot,
                    scenario["expectedScanSlot"].as_u64().map(Slot),
                    "{name}"
                );
            }
            Some("SlotBelowFloor") => {
                assert_eq!(
                    outcome.result_class,
                    PositionReadResultClass::Failed,
                    "{name}"
                );
                assert_eq!(
                    outcome.error,
                    Some(PositionReadError::SlotBelowFloor),
                    "{name}"
                );
            }
            Some(other) => panic!("{name}: unknown expected fixture error {other}"),
        }
    }
}

// ------------------------- T31 final batch task -------------------------

const FIXTURE_BATCH: &str = "tests/fixtures/position_scope_batch/synthetic_batch.json";

fn batch_input_with(
    scan_slot: u64,
    exploration: Option<u64>,
    caller_floor: Option<u64>,
    addresses: Vec<AccountId>,
) -> PositionBatchInput {
    let scan = ScanEvidence::new(
        AccountId::new(KLEND_PROGRAM),
        Slot(scan_slot),
        vec![Slot(scan_slot)],
        Vec::new(),
        Vec::new(),
        true,
        true,
    )
    .unwrap();
    let caller_floor = caller_floor.map(Slot);
    let demand = AccountDemand::new(caller_floor, addresses).unwrap();
    PositionBatchInput::new(scan, exploration.map(Slot), caller_floor, demand).unwrap()
}

fn batch_account_json_exec(owner: &str, lamports: u64, executable: bool, data: &[u8]) -> Value {
    json!({
        "owner": owner,
        "lamports": lamports,
        "executable": executable,
        "data": [encode_base64(data), "base64"],
    })
}

fn batch_terminal_for_test(class: ReadBatchResultClass) -> read_batch_flow::State {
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

fn run_batch(
    responses: impl IntoIterator<Item = Result<RpcHttpResponse, RpcTransportError>>,
    endpoint: &PositionReadEndpoint,
    input: &PositionBatchInput,
) -> (ReadBatchOutcome, Vec<RpcHttpRequest>) {
    let transport = ScriptedTransport::new(responses);
    let request = ReadBatchRequest {
        url: endpoint.as_str().to_string(),
        input: input.clone(),
    };
    let outcome = ReadBatchTask::new(&transport).run(&request);
    let calls = transport.calls();
    assert!(
        calls.len() <= 1,
        "final batch must make at most one packet: {calls:?}"
    );
    for call in &calls {
        assert_eq!(call.url, endpoint.as_str());
        let body = response_body(call);
        assert_eq!(body["method"], "getMultipleAccounts");
        assert_eq!(body["params"][1]["commitment"], "confirmed");
        assert_eq!(body["params"][1]["encoding"], "base64");
        assert_eq!(
            body["params"][1]["minContextSlot"],
            input.min_context_slot().get()
        );
    }
    assert_eq!(
        outcome.terminal,
        batch_terminal_for_test(outcome.result_class)
    );
    if outcome.result_class != ReadBatchResultClass::Complete {
        assert!(outcome.batch.is_none());
        assert!(outcome.error.is_some());
        assert!(outcome.stop_reason.is_some());
        assert!(matches!(
            outcome.task_result(),
            uniclaviger_data::position::PositionTaskResult::Failed(_)
        ));
    } else {
        assert!(outcome.error.is_none());
        assert!(outcome.stop_reason.is_none());
        assert!(outcome.batch.is_some());
    }
    (outcome, calls)
}

fn batch_body_with_exec(
    slot: Option<u64>,
    values: Vec<Value>,
) -> Result<RpcHttpResponse, RpcTransportError> {
    Ok(RpcHttpResponse {
        status: 200,
        body: batch_body_with_slot(slot, values),
    })
}

#[test]
fn t31_final_batch_fixture_preserves_order_nulls_executable_owner_lamports_and_bytes() {
    let fixture_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE_BATCH);
    let fixture: Value =
        serde_json::from_str(&std::fs::read_to_string(&fixture_path).unwrap()).unwrap();

    let endpoint = PositionReadEndpoint::parse(fixture["endpoint"].as_str().unwrap()).unwrap();
    let scan_slot = fixture["scanSlot"].as_u64().unwrap();
    let exploration = fixture["explorationHighSlot"].as_u64().unwrap();
    let caller_floor = fixture["callerFloor"].as_u64();
    let batch_slot = fixture["batchSlot"].as_u64().unwrap();
    let addresses: Vec<AccountId> = fixture["addresses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| AccountId::new(value.as_str().unwrap()))
        .collect();
    let input = batch_input_with(
        scan_slot,
        Some(exploration),
        caller_floor,
        addresses.clone(),
    );
    assert_eq!(input.min_context_slot(), Slot(scan_slot.max(exploration)));
    assert_eq!(input.caller_floor(), caller_floor.map(Slot));
    assert_eq!(input.exploration_high_slot(), Some(Slot(exploration)));

    let entries = fixture["entries"].as_array().unwrap();
    let values: Vec<Value> = entries
        .iter()
        .map(|entry| {
            if entry["present"].as_bool().unwrap() {
                let data: Vec<u8> = entry["data"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|byte| byte.as_u64().unwrap() as u8)
                    .collect();
                batch_account_json_exec(
                    entry["owner"].as_str().unwrap(),
                    entry["lamports"].as_u64().unwrap(),
                    entry["executable"].as_bool().unwrap(),
                    &data,
                )
            } else {
                Value::Null
            }
        })
        .collect();

    let (outcome, calls) = run_batch(
        [batch_body_with_exec(Some(batch_slot), values.clone())],
        &endpoint,
        &input,
    );
    assert_eq!(outcome.result_class, ReadBatchResultClass::Complete);
    assert_eq!(outcome.terminal, read_batch_flow::State::Complete);
    assert_eq!(outcome.context_slot, Some(Slot(batch_slot)));
    assert_eq!(outcome.min_context_slot, Slot(exploration));
    let batch = outcome.batch.as_ref().unwrap();
    assert_eq!(batch.scan_slot(), Slot(scan_slot));
    assert_eq!(batch.exploration_high_slot(), Some(Slot(exploration)));
    assert_eq!(batch.slot(), Slot(batch_slot));
    assert_eq!(batch.min_context_slot(), Slot(exploration));
    assert_eq!(batch.demand(), input.demand());
    assert_eq!(batch.entries().len(), addresses.len());
    for (entry, expected) in batch.entries().iter().zip(&addresses) {
        assert_eq!(entry.address(), expected, "request order must be preserved");
    }
    let reserve = batch.entries()[0].account().unwrap();
    assert_eq!(reserve.address(), &addresses[0]);
    assert_eq!(reserve.owner(), &AccountId::new(KLEND_PROGRAM));
    assert_eq!(reserve.lamports(), 2_039_280);
    assert!(!reserve.executable());
    assert_eq!(reserve.data(), &[1, 2, 3, 4]);
    assert!(batch.entries()[1].is_absent());
    assert!(batch.entries()[1].account().is_none());
    let token = batch.entries()[2].account().unwrap();
    assert_eq!(token.address(), &addresses[2]);
    assert_eq!(
        token.owner(),
        &AccountId::new("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA")
    );
    assert_eq!(token.lamports(), 7);
    assert!(token.executable());
    assert!(token.data().is_empty());
    assert_eq!(
        outcome.task_result(),
        uniclaviger_data::position::PositionTaskResult::Completed(batch.clone())
    );

    // Exactly one final getMultipleAccounts packet, confirmed at minContextSlot=F.
    assert_eq!(calls.len(), 1);
    let body = response_body(&calls[0]);
    assert_eq!(body["jsonrpc"], "2.0");
    assert_eq!(body["id"], 1);
    assert_eq!(body["method"], "getMultipleAccounts");
    assert_eq!(
        body["params"][0],
        json!(addresses.iter().map(AccountId::as_str).collect::<Vec<_>>())
    );
    assert_eq!(body["params"][1]["encoding"], "base64");
    assert_eq!(body["params"][1]["commitment"], "confirmed");
    assert_eq!(body["params"][1]["minContextSlot"], exploration);
    assert!(body["params"][1].get("cursor").is_none());
    assert_ne!(body["method"], "getProgramAccounts");
    assert_ne!(body["method"], "getGenesisHash");
}

#[test]
fn t31_floor_cases_cover_s_f_b_caller_floor_and_below_floor() {
    let endpoint = endpoint();
    let addresses = vec![AccountId::new(RESERVE), AccountId::new(MINT)];

    // S < F == B (callerFloor is max), S < F < B (exploration is max),
    // and callerFloor is strictly greater than both S and exploration.
    let cases = [
        (500u64, None, Some(505u64), 505u64, 505u64, 505u64),
        (500u64, Some(505u64), None, 505u64, 507u64, 505u64),
        (500u64, Some(505u64), Some(600u64), 600u64, 600u64, 600u64),
    ];
    for (scan_slot, exploration, caller, expected_floor, batch_slot, expected_min) in cases {
        let input = batch_input_with(scan_slot, exploration, caller, addresses.clone());
        assert_eq!(input.min_context_slot(), Slot(expected_min));
        let (outcome, calls) = run_batch(
            [batch_body_with_exec(
                Some(batch_slot),
                vec![Value::Null, batch_account_json(KLEND_PROGRAM, 9, &[3, 4])],
            )],
            &endpoint,
            &input,
        );
        assert_eq!(
            outcome.result_class,
            ReadBatchResultClass::Complete,
            "{scan_slot}/{exploration:?}/{caller:?}: {:?}",
            outcome.error
        );
        assert_eq!(outcome.context_slot, Some(Slot(batch_slot)));
        assert_eq!(outcome.min_context_slot, Slot(expected_min));
        let batch = outcome.batch.unwrap();
        assert_eq!(batch.slot(), Slot(batch_slot));
        assert_eq!(batch.min_context_slot(), Slot(expected_min));
        assert_eq!(batch.scan_slot(), Slot(scan_slot));
        assert_eq!(batch.exploration_high_slot(), exploration.map(Slot));
        assert_eq!(batch.demand().caller_floor(), caller.map(Slot));
        assert_eq!(calls.len(), 1);
        let body = response_body(&calls[0]);
        assert_eq!(body["method"], "getMultipleAccounts");
        assert_eq!(body["params"][1]["commitment"], "confirmed");
        assert_eq!(body["params"][1]["minContextSlot"], expected_floor);
    }

    // B < F is rejected with a named error and no partial batch.
    let input = batch_input_with(500, Some(505), None, addresses);
    let (below, calls) = run_batch(
        [batch_body_with_exec(
            Some(504),
            vec![Value::Null, Value::Null],
        )],
        &endpoint,
        &input,
    );
    assert_eq!(below.result_class, ReadBatchResultClass::Failed);
    assert_eq!(below.error, Some(ReadBatchError::SlotBelowFloor));
    assert_eq!(below.context_slot, Some(Slot(504)));
    assert_eq!(below.min_context_slot, Slot(505));
    assert_eq!(below.stop_reason, Some(StopReason::SourceFailed));
    assert!(below.batch.is_none());
    assert_eq!(calls.len(), 1);
    assert_eq!(response_body(&calls[0])["params"][1]["minContextSlot"], 505);

    // Cross-page slots cannot be retained in the input scan evidence S.
    assert!(
        ScanEvidence::new(
            AccountId::new(KLEND_PROGRAM),
            Slot(500),
            vec![Slot(500), Slot(501)],
            Vec::new(),
            Vec::new(),
            true,
            true,
        )
        .is_err()
    );
}

#[test]
fn t31_batch_rejects_short_duplicate_missing_context_bad_accounts_and_data_limit() {
    let endpoint = endpoint();
    let addresses = vec![AccountId::new(RESERVE), AccountId::new(MINT)];
    let input = batch_input_with(500, Some(505), None, addresses.clone());

    // Truncated or extra value arrays are named account mismatches, never merged.
    for values in [
        vec![Value::Null],
        vec![Value::Null, Value::Null, Value::Null],
        Vec::new(),
    ] {
        let (outcome, calls) =
            run_batch([batch_body_with_exec(Some(505), values)], &endpoint, &input);
        assert_eq!(outcome.result_class, ReadBatchResultClass::Failed);
        assert_eq!(outcome.error, Some(ReadBatchError::AccountMismatch));
        assert_eq!(outcome.context_slot, Some(Slot(505)));
        assert!(outcome.batch.is_none());
        assert_eq!(calls.len(), 1);
    }
    // A physically truncated JSON response is a malformed response.
    let (short_body, calls) = run_batch(
        [Ok(RpcHttpResponse {
            status: 200,
            body: r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":505},"value":[null"#
                .to_string(),
        })],
        &endpoint,
        &input,
    );
    assert_eq!(short_body.error, Some(ReadBatchError::MalformedResponse));
    assert_eq!(calls.len(), 1);

    // Duplicate demand addresses cannot even form a PositionBatchInput and are
    // rejected before Q constructs a request.
    assert!(AccountDemand::new(None, vec![addresses[0].clone(), addresses[0].clone()]).is_err());

    // Missing/null context or missing context slot are named SlotMissing.
    for body in [
        r#"{"jsonrpc":"2.0","id":1,"result":{"value":[null,null]}}"#.to_string(),
        r#"{"jsonrpc":"2.0","id":1,"result":{"context":null,"value":[null,null]}}"#.to_string(),
        r#"{"jsonrpc":"2.0","id":1,"result":{"context":{},"value":[null,null]}}"#.to_string(),
    ] {
        let (outcome, calls) = run_batch(
            [Ok(RpcHttpResponse { status: 200, body })],
            &endpoint,
            &input,
        );
        assert_eq!(outcome.result_class, ReadBatchResultClass::Failed);
        assert_eq!(outcome.error, Some(ReadBatchError::SlotMissing));
        assert_eq!(outcome.context_slot, None);
        assert_eq!(calls.len(), 1);
    }

    // Bad account shape/owner/lamports/executable/data/base64 are rejected
    // without partial output, including a response that omits executable.
    let malformed_values = [
        vec![
            json!({"owner": KLEND_PROGRAM, "lamports": 1, "data": ["AQ==", "base64"]}),
            Value::Null,
        ],
        vec![
            json!({"owner": KLEND_PROGRAM, "lamports": 1, "executable": "false", "data": ["AQ==", "base64"]}),
            Value::Null,
        ],
        vec![
            json!({"owner": "0OIl", "lamports": 1, "executable": false, "data": ["AQ==", "base64"]}),
            Value::Null,
        ],
        vec![
            json!({"owner": KLEND_PROGRAM, "lamports": 1, "executable": false, "data": ["!!!!", "base64"]}),
            Value::Null,
        ],
        vec![
            json!({"owner": KLEND_PROGRAM, "executable": false, "data": ["AQ==", "base64"]}),
            Value::Null,
        ],
        vec![
            json!({"owner": KLEND_PROGRAM, "lamports": 1, "executable": false}),
            Value::Null,
        ],
    ];
    for values in malformed_values {
        let (outcome, calls) =
            run_batch([batch_body_with_exec(Some(505), values)], &endpoint, &input);
        assert_eq!(outcome.result_class, ReadBatchResultClass::Failed);
        assert_eq!(outcome.error, Some(ReadBatchError::MalformedResponse));
        assert_eq!(outcome.context_slot, Some(Slot(505)));
        assert!(outcome.batch.is_none());
        assert_eq!(calls.len(), 1);
    }

    // Account data above the frozen snapshot size limit is a named limit
    // rejection, distinct from malformed account fields.
    let oversized = vec![0u8; MAX_ACCOUNT_DATA_BYTES + 1];
    let (limit_outcome, calls) = run_batch(
        [batch_body_with_exec(
            Some(505),
            vec![
                batch_account_json_exec(KLEND_PROGRAM, 1, false, &oversized),
                Value::Null,
            ],
        )],
        &endpoint,
        &input,
    );
    assert_eq!(
        limit_outcome.result_class,
        ReadBatchResultClass::StoppedByBudget
    );
    assert_eq!(limit_outcome.error, Some(ReadBatchError::DataLimitExceeded));
    assert_eq!(limit_outcome.stop_reason, Some(StopReason::LimitReached));
    assert_eq!(limit_outcome.context_slot, Some(Slot(505)));
    assert!(limit_outcome.batch.is_none());
    assert_eq!(calls.len(), 1);

    // All-null responses are complete explicit absence, not an error.
    let (all_null, calls) = run_batch(
        [batch_body_with_exec(
            Some(505),
            vec![Value::Null, Value::Null],
        )],
        &endpoint,
        &input,
    );
    assert_eq!(all_null.result_class, ReadBatchResultClass::Complete);
    let batch = all_null.batch.unwrap();
    assert_eq!(batch.entries().len(), 2);
    assert!(batch.entries().iter().all(|entry| entry.is_absent()));
    assert_eq!(calls.len(), 1);

    // Single-batch demand limit: 100 accounts succeeds; 101 is refused before
    // any transport call and never split into two requests.
    let hundred: Vec<AccountId> = (0u8..100)
        .map(|byte| AccountId::new(WalletAddress::from_bytes([byte + 1; 32]).to_string()))
        .collect();
    let input_100 = batch_input_with(500, None, None, hundred.clone());
    let (ok_100, calls_100) = run_batch(
        [batch_body_with_exec(Some(500), vec![Value::Null; 100])],
        &endpoint,
        &input_100,
    );
    assert_eq!(ok_100.result_class, ReadBatchResultClass::Complete);
    assert_eq!(ok_100.batch.unwrap().entries().len(), 100);
    assert_eq!(calls_100.len(), 1);
    assert_eq!(
        response_body(&calls_100[0])["params"][0]
            .as_array()
            .unwrap()
            .len(),
        100
    );

    let hundred_one: Vec<AccountId> = (0u8..100)
        .map(|byte| AccountId::new(WalletAddress::from_bytes([byte + 1; 32]).to_string()))
        .chain(std::iter::once(AccountId::new(
            WalletAddress::from_bytes([101u8; 32]).to_string(),
        )))
        .collect();
    let input_101 = batch_input_with(500, None, None, hundred_one);
    let transport = PanicTransport;
    let too_many_request = ReadBatchRequest {
        url: endpoint.as_str().to_string(),
        input: input_101,
    };
    let too_many = ReadBatchTask::new(&transport).run(&too_many_request);
    assert_eq!(too_many.result_class, ReadBatchResultClass::Unsupported);
    assert_eq!(too_many.error, Some(ReadBatchError::BatchLimitExceeded));
    assert_eq!(too_many.stop_reason, Some(StopReason::Unsupported));
    assert!(too_many.batch.is_none());
    assert_eq!(too_many.context_slot, None);
    assert!(matches!(
        too_many.task_result(),
        uniclaviger_data::position::PositionTaskResult::Failed(_)
    ));
}

#[test]
fn t31_batch_distinguishes_unavailable_rate_limit_refused_and_unsupported_without_retry() {
    let endpoint = endpoint();
    let input = batch_input_with(500, None, None, vec![AccountId::new(RESERVE)]);

    // Timeout returns immediately even when a second success response is queued:
    // no plugin retry, no endpoint switch and no sleep.
    let transport = ScriptedTransport::new([
        Err(RpcTransportError::Timeout),
        Ok(RpcHttpResponse {
            status: 200,
            body: batch_body_with_slot(Some(500), vec![Value::Null]),
        }),
    ]);
    let timeout_request = ReadBatchRequest {
        url: endpoint.as_str().to_string(),
        input: input.clone(),
    };
    let timeout = ReadBatchTask::new(&transport).run(&timeout_request);
    assert_eq!(
        timeout.result_class,
        ReadBatchResultClass::UnavailableTimeout
    );
    assert_eq!(timeout.error, Some(ReadBatchError::TransportTimeout));
    assert_eq!(timeout.stop_reason, Some(StopReason::Timeout));
    assert_eq!(timeout.terminal, read_batch_flow::State::Unavailable);
    assert!(timeout.batch.is_none());
    assert_eq!(transport.calls().len(), 1);
    assert_eq!(transport.calls()[0].url, endpoint.as_str());
    assert!(matches!(
        timeout.task_result(),
        uniclaviger_data::position::PositionTaskResult::Failed(failure)
            if failure.error() == uniclaviger_data::position::PositionError::SnapshotIncomplete
                && failure.retryable()
    ));

    let cases: Vec<(
        Result<RpcHttpResponse, RpcTransportError>,
        ReadBatchResultClass,
        ReadBatchError,
        StopReason,
    )> = vec![
        (
            Err(RpcTransportError::ConnectionFailed),
            ReadBatchResultClass::Failed,
            ReadBatchError::TransportFailed,
            StopReason::SourceFailed,
        ),
        (
            http(429, "{}"),
            ReadBatchResultClass::StoppedByBudget,
            ReadBatchError::RateLimited,
            StopReason::LimitReached,
        ),
        (
            Ok(RpcHttpResponse {
                status: 200,
                body: r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32005,"message":"rate limit exceeded"}}"#.to_string(),
            }),
            ReadBatchResultClass::StoppedByBudget,
            ReadBatchError::RateLimited,
            StopReason::LimitReached,
        ),
        (
            http(503, "{}"),
            ReadBatchResultClass::Failed,
            ReadBatchError::ServerFailed,
            StopReason::SourceFailed,
        ),
        (
            http(302, "{}"),
            ReadBatchResultClass::Refused,
            ReadBatchError::Redirected,
            StopReason::Rejected,
        ),
        (
            http(400, "{}"),
            ReadBatchResultClass::Refused,
            ReadBatchError::HttpRejected,
            StopReason::Rejected,
        ),
        (
            http(
                200,
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"Method not found"}}"#,
            ),
            ReadBatchResultClass::Unsupported,
            ReadBatchError::UnsupportedMethod,
            StopReason::Unsupported,
        ),
        (
            http(
                200,
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"Invalid params"}}"#,
            ),
            ReadBatchResultClass::Refused,
            ReadBatchError::JsonRpcRejected,
            StopReason::Rejected,
        ),
    ];
    for (response, class, error, stop) in cases {
        let (outcome, calls) = run_batch([response], &endpoint, &input);
        assert_eq!(outcome.result_class, class, "{error:?}");
        assert_eq!(outcome.error, Some(error));
        assert_eq!(outcome.stop_reason, Some(stop));
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].url, endpoint.as_str());
        let body = response_body(&calls[0]);
        assert_eq!(body["method"], "getMultipleAccounts");
        assert_eq!(body["params"][1]["commitment"], "confirmed");
        assert_eq!(body["params"][1]["minContextSlot"], 500);
    }

    // Distinct classes are never collapsed into one another.
    let unavailable = run_batch([Err(RpcTransportError::Timeout)], &endpoint, &input).0;
    let incomplete = run_batch(
        [batch_body_with_exec(Some(500), Vec::new())],
        &endpoint,
        &input,
    )
    .0;
    let unsupported = run_batch(
        [http(
            200,
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"Method not found"}}"#,
        )],
        &endpoint,
        &input,
    )
    .0;
    assert_ne!(unavailable.result_class, incomplete.result_class);
    assert_ne!(incomplete.result_class, unsupported.result_class);
    assert_ne!(unavailable.result_class, unsupported.result_class);
    assert_eq!(
        unsupported.task_result(),
        uniclaviger_data::position::PositionTaskResult::Failed(
            uniclaviger_data::position::PositionFailure::new(
                uniclaviger_data::position::PositionError::UnsupportedConfiguration
            )
        )
    );
}
