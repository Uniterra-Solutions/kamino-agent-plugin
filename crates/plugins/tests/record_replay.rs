//! Record-and-replay tests using checked-in fixtures and recorded interactions.
//! No real network, keychain or user config is touched; store replay uses only
//! fresh temporary directories.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};

use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::{JSON_SCHEMA_VERSION, PAGE_VERSION};
use kamino_agent_data::shapes::*;
use kamino_agent_plugins::klend::layout::{
    OBLIGATION_DATA_LEN, OBLIGATION_DISCRIMINATOR, RESERVE_DATA_LEN, RESERVE_DISCRIMINATOR,
};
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
use kamino_agent_plugins::store::{
    LocalStore, StoreReadTask, StoreWriteTask, store_read_flow, store_write_flow,
};
use kamino_agent_plugins::terminal::{
    OutputProjectionTask, TerminalIo, multiply_decimal_by_100, parse_address_input,
};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const MARKET: &str = "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq";
const MINT: &str = "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK";
const RESERVE: &str = "2M63RiFcaBhnuEY26tPQJUw7ALwr67d3etXXd5wWSctG";
const OBLIGATION: &str = "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT";
const PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const NOW: i64 = 1_700_000_000_000;
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

const OBL_LAST_UPDATE_SLOT: usize = 16;
const OBL_LAST_UPDATE_TIMESTAMP: usize = 28;
const OBL_LENDING_MARKET: usize = 32;
const OBL_OWNER: usize = 64;
const OBL_DEPOSITS: usize = 96;
const OBL_DEPOSIT_RESERVE: usize = 0;
const OBL_DEPOSIT_AMOUNT: usize = 32;

const RES_VERSION: usize = 8;
const RES_LAST_UPDATE_SLOT: usize = 16;
const RES_LAST_UPDATE_TIMESTAMP: usize = 28;
const RES_LENDING_MARKET: usize = 32;
const RES_MINT: usize = 128;
const RES_TOTAL_AVAILABLE: usize = 224;
const RES_BORROWED_SF: usize = 232;
const RES_MINT_DECIMALS: usize = 272;
const RES_CUMULATIVE_FACTOR: usize = 296;
const RES_PROTOCOL_FEES_SF: usize = 344;
const RES_REFERRER_FEES_SF: usize = 360;
const RES_PENDING_REFERRER_FEES_SF: usize = 376;
const RES_COLLATERAL_SUPPLY: usize = 2592;

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/../../fixtures/positions/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path}: {error}"))
}

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-replay", Network::MainnetBeta)
}

fn target() -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-replay".to_string()),
        scope: scope(),
        wallet: wallet(WALLET_A),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

// ---------------------------------------------------------------------------
// Portfolio replay: recorded public de-identified sample
// ---------------------------------------------------------------------------

struct RecordedTransport {
    body: String,
    calls: std::cell::RefCell<Vec<String>>,
}

impl HttpTransport for RecordedTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        self.calls.borrow_mut().push(request.url.clone());
        Ok(HttpResponse::ok(self.body.clone()))
    }
}

#[test]
fn portfolio_replays_recorded_public_sample_without_network() {
    let body = fixture("public-deidentified-sample.json");
    assert!(body.contains("\"fixture_id\": \"public_deidentified_sample_2026_12_17\""));
    let request = PortfolioReadRequest {
        target: target(),
        sections: PortfolioSection::ALL.to_vec(),
    };
    let transport = RecordedTransport {
        body,
        calls: std::cell::RefCell::new(Vec::new()),
    };
    let outcome = PortfolioTask::new(&transport, PortfolioConfig::new("https://recorded.test/v1"))
        .run(&request, Timestamp::from_millis(NOW));
    assert_eq!(
        outcome.terminal,
        portfolio_read_flow::State::PartialEvidence
    );
    assert_eq!(outcome.result_class.terminal_state(), outcome.terminal);
    assert_eq!(
        outcome.evidence.outcome,
        EvidenceOutcome::Partial(StopReason::SourceFailed)
    );
    assert_eq!(outcome.evidence.sections.len(), 8);
    assert_eq!(transport.calls.borrow().len(), 8);
    assert_eq!(outcome.evidence.observed_at, Timestamp::from_millis(NOW));
    assert!(
        outcome
            .evidence
            .observations
            .iter()
            .any(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
    );

    // Replaying the same recorded response a second time gives identical evidence.
    let second_transport = RecordedTransport {
        body: fixture("public-deidentified-sample.json"),
        calls: std::cell::RefCell::new(Vec::new()),
    };
    let replay = PortfolioTask::new(
        &second_transport,
        PortfolioConfig::new("https://recorded.test/v1"),
    )
    .run(&request, Timestamp::from_millis(NOW));
    assert_eq!(replay.evidence, outcome.evidence);
}

// ---------------------------------------------------------------------------
// KLend replay: recorded hand-calculated vector converted through task machine
// ---------------------------------------------------------------------------

fn write_u32(data: &mut [u8], offset: usize, value: u32) {
    data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn write_u64(data: &mut [u8], offset: usize, value: u64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_u128(data: &mut [u8], offset: usize, value: u128) {
    data[offset..offset + 16].copy_from_slice(&value.to_le_bytes());
}

fn write_pubkey(data: &mut [u8], offset: usize, address: &str) {
    let bytes = wallet(address).bytes();
    data[offset..offset + 32].copy_from_slice(&bytes);
}

fn factor_limbs(factor: u128) -> [u64; 4] {
    [factor as u64, (factor >> 64) as u64, 0, 0]
}

fn recorded_reserve() -> RawRpcAccount {
    let scale = 1_u128 << 60;
    let mut data = vec![0_u8; RESERVE_DATA_LEN];
    data[..8].copy_from_slice(&RESERVE_DISCRIMINATOR);
    write_u64(&mut data, RES_VERSION, 1);
    write_u64(&mut data, RES_LAST_UPDATE_SLOT, 1000);
    write_u32(&mut data, RES_LAST_UPDATE_TIMESTAMP, 1_700_000_000);
    write_pubkey(&mut data, RES_LENDING_MARKET, MARKET);
    write_pubkey(&mut data, RES_MINT, MINT);
    write_u64(&mut data, RES_TOTAL_AVAILABLE, 1_010_000);
    write_u128(&mut data, RES_BORROWED_SF, 250_000 * scale);
    write_u64(&mut data, RES_MINT_DECIMALS, 6);
    for (index, limb) in factor_limbs(scale).into_iter().enumerate() {
        write_u64(&mut data, RES_CUMULATIVE_FACTOR + index * 8, limb);
    }
    write_u128(&mut data, RES_PROTOCOL_FEES_SF, 4_000 * scale);
    write_u128(&mut data, RES_REFERRER_FEES_SF, 4_000 * scale);
    write_u128(&mut data, RES_PENDING_REFERRER_FEES_SF, 2_000 * scale);
    write_u64(&mut data, RES_COLLATERAL_SUPPLY, 1_000_000);
    RawRpcAccount {
        address: AccountId::new(RESERVE.to_string()),
        owner: AccountId::new(PROGRAM_ID.to_string()),
        data,
        slot: Some(Slot(1000)),
    }
}

fn recorded_obligation() -> RawRpcAccount {
    let mut data = vec![0_u8; OBLIGATION_DATA_LEN];
    data[..8].copy_from_slice(&OBLIGATION_DISCRIMINATOR);
    write_u64(&mut data, OBL_LAST_UPDATE_SLOT, 1000);
    write_u32(&mut data, OBL_LAST_UPDATE_TIMESTAMP, 1_700_000_000);
    write_pubkey(&mut data, OBL_LENDING_MARKET, MARKET);
    write_pubkey(&mut data, OBL_OWNER, WALLET_A);
    write_pubkey(&mut data, OBL_DEPOSITS + OBL_DEPOSIT_RESERVE, RESERVE);
    write_u64(&mut data, OBL_DEPOSITS + OBL_DEPOSIT_AMOUNT, 800_000);
    RawRpcAccount {
        address: AccountId::new(OBLIGATION.to_string()),
        owner: AccountId::new(PROGRAM_ID.to_string()),
        data,
        slot: Some(Slot(1000)),
    }
}

struct RecordedKlend {
    pages: VecDeque<ScanPage>,
    reserves: BTreeMap<String, RawRpcAccount>,
}

impl RecordedKlend {
    fn new() -> Self {
        Self {
            pages: VecDeque::from([ScanPage::Page {
                accounts: vec![recorded_obligation()],
                next_cursor: None,
            }]),
            reserves: BTreeMap::from([(RESERVE.to_string(), recorded_reserve())]),
        }
    }
}

impl KlendAccountSource for RecordedKlend {
    fn scan_program_accounts(
        &mut self,
        _program_id: &AccountId,
        _cursor: Option<&str>,
    ) -> ScanPage {
        self.pages.pop_front().expect("recorded page")
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        match self.reserves.get(address.as_str()) {
            Some(account) => AccountResponse::Found(account.clone()),
            None => AccountResponse::NotFound,
        }
    }
}

#[test]
fn klend_replays_recorded_vector_and_keeps_evidence_identical() {
    let vectors = fixture("hand-calculated-vectors.json");
    assert!(vectors.contains("\"expected_raw_atoms\": \"1000000\""));
    assert!(vectors.contains("\"expected\": \"2.25\""));
    assert!(vectors.contains("\"expected\": \"0.000000001\""));

    let request = KlendReadRequest {
        target: target(),
        program_id: AccountId::new(PROGRAM_ID.to_string()),
    };
    let mut first_source = RecordedKlend::new();
    let first = KlendTask::new(&mut first_source).run(&request);
    assert_eq!(first.terminal, klend_read_flow::State::EvidenceComplete);
    assert_eq!(first.result_class.terminal_state(), first.terminal);
    assert_eq!(first.evidence.outcome, EvidenceOutcome::Complete);
    let quantity = first
        .evidence
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
        .expect("deposit quantity observation");
    assert_eq!(
        quantity.value,
        ObservationValue::Decimal(ExactDecimal::parse("1").unwrap())
    );

    let mut second_source = RecordedKlend::new();
    let replay = KlendTask::new(&mut second_source).run(&request);
    assert_eq!(replay.terminal, first.terminal);
    assert_eq!(replay.evidence, first.evidence);
}

// ---------------------------------------------------------------------------
// Metrics replay: recorded negative ratio fixture
// ---------------------------------------------------------------------------

fn metric_key() -> PositionKey {
    PositionKey::obligation(
        Network::MainnetBeta,
        wallet(WALLET_A),
        EquityKind::Multiply,
        MARKET,
        "jwV7SyvqCSrVcKibYvurCCWr7DUmT7yRYPmY9QwvrGo",
    )
}

#[test]
fn metrics_replays_recorded_ratio_fixture_without_network() {
    let vectors = fixture("hand-calculated-vectors.json");
    assert!(vectors.contains("\"ratio\": \"-0.0446\""));
    assert!(vectors.contains("\"expected_display\": \"-4.46%\""));

    let mut table = MetricTable::new();
    table.insert(MetricFact {
        observation: Observation {
            key: metric_key(),
            line: None,
            field: FieldId::new("multiply.pnl"),
            value: ObservationValue::Decimal(ExactDecimal::parse("-0.0446").unwrap()),
            unit: Unit::Ratio,
            source: SourceRef {
                origin: SourceOrigin::MetricsApi,
                locator: "fixture:negative_pnl_ratio".to_string(),
            },
            observed_at: Timestamp::from_millis(NOW),
            data_time: None,
            slot: Some(Slot(1000)),
        },
        basis: PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::AllTime,
        },
        quality: MetricQuality::Complete,
    });
    let request = MetricsReadRequest {
        target: target(),
        requests: vec![FieldRequest {
            target: target(),
            key: metric_key(),
            fields: vec![FieldId::new("multiply.pnl")],
            pricing: PricingBasis {
                currency: Currency::Usd,
                period: ObservationPeriod::AllTime,
            },
        }],
    };
    let outcome = MetricsReadTask::new(&table).run(request.clone());
    assert_eq!(outcome.terminal, metrics_read_flow::State::CompleteAnswers);
    assert_eq!(outcome.result_class.terminal_state(), outcome.terminal);
    assert_eq!(
        outcome.collection.evidence.outcome,
        EvidenceOutcome::Complete
    );
    let observation = outcome
        .collection
        .evidence
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == "multiply.pnl")
        .expect("recorded metric observation");
    let ObservationValue::Decimal(ratio) = &observation.value else {
        panic!("expected decimal ratio, got {:?}", observation.value);
    };
    let rendered = multiply_decimal_by_100(ratio.as_str());
    assert_eq!(format!("{rendered}%"), "-4.46%");

    let replay = MetricsReadTask::new(&table).run(request);
    assert_eq!(replay.terminal, outcome.terminal);
    assert_eq!(replay.collection, outcome.collection);
}

// ---------------------------------------------------------------------------
// Store replay: identical recorded interaction in two fresh temp directories
// ---------------------------------------------------------------------------

struct TempDir {
    path: std::path::PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "kamino-agent-plugins-replay-{label}-{}-{}",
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
fn store_replays_recorded_interaction_in_fresh_temporary_stores() {
    let first = TempDir::new("store-a");
    let second = TempDir::new("store-b");
    let run = |dir: &TempDir| {
        let store = LocalStore::new(&dir.path);
        let mut outcomes = Vec::new();
        let read = StoreReadTask::new(&store).run(&scope());
        assert_eq!(read.terminal, store_read_flow::State::Completed);
        let set_a = StoreWriteTask::new(&store).run(&ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(0),
            change: BindingChange::Set(wallet(WALLET_A)),
        });
        assert_eq!(set_a.terminal, store_write_flow::State::Applied);
        outcomes.push(set_a.result);
        let stale = StoreWriteTask::new(&store).run(&ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(0),
            change: BindingChange::Set(wallet(WALLET_B)),
        });
        assert_eq!(stale.terminal, store_write_flow::State::Conflict);
        outcomes.push(stale.result);
        let set_b = StoreWriteTask::new(&store).run(&ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(1),
            change: BindingChange::Set(wallet(WALLET_B)),
        });
        assert_eq!(set_b.terminal, store_write_flow::State::Applied);
        outcomes.push(set_b.result);
        let cleared = StoreWriteTask::new(&store).run(&ConditionalWriteProposal {
            scope: scope(),
            expected_revision: Revision(2),
            change: BindingChange::Clear,
        });
        assert_eq!(cleared.terminal, store_write_flow::State::Applied);
        outcomes.push(cleared.result);
        (
            outcomes,
            std::fs::read(store.binding_file_path(&scope())).unwrap(),
        )
    };
    let (first_outcomes, first_bytes) = run(&first);
    let (second_outcomes, second_bytes) = run(&second);
    assert_eq!(first_outcomes, second_outcomes);
    assert_eq!(first_bytes, second_bytes);
    assert_eq!(
        first_outcomes,
        vec![
            StoreWriteResult::Applied(Revision(1)),
            StoreWriteResult::Conflict(WriteConflict {
                expected: Revision(0),
                actual: Revision(1)
            }),
            StoreWriteResult::Applied(Revision(2)),
            StoreWriteResult::Applied(Revision(3)),
        ]
    );
}

// ---------------------------------------------------------------------------
// Terminal replay: one recorded report projects deterministically
// ---------------------------------------------------------------------------

#[test]
fn terminal_replays_recorded_report_projection_and_redacts_rejected_input() {
    let vectors = fixture("hand-calculated-vectors.json");
    assert!(vectors.contains("\"missing_and_true_zero\""));
    assert!(vectors.contains("\"negative_pnl_ratio\""));

    let report = Report {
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
    };
    let first_text = OutputProjectionTask::run(OutputRequest {
        report: report.clone(),
        mode: OutputMode::Text,
    });
    let first_json = OutputProjectionTask::run(OutputRequest {
        report: report.clone(),
        mode: OutputMode::Json,
    });
    let replay_text = OutputProjectionTask::run(OutputRequest {
        report: report.clone(),
        mode: OutputMode::Text,
    });
    let replay_json = OutputProjectionTask::run(OutputRequest {
        report,
        mode: OutputMode::Json,
    });
    assert_eq!(first_text.terminal.name(), "TextRendered");
    assert_eq!(first_json.terminal.name(), "JsonRendered");
    assert_eq!(first_text.result, replay_text.result);
    assert_eq!(first_json.result, replay_json.result);
    let rendered_text = match first_text.result {
        ProcessResult::Completed(rendered) => rendered.content,
        other => panic!("expected rendered text, got {other:?}"),
    };
    let rendered_json = match first_json.result {
        ProcessResult::Completed(rendered) => rendered.content,
        other => panic!("expected rendered json, got {other:?}"),
    };
    assert!(rendered_text.contains("Status: complete"));
    assert!(rendered_json.starts_with('{') && rendered_json.ends_with('}'));
    assert!(rendered_json.contains("\"schemaVersion\""));

    // A recorded rejected input line is never echoed anywhere in the result.
    let raw = "[11,22,33,44,55,66,77,88]";
    let rejected = parse_address_input(raw);
    match rejected {
        ProcessResult::Refused(error) => {
            assert!(!error.message.contains("11,22"));
            assert!(!format!("{error:?}").contains("11,22"));
        }
        other => panic!("expected refusal, got {other:?}"),
    }
    let mut io = RejectingTerminal;
    let outcome = kamino_agent_plugins::terminal::read_address_candidate(&mut io);
    assert_eq!(outcome.terminal.name(), "AddressAccepted");
    assert_eq!(
        format!("{:?}", outcome.result),
        "Completed(AddressCandidate(<redacted>))"
    );
}

struct RejectingTerminal;

impl TerminalIo for RejectingTerminal {
    fn write_prompt(&mut self, _prompt: &str) -> Result<(), SafeError> {
        Ok(())
    }

    fn read_line(&mut self) -> Result<Option<String>, SafeError> {
        Ok(Some("[11,22,33,44,55,66,77,88]\n".to_string()))
    }

    fn write_output(&mut self, _content: &str) -> Result<(), SafeError> {
        Ok(())
    }
}
