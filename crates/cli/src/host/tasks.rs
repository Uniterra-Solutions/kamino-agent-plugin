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

use crate::klend::{AccountResponse, KlendAccountSource, ScanPage, collect_klend_evidence};
use crate::metrics::{MetricTable, MetricsSource, read_metrics};
use crate::portfolio::{
    HttpRequest, HttpResponse, HttpTransport, PortfolioConfig, TransportError, collect_portfolio,
};
use crate::store::LocalStore;
use crate::terminal::input::{StdioTerminal, parse_confirmation_answer};
use crate::terminal::{TerminalIo, project_output};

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
        match self.store.read_binding(&input) {
            Ok(binding) => ProcessResult::Completed(binding),
            Err(error) => ProcessResult::Failed(error),
        }
    }

    fn confirm_rebind(
        &mut self,
        _task: TaskDescriptor,
        input: RebindConfirmation,
    ) -> ProcessResult<ConfirmationOutcome> {
        let prompt = format!(
            "Change the bound public address for configuration {} on {}?\n\
             Current: {}\n\
             Proposed: {}\n\
             This changes only the local read-only query target; it does not prove ownership or grant signing authority.\n\
             Type yes to confirm or no to cancel: ",
            input.scope.config_id.0, input.scope.network, input.current, input.proposed
        );
        if let Err(error) = self.terminal.write_prompt(&prompt) {
            return ProcessResult::Failed(error);
        }
        match self.terminal.read_line() {
            Ok(Some(line)) => ProcessResult::Completed(parse_confirmation_answer(&line)),
            Ok(None) => ProcessResult::Completed(ConfirmationOutcome::Unconfirmed),
            Err(error) => ProcessResult::Failed(error),
        }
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
        self.store.apply_conditional(&input)
    }

    fn collect_portfolio(
        &mut self,
        _task: TaskDescriptor,
        input: PortfolioReadRequest,
    ) -> ExternalEvidence {
        let read_at = input.target.read_started_at;
        collect_portfolio(
            self.portfolio_transport.as_ref(),
            &self.portfolio_config,
            &input,
            read_at,
        )
    }

    fn collect_klend(
        &mut self,
        _task: TaskDescriptor,
        input: KlendReadRequest,
    ) -> ExternalEvidence {
        collect_klend_evidence(&input, self.klend_source.as_mut())
    }

    fn collect_metrics(
        &mut self,
        _task: TaskDescriptor,
        input: MetricsReadRequest,
    ) -> ExternalEvidence {
        read_metrics(input, self.metrics_source.as_ref())
    }

    fn project_output(
        &mut self,
        _task: TaskDescriptor,
        input: OutputRequest,
    ) -> ProcessResult<RenderedOutput> {
        project_output(input)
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
