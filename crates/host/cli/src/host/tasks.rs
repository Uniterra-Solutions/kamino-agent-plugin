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
use kamino_agent_data::contracts::*;
use kamino_agent_data::shapes::*;

use kamino_agent_plugin_klend::{
    AccountResponse, AccountScanQuery, KlendAccountSource, KlendTask, ScanPage,
};
use kamino_agent_plugin_metrics::{MetricTable, MetricsReadTask, MetricsSource};
use kamino_agent_plugin_portfolio::{
    HttpRequest, HttpResponse, HttpTransport, PortfolioConfig, PortfolioTask, TransportError,
};
use kamino_agent_plugin_store::{LocalStore, StoreReadTask, StoreWriteTask};
use kamino_agent_plugin_terminal::{
    ConfirmationInputTask, OutputProjectionTask, StdioTerminal, TerminalIo,
};

use super::HostTasks;

// T4 wires these declarations into the Host RPC transport; the references keep
// the selected blocking TLS client and RPC plugin declared on the Host crate.
const _: Option<kamino_agent_plugin_rpc::RpcCallRequest> = None;
const _: Option<ureq::Agent> = None;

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
        }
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
        let mut task = KlendTask::new(self.klend_source.as_mut());
        task.run(&input).evidence
    }

    fn collect_metrics(
        &mut self,
        _task: TaskDescriptor,
        input: MetricsReadRequest,
    ) -> ExternalEvidence {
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
