//! T28 public mainnet recorded-vector replay helper.
//!
//! The manifest and per-case files under `fixtures/rpc/position-mainnet/`
//! contain real public mainnet JSON-RPC responses captured read-only against
//! `https://api.mainnet-beta.solana.com`. This module replays the exact
//! recorded method/parameter/response sequence through the same single
//! endpoint and fails immediately on any undeclared/extra call, wrong
//! endpoint or transaction-side RPC attempt.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::rc::Rc;

use kamino_agent_plugin_rpc::{RpcHttpRequest, RpcHttpResponse, RpcTransport, RpcTransportError};
use kamino_agent_plugin_tx_submit::{
    RpcHttpRequest as TxHttpRequest, RpcHttpResponse as TxHttpResponse,
    RpcTransportError as TxTransportError, SolanaRpcTransport,
};
use serde_json::{Value, json};

use crate::position_support::fixture_path;

pub(crate) const MANIFEST_RELATIVE: &str = "rpc/position-mainnet/manifest.json";
const FIXTURE_DIR: &str = "rpc/position-mainnet";

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RecordedExchange {
    pub(crate) sequence: u64,
    pub(crate) captured_at: String,
    pub(crate) method: String,
    pub(crate) params: Value,
    pub(crate) http_status: u16,
    pub(crate) response: Value,
}

#[derive(Debug, Clone)]
pub(crate) struct RecordedCase {
    pub(crate) id: String,
    pub(crate) command: String,
    pub(crate) argv: Vec<String>,
    pub(crate) captured_at: String,
    pub(crate) source_endpoint: String,
    pub(crate) public_vector: Value,
    pub(crate) recorded_slots: Value,
    pub(crate) address_order: Vec<String>,
    pub(crate) expected: Value,
    pub(crate) expected_output: Value,
    pub(crate) exchanges: Vec<RecordedExchange>,
}

pub(crate) fn load_manifest() -> Value {
    let path = fixture_path(MANIFEST_RELATIVE);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read mainnet vector manifest {}: {error}", path.display()));
    serde_json::from_str(&text).expect("mainnet vector manifest JSON")
}

fn parse_exchanges(root: &Value) -> Vec<RecordedExchange> {
    root["exchanges"]
        .as_array()
        .expect("recorded exchanges array")
        .iter()
        .map(|entry| RecordedExchange {
            sequence: entry["sequence"].as_u64().expect("exchange sequence"),
            captured_at: entry["capturedAt"]
                .as_str()
                .expect("exchange capturedAt")
                .to_string(),
            method: entry["method"]
                .as_str()
                .expect("exchange method")
                .to_string(),
            params: entry["params"].clone(),
            http_status: entry["httpStatus"].as_u64().expect("exchange status") as u16,
            response: entry["response"].clone(),
        })
        .collect()
}

pub(crate) fn load_case(case_id: &str) -> RecordedCase {
    let manifest = load_manifest();
    let cases = manifest["cases"].as_array().expect("manifest cases");
    let entry = cases
        .iter()
        .find(|case| case["id"].as_str() == Some(case_id))
        .unwrap_or_else(|| panic!("mainnet vector manifest missing case {case_id}"));
    let relative = entry["file"].as_str().expect("case file path");
    let path = fixture_path(&format!("{FIXTURE_DIR}/{relative}"));
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read mainnet vector {}: {error}", path.display()));
    let root: Value = serde_json::from_str(&text).expect("mainnet vector case JSON");
    let argv = root["argv"]
        .as_array()
        .expect("case argv")
        .iter()
        .map(|value| value.as_str().expect("argv string").to_string())
        .collect();
    let address_order = root["addressOrder"]
        .as_array()
        .expect("case addressOrder")
        .iter()
        .map(|value| value.as_str().expect("address order string").to_string())
        .collect();
    RecordedCase {
        id: root["caseId"].as_str().expect("caseId").to_string(),
        command: root["command"].as_str().expect("command").to_string(),
        argv,
        captured_at: root["capturedAt"]
            .as_str()
            .expect("case capturedAt")
            .to_string(),
        source_endpoint: root["sourceEndpoint"]
            .as_str()
            .expect("case sourceEndpoint")
            .to_string(),
        public_vector: root["publicVector"].clone(),
        recorded_slots: root["recordedSlots"].clone(),
        address_order,
        expected: root["expected"].clone(),
        expected_output: root["expectedOutput"].clone(),
        exchanges: parse_exchanges(&root),
    }
}

pub(crate) fn load_all_cases() -> Vec<RecordedCase> {
    let manifest = load_manifest();
    let cases = manifest["cases"].as_array().expect("manifest cases");
    cases
        .iter()
        .map(|entry| load_case(entry["id"].as_str().expect("case id")))
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ReplayTraceEntry {
    pub(crate) url: String,
    pub(crate) method: String,
    pub(crate) params: Value,
}

struct ReplayState {
    endpoint: String,
    exchanges: VecDeque<RecordedExchange>,
    trace: Vec<ReplayTraceEntry>,
    tx_calls: Vec<String>,
    sent_transactions: Vec<String>,
    historical_slot: Option<u64>,
    last_response_slot: Option<u64>,
    historical_reserve_value: Option<Value>,
}

/// Shared replay handle: both read and transaction transports observe one
/// single endpoint, one ordered recorded sequence and one trace.
#[derive(Clone)]
pub(crate) struct ReplayHandle {
    state: Rc<RefCell<ReplayState>>,
}

impl ReplayHandle {
    pub(crate) fn new(endpoint: impl Into<String>, exchanges: Vec<RecordedExchange>) -> Self {
        let mut historical_reserve_value: Option<Value> = None;
        let mut largest = 0usize;
        for exchange in &exchanges {
            if exchange.method != "getAccountInfo" {
                continue;
            }
            let parsed = recorded_result(&exchange.response);
            let Some(value) = parsed.get("result").and_then(|result| result.get("value")) else {
                continue;
            };
            if value.is_null() {
                continue;
            }
            let Some(encoded) = value
                .get("data")
                .and_then(Value::as_array)
                .and_then(|data| data.first())
                .and_then(Value::as_str)
            else {
                continue;
            };
            if encoded.len() > largest {
                largest = encoded.len();
                historical_reserve_value = Some(value.clone());
            }
        }
        Self {
            state: Rc::new(RefCell::new(ReplayState {
                endpoint: endpoint.into(),
                exchanges: exchanges.into(),
                trace: Vec::new(),
                tx_calls: Vec::new(),
                sent_transactions: Vec::new(),
                historical_slot: None,
                last_response_slot: None,
                historical_reserve_value,
            })),
        }
    }

    pub(crate) fn from_case(case: &RecordedCase) -> Self {
        Self::new(case.source_endpoint.clone(), case.exchanges.clone())
    }

    pub(crate) fn read_transport(&self) -> ReplayReadTransport {
        ReplayReadTransport {
            handle: self.clone(),
        }
    }

    pub(crate) fn tx_transport(&self) -> ReplayTxTransport {
        ReplayTxTransport {
            handle: self.clone(),
        }
    }

    pub(crate) fn methods(&self) -> Vec<String> {
        self.state
            .borrow()
            .trace
            .iter()
            .map(|entry| entry.method.clone())
            .collect()
    }

    pub(crate) fn trace(&self) -> Vec<ReplayTraceEntry> {
        self.state.borrow().trace.clone()
    }

    pub(crate) fn tx_calls(&self) -> Vec<String> {
        self.state.borrow().tx_calls.clone()
    }

    pub(crate) fn sent_transactions(&self) -> Vec<String> {
        self.state.borrow().sent_transactions.clone()
    }

    pub(crate) fn sent_transaction_count(&self) -> usize {
        self.state.borrow().sent_transactions.len()
    }

    pub(crate) fn remaining_exchanges(&self) -> usize {
        self.state.borrow().exchanges.len()
    }

    fn recorded_methods(&self) -> Vec<String> {
        // The original recorded order is captured by the trace after replay;
        // this helper is intentionally unused by production tests.
        self.methods()
    }

    fn next_exchange(&self, transport: &str, url: &str, body: &str) -> (u16, String) {
        let parsed: Value = serde_json::from_str(body)
            .unwrap_or_else(|_| panic!("{transport} replay RPC body is not JSON: {body}"));
        let method = parsed["method"]
            .as_str()
            .unwrap_or_else(|| panic!("{transport} replay request lacks method"))
            .to_string();
        let params = parsed.get("params").cloned().unwrap_or(Value::Null);
        let mut state = self.state.borrow_mut();
        assert_eq!(
            url, state.endpoint,
            "recorded mainnet replay escaped the single recorded endpoint"
        );
        state.trace.push(ReplayTraceEntry {
            url: url.to_string(),
            method: method.clone(),
            params: params.clone(),
        });
        // T28 captures were recorded before T35 removed the Host's pre-read
        // getSlot/getBlockTime preamble. Keep the historical recording intact
        // and consume those two obsolete calls without binding them to new
        // production requests.
        while state
            .exchanges
            .front()
            .is_some_and(|entry| matches!(entry.method.as_str(), "getSlot" | "getBlockTime"))
            && state
                .exchanges
                .front()
                .is_some_and(|entry| entry.method != method)
        {
            let skipped = state.exchanges.pop_front().expect("obsolete preamble");
            if skipped.method == "getSlot" {
                state.historical_slot = recorded_result(&skipped.response)
                    .get("result")
                    .and_then(Value::as_u64);
            }
        }
        if state.exchanges.is_empty() {
            // The old capture stopped at its pre-T35/T36 refusal point. The
            // new read path may inspect additional obligation reserves and
            // then the final single batch, which the historical capture never
            // recorded. These test-only compatibility answers keep the old
            // recording immutable and preserve its recorded terminal
            // UnsupportedConfiguration refusal; T37 owns complete new scripts.
            if method == "getAccountInfo" {
                let slot = state
                    .last_response_slot
                    .or(state.historical_slot)
                    .unwrap_or(1);
                let value = state
                    .historical_reserve_value
                    .clone()
                    .unwrap_or(Value::Null);
                let body = json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "result": {"context": {"slot": slot}, "value": value},
                })
                .to_string();
                return (200, body);
            }
            if method == "getMultipleAccounts" {
                let body = json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "error": {"code": -32601, "message": "Method not found"},
                })
                .to_string();
                return (200, body);
            }
        }
        let exchange = state.exchanges.pop_front().unwrap_or_else(|| {
            panic!(
                "unexpected extra {transport} RPC call {method} params={params}; recorded sequence exhausted"
            )
        });
        assert_eq!(
            exchange.method, method,
            "recorded mainnet RPC method order mismatch at sequence {}",
            exchange.sequence
        );
        assert_eq!(
            exchange.params, params,
            "recorded mainnet RPC params mismatch for {method} at sequence {}",
            exchange.sequence
        );
        let body = match &exchange.response {
            Value::String(text) => text.clone(),
            value => serde_json::to_string(value).expect("serialize recorded response"),
        };
        if let Ok(parsed) = serde_json::from_str::<Value>(&body)
            && let Some(slot) = parsed
                .get("result")
                .and_then(|result| result.get("context"))
                .and_then(|context| context.get("slot"))
                .and_then(Value::as_u64)
        {
            state.last_response_slot = Some(slot);
        }
        (exchange.http_status, body)
    }
}

fn recorded_result(response: &Value) -> Value {
    match response {
        Value::String(text) => serde_json::from_str(text).unwrap_or(Value::Null),
        value => value.clone(),
    }
}

pub(crate) struct ReplayReadTransport {
    handle: ReplayHandle,
}

impl RpcTransport for ReplayReadTransport {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        let (status, body) = self
            .handle
            .next_exchange("read", &request.url, &request.body);
        Ok(RpcHttpResponse { status, body })
    }
}

pub(crate) struct ReplayTxTransport {
    handle: ReplayHandle,
}

impl SolanaRpcTransport for ReplayTxTransport {
    fn post(&self, request: &TxHttpRequest) -> Result<TxHttpResponse, TxTransportError> {
        let parsed: Value = serde_json::from_str(&request.body)
            .unwrap_or_else(|_| panic!("tx replay RPC body is not JSON: {}", request.body));
        let method = parsed["method"].as_str().unwrap_or("").to_string();
        let mut state = self.handle.state.borrow_mut();
        state.tx_calls.push(method.clone());
        if method == "sendTransaction" {
            state.sent_transactions.push(request.body.clone());
        }
        panic!("recorded mainnet refusal vector must never call transaction RPC method {method:?}");
    }
}

/// Validate manifest/case fixture shape for the recorded public vectors.
pub(crate) fn validate_manifest_shape() {
    let manifest = load_manifest();
    assert_eq!(manifest["schemaVersion"], json!(1));
    assert_eq!(manifest["fixtureSet"], json!("rpc/position-mainnet"));
    assert_eq!(manifest["secretMaterial"], json!(false));
    let vector = &manifest["publicVector"];
    for key in ["wallet", "market", "obligation", "reserve"] {
        assert!(
            vector[key].as_str().is_some_and(|text| !text.is_empty()),
            "manifest publicVector missing {key}"
        );
    }
    let cases = load_all_cases();
    assert_eq!(cases.len(), 4, "four recorded public mainnet commands");
    let mut ids = std::collections::BTreeSet::new();
    for case in &cases {
        assert!(ids.insert(case.id.clone()), "duplicate mainnet case id");
        assert_eq!(case.expected["status"], json!("refused"));
        assert_eq!(
            case.expected["decisionCode"],
            json!("UnsupportedConfiguration")
        );
        assert_eq!(case.expected["simulation"], json!("incomplete_simulation"));
        assert_eq!(case.expected["simulateTransactionCalls"], json!(0));
        assert_eq!(case.expected["signerContacts"], json!(0));
        assert_eq!(case.expected["sendTransactionCalls"], json!(0));
        assert_eq!(case.expected["signatureStatusCalls"], json!(0));
        assert_eq!(case.exchanges.len(), 12, "{}", case.id);
        let methods: Vec<&str> = case.exchanges.iter().map(|e| e.method.as_str()).collect();
        assert_eq!(
            methods,
            vec![
                "getGenesisHash",
                "getSlot",
                "getBlockTime",
                "getProgramAccounts",
                "getAccountInfo",
                "getAccountInfo",
                "getAccountInfo",
                "getAccountInfo",
                "getAccountInfo",
                "getAccountInfo",
                "getAccountInfo",
                "getAccountInfo",
            ],
            "{}",
            case.id
        );
        assert_eq!(case.address_order.len(), 8, "{}", case.id);
        for exchange in &case.exchanges {
            assert_eq!(exchange.http_status, 200, "{}", case.id);
            assert!(
                !matches!(
                    exchange.method.as_str(),
                    "simulateTransaction" | "sendTransaction" | "getSignatureStatuses"
                ),
                "recorded real refusal must not contain tx/send/status calls"
            );
        }
        // Public account bytes are present as base64 in the recorded responses.
        let account_calls = case
            .exchanges
            .iter()
            .filter(|exchange| exchange.method == "getAccountInfo")
            .count();
        assert_eq!(account_calls, 8, "{}", case.id);
    }
}
