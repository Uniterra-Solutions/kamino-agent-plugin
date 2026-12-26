//! T37 Scope synthetic RPC replay fixtures and strict isolated transport.
#![allow(dead_code)]
//!
//! Every exchange is declared as synthetic data; the replay handle asserts the
//! exact single endpoint, transport kind, method, params and order, and fails
//! immediately on any undeclared call. No test here opens a network connection.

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

pub(crate) const PUBLIC_WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
pub(crate) const PUBLIC_MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
pub(crate) const PUBLIC_OBLIGATION: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
pub(crate) const PUBLIC_RESERVE: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";
pub(crate) const PUBLIC_SCOPE_FEED: &str = "3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH";
pub(crate) const REPLAY_ENDPOINT: &str = "https://rpc.position-scope-mainnet.invalid/replay";
pub(crate) const REPLAY_CASES: [&str; 4] = ["deposit", "withdraw", "repay", "borrow"];
pub(crate) const T29_CAPTURE: &str =
    "rpc/position-scope-mainnet/independent-exploration-capture.json";
pub(crate) const T29_EXPECTED: &str = "rpc/position-scope-mainnet/expected-corrected.json";
pub(crate) const T29_FEED_DECODE: &str =
    "rpc/position-scope-mainnet/scope-types-and-feed-decode.json";
pub(crate) const T29_CLI_MANIFEST: &str = "klend/position/scope/cli/manifest.json";

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RecordedExchange {
    pub(crate) transport: String,
    pub(crate) method: String,
    pub(crate) params: Value,
    pub(crate) result: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ScopeCase {
    pub(crate) id: String,
    pub(crate) command: String,
    pub(crate) argv: Vec<String>,
    pub(crate) slots: Value,
    pub(crate) exchanges: Vec<RecordedExchange>,
    pub(crate) expected: Value,
    pub(crate) root: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ReplayTraceEntry {
    pub(crate) transport: String,
    pub(crate) url: String,
    pub(crate) method: String,
    pub(crate) params: Value,
}

pub(crate) fn load_json(relative: &str) -> Value {
    let path = fixture_path(relative);
    serde_json::from_str(
        &fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display())),
    )
    .unwrap_or_else(|e| panic!("parse {}: {e}", path.display()))
}

pub(crate) fn load_cli_manifest() -> Value {
    load_json(T29_CLI_MANIFEST)
}

pub(crate) fn parse_exchanges(root: &Value) -> Vec<RecordedExchange> {
    root["exchanges"]
        .as_array()
        .expect("scope fixture exchanges array")
        .iter()
        .enumerate()
        .map(|(index, entry)| RecordedExchange {
            transport: entry["transport"]
                .as_str()
                .unwrap_or_else(|| panic!("exchange {index} transport"))
                .to_string(),
            method: entry["method"]
                .as_str()
                .unwrap_or_else(|| panic!("exchange {index} method"))
                .to_string(),
            params: entry["params"].clone(),
            result: entry["result"].clone(),
        })
        .collect()
}

pub(crate) fn load_case_root(id: &str) -> Value {
    load_json(&format!("rpc/position-scope-mainnet/replay/{id}.json"))
}

pub(crate) fn load_case(id: &str) -> ScopeCase {
    let root = load_case_root(id);
    let argv = root["argv"]
        .as_array()
        .expect("fixture argv")
        .iter()
        .map(|value| value.as_str().expect("argv string").to_string())
        .collect();
    ScopeCase {
        id: root["caseId"].as_str().expect("caseId").to_string(),
        command: root["command"].as_str().expect("command").to_string(),
        argv,
        slots: root["slots"].clone(),
        exchanges: parse_exchanges(&root),
        expected: root["expected"].clone(),
        root,
    }
}

pub(crate) fn load_all_cases() -> Vec<ScopeCase> {
    REPLAY_CASES.iter().map(|id| load_case(id)).collect()
}

struct ReplayState {
    endpoint: String,
    exchanges: VecDeque<RecordedExchange>,
    trace: Vec<ReplayTraceEntry>,
    tx_calls: Vec<String>,
}

#[derive(Clone)]
pub(crate) struct ReplayHandle {
    state: Rc<RefCell<ReplayState>>,
}

impl ReplayHandle {
    pub(crate) fn new(endpoint: impl Into<String>, exchanges: Vec<RecordedExchange>) -> Self {
        Self {
            state: Rc::new(RefCell::new(ReplayState {
                endpoint: endpoint.into(),
                exchanges: exchanges.into(),
                trace: Vec::new(),
                tx_calls: Vec::new(),
            })),
        }
    }

    pub(crate) fn from_case(case: &ScopeCase) -> Self {
        Self::new(REPLAY_ENDPOINT, case.exchanges.clone())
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

    pub(crate) fn remaining(&self) -> usize {
        self.state.borrow().exchanges.len()
    }

    pub(crate) fn tx_calls(&self) -> Vec<String> {
        self.state.borrow().tx_calls.clone()
    }

    fn next_exchange(&self, transport: &str, url: &str, body: &str) -> (u16, String) {
        let parsed: Value = serde_json::from_str(body)
            .unwrap_or_else(|e| panic!("{transport} replay body is not JSON: {e}: {body}"));
        let method = parsed["method"]
            .as_str()
            .unwrap_or_else(|| panic!("{transport} replay request lacks method"))
            .to_string();
        let params = parsed.get("params").cloned().unwrap_or(Value::Null);
        let mut state = self.state.borrow_mut();
        assert_eq!(
            url, state.endpoint,
            "scope replay escaped the single synthetic endpoint"
        );
        state.trace.push(ReplayTraceEntry {
            transport: transport.to_string(),
            url: url.to_string(),
            method: method.clone(),
            params: params.clone(),
        });
        if transport == "tx" {
            state.tx_calls.push(method.clone());
        }
        let exchange = state.exchanges.pop_front().unwrap_or_else(|| {
            panic!(
                "unexpected extra {transport} RPC call {method} params={params}; synthetic script exhausted"
            )
        });
        assert_eq!(
            exchange.transport, transport,
            "synthetic transport mismatch for {method}: front={} method={} params={}",
            exchange.transport, exchange.method, exchange.params
        );
        assert_eq!(
            exchange.method, method,
            "synthetic RPC method order mismatch at {method}"
        );
        assert_eq!(
            exchange.params, params,
            "synthetic RPC params mismatch for {method}"
        );
        let body = json!({"jsonrpc": "2.0", "id": 1, "result": exchange.result}).to_string();
        (200, body)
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
        let (status, body) = self.handle.next_exchange("tx", &request.url, &request.body);
        Ok(TxHttpResponse { status, body })
    }
}

pub(crate) fn set_exchange_result(exchanges: &mut [RecordedExchange], method: &str, result: Value) {
    let entry = exchanges
        .iter_mut()
        .find(|exchange| exchange.method == method)
        .unwrap_or_else(|| panic!("missing exchange {method}"));
    entry.result = result;
}
