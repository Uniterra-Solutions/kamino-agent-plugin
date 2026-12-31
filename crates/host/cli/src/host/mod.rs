//! Table-driven Host wiring for the read-only CLI.
//!
//! The Host owns the per-invocation identity, clock inlet, exclusive store
//! write authorization and lifecycle resource stack. It injects declared task
//! inputs by value and only advances through the declared `machine!` tables in
//! [`machine`]. Business decisions stay in the component task machines; every
//! branch here is classified as wiring (choosing the declared event or passing
//! values) or a lifecycle/contract guard documented beside the code.

pub mod bridge;
mod endpoint;
mod http;
mod lifecycle;
pub mod machine;
mod position;
mod position_io;
mod rpc;
mod tasks;
#[cfg(test)]
mod tests;

pub use lifecycle::HostLifecycle;
pub use position::{
    HostPositionSession, PositionHostOutcome, PositionHostRequest, PositionNonceSource,
    PositionPlannerPort,
};
pub use tasks::RealTaskRunner;

use machine::{host_command_flow, host_output_flow, host_query_flow};

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use uniclaviger_data::bridge::{
    BridgeMode, BridgeRecipient, BridgeRecipientAddress, BridgeRoute, BridgeTransferId,
    ChainAccountAddress, ChainAddress, EvmAddress, MessageId, UsdcAmount, UsdcFee,
};

use uniclaviger_component_position_reconcile::reconcile::ReconcileTask;
use uniclaviger_component_positions_query::query_task::{
    AccountEvidenceRequirement, FieldSupplementRequirement, FreezeTargetInput, FreezeTargetOutcome,
    FreezeTargetSession, FreezeTargetStart, QueryDispatch, QueryPlan, QueryReply, QueryStart,
    QueryTask, QueryTaskInput, QueryTaskOutcome, QueryTaskReport, SealReportInput,
    SealReportOutcome, SealReportSession, SealReportStart, SectionKind, SectionRequirement,
};
use uniclaviger_component_task_contract::contracts::*;
use uniclaviger_component_wallet_binding::binding_task::{
    BindingTaskInput, BindingTaskOutcome, BindingTaskReport, BindingTaskStart, UnbindBindingInput,
    UnbindBindingOutcome, UnbindBindingStart, ViewBindingInput, ViewBindingOutcome,
    ViewBindingStart,
};
use uniclaviger_component_wallet_binding::{
    ResolveWalletOutcome, ValidateAddressInput, ValidateAddressOutcome,
};
use uniclaviger_component_write_transaction::PositionExecutionAuthority;
use uniclaviger_data::contracts::*;
use uniclaviger_data::position::{PositionError, PositionStatus, PreviewRecord};
use uniclaviger_data::positions::{ContractVersions, FieldCatalog, MintDecimalsCatalog, SourceMap};
use uniclaviger_data::shapes::*;
use uniclaviger_data::signer::{SignMessageRequest, SignedMessage, SignerIdentity};
use uniclaviger_data::write::*;
use uniclaviger_solana_tx::AssembleRequest;
use uniclaviger_store::{
    LoadDecimalsOutcome, LoadDecimalsTask, LoadFieldCatalogOutcome, LoadFieldCatalogTask,
    LoadSourcesOutcome, LoadSourcesTask, LoadVersionsOutcome, LoadVersionsTask,
    PreviewSignatureStage, StoreReadOutcome, StoreTaskOutcome,
};
use uniclaviger_terminal as terminal;
use uniclaviger_terminal::{TerminalIo, WriteConfirmationAnswer, WriteConfirmationInputTask};
use uniclaviger_tx_submit::{SendOutcome, SignatureStatus};

/// Canonical KLend program id used for direct obligation scans.
pub const KLEND_PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
/// Default local configuration identity.
pub const DEFAULT_CONFIG_ID: &str = "default";
/// Default mainnet-beta RPC endpoint used when no explicit override is set.
/// A failure of this endpoint is reported as a gap and never replaced by a
/// different endpoint.
pub const DEFAULT_MAINNET_RPC_URL: &str = "https://api.mainnet-beta.solana.com";

/// Host-owned bounded retry and backoff policy for RPC dispatch.
///
/// Scheduling lives outside every `machine!` table; the policy only bounds how
/// many times a retryable RPC task result is re-dispatched and how long the
/// injected sleeper waits between attempts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostRetryPolicy {
    max_attempts: usize,
    initial_backoff: Duration,
    max_backoff: Duration,
}

impl HostRetryPolicy {
    pub fn standard() -> Self {
        Self::new(3, Duration::from_millis(100), Duration::from_secs(2))
    }

    pub fn new(max_attempts: usize, initial_backoff: Duration, max_backoff: Duration) -> Self {
        let max_backoff = max_backoff.max(initial_backoff);
        Self {
            max_attempts: max_attempts.max(1),
            initial_backoff,
            max_backoff,
        }
    }

    pub fn max_attempts(&self) -> usize {
        self.max_attempts
    }

    pub fn initial_backoff(&self) -> Duration {
        self.initial_backoff
    }

    pub fn max_backoff(&self) -> Duration {
        self.max_backoff
    }

    fn retry_delay(&self, retry_index: usize) -> Duration {
        let shift = u32::try_from(retry_index.min(31)).unwrap_or(31);
        let multiplier = 1u32.checked_shl(shift).unwrap_or(u32::MAX);
        self.initial_backoff
            .checked_mul(multiplier)
            .unwrap_or(self.max_backoff)
            .min(self.max_backoff)
    }
}

impl Default for HostRetryPolicy {
    fn default() -> Self {
        Self::standard()
    }
}

/// Injected sleeper used by the Host scheduler between retry attempts.
pub trait HostSleeper {
    fn sleep(&self, duration: Duration);
}

fn loaded_versions() -> ContractVersions {
    match LoadVersionsTask::load() {
        LoadVersionsOutcome::Versions(versions) => versions,
        other => panic!("embedded positions versions catalog must load: {other:?}"),
    }
}

fn loaded_field_catalog() -> FieldCatalog {
    match LoadFieldCatalogTask::load() {
        LoadFieldCatalogOutcome::Fields(fields) => fields,
        other => panic!("embedded positions field catalog must load: {other:?}"),
    }
}

fn loaded_source_map() -> SourceMap {
    match LoadSourcesTask::load() {
        LoadSourcesOutcome::Sources(sources) => sources,
        other => panic!("embedded positions source map must load: {other:?}"),
    }
}

fn loaded_mint_decimals() -> MintDecimalsCatalog {
    match LoadDecimalsTask::load() {
        LoadDecimalsOutcome::Decimals(decimals) => decimals,
        other => panic!("embedded positions decimals catalog must load: {other:?}"),
    }
}

/// Host configuration fixed for one invocation family.
///
/// The Host runtime owns all built-in endpoint defaults, candidate priority
/// (flag, then environment, then default) and endpoint URL format validation
/// for the Solana RPC, Portfolio and Metrics reads through the shared HTTP
/// adapter. Each plugin receives only one already-validated URL and transport;
/// a configured or default endpoint failure is a gap and never falls back to
/// another endpoint or another network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostConfig {
    page_version: PageVersion,
    field_catalog: FieldCatalog,
    source_map: SourceMap,
    query_plan: QueryPlan,
    pub(super) rpc_url: endpoint::EndpointSetting,
    pub(super) portfolio_url: endpoint::EndpointSetting,
    pub(super) metrics_url: endpoint::EndpointSetting,
    rpc_timeout: Duration,
    retry_policy: HostRetryPolicy,
    signer_socket: Option<SignerSocketPath>,
    write_confirmation_ttl: Duration,
    write_status_attempts: usize,
    write_resend_attempts: usize,
}

impl HostConfig {
    /// Standard configuration: full Positions page contract, all product
    /// sections, a direct account scan and the standard per-key-class field
    /// supplement plan. Endpoint overrides stay unset so Host built-in
    /// mainnet defaults apply.
    pub fn standard() -> Self {
        let versions = loaded_versions();
        Self {
            page_version: PageVersion::new(versions.page_version),
            field_catalog: loaded_field_catalog(),
            source_map: loaded_source_map(),
            query_plan: QueryPlan::all_sections(AccountId::new(KLEND_PROGRAM_ID)),
            rpc_url: endpoint::EndpointSetting::parse_rpc(DEFAULT_MAINNET_RPC_URL),
            portfolio_url: endpoint::EndpointSetting::parse_service(
                endpoint::DEFAULT_PORTFOLIO_URL,
            ),
            metrics_url: endpoint::EndpointSetting::parse_service(endpoint::DEFAULT_METRICS_URL),
            rpc_timeout: rpc::DEFAULT_RPC_TIMEOUT,
            retry_policy: HostRetryPolicy::standard(),
            signer_socket: None,
            write_confirmation_ttl: Duration::from_secs(300),
            write_status_attempts: 3,
            write_resend_attempts: 2,
        }
    }

    pub fn with_query_plan(mut self, query_plan: QueryPlan) -> Self {
        self.query_plan = query_plan;
        self
    }

    pub fn with_page_version(mut self, page_version: PageVersion) -> Self {
        self.page_version = page_version;
        self
    }

    /// Override the mainnet RPC endpoint. A blank value leaves the current
    /// endpoint (including the standard mainnet default) unchanged. The first
    /// non-blank invalid value is retained as a Host rejection and never falls
    /// back to a lower-priority endpoint.
    pub fn with_rpc_url(mut self, rpc_url: impl Into<String>) -> Self {
        let rpc_url = rpc_url.into();
        let trimmed = rpc_url.trim();
        if !trimmed.is_empty() {
            self.rpc_url = endpoint::EndpointSetting::parse_rpc(trimmed);
        }
        self
    }

    /// Override the portfolio API base URL. A blank value resets to the Host
    /// runtime built-in mainnet default; an invalid non-blank value is
    /// retained as a Host rejection without fallback.
    pub fn with_portfolio_url(mut self, url: impl Into<String>) -> Self {
        let url = url.into();
        let trimmed = url.trim();
        self.portfolio_url = if trimmed.is_empty() {
            endpoint::EndpointSetting::parse_service(endpoint::DEFAULT_PORTFOLIO_URL)
        } else {
            endpoint::EndpointSetting::parse_service(trimmed)
        };
        self
    }

    /// Override the metrics API base URL. A blank value resets to the Host
    /// runtime built-in mainnet default; an invalid non-blank value is
    /// retained as a Host rejection without fallback.
    pub fn with_metrics_url(mut self, url: impl Into<String>) -> Self {
        let url = url.into();
        let trimmed = url.trim();
        self.metrics_url = if trimmed.is_empty() {
            endpoint::EndpointSetting::parse_service(endpoint::DEFAULT_METRICS_URL)
        } else {
            endpoint::EndpointSetting::parse_service(trimmed)
        };
        self
    }

    /// Resolve the three read-only endpoint sources once in the Host runtime:
    /// first non-blank flag, then first non-blank environment candidate, then
    /// the standard built-in default. A rejected non-blank candidate is kept
    /// as a Host rejection and never falls back to a lower-priority source.
    #[allow(clippy::too_many_arguments)]
    pub fn with_cli_endpoint_candidates(
        mut self,
        rpc_flag: Option<&str>,
        rpc_env: Option<&str>,
        portfolio_flag: Option<&str>,
        portfolio_env: Option<&str>,
        metrics_flag: Option<&str>,
        metrics_env: Option<&str>,
    ) -> Self {
        if let Some(raw) = endpoint::choose_candidate(rpc_flag, rpc_env) {
            self.rpc_url = endpoint::EndpointSetting::parse_rpc(raw);
        }
        if let Some(raw) = endpoint::choose_candidate(portfolio_flag, portfolio_env) {
            self.portfolio_url = endpoint::EndpointSetting::parse_service(raw);
        }
        if let Some(raw) = endpoint::choose_candidate(metrics_flag, metrics_env) {
            self.metrics_url = endpoint::EndpointSetting::parse_service(raw);
        }
        self
    }

    pub fn with_rpc_timeout(mut self, timeout: Duration) -> Self {
        self.rpc_timeout = timeout;
        self
    }

    pub fn with_retry_policy(mut self, retry_policy: HostRetryPolicy) -> Self {
        self.retry_policy = retry_policy;
        self
    }

    /// Configure the Signer Host Unix sign socket. Only the socket path is
    /// retained; no key path, key bytes or secret input exists in the Host.
    pub fn with_signer_socket(mut self, signer_socket: SignerSocketPath) -> Self {
        self.signer_socket = Some(signer_socket);
        self
    }

    /// Maximum elapsed time between preview creation and confirmation.
    pub fn with_write_confirmation_ttl(mut self, ttl: Duration) -> Self {
        self.write_confirmation_ttl = ttl;
        self
    }

    /// Bounded status checks and same-bytes resend attempts for a signed
    /// transaction. Scheduling stays outside every state table.
    pub fn with_write_attempts(mut self, status_attempts: usize, resend_attempts: usize) -> Self {
        self.write_status_attempts = status_attempts.max(1);
        self.write_resend_attempts = resend_attempts;
        self
    }
}

impl Default for HostConfig {
    fn default() -> Self {
        Self::standard()
    }
}

/// Validate and construct the single immutable position RPC endpoint through
/// the Host runtime endpoint policy. The terminal grammar has already checked
/// option presence and syntax; the Host remains the sole acceptance owner.
pub fn resolve_position_rpc_endpoint(
    raw: &str,
) -> Result<uniclaviger_rpc::PositionReadEndpoint, &'static str> {
    endpoint::parse_position_endpoint(raw).map_err(|_| "invalid mainnet RPC endpoint")
}

/// Read-only CLI command. Binding and query commands are mutually exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostCommand {
    Bind,
    View,
    Unbind,
    Query,
}

/// One invocation request; binding and query never run together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRequest {
    pub request_id: RequestId,
    pub scope: Scope,
    pub command: HostCommand,
    pub mode: OutputMode,
}

/// Host-provided clock read: the single inlet for "now".
pub trait HostClock {
    fn now(&self) -> Timestamp;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SystemClock;

impl HostClock for SystemClock {
    fn now(&self) -> Timestamp {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or(0);
        Timestamp::from_millis(millis)
    }
}

/// CLI Host runtime `now` entry. Production constructs one through
/// [`RuntimeNow::system`]; every CLI runtime read goes through this single
/// entry. A logical event captures one [`Timestamp`] and passes it to all
/// consumers; injected test clocks still implement [`HostClock`] unchanged.
pub struct RuntimeNow<'a> {
    clock: &'a dyn HostClock,
}

impl<'a> RuntimeNow<'a> {
    pub fn new(clock: &'a dyn HostClock) -> Self {
        Self { clock }
    }

    pub fn system() -> RuntimeNow<'static> {
        RuntimeNow {
            clock: &SYSTEM_CLOCK,
        }
    }

    pub fn now(&self) -> Timestamp {
        self.clock.now()
    }

    pub fn request_id(&self) -> RequestId {
        RequestId(format!("req-{}", self.now().as_millis()))
    }

    /// Deterministic bridge source request identity for one transfer seed.
    /// The format and deterministic seed point are frozen.
    fn bridge_source_request_id(tag: &str, digest_seed: &str) -> RequestId {
        RequestId(format!(
            "req-bridge-{}-{}",
            tag,
            &Self::sha256_hex(&[tag, digest_seed])[..24]
        ))
    }

    /// Bridge step signer request identity; the original format is frozen.
    fn bridge_signer_request_id(digest_hex: &str, step: &str) -> RequestId {
        RequestId(format!("bridge-{}-{}", &digest_hex[..16], step))
    }

    /// Bridge Solana owner signer request identity for the same step digest.
    fn bridge_owner_request_id(digest_hex: &str, step: &str) -> RequestId {
        RequestId(format!("bridge-{}-{}-0", &digest_hex[..16], step))
    }

    /// Bridge Solana burn event-account request identity for the same step.
    fn bridge_event_request_id(digest_hex: &str, step: &str) -> RequestId {
        RequestId(format!("bridge-{}-{}-event", &digest_hex[..16], step))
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

    /// Length-prefixed SHA-256 used only by the CLI runtime resource-id
    /// constructors below.
    fn sha256_hex(parts: &[&str]) -> String {
        let mut hasher = Sha256::new();
        for part in parts {
            hasher.update((part.len() as u32).to_be_bytes());
            hasher.update(part.as_bytes());
        }
        Self::hex_bytes(&hasher.finalize())
    }

    fn chain_address_text(address: &ChainAddress) -> String {
        match address {
            ChainAddress::Evm(value) => value.as_str().to_string(),
            ChainAddress::Solana(value) => value.as_str().to_string(),
        }
    }

    fn recipient_text(recipient: &BridgeRecipient) -> String {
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

    /// Deterministic bridge transfer resource identity; the original seed
    /// fields and `bridge-<40 hex>` format are frozen.
    fn bridge_transfer_id(
        route: BridgeRoute,
        payer: &ChainAccountAddress,
        recipient: &BridgeRecipient,
        amount: UsdcAmount,
        mode: BridgeMode,
        fee_bound: UsdcFee,
    ) -> BridgeTransferId {
        let digest = Self::sha256_hex(&[
            "transfer",
            route.source().as_str(),
            route.destination().as_str(),
            payer.chain().as_str(),
            &Self::chain_address_text(payer.address()),
            recipient.chain().as_str(),
            &Self::recipient_text(recipient),
            &amount.base_units().to_string(),
            mode.as_str(),
            &fee_bound.base_units().to_string(),
        ]);
        BridgeTransferId::parse(&format!("bridge-{}", &digest[..40]))
            .expect("deterministic bridge transfer id is valid")
    }

    /// Deterministic approve transfer resource identity; the original seed
    /// fields and `approve-<40 hex>` format are frozen.
    fn approve_transfer_id(
        route: BridgeRoute,
        payer: &ChainAccountAddress,
        token: &EvmAddress,
        spender: &EvmAddress,
        allowance: UsdcAmount,
    ) -> BridgeTransferId {
        let digest = Self::sha256_hex(&[
            "approve",
            route.source().as_str(),
            route.destination().as_str(),
            payer.chain().as_str(),
            &Self::chain_address_text(payer.address()),
            token.as_str(),
            spender.as_str(),
            &allowance.base_units().to_string(),
        ]);
        BridgeTransferId::parse(&format!("approve-{}", &digest[..40]))
            .expect("deterministic approve transfer id is valid")
    }

    /// Deterministic simulated burn message resource identity; the original
    /// seed fields, byte derivation and non-zero fallback are frozen.
    fn simulated_burn_message_id(
        transfer_id: &BridgeTransferId,
        amount: UsdcAmount,
        mode: BridgeMode,
        fee_bound: UsdcFee,
    ) -> MessageId {
        let digest = Self::sha256_hex(&[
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

    /// Deterministic placeholder event-account resource identity used only
    /// for simulation and reconciliation before allocation; bytes are frozen.
    fn event_account_for_transfer(transfer_id: &BridgeTransferId) -> WalletAddress {
        let digest = Self::sha256_hex(&["event-account", transfer_id.as_str()]);
        let mut bytes = [0u8; 32];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&digest[index * 2..index * 2 + 2], 16).unwrap_or(0);
        }
        bytes[0] |= 1;
        WalletAddress::from_bytes(bytes)
    }

    /// Process-local preview sequence shared by the CLI runtime nonce
    /// constructors. The monotonic counter lives only here.
    fn next_preview_sequence() -> u64 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        NEXT.fetch_add(1, Ordering::Relaxed)
    }

    /// Bridge preview nonce bound to one sampled runtime timestamp. The
    /// original format is frozen.
    fn bridge_preview_nonce(now: Timestamp) -> String {
        let seq = Self::next_preview_sequence();
        format!("{}-{:x}-{:x}", now.as_millis(), seq, std::process::id())
    }

    /// Position confirmation nonce bound to one sampled runtime timestamp.
    /// The original fixed-width hex format is frozen.
    fn position_preview_nonce(now: Timestamp) -> String {
        let seq = Self::next_preview_sequence();
        let value = ((now.as_millis() as u128).wrapping_shl(32))
            ^ u128::from(seq)
            ^ u128::from(std::process::id());
        format!("{value:032x}")
    }
}

impl HostClock for RuntimeNow<'_> {
    fn now(&self) -> Timestamp {
        RuntimeNow::now(self)
    }
}

impl PositionNonceSource for RuntimeNow<'_> {
    fn next_nonce(&mut self, now: Timestamp) -> String {
        RuntimeNow::position_preview_nonce(now)
    }
}

static SYSTEM_CLOCK: SystemClock = SystemClock;

/// Controlled clock for offline tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixedClock {
    timestamp: Timestamp,
}

impl FixedClock {
    pub fn new(timestamp: Timestamp) -> Self {
        Self { timestamp }
    }
}

impl HostClock for FixedClock {
    fn now(&self) -> Timestamp {
        self.timestamp
    }
}

/// Host-provided external input and output sink. Rejected input never echoes.
pub trait HostIo {
    /// Read one raw public-address input wrapped in a redacting candidate.
    fn read_address(&mut self) -> ProcessResult<AddressCandidate>;
    /// Write one rendered document (prompts are on a separate stream).
    fn write_output(&mut self, rendered: &RenderedOutput) -> ProcessResult<()>;
    /// Best-effort independent diagnostic channel (stderr in the standard
    /// terminal adapter). It is used only after a sealed report exists and
    /// projection or output writing has already failed; it receives one fixed
    /// safe line, must never echo report or rejected input data, and must not
    /// rewrite or append to the stdout document. Test doubles may inject a
    /// failure here; the caller ignores it after the report is preserved.
    fn write_diagnostic(&mut self, _message: &str) -> ProcessResult<()> {
        ProcessResult::Completed(())
    }
    /// Ask for explicit write confirmation. Defaults to requiring the
    /// two-stage `--confirm-digest` path; only an interactive terminal adapter
    /// prompts on the prompt stream.
    fn confirm_write(
        &mut self,
        _preview: &Preview,
        _mode: OutputMode,
    ) -> ProcessResult<WriteConfirmationAnswer> {
        ProcessResult::Completed(WriteConfirmationAnswer::RequiresDigest)
    }
    /// Cooperative cancellation signal checked between trusted task steps.
    fn cancel_requested(&mut self) -> bool {
        false
    }
}

/// Production terminal adapter for Host external input and output. Prompts go
/// to the terminal prompt stream; only the rendered report goes to output.
pub struct TerminalHostIo<T: TerminalIo> {
    terminal: T,
}

impl<T: TerminalIo> TerminalHostIo<T> {
    pub fn new(terminal: T) -> Self {
        Self { terminal }
    }
}

impl<T: TerminalIo> HostIo for TerminalHostIo<T> {
    fn read_address(&mut self) -> ProcessResult<AddressCandidate> {
        terminal::AddressInputTask::new(&mut self.terminal)
            .run()
            .result
    }

    fn write_output(&mut self, rendered: &RenderedOutput) -> ProcessResult<()> {
        terminal::OutputWriteTask::new(&mut self.terminal)
            .run(rendered)
            .result
    }

    fn write_diagnostic(&mut self, message: &str) -> ProcessResult<()> {
        let line = if message.ends_with('\n') {
            message.to_string()
        } else {
            format!("{message}\n")
        };
        match self.terminal.write_prompt(&line) {
            Ok(()) => ProcessResult::Completed(()),
            Err(error) => ProcessResult::Failed(error),
        }
    }

    fn confirm_write(
        &mut self,
        preview: &Preview,
        mode: OutputMode,
    ) -> ProcessResult<WriteConfirmationAnswer> {
        WriteConfirmationInputTask::new(&mut self.terminal)
            .run(preview, mode)
            .result
    }
}

/// Abstract lower-layer task runner injected into the Host. Every method
/// receives the declared task descriptor by value; component task calls pass
/// declared inputs and return only outcome classes, and plugin task calls
/// return shared boundary shapes. The Host never reaches into pure functions.
pub trait HostTasks {
    /// Advance the component binding task machine by one declared input.
    fn binding_task(&mut self, input: BindingTaskInput) -> BindingTaskOutcome;

    /// Advance the component View task machine by one declared input.
    fn view_binding(&mut self, input: ViewBindingInput) -> ViewBindingOutcome;

    /// Advance the component Unbind task machine by one declared input.
    fn unbind_binding(&mut self, input: UnbindBindingInput) -> UnbindBindingOutcome;

    /// Advance the component FreezeTarget task machine by one declared input.
    fn freeze_target(&mut self, input: FreezeTargetInput) -> FreezeTargetOutcome {
        FreezeTargetSession::new().advance(input)
    }

    /// Advance the component query task machine by one declared input.
    fn query_task(&mut self, task: TaskDescriptor, input: QueryTaskInput) -> QueryTaskOutcome;

    /// Attribute one frozen query dataset through the ReconcilePositions
    /// operation owner before report sealing.
    fn reconcile_positions(
        &mut self,
        dataset: Dataset,
        field_catalog: &FieldCatalog,
        source_map: &SourceMap,
    ) -> AttributedDataset {
        ReconcileTask::attribute_dataset(dataset, field_catalog, source_map)
    }

    /// Advance the component SealReport operation over one attributed dataset
    /// and frozen binding. The answer is the single source of completeness,
    /// empty-scope evidence, gaps and stable ordering.
    fn seal_report(&mut self, request: SealRequest) -> SealReportOutcome {
        SealReportSession::new().advance(SealReportInput::Start(SealReportStart { request }))
    }

    fn validate_address(&mut self, input: ValidateAddressInput) -> ValidateAddressOutcome;
    fn read_binding(&mut self, input: Scope) -> StoreReadOutcome;
    fn confirm_rebind(&mut self, input: RebindConfirmation) -> ProcessResult<ConfirmationOutcome>;
    fn store_binding(&mut self, input: ConditionalWriteProposal) -> StoreTaskOutcome;
    fn collect_portfolio(&mut self, input: PortfolioReadRequest) -> ExternalEvidence;
    fn collect_klend(&mut self, task: TaskDescriptor, input: KlendReadRequest) -> ExternalEvidence;
    fn collect_metrics(&mut self, input: MetricsReadRequest) -> ExternalEvidence;
    fn project_output(
        &mut self,
        task: TaskDescriptor,
        input: OutputRequest,
    ) -> ProcessResult<RenderedOutput>;

    /// Read the public signer identity through the sign socket.
    fn signer_identity(
        &mut self,
        _socket: &SignerSocketPath,
    ) -> Result<SignerIdentity, WriteErrorCode> {
        Err(WriteErrorCode::SignerUnavailable)
    }
    /// Sign one exact unsigned message through the signer socket.
    fn sign_message(
        &mut self,
        _task: TaskDescriptor,
        _request_id: RequestId,
        _message: &UnsignedMessage,
        _context: &str,
        _expected_signer: &SignerPublicKey,
    ) -> Result<SignedMessage, WriteErrorCode> {
        Err(WriteErrorCode::SignerUnavailable)
    }

    /// Assemble and locally verify the signed transaction bytes.
    fn assemble_signed_transaction(
        &mut self,
        _request: AssembleRequest,
    ) -> Result<SignedTransaction, WriteErrorCode> {
        Err(WriteErrorCode::SignerIdentityMismatch)
    }

    /// Broadcast the frozen signed transaction once.
    fn submit_transaction(
        &mut self,
        _task: TaskDescriptor,
        _signed: &SignedTransaction,
    ) -> Result<SendOutcome, WriteErrorCode> {
        Err(WriteErrorCode::SubmitUnknown)
    }

    /// Resend the exact same frozen signed transaction bytes.
    fn resend_transaction(
        &mut self,
        _signed: &SignedTransaction,
    ) -> Result<SendOutcome, WriteErrorCode> {
        Err(WriteErrorCode::SubmitUnknown)
    }

    /// Query the current signature status without re-signing.
    fn signature_status(
        &mut self,
        _task: TaskDescriptor,
        _signature: &SignatureBytes,
    ) -> Result<SignatureStatus, WriteErrorCode> {
        Err(WriteErrorCode::SubmitUnknown)
    }
    /// External results that arrived outside a Host dispatch. The default is
    /// empty; a double can inject late, duplicate or wrong-typed results.
    fn take_intruding_replies(&mut self) -> Vec<QueryReply> {
        Vec::new()
    }

    /// Formal v2 position execution authority. The default posture is absent
    /// (`Disabled`): simulation still works end-to-end, while an execute
    /// request is refused before any signing or broadcast capability exists.
    /// Only the later execution wiring task may override this port.
    fn position_execution_authority(&mut self) -> PositionExecutionAuthority {
        PositionExecutionAuthority::Disabled
    }

    /// Load the original preview record for an execute request. The default
    /// execution port refuses without touching the store or signer.
    fn position_load_preview(
        &mut self,
        _task: TaskDescriptor,
        _digest: ConfirmationDigest,
        _now: Timestamp,
    ) -> Result<PreviewRecord, PositionError> {
        Err(PositionError::ExecutionDisabled)
    }

    /// CAS-claim the original preview record. Default: execution disabled.
    fn position_claim_preview(
        &mut self,
        _task: TaskDescriptor,
        _digest: ConfirmationDigest,
        _expected_revision: Revision,
        _now: Timestamp,
    ) -> Result<PreviewRecord, PositionError> {
        Err(PositionError::ExecutionDisabled)
    }

    /// Read the public signer identity for an execute request. Default:
    /// execution disabled and zero signer socket access.
    fn position_signer_identity(
        &mut self,
        _task: TaskDescriptor,
    ) -> Result<SignerPublicKey, PositionError> {
        Err(PositionError::ExecutionDisabled)
    }

    /// Prepare one exact signer request without signing. Default: execution
    /// disabled.
    fn position_signer_request(
        &mut self,
        _task: TaskDescriptor,
        _input: (UnsignedMessage, RequestId, String),
    ) -> Result<SignMessageRequest, PositionError> {
        Err(PositionError::ExecutionDisabled)
    }

    /// Sign one exact prepared request through the independent signer. Default:
    /// execution disabled.
    fn position_sign_message(
        &mut self,
        _task: TaskDescriptor,
        _request: SignMessageRequest,
        _expected_signer: &SignerPublicKey,
    ) -> Result<SignedMessage, PositionError> {
        Err(PositionError::ExecutionDisabled)
    }

    /// Locally verify and assemble the signed transaction bytes. Default:
    /// execution disabled.
    fn position_assemble_signed(
        &mut self,
        _task: TaskDescriptor,
        _message: &UnsignedMessage,
        _signed: &SignedMessage,
    ) -> Result<SignedTransaction, PositionError> {
        Err(PositionError::ExecutionDisabled)
    }

    /// Persist one verified signature progress state through the preview store.
    /// Default: execution disabled.
    #[allow(clippy::too_many_arguments)]
    fn position_record_signature(
        &mut self,
        _task: TaskDescriptor,
        _digest: ConfirmationDigest,
        _expected_revision: Revision,
        _signature: SignatureBytes,
        _stage: PreviewSignatureStage,
        _now: Timestamp,
    ) -> Result<PreviewRecord, PositionError> {
        Err(PositionError::ExecutionDisabled)
    }

    /// Broadcast one frozen signed transaction once. Default: execution
    /// disabled and zero transport requests.
    fn position_broadcast(
        &mut self,
        _task: TaskDescriptor,
        _signed: &SignedTransaction,
    ) -> Result<SendOutcome, PositionError> {
        Err(PositionError::ExecutionDisabled)
    }

    /// Resend the exact same frozen bytes. Default: execution disabled.
    fn position_resend(
        &mut self,
        _task: TaskDescriptor,
        _signed: &SignedTransaction,
    ) -> Result<SendOutcome, PositionError> {
        Err(PositionError::ExecutionDisabled)
    }

    /// Classify one v2 position signature status. Default: execution disabled.
    fn position_signature_status(
        &mut self,
        _task: TaskDescriptor,
        _signature: &SignatureBytes,
    ) -> Result<PositionStatus, PositionError> {
        Err(PositionError::ExecutionDisabled)
    }

    /// Read the current block height for execute expiry checks. Default:
    /// execution disabled.
    fn position_block_height(&mut self, _task: TaskDescriptor) -> Result<u64, PositionError> {
        Err(PositionError::ExecutionDisabled)
    }
}

/// Terminal status of one Host invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostStatus {
    /// Report was projected and written successfully.
    Reported,
    /// Output projection or write failed; no retry is attempted.
    OutputFailed,
    /// Query or binding flow was cancelled; no report was sealed.
    Cancelled,
}

/// Observable Host result for tests and callers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostOutcome {
    pub status: HostStatus,
    pub report: Option<Report>,
    pub rendered: Option<RenderedOutput>,
    pub output_written: bool,
    pub contract_errors: Vec<SafeError>,
    pub task_order: Vec<TaskKind>,
    pub acquired_resources: Vec<String>,
    pub released_resources: Vec<String>,
    pub store_write: Option<StoreWriteResult>,
}

impl HostOutcome {
    fn from_run(run: &HostRun, status: HostStatus) -> Self {
        Self {
            status,
            report: run.report.clone(),
            rendered: run.rendered.clone(),
            output_written: run.output_written,
            contract_errors: run.contract_errors.clone(),
            task_order: run.task_order.clone(),
            acquired_resources: run.lifecycle.acquired().to_vec(),
            released_resources: run.lifecycle.released().to_vec(),
            store_write: run.store_write.clone(),
        }
    }
}

/// Per-invocation Host state: identity, clock value, lifecycle resource stack,
/// task order, safe contract error list and final output values.
struct HostRun {
    now: Timestamp,
    lifecycle: HostLifecycle,
    task_order: Vec<TaskKind>,
    contract_errors: Vec<SafeError>,
    store_write: Option<StoreWriteResult>,
    report: Option<Report>,
    rendered: Option<RenderedOutput>,
    output_written: bool,
}

impl HostRun {
    fn new(now: Timestamp) -> Self {
        Self {
            now,
            lifecycle: HostLifecycle::new(),
            task_order: Vec::new(),
            contract_errors: Vec::new(),
            store_write: None,
            report: None,
            rendered: None,
            output_written: false,
        }
    }
}

struct QueryPending {
    binding_result: Option<ProcessResult<Binding>>,
    dispatch: Option<QueryDispatch>,
    report: Option<QueryTaskReport>,
}

enum CollectedQuery {
    Evidence(QueryReply),
    Reconciled(AttributedDataset),
    Sealed(SealReportOutcome),
}

#[allow(clippy::large_enum_variant)]
enum QueryFlowOutcome {
    Report(QueryTaskReport),
    Cancelled,
}

/// The table-driven Host actor.
pub struct Host<'a> {
    tasks: &'a mut dyn HostTasks,
    clock: &'a dyn HostClock,
    io: &'a mut dyn HostIo,
    config: HostConfig,
    sleeper: Option<&'a dyn HostSleeper>,
}

impl<'a> Host<'a> {
    pub fn new(
        tasks: &'a mut dyn HostTasks,
        clock: &'a dyn HostClock,
        io: &'a mut dyn HostIo,
        config: HostConfig,
    ) -> Self {
        Self {
            tasks,
            clock,
            io,
            config,
            sleeper: None,
        }
    }

    /// Construct a Host with an injected sleeper for deterministic retry and
    /// status scheduling. The sleeper is used only outside declared state
    /// tables.
    pub fn new_with_sleeper(
        tasks: &'a mut dyn HostTasks,
        clock: &'a dyn HostClock,
        io: &'a mut dyn HostIo,
        config: HostConfig,
        sleeper: &'a dyn HostSleeper,
    ) -> Self {
        Self {
            tasks,
            clock,
            io,
            config,
            sleeper: Some(sleeper),
        }
    }

    /// Run exactly one exclusive command and end after output success/failure.
    pub fn run(&mut self, request: HostRequest) -> HostOutcome {
        let now = RuntimeNow::new(self.clock).now();
        let mut run = HostRun::new(now);
        let route = route_command(request.command);
        match route {
            host_command_flow::State::ViewRoute => {
                run.lifecycle.acquire("binding-task");
                let report = self.run_view_binding_flow(&request, &mut run);
                run.report = Some(report.report);
                run.contract_errors.extend(report.contract_errors);
                run.store_write = report.store_write;
            }
            host_command_flow::State::BindRoute => {
                run.lifecycle.acquire("binding-task");
                let report = self.run_binding_flow(&request, &mut run);
                run.report = Some(report.report);
                run.contract_errors.extend(report.contract_errors);
                run.store_write = report.store_write;
            }
            host_command_flow::State::UnbindRoute => {
                run.lifecycle.acquire("binding-task");
                let report = self.run_unbind_binding_flow(&request, &mut run);
                run.report = Some(report.report);
                run.contract_errors.extend(report.contract_errors);
                run.store_write = report.store_write;
            }
            host_command_flow::State::QueryRoute => {
                run.lifecycle.acquire("query-task");
                match self.run_query_flow(&request, &mut run) {
                    QueryFlowOutcome::Cancelled => {
                        run.lifecycle.shutdown();
                        return HostOutcome::from_run(&run, HostStatus::Cancelled);
                    }
                    QueryFlowOutcome::Report(report) => {
                        run.report = Some(report.report);
                        run.contract_errors.extend(report.contract_errors);
                    }
                }
            }
            host_command_flow::State::Received => {
                unreachable!("route command always leaves Received")
            }
        }
        let status = self.run_output_flow(&request, &mut run);
        run.lifecycle.shutdown();
        let host_status = match status {
            host_output_flow::State::Reported => HostStatus::Reported,
            host_output_flow::State::OutputFailed => HostStatus::OutputFailed,
            _ => unreachable!("output flow only ends in a terminal state"),
        };
        HostOutcome::from_run(&run, host_status)
    }

    fn run_view_binding_flow(
        &mut self,
        request: &HostRequest,
        run: &mut HostRun,
    ) -> BindingTaskReport {
        let start = ViewBindingStart {
            scope: request.scope.clone(),
            observed_at: run.now,
            page_version: self.config.page_version.clone(),
        };
        let mut outcome = self.call_view_binding(run, ViewBindingInput::Start(start));
        loop {
            outcome = match outcome {
                ViewBindingOutcome::ReadRequired => {
                    let result = self.call_read_binding(&request.scope, run).result;
                    self.call_view_binding(run, ViewBindingInput::Read(result))
                }
                ViewBindingOutcome::Found(report)
                | ViewBindingOutcome::Unbound(report)
                | ViewBindingOutcome::SettingUnreadable(report)
                | ViewBindingOutcome::Failed(report) => return report,
            };
        }
    }

    fn run_unbind_binding_flow(
        &mut self,
        request: &HostRequest,
        run: &mut HostRun,
    ) -> BindingTaskReport {
        let start = UnbindBindingStart {
            scope: request.scope.clone(),
            observed_at: run.now,
            page_version: self.config.page_version.clone(),
        };
        let mut outcome = self.call_unbind_binding(run, UnbindBindingInput::Start(start));
        loop {
            outcome = match outcome {
                UnbindBindingOutcome::ReadRequired => {
                    let result = self.call_read_binding(&request.scope, run).result;
                    self.call_unbind_binding(run, UnbindBindingInput::Read(result))
                }
                UnbindBindingOutcome::RereadRequired => {
                    let result = self.call_read_binding(&request.scope, run).result;
                    self.call_unbind_binding(run, UnbindBindingInput::Reread(result))
                }
                UnbindBindingOutcome::StoreRequired(proposal) => {
                    run.lifecycle.acquire("setting-write");
                    let result = self.call_store_binding(proposal, run).result;
                    run.lifecycle.release_one();
                    self.call_unbind_binding(run, UnbindBindingInput::Store(result))
                }
                UnbindBindingOutcome::Cleared(report)
                | UnbindBindingOutcome::Unbound(report)
                | UnbindBindingOutcome::Conflict(report)
                | UnbindBindingOutcome::WriteFailed(report)
                | UnbindBindingOutcome::Failed(report) => return report,
            };
        }
    }

    fn run_binding_flow(&mut self, request: &HostRequest, run: &mut HostRun) -> BindingTaskReport {
        let start = BindingTaskStart {
            scope: request.scope.clone(),
            observed_at: run.now,
            page_version: self.config.page_version.clone(),
        };
        let mut outcome = self.call_binding_task(run, BindingTaskInput::Start(start));
        loop {
            outcome = match outcome {
                BindingTaskOutcome::AddressInputRequired => {
                    let result = self.io.read_address();
                    self.call_binding_task(run, BindingTaskInput::AddressInput(result))
                }
                BindingTaskOutcome::AddressValidationRequired(candidate) => {
                    let result = self.call_validate(candidate, run);
                    self.call_binding_task(run, BindingTaskInput::Validation(result))
                }
                BindingTaskOutcome::BindingReadRequired => {
                    let result = self.call_read_binding(&request.scope, run).result;
                    self.call_binding_task(run, BindingTaskInput::Read(result))
                }
                BindingTaskOutcome::ConfirmationRequired(confirmation) => {
                    let result = self.call_confirm_rebind(&confirmation, run);
                    self.call_binding_task(run, BindingTaskInput::Confirmation(result))
                }
                BindingTaskOutcome::StoreRequired(proposal) => {
                    run.lifecycle.acquire("setting-write");
                    let result = self.call_store_binding(proposal, run).result;
                    run.lifecycle.release_one();
                    self.call_binding_task(run, BindingTaskInput::Store(result))
                }
                BindingTaskOutcome::BindingRereadRequired => {
                    let result = self.call_read_binding(&request.scope, run).result;
                    self.call_binding_task(run, BindingTaskInput::Reread(result))
                }
                BindingTaskOutcome::ReportReady(report) => return report,
            };
        }
    }

    fn run_query_flow(&mut self, request: &HostRequest, run: &mut HostRun) -> QueryFlowOutcome {
        let mut state = host_query_flow::State::ResolveWallet;
        let mut pending = QueryPending {
            binding_result: None,
            dispatch: None,
            report: None,
        };
        loop {
            let event = match state {
                host_query_flow::State::ResolveWallet => {
                    let resolution =
                        position_io::run_resolve_wallet(&request.scope, None, &mut |scope| {
                            self.call_read_binding(scope, run).result
                        });
                    pending.binding_result = Some(query_binding_result(resolution));
                    host_query_flow::Event::WalletResolved
                }
                host_query_flow::State::FreezeTarget => {
                    let binding_result = pending
                        .binding_result
                        .take()
                        .expect("query flow read binding before freezing a target");
                    let target_result = self.call_freeze_target(
                        run,
                        FreezeTargetInput::Start(FreezeTargetStart {
                            scope: request.scope.clone(),
                            request_id: request.request_id.clone(),
                            page_version: self.config.page_version.clone(),
                            read_started_at: run.now,
                            binding_result,
                        }),
                    );
                    let start = QueryStart {
                        scope: request.scope.clone(),
                        request_id: request.request_id.clone(),
                        page_version: self.config.page_version.clone(),
                        read_started_at: run.now,
                        target_result,
                    };
                    let outcome = self.call_query_task(
                        run,
                        QueryTaskInput::Start {
                            start,
                            plan: self.config.query_plan.clone(),
                        },
                    );
                    query_outcome_event(outcome, &mut pending, run)
                }
                host_query_flow::State::QueryLoop => {
                    // Wiring: the external interruption inlet selects the
                    // declared Cancel input event instead of the Next event.
                    if self.io.cancel_requested() {
                        let outcome = self.call_query_task(run, QueryTaskInput::Cancel);
                        query_outcome_event(outcome, &mut pending, run)
                    } else {
                        let mut intruder_event = None;
                        for intruder in self.tasks.take_intruding_replies() {
                            let outcome = self
                                .call_query_task(run, QueryTaskInput::ObserveIntruder(intruder));
                            let event = query_outcome_event(outcome, &mut pending, run);
                            if event == host_query_flow::Event::IntruderIgnored {
                                state = state
                                    .step(event)
                                    .expect("host_query_flow declares every outcome cell");
                            } else {
                                intruder_event = Some(event);
                                break;
                            }
                        }
                        match intruder_event {
                            Some(event) => event,
                            None => {
                                let outcome = self.call_query_task(run, QueryTaskInput::Next);
                                query_outcome_event(outcome, &mut pending, run)
                            }
                        }
                    }
                }
                host_query_flow::State::QueryDispatch => {
                    let dispatch = pending
                        .dispatch
                        .take()
                        .expect("query flow dispatches a task supplied by the query machine");
                    let outcome = match self.collect_dispatch(&dispatch, run) {
                        CollectedQuery::Evidence(reply) => {
                            self.call_query_task(run, QueryTaskInput::AcceptReply(reply))
                        }
                        CollectedQuery::Reconciled(attributed) => {
                            self.call_query_task(run, QueryTaskInput::AcceptReconciled(attributed))
                        }
                        CollectedQuery::Sealed(sealed) => {
                            self.call_query_task(run, QueryTaskInput::AcceptSealed(sealed))
                        }
                    };
                    query_outcome_event(outcome, &mut pending, run)
                }
                host_query_flow::State::QueryReportReady => {
                    return QueryFlowOutcome::Report(
                        pending
                            .report
                            .take()
                            .expect("query report was supplied with the terminal event"),
                    );
                }
                host_query_flow::State::QueryCancelled => return QueryFlowOutcome::Cancelled,
            };
            state = state
                .step(event)
                .expect("host_query_flow declares every outcome cell");
        }
    }

    fn run_output_flow(
        &mut self,
        request: &HostRequest,
        run: &mut HostRun,
    ) -> host_output_flow::State {
        let mut state = host_output_flow::State::Projection;
        let mut rendered: Option<RenderedOutput> = None;
        loop {
            let event = match state {
                host_output_flow::State::Projection => {
                    run.lifecycle.acquire("output-task");
                    let report = run
                        .report
                        .clone()
                        .expect("report was produced before output projection");
                    let result = self.call_project_output(report, request.mode, run);
                    match result {
                        ProcessResult::Completed(output) => {
                            rendered = Some(output);
                            host_output_flow::Event::ProjectionCompleted
                        }
                        ProcessResult::Refused(error)
                        | ProcessResult::Unavailable(error)
                        | ProcessResult::Failed(error) => {
                            run.contract_errors.push(error);
                            host_output_flow::Event::ProjectionFailed
                        }
                    }
                }
                host_output_flow::State::WritingOutput => {
                    let output = rendered
                        .clone()
                        .expect("output projection produced a rendered document");
                    run.rendered = Some(output.clone());
                    let result = self.io.write_output(&output);
                    match result {
                        ProcessResult::Completed(()) => {
                            run.output_written = true;
                            host_output_flow::Event::WriteCompleted
                        }
                        ProcessResult::Refused(error)
                        | ProcessResult::Unavailable(error)
                        | ProcessResult::Failed(error) => {
                            run.contract_errors.push(error);
                            host_output_flow::Event::WriteFailed
                        }
                    }
                }
                host_output_flow::State::Reported | host_output_flow::State::OutputFailed => {
                    return state;
                }
            };
            state = state
                .step(event)
                .expect("host_output_flow declares every outcome cell");
        }
    }

    fn call_binding_task(
        &mut self,
        run: &mut HostRun,
        input: BindingTaskInput,
    ) -> BindingTaskOutcome {
        run.task_order.push(TaskKind::BindingTask);
        self.tasks.binding_task(input)
    }

    fn call_view_binding(
        &mut self,
        run: &mut HostRun,
        input: ViewBindingInput,
    ) -> ViewBindingOutcome {
        run.task_order.push(TaskKind::BindingTask);
        self.tasks.view_binding(input)
    }

    fn call_unbind_binding(
        &mut self,
        run: &mut HostRun,
        input: UnbindBindingInput,
    ) -> UnbindBindingOutcome {
        run.task_order.push(TaskKind::BindingTask);
        self.tasks.unbind_binding(input)
    }

    fn call_freeze_target(
        &mut self,
        run: &mut HostRun,
        input: FreezeTargetInput,
    ) -> FreezeTargetOutcome {
        run.task_order.push(TaskKind::CreateQueryTarget);
        self.tasks.freeze_target(input)
    }

    fn call_query_task(&mut self, run: &mut HostRun, input: QueryTaskInput) -> QueryTaskOutcome {
        let task = QueryTask::descriptor();
        run.task_order.push(task.kind);
        self.tasks.query_task(task, input)
    }

    fn call_validate(
        &mut self,
        candidate: AddressCandidate,
        run: &mut HostRun,
    ) -> ValidateAddressOutcome {
        run.task_order.push(TaskKind::ValidateAddress);
        self.tasks
            .validate_address(ValidateAddressInput::Start(candidate))
    }

    fn call_read_binding(&mut self, scope: &Scope, run: &mut HostRun) -> StoreReadOutcome {
        run.task_order.push(TaskKind::ReadBinding);
        self.tasks.read_binding(scope.clone())
    }

    fn call_confirm_rebind(
        &mut self,
        confirmation: &RebindConfirmation,
        run: &mut HostRun,
    ) -> ProcessResult<ConfirmationOutcome> {
        run.task_order.push(TaskKind::ConfirmRebind);
        self.tasks.confirm_rebind(confirmation.clone())
    }

    fn call_store_binding(
        &mut self,
        proposal: ConditionalWriteProposal,
        run: &mut HostRun,
    ) -> StoreTaskOutcome {
        run.task_order.push(TaskKind::StoreBinding);
        self.tasks.store_binding(proposal)
    }

    /// Wiring assembly: dispatch the declared collect task for the query
    /// machine's neutral requirement payload. Task declarations are read-only;
    /// the store CommitBinding task machine used above is the sole shared
    /// writer.
    fn collect_dispatch(&mut self, dispatch: &QueryDispatch, run: &mut HostRun) -> CollectedQuery {
        match dispatch {
            QueryDispatch::Sections(requirement) => {
                run.task_order.push(TaskKind::CollectPortfolio);
                run.lifecycle.acquire("external:collect_portfolio");
                let request = PortfolioReadRequest {
                    target: requirement.target.clone(),
                    sections: requirement
                        .sections
                        .iter()
                        .map(|section| portfolio_section(*section))
                        .collect(),
                };
                let evidence = self.tasks.collect_portfolio(request);
                run.lifecycle.release_one();
                CollectedQuery::Evidence(QueryReply::sections(evidence))
            }
            QueryDispatch::AccountEvidence(requirement) => {
                let task = CollectKlendTask::descriptor();
                run.task_order.push(task.kind);
                run.lifecycle.acquire("external:collect_klend");
                let request = account_evidence_request(requirement);
                let evidence = self.tasks.collect_klend(task, request);
                run.lifecycle.release_one();
                CollectedQuery::Evidence(QueryReply::accounts(evidence))
            }
            QueryDispatch::Fields(requirement) => {
                run.task_order.push(TaskKind::CollectMetrics);
                run.lifecycle.acquire("external:collect_metrics");
                let request = field_supplement_request(requirement);
                let evidence = self.tasks.collect_metrics(request);
                run.lifecycle.release_one();
                CollectedQuery::Evidence(QueryReply::fields(requirement.key.clone(), evidence))
            }
            QueryDispatch::Reconcile(dataset) => {
                run.task_order.push(TaskKind::ReconcilePositions);
                let attributed = self.tasks.reconcile_positions(
                    dataset.clone(),
                    &self.config.field_catalog,
                    &self.config.source_map,
                );
                CollectedQuery::Reconciled(attributed)
            }
            QueryDispatch::Seal(request) => {
                run.task_order.push(TaskKind::SealReport);
                let sealed = self.tasks.seal_report(request.clone());
                CollectedQuery::Sealed(sealed)
            }
        }
    }

    fn call_project_output(
        &mut self,
        report: Report,
        mode: OutputMode,
        run: &mut HostRun,
    ) -> ProcessResult<RenderedOutput> {
        let task = ProjectOutputTask::descriptor();
        run.task_order.push(task.kind);
        self.tasks.project_output(
            task,
            OutputRequest {
                report,
                mode,
                read_only_purpose: uniclaviger_data::contracts::READ_ONLY_PURPOSE.to_string(),
            },
        )
    }
}

/// Wiring: map the one host command to its declared routing event and read the
/// command table. No business judgement is made here.
fn route_command(command: HostCommand) -> host_command_flow::State {
    let event = match command {
        HostCommand::Bind => host_command_flow::Event::BindCommand,
        HostCommand::View => host_command_flow::Event::ViewCommand,
        HostCommand::Unbind => host_command_flow::Event::UnbindCommand,
        HostCommand::Query => host_command_flow::Event::QueryCommand,
    };
    host_command_flow::State::Received
        .step(event)
        .expect("host_command_flow declares every command cell")
}

/// Adapter mapping from the query requirement's neutral section selector to
/// the section-source read request value. No business judgement is made here.
fn portfolio_section(section: SectionKind) -> PortfolioSection {
    match section {
        SectionKind::Lending => PortfolioSection::Lending,
        SectionKind::Multiply => PortfolioSection::Multiply,
        SectionKind::Leverage => PortfolioSection::Leverage,
        SectionKind::Earn => PortfolioSection::Earn,
        SectionKind::PrivateCredit => PortfolioSection::PrivateCredit,
        SectionKind::Liquidity => PortfolioSection::Liquidity,
        SectionKind::Staking => PortfolioSection::Staking,
        SectionKind::WithdrawTickets => PortfolioSection::WithdrawTickets,
    }
}

/// Adapter mapping from the query requirement's neutral account-evidence
/// requirement to the direct account-scan request value. No business judgement
/// is made here.
fn account_evidence_request(requirement: &AccountEvidenceRequirement) -> KlendReadRequest {
    KlendReadRequest {
        target: requirement.target.clone(),
        program_id: requirement.program_id.clone(),
    }
}

/// Adapter mapping from the query requirement's neutral field-supplement
/// groups to the field-source read request value. No business judgement or
/// field applicability decision is made here.
fn field_supplement_request(requirement: &FieldSupplementRequirement) -> MetricsReadRequest {
    MetricsReadRequest {
        target: requirement.target.clone(),
        requests: requirement
            .groups
            .iter()
            .map(|group| FieldRequest {
                target: requirement.target.clone(),
                key: requirement.key.clone(),
                fields: group.fields.clone(),
                pricing: group.pricing.clone(),
            })
            .collect(),
    }
}

/// Map the component ResolveWallet answer to the query task's declared binding
/// input. Selected and Unbound keep the original binding facts; SettingUnreadable
/// keeps the original safe error; the read permit never escapes the Host loop.
fn query_binding_result(outcome: ResolveWalletOutcome) -> ProcessResult<Binding> {
    match outcome {
        ResolveWalletOutcome::Selected {
            binding: Some(binding),
            ..
        } => ProcessResult::Completed(binding),
        ResolveWalletOutcome::Unbound(binding) => ProcessResult::Completed(binding),
        ResolveWalletOutcome::SettingUnreadable(error) => ProcessResult::Failed(error),
        ResolveWalletOutcome::Failed(error) => ProcessResult::Failed(error),
        ResolveWalletOutcome::Selected { binding: None, .. }
        | ResolveWalletOutcome::ReadRequired => ProcessResult::Failed(SafeError::new(
            SafeErrorCode::ContractViolation,
            "query wallet resolution did not produce a binding answer",
        )),
    }
}

/// Wiring: carry payload values from the query outcome class to the next
/// declared Host event. No query rule is evaluated here.
fn query_outcome_event(
    outcome: QueryTaskOutcome,
    pending: &mut QueryPending,
    run: &mut HostRun,
) -> host_query_flow::Event {
    match outcome {
        QueryTaskOutcome::Started => host_query_flow::Event::TargetFrozen,
        QueryTaskOutcome::DispatchRequired(dispatch) => {
            pending.dispatch = Some(dispatch);
            host_query_flow::Event::DispatchRequired
        }
        QueryTaskOutcome::ReplyAccepted => host_query_flow::Event::ReplyAccepted,
        QueryTaskOutcome::ReportReady(report) => {
            pending.report = Some(report);
            host_query_flow::Event::ReportReady
        }
        QueryTaskOutcome::Cancelled { contract_errors } => {
            run.contract_errors.extend(contract_errors);
            host_query_flow::Event::Cancelled
        }
        QueryTaskOutcome::IntruderIgnored(error) => {
            run.contract_errors.push(error);
            host_query_flow::Event::IntruderIgnored
        }
    }
}
