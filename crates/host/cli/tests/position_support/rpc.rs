//! Scripted offline RPC transports and trace for position-management tests.
//!
//! One shared script and trace covers both the generic read RPC transport and
//! the transaction-submit transport, so every call shares one declared endpoint
//! and one exact call order. Any undeclared method, exhausted response queue,
//! unexpected endpoint or extra call fails immediately by panicking.
#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::rc::Rc;

use base64::Engine as _;
use kamino_agent_data::shapes::{AccountId, ChainAccount, FieldId, PositionKey};
use kamino_agent_plugin_klend::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};
use kamino_agent_plugin_metrics::{
    HttpRequest as MetricsHttpRequest, HttpResponse as MetricsHttpResponse,
    HttpTransport as MetricsHttpTransport, MetricLookup, MetricsSource,
    TransportError as MetricsTransportError,
};
use kamino_agent_plugin_portfolio::{
    HttpRequest as PortfolioHttpRequest, HttpResponse as PortfolioHttpResponse,
    HttpTransport as PortfolioHttpTransport, TransportError as PortfolioTransportError,
};
use kamino_agent_plugin_rpc::{RpcHttpRequest, RpcHttpResponse, RpcTransport, RpcTransportError};
use kamino_agent_plugin_tx_submit::{
    RpcHttpRequest as TxHttpRequest, RpcHttpResponse as TxHttpResponse,
    RpcTransportError as TxTransportError, SolanaRpcTransport,
};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportKind {
    Read,
    Tx,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RpcTraceEntry {
    pub transport: TransportKind,
    pub url: String,
    pub method: String,
    pub params: Value,
    pub body: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptMetadata {
    pub endpoint: String,
    pub slot: u64,
    pub blockhash: String,
    pub last_valid_block_height: u64,
    pub block_height: u64,
    pub genesis_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptResponse {
    Http { status: u16, body: String },
    RpcError { code: i64, message: String },
    TransportTimeout,
    TransportConnectionFailed,
    TransportConnectionReset,
    EchoSubmittedSignature { status: u16 },
}

impl ScriptResponse {
    fn from_json(entry: &Value) -> Self {
        if let Some(kind) = entry.get("transportError").and_then(Value::as_str) {
            return match kind {
                "timeout" => Self::TransportTimeout,
                "connection_failed" => Self::TransportConnectionFailed,
                "connection_reset" => Self::TransportConnectionReset,
                other => panic!("unknown scripted transportError {other:?}"),
            };
        }
        if let Some(error) = entry.get("rpcError").and_then(Value::as_object) {
            let code = error.get("code").and_then(Value::as_i64).unwrap_or(-32_000);
            let message = error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("scripted rpc error")
                .to_string();
            return Self::RpcError { code, message };
        }
        if entry
            .get("echoSubmittedSignature")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            let status = entry.get("status").and_then(Value::as_u64).unwrap_or(200) as u16;
            return Self::EchoSubmittedSignature { status };
        }
        let status = entry.get("status").and_then(Value::as_u64).unwrap_or(200) as u16;
        let body = match entry.get("body") {
            Some(Value::String(text)) => text.clone(),
            Some(value) => value.to_string(),
            None => "{}".to_string(),
        };
        Self::Http { status, body }
    }
}

enum ScriptReply {
    Http { status: u16, body: String },
    TransportTimeout,
    TransportConnectionFailed,
    TransportConnectionReset,
}

struct RpcState {
    endpoint: String,
    script: BTreeMap<String, VecDeque<ScriptResponse>>,
    trace: Vec<RpcTraceEntry>,
    sent_transactions: Vec<Vec<u8>>,
}

/// Shared scripted RPC endpoint. Clone handles share script, trace and state.
#[derive(Clone)]
pub struct ScriptedRpc {
    inner: Rc<RefCell<RpcState>>,
    metadata: Rc<ScriptMetadata>,
}

impl ScriptedRpc {
    /// Load the canonical offline position RPC script fixture.
    pub fn from_fixture() -> Self {
        let path = super::fixture_path("rpc/position-script.json");
        let text = fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!("read position RPC fixture {}: {error}", path.display())
        });
        let root: Value = serde_json::from_str(&text).expect("position RPC fixture JSON");
        let endpoint = root["endpoint"]
            .as_str()
            .expect("position RPC fixture endpoint")
            .to_string();
        let metadata = ScriptMetadata {
            endpoint: endpoint.clone(),
            slot: root["slot"].as_u64().expect("fixture slot"),
            blockhash: root["blockhash"]
                .as_str()
                .expect("fixture blockhash")
                .to_string(),
            last_valid_block_height: root["lastValidBlockHeight"]
                .as_u64()
                .expect("fixture lastValidBlockHeight"),
            block_height: root["blockHeight"].as_u64().expect("fixture blockHeight"),
            genesis_hash: root["genesisHash"]
                .as_str()
                .expect("fixture genesisHash")
                .to_string(),
        };
        let mut script = BTreeMap::new();
        for (method, entries) in root["responses"]
            .as_object()
            .expect("fixture responses object")
        {
            let mut queue = VecDeque::new();
            for entry in entries.as_array().expect("fixture response array") {
                queue.push_back(ScriptResponse::from_json(entry));
            }
            assert!(
                !queue.is_empty(),
                "fixture method {method} must declare at least one response"
            );
            script.insert(method.clone(), queue);
        }
        Self {
            inner: Rc::new(RefCell::new(RpcState {
                endpoint,
                script,
                trace: Vec::new(),
                sent_transactions: Vec::new(),
            })),
            metadata: Rc::new(metadata),
        }
    }

    /// Empty script on a declared endpoint: every call fails immediately.
    pub fn empty(endpoint: impl Into<String>) -> Self {
        let endpoint = endpoint.into();
        let metadata = ScriptMetadata {
            endpoint: endpoint.clone(),
            slot: super::clock::FIXED_SLOT,
            blockhash: super::clock::FIXED_BLOCKHASH.to_string(),
            last_valid_block_height: super::clock::FIXED_LAST_VALID_BLOCK_HEIGHT,
            block_height: super::clock::FIXED_BLOCK_HEIGHT,
            genesis_hash: super::clock::FIXED_GENESIS_HASH.to_string(),
        };
        Self {
            inner: Rc::new(RefCell::new(RpcState {
                endpoint,
                script: BTreeMap::new(),
                trace: Vec::new(),
                sent_transactions: Vec::new(),
            })),
            metadata: Rc::new(metadata),
        }
    }

    pub fn metadata(&self) -> &ScriptMetadata {
        &self.metadata
    }

    pub fn endpoint(&self) -> &str {
        &self.metadata.endpoint
    }

    /// Append one scripted response for a JSON-RPC method.
    pub fn push_response(&self, method: &str, response: ScriptResponse) {
        self.inner
            .borrow_mut()
            .script
            .entry(method.to_string())
            .or_default()
            .push_back(response);
    }

    pub fn push_http_json(&self, method: &str, status: u16, result: Value) {
        let body = json!({"jsonrpc": "2.0", "id": 1, "result": result}).to_string();
        self.push_response(method, ScriptResponse::Http { status, body });
    }

    pub fn push_http_body(&self, method: &str, status: u16, body: impl Into<String>) {
        self.push_response(
            method,
            ScriptResponse::Http {
                status,
                body: body.into(),
            },
        );
    }

    pub fn push_rpc_error(&self, method: &str, code: i64, message: &str) {
        self.push_response(
            method,
            ScriptResponse::RpcError {
                code,
                message: message.to_string(),
            },
        );
    }

    pub fn push_transport_error(&self, method: &str, kind: ScriptResponse) {
        self.push_response(method, kind);
    }

    pub fn trace(&self) -> Vec<RpcTraceEntry> {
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

    pub fn call_count(&self) -> usize {
        self.inner.borrow().trace.len()
    }

    pub fn sent_transaction_bytes(&self) -> Vec<Vec<u8>> {
        self.inner.borrow().sent_transactions.clone()
    }

    pub fn clear_trace(&self) {
        self.inner.borrow_mut().trace.clear();
        self.inner.borrow_mut().sent_transactions.clear();
    }

    pub fn assert_no_calls(&self) {
        let trace = self.trace();
        assert!(trace.is_empty(), "expected zero RPC calls, got {trace:?}");
    }

    pub fn assert_methods(&self, expected: &[&str]) {
        let actual = self.methods();
        let expected: Vec<String> = expected.iter().map(|m| (*m).to_string()).collect();
        assert_eq!(actual, expected, "scripted RPC call order mismatch");
    }

    pub fn assert_single_endpoint(&self, expected: &str) {
        for entry in self.trace() {
            assert_eq!(entry.url, expected, "RPC call escaped the single endpoint");
        }
    }

    pub fn read_transport(&self) -> ScriptedReadTransport {
        ScriptedReadTransport { rpc: self.clone() }
    }

    pub fn tx_transport(&self) -> ScriptedTxTransport {
        ScriptedTxTransport { rpc: self.clone() }
    }

    fn dispatch(&self, kind: TransportKind, url: &str, body: &str) -> ScriptReply {
        let parsed: Value = serde_json::from_str(body)
            .unwrap_or_else(|_| panic!("scripted RPC {kind:?} body is not JSON: {body}"));
        let method = parsed
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("scripted RPC {kind:?} request has no method"))
            .to_string();
        let params = parsed.get("params").cloned().unwrap_or(Value::Null);
        let id = parsed.get("id").cloned().unwrap_or(json!(1));
        let mut state = self.inner.borrow_mut();
        state.trace.push(RpcTraceEntry {
            transport: kind,
            url: url.to_string(),
            method: method.clone(),
            params: params.clone(),
            body: parsed,
        });
        if url != state.endpoint {
            let expected = state.endpoint.clone();
            panic!(
                "unexpected RPC endpoint {url:?} on {kind:?} transport; only {expected:?} is declared"
            );
        }
        let response = match state.script.get_mut(&method) {
            Some(queue) => queue.pop_front().unwrap_or_else(|| {
                panic!("unexpected extra RPC call {method:?} on {kind:?} transport")
            }),
            None => panic!("unscripted RPC call {method:?} on {kind:?} transport"),
        };
        if method == "sendTransaction" {
            let encoded = params
                .get(0)
                .and_then(Value::as_str)
                .unwrap_or_else(|| panic!("sendTransaction request lacks base64 payload"));
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .unwrap_or_else(|_| panic!("sendTransaction payload is not base64"));
            state.sent_transactions.push(bytes);
        }
        match response {
            ScriptResponse::Http { status, body } => ScriptReply::Http { status, body },
            ScriptResponse::RpcError { code, message } => {
                let body = json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {"code": code, "message": message},
                })
                .to_string();
                ScriptReply::Http { status: 200, body }
            }
            ScriptResponse::TransportTimeout => ScriptReply::TransportTimeout,
            ScriptResponse::TransportConnectionFailed => ScriptReply::TransportConnectionFailed,
            ScriptResponse::TransportConnectionReset => ScriptReply::TransportConnectionReset,
            ScriptResponse::EchoSubmittedSignature { status } => {
                let encoded = params
                    .get(0)
                    .and_then(Value::as_str)
                    .unwrap_or_else(|| panic!("sendTransaction request lacks base64 payload"));
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .unwrap_or_else(|_| panic!("sendTransaction payload is not base64"));
                let signature = first_signature_base58(&bytes);
                let body = json!({"jsonrpc": "2.0", "id": id, "result": signature}).to_string();
                ScriptReply::Http { status, body }
            }
        }
    }
}

fn first_signature_base58(bytes: &[u8]) -> String {
    // Compact-u16 signature count, fixed 64-byte signatures.
    let mut offset = 0usize;
    let mut count = 0usize;
    for index in 0..3 {
        let Some(&byte) = bytes.get(offset) else {
            panic!("signed transaction payload is truncated");
        };
        offset += 1;
        count |= usize::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            break;
        }
    }
    if count != 1 || bytes.len() < offset + 64 {
        panic!("sendTransaction payload must carry one 64-byte signature");
    }
    bs58::encode(&bytes[offset..offset + 64]).into_string()
}

#[derive(Clone)]
pub struct ScriptedReadTransport {
    rpc: ScriptedRpc,
}

impl RpcTransport for ScriptedReadTransport {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        match self
            .rpc
            .dispatch(TransportKind::Read, &request.url, &request.body)
        {
            ScriptReply::Http { status, body } => Ok(RpcHttpResponse { status, body }),
            ScriptReply::TransportTimeout => Err(RpcTransportError::Timeout),
            ScriptReply::TransportConnectionFailed | ScriptReply::TransportConnectionReset => {
                Err(RpcTransportError::ConnectionFailed)
            }
        }
    }
}

#[derive(Clone)]
pub struct ScriptedTxTransport {
    rpc: ScriptedRpc,
}

impl SolanaRpcTransport for ScriptedTxTransport {
    fn post(&self, request: &TxHttpRequest) -> Result<TxHttpResponse, TxTransportError> {
        match self
            .rpc
            .dispatch(TransportKind::Tx, &request.url, &request.body)
        {
            ScriptReply::Http { status, body } => Ok(TxHttpResponse { status, body }),
            ScriptReply::TransportTimeout => Err(TxTransportError::Timeout),
            ScriptReply::TransportConnectionFailed => Err(TxTransportError::ConnectionFailed),
            ScriptReply::TransportConnectionReset => Err(TxTransportError::ConnectionReset),
        }
    }
}

/// Explicitly declared KLend account source for the legacy read path. Pages and
/// account responses must be declared; any other call fails immediately.
pub struct ScriptedKlendSource {
    accounts: BTreeMap<String, ChainAccount>,
    not_found: BTreeSet<String>,
    failed: BTreeMap<String, kamino_agent_data::contracts::StopReason>,
    pages: VecDeque<ScanPage>,
    calls: Rc<RefCell<Vec<String>>>,
}

impl ScriptedKlendSource {
    pub fn new(accounts: BTreeMap<String, ChainAccount>) -> Self {
        Self {
            accounts,
            not_found: BTreeSet::new(),
            failed: BTreeMap::new(),
            pages: VecDeque::new(),
            calls: Rc::new(RefCell::new(Vec::new())),
        }
    }

    pub fn with_page(mut self, page: ScanPage) -> Self {
        self.pages.push_back(page);
        self
    }

    pub fn declare_not_found(mut self, address: &str) -> Self {
        self.not_found.insert(address.to_string());
        self
    }

    pub fn declare_failed(
        mut self,
        address: &str,
        reason: kamino_agent_data::contracts::StopReason,
    ) -> Self {
        self.failed.insert(address.to_string(), reason);
        self
    }

    pub fn calls(&self) -> Rc<RefCell<Vec<String>>> {
        Rc::clone(&self.calls)
    }
}

impl KlendAccountSource for ScriptedKlendSource {
    fn scan_program_accounts(&mut self, _query: &AccountScanQuery) -> ScanPage {
        self.calls
            .borrow_mut()
            .push("scan_program_accounts".to_string());
        self.pages
            .pop_front()
            .expect("unscripted KLend scan_program_accounts call")
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        self.calls
            .borrow_mut()
            .push(format!("get_account:{}", address.as_str()));
        if let Some(account) = self.accounts.get(address.as_str()) {
            return AccountResponse::Found(account.clone());
        }
        if let Some(reason) = self.failed.get(address.as_str()) {
            return AccountResponse::Failed {
                reason: *reason,
                context_slot: Some(kamino_agent_data::shapes::Slot(super::clock::FIXED_SLOT)),
            };
        }
        if self.not_found.contains(address.as_str()) {
            return AccountResponse::NotFound {
                context_slot: Some(kamino_agent_data::shapes::Slot(super::clock::FIXED_SLOT)),
            };
        }
        panic!("undeclared KLend get_account call for {}", address.as_str());
    }
}

/// Portfolio transport that fails the test on any attempted external call.
#[derive(Debug, Clone, Default)]
pub struct ForbiddenPortfolioTransport {
    calls: Rc<Cell<usize>>,
}

impl ForbiddenPortfolioTransport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn calls(&self) -> usize {
        self.calls.get()
    }

    pub fn assert_no_calls(&self) {
        assert_eq!(self.calls(), 0, "portfolio transport was called");
    }
}

impl PortfolioHttpTransport for ForbiddenPortfolioTransport {
    fn send(
        &self,
        request: &PortfolioHttpRequest,
    ) -> Result<PortfolioHttpResponse, PortfolioTransportError> {
        self.calls.set(self.calls.get() + 1);
        panic!(
            "portfolio transport is disabled in position harness: {}",
            request.url
        );
    }
}

/// Metrics HTTP transport that fails the test on any attempted external call.
#[derive(Debug, Clone, Default)]
pub struct ForbiddenMetricsTransport {
    calls: Rc<Cell<usize>>,
}

impl ForbiddenMetricsTransport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn calls(&self) -> usize {
        self.calls.get()
    }

    pub fn assert_no_calls(&self) {
        assert_eq!(self.calls(), 0, "metrics transport was called");
    }
}

impl MetricsHttpTransport for ForbiddenMetricsTransport {
    fn send(
        &self,
        request: &MetricsHttpRequest,
    ) -> Result<MetricsHttpResponse, MetricsTransportError> {
        self.calls.set(self.calls.get() + 1);
        panic!(
            "metrics transport is disabled in position harness: {}",
            request.url
        );
    }
}

/// Metrics source that fails the test on any lookup.
#[derive(Debug, Clone, Default)]
pub struct ForbiddenMetricsSource {
    calls: Rc<Cell<usize>>,
}

impl ForbiddenMetricsSource {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn calls(&self) -> usize {
        self.calls.get()
    }

    pub fn assert_no_calls(&self) {
        assert_eq!(self.calls(), 0, "metrics source was queried");
    }
}

impl MetricsSource for ForbiddenMetricsSource {
    fn lookup(&self, _key: &PositionKey, _field: &FieldId) -> MetricLookup {
        self.calls.set(self.calls.get() + 1);
        panic!("metrics source is disabled in position harness");
    }
}
