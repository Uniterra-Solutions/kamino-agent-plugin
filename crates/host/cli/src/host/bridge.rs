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

use uniclaviger_cctp::{
    CctpErrorCode, CctpUsdcAllowance, IrisAllowanceOutcome, IrisAttestationOutcome,
    IrisAttestationRequest, IrisAttestationResultClass, IrisFeeOutcome, ReadAttestationTask,
    ReadFastAllowanceTask, ReadFeesTask,
};
use uniclaviger_component_bridge_transfer::{BridgeTaskStep, BridgeTransferTask};
use uniclaviger_data::bridge::*;
use uniclaviger_data::contracts::{OutputMode, ProcessResult};
use uniclaviger_data::shapes::{SafeError, Timestamp};
use uniclaviger_data::signer::{
    SignMessageRequestV2, SignedMessageV2,
    SignerAllocateEventAccountRequest, SignerEventAccountAllocation, SignerEventAccountRetirement,
    SignerEventAccountSignature, SignerKeySlot, SignerRetireEventAccountRequest,
    SignerSignEventAccountRequest, SignerSlotIdentity,
};
use uniclaviger_evm::{
    EstimateGasOutcome, EvmError, EvmErrorDetail, EvmOutcome, EvmResultClass, ReadAllowanceOutcome,
    ReadFeeQuoteOutcome, ReadNonceOutcome, ReadReceiptOutcome, SubmitRawOutcome, SubmitRawTask,
    VerifyNetworkOutcome,
};
use uniclaviger_signer_client::{SignerClient, SignerClientError};
use uniclaviger_store::{LegacyCleanupPermission, LocalStore};
use uniclaviger_tx_submit::{
    QuoteFeeOutcome, QuoteRentOutcome, ReadBlockhashOutcome, SendFrozenOutcome, SendOutcome,
    SimulationDiagnostic, TxSubmitError, TxSubmitOutcome, TxSubmitResultClass,
};

#[path = "bridge_read.rs"]
mod bridge_read;
#[path = "bridge_write.rs"]
mod bridge_write;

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

fn signer_unavailable() -> BridgeError {
    bridge_error(
        BridgeErrorCode::SignerUnavailable,
        BridgeStage::Sign,
        false,
        "start the independent signer host and expose its sign socket",
    )
}

/// Production signer port implemented directly on the signer socket client;
/// there is no forwarding-only wrapper type or duplicate identity/slot map.
impl BridgeSignerPort for SignerClient {
    fn slot_identity(&mut self, slot: SignerKeySlot) -> Result<SignerSlotIdentity, BridgeError> {
        self.get_slot_identity(slot).map_err(signer_error)
    }

    fn sign_message_v2(
        &mut self,
        request: &SignMessageRequestV2,
    ) -> Result<SignedMessageV2, BridgeError> {
        SignerClient::sign_message_v2(self, request).map_err(signer_error)
    }

    fn allocate_event_account(
        &mut self,
        request: &SignerAllocateEventAccountRequest,
    ) -> Result<SignerEventAccountAllocation, BridgeError> {
        SignerClient::allocate_event_account(self, request).map_err(signer_error)
    }

    fn sign_event_account_digest(
        &mut self,
        request: &SignerSignEventAccountRequest,
    ) -> Result<SignerEventAccountSignature, BridgeError> {
        SignerClient::sign_event_account_digest(self, request).map_err(signer_error)
    }

    fn retire_event_account(
        &mut self,
        request: &SignerRetireEventAccountRequest,
    ) -> Result<SignerEventAccountRetirement, BridgeError> {
        SignerClient::retire_event_account(self, request).map_err(signer_error)
    }
}

/// Explicit unavailable signer port used when no execute command or no signer
/// socket is selected; every call fails closed without contacting a socket.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UnavailableSignerPort;

impl UnavailableSignerPort {
    pub fn new() -> Self {
        Self
    }
}

impl BridgeSignerPort for UnavailableSignerPort {
    fn slot_identity(&mut self, _slot: SignerKeySlot) -> Result<SignerSlotIdentity, BridgeError> {
        Err(signer_unavailable())
    }

    fn sign_message_v2(
        &mut self,
        _request: &SignMessageRequestV2,
    ) -> Result<SignedMessageV2, BridgeError> {
        Err(signer_unavailable())
    }

    fn allocate_event_account(
        &mut self,
        _request: &SignerAllocateEventAccountRequest,
    ) -> Result<SignerEventAccountAllocation, BridgeError> {
        Err(signer_unavailable())
    }

    fn sign_event_account_digest(
        &mut self,
        _request: &SignerSignEventAccountRequest,
    ) -> Result<SignerEventAccountSignature, BridgeError> {
        Err(signer_unavailable())
    }

    fn retire_event_account(
        &mut self,
        _request: &SignerRetireEventAccountRequest,
    ) -> Result<SignerEventAccountRetirement, BridgeError> {
        Err(signer_unavailable())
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

    fn schedule(&self) -> BridgeRuntimeSchedule {
        BridgeRuntimeSchedule {
            retry_policy: self.retry_policy,
            status_poll: BridgeStatusPollSchedule {
                max_attempts: self.status_max_attempts,
                interval: self.status_poll_interval,
            },
            iris_wait: BridgeIrisWaitSchedule {
                max_wait_ms: self.iris_max_wait_ms,
                interval: self.iris_poll_interval,
            },
        }
    }
}

/// Runtime-only status polling table: bounded attempts and interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BridgeStatusPollSchedule {
    max_attempts: usize,
    interval: Duration,
}

/// Runtime-only Iris wait table: bounded wait deadline and poll interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BridgeIrisWaitSchedule {
    max_wait_ms: i64,
    interval: Duration,
}

/// Runtime-only retry/backoff and polling schedule. Every attempt count,
/// interval and deadline is derived here from `BridgeRunConfig`; no task
/// machine state or plugin outcome carries scheduling fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BridgeRuntimeSchedule {
    retry_policy: HostRetryPolicy,
    status_poll: BridgeStatusPollSchedule,
    iris_wait: BridgeIrisWaitSchedule,
}

impl BridgeRuntimeSchedule {
    fn retry_delay(&self, retry_index: usize) -> Duration {
        let shift = u32::try_from(retry_index.min(31)).unwrap_or(31);
        let multiplier = 1u32.checked_shl(shift).unwrap_or(u32::MAX);
        self.retry_policy
            .initial_backoff()
            .checked_mul(multiplier)
            .unwrap_or_else(|| self.retry_policy.max_backoff())
            .min(self.retry_policy.max_backoff())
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
/// Shared view over the typed EVM outcome shapes so the Host retry table and
/// diagnostics consume only the owner-declared class, error and detail.
pub(crate) trait EvmOutcomeInfo {
    fn evm_result_class(&self) -> EvmResultClass;
    fn evm_error(&self) -> Option<EvmError>;
    fn evm_error_detail(&self) -> Option<&EvmErrorDetail>;
}

impl<T> EvmOutcomeInfo for EvmOutcome<T> {
    fn evm_result_class(&self) -> EvmResultClass {
        self.result_class
    }

    fn evm_error(&self) -> Option<EvmError> {
        self.error
    }

    fn evm_error_detail(&self) -> Option<&EvmErrorDetail> {
        self.error_detail.as_ref()
    }
}

macro_rules! evm_outcome_info_impl {
    ($outcome:ident, $success:ty) => {
        impl EvmOutcomeInfo for $outcome {
            fn evm_result_class(&self) -> EvmResultClass {
                self.result_class
            }

            fn evm_error(&self) -> Option<EvmError> {
                self.error
            }

            fn evm_error_detail(&self) -> Option<&EvmErrorDetail> {
                self.error_detail.as_ref()
            }
        }

        impl EvmResultOutcome for $outcome {
            type Output = $success;

            fn into_evm_result(self) -> Result<$success, EvmError> {
                self.into_result()
            }
        }
    };
}

/// Resolve one typed EVM outcome into its result or original error.
pub(crate) trait EvmResultOutcome {
    type Output;
    fn into_evm_result(self) -> Result<Self::Output, EvmError>;
}

impl<T> EvmResultOutcome for EvmOutcome<T> {
    type Output = T;

    fn into_evm_result(self) -> Result<T, EvmError> {
        self.into_result()
    }
}

evm_outcome_info_impl!(VerifyNetworkOutcome, u64);
evm_outcome_info_impl!(ReadNonceOutcome, u64);
evm_outcome_info_impl!(ReadFeeQuoteOutcome, uniclaviger_evm::EvmFeeQuote);
evm_outcome_info_impl!(EstimateGasOutcome, u64);
evm_outcome_info_impl!(ReadAllowanceOutcome, uniclaviger_evm::AllowanceObservation);
evm_outcome_info_impl!(ReadReceiptOutcome, uniclaviger_evm::EvmReceipt);
evm_outcome_info_impl!(SubmitRawOutcome, uniclaviger_data::bridge::EvmTransactionHash);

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

/// Explicit Host permission for a locked durable record read to perform
/// best-effort cleanup of a legacy signed-transaction fact. The store never
/// decides cleanup on its own; the Host grants it here and the store performs
/// any rewrite inside the same record lock critical section.
pub(crate) fn legacy_record_cleanup_permission() -> LegacyCleanupPermission {
    LegacyCleanupPermission::Permitted
}

/// Single Host runtime retry loop shared by bridge EVM, Solana and Iris reads.
/// Retry classification belongs to the Host retry tables; every attempt
/// re-dispatches the same request on the same endpoint with the configured
/// bounded backoff and the final typed outcome is returned unchanged.
pub(crate) fn schedule_retry<T>(
    config: &BridgeRunConfig,
    sleeper: &dyn HostSleeper,
    mut call: impl FnMut() -> T,
    retry: impl Fn(&T) -> bool,
) -> T {
    let schedule = config.schedule();
    let max_attempts = schedule.retry_policy.max_attempts();
    let mut attempt = 1usize;
    loop {
        let outcome = call();
        if !retry(&outcome) || attempt >= max_attempts {
            return outcome;
        }
        sleeper.sleep(schedule.retry_delay(attempt - 1));
        attempt += 1;
    }
}

/// Single Host runtime status polling loop driven by the runtime polling table.
/// Returns the first settled observation, or `None` when the pending attempt
/// budget is exhausted.
pub(crate) fn poll_with_schedule<T>(
    config: &BridgeRunConfig,
    sleeper: &dyn HostSleeper,
    mut poll: impl FnMut() -> T,
    pending: impl Fn(&T) -> bool,
) -> Option<T> {
    let schedule = config.schedule();
    let max_attempts = schedule.status_poll.max_attempts;
    let mut attempts = 0usize;
    loop {
        let observation = poll();
        if !pending(&observation) {
            return Some(observation);
        }
        attempts += 1;
        if attempts >= max_attempts {
            return None;
        }
        sleeper.sleep(schedule.status_poll.interval);
    }
}

/// Bridge EVM read retry through the single runtime scheduler.
pub(crate) fn retry_evm<O: EvmOutcomeInfo>(
    deps: &BridgeDependencies<'_>,
    call: impl FnMut() -> O,
) -> O {
    schedule_retry(&deps.config, deps.sleeper, call, |outcome| {
        retry_evm_outcome(outcome.evm_result_class()).retries()
    })
}

pub(crate) trait SolanaOutcomeClass {
    fn result_class(&self) -> TxSubmitResultClass;
}

impl<T> SolanaOutcomeClass for TxSubmitOutcome<T> {
    fn result_class(&self) -> TxSubmitResultClass {
        self.result_class
    }
}

impl SolanaOutcomeClass for ReadBlockhashOutcome {
    fn result_class(&self) -> TxSubmitResultClass {
        self.result_class
    }
}

impl SolanaOutcomeClass for QuoteFeeOutcome {
    fn result_class(&self) -> TxSubmitResultClass {
        self.result_class
    }
}

impl SolanaOutcomeClass for QuoteRentOutcome {
    fn result_class(&self) -> TxSubmitResultClass {
        self.result_class
    }
}

/// Bridge Solana read retry through the single runtime scheduler.
pub(crate) fn retry_solana<O: SolanaOutcomeClass>(
    deps: &BridgeDependencies<'_>,
    call: impl FnMut() -> O,
) -> O {
    schedule_retry(&deps.config, deps.sleeper, call, |outcome| {
        retry_solana_outcome(outcome.result_class()).retries()
    })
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

/// Build the single profile-bound SubmitRaw operation over the selected
/// EVM endpoint and transport; endpoint/profile binding stays in the adapter.
pub(crate) fn submit_raw_task<'a>(
    deps: &'a BridgeDependencies<'_>,
    chain: BridgeChain,
) -> Result<SubmitRawTask<'a>, BridgeError> {
    let profile =
        uniclaviger_evm::EvmProfile::select(chain).map_err(|error| evm_error(error, BridgeStage::Resolve))?;
    let endpoint = deps.endpoints.evm(chain)?.clone();
    let transport: &'a dyn uniclaviger_evm::EvmRpcTransport = match chain {
        BridgeChain::EthereumMainnet => deps.ethereum_transport,
        BridgeChain::ArbitrumOne => deps.arbitrum_transport,
        BridgeChain::SolanaMainnetBeta => {
            return Err(bridge_error(
                BridgeErrorCode::UnsupportedRoute,
                BridgeStage::Resolve,
                false,
                "select an approved EVM profile",
            ));
        }
    };
    SubmitRawTask::new(transport, profile, endpoint)
        .map_err(|error| evm_error(error, BridgeStage::Resolve))
}

/// One Iris attestation read through the single Host runtime entry point.
/// Every Iris task invocation lives in these helpers; callers never construct
/// an Iris task or implement a wait decision themselves.
fn iris_read_fees(deps: &BridgeDependencies<'_>, route: BridgeRoute) -> IrisFeeOutcome {
    ReadFeesTask::new(deps.iris_transport, deps.endpoints.iris().clone()).run(route)
}

fn iris_read_fast_allowance(deps: &BridgeDependencies<'_>) -> IrisAllowanceOutcome {
    ReadFastAllowanceTask::new(deps.iris_transport, deps.endpoints.iris().clone()).run()
}

fn iris_read_attestation(
    deps: &BridgeDependencies<'_>,
    request: &IrisAttestationRequest,
    observed_at: Timestamp,
    observed_block: Option<u64>,
) -> IrisAttestationOutcome {
    ReadAttestationTask::new(deps.iris_transport, deps.endpoints.iris().clone()).run(
        request,
        observed_at,
        observed_block,
    )
}

/// Runtime-only Iris fee and Fast-allowance gathering with the Host retry
/// policy. The plugin tasks answer only typed outcome classes.
pub(crate) fn iris_fee_facts(
    deps: &BridgeDependencies<'_>,
    route: BridgeRoute,
    mode: BridgeMode,
) -> (Fact<uniclaviger_cctp::CctpFeeBps>, Fact<CctpUsdcAllowance>) {
    let schedule = schedule_retry(
        &deps.config,
        deps.sleeper,
        || iris_read_fees(deps, route),
        |outcome| outcome.schedule.is_none(),
    );
    let fee_bps = match schedule.schedule {
        Some(entry) => Fact::Known(if mode == BridgeMode::Fast {
            entry.fast_fee_bps
        } else {
            entry.standard_fee_bps
        }),
        None => Fact::Unknown(schedule.reason.unwrap_or_else(|| {
            bridge_read::unknown_reason(
                UnknownReasonCode::SourceUnavailable,
                "Iris fee schedule is unavailable",
            )
        })),
    };
    let allowance = if mode == BridgeMode::Fast {
        let outcome = schedule_retry(
            &deps.config,
            deps.sleeper,
            || iris_read_fast_allowance(deps),
            |outcome| outcome.allowance.is_none(),
        );
        match outcome.allowance {
            Some(value) => Fact::Known(value),
            None => Fact::Unknown(outcome.reason.unwrap_or_else(|| {
                bridge_read::unknown_reason(
                    UnknownReasonCode::SourceUnavailable,
                    "Iris Fast allowance is unavailable",
                )
            })),
        }
    } else {
        Fact::Unknown(bridge_read::unknown_reason(
            UnknownReasonCode::NotApplicable,
            "Standard mode does not use the Fast allowance",
        ))
    };
    (fee_bps, allowance)
}

/// Result of one Host-owned bounded Iris attestation wait.
pub(crate) struct IrisAttestationQuery {
    pub(crate) outcome: IrisAttestationOutcome,
    pub(crate) observed_at: Timestamp,
    pub(crate) rebound_message_id: Option<MessageId>,
}

/// Synthetic unavailable outcome used only when the recorded source identity
/// cannot be expressed for Iris; it never fabricates a proof or progress.
pub(crate) fn iris_unavailable_attestation(
    message_id: MessageId,
    now: Timestamp,
) -> IrisAttestationOutcome {
    let reason = bridge_read::unknown_reason(
        UnknownReasonCode::UnsupportedFormat,
        "source transaction identity cannot be queried on Iris",
    );
    let attestation = IrisAttestation::new(
        message_id,
        IrisAttestationStatus::Unavailable,
        None,
        now,
        Some(reason.clone()),
    )
    .ok();
    IrisAttestationOutcome {
        terminal: uniclaviger_cctp::read_attestation_flow::State::Unavailable,
        result_class: IrisAttestationResultClass::Unavailable,
        attestation,
        error_code: Some(CctpErrorCode::InvalidInput),
        reason: Some(reason),
        retry_after_seconds: None,
        message_id: Some(message_id),
        raw_message: None,
        reattest_allowed: false,
        no_reburn: false,
        preserve_progress: false,
        next_action: None,
        diagnostic: None,
    }
}

/// The single Host Iris attestation read-and-wait loop. The default
/// 300,000 ms / 5 s Iris wait lives only in runtime `BridgeRunConfig` and is
/// independent of the 300,000 ms execution-authorization TTL and the step
/// status 3 attempts / 500 ms polling table. Both status/resume/reattest and
/// receive call this one function; no machine state carries scheduling.
pub(crate) fn query_iris_attestation_with_wait(
    deps: &BridgeDependencies<'_>,
    request: IrisAttestationRequest,
    observed_block: Option<u64>,
    start: Timestamp,
    allow_fallback: bool,
    accept_fallback: impl Fn(&IrisAttestationOutcome) -> bool,
) -> IrisAttestationQuery {
    let schedule = deps.config.schedule();
    let runtime = RuntimeNow::new(deps.clock);
    let mut observed_now = runtime.now().max(start);
    loop {
        let effective_now = observed_now;
        let mut outcome = iris_read_attestation(deps, &request, effective_now, observed_block);
        let mut rebound_message_id = None;
        if allow_fallback
            && outcome.result_class == IrisAttestationResultClass::Refused
            && outcome.error_code == Some(CctpErrorCode::MessageMismatch)
        {
            let fallback = IrisAttestationRequest {
                source_domain: request.source_domain,
                transaction_hash: request.transaction_hash.clone(),
                expected_message_id: None,
            };
            let candidate =
                iris_read_attestation(deps, &fallback, effective_now, observed_block);
            if accept_fallback(&candidate) {
                if candidate.result_class != IrisAttestationResultClass::Pending {
                    rebound_message_id = candidate.message_id;
                }
                outcome = candidate;
            }
        }
        let last = IrisAttestationQuery {
            outcome,
            observed_at: effective_now,
            rebound_message_id,
        };
        let pending = matches!(
            last.outcome.result_class,
            IrisAttestationResultClass::Pending | IrisAttestationResultClass::RateLimited
        );
        let waited = effective_now.as_millis().saturating_sub(start.as_millis());
        if !pending
            || waited >= schedule.iris_wait.max_wait_ms
            || schedule.iris_wait.max_wait_ms <= 0
        {
            return last;
        }
        deps.sleeper.sleep(schedule.iris_wait.interval);
        let after = runtime.now();
        if after.as_millis() <= effective_now.as_millis() {
            return last;
        }
        observed_now = after.max(start);
    }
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

pub(crate) fn bridge_evm_diagnostics<O: EvmOutcomeInfo + ?Sized>(
    outcome: &O,
) -> Option<BridgeSimulationDiagnostics> {
    use BridgeSimulationDiagnosticCategory as C;
    let result_class = outcome.evm_result_class();
    if result_class == EvmResultClass::Complete {
        return None;
    }
    let detail = outcome.evm_error_detail();
    let (category, fallback) = match result_class {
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
        .or(match outcome.evm_error() {
            Some(EvmError::JsonRpcError { code }) => Some(code),
            _ => None,
        });
    let http_status = detail
        .and_then(|value| value.http_status)
        .or(match outcome.evm_error() {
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
    outcome: &SendFrozenOutcome,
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
