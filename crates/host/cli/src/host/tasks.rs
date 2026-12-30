//! Concrete task runners wired by the Host.
//!
//! These adapters own plugin I/O (local setting store, HTTP transport, KLend
//! account source, metrics source, terminal confirmation). The Host itself
//! only dispatches declared tasks by value and never reads files, sockets or
//! the hidden clock.

use uniclaviger_component_positions_query::query_task::{
    FreezeTargetInput, FreezeTargetOutcome, FreezeTargetSession, QueryReply, QueryTaskInput,
    QueryTaskOutcome, QueryTaskSession,
};
use uniclaviger_component_task_contract::contracts::*;
use uniclaviger_component_wallet_binding::binding_task::{
    BindingTaskInput, BindingTaskOutcome, BindingTaskSession, UnbindBindingInput,
    UnbindBindingOutcome, UnbindBindingSession, ViewBindingInput, ViewBindingOutcome,
    ViewBindingSession,
};
use uniclaviger_component_wallet_binding::{
    ValidateAddressInput, ValidateAddressOutcome, ValidateAddressSession,
};
use uniclaviger_component_write_transaction::PositionExecutionAuthority;
use uniclaviger_data::contracts::*;
use uniclaviger_data::position::{PositionError, PositionStatus, PreviewRecord};
use uniclaviger_data::positions::{FieldCatalog, MintDecimalsCatalog};
use uniclaviger_data::shapes::*;

use uniclaviger_data::signer::{SignedMessage, SignerIdentity};
use uniclaviger_data::write::{
    ConfirmationDigest, SignatureBytes, SignedTransaction, SignerPublicKey, SignerSocketPath,
    UnsignedMessage, WriteErrorCode,
};
use uniclaviger_klend::{
    AccountResponse, AccountScanQuery, KlendAccountSource, KlendTask, ScanPage,
};
use uniclaviger_metrics::{
    HttpTransport as MetricsHttpTransport, MetricLookup, MetricTable, MetricsConfig,
    MetricsHttpSource, MetricsReadTask, MetricsSource,
};
use uniclaviger_portfolio::{HttpTransport, PortfolioConfig, PortfolioTask};
use uniclaviger_rpc::{PositionReadEndpoint, RpcTransport};
use uniclaviger_solana_tx::AssembleRequest;
use uniclaviger_store::{
    LocalStore, StoreReadOutcome, StoreReadTask, StoreTaskOutcome, StoreWriteTask,
};
use uniclaviger_terminal::{ConfirmRebindTask, OutputProjectionTask, StdioTerminal, TerminalIo};
use uniclaviger_tx_submit::{SendOutcome, SignatureStatus, SolanaRpcTransport};

use super::endpoint::{self, EndpointSetting};
use super::http;
use super::rpc::{self, HostKlendSource};
use super::{HostConfig, HostSleeper, HostTasks};

mod authorization;
mod execution;

fn default_portfolio_config() -> PortfolioConfig {
    PortfolioConfig::new(endpoint::default_portfolio_endpoint().as_str())
}

fn default_metrics_config() -> MetricsConfig {
    MetricsConfig::new(endpoint::default_metrics_endpoint().as_str())
}

/// Concrete task runner for the real CLI and offline acceptance harnesses.
pub struct RealTaskRunner {
    store: LocalStore,
    portfolio_transport: Box<dyn HttpTransport>,
    portfolio_config: PortfolioConfig,
    klend_source: Box<dyn KlendAccountSource>,
    metrics_source: Box<dyn MetricsSource>,
    terminal: Box<dyn TerminalIo>,
    binding_session: BindingTaskSession,
    view_session: ViewBindingSession,
    unbind_session: UnbindBindingSession,
    query_session: QueryTaskSession,
    field_catalog: FieldCatalog,
    mint_decimals: MintDecimalsCatalog,
    write_transport: Box<dyn SolanaRpcTransport>,
    write_rpc_url: Option<String>,
    signer_socket: Option<SignerSocketPath>,
    execution_wiring: authorization::FormalExecutionWiring,
    execution: execution::PositionExecutionState,
}

impl RealTaskRunner {
    /// Offline default: local setting store works, while external sources
    /// explicitly report source failure rather than pretending an empty
    /// portfolio. Queries therefore return an error report with a retry hint.
    pub fn offline(store: LocalStore) -> Self {
        let field_catalog = super::loaded_field_catalog();
        let mint_decimals = super::loaded_mint_decimals();
        Self {
            store,
            portfolio_transport: Box::new(http::RejectedHttpTransport),
            portfolio_config: default_portfolio_config(),
            klend_source: Box::new(OfflineKlendSource),
            metrics_source: Box::new(MetricTable::new()),
            terminal: Box::new(StdioTerminal),
            binding_session: BindingTaskSession::new(),
            view_session: ViewBindingSession::new(),
            unbind_session: UnbindBindingSession::new(),
            query_session: QueryTaskSession::new(),
            field_catalog,
            mint_decimals,
            write_transport: Box::new(OfflineSolanaTransport),
            write_rpc_url: Some(super::DEFAULT_MAINNET_RPC_URL.to_string()),
            signer_socket: None,
            execution_wiring: authorization::default_formal_execution_wiring(),
            execution: execution::PositionExecutionState::new(),
        }
    }

    /// Real CLI assembly: real HTTPS RPC transport, KLend account source, and
    /// HTTP-backed portfolio and metrics sources. Bounded HTTP timeouts reuse
    /// the configured external read timeout.
    pub fn live(store: LocalStore, config: &HostConfig) -> Self {
        let transport = rpc::ureq_transport(config.rpc_timeout);
        let sleeper = rpc::system_sleeper();
        Self::live_with(store, config, transport, sleeper)
    }

    /// Live assembly with injected RPC transport and sleeper for offline tests;
    /// portfolio and metrics use their real ureq transports.
    pub fn live_with(
        store: LocalStore,
        config: &HostConfig,
        rpc_transport: Box<dyn RpcTransport>,
        sleeper: Box<dyn HostSleeper>,
    ) -> Self {
        let portfolio_transport = http::ureq_portfolio_transport(config.rpc_timeout);
        let metrics_transport = http::ureq_metrics_transport(config.rpc_timeout);
        Self::live_with_sources(
            store,
            config,
            rpc_transport,
            portfolio_transport,
            metrics_transport,
            sleeper,
        )
    }

    /// Live assembly with every external transport injected for offline tests.
    #[allow(clippy::too_many_arguments)]
    pub fn live_with_sources(
        store: LocalStore,
        config: &HostConfig,
        rpc_transport: Box<dyn RpcTransport>,
        portfolio_transport: Box<dyn HttpTransport>,
        metrics_transport: Box<dyn MetricsHttpTransport>,
        sleeper: Box<dyn HostSleeper>,
    ) -> Self {
        let klend_source = HostKlendSource::new(
            config.rpc_url.clone().into_rpc_state(),
            rpc_transport,
            config.retry_policy,
            sleeper,
        );
        let field_catalog = super::loaded_field_catalog();
        let mint_decimals = super::loaded_mint_decimals();
        let (portfolio_transport, portfolio_config): (Box<dyn HttpTransport>, PortfolioConfig) =
            match &config.portfolio_url {
                EndpointSetting::Endpoint(endpoint) => {
                    (portfolio_transport, PortfolioConfig::new(endpoint.as_str()))
                }
                EndpointSetting::Rejected(_) => (
                    Box::new(http::RejectedHttpTransport),
                    default_portfolio_config(),
                ),
            };
        let metrics_source: Box<dyn MetricsSource> = match &config.metrics_url {
            EndpointSetting::Endpoint(endpoint) => Box::new(MetricsHttpSource::new(
                metrics_transport,
                MetricsConfig::new(endpoint.as_str()),
                &field_catalog,
            )),
            EndpointSetting::Rejected(_) => Box::new(MetricsHttpSource::new(
                Box::new(http::RejectedHttpTransport),
                default_metrics_config(),
                &field_catalog,
            )),
        };
        Self {
            store,
            portfolio_transport,
            portfolio_config,
            klend_source: Box::new(klend_source),
            metrics_source,
            terminal: Box::new(StdioTerminal),
            binding_session: BindingTaskSession::new(),
            view_session: ViewBindingSession::new(),
            unbind_session: UnbindBindingSession::new(),
            query_session: QueryTaskSession::new(),
            field_catalog,
            mint_decimals,
            write_transport: rpc::ureq_solana_transport(config.rpc_timeout),
            write_rpc_url: config.rpc_url.clone().into_option_string(),
            signer_socket: config.signer_socket.clone(),
            execution_wiring: authorization::default_formal_execution_wiring(),
            execution: execution::PositionExecutionState::new().with_attempts(
                config.write_status_attempts,
                u8::try_from(config.write_resend_attempts)
                    .unwrap_or(execution::MAX_SAME_BYTES_RESENDS)
                    .min(execution::MAX_SAME_BYTES_RESENDS),
            ),
        }
    }

    /// Reviewed production D1 B position-execution runner.
    ///
    /// This is the only reviewed production constructor that mounts the
    /// formal D1 B approval (`ExplicitlyAuthorized`). The production position
    /// CLI entry calls it with the single selected endpoint, the same local
    /// store, a Solana RPC transport bound to that endpoint and the optional
    /// execute-only signer socket. No URL, environment value, `HostConfig`
    /// field or test cfg switch can elevate any other constructor: `offline`,
    /// `live`, `live_with`, `live_with_sources`, `new` and the builder methods
    /// always keep the default closed wiring.
    pub fn production_d1_b(
        store: LocalStore,
        endpoint: PositionReadEndpoint,
        write_transport: Box<dyn SolanaRpcTransport>,
        signer_socket: Option<SignerSocketPath>,
    ) -> Self {
        let field_catalog = super::loaded_field_catalog();
        let mint_decimals = super::loaded_mint_decimals();
        Self {
            store,
            portfolio_transport: Box::new(http::RejectedHttpTransport),
            portfolio_config: default_portfolio_config(),
            klend_source: Box::new(OfflineKlendSource),
            metrics_source: Box::new(MetricTable::new()),
            terminal: Box::new(StdioTerminal),
            binding_session: BindingTaskSession::new(),
            view_session: ViewBindingSession::new(),
            unbind_session: UnbindBindingSession::new(),
            query_session: QueryTaskSession::new(),
            field_catalog,
            mint_decimals,
            write_transport,
            write_rpc_url: Some(endpoint.as_str().to_string()),
            signer_socket,
            execution_wiring: authorization::FormalExecutionWiring::production_d1_b(),
            execution: execution::PositionExecutionState::new(),
        }
    }

    /// Fully injected runner used by offline tests.
    pub fn new(
        store: LocalStore,
        portfolio_transport: Box<dyn HttpTransport>,
        portfolio_config: PortfolioConfig,
        klend_source: Box<dyn KlendAccountSource>,
        metrics_source: Box<dyn MetricsSource>,
        terminal: Box<dyn TerminalIo>,
    ) -> Self {
        let field_catalog = super::loaded_field_catalog();
        let mint_decimals = super::loaded_mint_decimals();
        Self {
            store,
            portfolio_transport,
            portfolio_config,
            klend_source,
            metrics_source,
            terminal,
            binding_session: BindingTaskSession::new(),
            view_session: ViewBindingSession::new(),
            unbind_session: UnbindBindingSession::new(),
            query_session: QueryTaskSession::new(),
            field_catalog,
            mint_decimals,
            write_transport: Box::new(OfflineSolanaTransport),
            write_rpc_url: Some(super::DEFAULT_MAINNET_RPC_URL.to_string()),
            signer_socket: None,
            execution_wiring: authorization::default_formal_execution_wiring(),
            execution: execution::PositionExecutionState::new(),
        }
    }

    /// Inject the tx-submit Solana RPC transport used by write commands.
    pub fn with_write_transport(mut self, transport: Box<dyn SolanaRpcTransport>) -> Self {
        self.write_transport = transport;
        self
    }

    /// Override the RPC endpoint string used by tx-submit write tasks.
    pub fn with_write_rpc_url(mut self, url: impl Into<String>) -> Self {
        self.write_rpc_url = Some(url.into());
        self
    }

    /// Override the signer Unix socket used by write commands.
    pub fn with_signer_socket(mut self, signer_socket: SignerSocketPath) -> Self {
        self.signer_socket = Some(signer_socket);
        self
    }
}

impl HostTasks for RealTaskRunner {
    fn binding_task(&mut self, input: BindingTaskInput) -> BindingTaskOutcome {
        self.binding_session.advance(input)
    }

    fn view_binding(&mut self, input: ViewBindingInput) -> ViewBindingOutcome {
        self.view_session.advance(input)
    }

    fn unbind_binding(&mut self, input: UnbindBindingInput) -> UnbindBindingOutcome {
        self.unbind_session.advance(input)
    }

    fn freeze_target(&mut self, input: FreezeTargetInput) -> FreezeTargetOutcome {
        FreezeTargetSession::new().advance(input)
    }

    fn query_task(&mut self, _task: TaskDescriptor, input: QueryTaskInput) -> QueryTaskOutcome {
        self.query_session.advance(input)
    }

    fn query_task_intruder(&mut self, _task: TaskDescriptor, reply: QueryReply) -> SafeError {
        match self
            .query_session
            .advance(QueryTaskInput::ObserveIntruder(reply))
        {
            QueryTaskOutcome::IntruderIgnored(error) => error,
            _ => unreachable!("observe-intruder input only yields an ignored contract error"),
        }
    }

    fn validate_address(&mut self, input: ValidateAddressInput) -> ValidateAddressOutcome {
        ValidateAddressSession::new().advance(input)
    }

    fn read_binding(&mut self, input: Scope) -> StoreReadOutcome {
        StoreReadTask::new(&self.store).run(&input)
    }

    fn confirm_rebind(&mut self, input: RebindConfirmation) -> ProcessResult<ConfirmationOutcome> {
        ConfirmRebindTask::new(self.terminal.as_mut())
            .run(&input)
            .result
    }

    fn store_binding(&mut self, input: ConditionalWriteProposal) -> StoreTaskOutcome {
        StoreWriteTask::new(&self.store).run(&input)
    }

    fn collect_portfolio(
        &mut self,
        _task: TaskDescriptor,
        input: PortfolioReadRequest,
    ) -> ExternalEvidence {
        // The Host wiring maps the component's neutral section requirement to
        // this section-source read request before reaching the adapter.
        let read_at = input.target.read_started_at;
        if input.target.scope.network != Network::MainnetBeta {
            let offline = http::RejectedHttpTransport;
            return PortfolioTask::new(
                &offline,
                self.portfolio_config.clone(),
                &self.mint_decimals,
            )
            .run(&input, read_at)
            .evidence;
        }
        let task = PortfolioTask::new(
            self.portfolio_transport.as_ref(),
            self.portfolio_config.clone(),
            &self.mint_decimals,
        );
        task.run(&input, read_at).evidence
    }

    fn collect_klend(
        &mut self,
        _task: TaskDescriptor,
        input: KlendReadRequest,
    ) -> ExternalEvidence {
        if input.target.scope.network != Network::MainnetBeta {
            let mut source = UnsupportedKlendSource;
            return KlendTask::new(&mut source).run(&input);
        }
        let mut task = KlendTask::new(self.klend_source.as_mut());
        task.run(&input)
    }

    fn collect_metrics(
        &mut self,
        _task: TaskDescriptor,
        input: MetricsReadRequest,
    ) -> ExternalEvidence {
        // The Host wiring maps the component's neutral field-supplement
        // requirement to this field-source read request before reaching the
        // adapter.
        if input.target.scope.network != Network::MainnetBeta {
            let source = UnsupportedMetricsSource;
            return MetricsReadTask::new(&source, &self.field_catalog)
                .run(input)
                .collection
                .evidence;
        }
        MetricsReadTask::new(self.metrics_source.as_ref(), &self.field_catalog)
            .run(input)
            .collection
            .evidence
    }

    fn project_output(
        &mut self,
        _task: TaskDescriptor,
        input: OutputRequest,
    ) -> ProcessResult<RenderedOutput> {
        OutputProjectionTask::run(input).result
    }

    fn signer_identity(
        &mut self,
        _socket: &SignerSocketPath,
    ) -> Result<SignerIdentity, WriteErrorCode> {
        Err(WriteErrorCode::UnsupportedOperation)
    }
    fn sign_message(
        &mut self,
        _task: TaskDescriptor,
        _request_id: RequestId,
        _message: &UnsignedMessage,
        _context: &str,
        _expected_signer: &SignerPublicKey,
    ) -> Result<SignedMessage, WriteErrorCode> {
        Err(WriteErrorCode::UnsupportedOperation)
    }

    fn assemble_signed_transaction(
        &mut self,
        _request: AssembleRequest,
    ) -> Result<SignedTransaction, WriteErrorCode> {
        Err(WriteErrorCode::UnsupportedOperation)
    }

    fn submit_transaction(
        &mut self,
        _task: TaskDescriptor,
        _signed: &SignedTransaction,
    ) -> Result<SendOutcome, WriteErrorCode> {
        Err(WriteErrorCode::UnsupportedOperation)
    }

    fn resend_transaction(
        &mut self,
        _signed: &SignedTransaction,
    ) -> Result<SendOutcome, WriteErrorCode> {
        Err(WriteErrorCode::UnsupportedOperation)
    }

    fn signature_status(
        &mut self,
        _task: TaskDescriptor,
        _signature: &SignatureBytes,
    ) -> Result<SignatureStatus, WriteErrorCode> {
        Err(WriteErrorCode::UnsupportedOperation)
    }
    fn position_execution_authority(&mut self) -> PositionExecutionAuthority {
        self.execution_wiring.authority()
    }

    fn position_load_preview(
        &mut self,
        task: TaskDescriptor,
        digest: ConfirmationDigest,
        now: Timestamp,
    ) -> Result<PreviewRecord, PositionError> {
        if self.position_execution_authority() != PositionExecutionAuthority::ExplicitlyAuthorized {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::load_preview(&self.store, task, digest, now, &mut self.execution)
    }

    fn position_claim_preview(
        &mut self,
        task: TaskDescriptor,
        digest: ConfirmationDigest,
        expected_revision: Revision,
        now: Timestamp,
    ) -> Result<PreviewRecord, PositionError> {
        if self.position_execution_authority() != PositionExecutionAuthority::ExplicitlyAuthorized {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::claim_preview(
            &self.store,
            task,
            digest,
            expected_revision,
            now,
            &mut self.execution,
        )
    }

    fn position_signer_identity(
        &mut self,
        task: TaskDescriptor,
    ) -> Result<SignerPublicKey, PositionError> {
        if self.position_execution_authority() != PositionExecutionAuthority::ExplicitlyAuthorized {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::signer_identity(task, self.signer_socket.as_ref())
    }

    fn position_signer_request(
        &mut self,
        task: TaskDescriptor,
        input: (UnsignedMessage, RequestId, String),
    ) -> Result<uniclaviger_data::signer::SignMessageRequest, PositionError> {
        if self.position_execution_authority() != PositionExecutionAuthority::ExplicitlyAuthorized {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::prepare_signer_request(task, input)
    }

    fn position_sign_message(
        &mut self,
        task: TaskDescriptor,
        request: uniclaviger_data::signer::SignMessageRequest,
        expected_signer: &SignerPublicKey,
    ) -> Result<SignedMessage, PositionError> {
        if self.position_execution_authority() != PositionExecutionAuthority::ExplicitlyAuthorized {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::sign_message(task, self.signer_socket.as_ref(), request, expected_signer)
    }

    fn position_assemble_signed(
        &mut self,
        task: TaskDescriptor,
        message: &UnsignedMessage,
        signed: &SignedMessage,
    ) -> Result<SignedTransaction, PositionError> {
        if self.position_execution_authority() != PositionExecutionAuthority::ExplicitlyAuthorized {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::assemble_signed(task, message, signed, &mut self.execution)
    }

    #[allow(clippy::too_many_arguments)]
    fn position_record_signature(
        &mut self,
        task: TaskDescriptor,
        digest: ConfirmationDigest,
        expected_revision: Revision,
        signature: SignatureBytes,
        stage: uniclaviger_store::PreviewSignatureStage,
        now: Timestamp,
    ) -> Result<PreviewRecord, PositionError> {
        if self.position_execution_authority() != PositionExecutionAuthority::ExplicitlyAuthorized {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::record_signature(
            &self.store,
            task,
            digest,
            expected_revision,
            signature,
            stage,
            now,
            &mut self.execution,
        )
    }

    fn position_broadcast(
        &mut self,
        task: TaskDescriptor,
        signed: &SignedTransaction,
    ) -> Result<SendOutcome, PositionError> {
        if self.position_execution_authority() != PositionExecutionAuthority::ExplicitlyAuthorized {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::broadcast(
            &mut self.execution,
            &self.store,
            task,
            signed,
            self.write_transport.as_ref(),
            self.write_rpc_url.as_deref(),
        )
    }

    fn position_resend(
        &mut self,
        task: TaskDescriptor,
        signed: &SignedTransaction,
    ) -> Result<SendOutcome, PositionError> {
        if self.position_execution_authority() != PositionExecutionAuthority::ExplicitlyAuthorized {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::resend(
            &mut self.execution,
            task,
            signed,
            self.write_transport.as_ref(),
            self.write_rpc_url.as_deref(),
        )
    }

    fn position_signature_status(
        &mut self,
        task: TaskDescriptor,
        signature: &SignatureBytes,
    ) -> Result<PositionStatus, PositionError> {
        if self.position_execution_authority() != PositionExecutionAuthority::ExplicitlyAuthorized {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::signature_status(
            &mut self.execution,
            &self.store,
            task,
            signature,
            self.write_transport.as_ref(),
            self.write_rpc_url.as_deref(),
        )
    }

    fn position_block_height(&mut self, task: TaskDescriptor) -> Result<u64, PositionError> {
        if self.position_execution_authority() != PositionExecutionAuthority::ExplicitlyAuthorized {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::block_height(
            task,
            self.write_transport.as_ref(),
            self.write_rpc_url.as_deref(),
        )
    }
}

struct OfflineSolanaTransport;

impl SolanaRpcTransport for OfflineSolanaTransport {
    fn post(
        &self,
        _request: &uniclaviger_tx_submit::RpcHttpRequest,
    ) -> Result<uniclaviger_tx_submit::RpcHttpResponse, uniclaviger_tx_submit::RpcTransportError>
    {
        Err(uniclaviger_tx_submit::RpcTransportError::ConnectionFailed)
    }
}

struct OfflineKlendSource;

impl KlendAccountSource for OfflineKlendSource {
    fn scan_program_accounts(&mut self, _query: &AccountScanQuery) -> ScanPage {
        ScanPage::Failed {
            reason: StopReason::SourceFailed,
            context_slot: None,
        }
    }

    fn get_account(&mut self, _address: &AccountId) -> AccountResponse {
        AccountResponse::Failed {
            reason: StopReason::SourceFailed,
            context_slot: None,
        }
    }
}

struct UnsupportedKlendSource;

impl KlendAccountSource for UnsupportedKlendSource {
    fn scan_program_accounts(&mut self, _query: &AccountScanQuery) -> ScanPage {
        ScanPage::Failed {
            reason: StopReason::Unsupported,
            context_slot: None,
        }
    }

    fn get_account(&mut self, _address: &AccountId) -> AccountResponse {
        AccountResponse::Failed {
            reason: StopReason::Unsupported,
            context_slot: None,
        }
    }
}

struct UnsupportedMetricsSource;

impl MetricsSource for UnsupportedMetricsSource {
    fn lookup(&self, _key: &PositionKey, _field: &FieldId) -> MetricLookup {
        MetricLookup::Failed {
            stop: StopReason::Unsupported,
            detail: "requested network has no trusted metrics source mapping; mainnet was not substituted"
                .to_string(),
        }
    }
}
