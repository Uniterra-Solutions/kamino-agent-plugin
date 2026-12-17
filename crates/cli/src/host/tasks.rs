//! Concrete task runners wired by the Host.
//!
//! These adapters own plugin I/O (local setting store, HTTP transport, KLend
//! account source, metrics source, terminal confirmation). The Host itself
//! only dispatches declared tasks by value and never reads files, sockets or
//! the hidden clock.

use kamino_agent_components::binding::{
    BindingDecision, BindingIntent, PendingRebind, answer_confirmation, decide_binding,
    validate_public_address,
};
use kamino_agent_components::contracts::*;
use kamino_agent_data::contracts::*;
use kamino_agent_data::shapes::*;

use kamino_agent_plugins::klend::{AccountResponse, KlendAccountSource, KlendTask, ScanPage};
use kamino_agent_plugins::metrics::{MetricTable, MetricsReadTask, MetricsSource};
use kamino_agent_plugins::portfolio::{
    HttpRequest, HttpResponse, HttpTransport, PortfolioConfig, PortfolioTask, TransportError,
};
use kamino_agent_plugins::store::{LocalStore, StoreReadTask, StoreWriteTask};
use kamino_agent_plugins::terminal::input::{ConfirmationInputTask, StdioTerminal};
use kamino_agent_plugins::terminal::{OutputProjectionTask, TerminalIo};

use super::HostTasks;

/// Concrete task runner for the real CLI and offline acceptance harnesses.
pub struct RealTaskRunner {
    store: LocalStore,
    portfolio_transport: Box<dyn HttpTransport>,
    portfolio_config: PortfolioConfig,
    klend_source: Box<dyn KlendAccountSource>,
    metrics_source: Box<dyn MetricsSource>,
    terminal: Box<dyn TerminalIo>,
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
        }
    }
}

impl HostTasks for RealTaskRunner {
    fn validate_address(
        &mut self,
        _task: TaskDescriptor,
        input: AddressCandidate,
    ) -> ProcessResult<WalletAddress> {
        validate_public_address(input)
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

    fn decide_binding(
        &mut self,
        scope: Scope,
        intent: BindingIntent,
        read_result: ProcessResult<Binding>,
    ) -> BindingDecision {
        decide_binding(scope, intent, read_result)
    }

    fn answer_confirmation(
        &mut self,
        pending: &PendingRebind,
        result: ProcessResult<ConfirmationOutcome>,
    ) -> BindingDecision {
        answer_confirmation(pending, result)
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
    fn scan_program_accounts(
        &mut self,
        _program_id: &AccountId,
        _cursor: Option<&str>,
    ) -> ScanPage {
        ScanPage::Failed(StopReason::SourceFailed)
    }

    fn get_account(&mut self, _address: &AccountId) -> AccountResponse {
        AccountResponse::Failed(StopReason::SourceFailed)
    }
}
