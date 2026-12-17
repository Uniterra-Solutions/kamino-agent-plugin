//! Failure injection for every plugin: timeout, refusal, error format and
//! partial success once each, plus store failure preservation and terminal
//! stream failures. No test waits, sleeps or touches real network/config.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::{JSON_SCHEMA_VERSION, PAGE_VERSION};
use kamino_agent_data::shapes::*;
use kamino_agent_plugins::klend::{
    AccountResponse, KlendAccountSource, KlendTask, RawRpcAccount, ScanPage, klend_read_flow,
};
use kamino_agent_plugins::metrics::{
    MetricFact, MetricQuality, MetricTable, MetricsReadTask, metrics_read_flow,
};
use kamino_agent_plugins::portfolio::{
    HttpRequest, HttpResponse, HttpTransport, PortfolioConfig, PortfolioTask, TransportError,
    portfolio_read_flow,
};
use kamino_agent_plugins::store::{LocalStore, StoreWriteTask, store_write_flow};
use kamino_agent_plugins::terminal::input::ConfirmationInputTask;
use kamino_agent_plugins::terminal::{
    TerminalIo, output_projection_flow, output_write_flow, read_address_candidate,
    write_rendered_output_task,
};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const NOW: i64 = 1_700_000_000_000;
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-failure", Network::MainnetBeta)
}

fn target() -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-failure".to_string()),
        scope: scope(),
        wallet: wallet(WALLET_A),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

// ---------------------------------------------------------------------------
// Portfolio
// ---------------------------------------------------------------------------

struct FnTransport<F>(F);

impl<F> HttpTransport for FnTransport<F>
where
    F: Fn(&HttpRequest) -> Result<HttpResponse, TransportError>,
{
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        (self.0)(request)
    }
}

fn section_from_url(url: &str) -> String {
    url.split("section=")
        .nth(1)
        .unwrap_or_else(|| panic!("missing section in {url}"))
        .split('&')
        .next()
        .unwrap()
        .to_string()
}

fn empty_section_body(section: &str) -> String {
    format!(
        r#"{{"section":"{section}","indexed":true,"appliedSlot":10,"minSlot":10,"records":[]}}"#
    )
}

#[test]
fn portfolio_timeout_refusal_error_format_and_partial_success() {
    let config = PortfolioConfig::new("https://failure.test/v1");
    let read_at = Timestamp::from_millis(NOW);

    let timeout_request = PortfolioReadRequest {
        target: target(),
        sections: vec![PortfolioSection::Lending],
    };
    let timeout = PortfolioTask::new(
        &FnTransport(|_: &HttpRequest| Err(TransportError::Timeout)),
        config.clone(),
    )
    .run(&timeout_request, read_at);
    assert_eq!(
        timeout.terminal,
        portfolio_read_flow::State::UnavailableTimeout
    );
    assert_eq!(timeout.result_class.terminal_state(), timeout.terminal);
    assert_eq!(timeout.evidence.outcome, EvidenceOutcome::TimedOut);
    assert!(
        timeout
            .evidence
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::Timeout)
    );

    let refusal = PortfolioTask::new(
        &FnTransport(|_: &HttpRequest| Ok(HttpResponse::new(403, ""))),
        config.clone(),
    )
    .run(&timeout_request, read_at);
    assert_eq!(refusal.terminal, portfolio_read_flow::State::Refused);
    assert_eq!(refusal.evidence.outcome, EvidenceOutcome::Rejected);
    assert!(
        refusal
            .evidence
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::SourceRejected)
    );

    let error_format = PortfolioTask::new(
        &FnTransport(|_: &HttpRequest| Ok(HttpResponse::ok("{ malformed"))),
        config.clone(),
    )
    .run(&timeout_request, read_at);
    assert_eq!(error_format.terminal, portfolio_read_flow::State::Failed);
    assert_eq!(error_format.evidence.outcome, EvidenceOutcome::Failed);
    assert!(!error_format.evidence.unexamined.is_empty());

    let partial_request = PortfolioReadRequest {
        target: target(),
        sections: vec![PortfolioSection::Lending, PortfolioSection::Earn],
    };
    let partial = PortfolioTask::new(
        &FnTransport(move |request: &HttpRequest| {
            let section = section_from_url(&request.url);
            if section == "lending" {
                Ok(HttpResponse::ok(empty_section_body(&section)))
            } else {
                Err(TransportError::Timeout)
            }
        }),
        config,
    )
    .run(&partial_request, read_at);
    assert_eq!(
        partial.terminal,
        portfolio_read_flow::State::PartialEvidence
    );
    assert!(matches!(
        partial.evidence.outcome,
        EvidenceOutcome::Partial(_)
    ));
    assert_eq!(partial.evidence.sections.len(), 2);
    assert_eq!(partial.evidence.unexamined.len(), 1);
}

// ---------------------------------------------------------------------------
// KLend
// ---------------------------------------------------------------------------

struct ScriptedSource {
    pages: VecDeque<ScanPage>,
}

impl KlendAccountSource for ScriptedSource {
    fn scan_program_accounts(
        &mut self,
        _program_id: &AccountId,
        _cursor: Option<&str>,
    ) -> ScanPage {
        self.pages
            .pop_front()
            .unwrap_or(ScanPage::Failed(StopReason::SourceFailed))
    }

    fn get_account(&mut self, _address: &AccountId) -> AccountResponse {
        AccountResponse::NotFound
    }
}

fn klend_request() -> KlendReadRequest {
    KlendReadRequest {
        target: target(),
        program_id: AccountId::new(PROGRAM_ID),
    }
}

fn run_klend(page: ScanPage) -> kamino_agent_plugins::klend::KlendTaskOutcome {
    let mut source = ScriptedSource {
        pages: VecDeque::from([page]),
    };
    KlendTask::new(&mut source).run(&klend_request())
}

#[test]
fn klend_timeout_refusal_error_format_and_partial_success() {
    let timeout = run_klend(ScanPage::Failed(StopReason::Timeout));
    assert_eq!(timeout.terminal, klend_read_flow::State::UnavailableTimeout);
    assert_eq!(timeout.result_class.terminal_state(), timeout.terminal);
    assert_eq!(timeout.evidence.outcome, EvidenceOutcome::TimedOut);

    let refusal = run_klend(ScanPage::Failed(StopReason::Rejected));
    assert_eq!(refusal.terminal, klend_read_flow::State::Refused);
    assert_eq!(refusal.evidence.outcome, EvidenceOutcome::Rejected);

    let malformed = RawRpcAccount {
        address: AccountId::new("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT".to_string()),
        owner: AccountId::new(PROGRAM_ID.to_string()),
        data: vec![0_u8; 16],
        slot: None,
    };
    let error_format = run_klend(ScanPage::Page {
        accounts: vec![malformed],
        next_cursor: None,
    });
    assert_eq!(error_format.terminal, klend_read_flow::State::Undecidable);
    assert_eq!(error_format.evidence.outcome, EvidenceOutcome::Failed);
    assert!(
        error_format
            .evidence
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::DecodeFailure)
    );

    let partial = run_klend(ScanPage::Interrupted {
        accounts: Vec::new(),
        reason: StopReason::PaginationInterrupted,
    });
    assert_eq!(
        partial.terminal,
        klend_read_flow::State::EvidenceWithDifferences
    );
    assert_eq!(
        partial.evidence.outcome,
        EvidenceOutcome::Partial(StopReason::PaginationInterrupted)
    );
    assert!(!partial.evidence.unexamined.is_empty());
}

// ---------------------------------------------------------------------------
// Metrics
// ---------------------------------------------------------------------------

fn metric_key() -> PositionKey {
    PositionKey::obligation(
        Network::MainnetBeta,
        wallet(WALLET_A),
        EquityKind::Multiply,
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
        "jwV7SyvqCSrVcKibYvurCCWr7DUmT7yRYPmY9QwvrGo",
    )
}

fn metric_request(fields: &[&str]) -> MetricsReadRequest {
    MetricsReadRequest {
        target: target(),
        requests: vec![FieldRequest {
            target: target(),
            key: metric_key(),
            fields: fields.iter().map(|field| FieldId::new(*field)).collect(),
            pricing: PricingBasis {
                currency: Currency::Usd,
                period: ObservationPeriod::AllTime,
            },
        }],
    }
}

fn metric_fact(field: &str, value: &str, unit: Unit) -> MetricFact {
    MetricFact {
        observation: Observation {
            key: metric_key(),
            line: None,
            field: FieldId::new(field),
            value: ObservationValue::Decimal(ExactDecimal::parse(value).unwrap()),
            unit,
            source: SourceRef {
                origin: SourceOrigin::MetricsApi,
                locator: "injected-metrics".to_string(),
            },
            observed_at: Timestamp::from_millis(NOW),
            data_time: None,
            slot: None,
        },
        basis: PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::AllTime,
        },
        quality: MetricQuality::Complete,
    }
}

#[test]
fn metrics_timeout_refusal_error_format_and_partial_success() {
    let mut timeout_table = MetricTable::new();
    timeout_table.fail(
        metric_key(),
        FieldId::new("multiply.pnl"),
        StopReason::Timeout,
        "metrics timed out",
    );
    let timeout = MetricsReadTask::new(&timeout_table).run(metric_request(&["multiply.pnl"]));
    assert_eq!(
        timeout.terminal,
        metrics_read_flow::State::UnavailableTimeout
    );
    assert_eq!(timeout.result_class.terminal_state(), timeout.terminal);
    assert_eq!(
        timeout.collection.evidence.outcome,
        EvidenceOutcome::TimedOut
    );

    let mut refusal_table = MetricTable::new();
    refusal_table.fail(
        metric_key(),
        FieldId::new("multiply.pnl"),
        StopReason::Rejected,
        "source refused",
    );
    let refusal = MetricsReadTask::new(&refusal_table).run(metric_request(&["multiply.pnl"]));
    assert_eq!(refusal.terminal, metrics_read_flow::State::Refused);
    assert_eq!(
        refusal.collection.evidence.outcome,
        EvidenceOutcome::Rejected
    );

    // Wrong source unit is an error-format contract violation.
    let mut error_table = MetricTable::new();
    error_table.insert(metric_fact("multiply.net_value", "5", Unit::Text));
    let error_format =
        MetricsReadTask::new(&error_table).run(metric_request(&["multiply.net_value"]));
    assert_eq!(error_format.terminal, metrics_read_flow::State::Refused);
    assert_eq!(
        error_format.collection.evidence.outcome,
        EvidenceOutcome::Rejected
    );
    assert!(
        error_format
            .collection
            .evidence
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::ContractViolation)
    );

    let mut partial_table = MetricTable::new();
    partial_table.insert(metric_fact("multiply.net_value", "500", Unit::Usd));
    partial_table.fail(
        metric_key(),
        FieldId::new("multiply.pnl"),
        StopReason::Timeout,
        "metrics timed out",
    );
    let partial = MetricsReadTask::new(&partial_table)
        .run(metric_request(&["multiply.net_value", "multiply.pnl"]));
    assert_eq!(partial.terminal, metrics_read_flow::State::PartialAnswers);
    assert_eq!(
        partial.collection.evidence.outcome,
        EvidenceOutcome::Partial(StopReason::Timeout)
    );
    assert!(
        partial
            .collection
            .evidence
            .observations
            .iter()
            .any(|observation| observation.field.as_str() == "multiply.net_value")
    );
}

// ---------------------------------------------------------------------------
// Store and terminal
// ---------------------------------------------------------------------------

struct TempDir {
    path: std::path::PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "kamino-agent-plugins-failure-{label}-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[test]
fn store_write_failure_never_overwrites_existing_setting() {
    let dir = TempDir::new("store");
    let store = LocalStore::new(&dir.path);
    let proposal_a = ConditionalWriteProposal {
        scope: scope(),
        expected_revision: Revision(0),
        change: BindingChange::Set(wallet(WALLET_A)),
    };
    assert_eq!(
        StoreWriteTask::new(&store).run(&proposal_a).result,
        StoreWriteResult::Applied(Revision(1))
    );
    let path = store.binding_file_path(&scope());
    let before = std::fs::read(&path).unwrap();

    // Root replaced by a regular file: directory preparation fails before any
    // lock, write, replace or removal.
    let blocked = TempDir::new("blocked");
    let blocked_root = blocked.path.join("not-a-directory");
    std::fs::write(&blocked_root, b"file").unwrap();
    let blocked_store = LocalStore::new(blocked_root);
    let blocked_proposal = ConditionalWriteProposal {
        scope: scope(),
        expected_revision: Revision(0),
        change: BindingChange::Set(wallet(WALLET_B)),
    };
    let outcome = StoreWriteTask::new(&blocked_store).run(&blocked_proposal);
    assert_eq!(outcome.terminal, store_write_flow::State::NotSubmitted);
    assert_eq!(outcome.result_class.terminal_state(), outcome.terminal);
    assert!(matches!(outcome.result, StoreWriteResult::NotSubmitted(_)));

    // A conflicting revision on the real store leaves the file byte-identical.
    let conflict = StoreWriteTask::new(&store).run(&ConditionalWriteProposal {
        scope: scope(),
        expected_revision: Revision(0),
        change: BindingChange::Set(wallet(WALLET_B)),
    });
    assert_eq!(conflict.terminal, store_write_flow::State::Conflict);
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

struct FailingIo {
    fail_prompt: bool,
    fail_read: bool,
    fail_output: bool,
    line: Option<String>,
}

impl TerminalIo for FailingIo {
    fn write_prompt(&mut self, _prompt: &str) -> Result<(), SafeError> {
        if self.fail_prompt {
            return Err(SafeError::new(SafeErrorCode::OutputFailed, "prompt failed"));
        }
        Ok(())
    }

    fn read_line(&mut self) -> Result<Option<String>, SafeError> {
        if self.fail_read {
            return Err(SafeError::new(SafeErrorCode::InvalidInput, "read failed"));
        }
        Ok(self.line.take())
    }

    fn write_output(&mut self, _content: &str) -> Result<(), SafeError> {
        if self.fail_output {
            return Err(SafeError::new(SafeErrorCode::OutputFailed, "write failed"));
        }
        Ok(())
    }
}

#[test]
fn terminal_input_and_output_failures_map_to_declared_classes() {
    let mut prompt_failure = FailingIo {
        fail_prompt: true,
        fail_read: false,
        fail_output: false,
        line: None,
    };
    let outcome = read_address_candidate(&mut prompt_failure);
    assert_eq!(outcome.terminal.name(), "Failed");
    assert!(matches!(outcome.result, ProcessResult::Failed(_)));

    let mut read_failure = FailingIo {
        fail_prompt: false,
        fail_read: true,
        fail_output: false,
        line: None,
    };
    let outcome = read_address_candidate(&mut read_failure);
    assert_eq!(outcome.terminal.name(), "Failed");

    let mut eof = FailingIo {
        fail_prompt: false,
        fail_read: false,
        fail_output: false,
        line: None,
    };
    let outcome = read_address_candidate(&mut eof);
    assert_eq!(outcome.terminal.name(), "Refused");

    let mut confirmation = FailingIo {
        fail_prompt: false,
        fail_read: true,
        fail_output: false,
        line: None,
    };
    let outcome = ConfirmationInputTask::new(&mut confirmation).run(&RebindConfirmation {
        scope: scope(),
        current: wallet(WALLET_A),
        proposed: wallet(WALLET_B),
    });
    assert_eq!(outcome.terminal.name(), "Failed");

    let rendered = RenderedOutput {
        mode: OutputMode::Json,
        content: "{}".to_string(),
    };
    let mut output_failure = FailingIo {
        fail_prompt: false,
        fail_read: false,
        fail_output: true,
        line: None,
    };
    let outcome = write_rendered_output_task(&mut output_failure, &rendered);
    assert_eq!(outcome.terminal, output_write_flow::State::Failed);
    assert!(matches!(outcome.result, ProcessResult::Failed(_)));

    // Projection itself remains deterministic and has no hidden failure path.
    let projection = kamino_agent_plugins::terminal::OutputProjectionTask::run(OutputRequest {
        report: Report {
            schema_version: FormatVersion::new(JSON_SCHEMA_VERSION),
            command: CommandKind::ViewBinding,
            binding: Binding::unbound(Revision::INITIAL),
            scope: Some(scope()),
            target: None,
            observed_at: Timestamp::from_millis(NOW),
            slot_range: None,
            scope_version: PageVersion::new(PAGE_VERSION),
            status: Completeness::Complete,
            coverage: Coverage {
                sections: Vec::new(),
                accounts: Vec::new(),
                conflicts: Vec::new(),
                slot_range: None,
            },
            groups: Vec::new(),
            positions: Vec::new(),
            issues: Vec::new(),
        },
        mode: OutputMode::Text,
    });
    assert_eq!(
        projection.terminal,
        output_projection_flow::State::TextRendered
    );
    assert!(matches!(projection.result, ProcessResult::Completed(_)));
}
