//! Complete v2 KLend position read task over one immutable RPC endpoint.
//!
//! One task run verifies the endpoint/network, performs the full paginated
//! `getProgramAccounts` obligation scan with the fixed KLend program,
//! obligation discriminator, market and owner filters, then reads the K
//! account requirement set with one `getMultipleAccounts` batch pinned to the
//! scan slot. Every request in the run uses the same selected endpoint. The
//! module never waits, sleeps, retries or switches endpoints; bounded retry
//! scheduling belongs to the Host outside this task.

use std::collections::BTreeSet;
use std::fmt;

use kamino_agent_data::contracts::StopReason;
use kamino_agent_data::position::{
    AccountDemand, MAX_ACCOUNT_DATA_BYTES, ObservedAccount, ObservedAccountEntry, ObservedBatch,
    PositionAccountSnapshot, PositionBatchInput, PositionError, PositionFailure, PositionStage,
    PositionTaskResult, ScanEvidence,
};
use kamino_agent_data::shapes::{AccountId, Network, Slot, WalletAddress};
use serde_json::{Map, Value, json};

use crate::task::{PositionReadResultClass, position_batch_flow, position_read_flow};
use crate::{RpcHttpRequest, RpcHttpResponse, RpcTransport, RpcTransportError};

const KLEND_PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const OBLIGATION_DISCRIMINATOR: [u8; 8] = [168, 206, 141, 106, 88, 76, 172, 167];
const MARKET_OFFSET: u64 = 32;
const OWNER_OFFSET: u64 = 64;
const MAINNET_GENESIS_HASH: &str = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";
const RPC_ID: u64 = 1;
const MAX_SCAN_PAGES: u32 = 256;
const MAX_BATCH_ACCOUNTS: usize = 100;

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

/// Fixed rejection classes for the position read task. None carries raw RPC
/// bodies, URLs or provider messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PositionReadError {
    InvalidRpcUrl,
    InvalidRequest,
    UnsupportedNetwork,
    NetworkMismatch,
    Redirected,
    TransportTimeout,
    TransportFailed,
    HttpRejected,
    JsonRpcRejected,
    UnsupportedMethod,
    RateLimited,
    ServerFailed,
    PaginationInterrupted,
    PageLimitReached,
    DuplicateCursor,
    DuplicateAccount,
    AccountMismatch,
    SlotMissing,
    SlotMismatch,
    SlotBelowFloor,
    GenesisHashInvalid,
    MalformedResponse,
    BatchLimitExceeded,
    DataLimitExceeded,
}

/// A validated, immutable mainnet RPC endpoint. `Debug` never prints it
/// because provider URLs may contain credentials in their path or query.
#[derive(Clone, PartialEq, Eq)]
pub struct PositionReadEndpoint {
    url: String,
}

impl PositionReadEndpoint {
    /// Parse one candidate RPC URL. Leading/trailing whitespace is trimmed;
    /// inner whitespace/control characters, non-http(s) schemes, fragments,
    /// embedded credentials, invalid hosts/ports and devnet/testnet names are
    /// refused without echoing the raw input.
    pub fn parse(raw: &str) -> Result<Self, PositionReadError> {
        let trimmed = raw.trim();
        if !valid_rpc_url(trimmed) {
            return Err(PositionReadError::InvalidRpcUrl);
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.contains("devnet") || lower.contains("testnet") {
            return Err(PositionReadError::InvalidRpcUrl);
        }
        Ok(Self {
            url: trimmed.to_string(),
        })
    }

    /// The exact selected endpoint string used for every request.
    pub fn as_str(&self) -> &str {
        &self.url
    }
}

impl fmt::Debug for PositionReadEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("PositionReadEndpoint")
            .field(&"<redacted>")
            .finish()
    }
}

fn valid_port(port: &str) -> bool {
    !port.is_empty()
        && port.bytes().all(|byte| byte.is_ascii_digit())
        && port.parse::<u16>().map(|value| value > 0).unwrap_or(false)
}

fn valid_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    if host
        .bytes()
        .any(|byte| !(byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'.'))
    {
        return false;
    }
    if host.bytes().all(|byte| byte == b'.' || byte == b'-') {
        return false;
    }
    true
}

fn valid_rpc_url(raw: &str) -> bool {
    if raw.is_empty()
        || raw.chars().any(|ch| ch.is_whitespace() || ch.is_control())
        || raw.contains('#')
        || raw.contains('\\')
    {
        return false;
    }
    let Some((scheme, rest)) = raw.split_once("://") else {
        return false;
    };
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) {
        return false;
    }
    if rest.is_empty() || rest.contains("://") {
        return false;
    }
    let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    if let Some(bracketed) = authority.strip_prefix('[') {
        let Some((host, after)) = bracketed.split_once(']') else {
            return false;
        };
        if host.is_empty()
            || !host
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b':' || byte == b'.')
            || !host.bytes().any(|byte| byte.is_ascii_hexdigit())
        {
            return false;
        }
        if !after.is_empty() {
            let Some(port) = after.strip_prefix(':') else {
                return false;
            };
            if !valid_port(port) {
                return false;
            }
        }
    } else {
        let mut parts = authority.split(':');
        let host = parts.next().unwrap_or("");
        let port = parts.next();
        if parts.next().is_some() || !valid_host(host) {
            return false;
        }
        if let Some(port) = port
            && !valid_port(port)
        {
            return false;
        }
    }
    let tail = &rest[authority_end..];
    if tail.bytes().any(|byte| {
        byte < 0x21
            || byte > 0x7e
            || matches!(byte, b'<' | b'>' | b'"' | b'`' | b'{' | b'}' | b'|' | b'^')
    }) {
        return false;
    }
    true
}

/// Input to one complete position read: one selected endpoint, the chain
/// network, the wallet/market scan filters and the K account requirements.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionReadRequest {
    endpoint: PositionReadEndpoint,
    network: Network,
    owner: WalletAddress,
    market: AccountId,
    demand: AccountDemand,
}

impl PositionReadRequest {
    /// Build a structurally valid request. URL validation happens in the
    /// endpoint parser; the network label is checked before any I/O by the
    /// task, and the provider genesis hash is checked against mainnet-beta.
    pub fn new(
        endpoint: PositionReadEndpoint,
        network: Network,
        owner: WalletAddress,
        market: AccountId,
        batch_addresses: Vec<AccountId>,
        min_context_slot: Option<Slot>,
    ) -> Result<Self, PositionReadError> {
        if WalletAddress::parse(market.as_str()).is_err() {
            return Err(PositionReadError::InvalidRequest);
        }
        let demand = AccountDemand::new(min_context_slot, batch_addresses)
            .map_err(|_| PositionReadError::InvalidRequest)?;
        Ok(Self {
            endpoint,
            network,
            owner,
            market,
            demand,
        })
    }

    pub fn endpoint(&self) -> &PositionReadEndpoint {
        &self.endpoint
    }

    pub fn network(&self) -> Network {
        self.network
    }

    pub fn owner(&self) -> &WalletAddress {
        &self.owner
    }

    pub fn market(&self) -> &AccountId {
        &self.market
    }

    pub fn batch_addresses(&self) -> &[AccountId] {
        self.demand.addresses()
    }

    pub fn min_context_slot(&self) -> Option<Slot> {
        self.demand.caller_floor()
    }
}

/// One decoded account with its lamports and observed context slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionReadAccount {
    pub address: AccountId,
    pub owner: AccountId,
    pub lamports: u64,
    pub executable: bool,
    pub data: Vec<u8>,
    pub slot: Option<Slot>,
}

/// One requested batch account in request order. `account` is `None` only when
/// the provider explicitly returned `null` for that address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionReadBatchEntry {
    pub address: AccountId,
    pub account: Option<PositionReadAccount>,
}

/// Complete or explicitly failed position read result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionReadOutcome {
    pub terminal: position_read_flow::State,
    pub result_class: PositionReadResultClass,
    pub context_slot: Option<Slot>,
    pub min_context_slot: Option<Slot>,
    pub genesis_hash: Option<AccountId>,
    pub scan_pages: u32,
    pub scanned_accounts: Vec<PositionReadAccount>,
    pub batch_accounts: Vec<PositionReadBatchEntry>,
    pub stop_reason: Option<StopReason>,
    pub error: Option<PositionReadError>,
}

/// Position read task wrapper over an injected transport.
pub struct PositionReadTask<'a> {
    transport: &'a dyn RpcTransport,
}

impl<'a> PositionReadTask<'a> {
    pub fn new(transport: &'a dyn RpcTransport) -> Self {
        Self { transport }
    }

    /// Run one complete read: endpoint/network check, full scan and one
    /// consistent batch. A failure never reports a partial complete result.
    pub fn run(&self, request: &PositionReadRequest) -> PositionReadOutcome {
        let mut state = step(
            position_read_flow::State::Accepted,
            position_read_flow::Event::Accept,
        );
        if validate_endpoint(request.endpoint().as_str()).is_err() {
            state = step(state, position_read_flow::Event::EndpointRejected);
            return finish(
                state,
                failure_outcome(
                    PositionReadResultClass::Refused,
                    PositionReadError::InvalidRpcUrl,
                    None,
                    None,
                ),
            );
        }
        state = step(state, position_read_flow::Event::EndpointAccepted);
        if request.network() != Network::MainnetBeta {
            state = step(state, position_read_flow::Event::NetworkRejected);
            return finish(
                state,
                failure_outcome(
                    PositionReadResultClass::Unsupported,
                    PositionReadError::UnsupportedNetwork,
                    None,
                    None,
                ),
            );
        }

        let genesis = match self.read_genesis_hash(request.endpoint().as_str()) {
            Ok(genesis) => genesis,
            Err(failure) => {
                state = step(state, position_read_flow::Event::NetworkStopped);
                return finish(state, failure_outcome_from(failure, None));
            }
        };
        if genesis.as_str() != MAINNET_GENESIS_HASH {
            state = step(state, position_read_flow::Event::NetworkRejected);
            return finish(
                state,
                failure_outcome(
                    PositionReadResultClass::Unsupported,
                    PositionReadError::NetworkMismatch,
                    None,
                    Some(genesis),
                ),
            );
        }
        state = step(state, position_read_flow::Event::NetworkVerified);

        let scan = match self.scan(request) {
            Ok(scan) => {
                state = step(state, position_read_flow::Event::ScanComplete);
                scan
            }
            Err(failure) => {
                state = step(state, position_read_flow::Event::ScanStopped);
                return finish(state, failure_outcome_from(failure, Some(genesis)));
            }
        };
        let scan_slot = scan.evidence.scan_slot();
        let batch = match self.batch(request, &scan) {
            Ok(batch) => {
                state = step(state, position_read_flow::Event::BatchComplete);
                batch
            }
            Err(failure) => {
                state = step(state, position_read_flow::Event::BatchStopped);
                let mut failure = failure;
                if failure.context_slot.is_none() {
                    failure.context_slot = Some(scan_slot);
                }
                return finish(state, failure_outcome_from(failure, Some(genesis)));
            }
        };

        let outcome = PositionReadOutcome {
            terminal: position_read_flow::State::Finalizing,
            result_class: PositionReadResultClass::Complete,
            context_slot: Some(batch.1.slot()),
            min_context_slot: Some(batch.1.min_context_slot()),
            genesis_hash: Some(genesis),
            scan_pages: scan.evidence.scan_pages(),
            scanned_accounts: scan.accounts,
            batch_accounts: batch.0,
            stop_reason: None,
            error: None,
        };
        finish(state, outcome)
    }

    fn read_genesis_hash(&self, endpoint: &str) -> Result<AccountId, CallFailure> {
        let reply = self.call(endpoint, "getGenesisHash", json!([]))?;
        let raw = reply.result.as_str().ok_or_else(|| {
            CallFailure::new(
                PositionReadResultClass::Failed,
                PositionReadError::GenesisHashInvalid,
            )
        })?;
        let wallet = WalletAddress::parse(raw).map_err(|_| {
            CallFailure::new(
                PositionReadResultClass::Failed,
                PositionReadError::GenesisHashInvalid,
            )
        })?;
        Ok(AccountId::new(wallet.as_str()))
    }

    fn scan(&self, request: &PositionReadRequest) -> Result<ScanResult, CallFailure> {
        let owner_bytes = WalletAddress::parse(request.owner().as_str())
            .map(|wallet| wallet.bytes())
            .map_err(|_| {
                CallFailure::new(
                    PositionReadResultClass::Refused,
                    PositionReadError::InvalidRequest,
                )
            })?;
        let market_bytes = WalletAddress::parse(request.market().as_str())
            .map(|wallet| wallet.bytes())
            .map_err(|_| {
                CallFailure::new(
                    PositionReadResultClass::Refused,
                    PositionReadError::InvalidRequest,
                )
            })?;
        let filters = vec![
            json!({
                "memcmp": {
                    "offset": 0,
                    "bytes": encode_base64(&OBLIGATION_DISCRIMINATOR),
                    "encoding": "base64",
                }
            }),
            json!({
                "memcmp": {
                    "offset": MARKET_OFFSET,
                    "bytes": encode_base64(&market_bytes),
                    "encoding": "base64",
                }
            }),
            json!({
                "memcmp": {
                    "offset": OWNER_OFFSET,
                    "bytes": encode_base64(&owner_bytes),
                    "encoding": "base64",
                }
            }),
        ];

        let mut accounts = Vec::new();
        let mut seen_addresses = BTreeSet::new();
        let mut seen_cursors = BTreeSet::new();
        let mut cursor: Option<String> = None;
        let mut scan_slot: Option<Slot> = None;
        let mut page_slots = Vec::new();
        let mut pages = 0u32;

        loop {
            pages += 1;
            if pages > MAX_SCAN_PAGES {
                return Err(CallFailure::new_with_slot(
                    PositionReadResultClass::StoppedByBudget,
                    PositionReadError::PageLimitReached,
                    scan_slot,
                ));
            }
            let mut config = Map::new();
            config.insert("encoding".to_string(), json!("base64"));
            config.insert("withContext".to_string(), json!(true));
            config.insert("commitment".to_string(), json!("confirmed"));
            config.insert("filters".to_string(), Value::Array(filters.clone()));
            if let Some(current) = &cursor {
                config.insert("cursor".to_string(), json!(current));
            }
            if let Some(floor) = request.min_context_slot() {
                config.insert("minContextSlot".to_string(), json!(floor.get()));
            }
            let reply = self.call(
                request.endpoint().as_str(),
                "getProgramAccounts",
                json!([KLEND_PROGRAM_ID, Value::Object(config)]),
            )?;
            let result_object = reply.result.as_object().ok_or_else(malformed)?;
            let root_object = reply.root.as_object().ok_or_else(malformed)?;
            let maps = [root_object, result_object];
            if read_flag(&maps, INTERRUPTED_KEYS)? {
                return Err(CallFailure::new_with_slot(
                    PositionReadResultClass::Failed,
                    PositionReadError::PaginationInterrupted,
                    scan_slot,
                ));
            }
            if read_flag(&maps, TRUNCATED_KEYS)? {
                return Err(CallFailure::new_with_slot(
                    PositionReadResultClass::StoppedByBudget,
                    PositionReadError::PageLimitReached,
                    scan_slot,
                ));
            }
            let next_cursor = read_cursor(&maps)?;
            let slot = extract_context_slot(&reply.result)?.ok_or_else(|| {
                CallFailure::new_with_slot(
                    PositionReadResultClass::Failed,
                    PositionReadError::SlotMissing,
                    scan_slot,
                )
            })?;
            match scan_slot {
                None => {
                    if let Some(floor) = request.min_context_slot()
                        && slot < floor
                    {
                        return Err(CallFailure::new_with_slot(
                            PositionReadResultClass::Failed,
                            PositionReadError::SlotBelowFloor,
                            Some(slot),
                        ));
                    }
                    scan_slot = Some(slot);
                }
                Some(existing) if existing != slot => {
                    return Err(CallFailure::new_with_slot(
                        PositionReadResultClass::Failed,
                        PositionReadError::SlotMismatch,
                        Some(existing),
                    ));
                }
                Some(_) => {}
            }
            page_slots.push(slot);
            let entries = result_object
                .get("value")
                .and_then(Value::as_array)
                .ok_or_else(malformed)?;
            for entry in entries {
                let object = entry.as_object().ok_or_else(malformed)?;
                let pubkey = object
                    .get("pubkey")
                    .and_then(Value::as_str)
                    .ok_or_else(malformed)?;
                let address = parse_account_id(pubkey)?;
                if !seen_addresses.insert(address.clone()) {
                    return Err(CallFailure::new_with_slot(
                        PositionReadResultClass::Failed,
                        PositionReadError::DuplicateAccount,
                        scan_slot,
                    ));
                }
                let account_value = object.get("account").ok_or_else(malformed)?;
                let account = decode_account_object(account_value, address, Some(slot))?;
                if account.owner.as_str() != KLEND_PROGRAM_ID
                    || account.data.len() < 96
                    || account.data[..8] != OBLIGATION_DISCRIMINATOR
                    || account.data[32..64] != market_bytes
                    || account.data[64..96] != owner_bytes
                {
                    return Err(CallFailure::new_with_slot(
                        PositionReadResultClass::Failed,
                        PositionReadError::AccountMismatch,
                        scan_slot,
                    ));
                }
                accounts.push(account);
            }

            match next_cursor {
                None => break,
                Some(next) => {
                    if next.is_empty()
                        || cursor.as_deref() == Some(next.as_str())
                        || !seen_cursors.insert(next.clone())
                    {
                        return Err(CallFailure::new_with_slot(
                            PositionReadResultClass::StoppedDuplicateCursor,
                            PositionReadError::DuplicateCursor,
                            scan_slot,
                        ));
                    }
                    if pages >= MAX_SCAN_PAGES {
                        return Err(CallFailure::new_with_slot(
                            PositionReadResultClass::StoppedByBudget,
                            PositionReadError::PageLimitReached,
                            scan_slot,
                        ));
                    }
                    cursor = Some(next);
                }
            }
        }
        let slot = scan_slot.ok_or_else(|| {
            CallFailure::new(
                PositionReadResultClass::Failed,
                PositionReadError::SlotMissing,
            )
        })?;
        let members: Vec<AccountId> = accounts
            .iter()
            .map(|account| account.address.clone())
            .collect();
        let evidence = match PositionTaskResult::from_result(
            ScanEvidence::new(
                AccountId::new(KLEND_PROGRAM_ID),
                slot,
                page_slots,
                members,
                Vec::new(),
                true,
                true,
            )
            .map_err(|_| PositionError::SnapshotIncomplete),
        ) {
            PositionTaskResult::Completed(evidence) => evidence,
            PositionTaskResult::Failed(failure) => {
                return Err(CallFailure::from_position(
                    PositionReadResultClass::Failed,
                    PositionReadError::MalformedResponse,
                    failure,
                    Some(slot),
                ));
            }
        };
        Ok(ScanResult { accounts, evidence })
    }

    fn batch(
        &self,
        request: &PositionReadRequest,
        scan: &ScanResult,
    ) -> Result<(Vec<PositionReadBatchEntry>, ObservedBatch), CallFailure> {
        let scan_slot = scan.evidence.scan_slot();
        let caller_floor = request.demand.caller_floor().map_or(0, Slot::get);
        let floor = Slot(caller_floor.max(scan_slot.get()));
        let addresses: Vec<&str> = request
            .demand
            .addresses()
            .iter()
            .map(AccountId::as_str)
            .collect();
        let reply = self.call(
            request.endpoint().as_str(),
            "getMultipleAccounts",
            json!([
                addresses,
                {
                    "encoding": "base64",
                    "commitment": "confirmed",
                    "minContextSlot": floor.get(),
                }
            ]),
        )?;
        let result_object = reply.result.as_object().ok_or_else(malformed)?;
        let slot = extract_context_slot(&reply.result)?.ok_or_else(|| {
            CallFailure::new_with_slot(
                PositionReadResultClass::Failed,
                PositionReadError::SlotMissing,
                Some(scan_slot),
            )
        })?;
        if slot < floor {
            return Err(CallFailure::new_with_slot(
                PositionReadResultClass::Failed,
                PositionReadError::SlotBelowFloor,
                Some(slot),
            ));
        }
        let values = result_object
            .get("value")
            .and_then(Value::as_array)
            .ok_or_else(malformed)?;
        if values.len() != request.demand.addresses().len() {
            return Err(CallFailure::new_with_slot(
                PositionReadResultClass::Failed,
                PositionReadError::AccountMismatch,
                Some(slot),
            ));
        }
        let mut entries = Vec::with_capacity(values.len());
        let mut observed = Vec::with_capacity(values.len());
        for (address, value) in request.demand.addresses().iter().zip(values) {
            if value.is_null() {
                let observation = ObservedAccountEntry::absent(address.clone()).map_err(|_| {
                    CallFailure::new_with_slot(
                        PositionReadResultClass::Failed,
                        PositionReadError::MalformedResponse,
                        Some(slot),
                    )
                })?;
                observed.push(observation);
                entries.push(PositionReadBatchEntry {
                    address: address.clone(),
                    account: None,
                });
                continue;
            }
            let account = decode_account_object(value, address.clone(), Some(slot))?;
            let snapshot = PositionAccountSnapshot::with_executable(
                account.address.clone(),
                account.owner.clone(),
                account.lamports,
                account.executable,
                account.data.clone(),
            )
            .map_err(|_| {
                CallFailure::new_with_slot(
                    PositionReadResultClass::Failed,
                    PositionReadError::MalformedResponse,
                    Some(slot),
                )
            })?;
            let observation =
                ObservedAccountEntry::new(address.clone(), ObservedAccount::Present(snapshot))
                    .map_err(|_| {
                        CallFailure::new_with_slot(
                            PositionReadResultClass::Failed,
                            PositionReadError::MalformedResponse,
                            Some(slot),
                        )
                    })?;
            observed.push(observation);
            entries.push(PositionReadBatchEntry {
                address: address.clone(),
                account: Some(account),
            });
        }
        let draft = ObservedBatch::new(
            request.demand.clone(),
            scan_slot,
            None,
            slot,
            floor,
            observed,
        )
        .map_err(|_| PositionError::SnapshotIncomplete);
        let batch = match PositionTaskResult::from_result(draft) {
            PositionTaskResult::Completed(batch) => batch,
            PositionTaskResult::Failed(failure) => {
                return Err(CallFailure::from_position(
                    PositionReadResultClass::Failed,
                    PositionReadError::MalformedResponse,
                    failure,
                    Some(slot),
                ));
            }
        };
        Ok((entries, batch))
    }

    fn call(&self, endpoint: &str, method: &str, params: Value) -> Result<RpcReply, CallFailure> {
        call_rpc(self.transport, endpoint, method, params)
    }
}

fn call_rpc(
    transport: &dyn RpcTransport,
    endpoint: &str,
    method: &str,
    params: Value,
) -> Result<RpcReply, CallFailure> {
    let body = serde_json::to_string(&json!({
        "jsonrpc": "2.0",
        "id": RPC_ID,
        "method": method,
        "params": params,
    }))
    .map_err(|_| {
        CallFailure::new(
            PositionReadResultClass::Failed,
            PositionReadError::MalformedResponse,
        )
    })?;
    let response = match transport.post(&RpcHttpRequest {
        url: endpoint.to_string(),
        body,
    }) {
        Ok(response) => response,
        Err(RpcTransportError::Timeout) => {
            return Err(CallFailure::new(
                PositionReadResultClass::UnavailableTimeout,
                PositionReadError::TransportTimeout,
            ));
        }
        Err(RpcTransportError::ConnectionFailed) => {
            return Err(CallFailure::new(
                PositionReadResultClass::Failed,
                PositionReadError::TransportFailed,
            ));
        }
    };
    classify_response(&response)
}

/// Complete or explicitly failed single-final-batch result. It carries the
/// frozen T30 contract value on success and the same named Q error/result
/// class on failure without ever retrying, splitting or switching endpoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionBatchOutcome {
    pub terminal: position_batch_flow::State,
    pub result_class: PositionReadResultClass,
    pub context_slot: Option<Slot>,
    pub min_context_slot: Slot,
    pub batch: Option<ObservedBatch>,
    pub stop_reason: Option<StopReason>,
    pub error: Option<PositionReadError>,
}

impl PositionBatchOutcome {
    /// Typed T30 contract result for the final batch task. Failure detail is
    /// preserved on this outcome; this projection maps only the fixed class
    /// and named error into the shared typed failure.
    pub fn task_result(&self) -> PositionTaskResult<ObservedBatch> {
        match &self.batch {
            Some(batch) => PositionTaskResult::Completed(batch.clone()),
            None => {
                let class = self.result_class;
                let error = self.error.unwrap_or(PositionReadError::MalformedResponse);
                PositionTaskResult::Failed(PositionFailure::new(position_error_for(class, error)))
            }
        }
    }
}

/// Final batch task wrapper over one injected transport. It accepts the
/// retained scan evidence S, the exploration high slot, the caller floor and
/// the unique ordered demand, and makes exactly one confirmed
/// `getMultipleAccounts` request at minContextSlot=F=max(callerFloor,S,
/// explorationHighSlot). It never scans, calls getGenesisHash, retries, sleeps,
/// switches endpoints or uses an exploration cache.
pub struct PositionBatchTask<'a> {
    transport: &'a dyn RpcTransport,
}

impl<'a> PositionBatchTask<'a> {
    pub fn new(transport: &'a dyn RpcTransport) -> Self {
        Self { transport }
    }

    pub fn run(
        &self,
        endpoint: &PositionReadEndpoint,
        input: &PositionBatchInput,
    ) -> PositionBatchOutcome {
        let floor = input.min_context_slot();
        let mut state = batch_step(
            position_batch_flow::State::Accepted,
            position_batch_flow::Event::Accept,
        );
        if validate_endpoint(endpoint.as_str()).is_err() {
            state = batch_step(state, position_batch_flow::Event::RequestInvalid);
            return batch_finish(
                state,
                batch_failure_outcome(
                    PositionReadResultClass::Refused,
                    PositionReadError::InvalidRpcUrl,
                    None,
                    floor,
                ),
            );
        }
        if input.demand().addresses().len() > MAX_BATCH_ACCOUNTS {
            state = batch_step(state, position_batch_flow::Event::RequestInvalid);
            return batch_finish(
                state,
                batch_failure_outcome(
                    PositionReadResultClass::Unsupported,
                    PositionReadError::BatchLimitExceeded,
                    None,
                    floor,
                ),
            );
        }
        state = batch_step(state, position_batch_flow::Event::RequestValid);

        let addresses: Vec<&str> = input
            .demand()
            .addresses()
            .iter()
            .map(AccountId::as_str)
            .collect();
        let reply = match call_rpc(
            self.transport,
            endpoint.as_str(),
            "getMultipleAccounts",
            json!([
                addresses,
                {
                    "encoding": "base64",
                    "commitment": "confirmed",
                    "minContextSlot": floor.get(),
                }
            ]),
        ) {
            Ok(reply) => {
                state = batch_step(state, position_batch_flow::Event::Send);
                reply
            }
            Err(failure) => {
                let receiving_event = match (failure.class, failure.error) {
                    (
                        PositionReadResultClass::UnavailableTimeout,
                        PositionReadError::TransportTimeout,
                    ) => position_batch_flow::Event::TransportTimedOut,
                    (_, PositionReadError::TransportFailed) => {
                        position_batch_flow::Event::TransportFailed
                    }
                    _ => position_batch_flow::Event::Send,
                };
                state = batch_step(state, receiving_event);
                state = batch_step(state, batch_decoding_event(failure.class));
                state = batch_step(state, position_batch_flow::Event::DecodeFailed);
                return batch_finish(state, batch_failure_from(failure, floor));
            }
        };

        match decode_batch_reply(input, floor, &reply) {
            Ok((batch, slot)) => {
                state = batch_step(state, position_batch_flow::Event::Receive);
                state = batch_step(state, position_batch_flow::Event::Decode);
                let outcome = PositionBatchOutcome {
                    terminal: position_batch_flow::State::Finalizing,
                    result_class: PositionReadResultClass::Complete,
                    context_slot: Some(slot),
                    min_context_slot: floor,
                    batch: Some(batch),
                    stop_reason: None,
                    error: None,
                };
                batch_finish(state, outcome)
            }
            Err(failure) => {
                state = batch_step(state, batch_decoding_event(failure.class));
                state = batch_step(state, position_batch_flow::Event::DecodeFailed);
                batch_finish(state, batch_failure_from(failure, floor))
            }
        }
    }
}

fn batch_step(
    state: position_batch_flow::State,
    event: position_batch_flow::Event,
) -> position_batch_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "position_batch_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

fn batch_reach_event(class: PositionReadResultClass) -> position_batch_flow::Event {
    match class {
        PositionReadResultClass::Complete => position_batch_flow::Event::ReachComplete,
        PositionReadResultClass::Unsupported => position_batch_flow::Event::ReachUnsupported,
        PositionReadResultClass::Refused => position_batch_flow::Event::ReachRefused,
        PositionReadResultClass::StoppedByBudget => position_batch_flow::Event::ReachBudget,
        PositionReadResultClass::StoppedDuplicateCursor => {
            position_batch_flow::Event::ReachDuplicateCursor
        }
        PositionReadResultClass::UnavailableTimeout => position_batch_flow::Event::ReachUnavailable,
        PositionReadResultClass::Failed => position_batch_flow::Event::ReachFailed,
    }
}

fn batch_terminal_for(class: PositionReadResultClass) -> position_batch_flow::State {
    match class {
        PositionReadResultClass::Complete => position_batch_flow::State::Complete,
        PositionReadResultClass::Unsupported => position_batch_flow::State::Unsupported,
        PositionReadResultClass::Refused => position_batch_flow::State::Refused,
        PositionReadResultClass::StoppedByBudget => position_batch_flow::State::StoppedByBudget,
        PositionReadResultClass::StoppedDuplicateCursor => {
            position_batch_flow::State::StoppedDuplicateCursor
        }
        PositionReadResultClass::UnavailableTimeout => position_batch_flow::State::Unavailable,
        PositionReadResultClass::Failed => position_batch_flow::State::Failed,
    }
}

fn batch_decoding_event(class: PositionReadResultClass) -> position_batch_flow::Event {
    match class {
        PositionReadResultClass::Unsupported => position_batch_flow::Event::UnsupportedQuery,
        PositionReadResultClass::Refused | PositionReadResultClass::StoppedByBudget => {
            position_batch_flow::Event::HttpRefused
        }
        _ => position_batch_flow::Event::Receive,
    }
}

fn batch_failure_outcome(
    class: PositionReadResultClass,
    error: PositionReadError,
    context_slot: Option<Slot>,
    min_context_slot: Slot,
) -> PositionBatchOutcome {
    PositionBatchOutcome {
        terminal: position_batch_flow::State::Finalizing,
        result_class: class,
        context_slot,
        min_context_slot,
        batch: None,
        stop_reason: Some(stop_reason_for(class, error)),
        error: Some(error),
    }
}

fn batch_failure_from(failure: CallFailure, floor: Slot) -> PositionBatchOutcome {
    batch_failure_outcome(failure.class, failure.error, failure.context_slot, floor)
}

fn batch_finish(
    finalizing: position_batch_flow::State,
    mut outcome: PositionBatchOutcome,
) -> PositionBatchOutcome {
    let class = outcome.result_class;
    let terminal = batch_step(finalizing, batch_reach_event(class));
    debug_assert_eq!(terminal, batch_terminal_for(class));
    outcome.terminal = terminal;
    outcome
}

fn decode_batch_reply(
    input: &PositionBatchInput,
    floor: Slot,
    reply: &RpcReply,
) -> Result<(ObservedBatch, Slot), CallFailure> {
    let result_object = reply.result.as_object().ok_or_else(malformed)?;
    let slot = extract_context_slot(&reply.result)?.ok_or_else(|| {
        CallFailure::new_with_slot(
            PositionReadResultClass::Failed,
            PositionReadError::SlotMissing,
            None,
        )
    })?;
    if slot < floor {
        return Err(CallFailure::new_with_slot(
            PositionReadResultClass::Failed,
            PositionReadError::SlotBelowFloor,
            Some(slot),
        ));
    }
    let values = result_object
        .get("value")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            CallFailure::new_with_slot(
                PositionReadResultClass::Failed,
                PositionReadError::MalformedResponse,
                Some(slot),
            )
        })?;
    if values.len() != input.demand().addresses().len() {
        return Err(CallFailure::new_with_slot(
            PositionReadResultClass::Failed,
            PositionReadError::AccountMismatch,
            Some(slot),
        ));
    }
    let mut observed = Vec::with_capacity(values.len());
    for (address, value) in input.demand().addresses().iter().zip(values) {
        if value.is_null() {
            let observation = ObservedAccountEntry::absent(address.clone()).map_err(|_| {
                CallFailure::new_with_slot(
                    PositionReadResultClass::Failed,
                    PositionReadError::MalformedResponse,
                    Some(slot),
                )
            })?;
            observed.push(observation);
            continue;
        }
        let account =
            decode_account_object(value, address.clone(), Some(slot)).map_err(|mut failure| {
                if failure.context_slot.is_none() {
                    failure.context_slot = Some(slot);
                }
                failure
            })?;
        let snapshot = PositionAccountSnapshot::with_executable(
            account.address.clone(),
            account.owner.clone(),
            account.lamports,
            account.executable,
            account.data.clone(),
        )
        .map_err(|_| {
            CallFailure::new_with_slot(
                PositionReadResultClass::Failed,
                PositionReadError::MalformedResponse,
                Some(slot),
            )
        })?;
        let observation =
            ObservedAccountEntry::new(address.clone(), ObservedAccount::Present(snapshot))
                .map_err(|_| {
                    CallFailure::new_with_slot(
                        PositionReadResultClass::Failed,
                        PositionReadError::MalformedResponse,
                        Some(slot),
                    )
                })?;
        observed.push(observation);
    }
    let draft = ObservedBatch::new(
        input.demand().clone(),
        input.scan().scan_slot(),
        input.exploration_high_slot(),
        slot,
        floor,
        observed,
    )
    .map_err(|_| PositionError::SnapshotIncomplete);
    match PositionTaskResult::from_result(draft) {
        PositionTaskResult::Completed(batch) => Ok((batch, slot)),
        PositionTaskResult::Failed(failure) => Err(CallFailure::from_position(
            PositionReadResultClass::Failed,
            PositionReadError::MalformedResponse,
            failure,
            Some(slot),
        )),
    }
}

struct ScanResult {
    accounts: Vec<PositionReadAccount>,
    evidence: ScanEvidence,
}

struct RpcReply {
    root: Value,
    result: Value,
}

struct CallFailure {
    class: PositionReadResultClass,
    error: PositionReadError,
    context_slot: Option<Slot>,
    position: PositionFailure,
}

impl CallFailure {
    fn new(class: PositionReadResultClass, error: PositionReadError) -> Self {
        Self::new_with_slot(class, error, None)
    }

    fn new_with_slot(
        class: PositionReadResultClass,
        error: PositionReadError,
        context_slot: Option<Slot>,
    ) -> Self {
        Self::from_position(
            class,
            error,
            PositionFailure::new(position_error_for(class, error)),
            context_slot,
        )
    }

    fn from_position(
        class: PositionReadResultClass,
        error: PositionReadError,
        position: PositionFailure,
        context_slot: Option<Slot>,
    ) -> Self {
        Self {
            class,
            error,
            context_slot,
            position,
        }
    }
}

fn position_error_for(class: PositionReadResultClass, error: PositionReadError) -> PositionError {
    match error {
        PositionReadError::InvalidRpcUrl => PositionError::InvalidRpcUrl,
        PositionReadError::UnsupportedNetwork
        | PositionReadError::NetworkMismatch
        | PositionReadError::UnsupportedMethod => PositionError::UnsupportedConfiguration,
        _ => {
            if class == PositionReadResultClass::Unsupported {
                PositionError::UnsupportedConfiguration
            } else {
                PositionError::SnapshotIncomplete
            }
        }
    }
}

fn malformed() -> CallFailure {
    CallFailure::new(
        PositionReadResultClass::Failed,
        PositionReadError::MalformedResponse,
    )
}

fn classify_response(response: &RpcHttpResponse) -> Result<RpcReply, CallFailure> {
    let status = response.status;
    if !(200..300).contains(&status) {
        return Err(match status {
            300..=399 => CallFailure::new(
                PositionReadResultClass::Refused,
                PositionReadError::Redirected,
            ),
            429 => CallFailure::new(
                PositionReadResultClass::StoppedByBudget,
                PositionReadError::RateLimited,
            ),
            408 | 504 => CallFailure::new(
                PositionReadResultClass::UnavailableTimeout,
                PositionReadError::TransportTimeout,
            ),
            400..=499 => CallFailure::new(
                PositionReadResultClass::Refused,
                PositionReadError::HttpRejected,
            ),
            500..=599 => CallFailure::new(
                PositionReadResultClass::Failed,
                PositionReadError::ServerFailed,
            ),
            _ => CallFailure::new(
                PositionReadResultClass::Failed,
                PositionReadError::ServerFailed,
            ),
        });
    }
    let value: Value = serde_json::from_str(&response.body).map_err(|_| malformed())?;
    let object = value.as_object().ok_or_else(malformed)?;
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
        || object.get("id").and_then(Value::as_u64) != Some(RPC_ID)
    {
        return Err(malformed());
    }
    let error = object.get("error").filter(|value| !value.is_null());
    let result = object.get("result");
    if let Some(error) = error {
        if result.is_some_and(|result| !result.is_null()) {
            return Err(malformed());
        }
        let error_object = error.as_object().ok_or_else(malformed)?;
        let code = error_object
            .get("code")
            .and_then(Value::as_i64)
            .ok_or_else(malformed)?;
        let message = error_object
            .get("message")
            .and_then(Value::as_str)
            .ok_or_else(malformed)?;
        return Err(classify_rpc_error(code, message));
    }
    let result = result.cloned().ok_or_else(malformed)?;
    if result.is_null() {
        return Err(malformed());
    }
    Ok(RpcReply {
        root: value,
        result,
    })
}

fn classify_rpc_error(code: i64, message: &str) -> CallFailure {
    let lower = message.to_ascii_lowercase();
    if code == -32601 {
        return CallFailure::new(
            PositionReadResultClass::Unsupported,
            PositionReadError::UnsupportedMethod,
        );
    }
    if code == -32600 || code == -32602 {
        return CallFailure::new(
            PositionReadResultClass::Refused,
            PositionReadError::JsonRpcRejected,
        );
    }
    if code == -32005 || code == -32007 {
        return CallFailure::new(
            PositionReadResultClass::StoppedByBudget,
            PositionReadError::RateLimited,
        );
    }
    if lower.contains("pagination interrupted") || lower.contains("interrupted") {
        return CallFailure::new(
            PositionReadResultClass::Failed,
            PositionReadError::PaginationInterrupted,
        );
    }
    if lower.contains("timeout") || lower.contains("timed out") || lower.contains("time out") {
        return CallFailure::new(
            PositionReadResultClass::UnavailableTimeout,
            PositionReadError::TransportTimeout,
        );
    }
    if lower.contains("truncated")
        || lower.contains("max results")
        || lower.contains("maximum results")
        || lower.contains("result limit")
    {
        return CallFailure::new(
            PositionReadResultClass::StoppedByBudget,
            PositionReadError::PageLimitReached,
        );
    }
    if lower.contains("rate limit")
        || lower.contains("too many request")
        || lower.contains("limit exceeded")
        || lower.contains("request limit")
    {
        return CallFailure::new(
            PositionReadResultClass::StoppedByBudget,
            PositionReadError::RateLimited,
        );
    }
    if lower.contains("method not found")
        || lower.contains("unsupported method")
        || lower.contains("method is not supported")
        || lower.contains("unsupported")
    {
        return CallFailure::new(
            PositionReadResultClass::Unsupported,
            PositionReadError::UnsupportedMethod,
        );
    }
    if lower.contains("filter")
        && (lower.contains("not supported")
            || lower.contains("invalid")
            || lower.contains("rejected"))
    {
        return CallFailure::new(
            PositionReadResultClass::Refused,
            PositionReadError::JsonRpcRejected,
        );
    }
    if lower.contains("invalid param")
        || lower.contains("invalid request")
        || lower.contains("unsupported encoding")
        || lower.contains("rejected")
        || lower.contains("forbidden")
        || lower.contains("denied")
    {
        return CallFailure::new(
            PositionReadResultClass::Refused,
            PositionReadError::JsonRpcRejected,
        );
    }
    CallFailure::new(
        PositionReadResultClass::Failed,
        PositionReadError::ServerFailed,
    )
}

fn read_flag(maps: &[&Map<String, Value>], keys: &[&str]) -> Result<bool, CallFailure> {
    let mut flag = false;
    for map in maps {
        for key in keys {
            if let Some(value) = map.get(*key) {
                if value.is_null() {
                    continue;
                }
                let value = value.as_bool().ok_or_else(malformed)?;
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

fn read_cursor(maps: &[&Map<String, Value>]) -> Result<Option<String>, CallFailure> {
    let mut cursor: Option<String> = None;
    for map in maps {
        for key in CURSOR_KEYS {
            if let Some(value) = map.get(*key) {
                if value.is_null() {
                    continue;
                }
                let parsed = value.as_str().ok_or_else(malformed)?;
                if let Some(existing) = &cursor {
                    if existing != parsed {
                        return Err(malformed());
                    }
                } else {
                    cursor = Some(parsed.to_string());
                }
            }
        }
    }
    Ok(cursor)
}

fn extract_context_slot(result: &Value) -> Result<Option<Slot>, CallFailure> {
    let object = result.as_object().ok_or_else(malformed)?;
    let Some(context) = object.get("context") else {
        return Ok(None);
    };
    if context.is_null() {
        return Ok(None);
    }
    let context_object = context.as_object().ok_or_else(malformed)?;
    match context_object.get("slot") {
        None | Some(Value::Null) => Ok(None),
        Some(slot) => slot
            .as_u64()
            .map(|slot| Some(Slot(slot)))
            .ok_or_else(malformed),
    }
}

fn parse_account_id(raw: &str) -> Result<AccountId, CallFailure> {
    let wallet = WalletAddress::parse(raw).map_err(|_| malformed())?;
    Ok(AccountId::new(wallet.as_str()))
}

fn decode_account_object(
    value: &Value,
    address: AccountId,
    slot: Option<Slot>,
) -> Result<PositionReadAccount, CallFailure> {
    let object = value.as_object().ok_or_else(malformed)?;
    let owner_raw = object
        .get("owner")
        .and_then(Value::as_str)
        .ok_or_else(malformed)?;
    let owner = parse_account_id(owner_raw)?;
    let lamports = object
        .get("lamports")
        .and_then(Value::as_u64)
        .ok_or_else(malformed)?;
    let executable = object
        .get("executable")
        .and_then(Value::as_bool)
        .ok_or_else(malformed)?;
    let data = object
        .get("data")
        .map(decode_data_field)
        .transpose()?
        .ok_or_else(malformed)?;
    if data.len() > MAX_ACCOUNT_DATA_BYTES {
        return Err(CallFailure::new_with_slot(
            PositionReadResultClass::StoppedByBudget,
            PositionReadError::DataLimitExceeded,
            slot,
        ));
    }
    Ok(PositionReadAccount {
        address,
        owner,
        lamports,
        executable,
        data,
        slot,
    })
}

fn decode_data_field(value: &Value) -> Result<Vec<u8>, CallFailure> {
    let array = value.as_array().ok_or_else(malformed)?;
    if array.len() != 2 {
        return Err(malformed());
    }
    let encoded = array[0].as_str().ok_or_else(malformed)?;
    let encoding = array[1].as_str().ok_or_else(malformed)?;
    if encoding != "base64" {
        return Err(malformed());
    }
    decode_base64(encoded).map_err(|_| malformed())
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

fn validate_endpoint(url: &str) -> Result<(), PositionReadError> {
    let lower = url.to_ascii_lowercase();
    if !valid_rpc_url(url) || lower.contains("devnet") || lower.contains("testnet") {
        return Err(PositionReadError::InvalidRpcUrl);
    }
    Ok(())
}

fn step(
    state: position_read_flow::State,
    event: position_read_flow::Event,
) -> position_read_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "position_read_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

fn reach_event(class: PositionReadResultClass) -> position_read_flow::Event {
    match class {
        PositionReadResultClass::Complete => position_read_flow::Event::ReachComplete,
        PositionReadResultClass::Unsupported => position_read_flow::Event::ReachUnsupported,
        PositionReadResultClass::Refused => position_read_flow::Event::ReachRefused,
        PositionReadResultClass::StoppedByBudget => position_read_flow::Event::ReachBudget,
        PositionReadResultClass::StoppedDuplicateCursor => {
            position_read_flow::Event::ReachDuplicateCursor
        }
        PositionReadResultClass::UnavailableTimeout => position_read_flow::Event::ReachUnavailable,
        PositionReadResultClass::Failed => position_read_flow::Event::ReachFailed,
    }
}

fn stop_reason_for(class: PositionReadResultClass, error: PositionReadError) -> StopReason {
    match error {
        PositionReadError::TransportTimeout => StopReason::Timeout,
        PositionReadError::RateLimited
        | PositionReadError::PageLimitReached
        | PositionReadError::DataLimitExceeded => StopReason::LimitReached,
        PositionReadError::DuplicateCursor => StopReason::DuplicateCursor,
        PositionReadError::PaginationInterrupted => StopReason::PaginationInterrupted,
        PositionReadError::InvalidRpcUrl
        | PositionReadError::Redirected
        | PositionReadError::HttpRejected
        | PositionReadError::JsonRpcRejected => StopReason::Rejected,
        PositionReadError::UnsupportedNetwork
        | PositionReadError::NetworkMismatch
        | PositionReadError::UnsupportedMethod
        | PositionReadError::BatchLimitExceeded => StopReason::Unsupported,
        _ => match class {
            PositionReadResultClass::UnavailableTimeout => StopReason::Timeout,
            PositionReadResultClass::StoppedByBudget => StopReason::LimitReached,
            PositionReadResultClass::StoppedDuplicateCursor => StopReason::DuplicateCursor,
            PositionReadResultClass::Refused => StopReason::Rejected,
            PositionReadResultClass::Unsupported => StopReason::Unsupported,
            PositionReadResultClass::Complete | PositionReadResultClass::Failed => {
                StopReason::SourceFailed
            }
        },
    }
}

fn failure_outcome(
    class: PositionReadResultClass,
    error: PositionReadError,
    context_slot: Option<Slot>,
    genesis_hash: Option<AccountId>,
) -> PositionReadOutcome {
    PositionReadOutcome {
        terminal: position_read_flow::State::Finalizing,
        result_class: class,
        context_slot,
        min_context_slot: None,
        genesis_hash,
        scan_pages: 0,
        scanned_accounts: Vec::new(),
        batch_accounts: Vec::new(),
        stop_reason: Some(stop_reason_for(class, error)),
        error: Some(error),
    }
}

fn failure_outcome_from(
    failure: CallFailure,
    genesis_hash: Option<AccountId>,
) -> PositionReadOutcome {
    let task_result: PositionTaskResult<()> = PositionTaskResult::Failed(failure.position);
    let position = match task_result {
        PositionTaskResult::Failed(position) => position,
        PositionTaskResult::Completed(()) => unreachable!("failed read cannot complete"),
    };
    debug_assert_eq!(position.stage(), PositionStage::Read);
    failure_outcome(
        failure.class,
        failure.error,
        failure.context_slot,
        genesis_hash,
    )
}

fn finish(
    finalizing: position_read_flow::State,
    mut outcome: PositionReadOutcome,
) -> PositionReadOutcome {
    let class = outcome.result_class;
    let terminal = step(finalizing, reach_event(class));
    debug_assert_eq!(terminal, class.terminal_state());
    outcome.terminal = terminal;
    outcome
}
