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
use serde_json::{Value, json};
use uniclaviger_data::position::{PositionAccountSnapshot, PositionStatus};
use uniclaviger_data::shapes::{AccountId, Network, Slot, WalletAddress};
use uniclaviger_data::write::{
    MessageDigest, SignatureBytes, SignedTransaction, SimulationOutcome, UnsignedMessage,
    WriteErrorCode,
};
use uniclaviger_tx_submit::{
    Commitment, PositionRpcTask, QuoteFeeRequest, QuoteFeeTask, QuoteRentRequest, QuoteRentTask,
    ReadBlockhashRequest, ReadBlockhashTask, RpcHttpRequest, RpcHttpResponse, RpcTransportError,
    SendOutcome, SimulateRequest, SimulateTask, SolanaRpcTransport, TxSubmitConfig, TxSubmitError,
    TxSubmitOutcome, TxSubmitResultClass, TxSubmitTask, WalletBalance, quote_fee_flow,
    quote_rent_flow, read_blockhash_flow, simulate_flow,
};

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

fn simulate_message(
    transport: &ScriptedTransport,
    cfg: &TxSubmitConfig,
    message: &UnsignedMessage,
) -> uniclaviger_tx_submit::SimulateOutcome {
    SimulateTask::new(transport, cfg).run(&SimulateRequest::new(
        message.clone(),
        MessageDigest::from_bytes([0x11; 32]),
    ))
}

fn simulate_position(
    transport: &ScriptedTransport,
    cfg: &TxSubmitConfig,
    message: &UnsignedMessage,
    digest: MessageDigest,
    before: &[PositionAccountSnapshot],
    min_context_slot: Option<Slot>,
) -> uniclaviger_tx_submit::SimulateOutcome {
    SimulateTask::new(transport, cfg).run(&SimulateRequest::position(
        message.clone(),
        digest,
        before.to_vec(),
        min_context_slot,
    ))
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

fn read_compact_u16(bytes: &[u8], offset: &mut usize) -> Result<usize, &'static str> {
    let mut value = 0usize;
    for index in 0..3 {
        let byte = *bytes.get(*offset).ok_or("truncated compact-u16")?;
        *offset += 1;
        value |= usize::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err("compact-u16 is too long")
}

fn base58_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    let zeros = bytes.iter().take_while(|byte| **byte == 0).count();
    let mut digits: Vec<u8> = Vec::new();
    for byte in &bytes[zeros..] {
        let mut carry = u32::from(*byte);
        for digit in digits.iter_mut() {
            carry += u32::from(*digit) << 8;
            *digit = (carry % 58) as u8;
            carry /= 58;
        }
        while carry > 0 {
            digits.push((carry % 58) as u8);
            carry /= 58;
        }
    }
    let mut out = String::new();
    for _ in 0..zeros {
        out.push('1');
    }
    for digit in digits.iter().rev() {
        out.push(ALPHABET[*digit as usize] as char);
    }
    out
}
struct DecodedV0Message {
    header: [u8; 3],
    static_keys: usize,
    blockhash: [u8; 32],
    instructions: usize,
    lookups: usize,
}

/// Independent v0 message decoder used to prove the simulation envelope holds
/// one complete, exactly-sized v0 message with no trailing or missing bytes.
fn decode_v0_message(message: &[u8]) -> Result<DecodedV0Message, &'static str> {
    let mut offset = 0usize;
    let version = *message.get(offset).ok_or("empty message")?;
    if version & 0x80 == 0 {
        return Err("not a v0 versioned message");
    }
    offset += 1;
    let header_slice = message
        .get(offset..offset + 3)
        .ok_or("truncated message header")?;
    let header = [header_slice[0], header_slice[1], header_slice[2]];
    offset += 3;
    let static_keys = read_compact_u16(message, &mut offset)?;
    if static_keys == 0 || static_keys > 256 {
        return Err("invalid static account count");
    }
    for _ in 0..static_keys {
        if message.len() < offset + 32 {
            return Err("truncated static account key");
        }
        offset += 32;
    }
    let blockhash_slice = message
        .get(offset..offset + 32)
        .ok_or("truncated recent blockhash")?;
    let mut blockhash = [0u8; 32];
    blockhash.copy_from_slice(blockhash_slice);
    offset += 32;
    let instructions = read_compact_u16(message, &mut offset)?;
    if instructions == 0 || instructions > 64 {
        return Err("invalid instruction count");
    }
    for _ in 0..instructions {
        let _program_index = *message
            .get(offset)
            .ok_or("truncated instruction program index")?;
        offset += 1;
        let accounts = read_compact_u16(message, &mut offset)?;
        if message.len() < offset + accounts {
            return Err("truncated instruction accounts");
        }
        offset += accounts;
        let data_len = read_compact_u16(message, &mut offset)?;
        if message.len() < offset + data_len {
            return Err("truncated instruction data");
        }
        offset += data_len;
    }
    let lookups = read_compact_u16(message, &mut offset)?;
    for _ in 0..lookups {
        if message.len() < offset + 32 {
            return Err("truncated lookup table key");
        }
        offset += 32;
        let writable = read_compact_u16(message, &mut offset)?;
        if message.len() < offset + writable {
            return Err("truncated writable lookup indexes");
        }
        offset += writable;
        let readonly = read_compact_u16(message, &mut offset)?;
        if message.len() < offset + readonly {
            return Err("truncated readonly lookup indexes");
        }
        offset += readonly;
    }
    if offset != message.len() {
        return Err("trailing bytes after v0 message");
    }
    Ok(DecodedV0Message {
        header,
        static_keys,
        blockhash,
        instructions,
        lookups,
    })
}

/// Independent envelope checker for `simulateTransaction`: compact-u16
/// signature count 1, 64 zero placeholder bytes, then one complete v0 message
/// that decodes to its exact last byte with no trailing bytes.
fn inspect_unsigned_envelope(payload_base64: &str) -> Result<Vec<u8>, &'static str> {
    let bytes = decode_base64(payload_base64);
    if bytes.len() <= 65 {
        return Err("missing zero placeholder signature");
    }
    let mut offset = 0usize;
    let count = read_compact_u16(&bytes, &mut offset)?;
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
    if bytes.len() > 1232 {
        return Err("envelope exceeds 1232 bytes");
    }
    decode_v0_message(message)?;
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
    let outcome = simulate_message(&transport, &cfg, &oversized);
    assert_eq!(outcome.terminal, simulate_flow::State::ChainFailed);
    assert_eq!(outcome.result_class, TxSubmitResultClass::Failed);
    assert_eq!(outcome.error, Some(TxSubmitError::InvalidRequest));
    assert!(outcome.receipt.is_none());
    assert!(transport.requests().is_empty());

    // Negative: duplicate required post accounts are refused locally.
    let before = before_accounts();
    let duplicate = vec![before[0].clone(), before[0].clone()];
    let transport = ScriptedTransport::new(Vec::new());
    let outcome = simulate_position(
        &transport,
        &cfg,
        &message(),
        MessageDigest::from_bytes([1u8; 32]),
        &duplicate,
        None,
    );
    assert_eq!(outcome.error, Some(TxSubmitError::InvalidRequest));
    assert!(outcome.receipt.is_none());
    assert!(transport.requests().is_empty());

    // Positive: the complete one-signature placeholder envelope is sent and
    // the requested post accounts are returned as a bound receipt.
    let transport = ScriptedTransport::new(vec![ok_response(simulation_result(
        Value::Null,
        Some(post_accounts_result(&before)),
        483_058_428,
    ))]);
    let digest = MessageDigest::from_bytes([9u8; 32]);
    let outcome = simulate_position(&transport, &cfg, &message(), digest, &before, None)
        .into_position_result()
        .completed()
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
    let decoded = decode_v0_message(&message_bytes).expect("independent v0 decode");
    let vector = wire_vector();
    assert_eq!(decoded.header[0], 1);
    assert_eq!(
        decoded.header[0] as u64,
        vector["header"]["numRequiredSignatures"].as_u64().unwrap()
    );
    assert_eq!(
        decoded.header[1] as u64,
        vector["header"]["numReadonlySignedAccounts"]
            .as_u64()
            .unwrap()
    );
    assert_eq!(
        decoded.header[2] as u64,
        vector["header"]["numReadonlyUnsignedAccounts"]
            .as_u64()
            .unwrap()
    );
    assert_eq!(
        decoded.static_keys,
        vector["accountKeys"].as_array().unwrap().len()
    );
    assert_eq!(
        decoded.instructions,
        vector["instructions"].as_array().unwrap().len()
    );
    assert_eq!(decoded.lookups, vector["lookups"].as_array().unwrap().len());
    assert_eq!(
        base58_encode(&decoded.blockhash),
        vector["recentBlockhash"].as_str().unwrap()
    );
    assert_eq!(
        message_bytes.len() as u64,
        vector["messageLen"].as_u64().unwrap()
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
    let outcome = simulate_message(&transport, &cfg, &message())
        .into_result()
        .unwrap();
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
        let outcome = simulate_message(&transport, &cfg, &message());
        assert_eq!(outcome.terminal, simulate_flow::State::ChainFailed);
        assert_eq!(outcome.result_class, TxSubmitResultClass::Malformed);
        assert_eq!(outcome.error, Some(TxSubmitError::MalformedResponse));
        assert!(outcome.receipt.is_none());
        assert_eq!(transport.requests().len(), 1);
    }
    for body in [
        missing_accounts,
        wrong_account_count,
        malformed_account,
        missing_owner,
    ] {
        let transport = ScriptedTransport::new(vec![ok_body(body)]);
        let outcome = simulate_position(
            &transport,
            &cfg,
            &message(),
            MessageDigest::from_bytes([1u8; 32]),
            &before,
            None,
        );
        assert_eq!(outcome.terminal, simulate_flow::State::ChainFailed);
        assert_eq!(outcome.result_class, TxSubmitResultClass::Malformed);
        assert_eq!(outcome.error, Some(TxSubmitError::MalformedResponse));
        assert!(
            outcome.receipt.is_none(),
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
    let outcome = simulate_position(
        &transport,
        &cfg,
        &message(),
        MessageDigest::from_bytes([2u8; 32]),
        &[],
        None,
    );
    assert_eq!(outcome.terminal, simulate_flow::State::ProgramRejected);
    assert_eq!(
        outcome.simulation,
        Some(SimulationOutcome::failed(
            WriteErrorCode::WithdrawWouldViolateHealth,
            Some(45_000)
        ))
    );
    assert_ne!(outcome.simulation, Some(SimulationOutcome::passed(None)));
    assert!(outcome.receipt.is_none());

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
        let outcome = simulate_position(
            &transport,
            &cfg,
            &message(),
            MessageDigest::from_bytes([3u8; 32]),
            &[],
            None,
        );
        assert_eq!(outcome.terminal, simulate_flow::State::ChainFailed);
        assert_eq!(outcome.result_class, class);
        assert_eq!(outcome.error, Some(error));
        assert!(outcome.receipt.is_none());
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
        let task = QuoteFeeTask::new(&transport, &cfg);
        let outcome = task.run(&QuoteFeeRequest::position(message.clone(), None));
        assert_eq!(outcome.terminal, quote_fee_flow::State::PreflightRejected);
        assert_eq!(outcome.result_class, class);
        assert_eq!(outcome.error, Some(error));
        assert!(outcome.fee.is_none());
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
    let task = QuoteFeeTask::new(&transport, &cfg);
    assert_eq!(
        task.run(&QuoteFeeRequest::position(message.clone(), None))
            .into_position_result()
            .completed()
            .unwrap(),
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
    let task = QuoteRentTask::new(&transport, &cfg);
    let zero_bytes = task.run(&QuoteRentRequest::position(0));
    assert_eq!(
        zero_bytes.terminal,
        quote_rent_flow::State::PreflightRejected
    );
    assert_eq!(zero_bytes.error, Some(TxSubmitError::InvalidRequest));
    assert!(zero_bytes.rent.is_none());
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
        let task = QuoteRentTask::new(&transport, &cfg);
        let outcome = task.run(&QuoteRentRequest::position(1032));
        assert_eq!(outcome.terminal, quote_rent_flow::State::PreflightRejected);
        assert_eq!(outcome.result_class, class);
        assert_eq!(outcome.error, Some(error));
        assert!(outcome.rent.is_none());
        assert_eq!(transport.requests().len(), 1);
        let body = transport.request_json(0);
        assert_eq!(body["method"], "getMinimumBalanceForRentExemption");
        assert_eq!(body["params"][0], 1032);
        assert_eq!(body["params"][1]["commitment"], "confirmed");
    }

    // Positive: the exact 10,000,000 lamport bound is accepted per account.
    let transport = ScriptedTransport::new(vec![ok_response(json!(10_000_000u64))]);
    let task = QuoteRentTask::new(&transport, &cfg);
    let outcome = task.run(&QuoteRentRequest::position(3344));
    assert_eq!(outcome.terminal, quote_rent_flow::State::Rent);
    assert_eq!(
        outcome.into_position_result().completed().unwrap(),
        10_000_000
    );
    let body = transport.request_json(0);
    assert_eq!(body["params"][0], 3344);
    assert_eq!(transport.requests()[0].url, ENDPOINT);

    // Rent with an explicit context floor keeps the bare response accepted
    // and rejects a context-bearing response below the floor.
    let transport = ScriptedTransport::new(vec![ok_response(json!(2_000_000u64))]);
    let outcome = QuoteRentTask::new(&transport, &cfg).run(&QuoteRentRequest {
        bytes: 1032,
        min_context_slot: Some(Slot(120)),
        max_lamports: None,
    });
    assert_eq!(outcome.terminal, quote_rent_flow::State::Rent);
    assert_eq!(
        transport.request_json(0)["params"][1]["minContextSlot"],
        120
    );

    let transport = ScriptedTransport::new(vec![ok_response(json!({
        "context": {"slot": 119},
        "value": 2_000_000u64
    }))]);
    let early = QuoteRentTask::new(&transport, &cfg).run(&QuoteRentRequest {
        bytes: 1032,
        min_context_slot: Some(Slot(120)),
        max_lamports: None,
    });
    assert_eq!(early.terminal, quote_rent_flow::State::ContextTooOld);
    assert_eq!(early.result_class, TxSubmitResultClass::Malformed);
    assert_eq!(early.error, Some(TxSubmitError::MalformedResponse));
    assert!(early.rent.is_none());

    let transport = ScriptedTransport::new(vec![ok_response(json!({
        "context": {"slot": 120},
        "value": 2_000_000u64
    }))]);
    let at_floor = QuoteRentTask::new(&transport, &cfg).run(&QuoteRentRequest {
        bytes: 1032,
        min_context_slot: Some(Slot(120)),
        max_lamports: None,
    });
    assert_eq!(at_floor.terminal, quote_rent_flow::State::Rent);
    assert_eq!(at_floor.into_result().unwrap().lamports, 2_000_000);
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
            ReadBlockhashTask::new(&transport, &cfg)
                .run(&ReadBlockhashRequest {
                    min_context_slot: None,
                })
                .error,
            task.get_balance(&wallet()).error,
            QuoteRentTask::new(&transport, &cfg)
                .run(&QuoteRentRequest::position(1032))
                .error,
            QuoteFeeTask::new(&transport, &cfg)
                .run(&QuoteFeeRequest::position(message.clone(), None))
                .error,
            task.get_block_height().error,
            simulate_position(
                &transport,
                &cfg,
                &message,
                MessageDigest::from_bytes([1u8; 32]),
                &before,
                None,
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

#[test]
fn position_context_floor_is_carried_through_blockhash_fee_simulation_and_validated() {
    let cfg = config();
    let message = message();
    let before = before_accounts();
    let digest = MessageDigest::from_bytes([0x24; 32]);
    let signature = fixture_signature();

    // Counterexample: zero floors are refused locally with zero requests.
    let transport = ScriptedTransport::new(Vec::new());
    let zero_blockhash = ReadBlockhashTask::new(&transport, &cfg)
        .run(&ReadBlockhashRequest {
            min_context_slot: Some(Slot(0)),
        })
        .into_position_result();
    assert_eq!(
        zero_blockhash.failure().unwrap().code(),
        "ContractViolation"
    );
    assert_eq!(
        ReadBlockhashTask::new(&transport, &cfg)
            .run(&ReadBlockhashRequest {
                min_context_slot: Some(Slot(0)),
            })
            .terminal,
        read_blockhash_flow::State::ChainFailed
    );
    let zero_fee = QuoteFeeTask::new(&transport, &cfg)
        .run(&QuoteFeeRequest::position(message.clone(), Some(Slot(0))));
    assert_eq!(zero_fee.terminal, quote_fee_flow::State::PreflightRejected);
    assert!(zero_fee.into_position_result().failure().is_some());
    assert!(
        simulate_position(&transport, &cfg, &message, digest, &before, Some(Slot(0)))
            .into_position_result()
            .failure()
            .is_some()
    );
    assert!(transport.requests().is_empty());
    assert!(
        PositionRpcTask::latest_context_floor(Slot(0), Some(Slot(1)), Slot(2))
            .failure()
            .is_some()
    );
    assert!(
        PositionRpcTask::latest_context_floor(Slot(1), Some(Slot(0)), Slot(2))
            .failure()
            .is_some()
    );
    assert!(
        PositionRpcTask::latest_context_floor(Slot(1), Some(Slot(2)), Slot(0))
            .failure()
            .is_some()
    );

    // Blockhash with an explicit floor: response below the floor is rejected.
    let blockhash_body = |slot: u64| {
        ok_response(json!({
            "context": {"slot": slot},
            "value": {
                "blockhash": "11111111111111111111111111111111",
                "lastValidBlockHeight": 1234u64
            }
        }))
    };
    let transport = ScriptedTransport::new(vec![blockhash_body(119)]);
    let early = ReadBlockhashTask::new(&transport, &cfg).run(&ReadBlockhashRequest {
        min_context_slot: Some(Slot(120)),
    });
    assert_eq!(early.terminal, read_blockhash_flow::State::ContextTooOld);
    assert_eq!(
        early.into_position_result().failure().unwrap().code(),
        "SimulationFailed"
    );
    assert_eq!(transport.request_json(0)["method"], "getLatestBlockhash");
    assert_eq!(
        transport.request_json(0)["params"][0]["minContextSlot"],
        120
    );

    let transport = ScriptedTransport::new(vec![blockhash_body(120)]);
    let outcome = ReadBlockhashTask::new(&transport, &cfg).run(&ReadBlockhashRequest {
        min_context_slot: Some(Slot(120)),
    });
    assert_eq!(outcome.terminal, read_blockhash_flow::State::Blockhash);
    let blockhash = outcome.blockhash.expect("blockhash at floor");
    assert_eq!(blockhash.context_slot, Slot(120));
    assert_eq!(transport.requests().len(), 1);
    assert_eq!(transport.requests()[0].url, ENDPOINT);

    // Latest floor combines B, selection review and compiled blockhash context.
    let latest = PositionRpcTask::latest_context_floor(Slot(100), Some(Slot(120)), Slot(130))
        .completed()
        .expect("latest floor");
    assert_eq!(latest, Slot(130));
    let without_review =
        PositionRpcTask::latest_context_floor(Slot(100), None, blockhash.context_slot)
            .completed()
            .unwrap();
    assert_eq!(without_review, Slot(120));

    // Fee query with explicit floor: response below the floor is rejected.
    let fee_body = |slot: u64| ok_response(json!({"context": {"slot": slot}, "value": 5000u64}));
    let transport = ScriptedTransport::new(vec![fee_body(119)]);
    let early_fee = QuoteFeeTask::new(&transport, &cfg)
        .run(&QuoteFeeRequest::position(message.clone(), Some(Slot(120))));
    assert_eq!(early_fee.terminal, quote_fee_flow::State::ContextTooOld);
    assert_eq!(
        early_fee.into_position_result().failure().unwrap().code(),
        "SimulationFailed"
    );
    let fee_request = transport.request_json(0);
    assert_eq!(fee_request["method"], "getFeeForMessage");
    assert_eq!(fee_request["params"][1]["minContextSlot"], 120);
    assert_eq!(
        decode_base64(fee_request["params"][0].as_str().unwrap()),
        wire_message_bytes(),
        "fee query still carries the exact v0 message only"
    );

    let transport = ScriptedTransport::new(vec![fee_body(121)]);
    let fee = QuoteFeeTask::new(&transport, &cfg)
        .run(&QuoteFeeRequest::position(message.clone(), Some(Slot(120))));
    assert_eq!(fee.terminal, quote_fee_flow::State::Fee);
    assert_eq!(fee.into_position_result().completed().unwrap(), 5_000);
    assert_eq!(
        transport.request_json(0)["params"][1]["minContextSlot"],
        120
    );

    // Simulation with the newest floor: 129 < 130 is rejected, 130 passes.
    let transport = ScriptedTransport::new(vec![ok_response(simulation_result(
        Value::Null,
        Some(post_accounts_result(&before)),
        129,
    ))]);
    let floor = PositionRpcTask::latest_context_floor(Slot(100), Some(Slot(120)), Slot(130))
        .completed()
        .expect("latest floor");
    let early_simulation =
        simulate_position(&transport, &cfg, &message, digest, &before, Some(floor));
    assert_eq!(
        early_simulation.terminal,
        simulate_flow::State::ContextTooOld
    );
    assert_eq!(
        early_simulation
            .into_position_result()
            .failure()
            .unwrap()
            .code(),
        "SimulationFailed"
    );
    let simulation_request = transport.request_json(0);
    assert_eq!(simulation_request["method"], "simulateTransaction");
    assert_eq!(simulation_request["params"][1]["minContextSlot"], 130);
    let payload = simulation_request["params"][0].as_str().unwrap();
    assert_eq!(
        inspect_unsigned_envelope(payload).unwrap(),
        wire_message_bytes(),
        "simulation envelope carries the exact v0 message"
    );

    let transport = ScriptedTransport::new(vec![ok_response(simulation_result(
        Value::Null,
        Some(post_accounts_result(&before)),
        130,
    ))]);
    let receipt = simulate_position(&transport, &cfg, &message, digest, &before, Some(floor))
        .into_position_result()
        .completed()
        .expect("simulation at latest floor");
    assert_eq!(receipt.slot(), Slot(130));
    assert_eq!(receipt.account_diffs().len(), before.len());
    let body = transport.request_json(0);
    assert_eq!(body["params"][1]["minContextSlot"], 130);
    assert_eq!(body["params"][1]["commitment"], "confirmed");
    assert_eq!(body["params"][1]["sigVerify"], false);
    assert_eq!(body["params"][1]["replaceRecentBlockhash"], false);
    let requested: Vec<&str> = body["params"][1]["accounts"]["addresses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value.as_str().unwrap())
        .collect();
    let expected: Vec<&str> = before.iter().map(|a| a.address().as_str()).collect();
    assert_eq!(requested, expected);
    assert_eq!(transport.requests()[0].url, ENDPOINT);
    let _ = signature;

    // Legacy methods keep their exact old request shapes (no minContextSlot).
    let transport = ScriptedTransport::new(vec![
        blockhash_body(10),
        fee_body(10),
        ok_response(simulation_result(
            Value::Null,
            Some(post_accounts_result(&before)),
            10,
        )),
    ]);
    assert!(
        ReadBlockhashTask::new(&transport, &cfg)
            .run(&ReadBlockhashRequest {
                min_context_slot: None,
            })
            .blockhash
            .is_some()
    );
    assert!(
        QuoteFeeTask::new(&transport, &cfg)
            .run(&QuoteFeeRequest::position(message.clone(), None))
            .fee
            .is_some()
    );
    assert!(
        simulate_position(&transport, &cfg, &message, digest, &before, None)
            .receipt
            .is_some()
    );
    for index in 0..3 {
        let body = transport.request_json(index);
        assert!(
            body["params"][0].get("minContextSlot").is_none()
                && body["params"][1].get("minContextSlot").is_none(),
            "legacy request {index} must not add a min context floor"
        );
    }
}

#[test]
fn simulation_at_preserves_created_and_closed_post_accounts() {
    let cfg = config();
    let vector = wire_vector();
    let keys = vector["accountKeys"].as_array().unwrap();
    let owner = AccountId::new("11111111111111111111111111111111");
    let before = vec![
        PositionAccountSnapshot::new(
            AccountId::new(keys[0].as_str().unwrap()),
            owner.clone(),
            1_000,
            vec![1, 2, 3],
        )
        .unwrap(),
        PositionAccountSnapshot::new(
            AccountId::new(keys[1].as_str().unwrap()),
            owner.clone(),
            0,
            Vec::new(),
        )
        .unwrap(),
    ];
    let digest = MessageDigest::from_bytes([0x44; 32]);
    let accounts_response = json!([
        Value::Null,
        {
            "lamports": 4_000u64,
            "owner": owner.as_str(),
            "data": ["BAU=", "base64"],
            "executable": false,
            "rentEpoch": 0u64,
        }
    ]);

    // Negative: the old method still rejects null post accounts.
    let transport = ScriptedTransport::new(vec![ok_response(simulation_result(
        Value::Null,
        Some(accounts_response.clone()),
        11,
    ))]);
    let old = simulate_position(&transport, &cfg, &message(), digest, &before, None);
    assert_eq!(old.error, Some(TxSubmitError::MalformedResponse));
    assert!(old.receipt.is_none());

    // Negative: wrong post account count is still rejected by the explicit-floor method.
    let transport = ScriptedTransport::new(vec![ok_response(simulation_result(
        Value::Null,
        Some(json!([Value::Null])),
        11,
    ))]);
    assert!(
        simulate_position(
            &transport,
            &cfg,
            &message(),
            digest,
            &before,
            Some(Slot(10))
        )
        .into_position_result()
        .failure()
        .is_some()
    );

    // Positive: new method represents explicit closure as zero/empty and
    // creation as a present post account with zero before lamports/data.
    let transport = ScriptedTransport::new(vec![ok_response(simulation_result(
        Value::Null,
        Some(accounts_response),
        11,
    ))]);
    let receipt = simulate_position(
        &transport,
        &cfg,
        &message(),
        digest,
        &before,
        Some(Slot(10)),
    )
    .into_position_result()
    .completed()
    .expect("created and closed post accounts");
    assert_eq!(receipt.account_diffs().len(), 2);
    let closed = &receipt.account_diffs()[0];
    assert_eq!(closed.address(), before[0].address());
    assert_eq!(closed.owner(), before[0].owner());
    assert_eq!(closed.lamports_before(), 1_000);
    assert_eq!(closed.lamports_after(), 0);
    assert_eq!(closed.data_before(), &[1, 2, 3]);
    assert!(closed.data_after().is_empty());
    let created = &receipt.account_diffs()[1];
    assert_eq!(created.address(), before[1].address());
    assert_eq!(created.owner(), &owner);
    assert_eq!(created.lamports_before(), 0);
    assert_eq!(created.lamports_after(), 4_000);
    assert!(created.data_before().is_empty());
    assert_eq!(created.data_after(), &[4, 5]);
    let body = transport.request_json(0);
    assert_eq!(body["params"][1]["minContextSlot"], 10);
}
