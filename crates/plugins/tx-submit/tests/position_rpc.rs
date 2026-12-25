//! T08 independent offline vectors for v2 position RPC wire requests and all
//! negative response/classification cases.
//!
//! Negative cases are asserted before positive evidence. Requests are decoded
//! independently of the plugin helpers: simulation must carry the complete
//! one-signature placeholder transaction while the fee query carries the bare
//! v0 message only. No test opens a network connection.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use kamino_agent_data::position::{PositionAccountSnapshot, PositionStatus};
use kamino_agent_data::shapes::{AccountId, Network, Slot, WalletAddress};
use kamino_agent_data::write::{
    MessageDigest, SignatureBytes, SignedTransaction, SimulationOutcome, UnsignedMessage,
    WriteErrorCode,
};
use kamino_agent_plugin_tx_submit::{
    Commitment, PositionRpcTask, RpcHttpRequest, RpcHttpResponse, RpcTransportError, SendOutcome,
    SolanaRpcTransport, TxSubmitConfig, TxSubmitError, TxSubmitOutcome, TxSubmitResultClass,
    TxSubmitTask, WalletBalance,
};
use serde_json::{Value, json};

const ENDPOINT: &str = "https://rpc.position-rpc.test/rpc";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn fixture(relative: &str) -> Value {
    let path = workspace_root().join("fixtures").join(relative);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read fixture {}: {error}", path.display()));
    serde_json::from_str(&text).expect("parse fixture")
}

fn wire_vector() -> Value {
    fixture("transactions/position-wire.json")["vectors"][0].clone()
}

fn wire_message_bytes() -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(wire_vector()["messageBase64"].as_str().unwrap())
        .expect("decode fixture message")
}

fn wire_signed_bytes() -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(wire_vector()["signedEnvelopeBase64"].as_str().unwrap())
        .expect("decode fixture signed envelope")
}

fn fixture_signature() -> SignatureBytes {
    let doc = fixture("rpc/scripted-responses.json");
    SignatureBytes::parse_base58(doc["signatureBase58"].as_str().unwrap()).unwrap()
}

fn wrong_signature() -> SignatureBytes {
    let doc = fixture("rpc/scripted-responses.json");
    let wrong = doc["responses"]["send_signature_mismatch"]["body"]["result"]
        .as_str()
        .unwrap();
    SignatureBytes::parse_base58(wrong).unwrap()
}

fn config() -> TxSubmitConfig {
    TxSubmitConfig::new(Network::MainnetBeta, ENDPOINT, Commitment::Confirmed).unwrap()
}

fn wallet() -> WalletAddress {
    WalletAddress::from_bytes([7u8; 32])
}

fn message() -> UnsignedMessage {
    UnsignedMessage::new(wire_message_bytes()).unwrap()
}

fn signed_fixture() -> SignedTransaction {
    SignedTransaction::new(
        wire_signed_bytes(),
        fixture_signature(),
        MessageDigest::from_bytes([0x22; 32]),
    )
    .unwrap()
}

fn changed_signed() -> SignedTransaction {
    let mut bytes = wire_signed_bytes();
    let last = bytes.len() - 1;
    bytes[last] ^= 0x01;
    SignedTransaction::new(
        bytes,
        fixture_signature(),
        MessageDigest::from_bytes([0x33; 32]),
    )
    .unwrap()
}

fn ok_response(result: Value) -> Result<RpcHttpResponse, RpcTransportError> {
    Ok(RpcHttpResponse {
        status: 200,
        body: json!({"jsonrpc": "2.0", "id": 1, "result": result}).to_string(),
    })
}

fn ok_body(body: Value) -> Result<RpcHttpResponse, RpcTransportError> {
    Ok(RpcHttpResponse {
        status: 200,
        body: body.to_string(),
    })
}

fn rpc_error_response(code: i64, message: &str) -> Result<RpcHttpResponse, RpcTransportError> {
    Ok(RpcHttpResponse {
        status: 200,
        body: json!({
            "jsonrpc": "2.0",
            "id": 1,
            "error": {"code": code, "message": message}
        })
        .to_string(),
    })
}

fn http_status(status: u16, body: &str) -> Result<RpcHttpResponse, RpcTransportError> {
    Ok(RpcHttpResponse {
        status,
        body: body.to_string(),
    })
}

struct ScriptedTransport {
    expected_url: String,
    queued: RefCell<VecDeque<Result<RpcHttpResponse, RpcTransportError>>>,
    requests: RefCell<Vec<RpcHttpRequest>>,
}

impl ScriptedTransport {
    fn new(responses: Vec<Result<RpcHttpResponse, RpcTransportError>>) -> Self {
        Self {
            expected_url: ENDPOINT.to_string(),
            queued: RefCell::new(responses.into()),
            requests: RefCell::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<RpcHttpRequest> {
        self.requests.borrow().clone()
    }

    fn request_json(&self, index: usize) -> Value {
        let requests = self.requests.borrow();
        serde_json::from_str(&requests[index].body).expect("request body is JSON")
    }
}

impl SolanaRpcTransport for ScriptedTransport {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        assert_eq!(
            request.url, self.expected_url,
            "request escaped the single configured endpoint"
        );
        self.requests.borrow_mut().push(request.clone());
        self.queued
            .borrow_mut()
            .pop_front()
            .expect("scripted transport has a response for every request")
    }
}

fn decode_base64(text: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .expect("valid base64 payload")
}

/// Independent envelope checker for `simulateTransaction`: compact-u16
/// signature count 1, 64 zero placeholder bytes, then one complete v0 message
/// with no trailing bytes.
fn inspect_unsigned_envelope(payload_base64: &str) -> Result<Vec<u8>, &'static str> {
    let bytes = decode_base64(payload_base64);
    if bytes.len() <= 65 {
        return Err("missing zero placeholder signature");
    }
    let mut offset = 0usize;
    let mut count = 0usize;
    for index in 0..3 {
        let byte = bytes[offset];
        offset += 1;
        count |= usize::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            break;
        }
    }
    if count != 1 {
        return Err("signature count must be exactly one");
    }
    if bytes.len() < offset + 64 {
        return Err("missing zero placeholder signature");
    }
    if bytes[offset..offset + 64].iter().any(|byte| *byte != 0) {
        return Err("placeholder signature must be all zero");
    }
    let message = &bytes[offset + 64..];
    if message.is_empty() || message[0] & 0x80 == 0 {
        return Err("remaining bytes must be one complete v0 message");
    }
    if bytes.len() > 1232 {
        return Err("envelope exceeds 1232 bytes");
    }
    Ok(message.to_vec())
}

fn before_accounts() -> Vec<PositionAccountSnapshot> {
    let vector = wire_vector();
    let keys = vector["accountKeys"].as_array().unwrap();
    let owner = AccountId::new("11111111111111111111111111111111");
    vec![
        PositionAccountSnapshot::new(
            AccountId::new(keys[0].as_str().unwrap()),
            owner.clone(),
            1_000,
            vec![1, 2, 3],
        )
        .unwrap(),
        PositionAccountSnapshot::new(
            AccountId::new(keys[1].as_str().unwrap()),
            owner,
            2_000,
            Vec::new(),
        )
        .unwrap(),
    ]
}

fn simulation_result(err: Value, accounts: Option<Value>, slot: u64) -> Value {
    let mut value = json!({
        "err": err,
        "logs": [],
        "unitsConsumed": 12345u64,
    });
    if let Some(accounts) = accounts {
        value["accounts"] = accounts;
    }
    json!({"context": {"slot": slot}, "value": value})
}

fn post_accounts_result(before: &[PositionAccountSnapshot]) -> Value {
    let owner = before[0].owner().as_str().to_string();
    let entries: Vec<Value> = before
        .iter()
        .enumerate()
        .map(|(index, _)| {
            json!({
                "lamports": 1_500u64 + index as u64,
                "owner": owner,
                "data": ["BAU=", "base64"],
                "executable": false,
                "rentEpoch": 0u64,
            })
        })
        .collect();
    Value::Array(entries)
}

fn status_result(statuses: Value, slot: u64) -> Value {
    json!({"context": {"slot": slot}, "value": statuses})
}

#[test]
fn simulate_request_uses_full_zero_placeholder_envelope_and_rejects_bare_or_oversized() {
    // Negative: an independent decoder rejects a bare message payload.
    let message_bytes = wire_message_bytes();
    let bare = base64::engine::general_purpose::STANDARD.encode(&message_bytes);
    assert!(inspect_unsigned_envelope(&bare).is_err());

    // Negative: an oversized message would make the envelope exceed 1232 bytes
    // and is refused locally with zero requests.
    let oversized = UnsignedMessage::new(vec![0x80; 1232]).unwrap();
    let transport = ScriptedTransport::new(Vec::new());
    let cfg = config();
    let task = TxSubmitTask::new(&transport, &cfg);
    let outcome = task.simulate_transaction(&oversized);
    assert_eq!(outcome.result_class, TxSubmitResultClass::Failed);
    assert_eq!(outcome.error, Some(TxSubmitError::InvalidRequest));
    assert!(outcome.result.is_none());
    assert!(transport.requests().is_empty());

    // Negative: duplicate required post accounts are refused locally.
    let before = before_accounts();
    let duplicate = vec![before[0].clone(), before[0].clone()];
    let transport = ScriptedTransport::new(Vec::new());
    let task = PositionRpcTask::new(&transport, &cfg);
    let outcome = task.simulate_position_transaction(
        &message(),
        MessageDigest::from_bytes([1u8; 32]),
        &duplicate,
    );
    assert_eq!(outcome.error, Some(TxSubmitError::InvalidRequest));
    assert!(outcome.result.is_none());
    assert!(transport.requests().is_empty());

    // Positive: the complete one-signature placeholder envelope is sent and
    // the requested post accounts are returned as a bound receipt.
    let transport = ScriptedTransport::new(vec![ok_response(simulation_result(
        Value::Null,
        Some(post_accounts_result(&before)),
        483_058_428,
    ))]);
    let task = PositionRpcTask::new(&transport, &cfg);
    let digest = MessageDigest::from_bytes([9u8; 32]);
    let outcome = task
        .simulate_position_transaction(&message(), digest, &before)
        .into_result()
        .expect("simulation receipt");
    assert_eq!(outcome.message().bytes(), message_bytes.as_slice());
    assert_eq!(outcome.message_digest(), digest);
    assert_eq!(outcome.slot(), Slot(483_058_428));
    assert!(matches!(
        outcome.outcome(),
        SimulationOutcome::Passed {
            units_consumed: Some(12_345)
        }
    ));
    assert_eq!(outcome.account_diffs().len(), 2);
    assert_eq!(outcome.account_diffs()[0].address(), before[0].address());
    assert_eq!(outcome.account_diffs()[0].lamports_before(), 1_000);
    assert_eq!(outcome.account_diffs()[0].lamports_after(), 1_500);
    assert_eq!(outcome.account_diffs()[0].data_before(), &[1, 2, 3]);
    assert_eq!(outcome.account_diffs()[0].data_after(), &[4, 5]);
    assert_eq!(outcome.account_diffs()[1].lamports_after(), 1_501);

    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, ENDPOINT);
    let body = transport.request_json(0);
    assert_eq!(body["method"], "simulateTransaction");
    let payload = body["params"][0].as_str().unwrap();
    assert_ne!(payload, bare, "simulate must not send a bare message");
    assert_eq!(
        inspect_unsigned_envelope(payload).expect("complete unsigned envelope"),
        message_bytes,
        "envelope message bytes must match the exact v0 message"
    );
    let config_json = &body["params"][1];
    assert_eq!(config_json["encoding"], "base64");
    assert_eq!(config_json["sigVerify"], false);
    assert_eq!(config_json["replaceRecentBlockhash"], false);
    assert_eq!(config_json["commitment"], "confirmed");
    assert_eq!(config_json["accounts"]["encoding"], "base64");
    let requested_addresses: Vec<&str> = config_json["accounts"]["addresses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    let expected_addresses: Vec<&str> = before.iter().map(|a| a.address().as_str()).collect();
    assert_eq!(requested_addresses, expected_addresses);

    // The legacy v1 task sends the same complete envelope when no post
    // accounts are required.
    let transport =
        ScriptedTransport::new(vec![ok_response(simulation_result(Value::Null, None, 42))]);
    let task = TxSubmitTask::new(&transport, &cfg);
    let outcome = task.simulate_transaction(&message()).into_result().unwrap();
    assert_eq!(outcome, SimulationOutcome::passed(Some(12_345)));
    let body = transport.request_json(0);
    assert_eq!(
        inspect_unsigned_envelope(body["params"][0].as_str().unwrap()).unwrap(),
        message_bytes
    );
    assert!(body["params"][1].get("accounts").is_none());
}

#[test]
fn simulation_negative_responses_never_become_success_or_receipt() {
    let cfg = config();
    let before = before_accounts();

    // Negative: malformed envelope / missing required fields.
    let missing_context = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": {"value": {"err": null, "logs": []}}
    });
    let missing_id = json!({
        "jsonrpc": "2.0",
        "result": {"context": {"slot": 1}, "value": {"err": null, "logs": []}}
    });
    let wrong_version = json!({
        "jsonrpc": "1.0",
        "id": 1,
        "result": {"context": {"slot": 1}, "value": {"err": null, "logs": []}}
    });
    let missing_err = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": {"context": {"slot": 1}, "value": {"logs": []}}
    });
    let missing_value = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": {"context": {"slot": 1}}
    });
    let missing_accounts = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": simulation_result(Value::Null, None, 10)
    });
    let wrong_account_count = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": simulation_result(Value::Null, Some(json!([])), 10)
    });
    let malformed_account = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": simulation_result(
            Value::Null,
            Some(json!([{
                "lamports": 1u64,
                "owner": "11111111111111111111111111111111",
                "data": ["not-base64!", "base64"]
            }])),
            10
        )
    });
    let missing_owner = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": simulation_result(
            Value::Null,
            Some(json!([{
                "lamports": 1u64,
                "data": ["AQ==", "base64"]
            }])),
            10
        )
    });

    for body in [
        missing_context,
        missing_id,
        wrong_version,
        missing_err,
        missing_value,
    ] {
        let transport = ScriptedTransport::new(vec![ok_body(body)]);
        let task = TxSubmitTask::new(&transport, &cfg);
        let outcome = task.simulate_transaction(&message());
        assert_eq!(outcome.result_class, TxSubmitResultClass::Malformed);
        assert_eq!(outcome.error, Some(TxSubmitError::MalformedResponse));
        assert!(outcome.result.is_none());
        assert_eq!(transport.requests().len(), 1);
    }
    for body in [
        missing_accounts,
        wrong_account_count,
        malformed_account,
        missing_owner,
    ] {
        let transport = ScriptedTransport::new(vec![ok_body(body)]);
        let task = PositionRpcTask::new(&transport, &cfg);
        let outcome = task.simulate_position_transaction(
            &message(),
            MessageDigest::from_bytes([1u8; 32]),
            &before,
        );
        assert_eq!(outcome.result_class, TxSubmitResultClass::Malformed);
        assert_eq!(outcome.error, Some(TxSubmitError::MalformedResponse));
        assert!(
            outcome.result.is_none(),
            "malformed response yields no receipt"
        );
        assert_eq!(transport.requests().len(), 1);
    }

    // Negative: non-null simulation err is a failed simulation observation,
    // never a passed outcome or a signing-ready receipt.
    let failed_err = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": {
            "context": {"slot": 77},
            "value": {
                "err": {"InstructionError": [5, {"Custom": 6007}]},
                "logs": [
                    "Program log: Error Code: WithdrawTooLarge"
                ],
                "unitsConsumed": 45000u64
            }
        }
    });
    let transport = ScriptedTransport::new(vec![ok_body(failed_err)]);
    let task = PositionRpcTask::new(&transport, &cfg);
    let receipt = task
        .simulate_position_transaction(&message(), MessageDigest::from_bytes([2u8; 32]), &[])
        .into_result()
        .unwrap();
    assert_eq!(
        receipt.outcome(),
        &SimulationOutcome::failed(WriteErrorCode::WithdrawWouldViolateHealth, Some(45_000))
    );
    assert_ne!(receipt.outcome(), &SimulationOutcome::passed(None));

    // Negative: HTTP 429 / timeout / malformed JSON are classified without
    // fabricating a receipt or retrying implicitly.
    for (response, class, error) in [
        (
            http_status(429, "Too Many Requests"),
            TxSubmitResultClass::RateLimited,
            TxSubmitError::RateLimited,
        ),
        (
            Err(RpcTransportError::Timeout),
            TxSubmitResultClass::TimedOut,
            TxSubmitError::Timeout,
        ),
        (
            http_status(200, "not json"),
            TxSubmitResultClass::Malformed,
            TxSubmitError::MalformedResponse,
        ),
    ] {
        let transport = ScriptedTransport::new(vec![response]);
        let task = PositionRpcTask::new(&transport, &cfg);
        let outcome = task.simulate_position_transaction(
            &message(),
            MessageDigest::from_bytes([3u8; 32]),
            &[],
        );
        assert_eq!(outcome.result_class, class);
        assert_eq!(outcome.error, Some(error));
        assert!(outcome.result.is_none());
        assert_eq!(transport.requests().len(), 1, "no implicit transport retry");
    }
}

#[test]
fn fee_query_sends_message_only_and_enforces_bound() {
    let cfg = config();
    let message_bytes = wire_message_bytes();
    let message = message();

    // Negative: above the 5,000 lamport bound, null fee, missing context,
    // malformed value and timeout.
    for (response, class, error) in [
        (
            ok_response(json!({"context": {"slot": 5}, "value": 5001u64})),
            TxSubmitResultClass::Failed,
            TxSubmitError::FeeExceeded,
        ),
        (
            ok_response(json!({"context": {"slot": 5}, "value": null})),
            TxSubmitResultClass::Failed,
            TxSubmitError::FeeUnavailable,
        ),
        (
            ok_response(json!({"value": 5000u64})),
            TxSubmitResultClass::Malformed,
            TxSubmitError::MalformedResponse,
        ),
        (
            ok_response(json!({"context": {"slot": 5}, "value": "5000"})),
            TxSubmitResultClass::Malformed,
            TxSubmitError::MalformedResponse,
        ),
        (
            Err(RpcTransportError::Timeout),
            TxSubmitResultClass::TimedOut,
            TxSubmitError::Timeout,
        ),
    ] {
        let transport = ScriptedTransport::new(vec![response]);
        let task = PositionRpcTask::new(&transport, &cfg);
        let outcome = task.quote_position_fee(&message);
        assert_eq!(outcome.result_class, class);
        assert_eq!(outcome.error, Some(error));
        assert!(outcome.result.is_none());
        assert_eq!(transport.requests().len(), 1);
        let body = transport.request_json(0);
        assert_eq!(body["method"], "getFeeForMessage");
        let payload = body["params"][0].as_str().unwrap();
        assert_eq!(
            decode_base64(payload),
            message_bytes,
            "getFeeForMessage must carry the exact v0 message only"
        );
        assert!(
            inspect_unsigned_envelope(payload).is_err(),
            "fee query must never carry a signed/placeholder transaction envelope"
        );
        assert_eq!(body["params"][1]["encoding"], "base64");
        assert_eq!(body["params"][1]["commitment"], "confirmed");
    }

    // Positive: exactly the 5,000 lamport upper bound is accepted.
    let transport = ScriptedTransport::new(vec![ok_response(json!({
        "context": {"slot": 1100},
        "value": 5000u64
    }))]);
    let task = PositionRpcTask::new(&transport, &cfg);
    assert_eq!(
        task.quote_position_fee(&message).into_result().unwrap(),
        5_000
    );
    assert_eq!(transport.requests().len(), 1);
    assert_eq!(transport.requests()[0].url, ENDPOINT);
}

#[test]
fn rent_quotes_enforce_bounds_and_validate_context_bytes() {
    let cfg = config();

    // Negative: zero bytes is a local refusal with zero requests.
    let transport = ScriptedTransport::new(Vec::new());
    let task = PositionRpcTask::new(&transport, &cfg);
    let zero_bytes = task.quote_position_rent(0);
    assert_eq!(zero_bytes.error, Some(TxSubmitError::InvalidRequest));
    assert!(zero_bytes.result.is_none());
    assert!(transport.requests().is_empty());

    for (response, class, error) in [
        (
            ok_response(json!(10_000_001u64)),
            TxSubmitResultClass::Failed,
            TxSubmitError::RentExceeded,
        ),
        (
            ok_response(json!(0u64)),
            TxSubmitResultClass::Malformed,
            TxSubmitError::MalformedResponse,
        ),
        (
            ok_response(json!("1000000")),
            TxSubmitResultClass::Malformed,
            TxSubmitError::MalformedResponse,
        ),
        (
            Err(RpcTransportError::Timeout),
            TxSubmitResultClass::TimedOut,
            TxSubmitError::Timeout,
        ),
    ] {
        let transport = ScriptedTransport::new(vec![response]);
        let task = PositionRpcTask::new(&transport, &cfg);
        let outcome = task.quote_position_rent(1032);
        assert_eq!(outcome.result_class, class);
        assert_eq!(outcome.error, Some(error));
        assert!(outcome.result.is_none());
        assert_eq!(transport.requests().len(), 1);
        let body = transport.request_json(0);
        assert_eq!(body["method"], "getMinimumBalanceForRentExemption");
        assert_eq!(body["params"][0], 1032);
        assert_eq!(body["params"][1]["commitment"], "confirmed");
    }

    // Positive: the exact 10,000,000 lamport bound is accepted per account.
    let transport = ScriptedTransport::new(vec![ok_response(json!(10_000_000u64))]);
    let task = PositionRpcTask::new(&transport, &cfg);
    assert_eq!(
        task.quote_position_rent(3344).into_result().unwrap(),
        10_000_000
    );
    let body = transport.request_json(0);
    assert_eq!(body["params"][0], 3344);
    assert_eq!(transport.requests()[0].url, ENDPOINT);
}

#[test]
fn get_balance_is_named_task_with_context_and_error_classification() {
    let cfg = config();
    let wallet = wallet();

    // Negative: missing context, missing value, wrong value type, JSON-RPC
    // error, missing envelope id and transport timeout.
    for (response, class, error) in [
        (
            ok_response(json!({"value": 10u64})),
            TxSubmitResultClass::Malformed,
            TxSubmitError::MalformedResponse,
        ),
        (
            ok_response(json!({"context": {"slot": 1}})),
            TxSubmitResultClass::Malformed,
            TxSubmitError::MalformedResponse,
        ),
        (
            ok_response(json!({"context": {"slot": 1}, "value": "10"})),
            TxSubmitResultClass::Malformed,
            TxSubmitError::MalformedResponse,
        ),
        (
            rpc_error_response(-32000, "balance unavailable"),
            TxSubmitResultClass::Refused,
            TxSubmitError::JsonRpcError { code: -32000 },
        ),
        (
            ok_body(json!({"jsonrpc": "2.0", "result": {"context": {"slot": 1}, "value": 10u64}})),
            TxSubmitResultClass::Malformed,
            TxSubmitError::MalformedResponse,
        ),
        (
            Err(RpcTransportError::Timeout),
            TxSubmitResultClass::TimedOut,
            TxSubmitError::Timeout,
        ),
    ] {
        let transport = ScriptedTransport::new(vec![response]);
        let task = PositionRpcTask::new(&transport, &cfg);
        let outcome = task.get_balance(&wallet);
        assert_eq!(outcome.result_class, class);
        assert_eq!(outcome.error, Some(error));
        assert!(outcome.result.is_none());
        assert_eq!(transport.requests().len(), 1);
        let body = transport.request_json(0);
        assert_eq!(body["method"], "getBalance");
        assert_eq!(body["params"][0], wallet.as_str());
        assert_eq!(body["params"][1]["commitment"], "confirmed");
        assert_eq!(transport.requests()[0].url, ENDPOINT);
    }

    // Positive: both the named position task and the compatibility task parse
    // the balance and its context slot identically.
    for via_position_task in [false, true] {
        let transport = ScriptedTransport::new(vec![ok_response(json!({
            "context": {"slot": 483_058_428u64},
            "value": 10_000_000_000u64
        }))]);
        let task = PositionRpcTask::new(&transport, &cfg);
        let outcome: TxSubmitOutcome<WalletBalance> = if via_position_task {
            task.get_balance(&wallet)
        } else {
            TxSubmitTask::new(&transport, &cfg).get_balance(&wallet)
        };
        assert_eq!(
            outcome.into_result().unwrap(),
            WalletBalance {
                lamports: 10_000_000_000,
                context_slot: Slot(483_058_428),
            }
        );
        assert_eq!(transport.requests().len(), 1);
    }
}

#[test]
fn send_uses_exact_frozen_bytes_flags_and_classifies_duplicate_mismatch_timeout() {
    let cfg = config();
    let signed = signed_fixture();
    let signature = fixture_signature();

    // Positive: accepted submission sends exact frozen bytes and all required
    // flags through the single endpoint.
    let transport = ScriptedTransport::new(vec![ok_response(json!(signature.to_base58()))]);
    let mut task = PositionRpcTask::new(&transport, &cfg);
    let accepted = task.send_frozen_transaction(&signed).into_result().unwrap();
    assert_eq!(accepted, SendOutcome::Accepted { signature });
    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, ENDPOINT);
    let body = transport.request_json(0);
    assert_eq!(body["method"], "sendTransaction");
    assert_eq!(
        decode_base64(body["params"][0].as_str().unwrap()),
        signed.bytes(),
        "sendTransaction must transmit exact frozen signed bytes"
    );
    assert_eq!(body["params"][1]["encoding"], "base64");
    assert_eq!(body["params"][1]["skipPreflight"], false);
    assert_eq!(body["params"][1]["preflightCommitment"], "confirmed");
    assert_eq!(body["params"][1]["maxRetries"], 0);

    // Negative: duplicate is accepted-duplicate, not rejected; wrong returned
    // signature is a failure; timeout is unknown/retryable and not a failure
    // classification with hidden retries.
    let duplicate_body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "error": {
            "code": -32002,
            "message": "Transaction simulation failed: This transaction has already been processed"
        }
    });
    let transport = ScriptedTransport::new(vec![ok_body(duplicate_body)]);
    let mut task = PositionRpcTask::new(&transport, &cfg);
    assert_eq!(
        task.send_frozen_transaction(&signed).into_result().unwrap(),
        SendOutcome::DuplicateAccepted { signature }
    );
    assert_eq!(transport.requests().len(), 1);

    let transport = ScriptedTransport::new(vec![ok_response(json!(wrong_signature().to_base58()))]);
    let mut task = PositionRpcTask::new(&transport, &cfg);
    let mismatch = task.send_frozen_transaction(&signed);
    assert_eq!(mismatch.result_class, TxSubmitResultClass::Failed);
    assert_eq!(mismatch.error, Some(TxSubmitError::SignatureMismatch));
    assert!(mismatch.result.is_none());

    let transport = ScriptedTransport::new(vec![Err(RpcTransportError::Timeout)]);
    let mut task = PositionRpcTask::new(&transport, &cfg);
    let timeout = task.send_frozen_transaction(&signed);
    assert_eq!(timeout.result_class, TxSubmitResultClass::TimedOut);
    assert_eq!(timeout.error, Some(TxSubmitError::Timeout));
    assert_eq!(
        timeout.error.unwrap().write_error_code(),
        WriteErrorCode::SubmitUnknown
    );
    assert!(
        timeout.result.is_none(),
        "timeout is not a rejected classification"
    );
    assert_eq!(
        transport.requests().len(),
        1,
        "transport must not retry implicitly"
    );

    // Negative: changed bytes are rejected locally with zero extra requests.
    let transport = ScriptedTransport::new(vec![ok_response(json!(signature.to_base58()))]);
    let mut task = PositionRpcTask::new(&transport, &cfg);
    assert!(task.send_frozen_transaction(&signed).result.is_some());
    let changed = task.send_frozen_transaction(&changed_signed());
    assert_eq!(changed.error, Some(TxSubmitError::ResendMismatch));
    assert_eq!(transport.requests().len(), 1);

    // Negative: preflight program error is explicitly rejected, not accepted.
    let preflight_body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "error": {
            "code": -32002,
            "message": "Transaction simulation failed: custom program error",
            "data": {
                "err": {"InstructionError": [1, {"Custom": 6008}]},
                "logs": ["Program log: Error Code: InsufficientLiquidity"]
            }
        }
    });
    let transport = ScriptedTransport::new(vec![ok_body(preflight_body)]);
    let mut task = PositionRpcTask::new(&transport, &cfg);
    assert_eq!(
        task.send_frozen_transaction(&signed).into_result().unwrap(),
        SendOutcome::Rejected {
            code: WriteErrorCode::InsufficientLiquidity
        }
    );
    assert_eq!(transport.requests().len(), 1);
}

#[test]
fn position_submission_allows_two_explicit_same_bytes_resends_and_never_more() {
    let cfg = config();
    let signed = signed_fixture();
    let signature = fixture_signature();
    let accepted = || ok_response(json!(signature.to_base58()));

    let transport = ScriptedTransport::new(vec![
        accepted(),
        Err(RpcTransportError::Timeout),
        accepted(),
    ]);
    let mut task = PositionRpcTask::new(&transport, &cfg);

    // Initial submission.
    assert_eq!(
        task.send_frozen_transaction(&signed).into_result().unwrap(),
        SendOutcome::Accepted { signature }
    );
    // Different bytes cannot consume a retry.
    let changed = task.resend_frozen_transaction(&changed_signed());
    assert_eq!(changed.error, Some(TxSubmitError::ResendMismatch));
    assert_eq!(transport.requests().len(), 1);

    // Explicit resend 1: timeout still counts as an attempt and stays unknown.
    let timeout = task.resend_frozen_transaction(&signed);
    assert_eq!(timeout.result_class, TxSubmitResultClass::TimedOut);
    assert_eq!(timeout.error, Some(TxSubmitError::Timeout));
    assert!(timeout.result.is_none());
    assert_eq!(transport.requests().len(), 2);

    // Explicit resend 2: accepted.
    assert_eq!(
        task.resend_frozen_transaction(&signed)
            .into_result()
            .unwrap(),
        SendOutcome::Accepted { signature }
    );
    assert_eq!(transport.requests().len(), 3);

    // Third resend (initial + 2 explicit resends already used) is refused
    // locally with zero transport requests, and all sent bytes stayed equal.
    let exhausted = task.resend_frozen_transaction(&signed);
    assert_eq!(exhausted.result_class, TxSubmitResultClass::Failed);
    assert_eq!(exhausted.error, Some(TxSubmitError::RetryLimitExceeded));
    assert!(exhausted.result.is_none());
    assert_eq!(transport.requests().len(), 3);
    for index in 0..3 {
        let request = &transport.requests()[index];
        assert_eq!(
            decode_base64(transport.request_json(index)["params"][0].as_str().unwrap()),
            signed.bytes(),
            "resend {index} must carry the identical frozen bytes"
        );
        assert_eq!(request.url, ENDPOINT);
    }
    let again = task.send_frozen_transaction(&signed);
    assert_eq!(again.error, Some(TxSubmitError::RetryLimitExceeded));
    assert_eq!(transport.requests().len(), 3);

    // Resend before any initial submission is refused with zero requests.
    let empty = ScriptedTransport::new(Vec::new());
    let mut fresh = PositionRpcTask::new(&empty, &cfg);
    let early = fresh.resend_frozen_transaction(&signed);
    assert_eq!(early.error, Some(TxSubmitError::ResendMismatch));
    assert!(empty.requests().is_empty());
}

#[test]
fn signature_status_requires_exact_count_and_keeps_unknown_out_of_failure() {
    let cfg = config();
    let signature = fixture_signature();

    // Negative: wrong entry count, missing context, JSON-RPC error, missing id
    // and timeout. None may be treated as confirmed or as an invented status.
    let wrong_count = ok_response(status_result(json!([]), 1000));
    let missing_context = ok_body(json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": {"value": [null]}
    }));
    let wrong_id = ok_body(json!({
        "jsonrpc": "2.0",
        "id": 99,
        "result": {"context": {"slot": 1000}, "value": [null]}
    }));
    for (response, class, error) in [
        (
            wrong_count,
            TxSubmitResultClass::Malformed,
            TxSubmitError::MalformedResponse,
        ),
        (
            missing_context,
            TxSubmitResultClass::Malformed,
            TxSubmitError::MalformedResponse,
        ),
        (
            wrong_id,
            TxSubmitResultClass::Malformed,
            TxSubmitError::MalformedResponse,
        ),
        (
            rpc_error_response(-32000, "status unavailable"),
            TxSubmitResultClass::Refused,
            TxSubmitError::JsonRpcError { code: -32000 },
        ),
        (
            Err(RpcTransportError::Timeout),
            TxSubmitResultClass::TimedOut,
            TxSubmitError::Timeout,
        ),
    ] {
        let transport = ScriptedTransport::new(vec![response]);
        let task = PositionRpcTask::new(&transport, &cfg);
        let outcome = task.check_position_signature_status(&signature);
        assert_eq!(outcome.result_class, class);
        assert_eq!(outcome.error, Some(error));
        assert!(outcome.result.is_none());
        assert_eq!(transport.requests().len(), 1);
        let body = transport.request_json(0);
        assert_eq!(body["method"], "getSignatureStatuses");
        assert_eq!(body["params"][0][0], signature.to_base58());
        assert_eq!(body["params"][1]["searchTransactionHistory"], true);
        assert_eq!(transport.requests()[0].url, ENDPOINT);
    }

    // Absent/not found, processed and unrecognized statuses are unknown, never
    // failed; only an explicit on-chain err maps to failed.
    let cases = [
        (json!([null]), PositionStatus::Unknown),
        (
            json!([{
                "slot": 10u64,
                "confirmations": 0u64,
                "err": null,
                "confirmationStatus": "processed"
            }]),
            PositionStatus::Unknown,
        ),
        (
            json!([{
                "slot": 10u64,
                "confirmations": null,
                "err": null,
                "confirmationStatus": "mystery"
            }]),
            PositionStatus::Unknown,
        ),
        (
            json!([{
                "slot": 11u64,
                "confirmations": 1u64,
                "err": null,
                "confirmationStatus": "confirmed"
            }]),
            PositionStatus::Confirmed,
        ),
        (
            json!([{
                "slot": 12u64,
                "confirmations": null,
                "err": null,
                "confirmationStatus": "finalized"
            }]),
            PositionStatus::Confirmed,
        ),
        (
            json!([{
                "slot": 13u64,
                "confirmations": 1u64,
                "err": {"InstructionError": [1, {"Custom": 6007}]},
                "confirmationStatus": "confirmed"
            }]),
            PositionStatus::Failed,
        ),
    ];
    for (entry, expected) in cases {
        let transport = ScriptedTransport::new(vec![ok_response(status_result(entry, 1000))]);
        let task = PositionRpcTask::new(&transport, &cfg);
        let outcome = task
            .check_position_signature_status(&signature)
            .into_result()
            .unwrap();
        assert_eq!(outcome, expected);
        assert_eq!(transport.requests().len(), 1);
    }
}

#[test]
fn non_mainnet_and_invalid_endpoints_issue_zero_requests() {
    let message = message();
    let signed = signed_fixture();
    let signature = fixture_signature();
    let before = before_accounts();
    for network in [Network::Devnet, Network::Testnet] {
        let cfg = TxSubmitConfig::new(network, ENDPOINT, Commitment::Confirmed).unwrap();
        let transport = ScriptedTransport::new(Vec::new());
        let mut task = PositionRpcTask::new(&transport, &cfg);
        let outcomes = [
            task.get_latest_blockhash().error,
            task.get_balance(&wallet()).error,
            task.quote_position_rent(1032).error,
            task.quote_position_fee(&message).error,
            task.get_block_height().error,
            task.simulate_position_transaction(
                &message,
                MessageDigest::from_bytes([1u8; 32]),
                &before,
            )
            .error,
            task.send_frozen_transaction(&signed).error,
            task.resend_frozen_transaction(&signed).error,
            task.get_signature_statuses(&[signature]).error,
            task.check_position_signature_status(&signature).error,
        ];
        for error in outcomes {
            assert_eq!(error, Some(TxSubmitError::UnsupportedNetwork));
        }
        assert!(
            transport.requests().is_empty(),
            "non-mainnet position task must issue zero requests"
        );
    }

    for endpoint in [
        "",
        "ws://rpc.invalid.test",
        "https://rpc invalid.test",
        "ftp://rpc.invalid.test",
    ] {
        assert!(
            TxSubmitConfig::new(Network::MainnetBeta, endpoint, Commitment::Confirmed).is_err(),
            "invalid endpoint must be refused before any request: {endpoint:?}"
        );
    }
}
