//! Offline receipt parsing and CCTP V2 event extraction tests.

use serde_json::{Value, json};
use std::cell::RefCell;
use uniclaviger_data::bridge::{BridgeChain, EvmAddress, EvmTransactionHash};
use uniclaviger_evm::{
    BurnMessageEvent, DEPOSIT_FOR_BURN_TOPIC, DecodeAbiBytesOutcome, DecodeAbiBytesTask,
    DepositForBurnEvent, EvmError, EvmHttpRequest, EvmHttpResponse, EvmProfile, EvmProgress,
    EvmReceipt, EvmResultClass, EvmRpcTransport, EvmTransportError, ExtractBurnInput,
    ExtractBurnTask, ExtractDepositInput, ExtractDepositTask, ExtractReceiveInput,
    ExtractReceiveTask, MESSAGE_RECEIVED_TOPIC, MESSAGE_SENT_TOPIC, MessageReceivedEvent,
    ParseReceiptInput, ParseReceiptTask, ReadReceiptTask, ReceiptStatus, resolve_endpoint,
};

const BURN_MESSAGES: &str = include_str!("../../../../fixtures/bridge/messages/burn-messages.json");

struct FakeTransport {
    requests: RefCell<Vec<EvmHttpRequest>>,
    response: Result<EvmHttpResponse, EvmTransportError>,
}

impl FakeTransport {
    fn ok(result: Value) -> Self {
        Self {
            requests: RefCell::new(Vec::new()),
            response: Ok(EvmHttpResponse {
                status: 200,
                body: json!({"jsonrpc": "2.0", "id": 1, "result": result}).to_string(),
            }),
        }
    }

    fn requests(&self) -> Vec<EvmHttpRequest> {
        self.requests.borrow().clone()
    }
}

impl EvmRpcTransport for FakeTransport {
    fn post(&self, request: &EvmHttpRequest) -> Result<EvmHttpResponse, EvmTransportError> {
        self.requests.borrow_mut().push(request.clone());
        self.response.clone()
    }
}

fn encode_hex(bytes: &[u8]) -> String {
    format!(
        "0x{}",
        bytes
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

fn decode_hex(text: &str) -> Vec<u8> {
    let hex = text.strip_prefix("0x").unwrap();
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

fn fixture_message(route: &str, mode: &str) -> (Vec<u8>, String) {
    let root: Value = serde_json::from_str(BURN_MESSAGES).unwrap();
    let vector = root["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|vector| {
            vector["value"]["routeId"].as_str() == Some(route)
                && vector["value"]["mode"].as_str() == Some(mode)
        })
        .expect("message vector");
    (
        decode_hex(vector["value"]["rawHex"].as_str().unwrap()),
        vector["value"]["messageHashKeccak256"]
            .as_str()
            .unwrap()
            .to_string(),
    )
}

fn word_u32(value: u32) -> [u8; 32] {
    let mut word = [0u8; 32];
    word[28..32].copy_from_slice(&value.to_be_bytes());
    word
}

fn word_u64(value: u64) -> [u8; 32] {
    let mut word = [0u8; 32];
    word[24..32].copy_from_slice(&value.to_be_bytes());
    word
}

fn word_u256(value: u64) -> [u8; 32] {
    let mut word = [0u8; 32];
    word[24..32].copy_from_slice(&value.to_be_bytes());
    word
}

fn word_address(address: &EvmAddress) -> [u8; 32] {
    let mut word = [0u8; 32];
    word[12..32].copy_from_slice(&address.bytes());
    word
}

fn abi_bytes(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&word_u64(32));
    out.extend_from_slice(&word_u64(bytes.len() as u64));
    out.extend_from_slice(bytes);
    let padded = (bytes.len() + 31) / 32 * 32;
    out.resize(64 + padded, 0);
    out
}

fn log_json(
    address: &EvmAddress,
    topics: &[[u8; 32]],
    data: &[u8],
    log_index: u64,
    removed: bool,
) -> Value {
    json!({
        "address": address.as_str(),
        "topics": topics.iter().map(|topic| encode_hex(topic)).collect::<Vec<_>>(),
        "data": encode_hex(data),
        "logIndex": format!("0x{log_index:x}"),
        "removed": removed,
    })
}

fn receipt_json(tx_hash: &str, status: u64, logs: Vec<Value>) -> Value {
    json!({
        "transactionHash": tx_hash,
        "blockNumber": "0x10",
        "blockHash": encode_hex(&[0x22; 32]),
        "status": format!("0x{status:x}"),
        "gasUsed": "0x5208",
        "logs": logs,
    })
}

fn hash(byte: u8) -> EvmTransactionHash {
    EvmTransactionHash::parse(&format!("0x{}", format!("{byte:02x}").repeat(32))).unwrap()
}

fn parse_receipt_fixture(value: &Value) -> Result<EvmReceipt, EvmError> {
    ParseReceiptTask::new()
        .run(ParseReceiptInput { value })
        .into_result()
}

fn run_extract_burn(
    profile: &EvmProfile,
    receipt: &EvmReceipt,
) -> Result<BurnMessageEvent, EvmError> {
    ExtractBurnTask::new()
        .run(ExtractBurnInput { profile, receipt })
        .into_result()
}

fn run_extract_deposit(
    profile: &EvmProfile,
    receipt: &EvmReceipt,
) -> Result<DepositForBurnEvent, EvmError> {
    ExtractDepositTask::new()
        .run(ExtractDepositInput { profile, receipt })
        .into_result()
}

fn run_extract_receive(
    profile: &EvmProfile,
    receipt: &EvmReceipt,
) -> Result<MessageReceivedEvent, EvmError> {
    ExtractReceiveTask::new()
        .run(ExtractReceiveInput { profile, receipt })
        .into_result()
}

fn message_sent_receipt(profile: &EvmProfile, message: &[u8]) -> EvmReceipt {
    let log = log_json(
        &profile.message_transmitter_v2(),
        &[MESSAGE_SENT_TOPIC],
        &abi_bytes(message),
        0,
        false,
    );
    parse_receipt_fixture(&receipt_json(hash(0x11).as_str(), 1, vec![log])).unwrap()
}

#[test]
fn parse_receipt_is_strict_and_reports_status_and_logs() {
    let log = log_json(
        &EvmAddress::parse("0x1111111111111111111111111111111111111111").unwrap(),
        &[[0xaa; 32]],
        &[0x01, 0x02, 0x03],
        7,
        false,
    );
    let receipt =
        parse_receipt_fixture(&receipt_json(hash(0x11).as_str(), 1, vec![log.clone()])).unwrap();
    assert_eq!(receipt.transaction_hash(), &hash(0x11));
    assert_eq!(receipt.block_number(), 16);
    assert_eq!(receipt.block_hash(), Some([0x22; 32]));
    assert_eq!(receipt.status(), ReceiptStatus::Success);
    assert_eq!(receipt.gas_used(), 21000);
    assert_eq!(receipt.logs().len(), 1);
    assert_eq!(receipt.logs()[0].topics(), &[[0xaa; 32]]);
    assert_eq!(receipt.logs()[0].data(), &[0x01, 0x02, 0x03]);
    assert_eq!(receipt.logs()[0].log_index(), 7);
    assert!(!receipt.logs()[0].removed());

    let reverted = parse_receipt_fixture(&receipt_json(hash(0x11).as_str(), 0, vec![])).unwrap();
    assert_eq!(reverted.status(), ReceiptStatus::Reverted);
    assert_eq!(
        parse_receipt_fixture(&Value::Null),
        Err(EvmError::ReceiptNotFound)
    );
    assert_eq!(
        parse_receipt_fixture(&json!({"transactionHash": "0x01"})),
        Err(EvmError::MalformedResponse)
    );
    let mut bad_status = receipt_json(hash(0x11).as_str(), 2, vec![]);
    bad_status["status"] = json!("0x2");
    assert_eq!(
        parse_receipt_fixture(&bad_status),
        Err(EvmError::MalformedResponse)
    );
    let mut bad_topic = receipt_json(hash(0x11).as_str(), 1, vec![log]);
    bad_topic["logs"][0]["topics"] = json!(["0x01"]);
    assert_eq!(
        parse_receipt_fixture(&bad_topic),
        Err(EvmError::MalformedResponse)
    );
    let mut bad_index = receipt_json(hash(0x11).as_str(), 1, vec![]);
    bad_index["gasUsed"] = json!("0x01");
    assert_eq!(
        parse_receipt_fixture(&bad_index),
        Err(EvmError::MalformedResponse)
    );
}

#[test]
fn extract_burn_message_matches_frozen_ethereum_and_arbitrum_vectors() {
    let eth = EvmProfile::ethereum_mainnet();
    let (message, expected_hash) =
        fixture_message("ethereum-mainnet->solana-mainnet-beta", "standard");
    let receipt = message_sent_receipt(eth, &message);
    let event = run_extract_burn(eth, &receipt).unwrap();
    assert_eq!(event.emitter(), &eth.message_transmitter_v2());
    assert_eq!(event.log_index(), 0);
    assert_eq!(event.message(), &message[..]);
    assert_eq!(
        format!(
            "0x{}",
            event
                .message_hash()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        ),
        expected_hash
    );
    assert_eq!(event.source_domain(), 0);
    assert_eq!(event.destination_domain(), 5);
    assert_eq!(event.burn_token(), &eth.native_usdc());
    assert_eq!(event.amount().as_u64(), Some(100_000_000));
    assert_eq!(event.max_fee().as_u64(), Some(0));
    assert_eq!(event.min_finality_threshold(), 2000);
    assert_eq!(event.finality_threshold_executed(), 2000);
    assert_eq!(event.expiration_block().as_u64(), Some(25_000_000));

    let arb = EvmProfile::arbitrum_one();
    let (arb_message, arb_hash) = fixture_message("arbitrum-one->solana-mainnet-beta", "standard");
    let arb_receipt = message_sent_receipt(arb, &arb_message);
    let arb_event = run_extract_burn(arb, &arb_receipt).unwrap();
    assert_eq!(arb_event.source_domain(), 3);
    assert_eq!(arb_event.destination_domain(), 5);
    assert_eq!(arb_event.burn_token(), &arb.native_usdc());
    assert_eq!(
        format!(
            "0x{}",
            arb_event
                .message_hash()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        ),
        arb_hash
    );

    assert_eq!(
        run_extract_burn(arb, &receipt),
        Err(EvmError::EventMismatch)
    );
    assert_eq!(
        run_extract_burn(eth, &arb_receipt),
        Err(EvmError::EventMismatch)
    );

    let mut wrong_asset = message.clone();
    wrong_asset[152 + 12..152 + 32].copy_from_slice(&arb.native_usdc().bytes());
    assert_eq!(
        run_extract_burn(eth, &message_sent_receipt(eth, &wrong_asset)),
        Err(EvmError::EventMismatch)
    );

    let mut wrong_domain = message.clone();
    wrong_domain[8..12].copy_from_slice(&3u32.to_be_bytes());
    assert_eq!(
        run_extract_burn(eth, &message_sent_receipt(eth, &wrong_domain)),
        Err(EvmError::EventMismatch)
    );

    let mut short = message.clone();
    short.truncate(100);
    assert_eq!(
        run_extract_burn(eth, &message_sent_receipt(eth, &short)),
        Err(EvmError::EventMismatch)
    );
}

#[test]
fn burn_message_extraction_rejects_wrong_emitter_reverted_removed_and_multiple() {
    let eth = EvmProfile::ethereum_mainnet();
    let (message, _) = fixture_message("ethereum-mainnet->solana-mainnet-beta", "standard");

    let wrong_emitter = EvmAddress::parse("0x1234567890123456789012345678901234567890").unwrap();
    let log = log_json(
        &wrong_emitter,
        &[MESSAGE_SENT_TOPIC],
        &abi_bytes(&message),
        0,
        false,
    );
    let receipt = parse_receipt_fixture(&receipt_json(hash(0x11).as_str(), 1, vec![log])).unwrap();
    assert_eq!(
        run_extract_burn(eth, &receipt),
        Err(EvmError::EventNotFound)
    );

    let log = log_json(
        &eth.message_transmitter_v2(),
        &[[0x77; 32]],
        &abi_bytes(&message),
        0,
        false,
    );
    let receipt = parse_receipt_fixture(&receipt_json(hash(0x11).as_str(), 1, vec![log])).unwrap();
    assert_eq!(
        run_extract_burn(eth, &receipt),
        Err(EvmError::EventNotFound)
    );

    let reverted = parse_receipt_fixture(&receipt_json(hash(0x11).as_str(), 0, vec![])).unwrap();
    assert_eq!(
        run_extract_burn(eth, &reverted),
        Err(EvmError::ReceiptReverted)
    );

    let removed_log = log_json(
        &eth.message_transmitter_v2(),
        &[MESSAGE_SENT_TOPIC],
        &abi_bytes(&message),
        0,
        true,
    );
    let removed =
        parse_receipt_fixture(&receipt_json(hash(0x11).as_str(), 1, vec![removed_log])).unwrap();
    assert_eq!(
        run_extract_burn(eth, &removed),
        Err(EvmError::EventMismatch)
    );

    let duplicate_log = log_json(
        &eth.message_transmitter_v2(),
        &[MESSAGE_SENT_TOPIC],
        &abi_bytes(&message),
        1,
        false,
    );
    let first_log = log_json(
        &eth.message_transmitter_v2(),
        &[MESSAGE_SENT_TOPIC],
        &abi_bytes(&message),
        0,
        false,
    );
    let multiple = parse_receipt_fixture(&receipt_json(
        hash(0x11).as_str(),
        1,
        vec![first_log, duplicate_log],
    ))
    .unwrap();
    assert_eq!(
        run_extract_burn(eth, &multiple),
        Err(EvmError::MultipleEvents)
    );
}

#[test]
fn extract_deposit_for_burn_validates_profile_usdc_and_destination_domain() {
    let eth = EvmProfile::ethereum_mainnet();
    let depositor = EvmAddress::parse("0x1111111111111111111111111111111111111111").unwrap();
    let mut data = Vec::new();
    data.extend_from_slice(&word_u256(100_000_000));
    data.extend_from_slice(&[0x55; 32]);
    data.extend_from_slice(&word_u32(5));
    data.extend_from_slice(&[0x66; 32]);
    data.extend_from_slice(&[0u8; 32]);
    data.extend_from_slice(&word_u256(10_000));
    data.extend_from_slice(&word_u32(2000));
    let topics = [
        DEPOSIT_FOR_BURN_TOPIC,
        word_address(&eth.native_usdc()),
        word_address(&depositor),
    ];
    let log = log_json(&eth.token_messenger_v2(), &topics, &data, 3, false);
    let receipt = parse_receipt_fixture(&receipt_json(hash(0x11).as_str(), 1, vec![log])).unwrap();
    let event = run_extract_deposit(eth, &receipt).unwrap();
    assert_eq!(event.emitter(), &eth.token_messenger_v2());
    assert_eq!(event.log_index(), 3);
    assert_eq!(event.burn_token(), &eth.native_usdc());
    assert_eq!(event.amount().as_u64(), Some(100_000_000));
    assert_eq!(event.depositor(), &depositor);
    assert_eq!(event.mint_recipient(), [0x55; 32]);
    assert_eq!(event.destination_domain(), 5);
    assert_eq!(event.destination_token_messenger(), [0x66; 32]);
    assert_eq!(event.destination_caller(), [0u8; 32]);
    assert_eq!(event.max_fee().as_u64(), Some(10_000));
    assert_eq!(event.min_finality_threshold(), 2000);

    let mut wrong_domain = data.clone();
    wrong_domain[64..96].copy_from_slice(&word_u32(3));
    let log = log_json(&eth.token_messenger_v2(), &topics, &wrong_domain, 0, false);
    let receipt = parse_receipt_fixture(&receipt_json(hash(0x11).as_str(), 1, vec![log])).unwrap();
    assert_eq!(
        run_extract_deposit(eth, &receipt),
        Err(EvmError::EventMismatch)
    );

    let wrong_topics = [
        DEPOSIT_FOR_BURN_TOPIC,
        word_address(&EvmProfile::arbitrum_one().native_usdc()),
        word_address(&depositor),
    ];
    let log = log_json(&eth.token_messenger_v2(), &wrong_topics, &data, 0, false);
    let receipt = parse_receipt_fixture(&receipt_json(hash(0x11).as_str(), 1, vec![log])).unwrap();
    assert_eq!(
        run_extract_deposit(eth, &receipt),
        Err(EvmError::EventMismatch)
    );

    let mut short_data = data.clone();
    short_data.pop();
    let log = log_json(&eth.token_messenger_v2(), &topics, &short_data, 0, false);
    let receipt = parse_receipt_fixture(&receipt_json(hash(0x11).as_str(), 1, vec![log])).unwrap();
    assert_eq!(
        run_extract_deposit(eth, &receipt),
        Err(EvmError::EventMismatch)
    );
}

#[test]
fn extract_receive_event_decodes_body_and_rejects_wrong_destination_domain() {
    let eth = EvmProfile::ethereum_mainnet();
    let caller = EvmAddress::parse("0x1111111111111111111111111111111111111111").unwrap();
    let body = vec![0x42; 228];
    let mut data = Vec::new();
    data.extend_from_slice(&word_u32(5));
    data.extend_from_slice(&[0x33; 32]);
    data.extend_from_slice(&[0x44; 32]);
    data.extend_from_slice(&word_u64(128));
    data.extend_from_slice(&word_u64(body.len() as u64));
    data.extend_from_slice(&body);
    data.resize(160 + (body.len() + 31) / 32 * 32, 0);
    let topics = [
        MESSAGE_RECEIVED_TOPIC,
        word_address(&caller),
        word_u64(9),
        word_u32(0),
    ];
    let log = log_json(&eth.message_transmitter_v2(), &topics, &data, 4, false);
    let receipt = parse_receipt_fixture(&receipt_json(hash(0x11).as_str(), 1, vec![log])).unwrap();
    let event = run_extract_receive(eth, &receipt).unwrap();
    assert_eq!(event.emitter(), &eth.message_transmitter_v2());
    assert_eq!(event.log_index(), 4);
    assert_eq!(event.caller(), &caller);
    assert_eq!(event.source_domain(), 5);
    assert_eq!(event.nonce(), 9);
    assert_eq!(event.sender(), [0x33; 32]);
    assert_eq!(event.destination_domain(), 0);
    assert_eq!(event.recipient(), [0x44; 32]);
    assert_eq!(event.message_body(), &body[..]);

    let wrong_topics = [
        MESSAGE_RECEIVED_TOPIC,
        word_address(&caller),
        word_u64(9),
        word_u32(3),
    ];
    let log = log_json(
        &eth.message_transmitter_v2(),
        &wrong_topics,
        &data,
        0,
        false,
    );
    let receipt = parse_receipt_fixture(&receipt_json(hash(0x11).as_str(), 1, vec![log])).unwrap();
    assert_eq!(
        run_extract_receive(eth, &receipt),
        Err(EvmError::EventMismatch)
    );

    let wrong_source = {
        let mut wrong = data.clone();
        wrong[0..32].copy_from_slice(&word_u32(0));
        wrong
    };
    let log = log_json(
        &eth.message_transmitter_v2(),
        &topics,
        &wrong_source,
        0,
        false,
    );
    let receipt = parse_receipt_fixture(&receipt_json(hash(0x11).as_str(), 1, vec![log])).unwrap();
    assert_eq!(
        run_extract_receive(eth, &receipt),
        Err(EvmError::EventMismatch)
    );

    let wrong_offset = {
        let mut wrong = data.clone();
        wrong[96..128].copy_from_slice(&word_u64(64));
        wrong
    };
    let log = log_json(
        &eth.message_transmitter_v2(),
        &topics,
        &wrong_offset,
        0,
        false,
    );
    let receipt = parse_receipt_fixture(&receipt_json(hash(0x11).as_str(), 1, vec![log])).unwrap();
    assert_eq!(
        run_extract_receive(eth, &receipt),
        Err(EvmError::EventMismatch)
    );
}

#[test]
fn task_transaction_receipt_checks_hash_and_preserves_failures() {
    let eth = EvmProfile::ethereum_mainnet();
    let expected = hash(0x11);
    let receipt_value = receipt_json(expected.as_str(), 1, vec![]);
    let transport = FakeTransport::ok(receipt_value);
    let task = ReadReceiptTask::new(
        &transport,
        eth,
        resolve_endpoint(eth, eth.public_rpc_default()).unwrap(),
    )
    .unwrap();
    let outcome = task.run(&expected);
    assert_eq!(outcome.result_class, EvmResultClass::Complete);
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::ReceiptParsed);
    assert_eq!(outcome.result.unwrap().transaction_hash(), &expected);
    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    let body: Value = serde_json::from_str(&requests[0].body).unwrap();
    assert_eq!(body["method"], "eth_getTransactionReceipt");
    assert_eq!(body["params"], json!([expected.as_str()]));

    let transport = FakeTransport::ok(Value::Null);
    let task = ReadReceiptTask::new(
        &transport,
        eth,
        resolve_endpoint(eth, eth.public_rpc_default()).unwrap(),
    )
    .unwrap();
    let outcome = task.run(&expected);
    assert_eq!(outcome.error, Some(EvmError::ReceiptNotFound));
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::ResponseReceived);

    let other = hash(0x22);
    let transport = FakeTransport::ok(receipt_json(other.as_str(), 1, vec![]));
    let task = ReadReceiptTask::new(
        &transport,
        eth,
        resolve_endpoint(eth, eth.public_rpc_default()).unwrap(),
    )
    .unwrap();
    let outcome = task.run(&expected);
    assert_eq!(outcome.error, Some(EvmError::TransactionMismatch));
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::Decoded);

    let transport = FakeTransport {
        requests: RefCell::new(Vec::new()),
        response: Ok(EvmHttpResponse {
            status: 429,
            body: String::new(),
        }),
    };
    let task = ReadReceiptTask::new(
        &transport,
        eth,
        resolve_endpoint(eth, eth.public_rpc_default()).unwrap(),
    )
    .unwrap();
    let outcome = task.run(&expected);
    assert_eq!(outcome.error, Some(EvmError::RateLimited));
    assert_eq!(outcome.chain, BridgeChain::EthereumMainnet);
    assert_eq!(outcome.progress, EvmProgress::ResponseReceived);
}

#[test]
fn decode_abi_bytes_operation_decodes_dynamic_message_payload_and_rejects_malformed() {
    let raw = fixture_message("ethereum-mainnet->solana-mainnet-beta", "standard").0;
    let encoded = abi_bytes(&raw);
    assert_eq!(
        DecodeAbiBytesTask::new().run(&encoded),
        DecodeAbiBytesOutcome::Decoded { bytes: raw.clone() }
    );
    assert_eq!(
        DecodeAbiBytesTask::new().run(&abi_bytes(&[])),
        DecodeAbiBytesOutcome::Decoded { bytes: Vec::new() }
    );
    let mut wrong_offset = encoded.clone();
    wrong_offset[..32].copy_from_slice(&word_u64(64));
    assert_eq!(
        DecodeAbiBytesTask::new().run(&wrong_offset),
        DecodeAbiBytesOutcome::Rejected
    );
    let mut trailing = encoded.clone();
    trailing.push(0);
    assert_eq!(
        DecodeAbiBytesTask::new().run(&trailing),
        DecodeAbiBytesOutcome::Rejected
    );
    let mut non_zero_padding = encoded;
    let last = non_zero_padding.len() - 1;
    non_zero_padding[last] = 1;
    assert_eq!(
        DecodeAbiBytesTask::new().run(&non_zero_padding),
        DecodeAbiBytesOutcome::Rejected
    );
    assert_eq!(
        DecodeAbiBytesTask::new().run(&[]),
        DecodeAbiBytesOutcome::Rejected
    );
}
