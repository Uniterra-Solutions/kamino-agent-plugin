use base64::Engine as _;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};
use uniclaviger_component_task_contract::contracts::TaskKind;
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::shapes::{Network, Slot};
use uniclaviger_data::write::{
    MessageDigest, SignatureBytes, SignedTransaction, SimulationOutcome, UnsignedMessage,
    WriteErrorCode,
};
use uniclaviger_kernel::{IGNORE_TARGET, MachineSpec, REJECT_TARGET, validate_machine};

use crate::task::TxSubmitResultClass;
use crate::{
    CHECK_SIGNATURE_STATUS_TASK_KIND, Commitment, QuoteFeeRequest, QuoteFeeTask, QuoteRentRequest,
    QuoteRentTask, ReadBlockhashRequest, ReadBlockhashTask, RpcHttpRequest, RpcHttpResponse,
    RpcTransportError, SUBMIT_TRANSACTION_TASK_KIND, SendOutcome, SignatureStatus, SimulateRequest,
    SimulateTask, SolanaRpcTransport, TxSubmitConfig, TxSubmitError, TxSubmitTask, quote_fee_flow,
    quote_rent_flow, read_blockhash_flow, simulate_flow, tx_submit_flow,
};

fn simulate(
    transport: &ScriptedTransport,
    cfg: &TxSubmitConfig,
    message: &UnsignedMessage,
) -> crate::SimulateOutcome {
    SimulateTask::new(transport, cfg).run(&SimulateRequest::new(
        message.clone(),
        MessageDigest::from_bytes([0x11; 32]),
    ))
}

fn fixture(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/rpc")
        .join(name);
    let raw = fs::read_to_string(path).unwrap_or_else(|error| panic!("read fixture: {error}"));
    serde_json::from_str(&raw).expect("parse fixture")
}

fn scripted_responses() -> Value {
    fixture("scripted-responses.json")
}

fn response_from_fixture(doc: &Value, name: &str) -> Result<RpcHttpResponse, RpcTransportError> {
    let entry = doc["responses"]
        .get(name)
        .unwrap_or_else(|| panic!("missing scripted response {name}"));
    if let Some(kind) = entry.get("transportError").and_then(Value::as_str) {
        return Err(match kind {
            "timeout" => RpcTransportError::Timeout,
            "connection_failed" => RpcTransportError::ConnectionFailed,
            "connection_reset" => RpcTransportError::ConnectionReset,
            other => panic!("unknown transport error fixture {other}"),
        });
    }
    let status = entry["status"].as_u64().expect("fixture status") as u16;
    let body = match entry.get("body").expect("fixture body") {
        Value::String(text) => text.clone(),
        value => serde_json::to_string(value).expect("serialize fixture body"),
    };
    Ok(RpcHttpResponse { status, body })
}

struct ScriptedTransport {
    queued: RefCell<VecDeque<Result<RpcHttpResponse, RpcTransportError>>>,
    requests: RefCell<Vec<RpcHttpRequest>>,
}

impl ScriptedTransport {
    fn from_names(doc: &Value, names: &[&str]) -> Self {
        let queued = names
            .iter()
            .map(|name| response_from_fixture(doc, name))
            .collect();
        Self {
            queued: RefCell::new(queued),
            requests: RefCell::new(Vec::new()),
        }
    }

    fn from_json_bodies(bodies: Vec<Value>) -> Self {
        let queued = bodies
            .into_iter()
            .map(|body| {
                Ok(RpcHttpResponse {
                    status: 200,
                    body: serde_json::to_string(&body).unwrap(),
                })
            })
            .collect();
        Self {
            queued: RefCell::new(queued),
            requests: RefCell::new(Vec::new()),
        }
    }

    fn requests(&self) -> Vec<RpcHttpRequest> {
        self.requests.borrow().clone()
    }
}

impl SolanaRpcTransport for ScriptedTransport {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        self.requests.borrow_mut().push(request.clone());
        self.queued
            .borrow_mut()
            .pop_front()
            .expect("scripted transport has a response for every request")
    }
}

fn config(network: Network, commitment: Commitment) -> TxSubmitConfig {
    TxSubmitConfig::new(network, "https://rpc.invalid.test", commitment).unwrap()
}

fn mainnet() -> TxSubmitConfig {
    config(Network::MainnetBeta, Commitment::Confirmed)
}

fn unsigned() -> UnsignedMessage {
    UnsignedMessage::new(vec![1, 2, 3, 4]).unwrap()
}

fn fixture_signature(doc: &Value) -> SignatureBytes {
    SignatureBytes::parse_base58(doc["signatureBase58"].as_str().unwrap()).unwrap()
}

fn signed(doc: &Value) -> SignedTransaction {
    SignedTransaction::new(
        vec![1, 2, 3],
        fixture_signature(doc),
        MessageDigest::from_bytes([7u8; 32]),
    )
    .unwrap()
}

fn other_signed(doc: &Value) -> SignedTransaction {
    let mut signature = fixture_signature(doc).bytes();
    signature[0] ^= 0x01;
    SignedTransaction::new(
        vec![9, 9, 9],
        SignatureBytes::from_bytes(signature),
        MessageDigest::from_bytes([8u8; 32]),
    )
    .unwrap()
}

fn request_json(request: &RpcHttpRequest) -> Value {
    serde_json::from_str(&request.body).expect("request body is JSON")
}

#[test]
fn latest_blockhash_uses_explicit_commitment_and_parses_context() {
    let doc = scripted_responses();
    let transport = ScriptedTransport::from_names(&doc, &["latest_blockhash"]);
    let cfg = mainnet();
    let outcome = ReadBlockhashTask::new(&transport, &cfg).run(&ReadBlockhashRequest {
        min_context_slot: None,
    });
    assert_eq!(outcome.terminal, read_blockhash_flow::State::Blockhash);
    assert_eq!(outcome.result_class, TxSubmitResultClass::Complete);
    let blockhash = outcome.blockhash.unwrap();
    assert_eq!(
        blockhash.blockhash,
        "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v"
    );
    assert_eq!(blockhash.last_valid_block_height, 1234);
    assert_eq!(blockhash.context_slot, Slot(900));

    let requests = transport.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, "https://rpc.invalid.test");
    let body = request_json(&requests[0]);
    assert_eq!(body["method"], "getLatestBlockhash");
    assert_eq!(body["params"][0]["commitment"], "confirmed");
    assert!(body["params"][0].get("minContextSlot").is_none());

    let finalized_transport = ScriptedTransport::from_names(&doc, &["latest_blockhash"]);
    let finalized = config(Network::MainnetBeta, Commitment::Finalized);
    let finalized_outcome =
        ReadBlockhashTask::new(&finalized_transport, &finalized).run(&ReadBlockhashRequest {
            min_context_slot: None,
        });
    assert!(finalized_outcome.blockhash.is_some());
    assert_eq!(
        request_json(&finalized_transport.requests()[0])["params"][0]["commitment"],
        "finalized"
    );
}

#[test]
fn non_mainnet_is_rejected_with_zero_requests_for_every_method() {
    let doc = scripted_responses();
    let signed = signed(&doc);
    let signature = fixture_signature(&doc);
    for network in [Network::Devnet, Network::Testnet] {
        let transport = ScriptedTransport::from_names(&doc, &[]);
        let cfg = config(network, Commitment::Confirmed);
        let mut task = TxSubmitTask::new(&transport, &cfg);
        let outcomes = [
            ReadBlockhashTask::new(&transport, &cfg)
                .run(&ReadBlockhashRequest {
                    min_context_slot: None,
                })
                .error,
            simulate(&transport, &cfg, &unsigned()).error,
            task.send_transaction(&signed).error,
            task.resend_same_bytes(&signed).error,
            task.get_signature_statuses(&[signature]).error,
            task.get_block_height().error,
            QuoteRentTask::new(&transport, &cfg)
                .run(&QuoteRentRequest::new(1032))
                .error,
            QuoteFeeTask::new(&transport, &cfg)
                .run(&QuoteFeeRequest::new(unsigned(), None))
                .error,
            task.get_balance(&uniclaviger_data::shapes::WalletAddress::from_bytes(
                [7u8; 32],
            ))
            .error,
        ];
        for error in outcomes {
            assert_eq!(error, Some(TxSubmitError::UnsupportedNetwork));
        }
        assert!(
            transport.requests().is_empty(),
            "non-mainnet must issue zero requests"
        );
    }
}

#[test]
fn rpc_failure_classes_never_become_empty_success() {
    let doc = scripted_responses();
    let cases = [
        (
            "latest_blockhash_missing_context",
            TxSubmitResultClass::Malformed,
            TxSubmitError::MalformedResponse,
        ),
        (
            "jsonrpc_error",
            TxSubmitResultClass::Refused,
            TxSubmitError::JsonRpcError { code: -32602 },
        ),
        (
            "malformed_json",
            TxSubmitResultClass::Malformed,
            TxSubmitError::MalformedResponse,
        ),
        (
            "http_rate_limited",
            TxSubmitResultClass::RateLimited,
            TxSubmitError::RateLimited,
        ),
        (
            "http_server_error",
            TxSubmitResultClass::ServerError,
            TxSubmitError::ServerError,
        ),
        (
            "http_rejected",
            TxSubmitResultClass::Refused,
            TxSubmitError::HttpRejected { status: 404 },
        ),
        (
            "transport_timeout",
            TxSubmitResultClass::TimedOut,
            TxSubmitError::Timeout,
        ),
        (
            "transport_connection_failed",
            TxSubmitResultClass::ConnectionFailed,
            TxSubmitError::ConnectionFailed,
        ),
        (
            "transport_connection_reset",
            TxSubmitResultClass::ConnectionReset,
            TxSubmitError::ConnectionReset,
        ),
    ];
    for (name, class, error) in cases {
        let transport = ScriptedTransport::from_names(&doc, &[name]);
        let cfg = mainnet();
        let outcome = ReadBlockhashTask::new(&transport, &cfg).run(&ReadBlockhashRequest {
            min_context_slot: None,
        });
        assert_eq!(outcome.result_class, class, "{name}");
        assert_eq!(
            outcome.terminal,
            read_blockhash_flow::State::ChainFailed,
            "{name}"
        );
        assert_eq!(outcome.error, Some(error), "{name}");
        assert!(
            outcome.blockhash.is_none(),
            "{name}: failure must not yield a result"
        );
        assert_eq!(transport.requests().len(), 1, "{name}");
        assert!(matches!(
            outcome.into_process_result(),
            ProcessResult::Failed(_)
        ));
    }
}

#[test]
fn simulate_transaction_sends_unsigned_flags_and_classifies_passed_failed_logs() {
    let doc = scripted_responses();
    let transport = ScriptedTransport::from_names(
        &doc,
        &[
            "simulate_passed",
            "simulate_withdraw_too_large",
            "simulate_log_error",
            "simulate_generic_failure",
            "simulate_malformed_missing_err",
        ],
    );
    let cfg = mainnet();
    let message = unsigned();

    let passed = simulate(&transport, &cfg, &message);
    assert_eq!(passed.terminal, simulate_flow::State::Receipt);
    assert_eq!(passed.result_class, TxSubmitResultClass::Complete);
    assert_eq!(
        passed.simulation,
        Some(SimulationOutcome::passed(Some(12345)))
    );
    assert_eq!(
        passed.receipt.as_ref().expect("passed receipt").outcome(),
        &SimulationOutcome::passed(Some(12345))
    );
    let body = request_json(&transport.requests()[0]);
    assert_eq!(body["method"], "simulateTransaction");
    let mut envelope = vec![1u8];
    envelope.extend_from_slice(&[0u8; 64]);
    envelope.extend_from_slice(message.bytes());
    assert_eq!(
        body["params"][0],
        base64::engine::general_purpose::STANDARD.encode(envelope)
    );
    assert_ne!(
        body["params"][0], "AQIDBA==",
        "simulate must not send bare message"
    );
    assert_eq!(body["params"][1]["encoding"], "base64");
    assert_eq!(body["params"][1]["sigVerify"], false);
    assert_eq!(body["params"][1]["replaceRecentBlockhash"], false);
    assert_eq!(body["params"][1]["commitment"], "confirmed");

    let too_large = simulate(&transport, &cfg, &message);
    assert_eq!(too_large.terminal, simulate_flow::State::ProgramRejected);
    assert_eq!(
        too_large.simulation,
        Some(SimulationOutcome::failed(
            WriteErrorCode::WithdrawWouldViolateHealth,
            Some(45000)
        ))
    );
    let log_error = simulate(&transport, &cfg, &message);
    assert_eq!(log_error.terminal, simulate_flow::State::ProgramRejected);
    assert_eq!(
        log_error.simulation,
        Some(SimulationOutcome::failed(
            WriteErrorCode::InsufficientLiquidity,
            Some(21000)
        ))
    );
    let generic = simulate(&transport, &cfg, &message);
    assert_eq!(generic.terminal, simulate_flow::State::ProgramRejected);
    assert_eq!(
        generic.simulation,
        Some(SimulationOutcome::failed(
            WriteErrorCode::SimulationFailed,
            None
        ))
    );
    let malformed = simulate(&transport, &cfg, &message);
    assert_eq!(malformed.terminal, simulate_flow::State::ChainFailed);
    assert_eq!(malformed.result_class, TxSubmitResultClass::Malformed);
    assert_eq!(malformed.error, Some(TxSubmitError::MalformedResponse));
    assert!(malformed.receipt.is_none());
}

#[test]
fn simulate_envelope_derives_signature_count_from_legacy_and_v0_headers() {
    let cfg = mainnet();
    let rpc_ok = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": {"context": {"slot": 7}, "value": {"err": null, "logs": [], "unitsConsumed": 5}}
    });
    let cases: [(&str, Vec<u8>, usize, Vec<u8>); 4] = [
        ("legacy-1", vec![1, 0, 0, 0xaa], 1, vec![1, 0, 0, 0xaa]),
        (
            "legacy-2",
            vec![2, 0, 0, 0xaa, 0xbb],
            2,
            vec![2, 0, 0, 0xaa, 0xbb],
        ),
        (
            "v0-1",
            vec![0x80, 1, 0, 0, 0xaa],
            1,
            vec![0x80, 1, 0, 0, 0xaa],
        ),
        (
            "v0-2",
            vec![0x80, 2, 0, 0, 0xaa, 0xbb],
            2,
            vec![0x80, 2, 0, 0, 0xaa, 0xbb],
        ),
    ];
    for (name, message_bytes, expected_count, raw_message) in cases {
        let message = UnsignedMessage::new(message_bytes).unwrap();
        let transport = ScriptedTransport::from_json_bodies(vec![rpc_ok.clone()]);
        let outcome = simulate(&transport, &cfg, &message).into_result().unwrap();
        assert_eq!(outcome, SimulationOutcome::passed(Some(5)), "{name}");
        let body = request_json(&transport.requests()[0]);
        let payload = base64::engine::general_purpose::STANDARD
            .decode(body["params"][0].as_str().unwrap())
            .unwrap();
        let mut expected = vec![u8::try_from(expected_count).unwrap()];
        for _ in 0..expected_count {
            expected.extend_from_slice(&[0u8; 64]);
        }
        expected.extend_from_slice(&raw_message);
        assert_eq!(payload, expected, "{name}");
        assert_eq!(payload.len(), 1 + expected_count * 64 + raw_message.len());
        assert!(payload.len() <= 1_232, "{name}");
    }

    // A 2-signer message that would exceed 1,232 bytes is rejected locally.
    let mut oversized = vec![2u8];
    oversized.resize(1_232, 0x11);
    let oversized = UnsignedMessage::new(oversized).unwrap();
    let transport = ScriptedTransport::from_json_bodies(vec![rpc_ok.clone()]);
    let outcome = simulate(&transport, &cfg, &oversized);
    assert_eq!(outcome.terminal, simulate_flow::State::ChainFailed);
    assert_eq!(outcome.result_class, TxSubmitResultClass::Failed);
    assert_eq!(outcome.error, Some(TxSubmitError::InvalidRequest));
    assert!(transport.requests().is_empty());

    // Zero required signatures and truncated v0 headers are rejected locally.
    for invalid in [vec![0u8, 1, 2], vec![0x80u8], vec![0x81u8, 1, 2, 3]] {
        let message = UnsignedMessage::new(invalid).unwrap();
        let transport = ScriptedTransport::from_json_bodies(vec![rpc_ok.clone()]);
        let outcome = simulate(&transport, &cfg, &message);
        assert_eq!(outcome.error, Some(TxSubmitError::InvalidRequest));
        assert!(transport.requests().is_empty());
    }
}

#[test]
fn simulate_detailed_captures_rpc_error_message_logs_and_units() {
    let cfg = mainnet();
    let message = unsigned();

    // Real captured top-level sanitize error shape.
    let rpc_error = json!({
        "jsonrpc": "2.0",
        "error": {
            "code": -32602,
            "message": "invalid transaction: Transaction failed to sanitize accounts offsets correctly"
        },
        "id": 1
    });
    let transport = ScriptedTransport::from_json_bodies(vec![rpc_error]);
    let detailed = simulate(&transport, &cfg, &message);
    assert_eq!(detailed.terminal, simulate_flow::State::ChainFailed);
    assert_eq!(
        detailed.error,
        Some(TxSubmitError::JsonRpcError { code: -32602 })
    );
    let diagnostic = detailed.diagnostic.expect("structured RPC diagnostic");
    assert_eq!(diagnostic.rpc_error_code, Some(-32602));
    assert_eq!(
        diagnostic.rpc_error_message.as_deref(),
        Some("invalid transaction: Transaction failed to sanitize accounts offsets correctly")
    );
    assert!(diagnostic.logs.is_empty());

    // Program error with logs and units.
    let program_error = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": {
            "context": {"slot": 9},
            "value": {
                "err": {"InstructionError": [0, {"Custom": 1}]},
                "logs": [
                    "Program TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA invoke [2]",
                    "Program TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA failed: custom program error: 0x1"
                ],
                "unitsConsumed": 41763
            }
        }
    });
    let transport = ScriptedTransport::from_json_bodies(vec![program_error]);
    let detailed = simulate(&transport, &cfg, &message);
    assert_eq!(detailed.terminal, simulate_flow::State::ProgramRejected);
    assert!(matches!(
        detailed.simulation,
        Some(SimulationOutcome::Failed { .. })
    ));
    let diagnostic = detailed.diagnostic.expect("structured program diagnostic");
    assert_eq!(diagnostic.rpc_error_code, None);
    assert_eq!(
        diagnostic.simulation_err.as_deref(),
        Some("{\"InstructionError\":[0,{\"Custom\":1}]}")
    );
    assert_eq!(diagnostic.logs.len(), 2);
    assert_eq!(diagnostic.units_consumed, Some(41763));
}

#[test]
fn simulation_classification_table_covers_r7_error_names() {
    let table = fixture("classification.json");
    let cases = table["cases"].as_array().expect("classification cases");
    assert!(cases.len() >= 30);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let expected = case["expectedCode"].as_str().unwrap();
        let body = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {
                "context": {"slot": 77},
                "value": {
                    "err": {"InstructionError": [0, {"Custom": 1}]},
                    "logs": ["Program log: Error Code: ", name, " tail"],
                    "unitsConsumed": 321
                }
            }
        });
        // Fold the error name into one log line.
        let mut body = body;
        body["result"]["value"]["logs"] = json!([format!("Program log: Error Code: {name}")]);
        let transport = ScriptedTransport::from_json_bodies(vec![body]);
        let cfg = mainnet();
        let outcome = simulate(&transport, &cfg, &unsigned());
        assert_eq!(outcome.terminal, simulate_flow::State::ProgramRejected);
        let result = outcome.simulation.expect("simulation observation");
        match result {
            SimulationOutcome::Failed {
                error,
                units_consumed,
            } => {
                assert_eq!(units_consumed, Some(321), "{name}");
                let actual = serde_json::to_value(error).unwrap();
                assert_eq!(
                    actual.as_str(),
                    Some(expected),
                    "{name}: error classification"
                );
            }
            other => panic!("{name}: expected failed outcome, got {other:?}"),
        }
    }
}

#[test]
fn send_only_transmits_frozen_bytes_and_classifies_outcomes() {
    let doc = scripted_responses();
    let signed = signed(&doc);

    let transport = ScriptedTransport::from_names(
        &doc,
        &[
            "send_accepted",
            "send_accepted",
            "send_already_processed",
            "send_blockhash_expired",
            "send_preflight_insufficient_liquidity",
            "send_signature_mismatch",
            "send_unknown_rpc_error",
        ],
    );
    let cfg = mainnet();
    let mut task = TxSubmitTask::new(&transport, &cfg);

    let accepted = task.send_transaction(&signed);
    assert_eq!(accepted.result_class, TxSubmitResultClass::Complete);
    assert_eq!(
        accepted.result,
        Some(SendOutcome::Accepted {
            signature: signed.signature()
        })
    );
    let first_request = transport.requests()[0].clone();
    let first_body = request_json(&first_request);
    assert_eq!(first_body["method"], "sendTransaction");
    assert_eq!(first_body["params"][0], "AQID");
    assert_eq!(first_body["params"][1]["encoding"], "base64");
    assert_eq!(first_body["params"][1]["skipPreflight"], false);
    assert_eq!(first_body["params"][1]["preflightCommitment"], "confirmed");
    assert_eq!(first_body["params"][1]["maxRetries"], 0);

    let resent = task.resend_same_bytes(&signed);
    assert_eq!(
        resent.result,
        Some(SendOutcome::Accepted {
            signature: signed.signature()
        })
    );
    assert_eq!(
        transport.requests()[1],
        first_request,
        "resend must send identical bytes"
    );

    let duplicate = task.send_transaction(&signed);
    assert_eq!(
        duplicate.result,
        Some(SendOutcome::DuplicateAccepted {
            signature: signed.signature()
        })
    );
    let expired = task.send_transaction(&signed);
    assert_eq!(
        expired.result,
        Some(SendOutcome::Rejected {
            code: WriteErrorCode::BlockhashExpired
        })
    );
    let preflight = task.send_transaction(&signed);
    assert_eq!(
        preflight.result,
        Some(SendOutcome::Rejected {
            code: WriteErrorCode::InsufficientLiquidity
        })
    );
    let mismatch = task.send_transaction(&signed);
    assert_eq!(mismatch.result_class, TxSubmitResultClass::Failed);
    assert_eq!(mismatch.error, Some(TxSubmitError::SignatureMismatch));
    assert!(mismatch.result.is_none());
    let unknown = task.send_transaction(&signed);
    assert_eq!(unknown.result_class, TxSubmitResultClass::Refused);
    assert_eq!(
        unknown.error,
        Some(TxSubmitError::JsonRpcError { code: -32009 })
    );
    assert!(unknown.result.is_none());
}

#[test]
fn resend_rejects_changed_bytes_without_any_request() {
    let doc = scripted_responses();
    let signed = signed(&doc);
    let changed = other_signed(&doc);

    // Resend before any send is refused locally.
    let transport = ScriptedTransport::from_names(&doc, &[]);
    let cfg = mainnet();
    let mut task = TxSubmitTask::new(&transport, &cfg);
    let early = task.resend_same_bytes(&signed);
    assert_eq!(early.result_class, TxSubmitResultClass::Failed);
    assert_eq!(early.error, Some(TxSubmitError::ResendMismatch));
    assert!(early.result.is_none());
    assert!(transport.requests().is_empty());

    // After a frozen send, different bytes are refused locally.
    let transport = ScriptedTransport::from_names(&doc, &["send_accepted"]);
    let cfg = mainnet();
    let mut task = TxSubmitTask::new(&transport, &cfg);
    assert!(task.send_transaction(&signed).result.is_some());
    let before = transport.requests().len();
    let changed_resend = task.resend_same_bytes(&changed);
    assert_eq!(changed_resend.error, Some(TxSubmitError::ResendMismatch));
    let changed_send = task.send_transaction(&changed);
    assert_eq!(changed_send.error, Some(TxSubmitError::ResendMismatch));
    assert_eq!(transport.requests().len(), before);
}

#[test]
fn ambiguous_send_keeps_frozen_bytes_for_same_bytes_resend() {
    let doc = scripted_responses();
    let signed = signed(&doc);
    let changed = other_signed(&doc);
    let transport = ScriptedTransport::from_names(
        &doc,
        &["transport_timeout", "send_accepted", "http_rate_limited"],
    );
    let cfg = mainnet();
    let mut task = TxSubmitTask::new(&transport, &cfg);

    let timeout = task.send_transaction(&signed);
    assert_eq!(timeout.result_class, TxSubmitResultClass::TimedOut);
    assert_eq!(timeout.error, Some(TxSubmitError::Timeout));
    assert!(timeout.result.is_none());

    let rejected_change = task.send_transaction(&changed);
    assert_eq!(rejected_change.error, Some(TxSubmitError::ResendMismatch));
    assert_eq!(transport.requests().len(), 1);

    let resent = task.resend_same_bytes(&signed);
    assert_eq!(
        resent.result,
        Some(SendOutcome::Accepted {
            signature: signed.signature()
        })
    );
    assert_eq!(transport.requests().len(), 2);
    assert_eq!(transport.requests()[0].body, transport.requests()[1].body);

    let rate_limited = task.send_transaction(&signed);
    assert_eq!(rate_limited.result_class, TxSubmitResultClass::RateLimited);
    assert_eq!(rate_limited.error, Some(TxSubmitError::RateLimited));
    assert!(rate_limited.result.is_none());

    // Connection reset / server errors are classified on send too.
    for (name, class, error) in [
        (
            "transport_connection_reset",
            TxSubmitResultClass::ConnectionReset,
            TxSubmitError::ConnectionReset,
        ),
        (
            "http_server_error",
            TxSubmitResultClass::ServerError,
            TxSubmitError::ServerError,
        ),
    ] {
        let transport = ScriptedTransport::from_names(&doc, &[name]);
        let cfg = mainnet();
        let mut task = TxSubmitTask::new(&transport, &cfg);
        let outcome = task.send_transaction(&signed);
        assert_eq!(outcome.result_class, class);
        assert_eq!(outcome.error, Some(error));
        assert!(outcome.result.is_none());
    }
}

#[test]
fn signature_statuses_classify_processed_confirmed_finalized_failed_absent_unknown() {
    let doc = scripted_responses();
    let signatures: Vec<SignatureBytes> = (0..6u8)
        .map(|index| SignatureBytes::from_bytes([index + 1; 64]))
        .collect();
    let transport = ScriptedTransport::from_names(
        &doc,
        &[
            "status_all",
            "status_wrong_length",
            "status_missing_context",
        ],
    );
    let cfg = mainnet();
    let task = TxSubmitTask::new(&transport, &cfg);

    let outcome = task.get_signature_statuses(&signatures);
    assert_eq!(outcome.result_class, TxSubmitResultClass::Complete);
    let statuses = outcome.result.unwrap();
    assert_eq!(statuses.context_slot, Slot(1000));
    assert_eq!(
        statuses.statuses,
        vec![
            SignatureStatus::Processed {
                slot: Slot(990),
                confirmations: Some(0)
            },
            SignatureStatus::Confirmed {
                slot: Slot(991),
                confirmations: Some(3)
            },
            SignatureStatus::Finalized {
                slot: Slot(992),
                confirmations: None
            },
            SignatureStatus::Failed {
                slot: Slot(993),
                error: WriteErrorCode::SimulationFailed
            },
            SignatureStatus::NotFound,
            SignatureStatus::Unknown {
                slot: Some(Slot(995))
            },
        ]
    );
    let body = request_json(&transport.requests()[0]);
    assert_eq!(body["method"], "getSignatureStatuses");
    assert_eq!(body["params"][0].as_array().unwrap().len(), 6);
    assert_eq!(body["params"][1]["searchTransactionHistory"], true);

    let wrong_len = task.get_signature_statuses(&signatures[..1]);
    assert_eq!(wrong_len.result_class, TxSubmitResultClass::Malformed);
    assert_eq!(wrong_len.error, Some(TxSubmitError::MalformedResponse));
    assert!(wrong_len.result.is_none());

    let missing_context = task.get_signature_statuses(&signatures[..1]);
    assert_eq!(missing_context.result_class, TxSubmitResultClass::Malformed);
    assert_eq!(
        missing_context.error,
        Some(TxSubmitError::MalformedResponse)
    );

    // Empty and oversized batches are rejected locally with zero requests.
    let transport = ScriptedTransport::from_names(&doc, &[]);
    let cfg = mainnet();
    let task = TxSubmitTask::new(&transport, &cfg);
    let empty = task.get_signature_statuses(&[]);
    assert_eq!(empty.result_class, TxSubmitResultClass::Failed);
    assert_eq!(empty.error, Some(TxSubmitError::InvalidRequest));
    assert!(empty.result.is_none());
    let too_many = task.get_signature_statuses(&vec![signatures[0]; 257]);
    assert_eq!(too_many.error, Some(TxSubmitError::InvalidRequest));
    assert!(transport.requests().is_empty());
}

#[test]
fn rent_block_height_and_fee_queries_parse_answers_and_reject_failures() {
    let doc = scripted_responses();
    let transport = ScriptedTransport::from_names(
        &doc,
        &[
            "rent_1032",
            "rent_3344",
            "block_height",
            "block_height_malformed",
            "fee_message",
            "fee_unavailable",
        ],
    );
    let cfg = mainnet();
    let task = TxSubmitTask::new(&transport, &cfg);
    let rent_task = QuoteRentTask::new(&transport, &cfg);

    let rent_1032 = rent_task.run(&QuoteRentRequest::new(1032));
    assert_eq!(
        rent_1032.rent,
        Some(crate::RentExemption {
            bytes: 1032,
            lamports: 6_960_000
        })
    );
    let body = request_json(&transport.requests()[0]);
    assert_eq!(body["method"], "getMinimumBalanceForRentExemption");
    assert_eq!(body["params"][0], 1032);
    assert_eq!(body["params"][1]["commitment"], "confirmed");

    let rent_3344 = rent_task.run(&QuoteRentRequest::new(3344));
    assert_eq!(
        rent_3344.rent,
        Some(crate::RentExemption {
            bytes: 3344,
            lamports: 22_561_920
        })
    );

    let height = task.get_block_height();
    assert_eq!(height.result, Some(12345));
    assert_eq!(
        request_json(&transport.requests()[2])["method"],
        "getBlockHeight"
    );

    let malformed_height = task.get_block_height();
    assert_eq!(
        malformed_height.result_class,
        TxSubmitResultClass::Malformed
    );
    assert_eq!(
        malformed_height.error,
        Some(TxSubmitError::MalformedResponse)
    );
    assert!(malformed_height.result.is_none());

    let message = unsigned();
    let fee_task = QuoteFeeTask::new(&transport, &cfg);
    let fee = fee_task.run(&QuoteFeeRequest::new(message.clone(), None));
    assert_eq!(
        fee.fee,
        Some(crate::FeeQuote {
            lamports: 5000,
            context_slot: Slot(1100)
        })
    );
    let fee_body = request_json(&transport.requests()[4]);
    assert_eq!(fee_body["method"], "getFeeForMessage");
    assert_eq!(fee_body["params"][0], "AQIDBA==");
    assert_eq!(fee_body["params"][1]["encoding"], "base64");

    let unavailable = fee_task.run(&QuoteFeeRequest::new(message, None));
    assert_eq!(unavailable.result_class, TxSubmitResultClass::Failed);
    assert_eq!(unavailable.error, Some(TxSubmitError::FeeUnavailable));
    assert!(unavailable.fee.is_none());

    let transport = ScriptedTransport::from_names(&doc, &[]);
    let cfg = mainnet();
    let rent_task = QuoteRentTask::new(&transport, &cfg);
    let zero = rent_task.run(&QuoteRentRequest::new(0));
    assert_eq!(zero.result_class, TxSubmitResultClass::Failed);
    assert_eq!(zero.error, Some(TxSubmitError::InvalidRequest));
    assert!(zero.rent.is_none());
    assert!(transport.requests().is_empty());

    let transport = ScriptedTransport::from_names(&doc, &["transport_timeout"]);
    let rent_task = QuoteRentTask::new(&transport, &cfg);
    let rent_timeout = rent_task.run(&QuoteRentRequest::new(1032));
    assert_eq!(rent_timeout.result_class, TxSubmitResultClass::TimedOut);
    assert_eq!(rent_timeout.error, Some(TxSubmitError::Timeout));
    assert!(rent_timeout.rent.is_none());
}

fn declared_target<'a>(spec: &'a MachineSpec, state: &str, event: &str) -> Option<&'a str> {
    spec.transitions
        .iter()
        .find(|transition| transition.from == state && transition.event == event)
        .map(|transition| transition.target)
}

fn declared_step(target: &str) -> Option<&str> {
    if target == REJECT_TARGET || target == IGNORE_TARGET {
        None
    } else {
        Some(target)
    }
}

#[test]
fn task_machine_and_error_mappings_are_consistent() {
    let spec = &tx_submit_flow::SPEC;
    validate_machine(spec).unwrap();
    assert!(
        spec.open.is_empty(),
        "tx_submit_flow must close open states with explicit reject cells"
    );
    for state in tx_submit_flow::State::ALL {
        for event in tx_submit_flow::Event::ALL {
            let declared = declared_target(spec, state.name(), event.name());
            if !spec.terminal.contains(&state.name()) {
                assert!(
                    declared.is_some(),
                    "missing explicit cell ({}, {})",
                    state.name(),
                    event.name()
                );
            }
            assert_eq!(
                state.step(*event).map(tx_submit_flow::State::name),
                declared.and_then(declared_step),
                "cell ({}, {}) disagrees with declaration",
                state.name(),
                event.name()
            );
            if spec.terminal.contains(&state.name()) {
                assert_eq!(
                    state.step(*event),
                    None,
                    "terminal state {} must not accept {}",
                    state.name(),
                    event.name()
                );
            }
        }
    }
    assert_eq!(
        tx_submit_flow::State::Accepted.step(tx_submit_flow::Event::Accept),
        Some(tx_submit_flow::State::Dispatching)
    );
    assert_eq!(
        tx_submit_flow::State::Dispatching.step(tx_submit_flow::Event::Dispatch),
        Some(tx_submit_flow::State::Receiving)
    );
    assert_eq!(
        tx_submit_flow::State::Receiving.step(tx_submit_flow::Event::Receive),
        Some(tx_submit_flow::State::Decoding)
    );
    assert_eq!(
        tx_submit_flow::State::Decoding.step(tx_submit_flow::Event::DecodeOk),
        Some(tx_submit_flow::State::Finalizing)
    );
    assert_eq!(
        tx_submit_flow::State::Finalizing.step(tx_submit_flow::Event::ReachComplete),
        Some(tx_submit_flow::State::Complete)
    );
    for state in tx_submit_flow::State::ALL {
        if let Some(class) = TxSubmitResultClass::from_terminal(*state) {
            assert_eq!(class.terminal_state(), *state);
        }
    }
    let blockhash_spec = &read_blockhash_flow::SPEC;
    validate_machine(blockhash_spec).unwrap();
    assert!(
        blockhash_spec.open.is_empty(),
        "read_blockhash_flow must close open states with explicit reject cells"
    );
    for state in read_blockhash_flow::State::ALL {
        for event in read_blockhash_flow::Event::ALL {
            let declared = declared_target(blockhash_spec, state.name(), event.name());
            if !blockhash_spec.terminal.contains(&state.name()) {
                assert!(
                    declared.is_some(),
                    "missing explicit cell ({}, {})",
                    state.name(),
                    event.name()
                );
            }
            assert_eq!(
                state.step(*event).map(read_blockhash_flow::State::name),
                declared.and_then(declared_step),
                "cell ({}, {}) disagrees with declaration",
                state.name(),
                event.name()
            );
            if blockhash_spec.terminal.contains(&state.name()) {
                assert_eq!(
                    state.step(*event),
                    None,
                    "terminal state {} must not accept {}",
                    state.name(),
                    event.name()
                );
            }
        }
    }
    assert_eq!(
        read_blockhash_flow::State::Accepted.step(read_blockhash_flow::Event::Accept),
        Some(read_blockhash_flow::State::Dispatching)
    );
    assert_eq!(
        read_blockhash_flow::State::Decoding.step(read_blockhash_flow::Event::DecodeContextTooOld),
        Some(read_blockhash_flow::State::Finalizing)
    );
    assert_eq!(
        read_blockhash_flow::State::Finalizing.step(read_blockhash_flow::Event::ReachContextTooOld),
        Some(read_blockhash_flow::State::ContextTooOld)
    );
    let fee_spec = &quote_fee_flow::SPEC;
    validate_machine(fee_spec).unwrap();
    assert!(
        fee_spec.open.is_empty(),
        "quote_fee_flow must close open states with explicit reject cells"
    );
    for state in quote_fee_flow::State::ALL {
        for event in quote_fee_flow::Event::ALL {
            let declared = declared_target(fee_spec, state.name(), event.name());
            if !fee_spec.terminal.contains(&state.name()) {
                assert!(
                    declared.is_some(),
                    "missing explicit cell ({}, {})",
                    state.name(),
                    event.name()
                );
            }
            assert_eq!(
                state.step(*event).map(quote_fee_flow::State::name),
                declared.and_then(declared_step),
                "cell ({}, {}) disagrees with declaration",
                state.name(),
                event.name()
            );
            if fee_spec.terminal.contains(&state.name()) {
                assert_eq!(
                    state.step(*event),
                    None,
                    "terminal state {} must not accept {}",
                    state.name(),
                    event.name()
                );
            }
        }
    }
    assert_eq!(
        quote_fee_flow::State::Decoding.step(quote_fee_flow::Event::DecodeContextTooOld),
        Some(quote_fee_flow::State::Finalizing)
    );
    assert_eq!(
        quote_fee_flow::State::Finalizing.step(quote_fee_flow::Event::ReachContextTooOld),
        Some(quote_fee_flow::State::ContextTooOld)
    );
    assert_eq!(
        quote_fee_flow::State::Finalizing.step(quote_fee_flow::Event::ReachPreflightRejected),
        Some(quote_fee_flow::State::PreflightRejected)
    );
    let rent_spec = &quote_rent_flow::SPEC;
    validate_machine(rent_spec).unwrap();
    assert!(
        rent_spec.open.is_empty(),
        "quote_rent_flow must close open states with explicit reject cells"
    );
    for state in quote_rent_flow::State::ALL {
        for event in quote_rent_flow::Event::ALL {
            let declared = declared_target(rent_spec, state.name(), event.name());
            if !rent_spec.terminal.contains(&state.name()) {
                assert!(
                    declared.is_some(),
                    "missing explicit cell ({}, {})",
                    state.name(),
                    event.name()
                );
            }
            assert_eq!(
                state.step(*event).map(quote_rent_flow::State::name),
                declared.and_then(declared_step),
                "cell ({}, {}) disagrees with declaration",
                state.name(),
                event.name()
            );
            if rent_spec.terminal.contains(&state.name()) {
                assert_eq!(
                    state.step(*event),
                    None,
                    "terminal state {} must not accept {}",
                    state.name(),
                    event.name()
                );
            }
        }
    }
    assert_eq!(
        quote_rent_flow::State::Decoding.step(quote_rent_flow::Event::DecodeContextTooOld),
        Some(quote_rent_flow::State::Finalizing)
    );
    assert_eq!(
        quote_rent_flow::State::Finalizing.step(quote_rent_flow::Event::ReachContextTooOld),
        Some(quote_rent_flow::State::ContextTooOld)
    );
    assert_eq!(
        quote_rent_flow::State::Finalizing.step(quote_rent_flow::Event::ReachPreflightRejected),
        Some(quote_rent_flow::State::PreflightRejected)
    );
    let simulate_spec = &simulate_flow::SPEC;
    validate_machine(simulate_spec).unwrap();
    assert!(
        simulate_spec.open.is_empty(),
        "simulate_flow must close open states with explicit reject cells"
    );
    for state in simulate_flow::State::ALL {
        for event in simulate_flow::Event::ALL {
            let declared = declared_target(simulate_spec, state.name(), event.name());
            if !simulate_spec.terminal.contains(&state.name()) {
                assert!(
                    declared.is_some(),
                    "missing explicit cell ({}, {})",
                    state.name(),
                    event.name()
                );
            }
            assert_eq!(
                state.step(*event).map(simulate_flow::State::name),
                declared.and_then(declared_step),
                "cell ({}, {}) disagrees with declaration",
                state.name(),
                event.name()
            );
            if simulate_spec.terminal.contains(&state.name()) {
                assert_eq!(
                    state.step(*event),
                    None,
                    "terminal state {} must not accept {}",
                    state.name(),
                    event.name()
                );
            }
        }
    }
    assert_eq!(
        simulate_flow::State::Accepted.step(simulate_flow::Event::Accept),
        Some(simulate_flow::State::Dispatching)
    );
    assert_eq!(
        simulate_flow::State::Decoding.step(simulate_flow::Event::DecodeContextTooOld),
        Some(simulate_flow::State::Finalizing)
    );
    assert_eq!(
        simulate_flow::State::Decoding.step(simulate_flow::Event::DecodeProgramRejected),
        Some(simulate_flow::State::Finalizing)
    );
    assert_eq!(
        simulate_flow::State::Finalizing.step(simulate_flow::Event::ReachReceipt),
        Some(simulate_flow::State::Receipt)
    );
    assert_eq!(
        simulate_flow::State::Finalizing.step(simulate_flow::Event::ReachContextTooOld),
        Some(simulate_flow::State::ContextTooOld)
    );
    assert_eq!(
        simulate_flow::State::Finalizing.step(simulate_flow::Event::ReachProgramRejected),
        Some(simulate_flow::State::ProgramRejected)
    );
    assert_eq!(
        simulate_flow::State::Finalizing.step(simulate_flow::Event::ReachChainFailed),
        Some(simulate_flow::State::ChainFailed)
    );
    assert_eq!(SUBMIT_TRANSACTION_TASK_KIND, TaskKind::SubmitTransaction);
    assert_eq!(
        CHECK_SIGNATURE_STATUS_TASK_KIND,
        TaskKind::CheckSignatureStatus
    );
    assert_eq!(
        TxSubmitError::UnsupportedNetwork.write_error_code(),
        WriteErrorCode::UnsupportedNetwork
    );
    assert_eq!(
        TxSubmitError::BlockhashExpired.write_error_code(),
        WriteErrorCode::BlockhashExpired
    );
    assert_eq!(
        TxSubmitError::Timeout.write_error_code(),
        WriteErrorCode::SubmitUnknown
    );
    assert!(TxSubmitConfig::new(Network::MainnetBeta, "", Commitment::Confirmed).is_err());
    assert!(TxSubmitConfig::new(Network::MainnetBeta, "ws://bad", Commitment::Confirmed).is_err());
}
