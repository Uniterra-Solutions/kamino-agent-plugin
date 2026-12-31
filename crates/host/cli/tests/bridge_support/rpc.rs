#![allow(dead_code)]
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use serde_json::{Value, json};
use uniclaviger_data::shapes::WalletAddress;
use uniclaviger_data::write::SignatureBytes;
use uniclaviger_evm::{
    DecodeTransactionInput, DecodeTransactionTask, EvmHttpRequest, EvmHttpResponse,
    EvmRpcTransport, EvmTransportError,
};
use uniclaviger_rpc::{RpcHttpRequest, RpcHttpResponse, RpcTransport, RpcTransportError};
use uniclaviger_tx_submit::{
    RpcHttpRequest as TxHttpRequest, RpcHttpResponse as TxHttpResponse,
    RpcTransportError as TxTransportError, SolanaRpcTransport,
};

use super::wire::{base64_decode, first_solana_signature, hex_decode, request_method};

#[derive(Debug, Clone)]
pub enum ScriptReply {
    Result(Value),
    Error { code: i64, message: String },
    Http { status: u16, body: String },
    Timeout,
    ConnectionFailed,
    ConnectionReset,
}

impl ScriptReply {
    pub fn ok(result: Value) -> Self {
        Self::Result(result)
    }
    pub fn error(code: i64, message: &str) -> Self {
        Self::Error {
            code,
            message: message.to_string(),
        }
    }
    pub fn http(status: u16, body: impl Into<String>) -> Self {
        Self::Http {
            status,
            body: body.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvmTraceEntry {
    pub url: String,
    pub method: String,
    pub params: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SolanaTraceEntry {
    pub url: String,
    pub method: String,
    pub params: Value,
}

struct EvmState {
    eth_url: String,
    arb_url: String,
    eth_chain_id: u64,
    arb_chain_id: u64,
    queues: BTreeMap<(String, String), VecDeque<ScriptReply>>,
    common: BTreeMap<String, VecDeque<ScriptReply>>,
    trace: Vec<EvmTraceEntry>,
    sent: Vec<Vec<u8>>,
    last_sent_hash: Option<String>,
    auto_receipt_logs: Option<Vec<Value>>,
}

#[derive(Clone)]
pub struct ScriptedEvm {
    inner: Rc<RefCell<EvmState>>,
}

impl ScriptedEvm {
    pub fn new(eth_url: &str, arb_url: &str) -> Self {
        Self {
            inner: Rc::new(RefCell::new(EvmState {
                eth_url: eth_url.to_string(),
                arb_url: arb_url.to_string(),
                eth_chain_id: 1,
                arb_chain_id: 42_161,
                queues: BTreeMap::new(),
                common: BTreeMap::new(),
                trace: Vec::new(),
                sent: Vec::new(),
                last_sent_hash: None,
                auto_receipt_logs: None,
            })),
        }
    }
    pub fn set_auto_receipt_success(&self, logs: Vec<Value>) {
        self.inner.borrow_mut().auto_receipt_logs = Some(logs);
    }
    pub fn set_auto_receipt_reverted(&self) {
        self.inner.borrow_mut().auto_receipt_logs = Some(Vec::new());
        self.inner.borrow_mut().queues.insert(
            ("__never__".to_string(), "__never__".to_string()),
            VecDeque::new(),
        );
    }
    pub fn push(&self, method: &str, reply: ScriptReply) {
        self.inner
            .borrow_mut()
            .common
            .entry(method.to_string())
            .or_default()
            .push_back(reply);
    }
    pub fn push_on(&self, url: &str, method: &str, reply: ScriptReply) {
        self.inner
            .borrow_mut()
            .queues
            .entry((url.to_string(), method.to_string()))
            .or_default()
            .push_back(reply);
    }
    pub fn trace(&self) -> Vec<EvmTraceEntry> {
        self.inner.borrow().trace.clone()
    }
    pub fn methods(&self) -> Vec<String> {
        self.inner
            .borrow()
            .trace
            .iter()
            .map(|entry| entry.method.clone())
            .collect()
    }
    pub fn count_method(&self, method: &str) -> usize {
        self.inner
            .borrow()
            .trace
            .iter()
            .filter(|entry| entry.method == method)
            .count()
    }
    pub fn sent_transactions(&self) -> Vec<Vec<u8>> {
        self.inner.borrow().sent.clone()
    }
    pub fn clear_trace(&self) {
        let mut state = self.inner.borrow_mut();
        state.trace.clear();
        state.sent.clear();
    }

    fn post_inner(&self, url: &str, body: &str) -> ScriptReply {
        let (method, params) = request_method(body);
        let mut state = self.inner.borrow_mut();
        state.trace.push(EvmTraceEntry {
            url: url.to_string(),
            method: method.clone(),
            params: params.clone(),
        });
        if method == "eth_sendRawTransaction" {
            if let Some(text) = params.get(0).and_then(Value::as_str) {
                let bytes = hex_decode(text);
                state.sent.push(bytes.clone());
                if let Ok(hash) = DecodeTransactionTask::new()
                    .run(DecodeTransactionInput { bytes: &bytes })
                    .into_transaction_hash()
                {
                    state.last_sent_hash = Some(hash.as_str().to_string());
                }
            }
        }
        let key = (url.to_string(), method.clone());
        if let Some(queue) = state.queues.get_mut(&key) {
            if let Some(reply) = queue.pop_front() {
                return reply;
            }
        }
        if let Some(queue) = state.common.get_mut(&method) {
            if let Some(reply) = queue.pop_front() {
                return reply;
            }
        }
        match method.as_str() {
            "eth_chainId" => {
                let chain_id = if url == state.eth_url {
                    state.eth_chain_id
                } else if url == state.arb_url {
                    state.arb_chain_id
                } else {
                    return ScriptReply::error(-32_000, "unknown EVM endpoint");
                };
                ScriptReply::Result(Value::String(format!("0x{chain_id:x}")))
            }
            "eth_getTransactionCount" => ScriptReply::Result(Value::String("0x0".to_string())),
            "eth_getBlockByNumber" => ScriptReply::Result(json!({
                "baseFeePerGas": "0x3b9aca00"
            })),
            "eth_maxPriorityFeePerGas" => {
                ScriptReply::Result(Value::String("0x3b9aca00".to_string()))
            }
            "eth_gasPrice" => ScriptReply::Result(Value::String("0x3b9aca00".to_string())),
            "eth_estimateGas" => ScriptReply::Result(Value::String("0x186a0".to_string())),
            "eth_call" => {
                ScriptReply::Result(Value::String(format!("0x{:064x}", 1_000_000_000u64)))
            }
            "eth_getTransactionReceipt" => {
                if let (Some(hash), Some(logs)) = (
                    state.last_sent_hash.clone(),
                    state.auto_receipt_logs.clone(),
                ) {
                    ScriptReply::Result(json!({
                        "transactionHash": hash,
                        "blockNumber": "0x100",
                        "blockHash": format!("0x{:064x}", 256),
                        "status": "0x1",
                        "gasUsed": "0x5208",
                        "logs": logs
                    }))
                } else {
                    ScriptReply::Result(Value::Null)
                }
            }
            "eth_sendRawTransaction" => {
                if let Some(text) = params.get(0).and_then(Value::as_str) {
                    match DecodeTransactionTask::new()
                        .run(DecodeTransactionInput {
                            bytes: &hex_decode(text),
                        })
                        .into_transaction_hash()
                    {
                        Ok(hash) => ScriptReply::Result(Value::String(hash.as_str().to_string())),
                        Err(_) => ScriptReply::error(-32_000, "invalid signed transaction"),
                    }
                } else {
                    ScriptReply::error(-32_000, "missing signed transaction")
                }
            }
            _ => ScriptReply::error(-32_601, "unscripted EVM method"),
        }
    }
}

impl EvmRpcTransport for ScriptedEvm {
    fn post(&self, request: &EvmHttpRequest) -> Result<EvmHttpResponse, EvmTransportError> {
        match self.post_inner(&request.url, &request.body) {
            ScriptReply::Result(value) => Ok(EvmHttpResponse {
                status: 200,
                body: json!({"jsonrpc": "2.0", "id": 1, "result": value}).to_string(),
            }),
            ScriptReply::Error { code, message } => Ok(EvmHttpResponse {
                status: 200,
                body:
                    json!({"jsonrpc": "2.0", "id": 1, "error": {"code": code, "message": message}})
                        .to_string(),
            }),
            ScriptReply::Http { status, body } => Ok(EvmHttpResponse { status, body }),
            ScriptReply::Timeout => Err(EvmTransportError::Timeout),
            ScriptReply::ConnectionFailed => Err(EvmTransportError::ConnectionFailed),
            ScriptReply::ConnectionReset => Err(EvmTransportError::ConnectionReset),
        }
    }
}

struct SolanaState {
    url: String,
    queues: BTreeMap<String, VecDeque<ScriptReply>>,
    accounts: BTreeMap<String, Option<Value>>,
    default_account: Option<Value>,
    trace: Vec<SolanaTraceEntry>,
    sent: Vec<Vec<u8>>,
}

#[derive(Clone)]
pub struct ScriptedSolana {
    inner: Rc<RefCell<SolanaState>>,
}

impl ScriptedSolana {
    pub fn new(url: &str) -> Self {
        Self {
            inner: Rc::new(RefCell::new(SolanaState {
                url: url.to_string(),
                queues: BTreeMap::new(),
                accounts: BTreeMap::new(),
                default_account: None,
                trace: Vec::new(),
                sent: Vec::new(),
            })),
        }
    }
    pub fn push(&self, method: &str, reply: ScriptReply) {
        self.inner
            .borrow_mut()
            .queues
            .entry(method.to_string())
            .or_default()
            .push_back(reply);
    }
    pub fn set_account(&self, address: &WalletAddress, value: Option<Value>) {
        self.inner
            .borrow_mut()
            .accounts
            .insert(address.as_str().to_string(), value);
    }
    pub fn set_default_account_value(&self, value: Option<Value>) {
        self.inner.borrow_mut().default_account = value;
    }
    pub fn trace(&self) -> Vec<SolanaTraceEntry> {
        self.inner.borrow().trace.clone()
    }
    pub fn methods(&self) -> Vec<String> {
        self.inner
            .borrow()
            .trace
            .iter()
            .map(|entry| entry.method.clone())
            .collect()
    }
    pub fn count_method(&self, method: &str) -> usize {
        self.inner
            .borrow()
            .trace
            .iter()
            .filter(|entry| entry.method == method)
            .count()
    }
    pub fn sent_transactions(&self) -> Vec<Vec<u8>> {
        self.inner.borrow().sent.clone()
    }
    pub fn clear_trace(&self) {
        let mut state = self.inner.borrow_mut();
        state.trace.clear();
        state.sent.clear();
    }

    fn dispatch(&self, url: &str, body: &str) -> ScriptReply {
        let (method, params) = request_method(body);
        let mut state = self.inner.borrow_mut();
        state.trace.push(SolanaTraceEntry {
            url: url.to_string(),
            method: method.clone(),
            params: params.clone(),
        });
        if method == "simulateTransaction"
            && let Err(_reason) = super::wire::validate_simulate_envelope(&params)
        {
            return ScriptReply::error(
                -32_602,
                "invalid transaction: Transaction failed to sanitize accounts offsets correctly",
            );
        }
        if let Some(queue) = state.queues.get_mut(&method) {
            if let Some(reply) = queue.pop_front() {
                if method == "sendTransaction" {
                    if let Some(text) = params.get(0).and_then(Value::as_str) {
                        state.sent.push(base64_decode(text));
                    }
                }
                return reply;
            }
        }
        match method.as_str() {
            "getLatestBlockhash" => ScriptReply::Result(json!({
                "context": {"slot": 300_000_001u64},
                "value": {
                    "blockhash": "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d",
                    "lastValidBlockHeight": 300_000_100u64
                }
            })),
            "getBalance" => ScriptReply::Result(json!({
                "context": {"slot": 300_000_001u64},
                "value": 1_000_000_000u64
            })),
            "getMinimumBalanceForRentExemption" => ScriptReply::Result(json!(2_039_280u64)),
            "getFeeForMessage" => ScriptReply::Result(json!({
                "context": {"slot": 300_000_001u64},
                "value": 5_000u64
            })),
            "getBlockHeight" => ScriptReply::Result(json!(25_000_000u64)),
            "simulateTransaction" => ScriptReply::Result(json!({
                "context": {"slot": 300_000_001u64},
                "value": {"err": null, "logs": [], "unitsConsumed": 1_000u64}
            })),
            "sendTransaction" => {
                if let Some(text) = params.get(0).and_then(Value::as_str) {
                    let bytes = base64_decode(text);
                    let signature = first_solana_signature(&bytes);
                    state.sent.push(bytes);
                    ScriptReply::Result(Value::String(signature.to_base58()))
                } else {
                    ScriptReply::error(-32_602, "missing signed transaction")
                }
            }
            "getSignatureStatuses" => {
                let count = params.get(0).and_then(Value::as_array).map_or(1, Vec::len);
                let values: Vec<Value> = (0..count)
                    .map(|_| json!({"slot": 300_000_001u64, "confirmations": 1, "confirmationStatus": "confirmed", "err": null}))
                    .collect();
                ScriptReply::Result(json!({
                    "context": {"slot": 300_000_001u64},
                    "value": values
                }))
            }
            "getAccountInfo" => {
                let address = params
                    .get(0)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let value = state
                    .accounts
                    .get(&address)
                    .cloned()
                    .flatten()
                    .or_else(|| state.default_account.clone())
                    .unwrap_or(Value::Null);
                ScriptReply::Result(json!({
                    "context": {"slot": 300_000_001u64},
                    "value": value
                }))
            }
            _ => ScriptReply::error(-32_601, "unscripted Solana method"),
        }
    }
}

fn solana_reply(reply: ScriptReply) -> Result<TxHttpResponse, TxTransportError> {
    match reply {
        ScriptReply::Result(value) => Ok(TxHttpResponse {
            status: 200,
            body: json!({"jsonrpc": "2.0", "id": 1, "result": value}).to_string(),
        }),
        ScriptReply::Error { code, message } => Ok(TxHttpResponse {
            status: 200,
            body: json!({"jsonrpc": "2.0", "id": 1, "error": {"code": code, "message": message}})
                .to_string(),
        }),
        ScriptReply::Http { status, body } => Ok(TxHttpResponse { status, body }),
        ScriptReply::Timeout => Err(TxTransportError::Timeout),
        ScriptReply::ConnectionFailed => Err(TxTransportError::ConnectionFailed),
        ScriptReply::ConnectionReset => Err(TxTransportError::ConnectionReset),
    }
}

impl SolanaRpcTransport for ScriptedSolana {
    fn post(&self, request: &TxHttpRequest) -> Result<TxHttpResponse, TxTransportError> {
        solana_reply(self.dispatch(&request.url, &request.body))
    }
}

impl RpcTransport for ScriptedSolana {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        match self.dispatch(&request.url, &request.body) {
            ScriptReply::Result(value) => Ok(RpcHttpResponse {
                status: 200,
                body: json!({"jsonrpc": "2.0", "id": 1, "result": value}).to_string(),
            }),
            ScriptReply::Error { code, message } => Ok(RpcHttpResponse {
                status: 200,
                body:
                    json!({"jsonrpc": "2.0", "id": 1, "error": {"code": code, "message": message}})
                        .to_string(),
            }),
            ScriptReply::Http { status, body } => Ok(RpcHttpResponse { status, body }),
            ScriptReply::Timeout => Err(RpcTransportError::Timeout),
            ScriptReply::ConnectionFailed => Err(RpcTransportError::ConnectionFailed),
            ScriptReply::ConnectionReset => Err(RpcTransportError::ConnectionFailed),
        }
    }
}

pub fn signature_status_confirmed() -> Value {
    json!({"slot": 300_000_001u64, "confirmations": 1, "confirmationStatus": "confirmed", "err": null})
}

pub fn signature_status_failed() -> Value {
    json!({"slot": 300_000_001u64, "confirmations": 1, "confirmationStatus": "confirmed", "err": {"InstructionError": [0, "Custom"]}})
}

pub fn signature_status_processed() -> Value {
    json!({"slot": 300_000_001u64, "confirmations": 0, "confirmationStatus": "processed", "err": null})
}

pub fn signature_statuses_value(entries: Vec<Value>) -> Value {
    json!({"context": {"slot": 300_000_001u64}, "value": entries})
}

pub fn evm_receipt_value(hash: &str, status: &str, block: u64, logs: Vec<Value>) -> Value {
    json!({
        "transactionHash": hash,
        "blockNumber": format!("0x{block:x}"),
        "blockHash": format!("0x{:064x}", block),
        "status": status,
        "gasUsed": "0x5208",
        "logs": logs
    })
}

pub fn solana_signature_base58(bytes: &[u8]) -> String {
    SignatureBytes::from_bytes(bytes.try_into().expect("64-byte signature")).to_base58()
}
