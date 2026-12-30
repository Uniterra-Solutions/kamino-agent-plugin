//! Cross-chain bridge CLI Host orchestrator.
//!
//! The Host owns one bridge invocation: endpoint/profile binding, injected
//! transports, durable transfer record and preview tasks, signer client v2,
//! bounded retry/backoff and Iris waiting, and the single sealed
//! `bridge-output/v1` report. Business decisions stay in the component and
//! plugin task machines; this module only chooses the next declared task
//! input and passes typed answers back.

use std::fmt;
use std::time::Duration;

use sha2::{Digest, Sha256};
use uniclaviger_component_bridge_transfer::{BridgeTaskStep, BridgeTransferTask};
use uniclaviger_data::bridge::*;
use uniclaviger_data::contracts::{OutputMode, ProcessResult};
use uniclaviger_data::shapes::{RequestId, SafeError, Timestamp};
use uniclaviger_data::signer::{
    EvmPublicKey, EvmSignature, SignMessageRequestV2, SignedMessageV2,
    SignerAllocateEventAccountRequest, SignerEventAccountAllocation, SignerEventAccountRetirement,
    SignerEventAccountSignature, SignerKeySlot, SignerRetireEventAccountRequest,
    SignerSignEventAccountRequest, SignerSlotIdentity,
};
use uniclaviger_evm::{EvmError, EvmOutcome, EvmResultClass, ResolvedEndpoint};
use uniclaviger_signer_client::SignerClientError;
use uniclaviger_store::LocalStore;
use uniclaviger_tx_submit::{
    SendOutcome, SimulationDiagnostic, TxSubmitError, TxSubmitOutcome, TxSubmitResultClass,
};

#[path = "bridge_read.rs"]
mod bridge_read;
#[path = "bridge_write.rs"]
mod bridge_write;

use uniclaviger_data::bridge::ChainAddress;

pub use super::endpoint::BridgeEndpoints;
use super::{HostClock, HostRetryPolicy, HostSleeper, RuntimeNow};

/// Independent profile endpoint assembly rejected input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeEndpointsError {
    Evm(EvmError),
    Iris(SafeError),
    Bridge(BridgeError),
}

impl fmt::Display for BridgeEndpointsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Evm(error) => error.fmt(formatter),
            Self::Iris(error) => error.fmt(formatter),
            Self::Bridge(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for BridgeEndpointsError {}

/// Result of one bridge Host invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeHostOutcome {
    pub report: BridgeReport,
    pub rendered: uniclaviger_data::contracts::RenderedOutput,
    pub exit_code: u8,
}

/// Signer port used by the bridge Host. Production implements it with the
/// versioned signer-client v2 socket client; offline tests inject a counting
/// double. It never exposes key paths, passphrases or control messages.
pub trait BridgeSignerPort {
    fn slot_identity(&mut self, slot: SignerKeySlot) -> Result<SignerSlotIdentity, BridgeError>;
    fn sign_message_v2(
        &mut self,
        request: &SignMessageRequestV2,
    ) -> Result<SignedMessageV2, BridgeError>;
    fn allocate_event_account(
        &mut self,
        _request: &SignerAllocateEventAccountRequest,
    ) -> Result<SignerEventAccountAllocation, BridgeError> {
        Err(bridge_error(
            BridgeErrorCode::SignerUnavailable,
            BridgeStage::Sign,
            false,
            "start the independent signer host and expose its sign socket",
        ))
    }
    fn sign_event_account_digest(
        &mut self,
        _request: &SignerSignEventAccountRequest,
    ) -> Result<SignerEventAccountSignature, BridgeError> {
        Err(bridge_error(
            BridgeErrorCode::SignerUnavailable,
            BridgeStage::Sign,
            false,
            "start the independent signer host and expose its sign socket",
        ))
    }
    fn retire_event_account(
        &mut self,
        _request: &SignerRetireEventAccountRequest,
    ) -> Result<SignerEventAccountRetirement, BridgeError> {
        Err(bridge_error(
            BridgeErrorCode::SignerUnavailable,
            BridgeStage::Sign,
            false,
            "start the independent signer host and expose its sign socket",
        ))
    }
}

/// Production signer port backed by the existing signer socket client.
pub struct SignerClientPort {
    client: Option<uniclaviger_signer_client::SignerClient>,
}

impl SignerClientPort {
    pub fn from_client(client: uniclaviger_signer_client::SignerClient) -> Self {
        Self {
            client: Some(client),
        }
    }

    pub fn unavailable() -> Self {
        Self { client: None }
    }
}

fn signer_error(error: SignerClientError) -> BridgeError {
    if let Some(protocol) = error.protocol() {
        use uniclaviger_data::signer::SignerProtocolError as Protocol;
        let code = match protocol {
            Protocol::UnsupportedProtocolVersion => BridgeErrorCode::ProtocolVersionUnsupported,
            Protocol::UnsupportedCapability => BridgeErrorCode::SignerUnavailable,
            Protocol::SchemeMismatch => BridgeErrorCode::SignerIdentityMismatch,
            Protocol::ChainMismatch => BridgeErrorCode::SignerIdentityMismatch,
            Protocol::SlotMismatch => BridgeErrorCode::SignerIdentityMismatch,
            Protocol::ExpectedIdentityMismatch => BridgeErrorCode::SignerIdentityMismatch,
            Protocol::InvalidRequest => BridgeErrorCode::InvalidInput,
            Protocol::SignerLocked => BridgeErrorCode::SignerLocked,
            Protocol::EventAccountUnavailable => BridgeErrorCode::SignerDenied,
            Protocol::EventAccountBindingMismatch => BridgeErrorCode::SignerIdentityMismatch,
        };
        return bridge_error(
            code,
            BridgeStage::Sign,
            false,
            "resolve the signer identity, lock or protocol refusal before retrying",
        );
    }
    let code = match error.write_code() {
        Some(uniclaviger_data::write::WriteErrorCode::SignerLocked) => {
            BridgeErrorCode::SignerLocked
        }
        Some(uniclaviger_data::write::WriteErrorCode::SignerDenied) => {
            BridgeErrorCode::SignerDenied
        }
        Some(uniclaviger_data::write::WriteErrorCode::SignerIdentityMismatch) => {
            BridgeErrorCode::SignerIdentityMismatch
        }
        Some(uniclaviger_data::write::WriteErrorCode::SignerUnavailable) => {
            BridgeErrorCode::SignerUnavailable
        }
        Some(uniclaviger_data::write::WriteErrorCode::ContractViolation) => {
            BridgeErrorCode::SignerUnavailable
        }
        Some(_) => BridgeErrorCode::SignerUnavailable,
        None => BridgeErrorCode::SignerUnavailable,
    };
    bridge_error(
        code,
        BridgeStage::Sign,
        false,
        "check the independent signer slot, unlock state and identity",
    )
}

impl BridgeSignerPort for SignerClientPort {
    fn slot_identity(&mut self, slot: SignerKeySlot) -> Result<SignerSlotIdentity, BridgeError> {
        let Some(client) = self.client.as_ref() else {
            return Err(bridge_error(
                BridgeErrorCode::SignerUnavailable,
                BridgeStage::Sign,
                false,
                "start the independent signer host and expose its sign socket",
            ));
        };
        client.get_slot_identity(slot).map_err(signer_error)
    }

    fn sign_message_v2(
        &mut self,
        request: &SignMessageRequestV2,
    ) -> Result<SignedMessageV2, BridgeError> {
        let Some(client) = self.client.as_ref() else {
            return Err(bridge_error(
                BridgeErrorCode::SignerUnavailable,
                BridgeStage::Sign,
                false,
                "start the independent signer host and expose its sign socket",
            ));
        };
        client.sign_message_v2(request).map_err(signer_error)
    }

    fn allocate_event_account(
        &mut self,
        request: &SignerAllocateEventAccountRequest,
    ) -> Result<SignerEventAccountAllocation, BridgeError> {
        let Some(client) = self.client.as_ref() else {
            return Err(bridge_error(
                BridgeErrorCode::SignerUnavailable,
                BridgeStage::Sign,
                false,
                "start the independent signer host and expose its sign socket",
            ));
        };
        client.allocate_event_account(request).map_err(signer_error)
    }

    fn sign_event_account_digest(
        &mut self,
        request: &SignerSignEventAccountRequest,
    ) -> Result<SignerEventAccountSignature, BridgeError> {
        let Some(client) = self.client.as_ref() else {
            return Err(bridge_error(
                BridgeErrorCode::SignerUnavailable,
                BridgeStage::Sign,
                false,
                "start the independent signer host and expose its sign socket",
            ));
        };
        client
            .sign_event_account_digest(request)
            .map_err(signer_error)
    }

    fn retire_event_account(
        &mut self,
        request: &SignerRetireEventAccountRequest,
    ) -> Result<SignerEventAccountRetirement, BridgeError> {
        let Some(client) = self.client.as_ref() else {
            return Err(bridge_error(
                BridgeErrorCode::SignerUnavailable,
                BridgeStage::Sign,
                false,
                "start the independent signer host and expose its sign socket",
            ));
        };
        client.retire_event_account(request).map_err(signer_error)
    }
}

/// Host runner retry, status polling and Iris waiting bounds. All scheduling
/// lives here outside every business state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeRunConfig {
    pub retry_policy: HostRetryPolicy,
    pub iris_max_wait_ms: i64,
    pub iris_poll_interval: Duration,
    pub status_max_attempts: usize,
    pub status_poll_interval: Duration,
}

impl Default for BridgeRunConfig {
    fn default() -> Self {
        Self {
            retry_policy: HostRetryPolicy::standard(),
            iris_max_wait_ms: 300_000,
            iris_poll_interval: Duration::from_secs(5),
            status_max_attempts: 3,
            status_poll_interval: Duration::from_millis(500),
        }
    }
}

impl BridgeRunConfig {
    /// Bounded no-wait configuration for deterministic offline tests.
    pub fn immediate() -> Self {
        Self {
            retry_policy: HostRetryPolicy::new(1, Duration::ZERO, Duration::ZERO),
            iris_max_wait_ms: 0,
            iris_poll_interval: Duration::ZERO,
            status_max_attempts: 1,
            status_poll_interval: Duration::ZERO,
        }
    }
}

/// Host retry decision for one single-endpoint EVM RPC outcome. The EVM plugin
/// returns typed result classes only; this Host table decides retry versus stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HostEvmRetry {
    RetrySameEndpoint,
    Stop,
}

impl HostEvmRetry {
    pub(crate) fn retries(self) -> bool {
        matches!(self, Self::RetrySameEndpoint)
    }
}

/// Host retry table for profile-bound EVM RPC outcomes. Only transient
/// rate-limit, server and transport failures are re-dispatched on the same
/// endpoint; wrong network, HTTP refusal, JSON-RPC errors, malformed responses,
/// refusals and complete answers stop immediately.
pub(crate) fn retry_evm_outcome(result_class: EvmResultClass) -> HostEvmRetry {
    match result_class {
        EvmResultClass::RateLimited
        | EvmResultClass::ServerError
        | EvmResultClass::TimedOut
        | EvmResultClass::ConnectionFailed
        | EvmResultClass::ConnectionReset => HostEvmRetry::RetrySameEndpoint,
        EvmResultClass::Complete
        | EvmResultClass::InvalidRequest
        | EvmResultClass::UnsupportedNetwork
        | EvmResultClass::ProfileMismatch
        | EvmResultClass::EndpointRejected
        | EvmResultClass::EndpointProfileMismatch
        | EvmResultClass::WrongNetwork
        | EvmResultClass::HttpRejected
        | EvmResultClass::JsonRpcError
        | EvmResultClass::MalformedResponse
        | EvmResultClass::Refused
        | EvmResultClass::Failed => HostEvmRetry::Stop,
    }
}

/// Host retry decision for one single-endpoint Solana RPC read outcome. The
/// tx-submit plugin returns typed result classes only; this Host table decides
/// retry versus stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HostSolanaRetry {
    RetrySameEndpoint,
    Stop,
}

impl HostSolanaRetry {
    pub(crate) fn retries(self) -> bool {
        matches!(self, Self::RetrySameEndpoint)
    }
}

/// Host retry table for bridge Solana RPC read outcomes. Only transient
/// rate-limit, server and transport failures are re-dispatched on the same
/// endpoint; unsupported network, HTTP refusal, JSON-RPC errors, malformed
/// responses, refusals, local validation failures and complete answers stop
/// immediately. Possible-broadcast calls are never wrapped by this table.
pub(crate) fn retry_solana_outcome(result_class: TxSubmitResultClass) -> HostSolanaRetry {
    match result_class {
        TxSubmitResultClass::RateLimited
        | TxSubmitResultClass::ServerError
        | TxSubmitResultClass::TimedOut
        | TxSubmitResultClass::ConnectionFailed
        | TxSubmitResultClass::ConnectionReset => HostSolanaRetry::RetrySameEndpoint,
        TxSubmitResultClass::Complete
        | TxSubmitResultClass::UnsupportedNetwork
        | TxSubmitResultClass::Refused
        | TxSubmitResultClass::Malformed
        | TxSubmitResultClass::Failed => HostSolanaRetry::Stop,
    }
}

/// All injected dependencies for one bridge command Host invocation.
pub struct BridgeDependencies<'a> {
    pub clock: &'a dyn HostClock,
    pub sleeper: &'a dyn HostSleeper,
    pub endpoints: BridgeEndpoints,
    pub solana_transport: &'a dyn uniclaviger_tx_submit::SolanaRpcTransport,
    pub solana_read_transport: &'a dyn uniclaviger_rpc::RpcTransport,
    pub ethereum_transport: &'a dyn uniclaviger_evm::EvmRpcTransport,
    pub arbitrum_transport: &'a dyn uniclaviger_evm::EvmRpcTransport,
    pub iris_transport: &'a dyn uniclaviger_cctp::IrisHttpTransport,
    pub store: LocalStore,
    pub signer: &'a mut dyn BridgeSignerPort,
    pub config: BridgeRunConfig,
    pub solana_rpc_url: String,
}

pub(crate) fn bridge_error(
    code: BridgeErrorCode,
    stage: BridgeStage,
    retryable: bool,
    next_action: &'static str,
) -> BridgeError {
    BridgeError::new(code, stage, retryable, next_action).expect("static bridge error is valid")
}

pub(crate) fn bridge_error_owned(
    code: BridgeErrorCode,
    stage: BridgeStage,
    retryable: bool,
    next_action: impl Into<String>,
) -> BridgeError {
    let next = next_action.into();
    BridgeError::new(
        code,
        stage,
        retryable,
        if next.is_empty() {
            "stop and inspect the bridge state"
        } else {
            &next
        },
    )
    .unwrap_or_else(|_| bridge_error(code, stage, retryable, "stop and inspect the bridge state"))
}

pub(crate) fn from_safe_result<T>(
    result: ProcessResult<T>,
    stage: BridgeStage,
) -> Result<T, BridgeError> {
    match result {
        ProcessResult::Completed(value) => Ok(value),
        ProcessResult::Refused(error)
        | ProcessResult::Unavailable(error)
        | ProcessResult::Failed(error) => {
            let code = BridgeErrorCode::StoreUnavailable;
            Err(bridge_error(
                code,
                stage,
                true,
                "inspect the local bridge store and retry",
            ))
        }
    }
}

pub(crate) fn evm_error(error: EvmError, stage: BridgeStage) -> BridgeError {
    if stage == BridgeStage::Submit {
        match error {
            EvmError::JsonRpcError { .. } | EvmError::HttpRejected { .. } => {
                return bridge_error(
                    BridgeErrorCode::SubmitRejected,
                    stage,
                    false,
                    "fix the rejected EVM broadcast before retrying",
                );
            }
            EvmError::InvalidRequest
            | EvmError::Refused
            | EvmError::DecodeFailed
            | EvmError::UnsupportedCall
            | EvmError::InvalidCalldata => {
                return bridge_error(
                    BridgeErrorCode::InvalidInput,
                    stage,
                    false,
                    "fix the locally rejected EVM transaction before retrying",
                );
            }
            _ => {}
        }
    }
    let (code, retryable, action) = match error {
        EvmError::UnsupportedNetwork | EvmError::ProfileMismatch => (
            BridgeErrorCode::UnsupportedNetwork,
            false,
            "use the approved Ethereum Mainnet or Arbitrum One profile endpoint",
        ),
        EvmError::EndpointRejected
        | EvmError::EndpointProfileMismatch
        | EvmError::EndpointSourceNotAllowed => (
            BridgeErrorCode::InvalidInput,
            false,
            "fix the network-specific EVM RPC endpoint and retry",
        ),
        EvmError::WrongNetwork => (
            BridgeErrorCode::WrongChain,
            false,
            "verify the RPC chain id matches the selected EVM profile",
        ),
        EvmError::WrongAsset | EvmError::SpenderNotAllowed => (
            BridgeErrorCode::WrongMint,
            false,
            "use only the profile native USDC token and designated CCTP spender",
        ),
        EvmError::RateLimited => (
            BridgeErrorCode::RateLimited,
            true,
            "wait for the rate limit to clear; keep the selected endpoint",
        ),
        EvmError::TimedOut | EvmError::ConnectionFailed | EvmError::ConnectionReset => (
            BridgeErrorCode::SourceUnavailable,
            true,
            "retry the same endpoint after the network failure",
        ),
        EvmError::FeeUnavailable
        | EvmError::FeeBoundExceeded
        | EvmError::GasEstimateUnavailable
        | EvmError::NonceUnavailable => (
            BridgeErrorCode::FeeUnknown,
            true,
            "re-read fee and nonce data before simulating the step",
        ),
        EvmError::InvalidSignature | EvmError::TransactionMismatch => (
            BridgeErrorCode::InvalidSignature,
            false,
            "discard the invalid EVM signature or transaction and re-simulate",
        ),
        EvmError::ReceiptReverted => (
            BridgeErrorCode::SimulationFailed,
            false,
            "fix the reverted EVM call before requesting a new preview",
        ),
        EvmError::ReceiptNotFound => (
            BridgeErrorCode::SubmitUnknown,
            true,
            "query the submitted transaction status; never re-burn",
        ),
        _ => (
            BridgeErrorCode::SimulationFailed,
            false,
            "fix the EVM request before retrying",
        ),
    };
    bridge_error(code, stage, retryable, action)
}

fn sanitize_diagnostic_text(raw: &str, max_chars: usize) -> Option<String> {
    let mut out = String::new();
    let mut pending_space = false;
    for token in raw.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        let sensitive = token.contains("://")
            || token.contains('@')
            || token.contains('?')
            || token.contains('&')
            || token.contains('=')
            || lower.contains("authorization")
            || lower.contains("bearer");
        let token = if sensitive { "[redacted]" } else { token };
        if pending_space && !out.is_empty() {
            out.push(' ');
        }
        pending_space = false;
        if out.chars().count() >= max_chars {
            break;
        }
        let remaining = max_chars - out.chars().count();
        let piece: String = token
            .chars()
            .filter(|ch| !ch.is_control())
            .take(remaining)
            .collect();
        if !piece.is_empty() {
            out.push_str(&piece);
            pending_space = true;
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

pub(crate) fn bridge_evm_diagnostics<T>(
    outcome: &EvmOutcome<T>,
) -> Option<BridgeSimulationDiagnostics> {
    use BridgeSimulationDiagnosticCategory as C;
    if outcome.result_class == EvmResultClass::Complete {
        return None;
    }
    let detail = outcome.error_detail.as_ref();
    let (category, fallback) = match outcome.result_class {
        EvmResultClass::JsonRpcError => (C::RpcRejected, "EVM RPC rejected the request"),
        EvmResultClass::HttpRejected => (C::HttpRejected, "EVM RPC rejected the HTTP request"),
        EvmResultClass::RateLimited => (C::TransportError, "EVM RPC rate limited the request"),
        EvmResultClass::ServerError => (C::TransportError, "EVM RPC returned a server error"),
        EvmResultClass::TimedOut => (C::Timeout, "EVM RPC request timed out"),
        EvmResultClass::ConnectionFailed => (C::TransportError, "EVM RPC connection failed"),
        EvmResultClass::ConnectionReset => (C::TransportError, "EVM RPC connection reset"),
        EvmResultClass::MalformedResponse => {
            (C::MalformedResponse, "EVM RPC response was malformed")
        }
        EvmResultClass::InvalidRequest | EvmResultClass::Refused => {
            (C::LocalValidation, "EVM request failed local validation")
        }
        EvmResultClass::UnsupportedNetwork
        | EvmResultClass::ProfileMismatch
        | EvmResultClass::EndpointRejected
        | EvmResultClass::EndpointProfileMismatch
        | EvmResultClass::WrongNetwork => (
            C::Precondition,
            "EVM profile or endpoint precondition failed",
        ),
        _ => (C::Other, "EVM request failed"),
    };
    let message = detail
        .and_then(|value| value.message.as_deref())
        .and_then(|text| sanitize_diagnostic_text(text, BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS))
        .or_else(|| sanitize_diagnostic_text(fallback, BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS));
    let rpc_code = detail
        .and_then(|value| value.rpc_code)
        .or(match outcome.error {
            Some(EvmError::JsonRpcError { code }) => Some(code),
            _ => None,
        });
    let http_status = detail
        .and_then(|value| value.http_status)
        .or(match outcome.error {
            Some(EvmError::HttpRejected { status }) => Some(status),
            _ => None,
        });
    let mut diagnostics =
        BridgeSimulationDiagnostics::new(category, rpc_code, message, Vec::new(), None).ok()?;
    if let Some(status) = http_status {
        diagnostics = diagnostics.with_http_status(status);
    }
    if let Some(data) = detail
        .and_then(|value| value.data.as_deref())
        .and_then(|text| sanitize_diagnostic_text(text, BRIDGE_DIAGNOSTIC_MAX_ERROR_DATA_CHARS))
    {
        diagnostics = diagnostics.with_rpc_error_data(data);
    }
    Some(diagnostics)
}

pub(crate) fn bridge_submit_solana_diagnostics(
    outcome: &TxSubmitOutcome<SendOutcome>,
) -> Option<BridgeSimulationDiagnostics> {
    use BridgeSimulationDiagnosticCategory as C;
    let raw = outcome.diagnostic.as_ref();
    let (category, fallback) = if let Some(uniclaviger_tx_submit::SendOutcome::Rejected { code }) =
        outcome.result
    {
        let category = match code {
            uniclaviger_data::write::WriteErrorCode::BlockhashExpired
            | uniclaviger_data::write::WriteErrorCode::InsufficientRentBalance => C::Precondition,
            _ => C::ProgramRejected,
        };
        (category, code.as_str())
    } else {
        match outcome.error? {
            TxSubmitError::JsonRpcError { .. } => {
                (C::RpcRejected, "Solana RPC rejected the request")
            }
            TxSubmitError::Timeout => (C::Timeout, "Solana RPC request timed out"),
            TxSubmitError::ConnectionFailed
            | TxSubmitError::ConnectionReset
            | TxSubmitError::ServerError
            | TxSubmitError::RateLimited => {
                (C::TransportError, "Solana RPC service or transport failed")
            }
            TxSubmitError::HttpRejected { .. } => {
                (C::HttpRejected, "Solana RPC rejected the HTTP request")
            }
            TxSubmitError::MalformedResponse => {
                (C::MalformedResponse, "Solana RPC response was malformed")
            }
            TxSubmitError::UnsupportedNetwork => {
                (C::Precondition, "Solana network is not mainnet-beta")
            }
            _ => (C::LocalValidation, "Solana request failed local validation"),
        }
    };
    let message = raw
        .and_then(|value| value.rpc_error_message.as_deref())
        .and_then(|text| sanitize_diagnostic_text(text, BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS))
        .or_else(|| sanitize_diagnostic_text(fallback, BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS));
    let rpc_code = raw
        .and_then(|value| value.rpc_error_code)
        .or(match outcome.error {
            Some(TxSubmitError::JsonRpcError { code }) => Some(code),
            _ => None,
        });
    let http_status = match outcome.error {
        Some(TxSubmitError::HttpRejected { status }) => Some(status),
        _ => None,
    };
    let mut diagnostics =
        BridgeSimulationDiagnostics::new(category, rpc_code, message, Vec::new(), None).ok()?;
    if let Some(status) = http_status {
        diagnostics = diagnostics.with_http_status(status);
    }
    if let Some(data) = raw
        .and_then(|value| value.rpc_error_data.as_deref())
        .and_then(|text| sanitize_diagnostic_text(text, BRIDGE_DIAGNOSTIC_MAX_ERROR_DATA_CHARS))
    {
        diagnostics = diagnostics.with_rpc_error_data(data);
    }
    Some(diagnostics)
}

fn classify_simulation_diagnostic(
    raw: &SimulationDiagnostic,
) -> BridgeSimulationDiagnosticCategory {
    if raw.rpc_error_code.is_some() || raw.rpc_error_message.is_some() {
        return BridgeSimulationDiagnosticCategory::RpcRequestError;
    }
    let text = format!(
        "{}\n{}",
        raw.simulation_err.as_deref().unwrap_or(""),
        raw.logs.join("\n")
    )
    .to_ascii_lowercase();
    let has = |needle: &str| text.contains(needle);
    if has("accountnotfound")
        || has("account not found")
        || has("insufficient funds")
        || has("insufficient lamports")
        || has("insufficient rent")
        || has("rent exempt")
        || has("blockhash not found")
        || has("blockhash expired")
    {
        BridgeSimulationDiagnosticCategory::Precondition
    } else if raw.simulation_err.is_some() || !raw.logs.is_empty() {
        BridgeSimulationDiagnosticCategory::ProgramRejected
    } else {
        BridgeSimulationDiagnosticCategory::Other
    }
}

pub(crate) fn bridge_simulation_diagnostics(
    raw: &SimulationDiagnostic,
) -> Option<BridgeSimulationDiagnostics> {
    if raw.is_empty() {
        return None;
    }
    let category = classify_simulation_diagnostic(raw);
    let raw_message = raw
        .rpc_error_message
        .as_deref()
        .or(raw.simulation_err.as_deref());
    let message = raw_message
        .and_then(|text| sanitize_diagnostic_text(text, BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS));
    let mut logs = Vec::new();
    let mut total = 0usize;
    for line in raw.logs.iter().take(BRIDGE_DIAGNOSTIC_MAX_LOGS) {
        let Some(clean) = sanitize_diagnostic_text(line, BRIDGE_DIAGNOSTIC_MAX_LOG_CHARS) else {
            continue;
        };
        let chars = clean.chars().count();
        if total.saturating_add(chars) > BRIDGE_DIAGNOSTIC_MAX_LOG_TOTAL_CHARS {
            break;
        }
        total += chars;
        logs.push(clean);
    }
    let diagnostics = BridgeSimulationDiagnostics::new(
        category,
        raw.rpc_error_code,
        message,
        logs,
        raw.units_consumed,
    )
    .ok()?;
    Some(
        match raw
            .rpc_error_data
            .as_deref()
            .and_then(|text| sanitize_diagnostic_text(text, BRIDGE_DIAGNOSTIC_MAX_ERROR_DATA_CHARS))
        {
            Some(data) => diagnostics.with_rpc_error_data(data),
            None => diagnostics,
        },
    )
}

pub(crate) fn bridge_simulation_diagnostics_from_tx_error(
    error: TxSubmitError,
    raw: Option<&SimulationDiagnostic>,
) -> Option<BridgeSimulationDiagnostics> {
    if let Some(raw) = raw
        && let Some(diagnostics) = bridge_simulation_diagnostics(raw)
    {
        return Some(diagnostics);
    }
    let (category, message) = match error {
        TxSubmitError::JsonRpcError { .. } => (
            BridgeSimulationDiagnosticCategory::RpcRequestError,
            "Solana RPC rejected the simulation request",
        ),
        TxSubmitError::InvalidRequest => (
            BridgeSimulationDiagnosticCategory::RpcRequestError,
            "local simulate transaction request was invalid",
        ),
        TxSubmitError::MalformedResponse => (
            BridgeSimulationDiagnosticCategory::RpcRequestError,
            "Solana RPC returned a malformed simulateTransaction response",
        ),
        TxSubmitError::Timeout
        | TxSubmitError::ConnectionFailed
        | TxSubmitError::ConnectionReset
        | TxSubmitError::ServerError
        | TxSubmitError::RateLimited
        | TxSubmitError::HttpRejected { .. } => (
            BridgeSimulationDiagnosticCategory::RpcUnavailable,
            "Solana RPC transport failed during simulation",
        ),
        _ => (
            BridgeSimulationDiagnosticCategory::Other,
            "simulation failed before a structured RPC response was available",
        ),
    };
    let code = match error {
        TxSubmitError::JsonRpcError { code } => Some(code),
        _ => None,
    };
    BridgeSimulationDiagnostics::new(category, code, Some(message.to_string()), Vec::new(), None)
        .ok()
}

pub(crate) fn bridge_simulation_diagnostics_from_write_error(
    error: uniclaviger_data::write::WriteErrorCode,
    units_consumed: Option<u64>,
    raw: Option<&SimulationDiagnostic>,
) -> Option<BridgeSimulationDiagnostics> {
    if let Some(raw) = raw
        && let Some(diagnostics) = bridge_simulation_diagnostics(raw)
    {
        let units = diagnostics.units_consumed().or(units_consumed);
        let rebuilt = BridgeSimulationDiagnostics::new(
            diagnostics.category(),
            diagnostics.rpc_error_code(),
            diagnostics.message().map(str::to_string),
            diagnostics.logs().to_vec(),
            units,
        )
        .ok()?;
        return Some(match diagnostics.rpc_error_data() {
            Some(data) => rebuilt.with_rpc_error_data(data.to_string()),
            None => rebuilt,
        });
    }
    let category = match error {
        uniclaviger_data::write::WriteErrorCode::BlockhashExpired
        | uniclaviger_data::write::WriteErrorCode::InsufficientRentBalance => {
            BridgeSimulationDiagnosticCategory::Precondition
        }
        _ => BridgeSimulationDiagnosticCategory::ProgramRejected,
    };
    BridgeSimulationDiagnostics::new(
        category,
        None,
        Some(error.as_str().to_string()),
        Vec::new(),
        units_consumed,
    )
    .ok()
}

pub(crate) fn tx_error(error: TxSubmitError, stage: BridgeStage) -> BridgeError {
    if stage == BridgeStage::Submit && matches!(error, TxSubmitError::JsonRpcError { .. }) {
        return bridge_error(
            BridgeErrorCode::SubmitRejected,
            stage,
            false,
            "fix the rejected Solana broadcast before retrying",
        );
    }
    let (code, retryable, action) = match error {
        TxSubmitError::UnsupportedNetwork => (
            BridgeErrorCode::UnsupportedNetwork,
            false,
            "use only Solana mainnet-beta",
        ),
        TxSubmitError::Timeout
        | TxSubmitError::ConnectionFailed
        | TxSubmitError::ConnectionReset
        | TxSubmitError::ServerError
        | TxSubmitError::HttpRejected { .. }
        | TxSubmitError::MalformedResponse => (
            BridgeErrorCode::SourceUnavailable,
            true,
            "retry the same Solana endpoint after the transport failure",
        ),
        TxSubmitError::RateLimited => (
            BridgeErrorCode::RateLimited,
            true,
            "wait for the Solana rate limit to clear",
        ),
        TxSubmitError::SignatureMismatch => (
            BridgeErrorCode::InvalidSignature,
            false,
            "discard the invalid Solana signature and re-simulate",
        ),
        TxSubmitError::FeeExceeded | TxSubmitError::FeeUnavailable => (
            BridgeErrorCode::FeeExceeded,
            false,
            "re-quote and reconfirm the Solana fee before retrying",
        ),
        TxSubmitError::RentExceeded => (
            BridgeErrorCode::InsufficientRent,
            false,
            "top up the Solana payer for the refundable rent deposit",
        ),
        TxSubmitError::RetryLimitExceeded => (
            BridgeErrorCode::SubmitUnknown,
            true,
            "query the submitted transaction status; never re-sign or re-burn",
        ),
        TxSubmitError::BlockhashExpired => (
            BridgeErrorCode::ConfirmationExpired,
            true,
            "re-simulate the Solana step with a fresh blockhash",
        ),
        TxSubmitError::JsonRpcError { .. } => (
            BridgeErrorCode::SimulationFailed,
            false,
            "fix the Solana request or check the step prerequisites",
        ),
        TxSubmitError::InvalidRequest | TxSubmitError::ResendMismatch => (
            BridgeErrorCode::InvalidInput,
            false,
            "fix the Solana request before retrying",
        ),
    };
    bridge_error(code, stage, retryable, action)
}

pub(crate) fn cctp_error(
    error: uniclaviger_cctp::CctpErrorCode,
    stage: BridgeStage,
) -> BridgeError {
    use uniclaviger_cctp::CctpErrorCode as C;
    let code = match error {
        C::UnsupportedRoute => BridgeErrorCode::UnsupportedRoute,
        C::UnsupportedNetwork => BridgeErrorCode::UnsupportedNetwork,
        C::WrongDomain => BridgeErrorCode::WrongChain,
        C::WrongAsset => BridgeErrorCode::WrongMint,
        C::WrongRecipient => BridgeErrorCode::InvalidAddress,
        C::AmountMismatch => BridgeErrorCode::InvalidAmount,
        C::InvalidAmount | C::AmountZero | C::AmountNegative | C::AmountOverPrecision => {
            BridgeErrorCode::InvalidAmount
        }
        C::AmountAboveLimit => BridgeErrorCode::AmountOutOfBounds,
        C::InvalidFee | C::FeeBoundBelowQuotedFee => BridgeErrorCode::InvalidFeeBound,
        C::NetNotPositive => BridgeErrorCode::NetAmountNotPositive,
        C::ProtocolFeeUnknown | C::QuoteUnavailable => BridgeErrorCode::QuoteUnavailable,
        C::FastAllowanceInsufficient => BridgeErrorCode::FeeExceeded,
        C::RequestedFastActualStandard => BridgeErrorCode::FeeExceeded,
        C::ProofForDifferentTransfer => BridgeErrorCode::MessageMismatch,
        C::InvalidAttestationLength | C::InvalidAttestation => BridgeErrorCode::InvalidAttestation,
        C::AttestationExpired | C::FastAttestationExpired => BridgeErrorCode::AttestationExpired,
        C::RateLimited => BridgeErrorCode::AttestationRateLimited,
        C::SourceUnavailable | C::TimedOut => BridgeErrorCode::SourceUnavailable,
        C::MultipleCandidates => BridgeErrorCode::MultipleCandidates,
        C::ProtocolVersionUnsupported => BridgeErrorCode::ProtocolVersionUnsupported,
        C::MessageMismatch => BridgeErrorCode::MessageMismatch,
        C::UnsupportedHookData
        | C::UnsupportedMessageVersion
        | C::InvalidLength
        | C::InvalidHex => BridgeErrorCode::InvalidInput,
        C::UnexpectedSender => BridgeErrorCode::InvalidAddress,
        _ => BridgeErrorCode::InvalidInput,
    };
    bridge_error(
        code,
        stage,
        matches!(error, C::RateLimited | C::SourceUnavailable | C::TimedOut),
        "fix the CCTP input or re-query the same endpoint",
    )
}

pub(crate) fn chain_address_text(address: &ChainAddress) -> String {
    match address {
        ChainAddress::Evm(value) => value.as_str().to_string(),
        ChainAddress::Solana(value) => value.as_str().to_string(),
    }
}

pub(crate) fn recipient_text(recipient: &BridgeRecipient) -> String {
    match recipient.address() {
        BridgeRecipientAddress::Evm(address) => address.as_str().to_string(),
        BridgeRecipientAddress::Solana(value) => format!(
            "{}:{}:{}:{}:{}",
            value.owner().as_str(),
            value.usdc_mint().0,
            value.ata().as_str(),
            value.ata_mint().0,
            value.ata_owner().as_str()
        ),
    }
}

fn hex_bytes(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    out
}

pub(crate) fn sha256_hex(parts: &[&str]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u32).to_be_bytes());
        hasher.update(part.as_bytes());
    }
    hex_bytes(&hasher.finalize())
}

pub(crate) fn transfer_id_for_transfer(
    route: BridgeRoute,
    payer: &ChainAccountAddress,
    recipient: &BridgeRecipient,
    amount: UsdcAmount,
    mode: BridgeMode,
    fee_bound: UsdcFee,
) -> BridgeTransferId {
    let digest = sha256_hex(&[
        "transfer",
        route.source().as_str(),
        route.destination().as_str(),
        payer.chain().as_str(),
        &chain_address_text(payer.address()),
        recipient.chain().as_str(),
        &recipient_text(recipient),
        &amount.base_units().to_string(),
        mode.as_str(),
        &fee_bound.base_units().to_string(),
    ]);
    BridgeTransferId::parse(&format!("bridge-{}", &digest[..40]))
        .expect("deterministic bridge transfer id is valid")
}

pub(crate) fn transfer_id_for_approve(
    route: BridgeRoute,
    payer: &ChainAccountAddress,
    token: &EvmAddress,
    spender: &EvmAddress,
    allowance: UsdcAmount,
) -> BridgeTransferId {
    let digest = sha256_hex(&[
        "approve",
        route.source().as_str(),
        route.destination().as_str(),
        payer.chain().as_str(),
        &chain_address_text(payer.address()),
        token.as_str(),
        spender.as_str(),
        &allowance.base_units().to_string(),
    ]);
    BridgeTransferId::parse(&format!("approve-{}", &digest[..40]))
        .expect("deterministic approve transfer id is valid")
}

pub(crate) fn source_request_id(tag: &str, digest_seed: &str) -> RequestId {
    RequestId(format!(
        "req-bridge-{}-{}",
        tag,
        &sha256_hex(&[tag, digest_seed])[..24]
    ))
}

pub(crate) fn simulated_burn_message_id(
    transfer_id: &BridgeTransferId,
    amount: UsdcAmount,
    mode: BridgeMode,
    fee_bound: UsdcFee,
) -> MessageId {
    let digest = sha256_hex(&[
        "simulated-burn-message",
        transfer_id.as_str(),
        &amount.base_units().to_string(),
        mode.as_str(),
        &fee_bound.base_units().to_string(),
    ]);
    let mut bytes = [0u8; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&digest[index * 2..index * 2 + 2], 16).unwrap_or(0);
    }
    if bytes.iter().all(|byte| *byte == 0) {
        bytes[31] = 1;
    }
    MessageId::from_bytes(bytes).expect("non-zero simulated message id")
}

pub(crate) fn event_account_for_transfer(
    transfer_id: &BridgeTransferId,
) -> uniclaviger_data::shapes::WalletAddress {
    use uniclaviger_data::shapes::WalletAddress;
    let digest = sha256_hex(&["event-account", transfer_id.as_str()]);
    let mut bytes = [0u8; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&digest[index * 2..index * 2 + 2], 16).unwrap_or(0);
    }
    bytes[0] |= 1;
    WalletAddress::from_bytes(bytes)
}

pub(crate) fn preview_nonce(now: Timestamp) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let seq = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("{}-{:x}-{:x}", now.as_millis(), seq, std::process::id())
}

/// All fields for one sealed bridge report. Missing fields receive exactly one
/// reason from the override list or a fixed default reason.
pub(crate) struct ReportParts {
    pub command: BridgeCommand,
    pub step_result: BridgeStepResult,
    pub submitted: SubmittedState,
    pub transfer_status: BridgeTransferStatus,
    pub transfer_id: Option<BridgeTransferId>,
    pub route: Option<BridgeRoute>,
    pub mode: Option<BridgeMode>,
    pub amount: Option<UsdcAmount>,
    pub quote: Option<BridgeQuote>,
    pub source_tx: Option<BridgeTransactionIdentity>,
    pub destination_tx: Option<BridgeTransactionIdentity>,
    pub message_id: Option<MessageId>,
    pub attestation: Option<IrisAttestation>,
    pub confirmation_digest: Option<BridgeDigest>,
    pub expires_at: Option<Timestamp>,
    pub next_step: Option<BridgeNextStep>,
    pub error: Option<BridgeError>,
    pub warnings: Vec<String>,
    pub missing: Vec<(&'static str, &'static str)>,
    pub(crate) diagnostics: Option<BridgeSimulationDiagnostics>,
    pub observed_at: Timestamp,
}

impl ReportParts {
    pub(crate) fn new(
        command: BridgeCommand,
        step_result: BridgeStepResult,
        submitted: SubmittedState,
        transfer_status: BridgeTransferStatus,
        observed_at: Timestamp,
    ) -> Self {
        Self {
            command,
            step_result,
            submitted,
            transfer_status,
            transfer_id: None,
            route: None,
            mode: None,
            amount: None,
            quote: None,
            source_tx: None,
            destination_tx: None,
            message_id: None,
            attestation: None,
            confirmation_digest: None,
            expires_at: None,
            next_step: None,
            error: None,
            warnings: Vec::new(),
            missing: Vec::new(),
            diagnostics: None,
            observed_at,
        }
    }
}

pub(crate) fn seal_report(parts: ReportParts) -> Result<BridgeReport, BridgeError> {
    let override_reason = |field: &str| -> Option<&'static str> {
        parts
            .missing
            .iter()
            .find(|(name, _)| *name == field)
            .map(|(_, reason)| *reason)
    };
    let mut missing_reasons = Vec::new();
    let fields: [(&'static str, bool); 12] = [
        ("transferId", parts.transfer_id.is_none()),
        ("route", parts.route.is_none()),
        ("mode", parts.mode.is_none()),
        ("amount", parts.amount.is_none()),
        ("quote", parts.quote.is_none()),
        ("sourceTx", parts.source_tx.is_none()),
        ("destinationTx", parts.destination_tx.is_none()),
        ("messageId", parts.message_id.is_none()),
        ("attestation", parts.attestation.is_none()),
        ("confirmationDigest", parts.confirmation_digest.is_none()),
        ("expiresAt", parts.expires_at.is_none()),
        ("nextStep", parts.next_step.is_none()),
    ];
    for (field, is_missing) in fields {
        if is_missing {
            let reason = override_reason(field).unwrap_or("not present for this result");
            missing_reasons.push(BridgeFieldReason::new(field, reason).map_err(|_| {
                bridge_error(
                    BridgeErrorCode::InvalidInput,
                    BridgeStage::Project,
                    false,
                    "rebuild the bridge report with valid missing reasons",
                )
            })?);
        }
    }
    let diagnostics = parts.diagnostics;
    BridgeReport::new(
        parts.command,
        parts.step_result,
        parts.submitted,
        parts.transfer_status,
        parts.transfer_id,
        parts.route,
        parts.mode,
        parts.amount,
        parts.quote,
        parts.source_tx,
        parts.destination_tx,
        parts.message_id,
        parts.attestation,
        parts.confirmation_digest,
        parts.expires_at,
        parts.next_step,
        parts.error,
        parts.warnings,
        missing_reasons,
        parts.observed_at,
    )
    .map(|report| report.with_diagnostics(diagnostics))
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Project,
            false,
            "rebuild the bridge report with consistent fields",
        )
    })
}

/// Solana's on-chain MessageSent event account can store the CCTP message
/// template with placeholder zero nonce and zero finalityThresholdExecuted;
/// the Circle attestation service supplies the canonical attested values for
/// those two header fields. Compare every other byte exactly and only relax
/// those two fields when the event account carries the zero placeholder.
pub(crate) fn solana_event_message_matches_template(canonical: &[u8], event: &[u8]) -> bool {
    if canonical.len() != event.len() || canonical.len() < 148 {
        return false;
    }
    if canonical[..12] != event[..12] || canonical[44..144] != event[44..144] {
        return false;
    }
    let nonce_zero = event[12..44].iter().all(|byte| *byte == 0);
    if !nonce_zero && canonical[12..44] != event[12..44] {
        return false;
    }
    let finality_zero = event[144..148].iter().all(|byte| *byte == 0);
    if !finality_zero && canonical[144..148] != event[144..148] {
        return false;
    }
    canonical[148..] == event[148..]
}

pub(crate) fn record_with_attested_message_fact(
    record: &BridgeTransferRecord,
    message_id: MessageId,
    now: Timestamp,
) -> Result<BridgeTransferRecord, BridgeError> {
    let fact = LastKnownFact::new("attestedMessageId", message_id.to_hex(), now).map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "record the canonical attested message identity",
        )
    })?;
    let mut facts = record.last_known().to_vec();
    if let Some(existing) = facts
        .iter_mut()
        .find(|entry| entry.key() == "attestedMessageId")
    {
        *existing = fact;
    } else {
        facts.push(fact);
    }
    BridgeTransferRecord::new(
        record.transfer_id().clone(),
        record.route(),
        record.source_request_id().clone(),
        record.payer().clone(),
        record.recipient().clone(),
        record.amount(),
        record.mode(),
        record.fee_bound(),
        record.status(),
        record.next_step(),
        record.burn_tx().cloned(),
        record.message_id(),
        record.verified().cloned(),
        record.approve().clone(),
        record.burn().clone(),
        record.receive().clone(),
        facts,
        now,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Status,
            false,
            "rebuild the transfer record with the attested message fact",
        )
    })
}

pub(crate) fn parts_from_record(
    command: BridgeCommand,
    record: &BridgeTransferRecord,
    step_result: BridgeStepResult,
    submitted: SubmittedState,
    observed_at: Timestamp,
) -> ReportParts {
    let source_tx = record
        .burn_tx()
        .cloned()
        .or_else(|| record.burn().tx().cloned())
        .or_else(|| record.approve().tx().cloned());
    let destination_tx = record.receive().tx().cloned();
    let mut parts = ReportParts::new(
        command,
        step_result,
        submitted,
        record.status(),
        observed_at,
    );
    parts.transfer_id = Some(record.transfer_id().clone());
    parts.route = Some(record.route());
    parts.mode = Some(record.mode());
    parts.amount = Some(record.amount());
    parts.source_tx = source_tx;
    parts.destination_tx = destination_tx;
    parts.message_id = record.message_id();
    parts.next_step = Some(record.next_step());
    parts
}

/// Snapshot of the task outcome: terminal report or next requirement.
pub(crate) fn expect_terminal(
    step: Result<BridgeTaskStep, BridgeError>,
) -> Result<BridgeReport, BridgeError> {
    match step? {
        BridgeTaskStep::Terminal(report) => Ok(report),
        BridgeTaskStep::NextTask(_) => Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Resolve,
            false,
            "unexpected task requirement after a terminal bridge step",
        )),
    }
}

// ---- Local secp256k1 ECDSA verification (no OpenSSL dependency) ----

#[derive(Clone, Copy, PartialEq, Eq)]
struct U256([u64; 4]); // little-endian limbs

impl U256 {
    fn zero() -> Self {
        Self([0; 4])
    }
    fn one() -> Self {
        Self([1, 0, 0, 0])
    }
    fn from_be_bytes(bytes: &[u8; 32]) -> Self {
        let mut limbs = [0u64; 4];
        for index in 0..4 {
            let start = 24 - index * 8;
            limbs[index] = u64::from_be_bytes([
                bytes[start],
                bytes[start + 1],
                bytes[start + 2],
                bytes[start + 3],
                bytes[start + 4],
                bytes[start + 5],
                bytes[start + 6],
                bytes[start + 7],
            ]);
        }
        Self(limbs)
    }
    fn to_be_bytes(self) -> [u8; 32] {
        let mut out = [0u8; 32];
        for index in 0..4 {
            let start = 24 - index * 8;
            out[start..start + 8].copy_from_slice(&self.0[index].to_be_bytes());
        }
        out
    }
    fn is_zero(self) -> bool {
        self.0 == [0; 4]
    }
    fn bit(self, index: usize) -> bool {
        (self.0[index / 64] >> (index % 64)) & 1 == 1
    }
}

fn cmp_u256(a: U256, b: U256) -> std::cmp::Ordering {
    for index in (0..4).rev() {
        match a.0[index].cmp(&b.0[index]) {
            std::cmp::Ordering::Equal => continue,
            other => return other,
        }
    }
    std::cmp::Ordering::Equal
}

fn add_u256(a: U256, b: U256) -> (U256, u64) {
    let mut out = [0u64; 4];
    let mut carry = 0u128;
    for index in 0..4 {
        let sum = u128::from(a.0[index]) + u128::from(b.0[index]) + carry;
        out[index] = sum as u64;
        carry = sum >> 64;
    }
    (U256(out), carry as u64)
}

fn sub_u256(a: U256, b: U256) -> (U256, u64) {
    let mut out = [0u64; 4];
    let mut borrow = 0u128;
    for index in 0..4 {
        let lhs = u128::from(a.0[index]);
        let rhs = u128::from(b.0[index]) + borrow;
        if lhs >= rhs {
            out[index] = (lhs - rhs) as u64;
            borrow = 0;
        } else {
            out[index] = ((1u128 << 64) + lhs - rhs) as u64;
            borrow = 1;
        }
    }
    (U256(out), borrow as u64)
}

fn add_mod(a: U256, b: U256, modulus: U256) -> U256 {
    let (sum, carry) = add_u256(a, b);
    if carry > 0 || cmp_u256(sum, modulus) != std::cmp::Ordering::Less {
        sub_u256(sum, modulus).0
    } else {
        sum
    }
}

fn sub_mod(a: U256, b: U256, modulus: U256) -> U256 {
    let (diff, borrow) = sub_u256(a, b);
    if borrow > 0 {
        add_u256(diff, modulus).0
    } else {
        diff
    }
}

fn mul_mod(a: U256, b: U256, modulus: U256) -> U256 {
    let mut prod = [0u64; 8];
    for i in 0..4 {
        let mut carry = 0u128;
        for j in 0..4 {
            let term = u128::from(a.0[i]) * u128::from(b.0[j]) + u128::from(prod[i + j]) + carry;
            prod[i + j] = term as u64;
            carry = term >> 64;
        }
        let mut index = i + 4;
        while carry != 0 && index < 8 {
            let sum = u128::from(prod[index]) + carry;
            prod[index] = sum as u64;
            carry = sum >> 64;
            index += 1;
        }
    }
    let mut rem = U256::zero();
    for bit in (0..512).rev() {
        let limb = prod[bit / 64];
        let incoming = (limb >> (bit % 64)) & 1;
        let mut shifted = [0u64; 4];
        let mut carry = incoming;
        for (index, slot) in shifted.iter_mut().enumerate() {
            *slot = (rem.0[index] << 1) | carry;
            carry = rem.0[index] >> 63;
        }
        let shifted = U256(shifted);
        rem = if carry > 0 || cmp_u256(shifted, modulus) != std::cmp::Ordering::Less {
            sub_u256(shifted, modulus).0
        } else {
            shifted
        };
    }
    rem
}

fn pow_mod(base: U256, exponent: U256, modulus: U256) -> U256 {
    let mut result = U256::one();
    let mut current = base;
    for bit in 0..256 {
        if exponent.bit(bit) {
            result = mul_mod(result, current, modulus);
        }
        current = mul_mod(current, current, modulus);
    }
    result
}

fn inv_mod(value: U256, modulus: U256) -> Option<U256> {
    if value.is_zero() {
        return None;
    }
    let two = U256([2, 0, 0, 0]);
    let exponent = sub_u256(modulus, two).0;
    Some(pow_mod(value, exponent, modulus))
}

fn field_p() -> U256 {
    let mut bytes = [0xffu8; 32];
    bytes[27] = 0xfe;
    bytes[30] = 0xfc;
    bytes[31] = 0x2f;
    U256::from_be_bytes(&bytes)
}

fn order_n() -> U256 {
    let bytes: [u8; 32] = [
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xfe, 0xba, 0xae, 0xdc, 0xe6, 0xaf, 0x48, 0xa0, 0x3b, 0xbf, 0xd2, 0x5e, 0x8c, 0xd0, 0x36,
        0x41, 0x41,
    ];
    U256::from_be_bytes(&bytes)
}

fn generator() -> (U256, U256) {
    let gx: [u8; 32] = [
        0x79, 0xbe, 0x66, 0x7e, 0xf9, 0xdc, 0xbb, 0xac, 0x55, 0xa0, 0x62, 0x95, 0xce, 0x87, 0x0b,
        0x07, 0x02, 0x9b, 0xfc, 0xdb, 0x2d, 0xce, 0x28, 0xd9, 0x59, 0xf2, 0x81, 0x5b, 0x16, 0xf8,
        0x17, 0x98,
    ];
    let gy: [u8; 32] = [
        0x48, 0x3a, 0xda, 0x77, 0x26, 0xa3, 0xc4, 0x65, 0x5d, 0xa4, 0xfb, 0xfc, 0x0e, 0x11, 0x08,
        0xa8, 0xfd, 0x17, 0xb4, 0x48, 0xa6, 0x85, 0x54, 0x19, 0x9c, 0x47, 0xd0, 0x8f, 0xfb, 0x10,
        0xd4, 0xb8,
    ];
    (U256::from_be_bytes(&gx), U256::from_be_bytes(&gy))
}

#[derive(Clone, Copy)]
struct JacPoint {
    x: U256,
    y: U256,
    z: U256,
}

impl JacPoint {
    fn infinity() -> Self {
        Self {
            x: U256::zero(),
            y: U256::one(),
            z: U256::zero(),
        }
    }
    fn is_infinity(self) -> bool {
        self.z.is_zero()
    }
}

fn point_double(p: JacPoint, modulus: U256) -> JacPoint {
    if p.is_infinity() || p.y.is_zero() {
        return JacPoint::infinity();
    }
    let a = mul_mod(p.x, p.x, modulus);
    let b = mul_mod(p.y, p.y, modulus);
    let c = mul_mod(b, b, modulus);
    let x_plus_b = add_mod(p.x, b, modulus);
    let d_raw = mul_mod(x_plus_b, x_plus_b, modulus);
    let d = {
        let t = sub_mod(d_raw, a, modulus);
        let t = sub_mod(t, c, modulus);
        add_mod(t, t, modulus)
    };
    let e = {
        let two_a = add_mod(a, a, modulus);
        add_mod(two_a, a, modulus)
    };
    let f = mul_mod(e, e, modulus);
    let two_d = add_mod(d, d, modulus);
    let x3 = sub_mod(f, two_d, modulus);
    let c2 = add_mod(c, c, modulus);
    let c4 = add_mod(c2, c2, modulus);
    let c8 = add_mod(c4, c4, modulus);
    let d_minus_x3 = sub_mod(d, x3, modulus);
    let y3 = sub_mod(mul_mod(e, d_minus_x3, modulus), c8, modulus);
    let yz = mul_mod(p.y, p.z, modulus);
    let z3 = add_mod(yz, yz, modulus);
    JacPoint {
        x: x3,
        y: y3,
        z: z3,
    }
}

fn point_add(p: JacPoint, q: JacPoint, modulus: U256) -> JacPoint {
    if p.is_infinity() {
        return q;
    }
    if q.is_infinity() {
        return p;
    }
    let z1z1 = mul_mod(p.z, p.z, modulus);
    let z2z2 = mul_mod(q.z, q.z, modulus);
    let u1 = mul_mod(p.x, z2z2, modulus);
    let u2 = mul_mod(q.x, z1z1, modulus);
    let s1 = mul_mod(mul_mod(p.y, q.z, modulus), z2z2, modulus);
    let s2 = mul_mod(mul_mod(q.y, p.z, modulus), z1z1, modulus);
    if u1 == u2 {
        if s1 == s2 {
            return point_double(p, modulus);
        }
        return JacPoint::infinity();
    }
    let h = sub_mod(u2, u1, modulus);
    let h2 = add_mod(h, h, modulus);
    let i = mul_mod(h2, h2, modulus);
    let j = mul_mod(h, i, modulus);
    let r = {
        let diff = sub_mod(s2, s1, modulus);
        add_mod(diff, diff, modulus)
    };
    let v = mul_mod(u1, i, modulus);
    let r2 = mul_mod(r, r, modulus);
    let two_v = add_mod(v, v, modulus);
    let x3 = sub_mod(sub_mod(r2, j, modulus), two_v, modulus);
    let s1j = mul_mod(s1, j, modulus);
    let two_s1j = add_mod(s1j, s1j, modulus);
    let y3 = sub_mod(
        mul_mod(r, sub_mod(v, x3, modulus), modulus),
        two_s1j,
        modulus,
    );
    let z1z2 = mul_mod(p.z, q.z, modulus);
    let hz = mul_mod(h, z1z2, modulus);
    JacPoint {
        x: x3,
        y: y3,
        z: add_mod(hz, hz, modulus),
    }
}

fn point_mul(scalar: U256, point: JacPoint, modulus: U256) -> JacPoint {
    let mut acc = JacPoint::infinity();
    for bit in (0..256).rev() {
        acc = point_double(acc, modulus);
        if scalar.bit(bit) {
            acc = point_add(acc, point, modulus);
        }
    }
    acc
}

fn to_affine(point: JacPoint, modulus: U256) -> Option<(U256, U256)> {
    if point.is_infinity() {
        return None;
    }
    let zinv = inv_mod(point.z, modulus)?;
    let zinv2 = mul_mod(zinv, zinv, modulus);
    let zinv3 = mul_mod(zinv2, zinv, modulus);
    Some((
        mul_mod(point.x, zinv2, modulus),
        mul_mod(point.y, zinv3, modulus),
    ))
}

fn point_from_bytes(x: U256, y: U256, modulus: U256) -> Option<JacPoint> {
    if cmp_u256(x, modulus) != std::cmp::Ordering::Less
        || cmp_u256(y, modulus) != std::cmp::Ordering::Less
    {
        return None;
    }
    let lhs = mul_mod(y, y, modulus);
    let x3 = mul_mod(mul_mod(x, x, modulus), x, modulus);
    let rhs = add_mod(x3, U256([7, 0, 0, 0]), modulus);
    if lhs != rhs {
        return None;
    }
    Some(JacPoint {
        x,
        y,
        z: U256::one(),
    })
}

/// Verify an EVM ECDSA signature over the transaction signing digest, check
/// the signer public key matches the expected address, and reject high-S or
/// non-canonical signatures. Pure local verification, zero network.
pub(crate) fn verify_evm_signature(
    expected_public_key: &EvmPublicKey,
    expected_address: &uniclaviger_data::bridge::EvmAddress,
    digest: &uniclaviger_data::write::MessageDigest,
    signature: &EvmSignature,
) -> Result<(), BridgeError> {
    let invalid = || {
        bridge_error(
            BridgeErrorCode::InvalidSignature,
            BridgeStage::Sign,
            false,
            "discard the invalid EVM signature; zero broadcast and re-simulate",
        )
    };
    let p = field_p();
    let n = order_n();
    let pub_bytes = expected_public_key.bytes();
    let hash = uniclaviger_evm::keccak256(&pub_bytes);
    let derived = uniclaviger_data::bridge::EvmAddress::from_bytes(
        hash[12..32].try_into().map_err(|_| invalid())?,
    )
    .map_err(|_| invalid())?;
    if derived != *expected_address {
        return Err(invalid());
    }
    let gx = U256::from_be_bytes(pub_bytes[..32].try_into().map_err(|_| invalid())?);
    let gy = U256::from_be_bytes(pub_bytes[32..64].try_into().map_err(|_| invalid())?);
    let public = point_from_bytes(gx, gy, p).ok_or_else(invalid)?;
    let r = U256::from_be_bytes(&signature.r());
    let s = U256::from_be_bytes(&signature.s());
    if r.is_zero() || s.is_zero() || cmp_u256(r, n) != std::cmp::Ordering::Less {
        return Err(invalid());
    }
    if cmp_u256(s, n) != std::cmp::Ordering::Less {
        return Err(invalid());
    }
    let half_n = {
        let mut limbs = n.0;
        let mut carry = 0u64;
        for index in (0..4).rev() {
            let next = limbs[index] << 63;
            limbs[index] = (limbs[index] >> 1) | carry;
            carry = next;
        }
        U256(limbs)
    };
    if cmp_u256(s, half_n) == std::cmp::Ordering::Greater {
        return Err(invalid());
    }
    let z = U256::from_be_bytes(&digest.bytes());
    let w = inv_mod(s, n).ok_or_else(invalid)?;
    let u1 = mul_mod(z, w, n);
    let u2 = mul_mod(r, w, n);
    let g = {
        let (gx, gy) = generator();
        JacPoint {
            x: gx,
            y: gy,
            z: U256::one(),
        }
    };
    let result = point_add(point_mul(u1, g, p), point_mul(u2, public, p), p);
    let Some((x, _y)) = to_affine(result, p) else {
        return Err(invalid());
    };
    let x_reduced = if cmp_u256(x, n) != std::cmp::Ordering::Less {
        sub_u256(x, n).0
    } else {
        x
    };
    if x_reduced != r {
        return Err(invalid());
    }
    let _ = signature.v();
    Ok(())
}

/// One bridge Host command entry. Parsed input is already syntax-checked.
pub fn run_bridge_command(
    parsed: &uniclaviger_terminal::ParsedBridgeCommand,
    deps: &mut BridgeDependencies<'_>,
) -> BridgeReport {
    run_command(parsed, deps)
}

fn run_command(
    parsed: &uniclaviger_terminal::ParsedBridgeCommand,
    deps: &mut BridgeDependencies<'_>,
) -> BridgeReport {
    let runtime = RuntimeNow::new(deps.clock);
    let now = runtime.now();
    let result = match parsed.input() {
        uniclaviger_terminal::BridgeCommandInput::Routes { .. }
        | uniclaviger_terminal::BridgeCommandInput::Quote { .. }
        | uniclaviger_terminal::BridgeCommandInput::Prepare { .. }
        | uniclaviger_terminal::BridgeCommandInput::Status { .. }
        | uniclaviger_terminal::BridgeCommandInput::Resume { .. }
        | uniclaviger_terminal::BridgeCommandInput::Reattest { .. } => {
            bridge_read::run_read(parsed, deps, now)
        }
        uniclaviger_terminal::BridgeCommandInput::Approve { .. }
        | uniclaviger_terminal::BridgeCommandInput::Burn { .. }
        | uniclaviger_terminal::BridgeCommandInput::Receive { .. } => {
            bridge_write::run_write(parsed, deps, now)
        }
    };
    result.unwrap_or_else(|error| {
        let command = parsed.command();
        let observed = runtime.now();
        let mut parts = ReportParts::new(
            command,
            BridgeStepResult::Failed,
            SubmittedState::False,
            BridgeTransferStatus::Failed,
            if observed.as_millis() > 0 {
                observed
            } else {
                now
            },
        );
        parts.error = Some(error);
        parts.next_step = Some(BridgeNextStep::FixInput);
        seal_report(parts).unwrap_or_else(|_| {
            // Last-resort fixed report; should be unreachable with valid timestamps.
            let ts = if observed.as_millis() > 0 {
                observed
            } else {
                Timestamp::from_millis(1)
            };
            seal_report(ReportParts::new(
                command,
                BridgeStepResult::Failed,
                SubmittedState::False,
                BridgeTransferStatus::Failed,
                ts,
            ))
            .expect("minimal bridge report is valid")
        })
    })
}

/// Project one sealed report through the terminal plugin and derive the exit
/// code from the same report. Output mode comes from the parsed command.
pub fn project_bridge_outcome(
    report: BridgeReport,
    mode: OutputMode,
) -> Result<BridgeHostOutcome, BridgeError> {
    let rendered = match uniclaviger_terminal::BridgeReportProjectionTask::run(&report, mode) {
        ProcessResult::Completed(output) => output,
        ProcessResult::Refused(_) => {
            return Err(bridge_error(
                BridgeErrorCode::InvalidInput,
                BridgeStage::Project,
                false,
                "output withheld because sensitive material was detected",
            ));
        }
        ProcessResult::Unavailable(_) | ProcessResult::Failed(_) => {
            return Err(bridge_error(
                BridgeErrorCode::InvalidInput,
                BridgeStage::Project,
                false,
                "bridge report projection failed",
            ));
        }
    };
    let exit_code = uniclaviger_terminal::bridge_report_exit_code(&report);
    Ok(BridgeHostOutcome {
        report,
        rendered,
        exit_code,
    })
}

#[cfg(test)]
mod tests {
    use super::{HostSolanaRetry, retry_solana_outcome};
    use uniclaviger_tx_submit::TxSubmitResultClass;

    #[test]
    fn host_solana_retry_table_classifies_every_result_class() {
        for class in [
            TxSubmitResultClass::RateLimited,
            TxSubmitResultClass::ServerError,
            TxSubmitResultClass::TimedOut,
            TxSubmitResultClass::ConnectionFailed,
            TxSubmitResultClass::ConnectionReset,
        ] {
            assert_eq!(
                retry_solana_outcome(class),
                HostSolanaRetry::RetrySameEndpoint,
                "{class:?}"
            );
            assert!(retry_solana_outcome(class).retries(), "{class:?}");
        }
        for class in [
            TxSubmitResultClass::Complete,
            TxSubmitResultClass::UnsupportedNetwork,
            TxSubmitResultClass::Refused,
            TxSubmitResultClass::Malformed,
            TxSubmitResultClass::Failed,
        ] {
            assert_eq!(
                retry_solana_outcome(class),
                HostSolanaRetry::Stop,
                "{class:?}"
            );
            assert!(!retry_solana_outcome(class).retries(), "{class:?}");
        }
    }
}
