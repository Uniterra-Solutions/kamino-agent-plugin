//! Complete v2 KLend position read task over one immutable RPC endpoint.
//!
//! The Host runtime selects and validates the single endpoint and hands the
//! checked `PositionReadEndpoint` to this plugin. One task run verifies the
//! network, performs the full paginated `getProgramAccounts` obligation scan
//! with the fixed KLend program, obligation discriminator, market and owner
//! filters, then reads the K account requirement set with one
//! `getMultipleAccounts` batch pinned to the scan slot. Every request in the
//! run uses the same selected endpoint. The module never waits, sleeps, retries
//! or switches endpoints; it returns typed result classes only and bounded
//! retry scheduling belongs to the Host retry table outside this task.

use std::collections::BTreeSet;
use std::fmt;

use uniclaviger_data::contracts::StopReason;
use uniclaviger_data::position::{
    AccountDemand, MAX_ACCOUNT_DATA_BYTES, ObservedBatch, PositionBatchInput, PositionError,
    PositionFailure, PositionStage, PositionTaskResult, ScanEvidence,
};
use uniclaviger_data::shapes::{AccountId, Network, Slot, WalletAddress};

use crate::task::{
    CheckNetworkResultClass, PositionReadResultClass, ScanAccountsResultClass, position_read_flow,
};
use crate::{
    CheckNetworkError, CheckNetworkRequest, CheckNetworkTask, ReadBatchError, ReadBatchRequest,
    ReadBatchResultClass, ReadBatchTask, RpcTransport, ScanAccount, ScanAccountsError,
    ScanAccountsRequest, ScanAccountsTask,
};

const KLEND_PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const OBLIGATION_DISCRIMINATOR: [u8; 8] = [168, 206, 141, 106, 88, 76, 172, 167];
const MARKET_OFFSET: u64 = 32;
const OWNER_OFFSET: u64 = 64;
const MAX_SCAN_PAGES: u32 = 256;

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

/// One requested batch account in request order. `account` is `None` only when
/// the provider explicitly returned `null` for that address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionReadBatchEntry {
    pub address: AccountId,
    pub account: Option<ScanAccount>,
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
    pub scanned_accounts: Vec<ScanAccount>,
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

    /// Run one complete read: network check, full scan and one consistent
    /// batch. The Host runtime owns endpoint selection and format validation;
    /// the checked `PositionReadEndpoint` already carries the validated URL.
    /// A failure never reports a partial complete result.
    pub fn run(&self, request: &PositionReadRequest) -> PositionReadOutcome {
        let mut state = step(
            position_read_flow::State::Accepted,
            position_read_flow::Event::Accept,
        );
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

        let network = CheckNetworkTask::new(self.transport).run(&CheckNetworkRequest {
            url: request.endpoint().as_str().to_string(),
        });
        if network.result_class != CheckNetworkResultClass::Complete {
            if network.error == Some(CheckNetworkError::NetworkMismatch) {
                state = step(state, position_read_flow::Event::NetworkRejected);
                return finish(
                    state,
                    failure_outcome(
                        PositionReadResultClass::Unsupported,
                        PositionReadError::NetworkMismatch,
                        None,
                        network.genesis_hash,
                    ),
                );
            }
            state = step(state, position_read_flow::Event::NetworkStopped);
            return finish(state, failure_outcome_from(network_failure(&network), None));
        }
        let genesis = network
            .genesis_hash
            .expect("complete CheckNetwork outcome carries a genesis hash");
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
            uniclaviger_data::shapes::AccountFilter {
                offset: 0,
                value: OBLIGATION_DISCRIMINATOR.to_vec(),
            },
            uniclaviger_data::shapes::AccountFilter {
                offset: MARKET_OFFSET,
                value: market_bytes.to_vec(),
            },
            uniclaviger_data::shapes::AccountFilter {
                offset: OWNER_OFFSET,
                value: owner_bytes.to_vec(),
            },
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
            let scan_request = ScanAccountsRequest {
                url: request.endpoint().as_str().to_string(),
                program_id: AccountId::new(KLEND_PROGRAM_ID),
                filters: filters.clone(),
                data_slice: None,
                cursor: cursor.clone(),
                min_context_slot: request.min_context_slot(),
                confirmed: true,
            };
            let scan_outcome = ScanAccountsTask::new(self.transport).run(&scan_request);
            if scan_outcome.result_class != ScanAccountsResultClass::Complete {
                let error = scan_error_from_outcome(&scan_outcome);
                let class = scan_class(scan_outcome.result_class);
                let context_slot = match error {
                    PositionReadError::PaginationInterrupted
                    | PositionReadError::PageLimitReached
                    | PositionReadError::SlotMissing => scan_slot,
                    _ => scan_outcome.context_slot,
                };
                return Err(CallFailure::new_with_slot(class, error, context_slot));
            }
            let slot = scan_outcome.context_slot.ok_or_else(|| {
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
            for account in scan_outcome.accounts {
                if account.data.len() > MAX_ACCOUNT_DATA_BYTES {
                    return Err(CallFailure::new_with_slot(
                        PositionReadResultClass::StoppedByBudget,
                        PositionReadError::DataLimitExceeded,
                        scan_slot,
                    ));
                }
                if !seen_addresses.insert(account.address.clone()) {
                    return Err(CallFailure::new_with_slot(
                        PositionReadResultClass::Failed,
                        PositionReadError::DuplicateAccount,
                        scan_slot,
                    ));
                }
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

            match scan_outcome.next_cursor {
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
        let input = PositionBatchInput::new(
            scan.evidence.clone(),
            None,
            request.min_context_slot(),
            request.demand.clone(),
        )
        .map_err(|_| {
            CallFailure::new_with_slot(
                PositionReadResultClass::Failed,
                PositionReadError::MalformedResponse,
                Some(scan_slot),
            )
        })?;
        let batch_request = ReadBatchRequest {
            url: request.endpoint().as_str().to_string(),
            input,
        };
        let outcome = ReadBatchTask::new(self.transport).run(&batch_request);
        match outcome.result_class {
            ReadBatchResultClass::Complete => {
                let batch = outcome
                    .batch
                    .expect("complete ReadBatch outcome carries an observed batch");
                let slot = batch.slot();
                let entries = batch
                    .entries()
                    .iter()
                    .map(|entry| PositionReadBatchEntry {
                        address: entry.address().clone(),
                        account: entry.account().map(|snapshot| ScanAccount {
                            address: snapshot.address().clone(),
                            owner: snapshot.owner().clone(),
                            lamports: snapshot.lamports(),
                            executable: snapshot.executable(),
                            data: snapshot.data().to_vec(),
                            slot: Some(slot),
                        }),
                    })
                    .collect();
                Ok((entries, batch))
            }
            class => Err(CallFailure::new_with_slot(
                read_batch_class(class),
                read_batch_error(outcome.error.unwrap_or(ReadBatchError::MalformedResponse)),
                outcome.context_slot,
            )),
        }
    }
}

struct ScanResult {
    accounts: Vec<ScanAccount>,
    evidence: ScanEvidence,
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

fn network_failure(outcome: &crate::CheckNetworkOutcome) -> CallFailure {
    let class = match outcome.result_class {
        CheckNetworkResultClass::Complete => PositionReadResultClass::Complete,
        CheckNetworkResultClass::UnavailableTimeout => PositionReadResultClass::UnavailableTimeout,
        CheckNetworkResultClass::Refused => PositionReadResultClass::Refused,
        CheckNetworkResultClass::StoppedByBudget => PositionReadResultClass::StoppedByBudget,
        CheckNetworkResultClass::Failed => PositionReadResultClass::Failed,
        CheckNetworkResultClass::Unsupported => PositionReadResultClass::Unsupported,
    };
    let error = match outcome.error {
        Some(CheckNetworkError::InvalidEndpoint) => PositionReadError::InvalidRpcUrl,
        Some(CheckNetworkError::WrongNetwork) => PositionReadError::UnsupportedNetwork,
        Some(CheckNetworkError::InvalidRequest) => PositionReadError::InvalidRequest,
        Some(CheckNetworkError::Redirected) => PositionReadError::Redirected,
        Some(CheckNetworkError::TransportTimeout) => PositionReadError::TransportTimeout,
        Some(CheckNetworkError::TransportFailed) => PositionReadError::TransportFailed,
        Some(CheckNetworkError::HttpRejected) => PositionReadError::HttpRejected,
        Some(CheckNetworkError::JsonRpcRejected) => PositionReadError::JsonRpcRejected,
        Some(CheckNetworkError::UnsupportedMethod) => PositionReadError::UnsupportedMethod,
        Some(CheckNetworkError::RateLimited) => PositionReadError::RateLimited,
        Some(CheckNetworkError::ServerFailed) => PositionReadError::ServerFailed,
        Some(CheckNetworkError::PaginationInterrupted) => PositionReadError::PaginationInterrupted,
        Some(CheckNetworkError::Truncated) => PositionReadError::PageLimitReached,
        Some(CheckNetworkError::GenesisHashInvalid) => PositionReadError::GenesisHashInvalid,
        Some(CheckNetworkError::NetworkMismatch) => PositionReadError::NetworkMismatch,
        Some(CheckNetworkError::MalformedResponse) | None => PositionReadError::MalformedResponse,
    };
    CallFailure::new(class, error)
}

fn scan_error_from_outcome(outcome: &crate::ScanAccountsOutcome) -> PositionReadError {
    match outcome.error {
        Some(ScanAccountsError::InvalidEndpoint) => PositionReadError::InvalidRpcUrl,
        Some(ScanAccountsError::WrongNetwork) => PositionReadError::UnsupportedNetwork,
        Some(ScanAccountsError::InvalidRequest) => PositionReadError::InvalidRequest,
        Some(ScanAccountsError::Redirected) => PositionReadError::Redirected,
        Some(ScanAccountsError::TransportTimeout) => PositionReadError::TransportTimeout,
        Some(ScanAccountsError::TransportFailed) => PositionReadError::TransportFailed,
        Some(ScanAccountsError::HttpRejected) => PositionReadError::HttpRejected,
        Some(ScanAccountsError::JsonRpcRejected) => PositionReadError::JsonRpcRejected,
        Some(ScanAccountsError::UnsupportedMethod) => PositionReadError::UnsupportedMethod,
        Some(ScanAccountsError::RateLimited) => PositionReadError::RateLimited,
        Some(ScanAccountsError::ServerFailed) => PositionReadError::ServerFailed,
        Some(ScanAccountsError::PaginationInterrupted) => PositionReadError::PaginationInterrupted,
        Some(ScanAccountsError::Truncated) => PositionReadError::PageLimitReached,
        Some(ScanAccountsError::DuplicateCursor) => PositionReadError::DuplicateCursor,
        Some(ScanAccountsError::SlotMissing) => PositionReadError::SlotMissing,
        Some(ScanAccountsError::SlotBelowFloor) => PositionReadError::SlotBelowFloor,
        Some(ScanAccountsError::MalformedResponse) | None => match outcome.result_class {
            ScanAccountsResultClass::Complete => PositionReadError::MalformedResponse,
            ScanAccountsResultClass::Refused => PositionReadError::HttpRejected,
            ScanAccountsResultClass::UnavailableTimeout => PositionReadError::TransportTimeout,
            ScanAccountsResultClass::StoppedByBudget => PositionReadError::PageLimitReached,
            ScanAccountsResultClass::StoppedDuplicateCursor => PositionReadError::DuplicateCursor,
            ScanAccountsResultClass::Unsupported => PositionReadError::UnsupportedMethod,
            ScanAccountsResultClass::Failed => PositionReadError::MalformedResponse,
        },
    }
}

fn read_batch_class(class: ReadBatchResultClass) -> PositionReadResultClass {
    match class {
        ReadBatchResultClass::Complete => PositionReadResultClass::Complete,
        ReadBatchResultClass::UnavailableTimeout => PositionReadResultClass::UnavailableTimeout,
        ReadBatchResultClass::Refused => PositionReadResultClass::Refused,
        ReadBatchResultClass::StoppedByBudget => PositionReadResultClass::StoppedByBudget,
        ReadBatchResultClass::StoppedDuplicateCursor => {
            PositionReadResultClass::StoppedDuplicateCursor
        }
        ReadBatchResultClass::Failed => PositionReadResultClass::Failed,
        ReadBatchResultClass::Unsupported => PositionReadResultClass::Unsupported,
    }
}

fn read_batch_error(error: ReadBatchError) -> PositionReadError {
    match error {
        ReadBatchError::InvalidEndpoint => PositionReadError::InvalidRpcUrl,
        ReadBatchError::WrongNetwork => PositionReadError::UnsupportedNetwork,
        ReadBatchError::InvalidRequest => PositionReadError::InvalidRequest,
        ReadBatchError::Redirected => PositionReadError::Redirected,
        ReadBatchError::TransportTimeout => PositionReadError::TransportTimeout,
        ReadBatchError::TransportFailed => PositionReadError::TransportFailed,
        ReadBatchError::HttpRejected => PositionReadError::HttpRejected,
        ReadBatchError::JsonRpcRejected => PositionReadError::JsonRpcRejected,
        ReadBatchError::UnsupportedMethod => PositionReadError::UnsupportedMethod,
        ReadBatchError::RateLimited => PositionReadError::RateLimited,
        ReadBatchError::ServerFailed => PositionReadError::ServerFailed,
        ReadBatchError::PaginationInterrupted => PositionReadError::PaginationInterrupted,
        ReadBatchError::Truncated => PositionReadError::PageLimitReached,
        ReadBatchError::SlotMissing => PositionReadError::SlotMissing,
        ReadBatchError::SlotBelowFloor => PositionReadError::SlotBelowFloor,
        ReadBatchError::AccountMismatch => PositionReadError::AccountMismatch,
        ReadBatchError::BatchLimitExceeded => PositionReadError::BatchLimitExceeded,
        ReadBatchError::DataLimitExceeded => PositionReadError::DataLimitExceeded,
        ReadBatchError::MalformedResponse => PositionReadError::MalformedResponse,
    }
}

fn scan_class(class: ScanAccountsResultClass) -> PositionReadResultClass {
    match class {
        ScanAccountsResultClass::Complete => PositionReadResultClass::Complete,
        ScanAccountsResultClass::Refused => PositionReadResultClass::Refused,
        ScanAccountsResultClass::UnavailableTimeout => PositionReadResultClass::UnavailableTimeout,
        ScanAccountsResultClass::StoppedByBudget => PositionReadResultClass::StoppedByBudget,
        ScanAccountsResultClass::StoppedDuplicateCursor => {
            PositionReadResultClass::StoppedDuplicateCursor
        }
        ScanAccountsResultClass::Unsupported => PositionReadResultClass::Unsupported,
        ScanAccountsResultClass::Failed => PositionReadResultClass::Failed,
    }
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
