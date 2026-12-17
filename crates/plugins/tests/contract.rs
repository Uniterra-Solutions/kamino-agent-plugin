//! Contract tests for every plugin task machine.
//!
//! Each task machine is checked through its declared `MachineSpec`: the same
//! events, expected state transitions and terminal result classes are asserted
//! against declared tables, and replacement implementations are run through
//! the same task boundary to confirm the contract does not change.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};

use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::{JSON_SCHEMA_VERSION, PAGE_VERSION};
use kamino_agent_data::shapes::*;
use kamino_agent_kernel::{MachineSpec, validate_machine};
use kamino_agent_plugins::klend::{
    AccountResponse, KlendAccountSource, KlendTask, RawRpcAccount, ScanPage, klend_read_flow,
};
use kamino_agent_plugins::metrics::{
    MetricFact, MetricLookup, MetricQuality, MetricTable, MetricsReadTask, MetricsSource,
    metrics_read_flow,
};
use kamino_agent_plugins::portfolio::{
    HttpRequest, HttpResponse, HttpTransport, PortfolioConfig, PortfolioTask, TransportError,
    portfolio_read_flow,
};
use kamino_agent_plugins::store::{
    LocalStore, StoreReadTask, StoreWriteTask, store_read_flow, store_write_flow,
};
use kamino_agent_plugins::terminal::input::ConfirmationInputTask;
use kamino_agent_plugins::terminal::{
    OutputProjectionTask, TerminalIo, address_input_flow, confirmation_input_flow,
    output_projection_flow, output_write_flow, read_address_candidate, write_rendered_output_task,
};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const NOW: i64 = 1_700_000_000_000;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-contract", Network::MainnetBeta)
}

fn target() -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-contract".to_string()),
        scope: scope(),
        wallet: wallet(WALLET_A),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

fn assert_machine(name: &str, spec: &MachineSpec, path: &[&str], expected: &[&str]) {
    assert_eq!(spec.name, name);
    validate_machine(spec).unwrap_or_else(|error| panic!("{name} invalid: {error}"));
    let mut state = spec.initial;
    let mut visited = vec![state];
    for event in path {
        let transition = spec
            .transitions
            .iter()
            .find(|transition| transition.from == state && transition.event == *event)
            .unwrap_or_else(|| {
                panic!("{name}: no declared transition from {state} on event {event}")
            });
        state = transition.target;
        visited.push(state);
    }
    assert_eq!(visited, expected, "{name}: transition path mismatch");
}

#[test]
fn every_plugin_task_machine_has_declared_transition_paths() {
    assert_machine(
        "portfolio_read_flow",
        &portfolio_read_flow::SPEC,
        &[
            "Begin",
            "BeginSection",
            "PageLoaded",
            "NextPage",
            "PageLoaded",
            "SectionEnded",
            "Finalize",
            "ReachComplete",
        ],
        &[
            "Accepted",
            "ReadingSections",
            "ReadingPages",
            "ReadingPages",
            "ReadingPages",
            "ReadingPages",
            "ReadingSections",
            "Finalizing",
            "CompleteEvidence",
        ],
    );
    assert_machine(
        "portfolio_read_flow",
        &portfolio_read_flow::SPEC,
        &[
            "Begin",
            "BeginSection",
            "PageLoaded",
            "DuplicateCursorStop",
            "Finalize",
            "ReachPartial",
        ],
        &[
            "Accepted",
            "ReadingSections",
            "ReadingPages",
            "ReadingPages",
            "ReadingSections",
            "Finalizing",
            "PartialEvidence",
        ],
    );
    assert_machine(
        "portfolio_read_flow",
        &portfolio_read_flow::SPEC,
        &["NetworkUnsupported"],
        &["Accepted", "Unsupported"],
    );

    assert_machine(
        "klend_read_flow",
        &klend_read_flow::SPEC,
        &[
            "Accept",
            "ScanPage",
            "NextPage",
            "ScanComplete",
            "AccountReceived",
            "DecodeSucceeded",
            "ReserveLoaded",
            "ConversionDone",
            "Finalize",
            "ReachEvidence",
        ],
        &[
            "Accepted",
            "ScanningPages",
            "ScanningPages",
            "ScanningPages",
            "Decoding",
            "Decoding",
            "Validating",
            "Converting",
            "Validating",
            "Finalizing",
            "EvidenceComplete",
        ],
    );
    assert_machine(
        "klend_read_flow",
        &klend_read_flow::SPEC,
        &[
            "Accept",
            "ScanFailed",
            "AccountReceived",
            "DecodeFailed",
            "Finalize",
            "ReachUndecidable",
        ],
        &[
            "Accepted",
            "ScanningPages",
            "Decoding",
            "Decoding",
            "Validating",
            "Finalizing",
            "Undecidable",
        ],
    );
    assert_machine(
        "klend_read_flow",
        &klend_read_flow::SPEC,
        &[
            "Accept",
            "ScanPage",
            "CursorRepeated",
            "Finalize",
            "ReachDifferences",
        ],
        &[
            "Accepted",
            "ScanningPages",
            "ScanningPages",
            "Decoding",
            "Finalizing",
            "EvidenceWithDifferences",
        ],
    );

    assert_machine(
        "metrics_read_flow",
        &metrics_read_flow::SPEC,
        &[
            "Accept",
            "BeginRequest",
            "KnownAnswer",
            "PartialAnswer",
            "UndeterminedAnswer",
            "UnavailableAnswer",
            "Finalize",
            "Finalize",
            "ReachComplete",
        ],
        &[
            "Accepted",
            "Requesting",
            "LookingUp",
            "LookingUp",
            "LookingUp",
            "LookingUp",
            "LookingUp",
            "Aggregating",
            "Finalizing",
            "CompleteAnswers",
        ],
    );
    assert_machine(
        "metrics_read_flow",
        &metrics_read_flow::SPEC,
        &["Accept", "Finalize", "Finalize", "ReachFailed"],
        &[
            "Accepted",
            "Requesting",
            "Aggregating",
            "Finalizing",
            "Failed",
        ],
    );

    assert_machine(
        "store_write_flow",
        &store_write_flow::SPEC,
        &[
            "Begin",
            "LockAcquired",
            "VersionRead",
            "RevisionCurrent",
            "Encoded",
            "TempWritten",
            "Replaced",
            "Verified",
        ],
        &[
            "Accepted",
            "Locking",
            "ReadingVersion",
            "CheckingRevision",
            "Encoding",
            "WritingTemp",
            "Replacing",
            "Verifying",
            "Applied",
        ],
    );
    assert_machine(
        "store_write_flow",
        &store_write_flow::SPEC,
        &[
            "Begin",
            "LockAcquired",
            "VersionRead",
            "RevisionCurrent",
            "Encoded",
            "TempWritten",
            "ClearedMarkerWritten",
            "Verified",
        ],
        &[
            "Accepted",
            "Locking",
            "ReadingVersion",
            "CheckingRevision",
            "Encoding",
            "WritingTemp",
            "Replacing",
            "Verifying",
            "Applied",
        ],
    );
    assert_machine(
        "store_write_flow",
        &store_write_flow::SPEC,
        &["Begin", "LockFailed"],
        &["Accepted", "Locking", "NotSubmitted"],
    );
    assert_machine(
        "store_write_flow",
        &store_write_flow::SPEC,
        &["Begin", "LockAcquired", "VersionRead", "RevisionConflict"],
        &[
            "Accepted",
            "Locking",
            "ReadingVersion",
            "CheckingRevision",
            "Conflict",
        ],
    );
    assert_machine(
        "store_write_flow",
        &store_write_flow::SPEC,
        &[
            "Begin",
            "LockAcquired",
            "VersionRead",
            "RevisionCurrent",
            "Encoded",
            "TempWritten",
            "Replaced",
            "VerifyFailed",
        ],
        &[
            "Accepted",
            "Locking",
            "ReadingVersion",
            "CheckingRevision",
            "Encoding",
            "WritingTemp",
            "Replacing",
            "Verifying",
            "Uncertain",
        ],
    );

    assert_machine(
        "store_read_flow",
        &store_read_flow::SPEC,
        &["Begin", "ReadOk"],
        &["Accepted", "Reading", "Completed"],
    );
    assert_machine(
        "store_read_flow",
        &store_read_flow::SPEC,
        &["Begin", "ReadFailed"],
        &["Accepted", "Reading", "Failed"],
    );

    assert_machine(
        "address_input_flow",
        &address_input_flow::SPEC,
        &["Begin", "PromptWritten", "CandidateRead"],
        &["Accepted", "Prompting", "Reading", "AddressAccepted"],
    );
    assert_machine(
        "address_input_flow",
        &address_input_flow::SPEC,
        &["Begin", "PromptWritten", "LineRead", "InputRejected"],
        &["Accepted", "Prompting", "Reading", "Validating", "Refused"],
    );
    assert_machine(
        "address_input_flow",
        &address_input_flow::SPEC,
        &["Begin", "PromptFailed"],
        &["Accepted", "Prompting", "Failed"],
    );

    assert_machine(
        "confirmation_input_flow",
        &confirmation_input_flow::SPEC,
        &["Begin", "PromptWritten", "LineRead", "AnsweredConfirmed"],
        &["Accepted", "Prompting", "Reading", "Deciding", "Confirmed"],
    );
    assert_machine(
        "confirmation_input_flow",
        &confirmation_input_flow::SPEC,
        &["Begin", "PromptWritten", "LineRead", "AnsweredCancelled"],
        &["Accepted", "Prompting", "Reading", "Deciding", "Cancelled"],
    );
    assert_machine(
        "confirmation_input_flow",
        &confirmation_input_flow::SPEC,
        &["Begin", "PromptWritten", "EndOfInput"],
        &["Accepted", "Prompting", "Reading", "Unconfirmed"],
    );

    assert_machine(
        "output_projection_flow",
        &output_projection_flow::SPEC,
        &["Begin", "RenderText"],
        &["Accepted", "Rendering", "TextRendered"],
    );
    assert_machine(
        "output_projection_flow",
        &output_projection_flow::SPEC,
        &["Begin", "RenderJson"],
        &["Accepted", "Rendering", "JsonRendered"],
    );
    assert_machine(
        "output_write_flow",
        &output_write_flow::SPEC,
        &["Begin", "Wrote"],
        &["Accepted", "Writing", "Written"],
    );
    assert_machine(
        "output_write_flow",
        &output_write_flow::SPEC,
        &["Begin", "WriteFailed"],
        &["Accepted", "Writing", "Failed"],
    );
}

// ---------------------------------------------------------------------------
// Replacement implementations through the same task contract
// ---------------------------------------------------------------------------

struct ScriptedTransport {
    body: String,
}

impl HttpTransport for ScriptedTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        assert!(request.url.contains("section=lending"));
        Ok(HttpResponse::ok(self.body.clone()))
    }
}

struct OtherTransport {
    body: String,
}

impl HttpTransport for OtherTransport {
    fn send(&self, _request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        Ok(HttpResponse::ok(self.body.clone()))
    }
}

#[test]
fn portfolio_task_contract_is_implementation_independent() {
    let body = r#"{"section":"lending","indexed":true,"appliedSlot":10,"minSlot":10,"records":[]}"#;
    let request = PortfolioReadRequest {
        target: target(),
        sections: vec![PortfolioSection::Lending],
    };
    let config = PortfolioConfig::new("https://contract.test/v1");
    let first = PortfolioTask::new(
        &ScriptedTransport {
            body: body.to_string(),
        },
        config.clone(),
    )
    .run(&request, Timestamp::from_millis(NOW));
    let second = PortfolioTask::new(
        &OtherTransport {
            body: body.to_string(),
        },
        config,
    )
    .run(&request, Timestamp::from_millis(NOW));
    assert_eq!(first.terminal, portfolio_read_flow::State::CompleteEvidence);
    assert_eq!(first.result_class.terminal_state(), first.terminal);
    assert_eq!(first.evidence.outcome, EvidenceOutcome::Complete);
    assert_eq!(second.terminal, first.terminal);
    assert_eq!(second.result_class, first.result_class);
    assert_eq!(second.evidence, first.evidence);
}

struct ScriptedKlend {
    pages: VecDeque<ScanPage>,
    reserves: BTreeMap<String, RawRpcAccount>,
}

impl KlendAccountSource for ScriptedKlend {
    fn scan_program_accounts(
        &mut self,
        _program_id: &AccountId,
        _cursor: Option<&str>,
    ) -> ScanPage {
        self.pages.pop_front().expect("scripted scan page")
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        match self.reserves.get(address.as_str()) {
            Some(account) => AccountResponse::Found(account.clone()),
            None => AccountResponse::NotFound,
        }
    }
}

struct EmptyKlend;

impl KlendAccountSource for EmptyKlend {
    fn scan_program_accounts(
        &mut self,
        _program_id: &AccountId,
        _cursor: Option<&str>,
    ) -> ScanPage {
        ScanPage::Page {
            accounts: Vec::new(),
            next_cursor: None,
        }
    }

    fn get_account(&mut self, _address: &AccountId) -> AccountResponse {
        AccountResponse::NotFound
    }
}

#[test]
fn klend_task_contract_is_implementation_independent() {
    let request = KlendReadRequest {
        target: target(),
        program_id: AccountId::new("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD"),
    };
    let mut first_source = ScriptedKlend {
        pages: VecDeque::from([ScanPage::Page {
            accounts: Vec::new(),
            next_cursor: None,
        }]),
        reserves: BTreeMap::new(),
    };
    let first = KlendTask::new(&mut first_source).run(&request);
    let mut second_source = EmptyKlend;
    let second = KlendTask::new(&mut second_source).run(&request);
    assert_eq!(first.terminal, klend_read_flow::State::EvidenceComplete);
    assert_eq!(first.result_class.terminal_state(), first.terminal);
    assert_eq!(first.evidence.outcome, EvidenceOutcome::Complete);
    assert_eq!(second.terminal, first.terminal);
    assert_eq!(second.result_class, first.result_class);
    assert_eq!(second.evidence, first.evidence);
}

fn key() -> PositionKey {
    PositionKey::obligation(
        Network::MainnetBeta,
        wallet(WALLET_A),
        EquityKind::Multiply,
        "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
        "jwV7SyvqCSrVcKibYvurCCWr7DUmT7yRYPmY9QwvrGo",
    )
}

fn metric_request() -> MetricsReadRequest {
    MetricsReadRequest {
        target: target(),
        requests: vec![FieldRequest {
            target: target(),
            key: key(),
            fields: vec![FieldId::new("multiply.pnl")],
            pricing: PricingBasis {
                currency: Currency::Usd,
                period: ObservationPeriod::AllTime,
            },
        }],
    }
}

fn metric_fact() -> MetricFact {
    MetricFact {
        observation: Observation {
            key: key(),
            line: None,
            field: FieldId::new("multiply.pnl"),
            value: ObservationValue::Decimal(ExactDecimal::parse("-4.46").unwrap()),
            unit: Unit::Usd,
            source: SourceRef {
                origin: SourceOrigin::MetricsApi,
                locator: "recorded-metrics".to_string(),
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

struct RecordedMetrics;

impl MetricsSource for RecordedMetrics {
    fn lookup(&self, _key: &PositionKey, _field: &FieldId) -> MetricLookup {
        MetricLookup::Fact(Box::new(metric_fact()))
    }
}

#[test]
fn metrics_task_contract_is_implementation_independent() {
    let mut table = MetricTable::new();
    table.insert(metric_fact());
    let first = MetricsReadTask::new(&table).run(metric_request());
    let second = MetricsReadTask::new(&RecordedMetrics).run(metric_request());
    assert_eq!(first.terminal, metrics_read_flow::State::CompleteAnswers);
    assert_eq!(first.result_class.terminal_state(), first.terminal);
    assert_eq!(first.collection.evidence.outcome, EvidenceOutcome::Complete);
    assert_eq!(second.terminal, first.terminal);
    assert_eq!(second.result_class, first.result_class);
    assert_eq!(second.collection, first.collection);
}

struct TempDir {
    path: std::path::PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "kamino-agent-plugins-contract-{label}-{}-{}",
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

fn write_proposal(expected: Revision, wallet_text: &str) -> ConditionalWriteProposal {
    ConditionalWriteProposal {
        scope: scope(),
        expected_revision: expected,
        change: BindingChange::Set(wallet(wallet_text)),
    }
}

#[test]
fn store_task_contract_holds_across_two_independent_stores() {
    let first = TempDir::new("store-a");
    let second = TempDir::new("store-b");
    for dir in [&first, &second] {
        let store = LocalStore::new(&dir.path);
        let initial_read = StoreReadTask::new(&store).run(&scope());
        assert_eq!(initial_read.terminal, store_read_flow::State::Completed);
        assert_eq!(
            initial_read.result,
            ProcessResult::Completed(Binding::unbound(Revision::INITIAL))
        );
        let applied = StoreWriteTask::new(&store).run(&write_proposal(Revision(0), WALLET_A));
        assert_eq!(applied.terminal, store_write_flow::State::Applied);
        assert_eq!(applied.result_class.terminal_state(), applied.terminal);
        assert_eq!(applied.result, StoreWriteResult::Applied(Revision(1)));

        let conflict = StoreWriteTask::new(&store).run(&write_proposal(Revision(0), WALLET_B));
        assert_eq!(conflict.terminal, store_write_flow::State::Conflict);
        assert_eq!(
            conflict.result,
            StoreWriteResult::Conflict(WriteConflict {
                expected: Revision(0),
                actual: Revision(1)
            })
        );

        let noop = StoreWriteTask::new(&store).run(&write_proposal(Revision(1), WALLET_A));
        assert_eq!(noop.terminal, store_write_flow::State::Applied);
        assert_eq!(noop.result, StoreWriteResult::Applied(Revision(1)));

        let cleared = StoreWriteTask::new(&store).run(&ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(1),
            change: BindingChange::Clear,
        });
        assert_eq!(cleared.terminal, store_write_flow::State::Applied);
        assert_eq!(cleared.result, StoreWriteResult::Applied(Revision(2)));
    }
}

struct MemoryIo {
    prompts: Vec<String>,
    lines: VecDeque<Result<Option<String>, SafeError>>,
    outputs: Vec<String>,
    fail_prompt: bool,
}

impl MemoryIo {
    fn new(lines: Vec<Result<Option<String>, SafeError>>) -> Self {
        Self {
            prompts: Vec::new(),
            lines: VecDeque::from(lines),
            outputs: Vec::new(),
            fail_prompt: false,
        }
    }
}

impl TerminalIo for MemoryIo {
    fn write_prompt(&mut self, prompt: &str) -> Result<(), SafeError> {
        if self.fail_prompt {
            return Err(SafeError::new(SafeErrorCode::OutputFailed, "prompt failed"));
        }
        self.prompts.push(prompt.to_string());
        Ok(())
    }

    fn read_line(&mut self) -> Result<Option<String>, SafeError> {
        self.lines.pop_front().unwrap_or(Ok(None))
    }

    fn write_output(&mut self, content: &str) -> Result<(), SafeError> {
        self.outputs.push(content.to_string());
        Ok(())
    }
}

fn base_report() -> Report {
    Report {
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
    }
}

#[test]
fn terminal_tasks_expose_declared_terminal_classes_without_echo() {
    let mut accepted = MemoryIo::new(vec![Ok(Some(format!("{WALLET_A}\n")))]);
    let candidate = read_address_candidate(&mut accepted);
    assert_eq!(
        candidate.terminal,
        address_input_flow::State::AddressAccepted
    );
    assert!(matches!(candidate.result, ProcessResult::Completed(_)));
    assert_eq!(accepted.prompts.len(), 1);

    let mut eof = MemoryIo::new(Vec::new());
    let refused = read_address_candidate(&mut eof);
    assert_eq!(refused.terminal, address_input_flow::State::Refused);
    assert!(matches!(refused.result, ProcessResult::Refused(_)));

    let mut failed = MemoryIo::new(Vec::new());
    failed.fail_prompt = true;
    let prompt_failed = read_address_candidate(&mut failed);
    assert_eq!(prompt_failed.terminal, address_input_flow::State::Failed);
    assert!(matches!(prompt_failed.result, ProcessResult::Failed(_)));

    let text = OutputProjectionTask::run(OutputRequest {
        report: base_report(),
        mode: OutputMode::Text,
    });
    assert_eq!(text.terminal, output_projection_flow::State::TextRendered);
    assert!(matches!(text.result, ProcessResult::Completed(_)));

    let json = OutputProjectionTask::run(OutputRequest {
        report: base_report(),
        mode: OutputMode::Json,
    });
    assert_eq!(json.terminal, output_projection_flow::State::JsonRendered);
    let rendered = match json.result {
        ProcessResult::Completed(rendered) => rendered,
        other => panic!("expected rendered json, got {other:?}"),
    };
    assert_eq!(rendered.mode, OutputMode::Json);

    let mut io = MemoryIo::new(Vec::new());
    let written = write_rendered_output_task(&mut io, &rendered);
    assert_eq!(written.terminal, output_write_flow::State::Written);
    assert_eq!(written.result, ProcessResult::Completed(()));
    assert_eq!(io.outputs, vec![rendered.content]);

    let confirmation = RebindConfirmation {
        scope: scope(),
        current: wallet(WALLET_A),
        proposed: wallet(WALLET_B),
    };
    let mut yes = MemoryIo::new(vec![Ok(Some("yes\n".to_string()))]);
    let confirmed = ConfirmationInputTask::new(&mut yes).run(&confirmation);
    assert_eq!(
        confirmed.terminal,
        confirmation_input_flow::State::Confirmed
    );
    assert_eq!(
        confirmed.result,
        ProcessResult::Completed(ConfirmationOutcome::Confirmed)
    );
    let mut cancelled = MemoryIo::new(vec![Ok(Some("no\n".to_string()))]);
    let cancelled = ConfirmationInputTask::new(&mut cancelled).run(&confirmation);
    assert_eq!(
        cancelled.terminal,
        confirmation_input_flow::State::Cancelled
    );
    assert_eq!(
        cancelled.result,
        ProcessResult::Completed(ConfirmationOutcome::Cancelled)
    );
}
