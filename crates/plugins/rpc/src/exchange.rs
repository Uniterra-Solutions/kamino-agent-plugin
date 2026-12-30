//! RPC exchange task handle and private JSON-RPC 2.0 implementation.
//!
//! This module encodes one JSON-RPC 2.0 POST request, classifies transport,
//! HTTP and JSON-RPC failures as pure functions, decodes Solana account data
//! and drives the declared `rpc_exchange_flow` state machine. It never reads a
//! clock, waits, sleeps, retries or backs off; timeout, retry and backoff
//! scheduling belong to the Host outside this task. It returns typed result
//! classes only, never a control retryable decision.
//!
//! Standard Solana `getProgramAccounts` has no cursor option. When a query
//! carries a cursor, the cursor is encoded as a provider pagination extension
//! (`cursor` option inside the `getProgramAccounts` config object) for
//! providers that offer a cursor-paginated equivalent; the plugin never assumes
//! that a plain standard node paginates. Providers that do not support the
//! extension reject the config (mapped to `Rejected`), and a continuation
//! cursor is only read from provider response fields (`nextCursor` /
//! `next_cursor`), never invented.

use serde_json::{Map, Value, json};
use uniclaviger_data::contracts::StopReason;
use uniclaviger_data::shapes::{AccountFilter, AccountId, ChainAccount, Slot, WalletAddress};

use crate::task::{RpcResultClass, RpcTaskOutcome, rpc_exchange_flow};
use crate::{
    RpcCallOutcome, RpcCallRequest, RpcHttpRequest, RpcQuery, RpcTransport, RpcTransportError,
};

const RPC_ID: u64 = 1;
const TRUNCATED_KEYS: &[&str] = &[
    "truncated",
    "isTruncated",
    "is_truncated",
    "limitReached",
    "limit_reached",
    "capped",
];
const INTERRUPTED_KEYS: &[&str] = &[
    "interrupted",
    "paginationInterrupted",
    "pagination_interrupted",
];
const CURSOR_KEYS: &[&str] = &["next_cursor", "nextCursor"];

/// RPC exchange task wrapper over an injected transport.
pub struct RpcTask<'a> {
    transport: &'a dyn RpcTransport,
}

impl<'a> RpcTask<'a> {
    pub fn new(transport: &'a dyn RpcTransport) -> Self {
        Self { transport }
    }

    /// Run one RPC exchange task through its declared state machine.
    pub fn run(&self, request: &RpcCallRequest) -> RpcTaskOutcome {
        let mut state = transition(
            rpc_exchange_flow::State::Accepted,
            rpc_exchange_flow::Event::Accept,
        );
        let body = match encode_request(request) {
            Ok(body) => body,
            Err(stop) => {
                // The machine has no preflight state. Advance the dispatch
                // stage without issuing a transport call, then route to the
                // refused/unsupported decode cell.
                state = transition(state, rpc_exchange_flow::Event::Send);
                state = transition(
                    state,
                    if stop == StopReason::Unsupported {
                        rpc_exchange_flow::Event::UnsupportedQuery
                    } else {
                        rpc_exchange_flow::Event::HttpRefused
                    },
                );
                let class = class_for_stop(stop);
                return finish(state, failure_outcome(class, stop));
            }
        };

        match self.transport.post(&RpcHttpRequest {
            url: request.url.clone(),
            body,
        }) {
            Err(RpcTransportError::Timeout) => {
                state = transition(state, rpc_exchange_flow::Event::TransportTimedOut);
                state = transition(state, rpc_exchange_flow::Event::Receive);
                finish(
                    state,
                    failure_outcome(RpcResultClass::UnavailableTimeout, StopReason::Timeout),
                )
            }
            Err(RpcTransportError::ConnectionFailed) => {
                state = transition(state, rpc_exchange_flow::Event::TransportFailed);
                state = transition(state, rpc_exchange_flow::Event::Receive);
                finish(
                    state,
                    failure_outcome(RpcResultClass::Failed, StopReason::SourceFailed),
                )
            }
            Ok(response) => {
                state = transition(state, rpc_exchange_flow::Event::Send);
                if let Some(stop) = classify_http_status(response.status) {
                    state = transition(state, rpc_exchange_flow::Event::HttpRefused);
                    return finish(state, failure_outcome(class_for_stop(stop), stop));
                }
                state = transition(state, rpc_exchange_flow::Event::Receive);

                let parsed = match parse_rpc_response(&response.body, RPC_ID) {
                    Ok(parsed) => parsed,
                    Err(stop) => {
                        return finish(state, failure_outcome(class_for_stop(stop), stop));
                    }
                };
                let decoded = match decode_response(&request.query, &parsed) {
                    Ok(decoded) => decoded,
                    Err(stop) => {
                        return finish(state, failure_outcome(class_for_stop(stop), stop));
                    }
                };

                let (requested_cursor, is_program_accounts) = match &request.query {
                    RpcQuery::ProgramAccounts { cursor, .. } => (cursor.as_deref(), true),
                    RpcQuery::AccountInfo { .. } => (None, false),
                };
                let next_cursor = if is_program_accounts {
                    parsed.next_cursor.clone()
                } else {
                    None
                };
                let (class, stop_reason) = if parsed.truncated {
                    (
                        RpcResultClass::StoppedByBudget,
                        Some(StopReason::LimitReached),
                    )
                } else if parsed.interrupted {
                    (
                        RpcResultClass::Failed,
                        Some(StopReason::PaginationInterrupted),
                    )
                } else if decoded.context_slot.is_none() {
                    (RpcResultClass::Failed, Some(StopReason::SourceFailed))
                } else if is_program_accounts
                    && cursor_is_duplicate(requested_cursor, next_cursor.as_deref())
                {
                    (
                        RpcResultClass::StoppedDuplicateCursor,
                        Some(StopReason::DuplicateCursor),
                    )
                } else {
                    (RpcResultClass::Complete, None)
                };
                let outcome = RpcCallOutcome {
                    result_class: class,
                    context_slot: decoded.context_slot,
                    accounts: decoded.accounts,
                    next_cursor,
                    stop_reason,
                };
                finish(state, outcome)
            }
        }
    }
}

fn transition(
    state: rpc_exchange_flow::State,
    event: rpc_exchange_flow::Event,
) -> rpc_exchange_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "rpc_exchange_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

fn finish(state: rpc_exchange_flow::State, outcome: RpcCallOutcome) -> RpcTaskOutcome {
    let class = outcome.result_class;
    let decoding_event = match class {
        RpcResultClass::Complete => rpc_exchange_flow::Event::Decode,
        RpcResultClass::StoppedByBudget => rpc_exchange_flow::Event::BudgetExhausted,
        RpcResultClass::StoppedDuplicateCursor => rpc_exchange_flow::Event::DuplicateCursorStop,
        RpcResultClass::UnavailableTimeout
        | RpcResultClass::Refused
        | RpcResultClass::Failed
        | RpcResultClass::Unsupported => rpc_exchange_flow::Event::DecodeFailed,
    };
    let reach_event = match class {
        RpcResultClass::Complete => rpc_exchange_flow::Event::ReachComplete,
        RpcResultClass::UnavailableTimeout => rpc_exchange_flow::Event::ReachTimeout,
        RpcResultClass::Refused => rpc_exchange_flow::Event::ReachRefused,
        RpcResultClass::StoppedByBudget => rpc_exchange_flow::Event::ReachBudget,
        RpcResultClass::StoppedDuplicateCursor => rpc_exchange_flow::Event::ReachDuplicateCursor,
        RpcResultClass::Failed => rpc_exchange_flow::Event::ReachFailed,
        RpcResultClass::Unsupported => rpc_exchange_flow::Event::ReachUnsupported,
    };
    let finalizing = transition(transition(state, decoding_event), reach_event);
    debug_assert_eq!(finalizing, class.terminal_state());
    RpcTaskOutcome::new(finalizing, outcome)
}

fn failure_outcome(class: RpcResultClass, stop: StopReason) -> RpcCallOutcome {
    RpcCallOutcome {
        result_class: class,
        context_slot: None,
        accounts: Vec::new(),
        next_cursor: None,
        stop_reason: Some(stop),
    }
}

fn class_for_stop(stop: StopReason) -> RpcResultClass {
    match stop {
        StopReason::LimitReached => RpcResultClass::StoppedByBudget,
        StopReason::DuplicateCursor => RpcResultClass::StoppedDuplicateCursor,
        StopReason::Timeout => RpcResultClass::UnavailableTimeout,
        StopReason::Rejected => RpcResultClass::Refused,
        StopReason::Unsupported => RpcResultClass::Unsupported,
        StopReason::SourceFailed | StopReason::PaginationInterrupted => RpcResultClass::Failed,
    }
}

fn validate_url(url: &str) -> Result<(), StopReason> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err(StopReason::Rejected);
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err(StopReason::Unsupported);
    }
    // Only mainnet is supported. A devnet or testnet endpoint is reported as
    // unsupported and never silently mapped to a mainnet endpoint.
    if lower.contains("devnet") || lower.contains("testnet") {
        return Err(StopReason::Unsupported);
    }
    Ok(())
}

fn validate_query(query: &RpcQuery) -> Result<(), StopReason> {
    match query {
        RpcQuery::ProgramAccounts { program_id, .. } => {
            WalletAddress::parse(program_id.as_str()).map_err(|_| StopReason::Rejected)?;
        }
        RpcQuery::AccountInfo { address } => {
            WalletAddress::parse(address.as_str()).map_err(|_| StopReason::Rejected)?;
        }
    }
    Ok(())
}

/// Encode one JSON-RPC 2.0 request.
///
/// `getProgramAccounts` uses base64 for account data and for every memcmp
/// filter value (`encoding: "base64"`, fixed for this plugin). The standard
/// method has no cursor; a cursor is placed in the provider extension field
/// `cursor` of the config object as described in the module comment.
fn encode_request(request: &RpcCallRequest) -> Result<String, StopReason> {
    validate_url(&request.url)?;
    validate_query(&request.query)?;
    let (method, params) = match &request.query {
        RpcQuery::ProgramAccounts {
            program_id,
            filters,
            data_slice,
            cursor,
        } => {
            let encoded_filters: Vec<Value> = filters
                .iter()
                .map(|AccountFilter { offset, value }| {
                    json!({
                        "memcmp": {
                            "offset": offset,
                            "bytes": encode_base64(value),
                            "encoding": "base64",
                        }
                    })
                })
                .collect();
            let mut config = Map::new();
            config.insert("encoding".to_string(), json!("base64"));
            config.insert("withContext".to_string(), json!(true));
            config.insert("filters".to_string(), Value::Array(encoded_filters));
            if let Some(slice) = data_slice {
                config.insert(
                    "dataSlice".to_string(),
                    json!({ "offset": slice.offset, "length": slice.length }),
                );
            }
            if let Some(cursor) = cursor {
                config.insert("cursor".to_string(), json!(cursor));
            }
            (
                "getProgramAccounts",
                json!([program_id.as_str(), Value::Object(config)]),
            )
        }
        RpcQuery::AccountInfo { address } => (
            "getAccountInfo",
            json!([address.as_str(), { "encoding": "base64" }]),
        ),
    };
    let body = json!({
        "jsonrpc": "2.0",
        "id": RPC_ID,
        "method": method,
        "params": params,
    });
    serde_json::to_string(&body).map_err(|_| StopReason::SourceFailed)
}

fn encode_base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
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

fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn decode_base64(input: &str) -> Result<Vec<u8>, ()> {
    let bytes = input.as_bytes();
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    let mut padding = 0usize;
    while padding < bytes.len() && bytes[bytes.len() - 1 - padding] == b'=' {
        padding += 1;
    }
    if padding > 2 {
        return Err(());
    }
    let data_len = bytes.len() - padding;
    if bytes[..data_len].contains(&b'=') {
        return Err(());
    }
    if padding > 0 && !bytes.len().is_multiple_of(4) {
        return Err(());
    }
    match data_len % 4 {
        0 => {
            if padding > 0 {
                return Err(());
            }
        }
        1 => return Err(()),
        2 => {
            if padding > 0 && padding != 2 {
                return Err(());
            }
        }
        3 => {
            if padding > 0 && padding != 1 {
                return Err(());
            }
        }
        _ => return Err(()),
    }

    let mut out = Vec::with_capacity(bytes.len() / 4 * 3 + 2);
    let mut index = 0;
    while index < data_len {
        let remaining = data_len - index;
        let chunk = if remaining >= 4 { 4 } else { remaining };
        let v0 = base64_value(bytes[index]).ok_or(())?;
        let v1 = base64_value(bytes[index + 1]).ok_or(())?;
        if chunk == 2 {
            if v1 & 0x0f != 0 {
                return Err(());
            }
            out.push((v0 << 2) | (v1 >> 4));
        } else {
            let v2 = base64_value(bytes[index + 2]).ok_or(())?;
            if chunk == 3 {
                if v2 & 0x03 != 0 {
                    return Err(());
                }
                out.push((v0 << 2) | (v1 >> 4));
                out.push((v1 << 4) | (v2 >> 2));
            } else {
                let v3 = base64_value(bytes[index + 3]).ok_or(())?;
                out.push((v0 << 2) | (v1 >> 4));
                out.push((v1 << 4) | (v2 >> 2));
                out.push((v2 << 6) | v3);
            }
        }
        index += chunk;
    }
    Ok(out)
}

fn classify_http_status(status: u16) -> Option<StopReason> {
    if (200..300).contains(&status) {
        return None;
    }
    Some(match status {
        408 | 504 => StopReason::Timeout,
        429 => StopReason::LimitReached,
        400..=499 => StopReason::Rejected,
        500..=599 => StopReason::SourceFailed,
        _ => StopReason::SourceFailed,
    })
}

fn classify_jsonrpc_error(code: i64, message: &str) -> StopReason {
    let lower = message.to_ascii_lowercase();
    if code == -32601 {
        return StopReason::Unsupported;
    }
    if code == -32600 || code == -32602 {
        return StopReason::Rejected;
    }
    if code == -32005 || code == -32007 {
        return StopReason::LimitReached;
    }
    if lower.contains("pagination interrupted") || lower.contains("interrupted") {
        return StopReason::PaginationInterrupted;
    }
    if lower.contains("timeout") || lower.contains("timed out") || lower.contains("time out") {
        return StopReason::Timeout;
    }
    if lower.contains("rate limit")
        || lower.contains("too many request")
        || lower.contains("limit exceeded")
        || lower.contains("request limit")
        || lower.contains("truncated")
        || lower.contains("max results")
        || lower.contains("maximum results")
        || lower.contains("result limit")
    {
        return StopReason::LimitReached;
    }
    if lower.contains("filter")
        && (lower.contains("not supported")
            || lower.contains("unsupported")
            || lower.contains("invalid")
            || lower.contains("rejected"))
    {
        return StopReason::Rejected;
    }
    if lower.contains("invalid param")
        || lower.contains("invalid request")
        || lower.contains("unsupported encoding")
        || lower.contains("rejected")
        || lower.contains("forbidden")
        || lower.contains("denied")
    {
        return StopReason::Rejected;
    }
    if lower.contains("method not found")
        || lower.contains("unsupported method")
        || lower.contains("method is not supported")
        || lower.contains("unsupported")
    {
        return StopReason::Unsupported;
    }
    StopReason::SourceFailed
}

struct ParsedResponse {
    result: Value,
    next_cursor: Option<String>,
    truncated: bool,
    interrupted: bool,
}

fn parse_rpc_response(body: &str, expected_id: u64) -> Result<ParsedResponse, StopReason> {
    let value: Value = serde_json::from_str(body).map_err(|_| StopReason::SourceFailed)?;
    let object = value.as_object().ok_or(StopReason::SourceFailed)?;
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Err(StopReason::SourceFailed);
    }
    if object.get("id").and_then(Value::as_u64) != Some(expected_id) {
        return Err(StopReason::SourceFailed);
    }
    let error = object.get("error").filter(|value| !value.is_null());
    let result = object.get("result");
    if let Some(error) = error {
        if result.is_some_and(|result| !result.is_null()) {
            return Err(StopReason::SourceFailed);
        }
        let error_object = error.as_object().ok_or(StopReason::SourceFailed)?;
        let code = error_object
            .get("code")
            .and_then(Value::as_i64)
            .ok_or(StopReason::SourceFailed)?;
        let message = error_object
            .get("message")
            .and_then(Value::as_str)
            .ok_or(StopReason::SourceFailed)?;
        if let Some(data) = error_object.get("data")
            && data
                .get("truncated")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        {
            return Err(StopReason::LimitReached);
        }
        return Err(classify_jsonrpc_error(code, message));
    }
    let result = result.ok_or(StopReason::SourceFailed)?;
    let mut maps = vec![object];
    if let Some(result_object) = result.as_object() {
        maps.push(result_object);
    }
    let truncated = read_flag(&maps, TRUNCATED_KEYS)?;
    let interrupted = read_flag(&maps, INTERRUPTED_KEYS)?;
    let next_cursor = read_cursor(&maps)?;
    Ok(ParsedResponse {
        result: result.clone(),
        next_cursor,
        truncated,
        interrupted,
    })
}

fn read_flag(maps: &[&Map<String, Value>], keys: &[&str]) -> Result<bool, StopReason> {
    let mut flag = false;
    for map in maps {
        for key in keys {
            if let Some(value) = map.get(*key) {
                if value.is_null() {
                    continue;
                }
                let value = value.as_bool().ok_or(StopReason::SourceFailed)?;
                flag |= value;
            }
        }
        if let Some(status) = map.get("status").and_then(Value::as_str) {
            let lower = status.to_ascii_lowercase();
            if lower == "truncated" || lower == "limit_reached" || lower == "limitreached" {
                flag = true;
            }
        }
    }
    Ok(flag)
}

fn read_cursor(maps: &[&Map<String, Value>]) -> Result<Option<String>, StopReason> {
    let mut cursor: Option<String> = None;
    for map in maps {
        for key in CURSOR_KEYS {
            if let Some(value) = map.get(*key) {
                if value.is_null() {
                    continue;
                }
                let parsed = value.as_str().ok_or(StopReason::SourceFailed)?;
                if let Some(existing) = &cursor {
                    if existing != parsed {
                        return Err(StopReason::SourceFailed);
                    }
                } else {
                    cursor = Some(parsed.to_string());
                }
            }
        }
    }
    Ok(cursor)
}

fn extract_context_slot(result: &Value) -> Result<Option<Slot>, StopReason> {
    let Some(object) = result.as_object() else {
        return Ok(None);
    };
    let Some(context) = object.get("context") else {
        return Ok(None);
    };
    if context.is_null() {
        return Ok(None);
    }
    let context_object = context.as_object().ok_or(StopReason::SourceFailed)?;
    match context_object.get("slot") {
        None | Some(Value::Null) => Ok(None),
        Some(slot) => slot
            .as_u64()
            .map(|slot| Some(Slot(slot)))
            .ok_or(StopReason::SourceFailed),
    }
}

fn parse_address(raw: &str) -> Result<AccountId, StopReason> {
    let wallet = WalletAddress::parse(raw).map_err(|_| StopReason::SourceFailed)?;
    Ok(AccountId::new(wallet.as_str()))
}

fn decode_data_field(value: &Value) -> Result<Vec<u8>, StopReason> {
    let array = value.as_array().ok_or(StopReason::SourceFailed)?;
    if array.len() != 2 {
        return Err(StopReason::SourceFailed);
    }
    let encoded = array[0].as_str().ok_or(StopReason::SourceFailed)?;
    let encoding = array[1].as_str().ok_or(StopReason::SourceFailed)?;
    if encoding != "base64" {
        return Err(StopReason::SourceFailed);
    }
    decode_base64(encoded).map_err(|_| StopReason::SourceFailed)
}

struct DecodedResponse {
    context_slot: Option<Slot>,
    accounts: Vec<ChainAccount>,
}

fn decode_account_object(
    account: &Value,
    address: AccountId,
    slot: Option<Slot>,
) -> Result<ChainAccount, StopReason> {
    let object = account.as_object().ok_or(StopReason::SourceFailed)?;
    let owner = object
        .get("owner")
        .and_then(Value::as_str)
        .ok_or(StopReason::SourceFailed)?;
    let owner = parse_address(owner)?;
    let data = object
        .get("data")
        .map(decode_data_field)
        .transpose()?
        .ok_or(StopReason::SourceFailed)?;
    Ok(ChainAccount {
        address,
        owner,
        data,
        slot,
    })
}

fn decode_program_accounts(result: &Value) -> Result<DecodedResponse, StopReason> {
    let (entries, context_slot) = if let Some(entries) = result.as_array() {
        (entries, None)
    } else if let Some(object) = result.as_object() {
        let context_slot = extract_context_slot(result)?;
        let entries = object
            .get("value")
            .and_then(Value::as_array)
            .ok_or(StopReason::SourceFailed)?;
        (entries, context_slot)
    } else {
        return Err(StopReason::SourceFailed);
    };
    let mut accounts = Vec::with_capacity(entries.len());
    for entry in entries {
        let object = entry.as_object().ok_or(StopReason::SourceFailed)?;
        let pubkey = object
            .get("pubkey")
            .and_then(Value::as_str)
            .ok_or(StopReason::SourceFailed)?;
        let address = parse_address(pubkey)?;
        let account = object.get("account").ok_or(StopReason::SourceFailed)?;
        accounts.push(decode_account_object(account, address, context_slot)?);
    }
    Ok(DecodedResponse {
        context_slot,
        accounts,
    })
}

fn decode_account_info(
    result: &Value,
    requested_address: &AccountId,
) -> Result<DecodedResponse, StopReason> {
    if result.is_null() {
        return Ok(DecodedResponse {
            context_slot: None,
            accounts: Vec::new(),
        });
    }
    let object = result.as_object().ok_or(StopReason::SourceFailed)?;
    let has_context = object.contains_key("context");
    let has_value = object.contains_key("value");
    let (context_slot, value) = if has_context {
        let context_slot = extract_context_slot(result)?;
        let value = object.get("value").ok_or(StopReason::SourceFailed)?;
        (context_slot, value)
    } else if has_value {
        (None, object.get("value").ok_or(StopReason::SourceFailed)?)
    } else if object.contains_key("data") || object.contains_key("owner") {
        (None, result)
    } else {
        return Err(StopReason::SourceFailed);
    };
    if value.is_null() {
        return Ok(DecodedResponse {
            context_slot,
            accounts: Vec::new(),
        });
    }
    let account = decode_account_object(value, requested_address.clone(), context_slot)?;
    Ok(DecodedResponse {
        context_slot,
        accounts: vec![account],
    })
}

fn decode_response(
    query: &RpcQuery,
    parsed: &ParsedResponse,
) -> Result<DecodedResponse, StopReason> {
    match query {
        RpcQuery::ProgramAccounts { .. } => decode_program_accounts(&parsed.result),
        RpcQuery::AccountInfo { address } => decode_account_info(&parsed.result, address),
    }
}

fn cursor_is_duplicate(requested: Option<&str>, next: Option<&str>) -> bool {
    match next {
        None => false,
        Some("") => true,
        Some(next) => match requested {
            Some(requested) => requested == next,
            None => false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DataSlice;

    const PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
    const ACCOUNT_A: &str = "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT";
    const ACCOUNT_B: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
    const MAINNET_URL: &str = "https://api.mainnet-beta.solana.com";

    fn request(query: RpcQuery) -> RpcCallRequest {
        RpcCallRequest {
            url: MAINNET_URL.to_string(),
            query,
        }
    }

    fn program_query(cursor: Option<&str>) -> RpcQuery {
        RpcQuery::ProgramAccounts {
            program_id: AccountId::new(PROGRAM_ID),
            filters: vec![AccountFilter {
                offset: 64,
                value: vec![1, 2, 3],
            }],
            data_slice: Some(DataSlice {
                offset: 8,
                length: 32,
            }),
            cursor: cursor.map(str::to_string),
        }
    }

    #[test]
    fn base64_table_covers_valid_and_invalid_inputs() {
        let valid: &[(&str, &[u8])] = &[
            ("", b""),
            ("AQID", &[1, 2, 3]),
            ("AQ==", &[1]),
            ("AQI=", &[1, 2]),
            ("AQI", &[1, 2]),
            ("AQ", &[1]),
            ("Zm9vYmFy", b"foobar"),
            ("+/8=", &[251, 255]),
        ];
        for (encoded, expected) in valid {
            assert_eq!(
                decode_base64(encoded).as_deref(),
                Ok(*expected),
                "{encoded}"
            );
        }
        let invalid = [
            "A", "AQ=", "A===", "AAAA=", "AA=A", "====", "!!!!", "AQ=A", "AB==", "AAB=", "AQID\n",
            "AQID ", "AQ-_", "AQI==",
        ];
        for encoded in invalid {
            assert!(decode_base64(encoded).is_err(), "{encoded}");
        }
        for bytes in [
            Vec::new(),
            vec![0],
            vec![1, 2],
            vec![1, 2, 3],
            vec![0, 255, 128, 7, 9],
        ] {
            let encoded = encode_base64(&bytes);
            assert_eq!(decode_base64(&encoded), Ok(bytes));
        }
    }

    #[test]
    fn http_status_table_maps_every_class() {
        let cases: &[(u16, Option<StopReason>)] = &[
            (200, None),
            (201, None),
            (204, None),
            (299, None),
            (408, Some(StopReason::Timeout)),
            (504, Some(StopReason::Timeout)),
            (429, Some(StopReason::LimitReached)),
            (400, Some(StopReason::Rejected)),
            (401, Some(StopReason::Rejected)),
            (403, Some(StopReason::Rejected)),
            (404, Some(StopReason::Rejected)),
            (405, Some(StopReason::Rejected)),
            (413, Some(StopReason::Rejected)),
            (422, Some(StopReason::Rejected)),
            (499, Some(StopReason::Rejected)),
            (500, Some(StopReason::SourceFailed)),
            (502, Some(StopReason::SourceFailed)),
            (503, Some(StopReason::SourceFailed)),
            (505, Some(StopReason::SourceFailed)),
            (599, Some(StopReason::SourceFailed)),
            (300, Some(StopReason::SourceFailed)),
            (101, Some(StopReason::SourceFailed)),
        ];
        for (status, expected) in cases {
            assert_eq!(classify_http_status(*status), *expected, "status {status}");
        }
    }

    #[test]
    fn jsonrpc_error_table_maps_codes_and_messages() {
        let cases: &[(i64, &str, StopReason)] = &[
            (-32601, "Method not found", StopReason::Unsupported),
            (-32600, "Invalid Request", StopReason::Rejected),
            (-32602, "Invalid params", StopReason::Rejected),
            (-32603, "Internal error", StopReason::SourceFailed),
            (-32005, "Node is unhealthy", StopReason::LimitReached),
            (-32007, "Rate limit", StopReason::LimitReached),
            (-32000, "Server error", StopReason::SourceFailed),
            (-32001, "Node is behind", StopReason::SourceFailed),
            (-1, "Too many requests", StopReason::LimitReached),
            (-1, "rate limit exceeded", StopReason::LimitReached),
            (-1, "result truncated by provider", StopReason::LimitReached),
            (-1, "maximum results exceeded", StopReason::LimitReached),
            (
                -1,
                "pagination interrupted",
                StopReason::PaginationInterrupted,
            ),
            (-1, "request timed out", StopReason::Timeout),
            (-1, "timeout", StopReason::Timeout),
            (-1, "filter not supported", StopReason::Rejected),
            (-1, "unsupported filter", StopReason::Rejected),
            (-1, "invalid param: memcmp", StopReason::Rejected),
            (-1, "access forbidden", StopReason::Rejected),
            (-1, "method not found", StopReason::Unsupported),
            (-1, "unsupported method", StopReason::Unsupported),
            (-1, "something else", StopReason::SourceFailed),
        ];
        for (code, message, expected) in cases {
            assert_eq!(
                classify_jsonrpc_error(*code, message),
                *expected,
                "code {code} message {message}"
            );
        }
    }

    #[test]
    fn cursor_table_classifies_continue_and_duplicate() {
        let cases: &[(Option<&str>, Option<&str>, bool)] = &[
            (None, None, false),
            (None, Some("page-2"), false),
            (None, Some(""), true),
            (Some("page-1"), None, false),
            (Some("page-1"), Some("page-2"), false),
            (Some("page-1"), Some("page-1"), true),
            (Some("page-1"), Some(""), true),
            (Some(""), Some(""), true),
        ];
        for (requested, next, expected) in cases {
            assert_eq!(
                cursor_is_duplicate(*requested, *next),
                *expected,
                "{requested:?} {next:?}"
            );
        }
    }

    #[test]
    fn request_encoding_includes_jsonrpc_fields_filters_slice_and_cursor() {
        let body = encode_request(&request(program_query(None))).unwrap();
        let value: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["jsonrpc"], "2.0");
        assert_eq!(value["id"], 1);
        assert_eq!(value["method"], "getProgramAccounts");
        assert_eq!(value["params"][0], PROGRAM_ID);
        let config = &value["params"][1];
        assert_eq!(config["encoding"], "base64");
        assert_eq!(config["withContext"], true);
        assert_eq!(config["filters"][0]["memcmp"]["offset"], 64);
        assert_eq!(config["filters"][0]["memcmp"]["bytes"], "AQID");
        assert_eq!(config["filters"][0]["memcmp"]["encoding"], "base64");
        assert_eq!(config["dataSlice"]["offset"], 8);
        assert_eq!(config["dataSlice"]["length"], 32);
        assert!(config.get("cursor").is_none());

        let body = encode_request(&request(program_query(Some("page-2")))).unwrap();
        let value: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["params"][1]["cursor"], "page-2");

        let body = encode_request(&request(RpcQuery::ProgramAccounts {
            program_id: AccountId::new(PROGRAM_ID),
            filters: Vec::new(),
            data_slice: None,
            cursor: None,
        }))
        .unwrap();
        let value: Value = serde_json::from_str(&body).unwrap();
        assert!(value["params"][1].get("dataSlice").is_none());
        assert_eq!(value["params"][1]["filters"], json!([]));
    }

    #[test]
    fn request_encoding_uses_account_info_with_base64() {
        let body = encode_request(&request(RpcQuery::AccountInfo {
            address: AccountId::new(ACCOUNT_A),
        }))
        .unwrap();
        let value: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["jsonrpc"], "2.0");
        assert_eq!(value["id"], 1);
        assert_eq!(value["method"], "getAccountInfo");
        assert_eq!(value["params"][0], ACCOUNT_A);
        assert_eq!(value["params"][1]["encoding"], "base64");
        assert_eq!(value["params"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn request_validation_rejects_bad_urls_networks_and_addresses() {
        let mut bad_url = request(program_query(None));
        bad_url.url = "   ".to_string();
        assert_eq!(encode_request(&bad_url), Err(StopReason::Rejected));

        for url in [
            "https://api.devnet.solana.com",
            "https://api.testnet.solana.com",
            "https://rpc.example.invalid/?cluster=devnet",
            "ftp://api.mainnet-beta.solana.com",
        ] {
            let mut request = request(program_query(None));
            request.url = url.to_string();
            assert_eq!(
                encode_request(&request),
                Err(StopReason::Unsupported),
                "{url}"
            );
        }

        let bad_program = request(RpcQuery::ProgramAccounts {
            program_id: AccountId::new("not-base58-0OIl"),
            filters: Vec::new(),
            data_slice: None,
            cursor: None,
        });
        assert_eq!(encode_request(&bad_program), Err(StopReason::Rejected));

        let bad_address = request(RpcQuery::AccountInfo {
            address: AccountId::new("0OIl"),
        });
        assert_eq!(encode_request(&bad_address), Err(StopReason::Rejected));
    }

    #[test]
    fn response_parsing_classifies_envelope_faults() {
        let bad_bodies = [
            "not json",
            "[]",
            "{}",
            r#"{"jsonrpc":"1.0","id":1,"result":null}"#,
            r#"{"jsonrpc":"2.0","id":2,"result":null}"#,
            r#"{"jsonrpc":"2.0","id":"1","result":null}"#,
            r#"{"jsonrpc":"2.0","id":1}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":[],"error":{"code":-32602,"message":"Invalid params"}}"#,
            r#"{"jsonrpc":"2.0","id":1,"error":{"message":"Invalid params"}}"#,
            r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602}}"#,
        ];
        for body in bad_bodies {
            assert_eq!(
                parse_rpc_response(body, 1).err(),
                Some(StopReason::SourceFailed),
                "{body}"
            );
        }
        assert_eq!(
            parse_rpc_response(
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32602,"message":"Invalid params"}}"#,
                1
            )
            .err(),
            Some(StopReason::Rejected)
        );
        assert_eq!(
            parse_rpc_response(
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32005,"message":"limit"}}"#,
                1
            )
            .err(),
            Some(StopReason::LimitReached)
        );
        assert_eq!(
            parse_rpc_response(
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-1,"message":"bad","data":{"truncated":true}}}"#,
                1
            )
            .err(),
            Some(StopReason::LimitReached)
        );
        assert_eq!(
            parse_rpc_response(
                r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"Method not found"}}"#,
                1
            )
            .err(),
            Some(StopReason::Unsupported)
        );
    }

    #[test]
    fn program_accounts_decode_handles_wrapper_context_data_and_slot() {
        let body = r#"{
          "jsonrpc": "2.0",
          "id": 1,
          "result": {
            "context": {"slot": 4242},
            "value": [
              {
                "pubkey": "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
                "account": {
                  "data": ["AQID", "base64"],
                  "owner": "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD",
                  "lamports": 1,
                  "executable": false
                }
              }
            ],
            "nextCursor": "page-2"
          }
        }"#;
        let parsed = parse_rpc_response(body, 1).unwrap();
        assert_eq!(parsed.next_cursor.as_deref(), Some("page-2"));
        assert!(!parsed.truncated);
        assert!(!parsed.interrupted);
        let decoded = decode_program_accounts(&parsed.result).unwrap();
        assert_eq!(decoded.context_slot, Some(Slot(4242)));
        assert_eq!(
            decoded.accounts,
            vec![ChainAccount {
                address: AccountId::new(ACCOUNT_A),
                owner: AccountId::new(PROGRAM_ID),
                data: vec![1, 2, 3],
                slot: Some(Slot(4242)),
            }]
        );
    }

    #[test]
    fn account_info_decode_handles_found_missing_and_direct_objects() {
        let found = parse_rpc_response(
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":9},"value":{"owner":"KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD","data":["AQI=","base64"]}}}"#,
            1,
        )
        .unwrap();
        let decoded = decode_account_info(&found.result, &AccountId::new(ACCOUNT_A)).unwrap();
        assert_eq!(decoded.context_slot, Some(Slot(9)));
        assert_eq!(decoded.accounts.len(), 1);
        assert_eq!(decoded.accounts[0].address, AccountId::new(ACCOUNT_A));
        assert_eq!(decoded.accounts[0].data, vec![1, 2]);

        let missing = parse_rpc_response(
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":9},"value":null}}"#,
            1,
        )
        .unwrap();
        let decoded = decode_account_info(&missing.result, &AccountId::new(ACCOUNT_A)).unwrap();
        assert_eq!(decoded.context_slot, Some(Slot(9)));
        assert!(decoded.accounts.is_empty());

        let no_context = parse_rpc_response(
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{},"value":{"owner":"KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD","data":["","base64"]}}}"#,
            1,
        )
        .unwrap();
        let decoded = decode_account_info(&no_context.result, &AccountId::new(ACCOUNT_A)).unwrap();
        assert_eq!(decoded.context_slot, None);
        assert_eq!(decoded.accounts[0].slot, None);
    }

    #[test]
    fn response_flags_and_cursor_fields_are_extracted_from_both_scopes() {
        for body in [
            r#"{"jsonrpc":"2.0","id":1,"truncated":true,"result":{"context":{"slot":1},"value":[]}}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[],"truncated":true}}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[],"status":"truncated"}}"#,
        ] {
            let parsed = parse_rpc_response(body, 1).unwrap();
            assert!(parsed.truncated, "{body}");
        }
        for body in [
            r#"{"jsonrpc":"2.0","id":1,"interrupted":true,"result":{"context":{"slot":1},"value":[]}}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[],"pagination_interrupted":true}}"#,
        ] {
            let parsed = parse_rpc_response(body, 1).unwrap();
            assert!(parsed.interrupted, "{body}");
        }
        for body in [
            r#"{"jsonrpc":"2.0","id":1,"next_cursor":"a","result":{"context":{"slot":1},"value":[]}}"#,
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[],"nextCursor":"a"}}"#,
        ] {
            let parsed = parse_rpc_response(body, 1).unwrap();
            assert_eq!(parsed.next_cursor.as_deref(), Some("a"), "{body}");
        }
        let conflicting = r#"{"jsonrpc":"2.0","id":1,"nextCursor":"a","result":{"context":{"slot":1},"value":[],"nextCursor":"b"}}"#;
        assert_eq!(
            parse_rpc_response(conflicting, 1).err(),
            Some(StopReason::SourceFailed)
        );
    }

    #[test]
    fn decode_rejects_bad_base64_wrong_owner_and_malformed_accounts() {
        let bad_base64 = parse_rpc_response(
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[{"pubkey":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","account":{"owner":"KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD","data":["!!!!","base64"]}}]}}"#,
            1,
        )
        .unwrap();
        assert_eq!(
            decode_program_accounts(&bad_base64.result).err(),
            Some(StopReason::SourceFailed)
        );

        let bad_owner = parse_rpc_response(
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[{"pubkey":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","account":{"owner":"0OIl","data":["","base64"]}}]}}"#,
            1,
        )
        .unwrap();
        assert_eq!(
            decode_program_accounts(&bad_owner.result).err(),
            Some(StopReason::SourceFailed)
        );

        let bad_pubkey = parse_rpc_response(
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[{"pubkey":"0OIl","account":{"owner":"KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD","data":["","base64"]}}]}}"#,
            1,
        )
        .unwrap();
        assert_eq!(
            decode_program_accounts(&bad_pubkey.result).err(),
            Some(StopReason::SourceFailed)
        );

        let wrong_encoding = parse_rpc_response(
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1},"value":[{"pubkey":"g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT","account":{"owner":"KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD","data":["AQID","base58"]}}]}}"#,
            1,
        )
        .unwrap();
        assert_eq!(
            decode_program_accounts(&wrong_encoding.result).err(),
            Some(StopReason::SourceFailed)
        );

        let bad_slot = parse_rpc_response(
            r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":-1},"value":[]}}"#,
            1,
        )
        .unwrap();
        assert_eq!(
            decode_program_accounts(&bad_slot.result).err(),
            Some(StopReason::SourceFailed)
        );
    }

    #[test]
    fn stop_reason_table_maps_every_class() {
        let cases: &[(StopReason, RpcResultClass)] = &[
            (StopReason::LimitReached, RpcResultClass::StoppedByBudget),
            (
                StopReason::DuplicateCursor,
                RpcResultClass::StoppedDuplicateCursor,
            ),
            (StopReason::Timeout, RpcResultClass::UnavailableTimeout),
            (StopReason::Rejected, RpcResultClass::Refused),
            (StopReason::Unsupported, RpcResultClass::Unsupported),
            (StopReason::SourceFailed, RpcResultClass::Failed),
            (StopReason::PaginationInterrupted, RpcResultClass::Failed),
        ];
        for (stop, class) in cases {
            assert_eq!(class_for_stop(*stop), *class);
            let outcome = failure_outcome(*class, *stop);
            assert_eq!(outcome.result_class, *class);
            assert_eq!(outcome.stop_reason, Some(*stop));
            assert!(outcome.accounts.is_empty());
            assert_eq!(outcome.context_slot, None);
        }
        let _ = ACCOUNT_B;
    }
}
