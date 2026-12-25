//! Concrete task runners wired by the Host.
//!
//! These adapters own plugin I/O (local setting store, HTTP transport, KLend
//! account source, metrics source, terminal confirmation). The Host itself
//! only dispatches declared tasks by value and never reads files, sockets or
//! the hidden clock.

use kamino_agent_component_positions_query::query_task::{
    QueryReply, QueryTaskInput, QueryTaskOutcome, QueryTaskSession,
};
use kamino_agent_component_task_contract::contracts::*;
use kamino_agent_component_wallet_binding::binding_task::{
    AddressValidationTask, BindingTaskInput, BindingTaskOutcome, BindingTaskSession,
};
use kamino_agent_component_write_transaction::PositionExecutionAuthority;
use kamino_agent_data::contracts::*;
use kamino_agent_data::position::{PositionError, PositionStatus, PreviewRecord};
use kamino_agent_data::shapes::*;

use kamino_agent_data::signer::{SignedMessage, SignerIdentity};
use kamino_agent_data::write::{
    ConfirmationDigest, MessageDigest, ObligationResolution, ObligationSnapshot, Preview,
    RentEstimate, ReserveSnapshot, SignatureBytes, SignedTransaction, SignerPublicKey,
    SignerSocketPath, SimulationOutcome, TransactionPlan, UnsignedMessage, WriteErrorCode,
    WriteReport,
};
use kamino_agent_plugin_klend::{
    AccountResponse, AccountScanQuery, DepositPlanRequest, KlendAccountSource, KlendCollateralTask,
    KlendTask, ObligationDiscoveryRequest, ObligationTargetRequest, ReserveTargetRequest, ScanPage,
    WithdrawPlanRequest,
};
use kamino_agent_plugin_metrics::{
    HttpTransport as MetricsHttpTransport, MetricLookup, MetricTable, MetricsConfig,
    MetricsHttpSource, MetricsReadTask, MetricsSource,
};
use kamino_agent_plugin_portfolio::{
    HttpRequest, HttpResponse, HttpTransport, PortfolioConfig, PortfolioTask, TransportError,
};
use kamino_agent_plugin_rpc::{PositionReadEndpoint, RpcTransport};
use kamino_agent_plugin_solana_tx::{AssembleRequest, CompileRequest, TransactionCompiler};
use kamino_agent_plugin_store::{LocalStore, StoreReadTask, StoreWriteTask};
use kamino_agent_plugin_terminal::{
    ConfirmationInputTask, OutputProjectionTask, StdioTerminal, TerminalIo,
};
use kamino_agent_plugin_terminal::{WritePreviewProjectionTask, WriteReportProjectionTask};
use kamino_agent_plugin_tx_submit::{
    Blockhash, Commitment, SendOutcome, SignatureStatus, SolanaRpcTransport, TxSubmitConfig,
    TxSubmitTask,
};

use super::http;
use super::rpc::{self, HostKlendSource};
use super::{HostConfig, HostSleeper, HostTasks};

mod authorization;
mod execution;

/// Concrete task runner for the real CLI and offline acceptance harnesses.
pub struct RealTaskRunner {
    store: LocalStore,
    portfolio_transport: Box<dyn HttpTransport>,
    portfolio_config: PortfolioConfig,
    klend_source: Box<dyn KlendAccountSource>,
    metrics_source: Box<dyn MetricsSource>,
    terminal: Box<dyn TerminalIo>,
    binding_session: BindingTaskSession,
    query_session: QueryTaskSession,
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
        Self {
            store,
            portfolio_transport: Box::new(OfflineHttpTransport),
            portfolio_config: PortfolioConfig::default(),
            klend_source: Box::new(OfflineKlendSource),
            metrics_source: Box::new(MetricTable::new()),
            terminal: Box::new(StdioTerminal),
            binding_session: BindingTaskSession::new(),
            query_session: QueryTaskSession::new(),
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
            config.rpc_url.clone(),
            rpc_transport,
            config.retry_policy,
            sleeper,
        );
        let portfolio_config = match config.portfolio_url.clone() {
            Some(url) => PortfolioConfig::new(url),
            None => PortfolioConfig::default(),
        };
        let metrics_config = match config.metrics_url.clone() {
            Some(url) => MetricsConfig::new(url),
            None => MetricsConfig::default(),
        };
        let metrics_source = MetricsHttpSource::new(metrics_transport, metrics_config);
        Self {
            store,
            portfolio_transport,
            portfolio_config,
            klend_source: Box::new(klend_source),
            metrics_source: Box::new(metrics_source),
            terminal: Box::new(StdioTerminal),
            binding_session: BindingTaskSession::new(),
            query_session: QueryTaskSession::new(),
            write_transport: rpc::ureq_solana_transport(config.rpc_timeout),
            write_rpc_url: config.rpc_url.clone(),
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
        Self {
            store,
            portfolio_transport: Box::new(OfflineHttpTransport),
            portfolio_config: PortfolioConfig::default(),
            klend_source: Box::new(OfflineKlendSource),
            metrics_source: Box::new(MetricTable::new()),
            terminal: Box::new(StdioTerminal),
            binding_session: BindingTaskSession::new(),
            query_session: QueryTaskSession::new(),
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
        Self {
            store,
            portfolio_transport,
            portfolio_config,
            klend_source,
            metrics_source,
            terminal,
            binding_session: BindingTaskSession::new(),
            query_session: QueryTaskSession::new(),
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

    fn write_tx_config(&self) -> Result<TxSubmitConfig, WriteErrorCode> {
        let url = self
            .write_rpc_url
            .clone()
            .ok_or(WriteErrorCode::ContractViolation)?;
        TxSubmitConfig::new(Network::MainnetBeta, url, Commitment::Confirmed)
            .map_err(|_| WriteErrorCode::ContractViolation)
    }
}

impl HostTasks for RealTaskRunner {
    fn binding_task(
        &mut self,
        _task: TaskDescriptor,
        input: BindingTaskInput,
    ) -> BindingTaskOutcome {
        self.binding_session.advance(input)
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

    fn validate_address(
        &mut self,
        _task: TaskDescriptor,
        input: AddressCandidate,
    ) -> ProcessResult<WalletAddress> {
        AddressValidationTask::run(input)
    }

    fn read_binding(&mut self, _task: TaskDescriptor, input: Scope) -> ProcessResult<Binding> {
        StoreReadTask::new(&self.store).run(&input).result
    }

    fn confirm_rebind(
        &mut self,
        _task: TaskDescriptor,
        input: RebindConfirmation,
    ) -> ProcessResult<ConfirmationOutcome> {
        ConfirmationInputTask::new(self.terminal.as_mut())
            .run(&input)
            .result
    }

    fn store_binding(
        &mut self,
        task: TaskDescriptor,
        input: ConditionalWriteProposal,
    ) -> StoreWriteResult {
        if task.kind != TaskKind::StoreBinding
            || task.authority != WriteAuthority::HostExclusiveSharedWrite
        {
            return StoreWriteResult::NotSubmitted(SafeError::new(
                SafeErrorCode::ContractViolation,
                "store task declaration lacks shared write authority",
            ));
        }
        StoreWriteTask::new(&self.store).run(&input).result
    }

    fn collect_portfolio(
        &mut self,
        _task: TaskDescriptor,
        input: PortfolioReadRequest,
    ) -> ExternalEvidence {
        let read_at = input.target.read_started_at;
        if input.target.scope.network != Network::MainnetBeta {
            let offline = OfflineHttpTransport;
            return PortfolioTask::new(&offline, self.portfolio_config.clone())
                .run(&input, read_at)
                .evidence;
        }
        let task = PortfolioTask::new(
            self.portfolio_transport.as_ref(),
            self.portfolio_config.clone(),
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
            return KlendTask::new(&mut source).run(&input).evidence;
        }
        let mut task = KlendTask::new(self.klend_source.as_mut());
        task.run(&input).evidence
    }

    fn collect_metrics(
        &mut self,
        _task: TaskDescriptor,
        input: MetricsReadRequest,
    ) -> ExternalEvidence {
        if input.target.scope.network != Network::MainnetBeta {
            let source = UnsupportedMetricsSource;
            return MetricsReadTask::new(&source).run(input).collection.evidence;
        }
        MetricsReadTask::new(self.metrics_source.as_ref())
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

    fn discover_klend_obligations(
        &mut self,
        _task: TaskDescriptor,
        request: ObligationDiscoveryRequest,
    ) -> Result<ObligationResolution, WriteErrorCode> {
        KlendCollateralTask::new(self.klend_source.as_mut()).discover_obligations(&request)
    }

    fn read_reserve_target(
        &mut self,
        _task: TaskDescriptor,
        request: ReserveTargetRequest,
    ) -> Result<ReserveSnapshot, WriteErrorCode> {
        KlendCollateralTask::new(self.klend_source.as_mut()).read_reserve_target(&request)
    }

    fn read_obligation_target(
        &mut self,
        _task: TaskDescriptor,
        request: ObligationTargetRequest,
    ) -> Result<ObligationSnapshot, WriteErrorCode> {
        KlendCollateralTask::new(self.klend_source.as_mut()).read_obligation_target(&request)
    }

    fn read_rent_exemption(
        &mut self,
        bytes: u32,
        slot: Slot,
    ) -> Result<RentEstimate, WriteErrorCode> {
        let config = self.write_tx_config()?;
        let task = TxSubmitTask::new(self.write_transport.as_ref(), &config);
        let outcome = task
            .get_minimum_balance_for_rent_exemption(bytes)
            .into_result()
            .map_err(|error| match error.write_error_code() {
                WriteErrorCode::UnsupportedNetwork => WriteErrorCode::UnsupportedNetwork,
                _ => WriteErrorCode::RentEstimateUnavailable,
            })?;
        RentEstimate::new(outcome.lamports, outcome.bytes, slot)
            .map_err(|_| WriteErrorCode::RentEstimateUnavailable)
    }

    fn read_wallet_balance(&mut self, wallet: &WalletAddress) -> Option<u64> {
        let url = self.write_rpc_url.clone()?;
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "getBalance",
            "params": [wallet.as_str(), { "commitment": "confirmed" }],
        })
        .to_string();
        let response = self
            .write_transport
            .post(&kamino_agent_plugin_tx_submit::RpcHttpRequest { url, body })
            .ok()?;
        if !(200..=299).contains(&response.status) {
            return None;
        }
        let root: serde_json::Value = serde_json::from_str(&response.body).ok()?;
        root.get("result")?.get("value")?.as_u64()
    }

    fn plan_klend_deposit(
        &mut self,
        _task: TaskDescriptor,
        request: DepositPlanRequest,
    ) -> Result<TransactionPlan, WriteErrorCode> {
        KlendCollateralTask::new(self.klend_source.as_mut()).plan_deposit(&request)
    }

    fn plan_klend_withdraw(
        &mut self,
        _task: TaskDescriptor,
        request: WithdrawPlanRequest,
    ) -> Result<TransactionPlan, WriteErrorCode> {
        KlendCollateralTask::new(self.klend_source.as_mut()).plan_withdraw(&request)
    }

    fn latest_blockhash(&mut self) -> Result<Blockhash, WriteErrorCode> {
        let config = self.write_tx_config()?;
        let task = TxSubmitTask::new(self.write_transport.as_ref(), &config);
        task.get_latest_blockhash()
            .into_result()
            .map_err(|error| error.write_error_code())
    }

    fn compile_transaction(
        &mut self,
        _task: TaskDescriptor,
        request: CompileRequest,
    ) -> Result<(UnsignedMessage, MessageDigest), WriteErrorCode> {
        let outcome = TransactionCompiler::new().compile(&request);
        match (outcome.message, outcome.message_digest, outcome.error) {
            (Some(message), Some(digest), _) => Ok((message, digest)),
            (_, _, Some(error)) => Err(error.write_error_code()),
            _ => Err(WriteErrorCode::ContractViolation),
        }
    }

    fn simulate_transaction(
        &mut self,
        _task: TaskDescriptor,
        message: &UnsignedMessage,
    ) -> Result<SimulationOutcome, WriteErrorCode> {
        let config = self.write_tx_config()?;
        let task = TxSubmitTask::new(self.write_transport.as_ref(), &config);
        task.simulate_transaction(message)
            .into_result()
            .map_err(|error| match error.write_error_code() {
                WriteErrorCode::UnsupportedNetwork => WriteErrorCode::UnsupportedNetwork,
                WriteErrorCode::BlockhashExpired => WriteErrorCode::BlockhashExpired,
                _ => WriteErrorCode::SimulationFailed,
            })
    }

    fn fee_for_message(&mut self, message: &UnsignedMessage) -> Option<u64> {
        let config = self.write_tx_config().ok()?;
        let task = TxSubmitTask::new(self.write_transport.as_ref(), &config);
        task.get_fee_for_message(message)
            .into_result()
            .ok()
            .map(|quote| quote.lamports)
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

    fn block_height(&mut self) -> Result<u64, WriteErrorCode> {
        let config = self.write_tx_config()?;
        let task = TxSubmitTask::new(self.write_transport.as_ref(), &config);
        task.get_block_height()
            .into_result()
            .map_err(|error| error.write_error_code())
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
    ) -> Result<kamino_agent_data::signer::SignMessageRequest, PositionError> {
        if self.position_execution_authority() != PositionExecutionAuthority::ExplicitlyAuthorized {
            return Err(PositionError::ExecutionDisabled);
        }
        execution::prepare_signer_request(task, input)
    }

    fn position_sign_message(
        &mut self,
        task: TaskDescriptor,
        request: kamino_agent_data::signer::SignMessageRequest,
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
        stage: kamino_agent_plugin_store::PreviewSignatureStage,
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

    fn project_write_preview(
        &mut self,
        _task: TaskDescriptor,
        preview: Preview,
        mode: OutputMode,
    ) -> ProcessResult<RenderedOutput> {
        WritePreviewProjectionTask::run(&preview, mode)
    }

    fn project_write_report(
        &mut self,
        _task: TaskDescriptor,
        report: WriteReport,
        mode: OutputMode,
    ) -> ProcessResult<RenderedOutput> {
        WriteReportProjectionTask::run(&report, mode)
    }
}

struct OfflineSolanaTransport;

impl SolanaRpcTransport for OfflineSolanaTransport {
    fn post(
        &self,
        _request: &kamino_agent_plugin_tx_submit::RpcHttpRequest,
    ) -> Result<
        kamino_agent_plugin_tx_submit::RpcHttpResponse,
        kamino_agent_plugin_tx_submit::RpcTransportError,
    > {
        Err(kamino_agent_plugin_tx_submit::RpcTransportError::ConnectionFailed)
    }
}

struct OfflineHttpTransport;

impl HttpTransport for OfflineHttpTransport {
    fn send(&self, _request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        Err(TransportError::ConnectionFailed)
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
