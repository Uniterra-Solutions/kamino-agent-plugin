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
use serde_json::{Value, json};
use uniclaviger_data::shapes::{AccountId, ChainAccount, FieldId, PositionKey};
use uniclaviger_klend::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};
use uniclaviger_metrics::{
    HttpRequest as MetricsHttpRequest, HttpResponse as MetricsHttpResponse,
    HttpTransport as MetricsHttpTransport, MetricLookup, MetricsSource,
    TransportError as MetricsTransportError,
};
use uniclaviger_portfolio::{
    HttpRequest as PortfolioHttpRequest, HttpResponse as PortfolioHttpResponse,
    HttpTransport as PortfolioHttpTransport, TransportError as PortfolioTransportError,
};
use uniclaviger_rpc::{RpcHttpRequest, RpcHttpResponse, RpcTransport, RpcTransportError};
use uniclaviger_tx_submit::{
    RpcHttpRequest as TxHttpRequest, RpcHttpResponse as TxHttpResponse,
    RpcTransportError as TxTransportError, SolanaRpcTransport,
};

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
    account_lookup: Option<BTreeMap<String, Option<ChainAccount>>>,
    program_accounts: Option<Vec<ChainAccount>>,
    batch_lookup: Option<BTreeMap<String, Option<ChainAccount>>>,
    batch_lamports: BTreeMap<String, u64>,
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
                account_lookup: None,
                program_accounts: None,
                batch_lookup: None,
                batch_lamports: BTreeMap::new(),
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
                account_lookup: None,
                program_accounts: None,
                batch_lookup: None,
                batch_lamports: BTreeMap::new(),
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

    /// Install a strict observed-account responder for real K reader tests.
    /// Unknown addresses still panic; explicit scripted responses (e.g. error
    /// injection) take precedence over the responder when present.
    pub fn set_account_lookup(
        &self,
        accounts: BTreeMap<String, Option<ChainAccount>>,
        program_accounts: Vec<ChainAccount>,
    ) {
        let mut state = self.inner.borrow_mut();
        state.account_lookup = Some(accounts);
        state.program_accounts = Some(program_accounts);
    }

    /// Install a distinct response set for the final single batch so tests can
    /// prove values come from B rather than the exploration source.
    pub fn set_batch_lookup(&self, accounts: BTreeMap<String, Option<ChainAccount>>) {
        self.inner.borrow_mut().batch_lookup = Some(accounts);
    }

    /// Override lamports returned only by the final batch response.
    pub fn set_batch_lamports(&self, lamports: BTreeMap<String, u64>) {
        self.inner.borrow_mut().batch_lamports = lamports;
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
        let queued = state
            .script
            .get_mut(&method)
            .and_then(|queue| queue.pop_front());
        let response = match queued {
            Some(response) => response,
            None => {
                if method == "getAccountInfo" {
                    let address = params
                        .get(0)
                        .and_then(Value::as_str)
                        .unwrap_or_else(|| panic!("getAccountInfo lacks address"));
                    let Some(lookup) = state.account_lookup.as_ref() else {
                        panic!("unscripted RPC call {method:?} on {kind:?} transport");
                    };
                    let Some(entry) = lookup.get(address) else {
                        panic!("undeclared getAccountInfo address {address}");
                    };
                    let value = entry
                        .as_ref()
                        .map(account_value_json)
                        .unwrap_or(Value::Null);
                    let body = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {"context": {"slot": self.metadata.slot}, "value": value},
                    })
                    .to_string();
                    ScriptResponse::Http { status: 200, body }
                } else if method == "getProgramAccounts" {
                    let Some(accounts) = state.program_accounts.as_ref() else {
                        panic!("unscripted RPC call {method:?} on {kind:?} transport");
                    };
                    let value: Vec<Value> = accounts
                        .iter()
                        .map(|account| {
                            json!({
                                "pubkey": account.address.as_str(),
                                "account": account_value_json(account),
                            })
                        })
                        .collect();
                    let body = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {"context": {"slot": self.metadata.slot}, "value": value},
                    })
                    .to_string();
                    ScriptResponse::Http { status: 200, body }
                } else if method == "getMultipleAccounts" {
                    let Some(default_lookup) = state.account_lookup.as_ref() else {
                        panic!("unscripted RPC call {method:?} on {kind:?} transport");
                    };
                    let lookup = state.batch_lookup.as_ref().unwrap_or(default_lookup);
                    let addresses = params
                        .get(0)
                        .and_then(Value::as_array)
                        .unwrap_or_else(|| panic!("getMultipleAccounts lacks addresses"));
                    let mut values = Vec::with_capacity(addresses.len());
                    for address in addresses {
                        let address = address
                            .as_str()
                            .unwrap_or_else(|| panic!("getMultipleAccounts address not string"));
                        let Some(entry) = lookup.get(address) else {
                            panic!("undeclared getMultipleAccounts address {address}");
                        };
                        let lamports = state.batch_lamports.get(address).copied();
                        values.push(
                            entry
                                .as_ref()
                                .map(|account| account_value_json_with_lamports(account, lamports))
                                .unwrap_or(Value::Null),
                        );
                    }
                    let body = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {"context": {"slot": self.metadata.slot}, "value": values},
                    })
                    .to_string();
                    ScriptResponse::Http { status: 200, body }
                } else {
                    panic!("unexpected extra RPC call {method:?} on {kind:?} transport");
                }
            }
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

fn account_value_json(account: &ChainAccount) -> Value {
    account_value_json_with_lamports(account, None)
}

fn account_value_json_with_lamports(account: &ChainAccount, lamports: Option<u64>) -> Value {
    let executable = account.address.as_str() == super::token_program();
    json!({
        "lamports": lamports.unwrap_or(1_000_000u64),
        "owner": account.owner.as_str(),
        "data": [
            base64::engine::general_purpose::STANDARD.encode(&account.data),
            "base64",
        ],
        "executable": executable,
        "rentEpoch": 0u64,
    })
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
    failed: BTreeMap<String, uniclaviger_data::contracts::StopReason>,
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
        reason: uniclaviger_data::contracts::StopReason,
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
                context_slot: Some(uniclaviger_data::shapes::Slot(super::clock::FIXED_SLOT)),
            };
        }
        if self.not_found.contains(address.as_str()) {
            return AccountResponse::NotFound {
                context_slot: Some(uniclaviger_data::shapes::Slot(super::clock::FIXED_SLOT)),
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

// ---------------------------------------------------------------------------
// T23/T24 observed fixture builder for real K reader/planner/evidence tests.
// ---------------------------------------------------------------------------

const OBSERVED_RESERVE_DISCRIMINATOR: [u8; 8] = [43, 242, 204, 202, 26, 247, 59, 127];
const OBSERVED_RES_MINT: usize = 128;
const OBSERVED_RES_SUPPLY_VAULT: usize = 160;
const OBSERVED_RES_FEE_VAULT: usize = 192;
const OBSERVED_RES_MINT_DECIMALS: usize = 272;
const OBSERVED_RES_TOKEN_PROGRAM: usize = 408;
const OBSERVED_RES_COLLATERAL_MINT: usize = 2560;
const OBSERVED_RES_COLLATERAL_SUPPLY: usize = 2592;
const OBSERVED_RES_COLLATERAL_SUPPLY_VAULT: usize = 2600;
const OBSERVED_RES_PYTH_ORACLE: usize = 5224;

fn observed_pubkey_option(data: &[u8], offset: usize) -> Option<String> {
    let bytes = data.get(offset..offset + 32)?;
    if bytes.iter().all(|byte| *byte == 0) {
        return None;
    }
    Some(bs58::encode(bytes).into_string())
}

fn observed_chain_account(address: &str, owner: &str, data: Vec<u8>, slot: u64) -> ChainAccount {
    ChainAccount {
        address: AccountId::new(address.to_string()),
        owner: AccountId::new(owner.to_string()),
        data,
        slot: Some(uniclaviger_data::shapes::Slot(slot)),
    }
}

fn observed_mint_data(_mint: &str, decimals: u8, supply: u64) -> Vec<u8> {
    // Real standard SPL Mint base layout (COption mint_authority tag 0 at
    // 0..4, supply 36..44, decimals 44, is_initialized 45, freeze tag 0 at
    // 46..50). Mint identity comes from the account address.
    let mut data = vec![0u8; 82];
    data[36..44].copy_from_slice(&supply.to_le_bytes());
    data[44] = decimals;
    data[45] = 1;
    data
}

fn observed_token_data(mint: &str, owner: &str, amount: u64) -> Vec<u8> {
    let mut data = vec![0u8; 165];
    let mint_bytes = bs58::decode(mint).into_vec().expect("mint pubkey");
    let owner_bytes = bs58::decode(owner).into_vec().expect("owner pubkey");
    data[..32].copy_from_slice(&mint_bytes);
    data[32..64].copy_from_slice(&owner_bytes);
    data[64..72].copy_from_slice(&amount.to_le_bytes());
    data[108] = 1;
    data
}

fn observed_pyth_data(price: i64, exponent: i32, publish_time: i64) -> Vec<u8> {
    let mut data = vec![0u8; 133];
    data[..8].copy_from_slice(&[34, 241, 35, 99, 157, 126, 244, 205]);
    data[40] = 1;
    for byte in &mut data[41..73] {
        *byte = 7;
    }
    data[73..81].copy_from_slice(&price.to_le_bytes());
    data[89..93].copy_from_slice(&exponent.to_le_bytes());
    data[93..101].copy_from_slice(&publish_time.to_le_bytes());
    data[101..109].copy_from_slice(&publish_time.to_le_bytes());
    data[109..117].copy_from_slice(&price.to_le_bytes());
    data
}

fn observed_derive_market_authority(market: &str) -> String {
    let program = bs58::decode("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD")
        .into_vec()
        .expect("program");
    let market_bytes = bs58::decode(market).into_vec().expect("market");
    let program_key = solana_pubkey::Pubkey::try_from(program.as_slice()).unwrap();
    let market_key = solana_pubkey::Pubkey::try_from(market_bytes.as_slice()).unwrap();
    solana_pubkey::Pubkey::find_program_address(&[b"lma", market_key.as_ref()], &program_key)
        .0
        .to_string()
}

fn observed_derive_ata(wallet: &str, token_program: &str, mint: &str) -> String {
    let ata_program = solana_pubkey::Pubkey::try_from(
        bs58::decode(super::ATA_PROGRAM)
            .into_vec()
            .unwrap()
            .as_slice(),
    )
    .unwrap();
    let owner =
        solana_pubkey::Pubkey::try_from(bs58::decode(wallet).into_vec().unwrap().as_slice())
            .unwrap();
    let token =
        solana_pubkey::Pubkey::try_from(bs58::decode(token_program).into_vec().unwrap().as_slice())
            .unwrap();
    let mint =
        solana_pubkey::Pubkey::try_from(bs58::decode(mint).into_vec().unwrap().as_slice()).unwrap();
    solana_pubkey::Pubkey::find_program_address(
        &[owner.as_ref(), token.as_ref(), mint.as_ref()],
        &ata_program,
    )
    .0
    .to_string()
}

/// Build the complete T23 observed account set from the shared common fixture:
/// base role accounts plus every referenced mint, vault, oracle and target
/// wallet ATA. `target_ata_amount = None` explicitly proves the target ATA
/// absent so withdraw/borrow can exercise atomic creation.
pub fn observed_position_fixture(
    fixture_relative: &str,
    target_reserve: &str,
    wallet: Option<&str>,
    target_ata_amount: Option<u64>,
) -> (
    BTreeMap<String, Option<ChainAccount>>,
    Vec<ChainAccount>,
    BTreeMap<String, ChainAccount>,
) {
    let path = super::fixture_path(fixture_relative);
    let root: Value = serde_json::from_str(
        &fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read {}: {error}", path.display())),
    )
    .expect("observed fixture JSON");
    let slot = root["slot"].as_u64().expect("fixture slot");
    let timestamp = root["unix_timestamp"].as_u64().expect("fixture timestamp") as i64;
    let market = root["roles"]["market"]
        .as_str()
        .expect("market")
        .to_string();
    let fixture_wallet = wallet.map(str::to_string).unwrap_or_else(|| {
        root["roles"]["wallet"]
            .as_str()
            .expect("wallet")
            .to_string()
    });
    let token_legacy = super::token_program();
    let pyth_owner = solana_pubkey::Pubkey::new_from_array([
        5, 227, 26, 217, 201, 29, 79, 50, 130, 214, 208, 77, 244, 31, 116, 206, 89, 67, 100, 150,
        64, 193, 133, 208, 121, 92, 255, 0, 0, 0, 0, 0,
    ])
    .to_string();
    let ata_program = super::ATA_PROGRAM.to_string();
    let mut present: BTreeMap<String, ChainAccount> = BTreeMap::new();
    let mut obligations = Vec::new();
    let mut seen_token_programs: BTreeSet<String> = BTreeSet::new();
    for entry in root["accounts"].as_array().expect("fixture accounts") {
        let address = entry["address"].as_str().expect("address").to_string();
        let owner = entry["owner"].as_str().expect("owner").to_string();
        let mut data = base64::engine::general_purpose::STANDARD
            .decode(entry["data_base64"].as_str().expect("data_base64"))
            .expect("fixture account base64");
        if owner == super::KLEND_PROGRAM_ID
            && data.len() >= 3344
            && data[..8] == [168, 206, 141, 106, 88, 76, 172, 167]
        {
            if let Some(wallet_text) = wallet {
                let wallet_bytes = bs58::decode(wallet_text).into_vec().expect("wallet bytes");
                data[64..96].copy_from_slice(&wallet_bytes);
            }
            let account = observed_chain_account(&address, &owner, data, slot);
            obligations.push(account.clone());
            present.insert(address, account);
            continue;
        }
        let account = observed_chain_account(&address, &owner, data, slot);
        present.insert(address, account);
    }
    let reserves: Vec<(String, Vec<u8>)> = present
        .values()
        .filter(|account| {
            account.owner.as_str() == super::KLEND_PROGRAM_ID
                && account.data.len() > OBSERVED_RES_PYTH_ORACLE + 32
                && account.data[..8] == OBSERVED_RESERVE_DISCRIMINATOR
        })
        .map(|account| {
            let mut data = account.data.clone();
            if account.address.as_str() == target_reserve && data.len() >= 5512 {
                data[5504..5512].copy_from_slice(&1_000_000_000_000u64.to_le_bytes());
            }
            (account.address.as_str().to_string(), data)
        })
        .collect();
    for (reserve_address, data) in &reserves {
        if let Some(entry) = present.get_mut(reserve_address) {
            entry.data = data.clone();
        }
    }
    let market_authority = observed_derive_market_authority(&market);
    let mut target_meta: Option<(String, String, String, Option<String>)> = None;
    // Include the same-batch Clock account required by strict observed reads.
    let clock_address = "SysvarC1ock11111111111111111111111111111111";
    let clock_owner = "Sysvar1111111111111111111111111111111111111";
    let mut clock_data = vec![0u8; 40];
    clock_data[..8].copy_from_slice(&slot.to_le_bytes());
    clock_data[32..40].copy_from_slice(&timestamp.to_le_bytes());
    present.insert(
        clock_address.to_string(),
        observed_chain_account(clock_address, clock_owner, clock_data, slot),
    );
    for (reserve_address, data) in reserves {
        let mint = observed_pubkey_option(&data, OBSERVED_RES_MINT).expect("reserve mint");
        let supply_vault =
            observed_pubkey_option(&data, OBSERVED_RES_SUPPLY_VAULT).expect("supply vault");
        let fee_vault = observed_pubkey_option(&data, OBSERVED_RES_FEE_VAULT).expect("fee vault");
        let decimals = data[OBSERVED_RES_MINT_DECIMALS];
        let token_program = observed_pubkey_option(&data, OBSERVED_RES_TOKEN_PROGRAM)
            .unwrap_or_else(|| token_legacy.clone());
        if seen_token_programs.insert(token_program.clone()) {
            present.insert(
                token_program.clone(),
                observed_chain_account(
                    &token_program,
                    "BPFLoader2111111111111111111111111111111111",
                    Vec::new(),
                    slot,
                ),
            );
        }
        let collateral_mint =
            observed_pubkey_option(&data, OBSERVED_RES_COLLATERAL_MINT).expect("collateral mint");
        let collateral_supply = observed_pubkey_option(&data, OBSERVED_RES_COLLATERAL_SUPPLY_VAULT)
            .expect("collateral vault");
        let collateral_total = u64::from_le_bytes(
            data[OBSERVED_RES_COLLATERAL_SUPPLY..OBSERVED_RES_COLLATERAL_SUPPLY + 8]
                .try_into()
                .unwrap(),
        );
        let oracle = observed_pubkey_option(&data, OBSERVED_RES_PYTH_ORACLE).expect("pyth oracle");
        present.entry(mint.clone()).or_insert_with(|| {
            observed_chain_account(
                &mint,
                &token_program,
                observed_mint_data(&mint, decimals, 1_000_000_000_000),
                slot,
            )
        });
        present.entry(supply_vault.clone()).or_insert_with(|| {
            observed_chain_account(
                &supply_vault,
                &token_program,
                observed_token_data(&mint, &market_authority, 1_000_000_000_000),
                slot,
            )
        });
        present.entry(fee_vault.clone()).or_insert_with(|| {
            observed_chain_account(
                &fee_vault,
                &token_program,
                observed_token_data(&mint, &market_authority, 0),
                slot,
            )
        });
        present.entry(collateral_mint.clone()).or_insert_with(|| {
            observed_chain_account(
                &collateral_mint,
                &token_program,
                observed_mint_data(&collateral_mint, 6, collateral_total.max(1)),
                slot,
            )
        });
        present.entry(collateral_supply.clone()).or_insert_with(|| {
            observed_chain_account(
                &collateral_supply,
                &token_program,
                observed_token_data(&collateral_mint, &market_authority, 0),
                slot,
            )
        });
        present.entry(oracle.clone()).or_insert_with(|| {
            observed_chain_account(
                &oracle,
                &pyth_owner,
                observed_pyth_data(1, 0, timestamp),
                slot,
            )
        });
        if reserve_address == target_reserve {
            target_meta = Some((
                mint.clone(),
                token_program.clone(),
                collateral_mint.clone(),
                Some(collateral_supply.clone()),
            ));
        }
        let _ = (ata_program.as_str(), fee_vault, supply_vault);
    }
    let (mint, token_program, _collateral_mint, _) =
        target_meta.unwrap_or_else(|| panic!("missing target reserve {target_reserve}"));
    let target_ata = observed_derive_ata(&fixture_wallet, &token_program, &mint);
    // Ensure the obligation owner matches the requested wallet even when the
    // fixture's default wallet differs.
    let mut lookup: BTreeMap<String, Option<ChainAccount>> = BTreeMap::new();
    for (address, account) in &present {
        lookup.insert(address.clone(), Some(account.clone()));
    }
    if let Some(amount) = target_ata_amount {
        let ata = observed_chain_account(
            &target_ata,
            &token_program,
            observed_token_data(&mint, &fixture_wallet, amount),
            slot,
        );
        present.insert(target_ata.clone(), ata.clone());
        lookup.insert(target_ata, Some(ata));
    } else {
        lookup.insert(target_ata, None);
    }
    let program_accounts = obligations;
    (lookup, program_accounts, present)
}

/// Script the mainnet genesis/slot/block-time preamble used by the real K
/// observed reader's Host adapter.
pub fn push_observed_read_preamble(rpc: &ScriptedRpc, slot: u64, unix_seconds: i64) {
    rpc.push_http_json("getGenesisHash", 200, json!(super::FIXED_GENESIS_HASH));
    rpc.push_http_json("getSlot", 200, json!(slot));
    rpc.push_http_json("getBlockTime", 200, json!(unix_seconds));
}

/// Minimal in-memory KLend source for computing the expected real K plan and
/// T24 evidence in tests before scripting the Host RPC trace.
pub struct FixtureKlendSource {
    pub lookup: BTreeMap<String, Option<ChainAccount>>,
    pub program_accounts: Vec<ChainAccount>,
    pub slot: u64,
}

impl FixtureKlendSource {
    pub fn new(
        lookup: BTreeMap<String, Option<ChainAccount>>,
        program_accounts: Vec<ChainAccount>,
        slot: u64,
    ) -> Self {
        Self {
            lookup,
            program_accounts,
            slot,
        }
    }
}

impl KlendAccountSource for FixtureKlendSource {
    fn scan_program_accounts(&mut self, _query: &AccountScanQuery) -> ScanPage {
        ScanPage::Page {
            accounts: self.program_accounts.clone(),
            next_cursor: None,
            context_slot: Some(uniclaviger_data::shapes::Slot(self.slot)),
        }
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        match self.lookup.get(address.as_str()) {
            Some(Some(account)) => AccountResponse::Found(account.clone()),
            Some(None) => AccountResponse::NotFound {
                context_slot: Some(uniclaviger_data::shapes::Slot(self.slot)),
            },
            None => panic!("undeclared fixture source address {}", address.as_str()),
        }
    }
}

fn batch_answer(
    input: &uniclaviger_data::position::PositionBatchInput,
    lookup: &BTreeMap<String, Option<ChainAccount>>,
) -> uniclaviger_data::position::PositionTaskResult<uniclaviger_data::position::ObservedBatch> {
    use uniclaviger_data::position::{
        ObservedAccountEntry, ObservedBatch, PositionAccountSnapshot, PositionError,
        PositionTaskResult,
    };
    let mut entries = Vec::with_capacity(input.demand().addresses().len());
    for address in input.demand().addresses() {
        match lookup.get(address.as_str()) {
            Some(Some(account)) => {
                let executable = matches!(
                    account.owner.as_str(),
                    "BPFLoader2111111111111111111111111111111111"
                        | "BPFLoaderUpgradeab1e11111111111111111111111"
                );
                let snapshot = PositionAccountSnapshot::with_executable(
                    address.clone(),
                    account.owner.clone(),
                    1_000_000,
                    executable,
                    account.data.clone(),
                )
                .unwrap();
                entries.push(ObservedAccountEntry::present(snapshot).unwrap());
            }
            Some(None) => entries.push(ObservedAccountEntry::absent(address.clone()).unwrap()),
            None => panic!("missing fixture batch account {}", address.as_str()),
        }
    }
    PositionTaskResult::from_result(
        ObservedBatch::new(
            input.demand().clone(),
            input.scan().scan_slot(),
            input.exploration_high_slot(),
            uniclaviger_data::shapes::Slot(super::FIXED_SLOT),
            input.min_context_slot(),
            entries,
        )
        .map_err(|_| PositionError::SnapshotIncomplete),
    )
}

/// Compute the real K observed snapshot, plan and T24 simulation evidence for
/// one fixture request, preserving non-zero lamports like the Host adapter.
pub fn fixture_plan_evidence(
    request: &uniclaviger_data::position::PositionRequest,
    lookup: &BTreeMap<String, Option<ChainAccount>>,
    program_accounts: &[ChainAccount],
) -> (
    uniclaviger_data::position::PositionSnapshot,
    uniclaviger_data::position::PositionPlan,
    uniclaviger_klend::SimulationEvidence,
    Vec<uniclaviger_data::position::PositionAccountSnapshot>,
) {
    use uniclaviger_data::position::{PositionReadInput, PositionTaskResult};
    use uniclaviger_klend::{ReadSnapshotStep, ReadSnapshotTask};
    let mut source =
        FixtureKlendSource::new(lookup.clone(), program_accounts.to_vec(), super::FIXED_SLOT);
    let input = PositionReadInput::new(request.clone(), None).unwrap();
    let mut task = ReadSnapshotTask::new();
    let mut step = task.start(
        &mut source,
        input,
        AccountId::new(super::FIXED_GENESIS_HASH),
        uniclaviger_data::shapes::Timestamp::from_millis(super::FIXED_NOW_MILLIS),
    );
    let snapshot = loop {
        match step {
            ReadSnapshotStep::Batch(batch_input) => {
                let answer = batch_answer(&batch_input, lookup);
                step = task.accept_batch(&mut source, answer);
            }
            ReadSnapshotStep::Done(PositionTaskResult::Completed(snapshot)) => break snapshot,
            ReadSnapshotStep::Done(PositionTaskResult::Failed(failure)) => {
                panic!("fixture read failed: {failure:?}")
            }
        }
    };
    let plan = match uniclaviger_klend::PositionPlannerTask.plan_position(request, &snapshot) {
        PositionTaskResult::Completed(plan) => plan,
        PositionTaskResult::Failed(failure) => panic!("fixture plan failed: {failure:?}"),
    };
    let evidence = match uniclaviger_klend::PositionPlannerTask.build_simulation_evidence(
        &plan,
        &snapshot,
        None,
        uniclaviger_data::shapes::Slot(super::FIXED_SLOT),
    ) {
        PositionTaskResult::Completed(evidence) => evidence,
        PositionTaskResult::Failed(failure) => panic!("fixture evidence failed: {failure:?}"),
    };
    let required = match evidence.required_post_accounts() {
        PositionTaskResult::Completed(accounts) => accounts,
        PositionTaskResult::Failed(failure) => panic!("fixture post accounts failed: {failure:?}"),
    };
    (snapshot, plan, evidence, required)
}

fn observed_pubkey_bytes(text: &str) -> [u8; 32] {
    let bytes = bs58::decode(text).into_vec().expect("pubkey decode");
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    out
}

fn observed_decimal_to_atoms(text: &str, decimals: u8) -> Option<u128> {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() > 2 {
        return None;
    }
    let whole = parts[0].parse::<u128>().ok()?;
    let mut fraction = parts.get(1).copied().unwrap_or("").to_string();
    let width = usize::from(decimals);
    if fraction.len() > width {
        fraction.truncate(width);
    }
    while fraction.len() < width {
        fraction.push('0');
    }
    let frac = if width == 0 {
        0
    } else {
        fraction.parse::<u128>().unwrap_or(0)
    };
    let mut scale = 1u128;
    for _ in 0..width {
        scale = scale.checked_mul(10)?;
    }
    whole.checked_mul(scale)?.checked_add(frac)
}

fn observed_token_account_value(
    _address: &str,
    required_snapshot: &uniclaviger_data::position::PositionAccountSnapshot,
    mint: &str,
    token_owner: &str,
    amount: u64,
    lamports: u64,
) -> Value {
    let mut data = match required_snapshot.data().len() {
        165 => required_snapshot.data().to_vec(),
        _ => {
            let mut data = vec![0u8; 165];
            data[..32].copy_from_slice(&observed_pubkey_bytes(mint));
            data[32..64].copy_from_slice(&observed_pubkey_bytes(token_owner));
            data[108] = 1;
            data
        }
    };
    data[64..72].copy_from_slice(&amount.to_le_bytes());
    json!({
        "lamports": lamports,
        "owner": required_snapshot.owner().as_str(),
        "data": [
            base64::engine::general_purpose::STANDARD.encode(&data),
            "base64",
        ],
        "executable": false,
        "rentEpoch": 0u64,
    })
}

/// Build the exact post-simulation account response for the real T24
/// validation from a plan, its required before snapshots and receipt slot.
pub fn fixture_post_accounts(
    plan: &uniclaviger_data::position::PositionPlan,
    required: &[uniclaviger_data::position::PositionAccountSnapshot],
    receipt_slot: u64,
) -> Vec<Value> {
    use uniclaviger_data::position::PositionAction;
    use uniclaviger_data::position::PositionQuote;
    let wallet = plan.wallet();
    let wallet_bytes = wallet.bytes();
    let obligation_address = plan
        .obligation()
        .cloned()
        .or_else(|| match plan.obligation_resolution() {
            uniclaviger_data::write::ObligationResolution::CreateNew { pda, .. } => {
                Some(pda.clone())
            }
            uniclaviger_data::write::ObligationResolution::UseExisting { address } => {
                Some(address.clone())
            }
        })
        .expect("plan obligation identity");
    let reserve_snapshot = required
        .iter()
        .find(|account| account.address() == plan.reserve())
        .expect("target reserve before snapshot");
    let reserve_data = reserve_snapshot.data();
    let reserve_mint = reserve_data[128..160].to_vec();
    let supply_vault_bytes = reserve_data[160..192].to_vec();
    let fee_vault_bytes = reserve_data[192..224].to_vec();
    let decimals = reserve_data[272];
    let (wallet_after, collateral_after, debt_after, supply_delta) = match plan.quote() {
        PositionQuote::Deposit(quote) => (
            quote.after().wallet_liquidity(),
            quote.after().collateral(),
            Some(quote.after().debt().as_str().to_string()),
            i128::from(quote.actual_liquidity()),
        ),
        PositionQuote::Withdraw(quote) => (
            quote.after().wallet_liquidity(),
            quote.after().collateral(),
            Some(quote.after().debt().as_str().to_string()),
            -i128::from(quote.expected_liquidity()),
        ),
        PositionQuote::Repay(quote) => (
            quote.after().wallet_liquidity(),
            quote.after().collateral(),
            Some(quote.after().debt().as_str().to_string()),
            i128::from(quote.actual_debit()),
        ),
        PositionQuote::Borrow(quote) => (
            quote.after().wallet_liquidity(),
            quote.after().collateral(),
            Some(quote.after().debt().as_str().to_string()),
            -i128::from(quote.gross_liquidity()),
        ),
    };
    let _ = PositionAction::Deposit;
    let mut out = Vec::with_capacity(required.len());
    for snapshot in required {
        let address = snapshot.address();
        let exists = !snapshot.data().is_empty() && snapshot.lamports() > 0;
        let lamports_before = snapshot.lamports();
        if address == &obligation_address {
            let mut data = snapshot.data().to_vec();
            if data.len() < 3344 {
                data = vec![0u8; 3344];
                data[..8].copy_from_slice(&[168, 206, 141, 106, 88, 76, 172, 167]);
                data[32..64].copy_from_slice(&observed_pubkey_bytes(plan.market().as_str()));
                data[64..96].copy_from_slice(&wallet_bytes);
            }
            data[24] = 0;
            data[16..24].copy_from_slice(&receipt_slot.to_le_bytes());
            data[28..32].copy_from_slice(&2_000_000_000u32.to_le_bytes());
            data[2760..2792].fill(0);
            let target = observed_pubkey_bytes(plan.reserve().as_str());
            let mut chosen_deposit = None;
            for index in 0..8usize {
                let base = 96 + index * 136;
                if data[base..base + 32] == target {
                    chosen_deposit = Some(base);
                    break;
                }
                if data[base..base + 32].iter().all(|byte| *byte == 0) && chosen_deposit.is_none() {
                    chosen_deposit = Some(base);
                }
            }
            let base = chosen_deposit.expect("obligation deposit slot");
            data[base..base + 32].copy_from_slice(&target);
            data[base + 32..base + 40].copy_from_slice(&collateral_after.to_le_bytes());
            if let Some(debt) = &debt_after {
                let atoms = observed_decimal_to_atoms(debt, decimals).unwrap_or(0);
                let amount_sf = atoms << 60;
                let mut chosen_borrow = None;
                for index in 0..8usize {
                    let base = 1208 + index * 200;
                    if data[base..base + 32] == target {
                        chosen_borrow = Some(base);
                        break;
                    }
                    if data[base..base + 32].iter().all(|byte| *byte == 0)
                        && chosen_borrow.is_none()
                    {
                        chosen_borrow = Some(base);
                    }
                }
                if atoms > 0 {
                    let base = chosen_borrow.expect("obligation borrow slot");
                    data[base..base + 32].copy_from_slice(&target);
                    data[base + 88..base + 104].copy_from_slice(&amount_sf.to_le_bytes());
                } else if let Some(base) = chosen_borrow {
                    if data[base..base + 32] == target {
                        data[base + 88..base + 104].copy_from_slice(&amount_sf.to_le_bytes());
                    }
                }
            }
            out.push(json!({
                "lamports": if lamports_before == 0 { 10_000_000u64 } else { lamports_before },
                "owner": snapshot.owner().as_str(),
                "data": [
                    base64::engine::general_purpose::STANDARD.encode(&data),
                    "base64",
                ],
                "executable": false,
                "rentEpoch": 0u64,
            }));
            continue;
        }
        if address.as_str() == plan.reserve().as_str()
            || (snapshot.data().len() > OBSERVED_RES_PYTH_ORACLE + 32
                && snapshot.data().len() >= 8
                && snapshot.data()[..8] == OBSERVED_RESERVE_DISCRIMINATOR)
        {
            let mut data = snapshot.data().to_vec();
            data[24] = 0;
            data[16..24].copy_from_slice(&receipt_slot.to_le_bytes());
            let old_ts = u32::from_le_bytes(data[28..32].try_into().unwrap());
            data[28..32].copy_from_slice(&old_ts.wrapping_add(1).to_le_bytes());
            out.push(json!({
                "lamports": lamports_before,
                "owner": snapshot.owner().as_str(),
                "data": [
                    base64::engine::general_purpose::STANDARD.encode(&data),
                    "base64",
                ],
                "executable": false,
                "rentEpoch": 0u64,
            }));
            continue;
        }
        let address_bytes = observed_pubkey_bytes(address.as_str());
        let is_supply_vault = address_bytes == supply_vault_bytes.as_slice();
        let is_fee_vault = address_bytes == fee_vault_bytes.as_slice();
        let is_token_like = snapshot.owner().as_str() == super::token_program()
            || (exists && snapshot.data().len() == 165);
        if is_supply_vault {
            let before_amount = if exists {
                u64::from_le_bytes(snapshot.data()[64..72].try_into().unwrap())
            } else {
                0
            };
            let after = if supply_delta >= 0 {
                before_amount.saturating_add(supply_delta as u64)
            } else {
                before_amount.saturating_sub((-supply_delta) as u64)
            };
            let owner_bytes = snapshot.data()[32..64].to_vec();
            let mut token_owner = bs58::encode(owner_bytes).into_string();
            if exists && snapshot.data().len() != 165 {
                token_owner = bs58::encode([0u8; 32]).into_string();
            }
            let _ = token_owner;
            out.push(observed_token_account_value(
                address.as_str(),
                snapshot,
                &bs58::encode(reserve_mint.clone()).into_string(),
                &bs58::encode(if exists && snapshot.data().len() == 165 {
                    snapshot.data()[32..64].to_vec()
                } else {
                    vec![0u8; 32]
                })
                .into_string(),
                after,
                if lamports_before == 0 {
                    1_000_000
                } else {
                    lamports_before
                },
            ));
            continue;
        }
        if is_fee_vault {
            let before_amount = if exists {
                u64::from_le_bytes(snapshot.data()[64..72].try_into().unwrap())
            } else {
                0
            };
            out.push(observed_token_account_value(
                address.as_str(),
                snapshot,
                &bs58::encode(reserve_mint.clone()).into_string(),
                &bs58::encode(snapshot.data()[32..64].to_vec()).into_string(),
                before_amount,
                if lamports_before == 0 {
                    1_000_000
                } else {
                    lamports_before
                },
            ));
            continue;
        }
        let wallet_owned =
            exists && snapshot.data().len() == 165 && snapshot.data()[32..64] == wallet_bytes;
        if is_token_like && (wallet_owned || !exists) {
            let amount = wallet_after.unwrap_or_else(|| {
                if exists {
                    u64::from_le_bytes(snapshot.data()[64..72].try_into().unwrap())
                } else {
                    0
                }
            });
            let mint_text = if exists && snapshot.data().len() == 165 {
                bs58::encode(snapshot.data()[..32].to_vec()).into_string()
            } else {
                plan.liquidity_mint().0.clone()
            };
            out.push(observed_token_account_value(
                address.as_str(),
                snapshot,
                &mint_text,
                wallet.as_str(),
                amount,
                if exists { lamports_before } else { 10_000_000 },
            ));
            continue;
        }
        if !exists {
            // Created metadata or another created program account.
            out.push(json!({
                "lamports": 10_000_000u64,
                "owner": snapshot.owner().as_str(),
                "data": [
                    base64::engine::general_purpose::STANDARD.encode(vec![7u8; 1_032]),
                    "base64",
                ],
                "executable": false,
                "rentEpoch": 0u64,
            }));
            continue;
        }
        out.push(json!({
            "lamports": lamports_before,
            "owner": snapshot.owner().as_str(),
            "data": [
                base64::engine::general_purpose::STANDARD.encode(snapshot.data()),
                "base64",
            ],
            "executable": false,
            "rentEpoch": 0u64,
        }));
    }
    out
}

/// Build a synthetic observed snapshot for isolated Host machine tests that
/// inject a scripted planner port (no real K reader/plan/evidence involved).
pub fn scripted_observed_snapshot(
    plan: &uniclaviger_data::position::PositionPlan,
    genesis_hash: AccountId,
    block_time: Option<uniclaviger_data::shapes::Timestamp>,
    observed_at: uniclaviger_data::shapes::Timestamp,
) -> uniclaviger_data::position::PositionSnapshot {
    use uniclaviger_data::position::{
        PositionAccountSnapshot, PositionChainContext, PositionCompletenessEvidence,
        PositionSnapshot,
    };
    let slot = uniclaviger_data::shapes::Slot(super::FIXED_SLOT);
    let mut addresses = Vec::new();
    for address in [
        plan.market().clone(),
        plan.reserve().clone(),
        plan.obligation()
            .cloned()
            .unwrap_or_else(|| plan.market().clone()),
    ] {
        if !addresses.contains(&address) {
            addresses.push(address);
        }
    }
    let accounts: Vec<PositionAccountSnapshot> = addresses
        .iter()
        .enumerate()
        .map(|(index, address)| {
            PositionAccountSnapshot::new(
                address.clone(),
                AccountId::new(super::KLEND_PROGRAM_ID),
                7_000 + index as u64,
                vec![1u8],
            )
            .unwrap()
        })
        .collect();
    let chain = PositionChainContext::new(
        uniclaviger_data::shapes::Network::MainnetBeta,
        genesis_hash,
        slot,
        None,
        block_time,
        observed_at,
    )
    .unwrap();
    let evidence = PositionCompletenessEvidence::new(
        AccountId::new(super::KLEND_PROGRAM_ID),
        slot,
        1,
        accounts.len() as u32,
        true,
        true,
    )
    .unwrap();
    PositionSnapshot::new(
        plan.scope().clone(),
        chain,
        evidence,
        plan.wallet().clone(),
        plan.market().clone(),
        plan.obligation().cloned(),
        plan.reserve().clone(),
        accounts,
    )
    .unwrap()
}

/// Scripted post-account request matching the synthetic observed snapshot.
pub fn scripted_post_accounts(
    snapshot: &uniclaviger_data::position::PositionSnapshot,
) -> (
    uniclaviger_data::shapes::Slot,
    Vec<uniclaviger_data::position::PositionAccountSnapshot>,
) {
    (
        uniclaviger_data::shapes::Slot(super::FIXED_SLOT),
        snapshot.accounts().to_vec(),
    )
}

/// Scope owner and feed-construction helpers for offline Host wiring tests.
pub const SCOPE_OWNER: &str = "HFn8GnPADiny6XqUoWE8uRPPxb29ikn4yTuPa9MF2fWJ";
pub const SCOPE_DISCRIMINATOR_HEX: &str = "598076dd0648b492";

fn scope_pubkey_bytes(text: &str) -> [u8; 32] {
    let bytes = bs58::decode(text).into_vec().expect("scope pubkey decode");
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    out
}

/// Build one complete Scope OraclePrices account with the two synthetic
/// entries used by the offline Scope wiring fixtures (spot 13 and TWAP 456).
pub fn scope_feed_account(
    address: &str,
    slot: u64,
    unix_seconds: i64,
    value: u64,
    exponent: u64,
) -> ChainAccount {
    let mut data = vec![0u8; 28_712];
    let discriminator: [u8; 8] = [0x59, 0x80, 0x76, 0xdd, 0x06, 0x48, 0xb4, 0x92];
    data[..8].copy_from_slice(&discriminator);
    for index in [13usize, 456usize] {
        let offset = 40 + 56 * index;
        data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
        data[offset + 8..offset + 16].copy_from_slice(&exponent.to_le_bytes());
        data[offset + 16..offset + 24].copy_from_slice(&slot.to_le_bytes());
        data[offset + 24..offset + 32].copy_from_slice(&unix_seconds.to_le_bytes());
    }
    super::rpc::observed_chain_account(address, SCOPE_OWNER, data, slot)
}

/// Rewrite one fixture reserve into a valid single-segment Scope-only reserve.
pub fn configure_scope_reserve_data(data: &mut [u8], feed: &str) {
    for offset in [5160usize, 5192, 5224] {
        data[offset..offset + 32].fill(0);
    }
    data[5112..5112 + 32].copy_from_slice(&scope_pubkey_bytes(feed));
    for (offset, index) in [(5144usize, 13u16), (5152, 456u16)] {
        data[offset..offset + 2].copy_from_slice(&index.to_le_bytes());
        for i in 1..4 {
            data[offset + i * 2..offset + i * 2 + 2].copy_from_slice(&u16::MAX.to_le_bytes());
        }
    }
    data[5088..5096].copy_from_slice(&300u64.to_le_bytes());
    data[5096..5104].copy_from_slice(&180u64.to_le_bytes());
    data[5104..5112].copy_from_slice(&240u64.to_le_bytes());
    data[5064..5072].copy_from_slice(&0u64.to_le_bytes());
    data[5072..5080].copy_from_slice(&0u64.to_le_bytes());
    data[5080..5088].copy_from_slice(&0u64.to_le_bytes());
    data[5256] = 0;
}

/// Convert every reserve account in an observed lookup to Scope pricing and
/// add the shared read-only Scope feed account.
pub fn convert_lookup_to_scope(
    lookup: &mut BTreeMap<String, Option<ChainAccount>>,
    feed: &str,
    slot: u64,
    unix_seconds: i64,
) {
    for entry in lookup.values_mut() {
        if let Some(account) = entry {
            if account.owner.as_str() == super::KLEND_PROGRAM_ID && account.data.len() == 8_624 {
                configure_scope_reserve_data(&mut account.data, feed);
            }
        }
    }
    lookup.insert(
        feed.to_string(),
        Some(scope_feed_account(feed, slot, unix_seconds, 1_000_000, 6)),
    );
}
