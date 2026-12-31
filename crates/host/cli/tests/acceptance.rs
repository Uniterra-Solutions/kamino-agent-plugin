//! Offline end-to-end acceptance samples for the read-only CLI.
//!
//! Every scenario drives the real Host, real local setting store, and the real
//! portfolio/KLend/metrics/terminal modules through scripted doubles. The
//! clock is fixed, no socket is opened and no sleep is used. Fixtures under
//! `fixtures/positions/` and embedded contracts are the only data sources.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use uniclaviger_component_position_reconcile::reconcile::ReconcileTask;
use uniclaviger_component_positions_query::query_flow;
use uniclaviger_component_positions_query::query_task::{
    FreezeTargetInput, FreezeTargetOutcome, FreezeTargetSession, FreezeTargetStart, QueryPlan,
    QueryTaskInput, QueryTaskOutcome, RequiredField, SealReportInput, SealReportOutcome,
    SealReportSession, SealReportStart, freeze_target_flow, seal_report_flow,
};
use uniclaviger_component_task_contract::contracts::*;
use uniclaviger_component_wallet_binding::binding_task::{
    BindingTaskInput, BindingTaskOutcome, ResolveWalletInput, ResolveWalletOutcome,
    ResolveWalletSession, ResolveWalletStart, UnbindBindingInput, UnbindBindingOutcome,
    ViewBindingInput, ViewBindingOutcome,
};
use uniclaviger_component_wallet_binding::{
    ValidateAddressInput, ValidateAddressOutcome, ValidateAddressSession, validate_address_flow,
};
use uniclaviger_component_wallet_binding::{
    bind_flow, binding_flow, resolve_wallet_flow, unbind_flow, view_flow,
};
use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::{
    CONFIG_VERSION, CONTRACT_VERSION, ContractVersions, FieldCatalog, FieldContract,
    JSON_SCHEMA_VERSION, MintDecimalsCatalog, PAGE_VERSION, PendingVerification, REFERENCE_DATE,
    SourceMap, ValueSemantics,
};
use uniclaviger_data::shapes::*;
use uniclaviger_host::{
    DEFAULT_MAINNET_RPC_URL, FixedClock, Host, HostCommand, HostConfig, HostIo, HostOutcome,
    HostRequest, HostSleeper, HostStatus, HostTasks, KLEND_PROGRAM_ID, RealTaskRunner,
};
use uniclaviger_klend::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};
use uniclaviger_metrics::{
    HttpRequest as MetricsHttpRequest, HttpResponse as MetricsHttpResponse,
    HttpTransport as MetricsHttpTransport, MetricFact, MetricQuality, MetricTable,
    TransportError as MetricsTransportError,
};
use uniclaviger_portfolio::{
    HttpRequest, HttpResponse, HttpTransport, PortfolioConfig, TransportError,
};
use uniclaviger_rpc::{RpcHttpRequest, RpcHttpResponse, RpcTransport, RpcTransportError};
use uniclaviger_store::{
    LoadDecimalsOutcome, LoadDecimalsTask, LoadFieldCatalogOutcome, LoadFieldCatalogTask,
    LoadSemanticsOutcome, LoadSemanticsTask, LoadSourcesOutcome, LoadSourcesTask,
    LoadVersionsOutcome, LoadVersionsTask, LocalStore, StoreReadTask, StoreTaskOutcome,
    StoreWriteTask,
};
use uniclaviger_terminal::TerminalIo;

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const WALLET_B: &str = "8qbVKHS3o5A7Lgxowd2qQ4ZCiCaueRW8wxnaxH4DXMH";
const WALLET_C: &str = "CktdckSe6NPFRwUFEwx8GqKSsQnai7KhMdSeLKexrfz";
const WALLET_D: &str = "skJQSS6csSHJzZfcZToe3gyN8M2BMKnbH1YYY2wNTbV";
const SECRET_ARRAY: &str = "[11,22,33,44,55,66,77,88]";
const LONG_KEY: &str =
    "1GMkH3brNXiNNs1tiFZHu4yZSRrzJwxi5wB9bHFtMinfCXNnR1adh8Vo8NTheK4evneedH4qmvjeqcBBNAefgS";
const NOW: i64 = 1_700_000_000_000;
const OBLIGATION_A1: &str = "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT";
const OBLIGATION_A3: &str = "oqtkwi1j2wZuJSh74CMk7wk77nFUQDt1Qhf3Liweew9";
const OBLIGATION_OTHER: &str = "skJQSS6csSHJzZfcZToe3gyN8M2BMKnbH1YYY2wNTbV";
const OBLIGATION_EMPTY: &str = "wei3wABWhvzigge84jFXySCd8untJRhB9KS3jLw6GFq";
const MARKET_1: &str = "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq";
const MINT_SOL: &str = "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK";

const SCALE_SF: u128 = 1_u128 << 60;

fn binding_file_path(root: &Path, scope: &Scope) -> PathBuf {
    root.join(scope.config_id.0.as_str())
        .join(format!("{}.json", scope.network.as_str()))
}

fn read_binding(store: &LocalStore, scope: &Scope) -> Result<Binding, SafeError> {
    match StoreReadTask::new(store).run(scope).result {
        ProcessResult::Completed(binding) => Ok(binding),
        ProcessResult::Failed(error) => Err(error),
        other => panic!("expected binding read result, got {other:?}"),
    }
}

fn versions() -> &'static ContractVersions {
    static VERSIONS: std::sync::OnceLock<ContractVersions> = std::sync::OnceLock::new();
    VERSIONS.get_or_init(|| match LoadVersionsTask::load() {
        LoadVersionsOutcome::Versions(versions) => versions,
        other => panic!("versions catalog must load, got {other:?}"),
    })
}

fn field_catalog() -> &'static FieldCatalog {
    static CATALOG: std::sync::OnceLock<FieldCatalog> = std::sync::OnceLock::new();
    CATALOG.get_or_init(|| match LoadFieldCatalogTask::load() {
        LoadFieldCatalogOutcome::Fields(fields) => fields,
        other => panic!("field catalog must load, got {other:?}"),
    })
}

fn source_map() -> &'static SourceMap {
    static SOURCES: std::sync::OnceLock<SourceMap> = std::sync::OnceLock::new();
    SOURCES.get_or_init(|| match LoadSourcesTask::load() {
        LoadSourcesOutcome::Sources(sources) => sources,
        other => panic!("source map must load, got {other:?}"),
    })
}

fn value_semantics() -> &'static ValueSemantics {
    static SEMANTICS: std::sync::OnceLock<ValueSemantics> = std::sync::OnceLock::new();
    SEMANTICS.get_or_init(|| match LoadSemanticsTask::load() {
        LoadSemanticsOutcome::Units(semantics) => semantics,
        other => panic!("value semantics must load, got {other:?}"),
    })
}

fn mint_decimals() -> &'static MintDecimalsCatalog {
    static DECIMALS: std::sync::OnceLock<MintDecimalsCatalog> = std::sync::OnceLock::new();
    DECIMALS.get_or_init(|| match LoadDecimalsTask::load() {
        LoadDecimalsOutcome::Decimals(decimals) => decimals,
        other => panic!("decimals catalog must load, got {other:?}"),
    })
}

fn catalog_field<'a>(catalog: &'a FieldCatalog, id: &str) -> Option<&'a FieldContract> {
    catalog.fields.iter().find(|field| field.id == id)
}

fn catalog_pending<'a>(catalog: &'a FieldCatalog, id: &str) -> Option<&'a PendingVerification> {
    catalog
        .pending_verification
        .iter()
        .find(|pending| pending.field_id == id)
}

fn map_field(field: &FieldId) -> Option<&'static FieldContract> {
    catalog_field(field_catalog(), field.as_str())
}

fn reconcile(dataset: &Dataset) -> ReconciledPositions {
    match ReconcileTask::run(
        dataset.clone(),
        field_catalog().clone(),
        source_map().clone(),
    ) {
        ProcessResult::Completed(positions) => positions,
        other => panic!("reconciliation must complete, got {other:?}"),
    }
}

fn unmapped_fields(dataset: &Dataset) -> Vec<FieldId> {
    let mut fields = BTreeSet::new();
    for observation in dataset
        .observations
        .iter()
        .chain(dataset.conflicts.iter().flat_map(|c| [&c.first, &c.second]))
    {
        if catalog_field(field_catalog(), observation.field.as_str()).is_none() {
            fields.insert(observation.field.clone());
        }
    }
    fields.into_iter().collect()
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------------------
// Fixtures and minimal JSON reader
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    fn get(&self, key: &str) -> &Json {
        match self {
            Json::Obj(map) => map
                .get(key)
                .unwrap_or_else(|| panic!("missing JSON key {key}")),
            _ => panic!("JSON value is not an object when reading {key}"),
        }
    }

    fn opt(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(map) => map.get(key),
            _ => None,
        }
    }

    fn as_str(&self) -> &str {
        match self {
            Json::Str(text) => text,
            _ => panic!("JSON value is not a string: {self:?}"),
        }
    }

    fn as_arr(&self) -> &[Json] {
        match self {
            Json::Arr(items) => items,
            _ => panic!("JSON value is not an array: {self:?}"),
        }
    }

    fn as_bool(&self) -> bool {
        match self {
            Json::Bool(value) => *value,
            _ => panic!("JSON value is not a boolean: {self:?}"),
        }
    }

    fn as_u128(&self) -> u128 {
        match self {
            Json::Number(text) | Json::Str(text) => text.parse().unwrap(),
            _ => panic!("JSON value is not a number: {self:?}"),
        }
    }

    fn as_u64(&self) -> u64 {
        u64::try_from(self.as_u128()).unwrap()
    }

    fn has_key(&self, key: &str) -> bool {
        matches!(self, Json::Obj(map) if map.contains_key(key))
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn parse(text: &'a str) -> Result<Json, String> {
        let mut parser = Self {
            bytes: text.as_bytes(),
            pos: 0,
        };
        let value = parser.value().map_err(|_| "invalid JSON".to_string())?;
        parser.skip_ws();
        if parser.pos != parser.bytes.len() {
            return Err("trailing JSON data".to_string());
        }
        Ok(value)
    }

    fn value(&mut self) -> Result<Json, ()> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b't') => {
                self.literal("true")?;
                Ok(Json::Bool(true))
            }
            Some(b'f') => {
                self.literal("false")?;
                Ok(Json::Bool(false))
            }
            Some(b'n') => {
                self.literal("null")?;
                Ok(Json::Null)
            }
            Some(c) if c == b'-' || c.is_ascii_digit() => Ok(self.number()),
            _ => Err(()),
        }
    }

    fn object(&mut self) -> Result<Json, ()> {
        self.expect(b'{')?;
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Obj(map));
        }
        loop {
            self.skip_ws();
            let key = self.string()?;
            self.skip_ws();
            self.expect(b':')?;
            let value = self.value()?;
            map.insert(key, value);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Obj(map));
                }
                _ => return Err(()),
            }
        }
    }

    fn array(&mut self) -> Result<Json, ()> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            items.push(self.value()?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Arr(items));
                }
                _ => return Err(()),
            }
        }
    }

    fn string(&mut self) -> Result<String, ()> {
        self.expect(b'"')?;
        let mut text = String::new();
        loop {
            let byte = self.peek().ok_or(())?;
            self.pos += 1;
            match byte {
                b'"' => return Ok(text),
                b'\\' => {
                    let escape = self.peek().ok_or(())?;
                    self.pos += 1;
                    match escape {
                        b'"' => text.push('"'),
                        b'\\' => text.push('\\'),
                        b'/' => text.push('/'),
                        b'b' => text.push('\u{0008}'),
                        b'f' => text.push('\u{000c}'),
                        b'n' => text.push('\n'),
                        b'r' => text.push('\r'),
                        b't' => text.push('\t'),
                        b'u' => {
                            let end = self.pos + 4;
                            let hex =
                                std::str::from_utf8(&self.bytes[self.pos..end]).map_err(|_| ())?;
                            self.pos = end;
                            let code = u32::from_str_radix(hex, 16).map_err(|_| ())?;
                            text.push(char::from_u32(code).ok_or(())?);
                        }
                        _ => return Err(()),
                    }
                }
                other => text.push(char::from(other)),
            }
        }
    }

    fn number(&mut self) -> Json {
        let start = self.pos;
        while let Some(byte) = self.peek() {
            if byte == b'-'
                || byte == b'+'
                || byte == b'.'
                || byte == b'e'
                || byte == b'E'
                || byte.is_ascii_digit()
            {
                self.pos += 1;
            } else {
                break;
            }
        }
        Json::Number(
            std::str::from_utf8(&self.bytes[start..self.pos])
                .unwrap()
                .to_string(),
        )
    }

    fn literal(&mut self, expected: &str) -> Result<(), ()> {
        let end = self.pos + expected.len();
        if self.bytes.get(self.pos..end) == Some(expected.as_bytes()) {
            self.pos = end;
            Ok(())
        } else {
            Err(())
        }
    }

    fn skip_ws(&mut self) {
        while let Some(byte) = self.peek() {
            if byte.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn expect(&mut self, expected: u8) -> Result<(), ()> {
        if self.peek() == Some(expected) {
            self.pos += 1;
            Ok(())
        } else {
            Err(())
        }
    }
}

fn fixture_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/positions")
        .join(name)
}

fn fixture_text(name: &str) -> String {
    let path = fixture_path(name);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

fn fixture_json(name: &str) -> Json {
    JsonParser::parse(&fixture_text(name)).expect("fixture JSON must parse")
}

fn parse_output_json(text: &str) -> Json {
    JsonParser::parse(text).expect("CLI JSON output must be one parseable document")
}

// ---------------------------------------------------------------------------
// Temp directory and shared test doubles
// ---------------------------------------------------------------------------

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "uniclaviger-acceptance-{label}-{}-{nanos}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn default_scope() -> Scope {
    Scope::new("config-default", Network::MainnetBeta)
}

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

#[derive(Clone)]
struct ScriptedTransport {
    state: Rc<RefCell<TransportState>>,
}

type TransportHandler = Box<dyn FnMut(&HttpRequest) -> Result<HttpResponse, TransportError>>;

struct TransportState {
    handler: TransportHandler,
    calls: Vec<String>,
}

impl ScriptedTransport {
    fn new<F>(handler: F) -> Self
    where
        F: FnMut(&HttpRequest) -> Result<HttpResponse, TransportError> + 'static,
    {
        Self {
            state: Rc::new(RefCell::new(TransportState {
                handler: Box::new(handler),
                calls: Vec::new(),
            })),
        }
    }

    fn empty_all(slot: u64) -> Self {
        Self::new(move |_| Ok(HttpResponse::ok(empty_all_portfolio_body(slot))))
    }

    fn call_count(&self) -> usize {
        self.state.borrow().calls.len()
    }
}

impl HttpTransport for ScriptedTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let mut state = self.state.borrow_mut();
        state.calls.push(request.url.clone());
        (state.handler)(request)
    }
}

fn portfolio_section_status(indexed: bool, slot: u64, errors: &str) -> String {
    format!(
        r#"{{"indexed":{indexed},"positionsRefreshedOn":"2026-12-17T11:00:00.000Z","pricesRefreshedOn":"2026-12-17T11:30:00.000Z","errors":[{errors}],"appliedSlot":{slot}}}"#
    )
}

fn portfolio_response(sections: &[(&str, String)], arrays: &[(&str, &str)]) -> String {
    let sections_json = sections
        .iter()
        .map(|(name, status)| format!(r#""{name}":{status}"#))
        .collect::<Vec<_>>()
        .join(",");
    let arrays_json = arrays
        .iter()
        .map(|(name, array)| format!(r#""{name}":{array}"#))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"timestamp":"2026-12-17T12:00:00.000Z","sections":{{{sections_json}}},{arrays_json}}}"#
    )
}

fn empty_all_portfolio_body(slot: u64) -> String {
    let sections: Vec<(&str, String)> = PortfolioSection::ALL
        .iter()
        .map(|section| (section.as_str(), portfolio_section_status(true, slot, "")))
        .collect();
    let arrays: Vec<(&str, &str)> = PortfolioSection::ALL
        .iter()
        .map(|section| (section.as_str(), "[]"))
        .collect();
    portfolio_response(&sections, &arrays)
}

#[derive(Clone)]
struct ScriptedKlend {
    state: Rc<RefCell<KlendState>>,
}

type ScanHandler = Box<dyn FnMut(&AccountScanQuery) -> ScanPage>;

struct KlendState {
    scan: ScanHandler,
    accounts: BTreeMap<String, AccountResponse>,
    scan_calls: usize,
}

impl ScriptedKlend {
    fn empty_complete() -> Self {
        Self::from_handler(
            |_| ScanPage::Page {
                accounts: Vec::new(),
                next_cursor: None,
                context_slot: Some(Slot(1000)),
            },
            Vec::new(),
        )
    }

    fn from_pages(pages: Vec<Vec<ChainAccount>>, reserves: Vec<ChainAccount>) -> Self {
        let mut queue: VecDeque<ScanPage> = VecDeque::new();
        let count = pages.len();
        for (index, accounts) in pages.into_iter().enumerate() {
            let next_cursor = if index + 1 < count {
                Some(format!("page-{}", index + 2))
            } else {
                None
            };
            queue.push_back(ScanPage::Page {
                accounts,
                next_cursor,
                context_slot: Some(Slot(1000)),
            });
        }
        Self::from_handler(
            move |_| {
                queue.pop_front().unwrap_or_else(|| ScanPage::Page {
                    accounts: Vec::new(),
                    next_cursor: None,
                    context_slot: Some(Slot(1000)),
                })
            },
            reserves,
        )
    }

    fn from_handler<F>(handler: F, reserves: Vec<ChainAccount>) -> Self
    where
        F: FnMut(&AccountScanQuery) -> ScanPage + 'static,
    {
        let mut accounts = BTreeMap::new();
        for reserve in reserves {
            accounts.insert(
                reserve.address.as_str().to_string(),
                AccountResponse::Found(reserve),
            );
        }
        Self {
            state: Rc::new(RefCell::new(KlendState {
                scan: Box::new(handler),
                accounts,
                scan_calls: 0,
            })),
        }
    }

    fn scan_calls(&self) -> usize {
        self.state.borrow().scan_calls
    }
}

impl KlendAccountSource for ScriptedKlend {
    fn scan_program_accounts(&mut self, query: &AccountScanQuery) -> ScanPage {
        let mut state = self.state.borrow_mut();
        state.scan_calls += 1;
        (state.scan)(query)
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        let state = self.state.borrow();
        state
            .accounts
            .get(address.as_str())
            .cloned()
            .unwrap_or(AccountResponse::NotFound { context_slot: None })
    }
}

#[derive(Clone)]
struct SharedTerminal {
    state: Rc<RefCell<TerminalState>>,
}

struct TerminalState {
    prompts: Vec<String>,
    lines: VecDeque<Result<Option<String>, SafeError>>,
    outputs: Vec<String>,
}

impl SharedTerminal {
    fn new() -> Self {
        Self {
            state: Rc::new(RefCell::new(TerminalState {
                prompts: Vec::new(),
                lines: VecDeque::new(),
                outputs: Vec::new(),
            })),
        }
    }

    fn with_answer(answer: &str) -> Self {
        let terminal = Self::new();
        terminal.push_line(answer);
        terminal
    }

    fn push_line(&self, line: &str) {
        self.state
            .borrow_mut()
            .lines
            .push_back(Ok(Some(line.to_string())));
    }

    fn prompts(&self) -> Vec<String> {
        self.state.borrow().prompts.clone()
    }
}

impl TerminalIo for SharedTerminal {
    fn write_prompt(&mut self, prompt: &str) -> Result<(), SafeError> {
        self.state.borrow_mut().prompts.push(prompt.to_string());
        Ok(())
    }

    fn read_line(&mut self) -> Result<Option<String>, SafeError> {
        self.state
            .borrow_mut()
            .lines
            .pop_front()
            .unwrap_or(Ok(None))
    }

    fn write_output(&mut self, content: &str) -> Result<(), SafeError> {
        self.state.borrow_mut().outputs.push(content.to_string());
        Ok(())
    }
}

struct TestIo {
    address: Option<String>,
    address_reads: usize,
    outputs: Vec<RenderedOutput>,
    write_failure: bool,
    cancel_after_checks: Option<usize>,
    cancel_checks: usize,
}

impl TestIo {
    fn new() -> Self {
        Self {
            address: None,
            address_reads: 0,
            outputs: Vec::new(),
            write_failure: false,
            cancel_after_checks: None,
            cancel_checks: 0,
        }
    }
}

impl HostIo for TestIo {
    fn read_address(&mut self) -> ProcessResult<AddressCandidate> {
        self.address_reads += 1;
        match &self.address {
            Some(raw) => ProcessResult::Completed(AddressCandidate::from_input(raw.clone())),
            None => ProcessResult::Refused(SafeError::new(
                SafeErrorCode::InvalidInput,
                "no public address was provided",
            )),
        }
    }

    fn write_output(&mut self, rendered: &RenderedOutput) -> ProcessResult<()> {
        self.outputs.push(rendered.clone());
        if self.write_failure {
            ProcessResult::Failed(SafeError::new(
                SafeErrorCode::OutputFailed,
                "terminal output could not be written",
            ))
        } else {
            ProcessResult::Completed(())
        }
    }

    fn cancel_requested(&mut self) -> bool {
        self.cancel_checks += 1;
        self.cancel_after_checks
            .is_some_and(|limit| self.cancel_checks > limit)
    }
}

struct OfflineApp {
    store: LocalStore,
    clock: FixedClock,
    io: TestIo,
    terminal: SharedTerminal,
    transport: ScriptedTransport,
    klend: ScriptedKlend,
    metrics: MetricTable,
    config: HostConfig,
    request_counter: u64,
}

impl OfflineApp {
    fn new(root: &Path, transport: ScriptedTransport, klend: ScriptedKlend) -> Self {
        Self {
            store: LocalStore::new(root),
            clock: FixedClock::new(Timestamp::from_millis(NOW)),
            io: TestIo::new(),
            terminal: SharedTerminal::new(),
            transport,
            klend,
            metrics: MetricTable::new(),
            config: HostConfig::standard(),
            request_counter: 0,
        }
    }

    fn run_scope(&mut self, scope: Scope, command: HostCommand, mode: OutputMode) -> HostOutcome {
        self.request_counter += 1;
        let request = HostRequest {
            request_id: RequestId(format!("req-acceptance-{}", self.request_counter)),
            scope,
            command,
            mode,
        };
        let mut tasks = RealTaskRunner::new(
            self.store.clone(),
            Box::new(self.transport.clone()),
            PortfolioConfig::new("https://offline.test"),
            Box::new(self.klend.clone()),
            Box::new(self.metrics.clone()),
            Box::new(self.terminal.clone()),
        );
        let mut host = Host::new(&mut tasks, &self.clock, &mut self.io, self.config.clone());
        host.run(request)
    }

    fn run(&mut self, command: HostCommand, mode: OutputMode) -> HostOutcome {
        self.run_scope(default_scope(), command, mode)
    }

    fn bind(&mut self, raw: &str, mode: OutputMode) -> HostOutcome {
        self.io.address = Some(raw.to_string());
        self.run(HostCommand::Bind, mode)
    }

    fn bind_bound(&mut self, raw: &str) -> HostOutcome {
        let outcome = self.bind(raw, OutputMode::Json);
        assert_eq!(outcome.status, HostStatus::Reported);
        outcome
    }

    fn last_output(&self) -> &str {
        &self.io.outputs.last().expect("expected output").content
    }

    fn set_klend(&mut self, klend: ScriptedKlend) {
        self.klend = klend;
    }

    fn set_transport(&mut self, transport: ScriptedTransport) {
        self.transport = transport;
    }
}

// ---------------------------------------------------------------------------
// Protocol account builders and fixture-derived KLend worlds
// ---------------------------------------------------------------------------

const LOCAL_OBL_LEN: usize = 3344;
const LOCAL_RES_LEN: usize = 8624;
const LOCAL_OBL_DISC: [u8; 8] = [168, 206, 141, 106, 88, 76, 172, 167];
const LOCAL_RES_DISC: [u8; 8] = [43, 242, 204, 202, 26, 247, 59, 127];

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
    let bytes = WalletAddress::parse(address)
        .unwrap_or_else(|_| panic!("invalid fixture address {address}"))
        .bytes();
    data[offset..offset + 32].copy_from_slice(&bytes);
}

fn address_from_seed(seed: u8) -> String {
    WalletAddress::from_bytes([seed; 32]).as_str().to_string()
}

fn factor_limbs(factor: u128) -> [u64; 4] {
    [factor as u64, (factor >> 64) as u64, 0, 0]
}

#[derive(Clone)]
struct DepositSpec {
    reserve: String,
    certificate_atoms: u64,
}

#[derive(Clone)]
struct BorrowSpec {
    reserve: String,
    borrowed_amount_sf: u128,
    factor: u128,
}

#[derive(Clone)]
struct ObligationSpec {
    address: String,
    market: String,
    owner: String,
    deposits: Vec<DepositSpec>,
    borrows: Vec<BorrowSpec>,
    slot: u64,
    timestamp: u32,
}

impl ObligationSpec {
    fn build(&self) -> Vec<u8> {
        assert!(self.deposits.len() <= 8);
        assert!(self.borrows.len() <= 5);
        let mut data = vec![0u8; LOCAL_OBL_LEN];
        data[..8].copy_from_slice(&LOCAL_OBL_DISC);
        write_u64(&mut data, 8, 0);
        write_u64(&mut data, 16, self.slot);
        write_u32(&mut data, 28, self.timestamp);
        write_pubkey(&mut data, 32, &self.market);
        write_pubkey(&mut data, 64, &self.owner);
        for (index, deposit) in self.deposits.iter().enumerate() {
            let base = 96 + index * 136;
            write_pubkey(&mut data, base, &deposit.reserve);
            write_u64(&mut data, base + 32, deposit.certificate_atoms);
        }
        for (index, borrow) in self.borrows.iter().enumerate() {
            let base = 1208 + index * 200;
            write_pubkey(&mut data, base, &borrow.reserve);
            for (limb_index, limb) in factor_limbs(borrow.factor).iter().enumerate() {
                write_u64(&mut data, base + 32 + limb_index * 8, *limb);
            }
            write_u128(&mut data, base + 88, borrow.borrowed_amount_sf);
        }
        data
    }

    fn raw(&self) -> ChainAccount {
        ChainAccount {
            address: AccountId::new(self.address.clone()),
            owner: AccountId::new(KLEND_PROGRAM_ID),
            data: self.build(),
            slot: Some(Slot(self.slot)),
        }
    }
}

#[derive(Clone)]
struct ReserveSpec {
    address: String,
    version: u64,
    market: String,
    mint: String,
    decimals: u8,
    available_atoms: u64,
    borrowed_sf: u128,
    protocol_fee_sf: u128,
    referrer_fee_sf: u128,
    pending_fee_sf: u128,
    collateral_supply: u64,
    factor: u128,
    slot: u64,
    timestamp: u32,
}

impl ReserveSpec {
    fn simple(address: &str, market: &str, mint: &str, decimals: u8, slot: u64) -> Self {
        Self {
            address: address.to_string(),
            version: 1,
            market: market.to_string(),
            mint: mint.to_string(),
            decimals,
            available_atoms: 1_000_000_000_000_000,
            borrowed_sf: 0,
            protocol_fee_sf: 0,
            referrer_fee_sf: 0,
            pending_fee_sf: 0,
            collateral_supply: 1_000_000_000_000_000,
            factor: SCALE_SF,
            slot,
            timestamp: 1_700_000_000,
        }
    }

    fn build(&self) -> Vec<u8> {
        let mut data = vec![0u8; LOCAL_RES_LEN];
        data[..8].copy_from_slice(&LOCAL_RES_DISC);
        write_u64(&mut data, 8, self.version);
        write_u64(&mut data, 16, self.slot);
        write_u32(&mut data, 28, self.timestamp);
        write_pubkey(&mut data, 32, &self.market);
        write_pubkey(&mut data, 128, &self.mint);
        write_u64(&mut data, 224, self.available_atoms);
        write_u128(&mut data, 232, self.borrowed_sf);
        write_u64(&mut data, 272, u64::from(self.decimals));
        for (index, limb) in factor_limbs(self.factor).iter().enumerate() {
            write_u64(&mut data, 296 + index * 8, *limb);
        }
        write_u128(&mut data, 344, self.protocol_fee_sf);
        write_u128(&mut data, 360, self.referrer_fee_sf);
        write_u128(&mut data, 376, self.pending_fee_sf);
        write_u64(&mut data, 2592, self.collateral_supply);
        data
    }

    fn raw(&self) -> ChainAccount {
        ChainAccount {
            address: AccountId::new(self.address.clone()),
            owner: AccountId::new(KLEND_PROGRAM_ID),
            data: self.build(),
            slot: Some(Slot(self.slot)),
        }
    }
}

fn decimal_to_atoms(text: &str, decimals: u8) -> u64 {
    let (whole, fraction) = match text.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (text, ""),
    };
    assert!(fraction.len() <= usize::from(decimals));
    let whole: u128 = whole.parse().unwrap();
    let mut fraction = fraction.to_string();
    while fraction.len() < usize::from(decimals) {
        fraction.push('0');
    }
    let fraction: u128 = if fraction.is_empty() {
        0
    } else {
        fraction.parse().unwrap()
    };
    let scale = 10u128.pow(u32::from(decimals));
    u64::try_from(whole * scale + fraction).unwrap()
}

struct SyntheticWorld {
    raw_pages: Vec<Vec<ChainAccount>>,
    reserves: Vec<ChainAccount>,
}

fn build_synthetic_world() -> SyntheticWorld {
    let fixture_value = fixture_json("synthetic-wallet-a.json");
    let wallet = fixture_value.get("wallet").as_str().to_string();
    let pages = fixture_value.get("pages").as_arr();

    let mut reserve_map: BTreeMap<(String, String, String), (String, u8)> = BTreeMap::new();
    let mut next_reserve_seed = 0x40u8;
    let first_market = pages[0].get("records").as_arr()[0]
        .get("market")
        .as_str()
        .to_string();
    for page in pages {
        for record in page.get("records").as_arr() {
            let market = record.get("market").as_str().to_string();
            for line in record.get("lines").as_arr() {
                let fixture_reserve = line.get("reserve").as_str().to_string();
                let mint = line.get("mint").as_str().to_string();
                let decimals = u8::try_from(line.get("decimals").as_u64()).unwrap();
                reserve_map
                    .entry((market.clone(), fixture_reserve.clone(), mint))
                    .or_insert_with(|| {
                        let actual = if market == first_market {
                            fixture_reserve
                        } else {
                            let generated = address_from_seed(next_reserve_seed);
                            next_reserve_seed += 1;
                            generated
                        };
                        (actual, decimals)
                    });
            }
        }
    }

    let mut reserve_specs: BTreeMap<String, ReserveSpec> = BTreeMap::new();
    for ((market, _fixture_reserve, mint), (actual, decimals)) in &reserve_map {
        reserve_specs.entry(actual.clone()).or_insert_with(|| {
            let mut spec = ReserveSpec::simple(actual, market, mint, *decimals, 1000);
            spec.factor = SCALE_SF + SCALE_SF / 4;
            spec
        });
    }
    let reserves: Vec<ChainAccount> = reserve_specs.values().map(ReserveSpec::raw).collect();

    let mut raw_pages = Vec::new();
    for page in pages {
        let mut page_accounts = Vec::new();
        for record in page.get("records").as_arr() {
            let market = record.get("market").as_str().to_string();
            let obligation_address = record.get("obligation").as_str().to_string();
            let record_owner = record
                .opt("wallet")
                .map(|value| value.as_str().to_string())
                .unwrap_or_else(|| wallet.clone());
            let mut deposits = Vec::new();
            let mut borrows = Vec::new();
            for line in record.get("lines").as_arr() {
                let direction = line.get("direction").as_str();
                let mint = line.get("mint").as_str().to_string();
                let fixture_reserve = line.get("reserve").as_str().to_string();
                let decimals = u8::try_from(line.get("decimals").as_u64()).unwrap();
                let amount = line.get("amount").as_str().to_string();
                let (actual_reserve, _) = reserve_map
                    .get(&(market.clone(), fixture_reserve.clone(), mint.clone()))
                    .cloned()
                    .unwrap();
                let expected_atoms = decimal_to_atoms(&amount, decimals);
                match direction {
                    "deposit" => deposits.push(DepositSpec {
                        reserve: actual_reserve.clone(),
                        certificate_atoms: expected_atoms,
                    }),
                    "borrow" => {
                        assert_eq!((expected_atoms * 4) % 5, 0);
                        let stored_atoms = expected_atoms * 4 / 5;
                        borrows.push(BorrowSpec {
                            reserve: actual_reserve.clone(),
                            borrowed_amount_sf: u128::from(stored_atoms) * SCALE_SF,
                            factor: SCALE_SF,
                        });
                    }
                    other => panic!("unexpected direction {other}"),
                }
            }
            let spec = ObligationSpec {
                address: obligation_address,
                market,
                owner: record_owner,
                deposits,
                borrows,
                slot: 1000,
                timestamp: 1_700_000_000,
            };
            page_accounts.push(spec.raw());
        }
        raw_pages.push(page_accounts);
    }

    SyntheticWorld {
        raw_pages,
        reserves,
    }
}

fn one_obligation_world(
    obligation: &str,
    market: &str,
    reserve: &str,
    mint: &str,
    decimals: u8,
    deposit_atoms: u64,
    slot: u64,
) -> ScriptedKlend {
    let obligation_spec = ObligationSpec {
        address: obligation.to_string(),
        market: market.to_string(),
        owner: WALLET_A.to_string(),
        deposits: vec![DepositSpec {
            reserve: reserve.to_string(),
            certificate_atoms: deposit_atoms,
        }],
        borrows: Vec::new(),
        slot,
        timestamp: 1_700_000_000,
    };
    let reserve_spec = ReserveSpec::simple(reserve, market, mint, decimals, slot);
    ScriptedKlend::from_pages(vec![vec![obligation_spec.raw()]], vec![reserve_spec.raw()])
}

// Minimal single-obligation world used by R8 scripted comparison.
fn complete_world() -> ScriptedKlend {
    let reserve = address_from_seed(0xE0);
    ScriptedKlend::from_pages(
        vec![vec![
            ObligationSpec {
                address: OBLIGATION_A1.to_string(),
                market: MARKET_1.to_string(),
                owner: WALLET_A.to_string(),
                deposits: vec![DepositSpec {
                    reserve: reserve.clone(),
                    certificate_atoms: 10 * 1_000_000_000,
                }],
                borrows: Vec::new(),
                slot: 1000,
                timestamp: 1_700_000_000,
            }
            .raw(),
        ]],
        vec![ReserveSpec::simple(&reserve, MARKET_1, MINT_SOL, 9, 1000).raw()],
    )
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_files(&path, out);
            } else {
                out.push(path);
            }
        }
    }
}

fn binding_json_state(json: &Json) -> (String, Option<String>, u64) {
    let binding = json.get("binding");
    let state = binding.get("state").as_str().to_string();
    let wallet = match binding.get("wallet") {
        Json::Null => None,
        other => Some(other.as_str().to_string()),
    };
    let revision = binding.get("revision").as_u64();
    (state, wallet, revision)
}

#[test]
fn binding_persists_across_reopen_and_isolates_scopes() {
    let temp = TempDir::new("persist");
    let transport = ScriptedTransport::empty_all(1000);
    let klend = ScriptedKlend::empty_complete();
    let mut app = OfflineApp::new(&temp.path, transport.clone(), klend.clone());

    let outcome = app.bind(WALLET_A, OutputMode::Text);
    assert_eq!(outcome.status, HostStatus::Reported);
    let text = app.last_output().to_string();
    assert!(text.contains(WALLET_A));
    assert!(text.contains("mainnet-beta"));
    assert!(text.contains("read-only"));
    assert!(text.contains("does not prove ownership or grant signing authority"));
    assert_eq!(
        outcome.report.as_ref().unwrap().binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );
    assert_eq!(
        outcome.report.as_ref().unwrap().scope,
        Some(default_scope())
    );

    let file = binding_file_path(&temp.path, &default_scope());
    assert!(file.exists());
    let stored = fs::read_to_string(&file).unwrap();
    assert!(stored.contains(CONFIG_VERSION));
    assert_eq!(stored.matches(WALLET_A).count(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(file.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }

    // Reopening the CLI over the same root shows the same full address,
    // network and read-only purpose.
    let mut reopened = OfflineApp::new(&temp.path, transport.clone(), klend.clone());
    let outcome = reopened.run(HostCommand::View, OutputMode::Json);
    assert_eq!(outcome.status, HostStatus::Reported);
    let json = parse_output_json(reopened.last_output());
    assert_eq!(
        binding_json_state(&json),
        ("bound".to_string(), Some(WALLET_A.to_string()), 1)
    );
    assert_eq!(json.get("scope").get("network").as_str(), "mainnet-beta");
    assert_eq!(json.get("scope").get("configId").as_str(), "config-default");
    assert_eq!(json.get("status").as_str(), "complete");

    // Another network or configuration identity is not automatically bound.
    let devnet_scope = Scope::new("config-default", Network::Devnet);
    let outcome = reopened.run_scope(devnet_scope.clone(), HostCommand::View, OutputMode::Json);
    assert_eq!(
        binding_json_state(&parse_output_json(reopened.last_output())),
        ("unbound".to_string(), None, 0)
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    let other_scope = Scope::new("other-config", Network::MainnetBeta);
    reopened.run_scope(other_scope.clone(), HostCommand::View, OutputMode::Json);
    assert_eq!(
        binding_json_state(&parse_output_json(reopened.last_output())),
        ("unbound".to_string(), None, 0)
    );

    // An unbound scope issues zero source requests and returns no stale data.
    let requests_before = transport.call_count();
    let scans_before = klend.scan_calls();
    reopened.run_scope(devnet_scope.clone(), HostCommand::Query, OutputMode::Text);
    let text = reopened.last_output().to_string();
    assert_eq!(transport.call_count(), requests_before);
    assert_eq!(klend.scan_calls(), scans_before);
    assert!(text.contains("unbound"));
    assert!(text.contains("bind a public address first"));
    assert!(!text.contains(WALLET_A));
    assert!(text.contains("Positions: unavailable"));

    // Unbind removes only the local setting, keeps an address-free revision
    // marker and issues no chain request.
    let requests_before = transport.call_count();
    let scans_before = klend.scan_calls();
    let outcome = reopened.run(HostCommand::Unbind, OutputMode::Json);
    assert_eq!(outcome.status, HostStatus::Reported);
    let json = parse_output_json(reopened.last_output());
    assert_eq!(binding_json_state(&json), ("cleared".to_string(), None, 2));
    assert_eq!(json.get("command").as_str(), "unbind");
    let stored = fs::read_to_string(&file).unwrap();
    assert!(!stored.contains(WALLET_A));
    assert!(stored.contains(CONFIG_VERSION));
    assert_eq!(transport.call_count(), requests_before);
    assert_eq!(klend.scan_calls(), scans_before);

    // Reopen after clear and query again: still zero source requests, no old
    // results, and a prompt to bind first.
    let mut after_clear = OfflineApp::new(&temp.path, transport.clone(), klend.clone());
    after_clear.run(HostCommand::Query, OutputMode::Json);
    let json = parse_output_json(after_clear.last_output());
    assert_eq!(binding_json_state(&json), ("cleared".to_string(), None, 2));
    assert_eq!(json.get("status").as_str(), "error");
    assert_eq!(json.get("positions").as_arr().len(), 0);
    assert!(json.get("target") == &Json::Null);
    let issues = json.get("issues").as_arr();
    assert!(
        issues
            .iter()
            .any(|issue| issue.get("code").as_str() == "unbound")
    );
    assert_eq!(transport.call_count(), requests_before);
    assert_eq!(klend.scan_calls(), scans_before);
}

struct RacingTasks {
    inner: RealTaskRunner,
    store: LocalStore,
    scope: Scope,
    expected_revision: Revision,
    attacker: WalletAddress,
}

impl HostTasks for RacingTasks {
    fn binding_task(&mut self, input: BindingTaskInput) -> BindingTaskOutcome {
        self.inner.binding_task(input)
    }

    fn view_binding(&mut self, input: ViewBindingInput) -> ViewBindingOutcome {
        self.inner.view_binding(input)
    }

    fn unbind_binding(&mut self, input: UnbindBindingInput) -> UnbindBindingOutcome {
        self.inner.unbind_binding(input)
    }

    fn query_task(&mut self, task: TaskDescriptor, input: QueryTaskInput) -> QueryTaskOutcome {
        self.inner.query_task(task, input)
    }

    fn validate_address(&mut self, input: ValidateAddressInput) -> ValidateAddressOutcome {
        self.inner.validate_address(input)
    }

    fn read_binding(&mut self, input: Scope) -> uniclaviger_store::StoreReadOutcome {
        self.inner.read_binding(input)
    }

    fn confirm_rebind(&mut self, input: RebindConfirmation) -> ProcessResult<ConfirmationOutcome> {
        let requested = self.inner.confirm_rebind(input);
        let raced = StoreWriteTask::new(&self.store)
            .run(&ConditionalWriteProposal {
                scope: self.scope.clone(),
                expected_revision: self.expected_revision,
                change: BindingChange::Set(self.attacker.clone()),
            })
            .result;
        assert!(
            matches!(raced, StoreWriteResult::Applied(_)),
            "race write failed: {raced:?}"
        );
        requested
    }

    fn store_binding(&mut self, input: ConditionalWriteProposal) -> StoreTaskOutcome {
        self.inner.store_binding(input)
    }

    fn collect_portfolio(&mut self, input: PortfolioReadRequest) -> ExternalEvidence {
        self.inner.collect_portfolio(input)
    }

    fn collect_klend(&mut self, task: TaskDescriptor, input: KlendReadRequest) -> ExternalEvidence {
        self.inner.collect_klend(task, input)
    }

    fn collect_metrics(&mut self, input: MetricsReadRequest) -> ExternalEvidence {
        self.inner.collect_metrics(input)
    }

    fn project_output(
        &mut self,
        task: TaskDescriptor,
        input: OutputRequest,
    ) -> ProcessResult<RenderedOutput> {
        self.inner.project_output(task, input)
    }
}

#[test]
fn rebind_same_invalid_sensitive_cancel_stale_and_write_failure_keep_invariants() {
    let temp = TempDir::new("rebind");
    let transport = ScriptedTransport::empty_all(1000);
    let klend = ScriptedKlend::empty_complete();
    let mut app = OfflineApp::new(&temp.path, transport.clone(), klend.clone());
    app.bind_bound(WALLET_A);
    let file = binding_file_path(&temp.path, &default_scope());
    let bound_bytes = fs::read(&file).unwrap();

    // Re-entering the same address creates no duplicate record or write.
    let outcome = app.bind(WALLET_A, OutputMode::Text);
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(
        outcome.report.unwrap().binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );
    assert_eq!(fs::read(&file).unwrap(), bound_bytes);
    assert_eq!(
        fs::read_to_string(&file).unwrap().matches(WALLET_A).count(),
        1
    );

    // Invalid lengths, illegal characters and simulated secret arrays are all
    // refused with a fixed reason and never echoed into output or files.
    let sensitive_samples = ["111112222233333", "0OIl", SECRET_ARRAY, LONG_KEY];
    for sample in sensitive_samples {
        let outcome = app.bind(sample, OutputMode::Text);
        assert_eq!(outcome.status, HostStatus::Reported);
        let report = outcome.report.as_ref().unwrap();
        assert_eq!(report.status, Completeness::Error);
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == IssueCode::InvalidInput)
        );
        let rendered = app.last_output().to_string();
        assert!(!rendered.contains(sample), "raw input echoed in output");
        assert!(!format!("{report:?}").contains(sample));
        assert_eq!(fs::read(&file).unwrap(), bound_bytes);
    }
    let mut files = Vec::new();
    collect_files(&temp.path, &mut files);
    for path in &files {
        let bytes = fs::read(path).unwrap();
        for sample in [SECRET_ARRAY, LONG_KEY] {
            assert!(
                !bytes
                    .windows(sample.len())
                    .any(|window| window == sample.as_bytes()),
                "sensitive sample leaked into {}",
                path.display()
            );
        }
    }

    // Cancel and unconfirmed answers keep A and do not write.
    for answer in ["no", "maybe"] {
        app.terminal.push_line(answer);
        let outcome = app.bind(WALLET_B, OutputMode::Text);
        assert_eq!(outcome.status, HostStatus::Reported);
        let report = outcome.report.unwrap();
        assert_eq!(report.command, CommandKind::Rebind);
        assert_eq!(
            report.binding,
            Binding::bound(Revision(1), wallet(WALLET_A))
        );
        assert_eq!(fs::read(&file).unwrap(), bound_bytes);
    }
    let prompts = app.terminal.prompts();
    assert!(prompts.len() >= 2);
    for prompt in &prompts {
        assert!(prompt.contains(WALLET_A));
        assert!(prompt.contains(WALLET_B));
        assert!(prompt.contains("mainnet-beta"));
        for sample in [SECRET_ARRAY, LONG_KEY] {
            assert!(!prompt.contains(sample));
        }
    }

    // A failed local write keeps A and reports not submitted.
    app.terminal.push_line("yes");
    let dir = file.parent().unwrap().to_path_buf();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
        let outcome = app.bind(WALLET_B, OutputMode::Text);
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        let report = outcome.report.as_ref().unwrap();
        assert_eq!(report.status, Completeness::Error);
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.code == IssueCode::WriteNotSubmitted)
        );
        assert_eq!(
            report.binding,
            Binding::bound(Revision(1), wallet(WALLET_A))
        );
        assert_eq!(fs::read(&file).unwrap(), bound_bytes);
    }

    // Explicit confirmation successfully replaces A with B.
    app.terminal.push_line("yes");
    let outcome = app.bind(WALLET_B, OutputMode::Json);
    assert_eq!(outcome.status, HostStatus::Reported);
    let json = parse_output_json(app.last_output());
    assert_eq!(
        binding_json_state(&json),
        ("bound".to_string(), Some(WALLET_B.to_string()), 2)
    );
    assert_eq!(
        read_binding(&app.store, &default_scope()).unwrap(),
        Binding::bound(Revision(2), wallet(WALLET_B))
    );

    // A stale confirmation whose revision was superseded by a concurrent C
    // write cannot overwrite C with D.
    let terminal = SharedTerminal::with_answer("yes");
    let mut io = TestIo::new();
    io.address = Some(WALLET_D.to_string());
    let inner = RealTaskRunner::new(
        app.store.clone(),
        Box::new(app.transport.clone()),
        PortfolioConfig::new("https://offline.test"),
        Box::new(app.klend.clone()),
        Box::new(app.metrics.clone()),
        Box::new(terminal),
    );
    let mut tasks = RacingTasks {
        inner,
        store: app.store.clone(),
        scope: default_scope(),
        expected_revision: Revision(2),
        attacker: wallet(WALLET_C),
    };
    let clock = FixedClock::new(Timestamp::from_millis(NOW));
    let outcome = {
        let mut host = Host::new(&mut tasks, &clock, &mut io, HostConfig::standard());
        host.run(HostRequest {
            request_id: RequestId("req-stale".to_string()),
            scope: default_scope(),
            command: HostCommand::Bind,
            mode: OutputMode::Json,
        })
    };
    assert_eq!(outcome.status, HostStatus::Reported);
    let rendered = &io.outputs[0].content;
    let json = parse_output_json(rendered);
    assert_eq!(
        binding_json_state(&json),
        ("bound".to_string(), Some(WALLET_C.to_string()), 3)
    );
    assert_eq!(json.get("status").as_str(), "error");
    assert!(
        json.get("issues")
            .as_arr()
            .iter()
            .any(|issue| issue.get("code").as_str() == "write_conflict")
    );
    assert_eq!(
        read_binding(&app.store, &default_scope()).unwrap(),
        Binding::bound(Revision(3), wallet(WALLET_C))
    );
}

fn query_with(
    root: &Path,
    transport: ScriptedTransport,
    klend: ScriptedKlend,
    mode: OutputMode,
) -> (HostOutcome, String) {
    let mut app = OfflineApp::new(root, transport, klend);
    app.bind_bound(WALLET_A);
    let outcome = app.run(HostCommand::Query, mode);
    let output = app.last_output().to_string();
    (outcome, output)
}

fn record_obligation(record: &PositionRecord) -> Option<&str> {
    match &record.key.subject {
        PositionSubject::Obligation(locator) => Some(locator.obligation.as_str()),
        _ => None,
    }
}

fn position_map(report: &Report) -> BTreeMap<String, &PositionRecord> {
    let mut map = BTreeMap::new();
    for record in &report.positions {
        if let Some(obligation) = record_obligation(record) {
            map.insert(obligation.to_string(), record);
        }
    }
    map
}

fn observation_signature(observation: &Observation) -> String {
    format!(
        "{}|{}|{}|{}|{}|{:?}",
        observation.key.network,
        observation.key.wallet,
        observation.field.as_str(),
        observation
            .line
            .as_ref()
            .map(|line| format!(
                "{:?}:{}:{}",
                line.direction,
                line.mint.0,
                line.reserve
                    .as_ref()
                    .map(|r| r.0.as_str())
                    .unwrap_or("none")
            ))
            .unwrap_or_default(),
        observation.value_text(),
        observation.unit
    )
}

trait ObservationText {
    fn value_text(&self) -> String;
}

impl ObservationText for Observation {
    fn value_text(&self) -> String {
        match &self.value {
            ObservationValue::Decimal(decimal) => decimal.as_str().to_string(),
            ObservationValue::Boolean(flag) => flag.to_string(),
            ObservationValue::Text(text) => text.clone(),
            ObservationValue::Null => "null".to_string(),
            ObservationValue::Missing(reason) => format!("missing:{reason:?}"),
        }
    }
}

fn assert_synthetic_wallet_report(report: &Report) {
    let fixture = fixture_json("synthetic-wallet-a.json");
    assert_eq!(report.status, Completeness::Complete);
    let positions = position_map(report);
    assert_eq!(positions.len(), 3, "exactly A1, A2 and A3");
    let expected_unique: BTreeSet<String> = fixture
        .get("expected_unique_accounts")
        .as_arr()
        .iter()
        .map(|value| value.as_str().to_string())
        .collect();
    assert_eq!(
        positions.keys().cloned().collect::<BTreeSet<_>>(),
        expected_unique
    );
    assert!(!positions.contains_key(OBLIGATION_OTHER));
    assert!(!positions.contains_key(OBLIGATION_EMPTY));

    // Check each expected account line against the fixture values, including
    // A3 on the second page in the halted market.
    let expected_accounts = fixture.get("expected_accounts").as_arr();
    for expected in expected_accounts {
        let label = expected.get("label").as_str();
        let record = fixture
            .get("pages")
            .as_arr()
            .iter()
            .flat_map(|page| page.get("records").as_arr())
            .find(|record| record.get("record_id").as_str() == label)
            .unwrap();
        let obligation = record.get("obligation").as_str();
        let position = positions.get(obligation).expect("missing expected account");
        let mut buckets = BTreeMap::new();
        for (bucket, direction) in [
            ("deposit", Direction::Deposit),
            ("borrow", Direction::Borrow),
        ] {
            let expected_lines = expected.get(bucket).as_arr();
            let actual_lines: Vec<&Observation> = position
                .observations
                .iter()
                .filter(|observation| {
                    matches!(
                        observation.field.as_str(),
                        "borrowing.deposit_quantity" | "borrowing.borrow_quantity"
                    ) && observation
                        .line
                        .as_ref()
                        .is_some_and(|line| line.direction == direction)
                })
                .collect();
            assert_eq!(
                actual_lines.len(),
                expected_lines.len(),
                "line count mismatch for {label} {bucket}"
            );
            buckets.insert(bucket, actual_lines);
        }
        for bucket in ["deposit", "borrow"] {
            for expected_line in expected.get(bucket).as_arr() {
                let symbol = expected_line.get("symbol").as_str();
                let amount = expected_line.get("amount").as_str();
                let fixture_line = record
                    .get("lines")
                    .as_arr()
                    .iter()
                    .find(|line| {
                        line.get("mint_symbol").as_str() == symbol
                            && line.get("direction").as_str() == bucket
                    })
                    .unwrap();
                let mint = fixture_line.get("mint").as_str();
                let decimals = u8::try_from(fixture_line.get("decimals").as_u64()).unwrap();
                let observation = buckets[bucket]
                    .iter()
                    .find(|observation| {
                        observation
                            .line
                            .as_ref()
                            .is_some_and(|line| line.mint.0 == mint)
                    })
                    .unwrap_or_else(|| panic!("missing {bucket} {symbol} on {label}"));
                assert_eq!(
                    observation.value,
                    ObservationValue::Decimal(ExactDecimal::parse(amount).unwrap())
                );
                assert_eq!(observation.unit, Unit::TokenAmount(decimals));
                assert!(
                    observation
                        .line
                        .as_ref()
                        .unwrap()
                        .reserve
                        .as_ref()
                        .is_some_and(|reserve| !reserve.as_str().is_empty())
                );
                assert_eq!(observation.source.origin, SourceOrigin::KlendProgram);
                assert!(observation.source.locator.contains(KLEND_PROGRAM_ID));
                assert_eq!(observation.slot, Some(Slot(1000)));
                assert_eq!(
                    observation.data_time,
                    Some(Timestamp::from_millis(1_700_000_000_000))
                );
                assert_eq!(observation.observed_at, Timestamp::from_millis(NOW));
            }
        }
    }
}

fn report_observation_signatures(report: &Report) -> Vec<String> {
    let mut signatures: Vec<String> = report
        .positions
        .iter()
        .flat_map(|record| record.observations.iter())
        .map(observation_signature)
        .collect();
    signatures.sort();
    signatures
}

#[test]
fn synthetic_wallet_fixture_finds_each_account_once_across_pages_and_orderings() {
    let world = build_synthetic_world();
    let temp = TempDir::new("synthetic");
    let (outcome, _) = query_with(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::from_pages(world.raw_pages.clone(), world.reserves.clone()),
        OutputMode::Json,
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.clone().unwrap();
    assert_synthetic_wallet_report(&report);
    assert!(
        report
            .positions
            .iter()
            .all(|record| record.group == PageGroup::Borrowing)
    );

    // Reordering pages and records, or changing strategy labels, changes
    // nothing about the account set or facts.
    let mut reversed_pages: Vec<Vec<ChainAccount>> = world
        .raw_pages
        .iter()
        .map(|page| {
            let mut accounts = page.clone();
            accounts.reverse();
            accounts
        })
        .collect();
    reversed_pages.reverse();
    let temp_reordered = TempDir::new("synthetic-reordered");
    let (outcome, _) = query_with(
        &temp_reordered.path,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::from_pages(reversed_pages, world.reserves.clone()),
        OutputMode::Json,
    );
    let reordered = outcome.report.unwrap();
    assert_synthetic_wallet_report(&reordered);
    assert_eq!(
        report_observation_signatures(&reordered),
        report_observation_signatures(&report)
    );
}

struct VectorWorld {
    klend: ScriptedKlend,
    obligations: BTreeMap<String, String>,
    expected: BTreeMap<String, String>,
}

fn build_vector_world(reverse_borrow_factor: bool) -> VectorWorld {
    let vectors = fixture_json("hand-calculated-vectors.json");
    let list = vectors.get("vectors").as_arr();
    let by_id = |id: &str| -> &Json {
        list.iter()
            .find(|vector| vector.get("id").as_str() == id)
            .unwrap_or_else(|| panic!("missing vector {id}"))
    };

    let mut obligations = Vec::new();
    let mut reserves = Vec::new();
    let mut names: BTreeMap<String, (String, String, String, String)> = BTreeMap::new();
    let mut expected = BTreeMap::new();

    // Vector 1: reserve share conversion with three fee buckets.
    {
        let vector = by_id("1");
        let inputs = vector.get("inputs");
        let market = address_from_seed(0x10);
        let mint = address_from_seed(0x11);
        let reserve = address_from_seed(0x12);
        let obligation = address_from_seed(0x13);
        let decimals = u8::try_from(inputs.get("token_decimals").as_u64()).unwrap();
        let mut spec = ReserveSpec::simple(&reserve, &market, &mint, decimals, 1000);
        spec.available_atoms = inputs.get("available_atoms").as_u64();
        spec.borrowed_sf = inputs.get("borrowed_atoms").as_u128() * SCALE_SF;
        spec.protocol_fee_sf = inputs.get("protocol_fee_atoms").as_u128() * SCALE_SF;
        spec.referrer_fee_sf = inputs.get("cumulative_referral_fee_atoms").as_u128() * SCALE_SF;
        spec.pending_fee_sf = inputs.get("pending_referral_fee_atoms").as_u128() * SCALE_SF;
        spec.collateral_supply = inputs.get("supply_atoms").as_u64();
        spec.factor = SCALE_SF;
        reserves.push(spec.raw());
        obligations.push(ObligationSpec {
            address: obligation.clone(),
            market: market.clone(),
            owner: WALLET_A.to_string(),
            deposits: vec![DepositSpec {
                reserve: reserve.clone(),
                certificate_atoms: inputs.get("certificate_atoms").as_u64(),
            }],
            borrows: Vec::new(),
            slot: 1000,
            timestamp: 1_700_000_000,
        });
        names.insert(
            "vector_share".to_string(),
            (obligation, market, mint, reserve),
        );
        expected.insert(
            "vector_share".to_string(),
            vector.get("expected").as_str().to_string(),
        );
    }

    // Vectors 2 and 2.25: borrow accrual with unchanged and 1 -> 1.125 factor.
    for (index, id) in ["2", "2.25"].iter().enumerate() {
        let vector = by_id(id);
        let inputs = vector.get("inputs");
        let seed = 0x20u8 + (index as u8) * 0x10;
        let market = address_from_seed(seed);
        let mint = address_from_seed(seed + 1);
        let reserve = address_from_seed(seed + 2);
        let obligation = address_from_seed(seed + 3);
        let decimals = u8::try_from(inputs.get("token_decimals").as_u64()).unwrap();
        let old_factor: u128 = inputs
            .get("old_cumulative_factor_sf")
            .as_str()
            .parse()
            .unwrap();
        let current_factor: u128 = inputs
            .get("current_cumulative_factor_sf")
            .as_str()
            .parse()
            .unwrap();
        let mut spec = ReserveSpec::simple(&reserve, &market, &mint, decimals, 1000);
        spec.factor = if reverse_borrow_factor && *id == "2.25" {
            old_factor
        } else {
            current_factor
        };
        reserves.push(spec.raw());
        obligations.push(ObligationSpec {
            address: obligation.clone(),
            market: market.clone(),
            owner: WALLET_A.to_string(),
            deposits: Vec::new(),
            borrows: vec![BorrowSpec {
                reserve: reserve.clone(),
                borrowed_amount_sf: inputs.get("stored_borrow_atoms").as_u128() * SCALE_SF,
                factor: if reverse_borrow_factor && *id == "2.25" {
                    current_factor
                } else {
                    old_factor
                },
            }],
            slot: 1000,
            timestamp: 1_700_000_000,
        });
        let key = format!("vector_borrow_{id}");
        names.insert(key.clone(), (obligation, market, mint, reserve));
        expected.insert(key, vector.get("expected").as_str().to_string());
    }

    // Tiny non-zero atomic units at 9 and 18 decimals.
    for id in ["0.000000001", "lowest_fixed_point_unit"] {
        let vector = by_id(id);
        let inputs = vector.get("inputs");
        let seed = if id == "0.000000001" { 0x50u8 } else { 0x70u8 };
        let market = address_from_seed(seed);
        let mint = address_from_seed(seed + 1);
        let reserve = address_from_seed(seed + 2);
        let obligation = address_from_seed(seed + 3);
        let decimals = u8::try_from(inputs.get("token_decimals").as_u64()).unwrap();
        let atoms = inputs.get("raw_atoms").as_u64();
        let mut spec = ReserveSpec::simple(&reserve, &market, &mint, decimals, 1000);
        spec.available_atoms = atoms;
        spec.collateral_supply = atoms;
        spec.factor = SCALE_SF;
        reserves.push(spec.raw());
        obligations.push(ObligationSpec {
            address: obligation.clone(),
            market: market.clone(),
            owner: WALLET_A.to_string(),
            deposits: vec![DepositSpec {
                reserve: reserve.clone(),
                certificate_atoms: atoms,
            }],
            borrows: Vec::new(),
            slot: 1000,
            timestamp: 1_700_000_000,
        });
        let key = if id == "0.000000001" {
            "tiny_9".to_string()
        } else {
            "tiny_18".to_string()
        };
        names.insert(key.clone(), (obligation, market, mint, reserve));
        expected.insert(key, vector.get("expected").as_str().to_string());
    }

    // Same symbol, different mints and reserves must stay separate positions.
    {
        let market = address_from_seed(0x90);
        let mint_a = address_from_seed(0x91);
        let mint_b = address_from_seed(0x92);
        let reserve_a = address_from_seed(0x93);
        let reserve_b = address_from_seed(0x94);
        let obligation_a = address_from_seed(0x95);
        let obligation_b = address_from_seed(0x96);
        let amount = decimal_to_atoms("5", 9);
        for (reserve, mint, obligation) in [
            (&reserve_a, &mint_a, &obligation_a),
            (&reserve_b, &mint_b, &obligation_b),
        ] {
            let spec = ReserveSpec::simple(reserve, &market, mint, 9, 1000);
            reserves.push(spec.raw());
            obligations.push(ObligationSpec {
                address: obligation.clone(),
                market: market.clone(),
                owner: WALLET_A.to_string(),
                deposits: vec![DepositSpec {
                    reserve: reserve.clone(),
                    certificate_atoms: amount,
                }],
                borrows: Vec::new(),
                slot: 1000,
                timestamp: 1_700_000_000,
            });
        }
        names.insert(
            "same_symbol_a".to_string(),
            (obligation_a, market.clone(), mint_a, reserve_a),
        );
        names.insert(
            "same_symbol_b".to_string(),
            (obligation_b, market, mint_b, reserve_b),
        );
    }

    let raw_obligations: Vec<ChainAccount> = obligations.iter().map(ObligationSpec::raw).collect();
    let klend = ScriptedKlend::from_pages(vec![raw_obligations], reserves);
    VectorWorld {
        klend,
        obligations: names
            .into_iter()
            .map(|(name, (obligation, _, _, _))| (name, obligation))
            .collect(),
        expected,
    }
}

fn quantity_observation<'a>(
    report: &'a Report,
    obligation: &str,
    direction: Direction,
    mint: &str,
    reserve: &str,
) -> &'a Observation {
    let field = match direction {
        Direction::Deposit => "borrowing.deposit_quantity",
        Direction::Borrow => "borrowing.borrow_quantity",
        _ => panic!("unexpected direction"),
    };
    let matches: Vec<&Observation> = report
        .positions
        .iter()
        .flat_map(|record| record.observations.iter())
        .filter(|observation| {
            record_obligation_from_key(&observation.key) == Some(obligation)
                && observation.field.as_str() == field
                && observation.line.as_ref().is_some_and(|line| {
                    line.direction == direction
                        && line.mint.0 == mint
                        && line.reserve.as_ref().is_some_and(|r| r.0 == reserve)
                })
        })
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected one quantity observation for {obligation}"
    );
    matches[0]
}

fn record_obligation_from_key(key: &PositionKey) -> Option<&str> {
    match &key.subject {
        PositionSubject::Obligation(locator) => Some(locator.obligation.as_str()),
        _ => None,
    }
}

#[test]
fn exact_decimal_vectors_preserve_decimals_identity_and_exact_strings() {
    let world = build_vector_world(false);
    let temp = TempDir::new("vectors");
    let (outcome, output) = query_with(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        world.klend.clone(),
        OutputMode::Json,
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Complete);
    assert_eq!(report.positions.len(), 7);

    // Vector 1 share conversion with fees.
    let obligation = &world.obligations["vector_share"];
    let observation = quantity_observation(
        &report,
        obligation,
        Direction::Deposit,
        &address_from_seed(0x11),
        &address_from_seed(0x12),
    );
    assert_eq!(observation.value_text(), world.expected["vector_share"]);
    assert_eq!(observation.value_text(), "1");
    assert_eq!(observation.unit, Unit::TokenAmount(6));

    // Borrow accrual vectors: unchanged factor and 1 -> 1.125.
    let obligation = &world.obligations["vector_borrow_2"];
    let observation = quantity_observation(
        &report,
        obligation,
        Direction::Borrow,
        &address_from_seed(0x21),
        &address_from_seed(0x22),
    );
    assert_eq!(observation.value_text(), "2");
    assert_eq!(observation.unit, Unit::TokenAmount(6));

    let obligation = &world.obligations["vector_borrow_2.25"];
    let observation = quantity_observation(
        &report,
        obligation,
        Direction::Borrow,
        &address_from_seed(0x31),
        &address_from_seed(0x32),
    );
    assert_eq!(
        observation.value_text(),
        world.expected["vector_borrow_2.25"]
    );
    assert_eq!(observation.value_text(), "2.25");
    assert_eq!(observation.unit, Unit::TokenAmount(6));

    // Tiny non-zero amounts at different decimals never become zero.
    let observation = quantity_observation(
        &report,
        &world.obligations["tiny_9"],
        Direction::Deposit,
        &address_from_seed(0x51),
        &address_from_seed(0x52),
    );
    assert_eq!(observation.value_text(), "0.000000001");
    assert_eq!(observation.unit, Unit::TokenAmount(9));
    let observation = quantity_observation(
        &report,
        &world.obligations["tiny_18"],
        Direction::Deposit,
        &address_from_seed(0x71),
        &address_from_seed(0x72),
    );
    assert_eq!(observation.value_text(), "0.000000000000000001");
    assert_eq!(observation.unit, Unit::TokenAmount(18));

    // Same-name different-mint positions remain separate with distinct lines.
    let a = &world.obligations["same_symbol_a"];
    let b = &world.obligations["same_symbol_b"];
    assert_ne!(a, b);
    let observation_a = quantity_observation(
        &report,
        a,
        Direction::Deposit,
        &address_from_seed(0x91),
        &address_from_seed(0x93),
    );
    let observation_b = quantity_observation(
        &report,
        b,
        Direction::Deposit,
        &address_from_seed(0x92),
        &address_from_seed(0x94),
    );
    assert_eq!(observation_a.value_text(), "5");
    assert_eq!(observation_b.value_text(), "5");
    assert_ne!(observation_a.line, observation_b.line);
    assert!(position_map(&report).contains_key(a));
    assert!(position_map(&report).contains_key(b));

    // JSON keeps exact decimal strings, not rounded numbers or zeros.
    assert!(output.contains("\"text\":\"0.000000001\""));
    assert!(output.contains("\"text\":\"0.000000000000000001\""));
    assert!(output.contains("\"text\":\"2.25\""));
    assert!(output.contains("\"decimals\":9"));
    assert!(output.contains("\"decimals\":18"));
}

fn has_issue(report: &Report, code: IssueCode) -> bool {
    report.issues.iter().any(|issue| issue.code == code)
}

fn decode_failure_world() -> ScriptedKlend {
    let market = MARKET_1;
    let mint = MINT_SOL;
    let reserve = address_from_seed(0xE2);
    let reserve = reserve.as_str();
    let mut accounts = Vec::new();
    for (seed, certs) in [(0xA1u8, 1_000_000_000u64), (0xA2u8, 2_000_000_000u64)] {
        let obligation = address_from_seed(seed);
        accounts.push(
            ObligationSpec {
                address: obligation,
                market: market.to_string(),
                owner: WALLET_A.to_string(),
                deposits: vec![DepositSpec {
                    reserve: reserve.to_string(),
                    certificate_atoms: certs,
                }],
                borrows: Vec::new(),
                slot: 1000,
                timestamp: 1_700_000_000,
            }
            .raw(),
        );
    }
    accounts.push(ChainAccount {
        address: AccountId::new(address_from_seed(0xA3)),
        owner: AccountId::new(KLEND_PROGRAM_ID),
        data: vec![0u8; LOCAL_OBL_LEN],
        slot: Some(Slot(1000)),
    });
    ScriptedKlend::from_pages(
        vec![accounts],
        vec![ReserveSpec::simple(reserve, market, mint, 9, 1000).raw()],
    )
}

#[test]
fn coverage_distinguishes_complete_empty_partial_error_and_unprovable_scope() {
    // Proven complete empty scope is the only case allowed to say no positions.
    let temp = TempDir::new("empty");
    let (outcome, output) = query_with(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::empty_complete(),
        OutputMode::Text,
    );
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Complete);
    assert!(report.positions.is_empty());
    assert!(report.proven_empty_scope);
    assert!(!report.requires_retry);
    assert!(output.contains("no positions found in the verified scope"));
    assert!(!output.contains("partial"));
    assert!(!output.contains("error"));

    // A complete scan without a context slot is a gap, never proven empty.
    let temp = TempDir::new("missing-slot");
    let klend = ScriptedKlend::from_handler(
        |_| ScanPage::Page {
            accounts: Vec::new(),
            next_cursor: None,
            context_slot: None,
        },
        Vec::new(),
    );
    let (outcome, output) = query_with(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        klend,
        OutputMode::Text,
    );
    let report = outcome.report.unwrap();
    assert_ne!(report.status, Completeness::Complete);
    assert!(!report.proven_empty_scope);
    assert!(has_issue(&report, IssueCode::SourceFailed));
    assert!(report.requires_retry);
    assert!(!output.contains("no positions found"));

    // Complete non-empty scope lists positions and never claims empty.
    let temp = TempDir::new("nonempty");
    let (outcome, output) = query_with(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        one_obligation_world(
            OBLIGATION_A1,
            MARKET_1,
            &address_from_seed(0xE1),
            MINT_SOL,
            9,
            10 * 1_000_000_000,
            1000,
        ),
        OutputMode::Text,
    );
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Complete);
    assert_eq!(report.positions.len(), 1);
    assert!(!report.proven_empty_scope);
    assert!(output.contains(OBLIGATION_A1));
    assert!(output.contains("10"));

    // Partial account decode failure keeps known A1/A2 and names the gap.
    let temp = TempDir::new("decode");
    let (outcome, output) = query_with(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        decode_failure_world(),
        OutputMode::Text,
    );
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Partial);
    assert_eq!(report.positions.len(), 2, "known positions preserved");
    assert!(has_issue(&report, IssueCode::DecodeFailure));
    assert!(report.requires_retry);
    assert!(!report.proven_empty_scope);
    assert!(output.contains("partial"));
    assert!(output.contains("retry"));
    assert!(output.contains("decode_failure"));
    assert!(!output.contains("no positions found"));

    // A missing portfolio section keeps known facts and marks retry required.
    let temp = TempDir::new("missing-section");
    let lending_array = format!(
        r#"[{{"obligation":"{OBLIGATION_A1}","market":"{MARKET_1}","netValue":"50","ltv":"0.5","netApy":"0.05","deposits":[{{"mint":"{MINT_SOL}","symbol":"SOL","amount":"10","value":"50","reserve":"reserve-page1"}}],"borrows":[]}}]"#
    );
    let body = portfolio_response(
        &[("lending", portfolio_section_status(true, 1000, ""))],
        &[("lending", lending_array.as_str())],
    );
    let transport = ScriptedTransport::new(move |_| Ok(HttpResponse::ok(body.clone())));
    let (outcome, output) = query_with(
        &temp.path,
        transport,
        ScriptedKlend::empty_complete(),
        OutputMode::Text,
    );
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Partial);
    assert_eq!(report.positions.len(), 1);
    assert_eq!(record_obligation(&report.positions[0]), Some(OBLIGATION_A1));
    assert!(has_issue(&report, IssueCode::MissingSection));
    assert!(report.requires_retry);
    assert!(!report.proven_empty_scope);
    assert!(output.contains("partial"));
    assert!(output.contains("retry"));
    assert!(output.contains("missing_section"));

    // Full timeout with no usable facts is an error, never no positions.
    let temp = TempDir::new("timeout");
    let transport = ScriptedTransport::new(|_| Err(TransportError::Timeout));
    let klend = ScriptedKlend::from_handler(
        |_| ScanPage::Failed {
            reason: StopReason::Timeout,
            context_slot: None,
        },
        Vec::new(),
    );
    let (outcome, output) = query_with(&temp.path, transport, klend, OutputMode::Text);
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Error);
    assert!(report.positions.is_empty());
    assert!(!report.proven_empty_scope);
    assert!(has_issue(&report, IssueCode::Timeout));
    assert!(report.requires_retry);
    assert!(output.contains("error"));
    assert!(output.contains("retry"));
    assert!(output.contains("could not be determined"));
    assert!(!output.contains("no positions found"));

    // Empty arrays with unproven index/scope coverage are not proven empty.
    let temp = TempDir::new("unproven");
    let sections: Vec<(&str, String)> = PortfolioSection::ALL
        .iter()
        .map(|section| {
            (
                section.as_str(),
                r#"{"indexed":false,"positionsRefreshedOn":null,"pricesRefreshedOn":null,"errors":[],"appliedSlot":null}"#.to_string(),
            )
        })
        .collect();
    let arrays: Vec<(&str, &str)> = PortfolioSection::ALL
        .iter()
        .map(|section| (section.as_str(), "[]"))
        .collect();
    let unproven_body = portfolio_response(&sections, &arrays);
    let transport = ScriptedTransport::new(move |_| Ok(HttpResponse::ok(unproven_body.clone())));
    let (outcome, output) = query_with(
        &temp.path,
        transport,
        ScriptedKlend::empty_complete(),
        OutputMode::Text,
    );
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Error);
    assert!(has_issue(&report, IssueCode::IndexedFalseUnproven));
    assert!(!report.proven_empty_scope);
    assert!(report.requires_retry);
    assert!(output.contains("indexed_false_unproven"));
    assert!(output.contains("retry"));

    // Stream-held withdraw tickets make coverage partial even when all other
    // sections succeed with empty lists.
    let temp = TempDir::new("stream");
    let sections: Vec<(&str, String)> = PortfolioSection::ALL
        .iter()
        .map(|section| {
            let status = if *section == PortfolioSection::WithdrawTickets {
                portfolio_section_status(
                    true,
                    1000,
                    r#"{"code":"klend-withdraw-ticket-stream-held"}"#,
                )
            } else {
                portfolio_section_status(true, 1000, "")
            };
            (section.as_str(), status)
        })
        .collect();
    let arrays: Vec<(&str, &str)> = PortfolioSection::ALL
        .iter()
        .map(|section| (section.as_str(), "[]"))
        .collect();
    let stream_body = portfolio_response(&sections, &arrays);
    let transport = ScriptedTransport::new(move |_| Ok(HttpResponse::ok(stream_body.clone())));
    let (outcome, output) = query_with(
        &temp.path,
        transport,
        ScriptedKlend::empty_complete(),
        OutputMode::Text,
    );
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Partial);
    assert!(has_issue(&report, IssueCode::StreamHeld));
    assert!(!report.proven_empty_scope);
    assert!(report.requires_retry);
    assert!(output.contains("stream_held"));
    assert!(output.contains("retry"));
}

struct SwitchingTasks {
    inner: RealTaskRunner,
    store: LocalStore,
    switched: bool,
}

impl SwitchingTasks {
    fn switch_to_b(&mut self) {
        if self.switched {
            return;
        }
        self.switched = true;
        let result = StoreWriteTask::new(&self.store)
            .run(&ConditionalWriteProposal {
                scope: default_scope(),
                expected_revision: Revision(1),
                change: BindingChange::Set(wallet(WALLET_B)),
            })
            .result;
        assert!(
            matches!(result, StoreWriteResult::Applied(Revision(2))),
            "switch failed: {result:?}"
        );
    }
}

impl HostTasks for SwitchingTasks {
    fn binding_task(&mut self, input: BindingTaskInput) -> BindingTaskOutcome {
        self.inner.binding_task(input)
    }

    fn view_binding(&mut self, input: ViewBindingInput) -> ViewBindingOutcome {
        self.inner.view_binding(input)
    }

    fn unbind_binding(&mut self, input: UnbindBindingInput) -> UnbindBindingOutcome {
        self.inner.unbind_binding(input)
    }

    fn query_task(&mut self, task: TaskDescriptor, input: QueryTaskInput) -> QueryTaskOutcome {
        self.inner.query_task(task, input)
    }

    fn validate_address(&mut self, input: ValidateAddressInput) -> ValidateAddressOutcome {
        self.inner.validate_address(input)
    }

    fn read_binding(&mut self, input: Scope) -> uniclaviger_store::StoreReadOutcome {
        self.inner.read_binding(input)
    }

    fn confirm_rebind(&mut self, input: RebindConfirmation) -> ProcessResult<ConfirmationOutcome> {
        self.inner.confirm_rebind(input)
    }

    fn store_binding(&mut self, input: ConditionalWriteProposal) -> StoreTaskOutcome {
        self.inner.store_binding(input)
    }

    fn collect_portfolio(&mut self, input: PortfolioReadRequest) -> ExternalEvidence {
        let evidence = self.inner.collect_portfolio(input);
        self.switch_to_b();
        evidence
    }

    fn collect_klend(&mut self, task: TaskDescriptor, input: KlendReadRequest) -> ExternalEvidence {
        self.inner.collect_klend(task, input)
    }

    fn collect_metrics(&mut self, input: MetricsReadRequest) -> ExternalEvidence {
        self.inner.collect_metrics(input)
    }

    fn project_output(
        &mut self,
        task: TaskDescriptor,
        input: OutputRequest,
    ) -> ProcessResult<RenderedOutput> {
        self.inner.project_output(task, input)
    }
}

fn field_observation<'a>(report: &'a Report, field: &str) -> &'a Observation {
    let matches: Vec<&Observation> = report
        .positions
        .iter()
        .flat_map(|record| record.observations.iter())
        .filter(|observation| observation.field.as_str() == field)
        .collect();
    assert_eq!(matches.len(), 1, "expected one observation for {field}");
    matches[0]
}

#[test]
fn wallet_switch_after_freeze_missing_conversion_stale_and_different_slots() {
    // Wallet switch while a query is in flight does not re-attribute A's
    // result to B, and the frozen target remains A at revision 1.
    let temp = TempDir::new("switch");
    let mut app = OfflineApp::new(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        one_obligation_world(
            OBLIGATION_A1,
            MARKET_1,
            &address_from_seed(0xD1),
            MINT_SOL,
            9,
            10 * 1_000_000_000,
            1000,
        ),
    );
    app.bind_bound(WALLET_A);
    let terminal = SharedTerminal::new();
    let inner = RealTaskRunner::new(
        app.store.clone(),
        Box::new(app.transport.clone()),
        PortfolioConfig::new("https://offline.test"),
        Box::new(app.klend.clone()),
        Box::new(app.metrics.clone()),
        Box::new(terminal),
    );
    let mut tasks = SwitchingTasks {
        inner,
        store: app.store.clone(),
        switched: false,
    };
    let mut io = TestIo::new();
    let clock = FixedClock::new(Timestamp::from_millis(NOW));
    let outcome = {
        let mut host = Host::new(&mut tasks, &clock, &mut io, HostConfig::standard());
        host.run(HostRequest {
            request_id: RequestId("req-switch".to_string()),
            scope: default_scope(),
            command: HostCommand::Query,
            mode: OutputMode::Json,
        })
    };
    assert!(tasks.switched);
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Complete);
    assert_eq!(report.target.as_ref().unwrap().wallet, wallet(WALLET_A));
    assert_eq!(
        report.binding,
        Binding::bound(Revision(1), wallet(WALLET_A))
    );
    assert_eq!(report.positions.len(), 1);
    assert_eq!(report.positions[0].key.wallet, wallet(WALLET_A));
    assert_eq!(
        read_binding(&app.store, &default_scope()).unwrap(),
        Binding::bound(Revision(2), wallet(WALLET_B))
    );
    let json = parse_output_json(&io.outputs[0].content);
    assert_eq!(
        json.get("target").get("wallet").as_str(),
        WALLET_A,
        "A's result is never attributed to B"
    );

    // Missing reserve conversion marks the quantity unavailable and does not
    // zero it; other known identity facts remain.
    let temp = TempDir::new("missing-conversion");
    let missing_reserve = address_from_seed(0xD2);
    let obligation = ObligationSpec {
        address: OBLIGATION_A1.to_string(),
        market: MARKET_1.to_string(),
        owner: WALLET_A.to_string(),
        deposits: vec![DepositSpec {
            reserve: missing_reserve.clone(),
            certificate_atoms: 5 * 1_000_000_000,
        }],
        borrows: Vec::new(),
        slot: 1000,
        timestamp: 1_700_000_000,
    };
    let klend = ScriptedKlend::from_pages(vec![vec![obligation.raw()]], Vec::new());
    let (outcome, output) = query_with(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        klend,
        OutputMode::Text,
    );
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Partial);
    assert!(has_issue(&report, IssueCode::MissingConverter));
    assert!(report.requires_retry);
    let quantity = field_observation(&report, "borrowing.deposit_quantity");
    assert_eq!(
        quantity.value,
        ObservationValue::Missing(MissingReason::RateUnavailable)
    );
    assert_ne!(
        quantity.value,
        ObservationValue::Decimal(ExactDecimal::parse("0").unwrap())
    );
    assert_eq!(quantity.source.origin, SourceOrigin::KlendProgram);
    assert!(quantity.source.locator.contains(KLEND_PROGRAM_ID));
    assert!(output.contains("missing_converter"));
    assert!(output.contains("retry"));
    assert!(!output.contains("no positions found"));

    // Stale conversion time is marked stale and not zero.
    let temp = TempDir::new("stale");
    let reserve = address_from_seed(0xD3);
    let obligation = ObligationSpec {
        address: OBLIGATION_A1.to_string(),
        market: MARKET_1.to_string(),
        owner: WALLET_A.to_string(),
        deposits: vec![DepositSpec {
            reserve: reserve.clone(),
            certificate_atoms: 5 * 1_000_000_000,
        }],
        borrows: Vec::new(),
        slot: 1000,
        timestamp: 1_700_000_000,
    };
    let reserve_spec = ReserveSpec::simple(&reserve, MARKET_1, MINT_SOL, 9, 900);
    let klend = ScriptedKlend::from_pages(vec![vec![obligation.raw()]], vec![reserve_spec.raw()]);
    let (outcome, output) = query_with(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        klend,
        OutputMode::Json,
    );
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Partial);
    assert!(has_issue(&report, IssueCode::StaleData));
    let quantity = field_observation(&report, "borrowing.deposit_quantity");
    assert_eq!(
        quantity.value,
        ObservationValue::Missing(MissingReason::Stale)
    );
    let json = parse_output_json(&output);
    assert_eq!(json.get("status").as_str(), "partial");
    assert!(
        json.get("issues")
            .as_arr()
            .iter()
            .any(|issue| issue.get("code").as_str() == "stale_data")
    );
    // Provenance fields are present on the observation.
    let observation_json = find_json_observation(&json, "borrowing.deposit_quantity")
        .expect("observation JSON present");
    assert!(observation_json.has_key("source"));
    assert!(observation_json.has_key("observedAt"));
    assert!(observation_json.has_key("slot"));

    // Sections read at differing slots are reported with each time and range
    // without claiming one snapshot; coverage stays complete when each item is
    // independently decidable.
    let temp = TempDir::new("slots");
    let sections: Vec<(&str, String)> = PortfolioSection::ALL
        .iter()
        .map(|section| {
            let slot = match section {
                PortfolioSection::Lending => 1000,
                PortfolioSection::Multiply => 1001,
                PortfolioSection::Leverage => 1002,
                PortfolioSection::Earn => 1003,
                PortfolioSection::PrivateCredit => 1004,
                PortfolioSection::Liquidity => 1005,
                PortfolioSection::Staking => 1006,
                PortfolioSection::WithdrawTickets => 1007,
            };
            (section.as_str(), portfolio_section_status(true, slot, ""))
        })
        .collect();
    let arrays: Vec<(&str, &str)> = PortfolioSection::ALL
        .iter()
        .map(|section| (section.as_str(), "[]"))
        .collect();
    let slots_body = portfolio_response(&sections, &arrays);
    let transport = ScriptedTransport::new(move |_| Ok(HttpResponse::ok(slots_body.clone())));
    let (outcome, output) = query_with(
        &temp.path,
        transport,
        ScriptedKlend::empty_complete(),
        OutputMode::Json,
    );
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Complete);
    assert_eq!(
        report.slot_range,
        Some(SlotRange::new(Some(Slot(1000)), Some(Slot(1007))))
    );
    assert!(
        report
            .coverage
            .sections
            .iter()
            .map(|section| section.applied_slot)
            .collect::<BTreeSet<_>>()
            .len()
            == 8
    );
    assert!(
        report
            .coverage
            .sections
            .iter()
            .all(|section| section.min_slot.is_none())
    );
    let json = parse_output_json(&output);
    assert_eq!(json.get("status").as_str(), "complete");
    assert_eq!(json.get("slotRange").get("min").as_u64(), 1000);
    assert_eq!(json.get("slotRange").get("max").as_u64(), 1007);
}

fn find_json_observation<'a>(json: &'a Json, field: &str) -> Option<&'a Json> {
    for record in json.get("positions").as_arr() {
        for observation in record.get("observations").as_arr() {
            if observation.get("field").as_str() == field {
                return Some(observation);
            }
        }
    }
    None
}

fn run_output_script(root: &Path, mode: OutputMode) -> Vec<String> {
    let mut app = OfflineApp::new(
        root,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::empty_complete(),
    );
    let mut outputs = Vec::new();

    app.bind(WALLET_A, mode);
    outputs.push(app.last_output().to_string());

    app.set_transport(ScriptedTransport::empty_all(1000));
    app.set_klend(complete_world());
    app.run(HostCommand::Query, mode);
    outputs.push(app.last_output().to_string());

    app.set_transport(ScriptedTransport::empty_all(1000));
    app.set_klend(decode_failure_world());
    app.run(HostCommand::Query, mode);
    outputs.push(app.last_output().to_string());

    app.set_transport(ScriptedTransport::new(|_| Err(TransportError::Timeout)));
    app.set_klend(ScriptedKlend::from_handler(
        |_| ScanPage::Failed {
            reason: StopReason::Timeout,
            context_slot: None,
        },
        Vec::new(),
    ));
    app.run(HostCommand::Query, mode);
    outputs.push(app.last_output().to_string());

    app.run(HostCommand::Unbind, mode);
    outputs.push(app.last_output().to_string());
    outputs
}

#[test]
fn text_and_json_outputs_share_semantics_schema_version_and_no_signing() {
    let temp_text = TempDir::new("parity-text");
    let temp_json = TempDir::new("parity-json");
    let text_outputs = run_output_script(&temp_text.path, OutputMode::Text);
    let json_outputs = run_output_script(&temp_json.path, OutputMode::Json);
    assert_eq!(text_outputs.len(), 5);
    assert_eq!(json_outputs.len(), 5);

    let documents: Vec<Json> = json_outputs
        .iter()
        .map(|output| parse_output_json(output))
        .collect();
    for document in &documents {
        assert_eq!(document.get("schemaVersion").as_str(), JSON_SCHEMA_VERSION);
        assert!(!document.has_key("signature"));
        assert!(!document.has_key("transaction"));
        assert!(!document.has_key("secretKey"));
        assert!(!document.has_key("privateKey"));
    }
    assert_eq!(
        documents
            .iter()
            .map(|document| document.get("command").as_str())
            .collect::<Vec<_>>(),
        vec!["bind", "query", "query", "query", "unbind"]
    );

    // Binding output parity.
    assert_eq!(
        binding_json_state(&documents[0]),
        ("bound".to_string(), Some(WALLET_A.to_string()), 1)
    );
    assert_eq!(documents[0].get("status").as_str(), "complete");
    assert_eq!(
        documents[0].get("scope").get("network").as_str(),
        "mainnet-beta"
    );
    assert!(documents[0].get("target") == &Json::Null);
    assert!(text_outputs[0].contains(WALLET_A));
    assert!(text_outputs[0].contains("mainnet-beta"));
    assert!(text_outputs[0].contains("Binding: bound"));
    assert!(text_outputs[0].contains("read-only"));
    assert!(text_outputs[0].contains("does not prove ownership or grant signing authority"));

    // Complete query parity: address, status, account set and quantity.
    assert_eq!(documents[1].get("status").as_str(), "complete");
    assert_eq!(
        binding_json_state(&documents[1]).1.as_deref(),
        Some(WALLET_A)
    );
    assert_eq!(documents[1].get("target").get("wallet").as_str(), WALLET_A);
    assert_eq!(documents[1].get("positions").as_arr().len(), 1);
    let quantity = find_json_observation(&documents[1], "borrowing.deposit_quantity").unwrap();
    assert_eq!(quantity.get("value").get("text").as_str(), "10");
    assert_eq!(documents[1].get("issues").as_arr().len(), 0);
    assert!(text_outputs[1].contains("Status: complete"));
    assert!(text_outputs[1].contains(WALLET_A));
    assert!(text_outputs[1].contains(OBLIGATION_A1));
    assert!(text_outputs[1].contains("borrowing.deposit_quantity"));
    assert!(text_outputs[1].contains("value=10"));
    assert!(text_outputs[1].contains("network=mainnet-beta"));

    // Partial query parity: same known accounts and failure reason in both.
    assert_eq!(documents[2].get("status").as_str(), "partial");
    assert_eq!(documents[2].get("positions").as_arr().len(), 2);
    let partial_issue = documents[2]
        .get("issues")
        .as_arr()
        .iter()
        .find(|issue| issue.get("code").as_str() == "decode_failure")
        .expect("partial issue");
    assert!(partial_issue.get("retryable").as_bool());
    assert!(!partial_issue.get("reason").as_str().is_empty());
    assert!(!partial_issue.get("nextStep").as_str().is_empty());
    assert!(text_outputs[2].contains("Status: partial"));
    assert!(text_outputs[2].contains("decode_failure"));
    assert!(text_outputs[2].contains("retry"));
    for position in documents[2].get("positions").as_arr() {
        let obligation = position
            .get("key")
            .get("subject")
            .get("obligation")
            .as_str();
        assert!(text_outputs[2].contains(obligation));
    }
    assert!(!text_outputs[2].contains("no positions found"));

    // Error query parity: cannot determine plus retry hint, no zero claim.
    assert_eq!(documents[3].get("status").as_str(), "error");
    assert_eq!(documents[3].get("positions").as_arr().len(), 0);
    assert!(
        documents[3]
            .get("issues")
            .as_arr()
            .iter()
            .any(|issue| issue.get("code").as_str() == "timeout")
    );
    assert_eq!(documents[3].get("target").get("wallet").as_str(), WALLET_A);
    assert!(text_outputs[3].contains("Status: error"));
    assert!(text_outputs[3].contains("could not be determined"));
    assert!(text_outputs[3].contains("timeout"));
    assert!(text_outputs[3].contains("retry"));
    assert!(!text_outputs[3].contains("no positions found"));

    // Unbind parity.
    assert_eq!(
        binding_json_state(&documents[4]),
        ("cleared".to_string(), None, 2)
    );
    assert_eq!(documents[4].get("command").as_str(), "unbind");
    assert!(text_outputs[4].contains("Command: unbind"));
    assert!(text_outputs[4].contains("Binding: cleared"));
    assert!(text_outputs[4].contains("Wallet: none"));
    assert!(!text_outputs[4].contains(WALLET_A));
    assert!(!json_outputs[4].contains(WALLET_A));
}

fn public_sample_evidence(target: &QueryTarget) -> ExternalEvidence {
    let body = fixture_text("public-deidentified-sample.json");
    let transport = ScriptedTransport::new(move |_| Ok(HttpResponse::ok(body.clone())));
    uniclaviger_portfolio::PortfolioTask::new(
        &transport,
        PortfolioConfig::new("https://offline.test"),
        mint_decimals(),
    )
    .run(
        &PortfolioReadRequest {
            target: target.clone(),
            sections: PortfolioSection::ALL.to_vec(),
        },
        target.read_started_at,
    )
    .evidence
}

#[test]
fn frontend_field_catalog_and_source_map_cover_page_groups_and_pending_gaps() {
    let versions = versions();
    assert_eq!(versions.contract_version, CONTRACT_VERSION);
    assert_eq!(versions.page_version, PAGE_VERSION);
    assert_eq!(versions.json_schema_version, JSON_SCHEMA_VERSION);
    assert_eq!(versions.reference_date, REFERENCE_DATE);
    assert_eq!(versions.config_version, CONFIG_VERSION);

    let catalog = field_catalog();
    let source_map = source_map();
    let semantics = value_semantics();
    assert_eq!(catalog.page_version, PAGE_VERSION);
    assert_eq!(source_map.page_version, PAGE_VERSION);
    assert_eq!(semantics.page_version, PAGE_VERSION);
    assert!(catalog.fields.len() >= 60);
    assert!(!semantics.precision_rules.is_empty());
    assert_eq!(semantics.rate_display.example_input, "-0.0446");
    assert_eq!(semantics.rate_display.example_output, "-4.46%");
    assert!(semantics.rate_display.never_derive_earned_amount_from_apy);

    // Every catalog field has a mapping basis: applicability, unit, source,
    // source time, precision, missing semantics and a fixed sample.
    for field in &catalog.fields {
        assert!(
            !field.group.trim().is_empty(),
            "missing group for {}",
            field.id
        );
        assert!(
            !field.display_name.trim().is_empty(),
            "missing display name for {}",
            field.id
        );
        assert!(
            !field.applies_when.trim().is_empty(),
            "missing applicability for {}",
            field.id
        );
        assert!(
            !field.definition.trim().is_empty(),
            "missing definition for {}",
            field.id
        );
        assert!(
            !field.unit.trim().is_empty(),
            "missing unit for {}",
            field.id
        );
        assert!(
            !field.source.kind.trim().is_empty(),
            "missing source kind for {}",
            field.id
        );
        assert!(
            !field.source.endpoint.trim().is_empty(),
            "missing source endpoint for {}",
            field.id
        );
        assert!(
            !field.source.locator.trim().is_empty(),
            "missing source locator for {}",
            field.id
        );
        assert!(
            !field.source_time.trim().is_empty(),
            "missing source time for {}",
            field.id
        );
        assert!(
            !field.display_precision.trim().is_empty(),
            "missing precision for {}",
            field.id
        );
        assert!(
            !field.missing_semantics.trim().is_empty(),
            "missing semantics for {}",
            field.id
        );
        assert!(
            !field.fixed_samples.is_empty(),
            "missing fixed sample for {}",
            field.id
        );
        let id = FieldId::new(field.id.clone());
        assert!(map_field(&id).is_some(), "field {} not mapped", field.id);
        if field.verification.status == "pending" {
            let pending = catalog_pending(catalog, &field.id)
                .unwrap_or_else(|| panic!("pending field {} has no explanation", field.id));
            assert!(!pending.reason.trim().is_empty());
            assert!(!pending.impact.trim().is_empty());
            assert!(!pending.affected_fields.is_empty());
        }
    }

    // All eight portfolio sections map to declared page groups and every
    // supplemental endpoint and pending source is explicit.
    for section in PortfolioSection::ALL {
        let entry = source_map
            .sections
            .iter()
            .find(|entry| entry.portfolio_section == section.as_str())
            .unwrap_or_else(|| panic!("source map missing {}", section.as_str()));
        assert!(!entry.page_group.trim().is_empty());
        assert!(!entry.primary_source.trim().is_empty());
        assert!(!entry.display_rule.trim().is_empty());
        assert!(!entry.dedup_rule.trim().is_empty());
        assert!(!entry.verification_status.trim().is_empty());
    }
    assert_eq!(source_map.supplemental.len(), 5);
    for supplemental in &source_map.supplemental {
        assert!(!supplemental.endpoint.trim().is_empty());
        assert!(!supplemental.granularity.trim().is_empty());
        assert!(!supplemental.returns.is_empty());
        assert!(!supplemental.quality_rules.is_empty());
        assert!(!supplemental.verification_status.trim().is_empty());
    }
    for area in ["omni", "unrecognized_products", "network_mapping"] {
        assert!(
            source_map
                .pending_sources
                .iter()
                .any(|entry| entry.area == area),
            "missing pending source area {area}"
        );
    }
    assert!(source_map.read_budget.formula.contains("1 + O + 2V + 2L"));

    // Public sample query: known verified fields are populated, pending gaps
    // stay explicit and nothing unmapped is silently dropped or zeroed.
    let temp = TempDir::new("public-sample");
    let transport = ScriptedTransport::new(|_| {
        Ok(HttpResponse::ok(fixture_text(
            "public-deidentified-sample.json",
        )))
    });
    let (outcome, output) = query_with(
        &temp.path,
        transport.clone(),
        ScriptedKlend::empty_complete(),
        OutputMode::Json,
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Partial);
    assert!(!report.proven_empty_scope);
    let groups: BTreeSet<PageGroup> = report.groups.iter().map(|group| group.group).collect();
    assert_eq!(
        groups,
        BTreeSet::from([
            PageGroup::Borrowing,
            PageGroup::Multiply,
            PageGroup::Leverage,
            PageGroup::Earn,
            PageGroup::PrivateCredit,
            PageGroup::Liquidity,
            PageGroup::Staking,
            PageGroup::WithdrawTickets,
            PageGroup::Supplemental,
        ])
    );
    // Every real-wire sample field is mapped in the page field catalog and
    // pending fields stay explicit rather than silently dropped or zeroed.
    let catalog_unmapped: Vec<&Issue> = report
        .issues
        .iter()
        .filter(|issue| {
            issue.code == IssueCode::UnmappedField
                && issue
                    .reason
                    .contains("not mapped in the page field catalog")
        })
        .collect();
    assert!(catalog_unmapped.is_empty());
    let mut saw_pending = false;
    for record in &report.positions {
        for observation in &record.observations {
            let field = &observation.field;
            assert!(
                map_field(field).is_some(),
                "unmapped field {}",
                field.as_str()
            );
            if observation.value == ObservationValue::Missing(MissingReason::PendingVerification) {
                saw_pending = true;
            }
        }
    }
    assert!(
        saw_pending,
        "pending verification must remain visible, not silently dropped"
    );
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::PendingVerification)
    );

    // Verified values from the fixed sample are real values, not fixed
    // unknown or zero placeholders.
    let all_values: BTreeMap<String, Vec<ObservationValue>> = {
        let mut map: BTreeMap<String, Vec<ObservationValue>> = BTreeMap::new();
        for record in &report.positions {
            for observation in &record.observations {
                map.entry(observation.field.as_str().to_string())
                    .or_default()
                    .push(observation.value.clone());
            }
        }
        map
    };
    let expect_decimal = |field: &str, value: &str| {
        assert!(
            all_values
                .get(field)
                .is_some_and(|values| values.iter().any(|candidate| {
                    *candidate == ObservationValue::Decimal(ExactDecimal::parse(value).unwrap())
                })),
            "field {field} missing expected known value {value}: {:?}",
            all_values.get(field)
        );
    };
    expect_decimal("borrowing.deposit_quantity", "10");
    expect_decimal("multiply.net_value", "500");
    expect_decimal("earn.balance_token", "100");
    expect_decimal("private_credit.share_quantity", "5");
    assert!(
        all_values
            .get("leverage.classification")
            .is_some_and(|values| values
                .iter()
                .any(|value| *value == ObservationValue::Text("leverage".to_string())))
    );
    assert!(all_values.get("multiply.pnl").is_some_and(|values| {
        values.contains(&ObservationValue::Missing(MissingReason::TruncatedHistory))
    }));
    assert!(all_values.get("earn.apy").is_some_and(|values| {
        values.contains(&ObservationValue::Missing(MissingReason::UnknownPeriod))
    }));

    // Reconcile the same evidence directly: attribution/dedup/field mapping
    // produces pending issues and no unmapped field or silent zero.
    let target = report.target.clone().unwrap();
    let evidence = public_sample_evidence(&target);
    let dataset = Dataset {
        target: target.clone(),
        observations: evidence.observations.clone(),
        conflicts: Vec::new(),
        sections: evidence.sections.clone(),
        accounts: evidence.accounts.clone(),
        issues: evidence.issues.clone(),
        slot_range: evidence.slot_range,
        observed_at: evidence.observed_at,
    };
    assert!(unmapped_fields(&dataset).is_empty());
    let reconciled = reconcile(&dataset);
    assert!(
        reconciled
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::PendingVerification)
    );
    for observation in &dataset.observations {
        let Some(contract) = map_field(&observation.field) else {
            panic!("unmapped field {}", observation.field.as_str());
        };
        if contract.verification.status == "pending" {
            assert!(
                reconciled.issues.iter().any(|issue| {
                    issue.code == IssueCode::PendingVerification
                        && issue
                            .affected
                            .contains(&AffectedItem::Field(observation.field.clone()))
                }),
                "pending field {} lacks explicit gap",
                observation.field.as_str()
            );
        }
    }
    assert!(output.contains("\"status\":\"partial\""));
    assert!(output.contains("pending_verification"));
    assert!(output.contains("stream_held"));
}

fn metric_table_for_lending_key() -> MetricTable {
    let key = PositionKey::obligation(
        Network::MainnetBeta,
        wallet(WALLET_A),
        EquityKind::Lending,
        MARKET_1,
        OBLIGATION_A1,
    );
    let mut table = MetricTable::new();
    let source = SourceRef {
        origin: SourceOrigin::MetricsApi,
        locator: "metrics-fixture".to_string(),
    };
    table.insert(MetricFact {
        observation: Observation {
            key: key.clone(),
            line: None,
            field: FieldId::new("borrowing.deposit_usd"),
            value: ObservationValue::Decimal(ExactDecimal::parse("100.25").unwrap()),
            unit: Unit::Usd,
            source: source.clone(),
            observed_at: Timestamp::from_millis(NOW),
            data_time: None,
            slot: Some(Slot(1000)),
            corroborating_sources: Vec::new(),
        },
        basis: PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::AllTime,
        },
        quality: MetricQuality::Complete,
    });
    table.insert(MetricFact {
        observation: Observation {
            key: key.clone(),
            line: None,
            field: FieldId::new("borrowing.applicable_yield"),
            value: ObservationValue::Decimal(ExactDecimal::parse("-0.0446").unwrap()),
            unit: Unit::Ratio,
            source: source.clone(),
            observed_at: Timestamp::from_millis(NOW),
            data_time: None,
            slot: Some(Slot(1000)),
            corroborating_sources: Vec::new(),
        },
        basis: PricingBasis {
            currency: Currency::Usd,
            period: ObservationPeriod::AllTime,
        },
        quality: MetricQuality::Complete,
    });
    table.mark_not_provided(
        key,
        FieldId::new("borrowing.apr_apy_rewards"),
        "frontend rate column mapping pending",
    );
    table
}

fn metrics_world() -> ScriptedKlend {
    one_obligation_world(
        OBLIGATION_A1,
        MARKET_1,
        &address_from_seed(0xF1),
        MINT_SOL,
        9,
        10 * 1_000_000_000,
        1000,
    )
}

#[test]
fn metrics_supplement_preserves_negative_ratio_pending_and_unknown_period() {
    let metric_table = metric_table_for_lending_key();

    // Explicit period: known USD value, negative ratio kept exact and displayed
    // once as -4.46%, pending/unavailable fields stay explicit.
    let temp = TempDir::new("metrics-period");
    let mut app = OfflineApp::new(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        metrics_world(),
    );
    app.metrics = metric_table.clone();
    let mut plan = QueryPlan::all_sections(AccountId::new(KLEND_PROGRAM_ID));
    plan.required_fields.insert(
        EquityKind::Lending,
        [
            "borrowing.deposit_usd",
            "borrowing.applicable_yield",
            "borrowing.apr_apy_rewards",
        ]
        .into_iter()
        .map(|field| RequiredField {
            field: FieldId::new(field),
            pricing: PricingBasis {
                currency: Currency::Usd,
                period: ObservationPeriod::AllTime,
            },
        })
        .collect(),
    );
    app.config = app.config.with_query_plan(plan.clone());
    app.bind_bound(WALLET_A);
    let outcome = app.run(HostCommand::Query, OutputMode::Json);
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Partial);
    let json_output = app.last_output().to_string();
    let json = parse_output_json(&json_output);
    assert!(json_output.contains("\"text\":\"100.25\""));
    assert!(json_output.contains("\"text\":\"-0.0446\""));
    assert!(
        json.get("issues")
            .as_arr()
            .iter()
            .all(|issue| issue.get("code").as_str() != "pending_verification")
    );
    assert!(
        json.get("issues")
            .as_arr()
            .iter()
            .any(|issue| issue.get("code").as_str() == "unmapped_field")
    );

    let temp_text = TempDir::new("metrics-period-text");
    let mut text_app = OfflineApp::new(
        &temp_text.path,
        ScriptedTransport::empty_all(1000),
        metrics_world(),
    );
    text_app.metrics = metric_table.clone();
    text_app.config = text_app.config.with_query_plan(plan.clone());
    text_app.bind_bound(WALLET_A);
    let text_outcome = text_app.run(HostCommand::Query, OutputMode::Text);
    assert_eq!(text_outcome.report.unwrap().status, Completeness::Partial);
    let text = text_app.last_output();
    assert!(text.contains("value=-4.46%"));
    assert!(text.contains("value=100.25 USD"));
    assert!(!text.contains("pending_verification"));
    assert!(text.contains("unmapped_field"));

    // Unknown period is never defaulted: the ratio value is withheld with an
    // explicit period-unknown gap instead of choosing 7d/30d/all-time.
    let temp_unknown = TempDir::new("metrics-unknown-period");
    let mut unknown = OfflineApp::new(
        &temp_unknown.path,
        ScriptedTransport::empty_all(1000),
        metrics_world(),
    );
    unknown.metrics = metric_table;
    let mut unknown_plan = plan;
    for requirements in unknown_plan.required_fields.values_mut() {
        for requirement in requirements {
            requirement.pricing.period = ObservationPeriod::Unknown;
        }
    }
    unknown.config = unknown.config.with_query_plan(unknown_plan);
    unknown.bind_bound(WALLET_A);
    let outcome = unknown.run(HostCommand::Query, OutputMode::Json);
    let report = outcome.report.unwrap();
    assert_eq!(report.status, Completeness::Partial);
    assert!(has_issue(&report, IssueCode::PeriodUnknown));
    let yield_observation = field_observation(&report, "borrowing.applicable_yield");
    assert_eq!(
        yield_observation.value,
        ObservationValue::Missing(MissingReason::UnknownPeriod)
    );
    let output = unknown.last_output();
    assert!(!output.contains("-0.0446"));
    assert!(output.contains("period_unknown"));
}

fn report_has_expected_three_accounts(report: &Report) -> bool {
    let fixture = fixture_json("synthetic-wallet-a.json");
    let expected: BTreeSet<String> = fixture
        .get("expected_unique_accounts")
        .as_arr()
        .iter()
        .map(|value| value.as_str().to_string())
        .collect();
    let positions = position_map(report);
    report.status == Completeness::Complete
        && positions.len() == 3
        && positions.keys().cloned().collect::<BTreeSet<_>>() == expected
}

fn report_borrow_matches(report: &Report, obligation: &str, expected: &str) -> bool {
    report.positions.iter().any(|record| {
        record_obligation(record) == Some(obligation)
            && record.observations.iter().any(|observation| {
                observation.field.as_str() == "borrowing.borrow_quantity"
                    && observation.value
                        == ObservationValue::Decimal(ExactDecimal::parse(expected).unwrap())
            })
    })
}

fn report_preserves_partial_gaps(report: &Report) -> bool {
    report.status == Completeness::Partial
        && !report.positions.is_empty()
        && !report.issues.is_empty()
        && report.issues.iter().any(|issue| issue.retryable)
}

fn report_all_observed_fields_mapped(report: &Report) -> bool {
    !report.positions.is_empty()
        && report.positions.iter().all(|record| {
            record
                .observations
                .iter()
                .all(|observation| map_field(&observation.field).is_some())
        })
}

#[test]
fn mutation_checks_detect_dropped_page_reversed_factor_cleared_gaps_and_missing_field() {
    let world = build_synthetic_world();

    // Dropping the last page must fail the expected three-account result.
    let temp = TempDir::new("mutation-page");
    let (outcome, _) = query_with(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::from_pages(world.raw_pages.clone(), world.reserves.clone()),
        OutputMode::Json,
    );
    let normal = outcome.report.unwrap();
    assert!(report_has_expected_three_accounts(&normal));

    let temp_dropped = TempDir::new("mutation-dropped");
    let dropped_pages = vec![world.raw_pages[0].clone()];
    let (outcome, _) = query_with(
        &temp_dropped.path,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::from_pages(dropped_pages, world.reserves.clone()),
        OutputMode::Json,
    );
    let dropped = outcome.report.unwrap();
    assert!(
        !report_has_expected_three_accounts(&dropped),
        "a dropped last page must fail the fixed account-set expectation"
    );
    assert!(!position_map(&dropped).contains_key(OBLIGATION_A3));

    // Reversing the borrow factor must fail the hand-calculated 2.25 vector
    // and surface an interest regression instead of a wrong amount.
    let normal_world = build_vector_world(false);
    let temp_vectors = TempDir::new("mutation-factor-ok");
    let (outcome, _) = query_with(
        &temp_vectors.path,
        ScriptedTransport::empty_all(1000),
        normal_world.klend,
        OutputMode::Json,
    );
    let normal_report = outcome.report.unwrap();
    assert!(report_borrow_matches(
        &normal_report,
        &normal_world.obligations["vector_borrow_2.25"],
        "2.25"
    ));

    let reversed_world = build_vector_world(true);
    let temp_reversed = TempDir::new("mutation-factor-bad");
    let (outcome, _) = query_with(
        &temp_reversed.path,
        ScriptedTransport::empty_all(1000),
        reversed_world.klend,
        OutputMode::Json,
    );
    let reversed = outcome.report.unwrap();
    assert!(
        !report_borrow_matches(
            &reversed,
            &reversed_world.obligations["vector_borrow_2.25"],
            "2.25"
        ),
        "reversed borrow factor must not satisfy the expected fixed vector"
    );
    assert!(has_issue(&reversed, IssueCode::InterestRegression));
    let reversed_observation = reversed
        .positions
        .iter()
        .find(|record| {
            record_obligation(record)
                == Some(reversed_world.obligations["vector_borrow_2.25"].as_str())
        })
        .unwrap()
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == "borrowing.borrow_quantity")
        .unwrap();
    assert_ne!(
        reversed_observation.value,
        ObservationValue::Decimal(ExactDecimal::parse("0").unwrap())
    );
    assert!(matches!(
        reversed_observation.value,
        ObservationValue::Missing(_)
    ));

    // Clearing gaps/retry state from a partial report must fail the partial
    // predicate that keeps partial coverage honest.
    let temp_partial = TempDir::new("mutation-gaps");
    let (outcome, _) = query_with(
        &temp_partial.path,
        ScriptedTransport::empty_all(1000),
        decode_failure_world(),
        OutputMode::Json,
    );
    let partial = outcome.report.unwrap();
    assert!(report_preserves_partial_gaps(&partial));
    let mut cleared = partial.clone();
    cleared.status = Completeness::Complete;
    cleared.issues.clear();
    for record in &mut cleared.positions {
        record.issues.clear();
    }
    for group in &mut cleared.groups {
        group.position_count = Some(group.records.len() as u64);
    }
    assert!(
        !report_preserves_partial_gaps(&cleared),
        "cleared gaps must fail the partial-with-retry expectation"
    );

    // Removing the page field mapping from an observation must fail the field
    // mapping expectation and be reported by reconciliation.
    let temp_fields = TempDir::new("mutation-fields");
    let (outcome, _) = query_with(
        &temp_fields.path,
        ScriptedTransport::empty_all(1000),
        one_obligation_world(
            OBLIGATION_A1,
            MARKET_1,
            &address_from_seed(0xF2),
            MINT_SOL,
            9,
            10 * 1_000_000_000,
            1000,
        ),
        OutputMode::Json,
    );
    let good_fields = outcome.report.unwrap();
    assert!(report_all_observed_fields_mapped(&good_fields));
    let mut missing_field = good_fields.clone();
    missing_field.positions[0].observations[0].field =
        FieldId::new("borrowing.unmapped_page_field");
    assert!(
        !report_all_observed_fields_mapped(&missing_field),
        "missing page field mapping must fail the field expectation"
    );
    let target = missing_field.target.clone().unwrap();
    let dataset = Dataset {
        target: target.clone(),
        observations: missing_field.positions[0].observations.clone(),
        conflicts: Vec::new(),
        sections: Vec::new(),
        accounts: Vec::new(),
        issues: Vec::new(),
        slot_range: None,
        observed_at: Timestamp::from_millis(NOW),
    };
    assert_eq!(
        unmapped_fields(&dataset),
        vec![FieldId::new("borrowing.unmapped_page_field")]
    );
    let reconciled = reconcile(&dataset);
    assert!(
        reconciled
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::UnmappedField)
    );
}

fn run_binary(
    config_home: &Path,
    args: &[&str],
    stdin_line: Option<&str>,
) -> (i32, String, String) {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let binary = env!("CARGO_BIN_EXE_uniclaviger");
    let mut command = Command::new(binary);
    command
        .args(args)
        .env("XDG_CONFIG_HOME", config_home)
        .env("UNICLAVIGER_RPC_URL", "http://[")
        .env("UNICLAVIGER_PORTFOLIO_URL", "http://[")
        .env_remove("UNICLAVIGER_METRICS_URL")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn CLI binary");
    if let Some(line) = stdin_line {
        let mut stdin = child.stdin.take().expect("stdin");
        stdin.write_all(line.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
    } else {
        drop(child.stdin.take());
    }
    let output = child.wait_with_output().expect("wait CLI binary");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

#[test]
fn binary_wires_real_host_and_offline_behavior_with_user_only_config() {
    let temp = TempDir::new("binary");
    let config_home = temp.path.join("xdg");
    fs::create_dir_all(&config_home).unwrap();

    let (code, stdout, stderr) = run_binary(&config_home, &["bind", "--json"], Some(WALLET_A));
    assert_eq!(code, 0, "stderr: {stderr}");
    let json = parse_output_json(&stdout);
    assert_eq!(json.get("command").as_str(), "bind");
    assert_eq!(json.get("status").as_str(), "complete");
    assert_eq!(
        binding_json_state(&json),
        ("bound".to_string(), Some(WALLET_A.to_string()), 1)
    );
    assert_eq!(json.get("scope").get("network").as_str(), "mainnet-beta");
    assert!(stderr.contains("Public Solana address"));
    assert!(!stderr.contains(WALLET_A));

    let store_root = config_home.join("uniclaviger");
    let setting_file = store_root.join("default").join("mainnet-beta.json");
    assert!(setting_file.exists());
    assert_eq!(
        fs::read_to_string(&setting_file)
            .unwrap()
            .matches(WALLET_A)
            .count(),
        1
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&setting_file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(setting_file.parent().unwrap())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }

    let (code, stdout, _) = run_binary(&config_home, &["view", "--json"], None);
    assert_eq!(code, 0);
    let json = parse_output_json(&stdout);
    assert_eq!(
        binding_json_state(&json),
        ("bound".to_string(), Some(WALLET_A.to_string()), 1)
    );

    // Bound query with the default offline sources returns an explicit error
    // report with a retry hint rather than an empty/complete claim.
    let (code, stdout, _) = run_binary(&config_home, &["query", "--json"], None);
    assert_eq!(code, 1);
    let json = parse_output_json(&stdout);
    assert_eq!(json.get("command").as_str(), "query");
    assert_eq!(json.get("status").as_str(), "error");
    assert_eq!(json.get("positions").as_arr().len(), 0);
    assert!(
        json.get("issues")
            .as_arr()
            .iter()
            .any(|issue| issue.get("code").as_str() == "source_failed"
                && issue.get("retryable").as_bool())
    );

    // Sensitive input is refused with a fixed reason and never echoed into
    // stdout, stderr or the setting files.
    let (code, stdout, stderr) = run_binary(&config_home, &["bind", "--json"], Some(SECRET_ARRAY));
    assert_eq!(code, 1);
    let json = parse_output_json(&stdout);
    assert_eq!(json.get("status").as_str(), "error");
    assert!(
        json.get("issues")
            .as_arr()
            .iter()
            .any(|issue| issue.get("code").as_str() == "invalid_input")
    );
    assert!(!stdout.contains(SECRET_ARRAY));
    assert!(!stderr.contains(SECRET_ARRAY));
    let mut files = Vec::new();
    collect_files(&store_root, &mut files);
    for path in &files {
        let bytes = fs::read(path).unwrap();
        assert!(
            !bytes
                .windows(SECRET_ARRAY.len())
                .any(|window| window == SECRET_ARRAY.as_bytes())
        );
    }
    let json = parse_output_json(&run_binary(&config_home, &["view", "--json"], None).1);
    assert_eq!(
        binding_json_state(&json),
        ("bound".to_string(), Some(WALLET_A.to_string()), 1)
    );

    let (code, stdout, _) = run_binary(&config_home, &["unbind", "--json"], None);
    assert_eq!(code, 0);
    let json = parse_output_json(&stdout);
    assert_eq!(binding_json_state(&json), ("cleared".to_string(), None, 2));
    let (code, stdout, _) = run_binary(&config_home, &["show", "--json"], None);
    assert_eq!(code, 0);
    let json = parse_output_json(&stdout);
    assert_eq!(binding_json_state(&json), ("cleared".to_string(), None, 2));
}

#[test]
fn expected_event_sequences_drive_public_declared_machines_and_host_routes() {
    let value = fixture_json("expected-event-sequences.json");

    fn state_by_name(name: &str) -> binding_flow::State {
        binding_flow::State::ALL
            .iter()
            .copied()
            .find(|state| state.name() == name)
            .unwrap_or_else(|| panic!("unknown binding state {name}"))
    }
    fn event_by_name(name: &str) -> binding_flow::Event {
        binding_flow::Event::ALL
            .iter()
            .copied()
            .find(|event| event.name() == name)
            .unwrap_or_else(|| panic!("unknown binding event {name}"))
    }

    let binding = value.get("binding_flow");
    assert_eq!(binding.get("initial").as_str(), binding_flow::SPEC.initial);
    let sequences = binding.get("sequences").as_arr();
    assert!(sequences.len() >= 7);
    for sequence in sequences {
        for step in sequence.get("steps").as_arr() {
            let step = step.as_arr();
            let from = state_by_name(step[0].as_str());
            let event = event_by_name(step[1].as_str());
            let expected = state_by_name(step[2].as_str());
            assert_eq!(
                from.step(event),
                Some(expected),
                "binding sequence {} failed",
                sequence.get("id").as_str()
            );
        }
    }

    // ValidateAddress is its own closed machine: Requested --Start--> private
    // admission judgement -> Succeeded or Refused; every illegal cell rejects
    // and the Host core carries no second address judgement.
    let validate_spec = &validate_address_flow::SPEC;
    assert_eq!(validate_spec.initial, "Requested");
    assert!(validate_spec.open.is_empty());
    assert!(validate_spec.terminal.contains(&"Succeeded"));
    assert!(validate_spec.terminal.contains(&"Refused"));
    assert_eq!(
        validate_address_flow::State::Requested.step(validate_address_flow::Event::Start),
        Some(validate_address_flow::State::Classifying)
    );
    assert_eq!(
        validate_address_flow::State::Classifying
            .step(validate_address_flow::Event::AddressAccepted),
        Some(validate_address_flow::State::Succeeded)
    );
    assert_eq!(
        validate_address_flow::State::Classifying
            .step(validate_address_flow::Event::InvalidAddress),
        Some(validate_address_flow::State::Refused)
    );
    assert_eq!(
        validate_address_flow::State::Classifying
            .step(validate_address_flow::Event::SensitiveInput),
        Some(validate_address_flow::State::Refused)
    );
    for (state, event) in [
        (
            validate_address_flow::State::Requested,
            validate_address_flow::Event::AddressAccepted,
        ),
        (
            validate_address_flow::State::Requested,
            validate_address_flow::Event::InvalidAddress,
        ),
        (
            validate_address_flow::State::Requested,
            validate_address_flow::Event::SensitiveInput,
        ),
        (
            validate_address_flow::State::Classifying,
            validate_address_flow::Event::Start,
        ),
        (
            validate_address_flow::State::Succeeded,
            validate_address_flow::Event::Start,
        ),
        (
            validate_address_flow::State::Refused,
            validate_address_flow::Event::Start,
        ),
    ] {
        assert!(
            state.step(event).is_none(),
            "closed ValidateAddress machine must reject {state:?}/{event:?}"
        );
    }
    let outcome = ValidateAddressSession::new().advance(ValidateAddressInput::Start(
        AddressCandidate::from_input(WALLET_A.to_string()),
    ));
    assert!(matches!(outcome, ValidateAddressOutcome::Succeeded(_)));
    let host_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let tasks_source =
        fs::read_to_string(host_root.join("src/host/tasks.rs")).expect("read host tasks source");
    assert!(tasks_source.contains("ValidateAddressSession::new().advance(input)"));
    for source in [
        fs::read_to_string(host_root.join("src/host/mod.rs")).expect("read host mod source"),
        tasks_source,
    ] {
        for forbidden in [
            "AddressError",
            "InvalidPublicAddress",
            "validate_public_address",
            "classify_candidate",
            "looks_like_sensitive_input",
            "WalletAddress::parse",
        ] {
            assert!(
                !source.contains(forbidden),
                "Host must not keep a second address judgement: {forbidden}"
            );
        }
    }

    // Bind is the independent closed bind_flow machine: Input -> Validate
    // -> Read -> (Confirm) -> Commit -> (Reread) with typed result terminals
    // and explicit reject cells; the Host holds no second binding stage machine
    // or old outcome adapter.
    let bind_spec = &bind_flow::SPEC;
    assert_eq!(bind_spec.initial, "Input");
    assert!(bind_spec.open.is_empty());
    assert_eq!(
        bind_spec.terminal,
        &[
            "Bound",
            "Unchanged",
            "Declined",
            "InvalidInput",
            "StaleRevision",
            "WriteFailed"
        ]
    );
    for (from, event, to) in [
        (
            bind_flow::State::Input,
            bind_flow::Event::Start,
            bind_flow::State::Input,
        ),
        (
            bind_flow::State::Input,
            bind_flow::Event::AddressInputCompleted,
            bind_flow::State::Validate,
        ),
        (
            bind_flow::State::Validate,
            bind_flow::Event::ValidationSucceeded,
            bind_flow::State::Read,
        ),
        (
            bind_flow::State::Read,
            bind_flow::Event::ReadSameAddress,
            bind_flow::State::Unchanged,
        ),
        (
            bind_flow::State::Read,
            bind_flow::Event::ReadUnboundOrCleared,
            bind_flow::State::Commit,
        ),
        (
            bind_flow::State::Read,
            bind_flow::Event::ReadDifferentAddress,
            bind_flow::State::Confirm,
        ),
        (
            bind_flow::State::Confirm,
            bind_flow::Event::Confirmed,
            bind_flow::State::Commit,
        ),
        (
            bind_flow::State::Confirm,
            bind_flow::Event::Declined,
            bind_flow::State::Declined,
        ),
        (
            bind_flow::State::Commit,
            bind_flow::Event::StoreApplied,
            bind_flow::State::Bound,
        ),
        (
            bind_flow::State::Commit,
            bind_flow::Event::StoreConflict,
            bind_flow::State::Reread,
        ),
        (
            bind_flow::State::Reread,
            bind_flow::Event::StaleRereadSettled,
            bind_flow::State::StaleRevision,
        ),
        (
            bind_flow::State::Reread,
            bind_flow::Event::UncertainRereadSettled,
            bind_flow::State::WriteFailed,
        ),
    ] {
        assert_eq!(
            from.step(event),
            Some(to),
            "bind_flow step {} --{}--> {}",
            from.name(),
            event.name(),
            to.name()
        );
    }
    for (state, event) in [
        (bind_flow::State::Bound, bind_flow::Event::Start),
        (
            bind_flow::State::Unchanged,
            bind_flow::Event::ReadSameAddress,
        ),
        (bind_flow::State::Declined, bind_flow::Event::Confirmed),
        (bind_flow::State::InvalidInput, bind_flow::Event::Start),
        (
            bind_flow::State::StaleRevision,
            bind_flow::Event::ReadFailed,
        ),
        (bind_flow::State::WriteFailed, bind_flow::Event::Start),
        (bind_flow::State::Input, bind_flow::Event::StoreApplied),
        (bind_flow::State::Read, bind_flow::Event::Confirmed),
        (bind_flow::State::Commit, bind_flow::Event::Confirmed),
    ] {
        assert!(
            state.step(event).is_none(),
            "closed bind_flow machine must reject {state:?}/{event:?}"
        );
    }
    let host_mod_source =
        fs::read_to_string(host_root.join("src/host/mod.rs")).expect("read host mod source");
    let host_machine_source = fs::read_to_string(host_root.join("src/host/machine.rs"))
        .expect("read host machine source");
    for source in [&host_mod_source, &host_machine_source] {
        for forbidden in [
            "host_binding_flow",
            "binding_outcome_event",
            "BindingPending",
            "BindingDecision",
        ] {
            assert!(
                !source.contains(forbidden),
                "Host must not keep a binding second machine/adapter: {forbidden}"
            );
        }
    }

    // View is its own closed read-only view_flow machine: Requested --Start-->
    // Read -> Found / Unbound / SettingUnreadable, with no write or commit
    // permit and no Host second judgement of unbound/unreadable branches.
    let view_spec = &view_flow::SPEC;
    assert_eq!(view_spec.initial, "Requested");
    assert!(view_spec.open.is_empty());
    assert_eq!(
        view_spec.terminal,
        &["Found", "Unbound", "SettingUnreadable"]
    );
    for (from, event, to) in [
        (
            view_flow::State::Requested,
            view_flow::Event::Start,
            view_flow::State::Read,
        ),
        (
            view_flow::State::Read,
            view_flow::Event::ReadFound,
            view_flow::State::Found,
        ),
        (
            view_flow::State::Read,
            view_flow::Event::ReadUnbound,
            view_flow::State::Unbound,
        ),
        (
            view_flow::State::Read,
            view_flow::Event::ReadFailed,
            view_flow::State::SettingUnreadable,
        ),
    ] {
        assert_eq!(
            from.step(event),
            Some(to),
            "view_flow step {} --{}--> {}",
            from.name(),
            event.name(),
            to.name()
        );
    }
    for (state, event) in [
        (view_flow::State::Requested, view_flow::Event::ReadFound),
        (view_flow::State::Requested, view_flow::Event::ReadUnbound),
        (view_flow::State::Requested, view_flow::Event::ReadFailed),
        (view_flow::State::Read, view_flow::Event::Start),
        (view_flow::State::Found, view_flow::Event::Start),
        (view_flow::State::Unbound, view_flow::Event::ReadFailed),
        (
            view_flow::State::SettingUnreadable,
            view_flow::Event::ReadFound,
        ),
    ] {
        assert!(
            state.step(event).is_none(),
            "closed view_flow machine must reject {state:?}/{event:?}"
        );
    }
    for forbidden in ["StoreApplied", "Commit", "Confirmed", "StoreRequired"] {
        assert!(
            !view_spec.states.contains(&forbidden) && !view_spec.events.contains(&forbidden),
            "View must have no write/commit permit: {forbidden}"
        );
    }
    let host_tasks_source =
        fs::read_to_string(host_root.join("src/host/tasks.rs")).expect("read host tasks source");
    for source in [&host_mod_source, &host_tasks_source] {
        for forbidden in [
            "BindingTaskRequest::View",
            "ViewReadBinding",
            "ViewRequested",
            "BindingViewed",
            "BindingState::Unbound",
            "SafeErrorCode::SettingUnreadable",
        ] {
            assert!(
                !source.contains(forbidden),
                "Host must not keep an old View path or unbound/unreadable re-judgement: {forbidden}"
            );
        }
    }
    assert!(host_mod_source.contains("fn view_binding("));
    assert!(host_tasks_source.contains("self.view_session.advance(input)"));

    // Unbind is its own closed unbind_flow machine: Requested --Start--> Read
    // -> (Commit) -> (Reread) with typed Cleared / Unbound / Conflict /
    // WriteFailed terminals, explicit rejects and no Host second judgement or
    // reread branch.
    let unbind_spec = &unbind_flow::SPEC;
    assert_eq!(unbind_spec.initial, "Requested");
    assert!(unbind_spec.open.is_empty());
    assert_eq!(
        unbind_spec.terminal,
        &["Cleared", "Unbound", "Conflict", "WriteFailed"]
    );
    for (from, event, to) in [
        (
            unbind_flow::State::Requested,
            unbind_flow::Event::Start,
            unbind_flow::State::Read,
        ),
        (
            unbind_flow::State::Read,
            unbind_flow::Event::ReadBound,
            unbind_flow::State::Commit,
        ),
        (
            unbind_flow::State::Read,
            unbind_flow::Event::ReadUnbound,
            unbind_flow::State::Unbound,
        ),
        (
            unbind_flow::State::Read,
            unbind_flow::Event::ReadFailed,
            unbind_flow::State::WriteFailed,
        ),
        (
            unbind_flow::State::Commit,
            unbind_flow::Event::StoreApplied,
            unbind_flow::State::Cleared,
        ),
        (
            unbind_flow::State::Commit,
            unbind_flow::Event::StoreConflict,
            unbind_flow::State::Reread,
        ),
        (
            unbind_flow::State::Commit,
            unbind_flow::Event::StoreUncertain,
            unbind_flow::State::Reread,
        ),
        (
            unbind_flow::State::Commit,
            unbind_flow::Event::StoreNotSubmitted,
            unbind_flow::State::WriteFailed,
        ),
        (
            unbind_flow::State::Reread,
            unbind_flow::Event::ConflictRereadSettled,
            unbind_flow::State::Conflict,
        ),
        (
            unbind_flow::State::Reread,
            unbind_flow::Event::UncertainRereadSettled,
            unbind_flow::State::WriteFailed,
        ),
    ] {
        assert_eq!(
            from.step(event),
            Some(to),
            "unbind_flow step {} --{}--> {}",
            from.name(),
            event.name(),
            to.name()
        );
    }
    for (state, event) in [
        (unbind_flow::State::Requested, unbind_flow::Event::ReadBound),
        (
            unbind_flow::State::Requested,
            unbind_flow::Event::StoreApplied,
        ),
        (unbind_flow::State::Read, unbind_flow::Event::Start),
        (unbind_flow::State::Read, unbind_flow::Event::StoreApplied),
        (unbind_flow::State::Commit, unbind_flow::Event::ReadBound),
        (unbind_flow::State::Reread, unbind_flow::Event::StoreApplied),
        (unbind_flow::State::Cleared, unbind_flow::Event::Start),
        (unbind_flow::State::Unbound, unbind_flow::Event::ReadFailed),
        (unbind_flow::State::Conflict, unbind_flow::Event::ReadBound),
        (unbind_flow::State::WriteFailed, unbind_flow::Event::Start),
    ] {
        assert!(
            state.step(event).is_none(),
            "closed unbind_flow machine must reject {state:?}/{event:?}"
        );
    }
    for source in [&host_mod_source, &host_tasks_source] {
        for forbidden in [
            "BindingTaskRequest::Unbind",
            "UnbindReadBinding",
            "UnbindRequested",
            "UnbindBound",
            "UnbindAlreadyUnbound",
            "BindingDecision",
            "BindingIntent",
            "decide_binding",
        ] {
            assert!(
                !source.contains(forbidden),
                "Host must not keep an old Unbind path or second decision: {forbidden}"
            );
        }
    }
    assert!(host_mod_source.contains("fn unbind_binding("));
    assert!(host_tasks_source.contains("self.unbind_session.advance(input)"));

    // ResolveWallet is its own closed machine: an explicit wallet is a pure
    // Select with no read permit (priority, no write-back), otherwise one Read
    // permit answers Selected / Unbound / SettingUnreadable. The Host drives
    // only this machine for position and query resolution with no scattered
    // explicit-wallet branch or second judgement.
    let resolve_spec = &resolve_wallet_flow::SPEC;
    assert_eq!(resolve_spec.initial, "Requested");
    assert!(resolve_spec.open.is_empty());
    assert_eq!(
        resolve_spec.terminal,
        &["Selected", "Unbound", "SettingUnreadable"]
    );
    for (from, event, to) in [
        (
            resolve_wallet_flow::State::Requested,
            resolve_wallet_flow::Event::Start,
            resolve_wallet_flow::State::Classifying,
        ),
        (
            resolve_wallet_flow::State::Classifying,
            resolve_wallet_flow::Event::ExplicitProvided,
            resolve_wallet_flow::State::Select,
        ),
        (
            resolve_wallet_flow::State::Select,
            resolve_wallet_flow::Event::SelectExplicit,
            resolve_wallet_flow::State::Selected,
        ),
        (
            resolve_wallet_flow::State::Classifying,
            resolve_wallet_flow::Event::ExplicitAbsent,
            resolve_wallet_flow::State::Read,
        ),
        (
            resolve_wallet_flow::State::Read,
            resolve_wallet_flow::Event::ReadSelected,
            resolve_wallet_flow::State::Selected,
        ),
        (
            resolve_wallet_flow::State::Read,
            resolve_wallet_flow::Event::ReadUnbound,
            resolve_wallet_flow::State::Unbound,
        ),
        (
            resolve_wallet_flow::State::Read,
            resolve_wallet_flow::Event::ReadFailed,
            resolve_wallet_flow::State::SettingUnreadable,
        ),
    ] {
        assert_eq!(
            from.step(event),
            Some(to),
            "resolve_wallet_flow step {} --{}--> {}",
            from.name(),
            event.name(),
            to.name()
        );
    }
    for (state, event) in [
        (
            resolve_wallet_flow::State::Requested,
            resolve_wallet_flow::Event::ExplicitProvided,
        ),
        (
            resolve_wallet_flow::State::Classifying,
            resolve_wallet_flow::Event::SelectExplicit,
        ),
        (
            resolve_wallet_flow::State::Select,
            resolve_wallet_flow::Event::ExplicitProvided,
        ),
        (
            resolve_wallet_flow::State::Select,
            resolve_wallet_flow::Event::ReadUnbound,
        ),
        (
            resolve_wallet_flow::State::Read,
            resolve_wallet_flow::Event::Start,
        ),
        (
            resolve_wallet_flow::State::Selected,
            resolve_wallet_flow::Event::Start,
        ),
        (
            resolve_wallet_flow::State::Unbound,
            resolve_wallet_flow::Event::ReadFailed,
        ),
        (
            resolve_wallet_flow::State::SettingUnreadable,
            resolve_wallet_flow::Event::ReadSelected,
        ),
    ] {
        assert!(
            state.step(event).is_none(),
            "closed resolve_wallet_flow machine must reject {state:?}/{event:?}"
        );
    }
    for forbidden in [
        "Commit",
        "Store",
        "StoreApplied",
        "Clear",
        "Confirmed",
        "Write",
    ] {
        assert!(
            !resolve_spec.states.contains(&forbidden) && !resolve_spec.events.contains(&forbidden),
            "ResolveWallet must have no write permit: {forbidden}"
        );
    }
    let wallet_a = wallet(WALLET_A);
    let mut explicit = ResolveWalletSession::new();
    assert_eq!(
        explicit.advance(ResolveWalletInput::Start(ResolveWalletStart {
            scope: default_scope(),
            explicit_wallet: Some(wallet_a.clone()),
        })),
        ResolveWalletOutcome::Selected {
            wallet: wallet_a.clone(),
            binding: None,
        }
    );
    let mut read = ResolveWalletSession::new();
    assert_eq!(
        read.advance(ResolveWalletInput::Start(ResolveWalletStart {
            scope: default_scope(),
            explicit_wallet: None,
        })),
        ResolveWalletOutcome::ReadRequired
    );
    let bound = Binding::bound(Revision(2), wallet_a.clone());
    assert_eq!(
        read.advance(ResolveWalletInput::Read(ProcessResult::Completed(
            bound.clone(),
        ))),
        ResolveWalletOutcome::Selected {
            wallet: wallet_a,
            binding: Some(bound),
        }
    );
    let host_position_source = fs::read_to_string(host_root.join("src/host/position.rs"))
        .expect("read host position source");
    let host_position_io_source = fs::read_to_string(host_root.join("src/host/position_io.rs"))
        .expect("read host position io source");
    assert!(host_position_io_source.contains("ResolveWalletSession::new()"));
    assert!(host_position_io_source.contains("fn run_resolve_wallet("));
    assert!(host_mod_source.contains("position_io::run_resolve_wallet("));
    assert!(host_position_source.contains("position_io::run_resolve_wallet("));
    assert!(host_machine_source.contains("ResolveWallet"));
    assert!(host_machine_source.contains("WalletResolved"));
    for source in [
        &host_mod_source,
        &host_tasks_source,
        &host_position_source,
        &host_position_io_source,
    ] {
        for forbidden in [
            "PositionRequest::wallet(&input.request).is_some()",
            "PositionRequest::wallet(request)",
            "Binding::wallet",
            "fn resolve_wallet(",
            "if let Some(wallet) = PositionRequest::wallet",
        ] {
            assert!(
                !source.contains(forbidden),
                "Host must not keep a scattered explicit-wallet branch or second resolution judgement: {forbidden}"
            );
        }
    }

    // FreezeTarget is its own closed machine: Requested --Start--> private
    // target judgement -> Target / Unbound / SettingError. It freezes wallet,
    // scope, revision, request and page version; the query layer consumes the
    // typed answer without re-judging the target.
    let freeze_spec = &freeze_target_flow::SPEC;
    assert_eq!(freeze_spec.initial, "Requested");
    assert!(freeze_spec.open.is_empty());
    assert_eq!(freeze_spec.terminal, &["Target", "Unbound", "SettingError"]);
    for (from, event, to) in [
        (
            freeze_target_flow::State::Requested,
            freeze_target_flow::Event::Start,
            freeze_target_flow::State::Classifying,
        ),
        (
            freeze_target_flow::State::Classifying,
            freeze_target_flow::Event::TargetFrozen,
            freeze_target_flow::State::Target,
        ),
        (
            freeze_target_flow::State::Classifying,
            freeze_target_flow::Event::UnboundFound,
            freeze_target_flow::State::Unbound,
        ),
        (
            freeze_target_flow::State::Classifying,
            freeze_target_flow::Event::ReadFailed,
            freeze_target_flow::State::SettingError,
        ),
    ] {
        assert_eq!(
            from.step(event),
            Some(to),
            "freeze_target_flow step {} --{}--> {}",
            from.name(),
            event.name(),
            to.name()
        );
    }
    for (state, event) in [
        (
            freeze_target_flow::State::Requested,
            freeze_target_flow::Event::TargetFrozen,
        ),
        (
            freeze_target_flow::State::Requested,
            freeze_target_flow::Event::UnboundFound,
        ),
        (
            freeze_target_flow::State::Requested,
            freeze_target_flow::Event::ReadFailed,
        ),
        (
            freeze_target_flow::State::Classifying,
            freeze_target_flow::Event::Start,
        ),
        (
            freeze_target_flow::State::Target,
            freeze_target_flow::Event::Start,
        ),
        (
            freeze_target_flow::State::Unbound,
            freeze_target_flow::Event::ReadFailed,
        ),
        (
            freeze_target_flow::State::SettingError,
            freeze_target_flow::Event::TargetFrozen,
        ),
    ] {
        assert!(
            state.step(event).is_none(),
            "closed freeze_target_flow machine must reject {state:?}/{event:?}"
        );
    }
    for forbidden in ["Commit", "Store", "StoreApplied", "Write"] {
        assert!(
            !freeze_spec.states.contains(&forbidden) && !freeze_spec.events.contains(&forbidden),
            "FreezeTarget must have no write permit: {forbidden}"
        );
    }
    {
        let bound = Binding::bound(Revision(4), wallet(WALLET_A));
        let mut freeze = FreezeTargetSession::new();
        let frozen = freeze.advance(FreezeTargetInput::Start(FreezeTargetStart {
            scope: default_scope(),
            request_id: RequestId("req-freeze".to_string()),
            page_version: PageVersion::new(PAGE_VERSION),
            read_started_at: Timestamp::from_millis(NOW),
            binding_result: ProcessResult::Completed(bound),
        }));
        let FreezeTargetOutcome::Target(target) = frozen else {
            panic!("bound binding must freeze a target");
        };
        assert_eq!(target.wallet, wallet(WALLET_A));
        assert_eq!(target.binding_revision, Revision(4));
        assert_eq!(target.scope, default_scope());
        assert_eq!(target.request_id, RequestId("req-freeze".to_string()));
        assert_eq!(target.read_started_at, Timestamp::from_millis(NOW));
        assert_eq!(target.page_version, PageVersion::new(PAGE_VERSION));
        assert!(matches!(
            freeze.advance(FreezeTargetInput::Start(FreezeTargetStart {
                scope: default_scope(),
                request_id: RequestId("req-freeze-2".to_string()),
                page_version: PageVersion::new(PAGE_VERSION),
                read_started_at: Timestamp::from_millis(NOW),
                binding_result: ProcessResult::Completed(Binding::bound(
                    Revision(4),
                    wallet(WALLET_A),
                )),
            })),
            FreezeTargetOutcome::Failed(error)
                if error.code == SafeErrorCode::ContractViolation
        ));

        let cleared = Binding::cleared(Revision(2));
        let mut unbound = FreezeTargetSession::new();
        assert_eq!(
            unbound.advance(FreezeTargetInput::Start(FreezeTargetStart {
                scope: default_scope(),
                request_id: RequestId("req-freeze-unbound".to_string()),
                page_version: PageVersion::new(PAGE_VERSION),
                read_started_at: Timestamp::from_millis(NOW),
                binding_result: ProcessResult::Completed(cleared.clone()),
            })),
            FreezeTargetOutcome::Unbound(cleared)
        );
        let setting_error = SafeError::new(SafeErrorCode::SettingUnreadable, "unreadable");
        let mut failed = FreezeTargetSession::new();
        assert_eq!(
            failed.advance(FreezeTargetInput::Start(FreezeTargetStart {
                scope: default_scope(),
                request_id: RequestId("req-freeze-error".to_string()),
                page_version: PageVersion::new(PAGE_VERSION),
                read_started_at: Timestamp::from_millis(NOW),
                binding_result: ProcessResult::Failed(setting_error.clone()),
            })),
            FreezeTargetOutcome::SettingError(setting_error)
        );
    }
    assert!(host_mod_source.contains("fn freeze_target("));
    assert!(host_mod_source.contains("self.call_freeze_target("));
    assert!(host_tasks_source.contains("FreezeTargetSession::new().advance(input)"));
    assert!(host_machine_source.contains("FreezeTarget"));
    for source in [&host_mod_source, &host_tasks_source, &host_machine_source] {
        for forbidden in ["create_query_target", "QueryTargetRequest", "AcquireTarget"] {
            assert!(
                !source.contains(forbidden),
                "Host must not keep target re-judgement or private target refetch: {forbidden}"
            );
        }
    }

    // SealReport is its own closed machine: Requested --Start--> private
    // coverage/empty/gap/ordering judgement -> Complete / Partial / Error or
    // InvalidEvidence. No Host or terminal re-derivation is allowed.
    let seal_spec = &seal_report_flow::SPEC;
    assert_eq!(seal_spec.initial, "Requested");
    assert!(seal_spec.open.is_empty());
    assert_eq!(
        seal_spec.terminal,
        &["Complete", "Partial", "Error", "InvalidEvidence"]
    );
    for (from, event, to) in [
        (
            seal_report_flow::State::Requested,
            seal_report_flow::Event::Start,
            seal_report_flow::State::Reducing,
        ),
        (
            seal_report_flow::State::Reducing,
            seal_report_flow::Event::SealedComplete,
            seal_report_flow::State::Complete,
        ),
        (
            seal_report_flow::State::Reducing,
            seal_report_flow::Event::SealedPartial,
            seal_report_flow::State::Partial,
        ),
        (
            seal_report_flow::State::Reducing,
            seal_report_flow::Event::SealedError,
            seal_report_flow::State::Error,
        ),
        (
            seal_report_flow::State::Reducing,
            seal_report_flow::Event::EvidenceRejected,
            seal_report_flow::State::InvalidEvidence,
        ),
    ] {
        assert_eq!(
            from.step(event),
            Some(to),
            "seal_report_flow step {} --{}--> {}",
            from.name(),
            event.name(),
            to.name()
        );
    }
    for (state, event) in [
        (
            seal_report_flow::State::Requested,
            seal_report_flow::Event::SealedComplete,
        ),
        (
            seal_report_flow::State::Requested,
            seal_report_flow::Event::SealedPartial,
        ),
        (
            seal_report_flow::State::Requested,
            seal_report_flow::Event::SealedError,
        ),
        (
            seal_report_flow::State::Requested,
            seal_report_flow::Event::EvidenceRejected,
        ),
        (
            seal_report_flow::State::Reducing,
            seal_report_flow::Event::Start,
        ),
    ] {
        assert!(
            state.step(event).is_none(),
            "closed seal_report_flow machine must reject {state:?}/{event:?}"
        );
    }
    for forbidden in ["Commit", "Store", "StoreApplied", "Write"] {
        assert!(
            !seal_spec.states.contains(&forbidden) && !seal_spec.events.contains(&forbidden),
            "SealReport must have no write permit: {forbidden}"
        );
    }
    {
        let target = QueryTarget {
            request_id: RequestId("req-seal-invalid".to_string()),
            scope: default_scope(),
            wallet: wallet(WALLET_A),
            binding_revision: Revision(1),
            read_started_at: Timestamp::from_millis(NOW),
            page_version: PageVersion::new(PAGE_VERSION),
        };
        let key = PositionKey::obligation(
            Network::MainnetBeta,
            wallet(WALLET_A),
            EquityKind::Lending,
            "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
            "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT",
        );
        let invalid = AttributedDataset {
            target: target.clone(),
            observations: vec![Observation {
                key,
                line: None,
                field: FieldId::new("borrowing.deposit_quantity"),
                value: ObservationValue::Decimal(ExactDecimal::parse("10").unwrap()),
                unit: Unit::TokenAmount(9),
                source: SourceRef {
                    origin: SourceOrigin::PortfolioApi,
                    locator: "fixture:seal-invalid".to_string(),
                },
                observed_at: Timestamp::from_millis(NOW),
                data_time: None,
                slot: Some(Slot(2000)),
                corroborating_sources: Vec::new(),
            }],
            conflicts: Vec::new(),
            issues: Vec::new(),
            foreign_issues: Vec::new(),
            field_applicability: AttributedFieldApplicability {
                observation_fields: Vec::new(),
                positions: Vec::new(),
                groups: Vec::new(),
                group_breaking_issue_codes: Vec::new(),
            },
            sections: Vec::new(),
            accounts: Vec::new(),
            slot_range: None,
            observed_at: Timestamp::from_millis(NOW),
        };
        let mut seal = SealReportSession::new();
        let outcome = seal.advance(SealReportInput::Start(SealReportStart {
            request: SealRequest {
                binding: Binding::bound(Revision(1), wallet(WALLET_A)),
                dataset: invalid,
                missing_fields: Vec::new(),
            },
        }));
        assert!(matches!(
            outcome,
            SealReportOutcome::InvalidEvidence(ref error)
                if error.code == SafeErrorCode::ContractViolation
        ));
        assert!(matches!(
            seal.advance(SealReportInput::Start(SealReportStart {
                request: SealRequest {
                    binding: Binding::bound(Revision(1), wallet(WALLET_A)),
                    dataset: AttributedDataset {
                        target,
                        observations: Vec::new(),
                        conflicts: Vec::new(),
                        issues: Vec::new(),
                        foreign_issues: Vec::new(),
                        field_applicability: AttributedFieldApplicability {
                            observation_fields: Vec::new(),
                            positions: Vec::new(),
                            groups: Vec::new(),
                            group_breaking_issue_codes: Vec::new(),
                        },
                        sections: Vec::new(),
                        accounts: Vec::new(),
                        slot_range: None,
                        observed_at: Timestamp::from_millis(NOW),
                    },
                    missing_fields: Vec::new(),
                },
            })),
            SealReportOutcome::Failed(ref error)
                if error.code == SafeErrorCode::ContractViolation
        ));
    }
    assert!(host_mod_source.contains("fn seal_report("));
    assert!(host_mod_source.contains("SealReportSession::new().advance"));
    assert!(host_mod_source.contains("QueryDispatch::Seal"));
    assert!(host_mod_source.contains("TaskKind::SealReport"));
    for source in [&host_mod_source, &host_tasks_source] {
        for forbidden in [
            "may_claim_no_positions",
            "requires_retry",
            "seal_dataset",
            "InvalidEvidence",
        ] {
            assert!(
                !source.contains(forbidden),
                "Host must not keep a second empty/gap/sealing judgement: {forbidden}"
            );
        }
    }

    fn query_state_by_name(name: &str) -> query_flow::State {
        query_flow::State::ALL
            .iter()
            .copied()
            .find(|state| state.name() == name)
            .unwrap_or_else(|| panic!("unknown query state {name}"))
    }
    fn query_event_by_name(name: &str) -> query_flow::Event {
        query_flow::Event::ALL
            .iter()
            .copied()
            .find(|event| event.name() == name)
            .unwrap_or_else(|| panic!("unknown query event {name}"))
    }
    let query = value.get("query_flow");
    assert_eq!(query.get("initial").as_str(), query_flow::SPEC.initial);
    let query_sequences = query.get("sequences").as_arr();
    assert!(query_sequences.len() >= 6);
    for sequence in query_sequences {
        for step in sequence.get("steps").as_arr() {
            let step = step.as_arr();
            let from = query_state_by_name(step[0].as_str());
            let event = query_event_by_name(step[1].as_str());
            let expected = query_state_by_name(step[2].as_str());
            assert_eq!(
                from.step(event),
                Some(expected),
                "query sequence {} failed",
                sequence.get("id").as_str()
            );
        }
    }

    let routes = value.get("host_routes").as_arr();
    assert_eq!(routes.len(), 5);
    assert!(routes.iter().any(|route| {
        route
            .get("target")
            .as_str()
            .contains("conditional_store_task")
    }));
}

// ---------------------------------------------------------------------------
// T4 live RPC assembly: offline replay, retry scheduling and mainnet-only gate
// ---------------------------------------------------------------------------

const RPC_ENDPOINT: &str = "https://rpc.mainnet.invalid/rpc";

#[derive(Clone)]
struct ScriptedRpcTransport {
    state: Rc<RefCell<RpcTransportState>>,
}

type RpcHandler = Box<dyn FnMut(&RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError>>;

struct RpcTransportState {
    handler: RpcHandler,
    requests: Vec<RpcHttpRequest>,
}

impl ScriptedRpcTransport {
    fn new<F>(handler: F) -> Self
    where
        F: FnMut(&RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> + 'static,
    {
        Self {
            state: Rc::new(RefCell::new(RpcTransportState {
                handler: Box::new(handler),
                requests: Vec::new(),
            })),
        }
    }

    fn requests(&self) -> Vec<RpcHttpRequest> {
        self.state.borrow().requests.clone()
    }
}

impl RpcTransport for ScriptedRpcTransport {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        let mut state = self.state.borrow_mut();
        state.requests.push(request.clone());
        (state.handler)(request)
    }
}

#[derive(Clone, Default)]
struct RecordingSleeper {
    sleeps: Rc<RefCell<Vec<Duration>>>,
}

impl RecordingSleeper {
    fn new() -> Self {
        Self::default()
    }

    fn sleeps(&self) -> Vec<Duration> {
        self.sleeps.borrow().clone()
    }
}

impl HostSleeper for RecordingSleeper {
    fn sleep(&self, duration: Duration) {
        self.sleeps.borrow_mut().push(duration);
    }
}

fn encode_base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut index = 0;
    while index < bytes.len() {
        let remaining = bytes.len() - index;
        let b0 = bytes[index];
        let b1 = if remaining > 1 { bytes[index + 1] } else { 0 };
        let b2 = if remaining > 2 { bytes[index + 2] } else { 0 };
        out.push(ALPHABET[(b0 >> 2) as usize] as char);
        out.push(ALPHABET[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if remaining > 1 {
            out.push(ALPHABET[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if remaining > 2 {
            out.push(ALPHABET[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        index += 3;
    }
    out
}

fn rpc_account_object(account: &ChainAccount) -> String {
    format!(
        r#"{{"owner":"{}","data":["{}","base64"],"lamports":1,"executable":false}}"#,
        account.owner.as_str(),
        encode_base64(&account.data)
    )
}

#[derive(Clone)]
struct ScriptedMetricsTransport {
    state: Rc<RefCell<MetricsTransportState>>,
}

type MetricsHandler =
    Box<dyn FnMut(&MetricsHttpRequest) -> Result<MetricsHttpResponse, MetricsTransportError>>;

struct MetricsTransportState {
    handler: MetricsHandler,
    requests: Vec<MetricsHttpRequest>,
}

impl ScriptedMetricsTransport {
    fn new<F>(handler: F) -> Self
    where
        F: FnMut(&MetricsHttpRequest) -> Result<MetricsHttpResponse, MetricsTransportError>
            + 'static,
    {
        Self {
            state: Rc::new(RefCell::new(MetricsTransportState {
                handler: Box::new(handler),
                requests: Vec::new(),
            })),
        }
    }

    fn requests(&self) -> Vec<MetricsHttpRequest> {
        self.state.borrow().requests.clone()
    }
}

impl MetricsHttpTransport for ScriptedMetricsTransport {
    fn send(
        &self,
        request: &MetricsHttpRequest,
    ) -> Result<MetricsHttpResponse, MetricsTransportError> {
        let mut state = self.state.borrow_mut();
        state.requests.push(request.clone());
        (state.handler)(request)
    }
}

fn run_live_query(
    root: &Path,
    scope: Scope,
    config: &HostConfig,
    rpc_transport: ScriptedRpcTransport,
    portfolio_transport: ScriptedTransport,
    metrics_transport: ScriptedMetricsTransport,
    sleeper: RecordingSleeper,
) -> (HostOutcome, TestIo) {
    let store = LocalStore::new(root);
    let mut tasks = RealTaskRunner::live_with_sources(
        store,
        config,
        Box::new(rpc_transport),
        Box::new(portfolio_transport),
        Box::new(metrics_transport),
        Box::new(sleeper),
    );
    let clock = FixedClock::new(Timestamp::from_millis(NOW));
    let mut io = TestIo::new();
    let request = HostRequest {
        request_id: RequestId("req-live".to_string()),
        scope,
        command: HostCommand::Query,
        mode: OutputMode::Json,
    };
    let outcome = {
        let mut host = Host::new(&mut tasks, &clock, &mut io, config.clone());
        host.run(request)
    };
    (outcome, io)
}

fn klend_replay_rpc_transport() -> (String, ScriptedRpcTransport) {
    let reserve = address_from_seed(0xE0);
    let obligation = ObligationSpec {
        address: OBLIGATION_A1.to_string(),
        market: MARKET_1.to_string(),
        owner: WALLET_A.to_string(),
        deposits: vec![DepositSpec {
            reserve: reserve.clone(),
            certificate_atoms: 10 * 1_000_000_000,
        }],
        borrows: Vec::new(),
        slot: 1000,
        timestamp: 1_700_000_000,
    };
    let obligation_raw = obligation.raw();
    let reserve_raw = ReserveSpec::simple(&reserve, MARKET_1, MINT_SOL, 9, 1000).raw();

    let program_accounts_json = format!(
        r#"{{"jsonrpc":"2.0","id":1,"result":{{"context":{{"slot":1000}},"value":[{{"pubkey":"{}","account":{}}}]}}}}"#,
        obligation_raw.address.as_str(),
        rpc_account_object(&obligation_raw)
    );
    let account_info_json = format!(
        r#"{{"jsonrpc":"2.0","id":1,"result":{{"context":{{"slot":1000}},"value":{}}}}}"#,
        rpc_account_object(&reserve_raw)
    );
    let transport = ScriptedRpcTransport::new(move |request| {
        if request.body.contains(r#""method":"getProgramAccounts""#) {
            Ok(RpcHttpResponse {
                status: 200,
                body: program_accounts_json.clone(),
            })
        } else if request.body.contains(r#""method":"getAccountInfo""#) {
            Ok(RpcHttpResponse {
                status: 200,
                body: account_info_json.clone(),
            })
        } else {
            panic!("unexpected RPC request body: {}", request.body);
        }
    });
    (reserve, transport)
}

#[test]
fn live_replay_captured_rpc_responses_drive_complete_kled_query_offline() {
    let temp = TempDir::new("live-replay");
    let mut bind_app = OfflineApp::new(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::empty_complete(),
    );
    bind_app.bind_bound(WALLET_A);

    let (reserve, transport) = klend_replay_rpc_transport();
    let sleeper = RecordingSleeper::new();
    let config = HostConfig::standard().with_rpc_url(RPC_ENDPOINT);
    let portfolio_transport = ScriptedTransport::empty_all(1000);
    let metrics_transport = ScriptedMetricsTransport::new(|_| {
        panic!("no metrics fields were requested in this RPC-only replay")
    });
    let (outcome, io) = run_live_query(
        &temp.path,
        default_scope(),
        &config,
        transport.clone(),
        portfolio_transport.clone(),
        metrics_transport,
        sleeper.clone(),
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.expect("query report");
    let position = report
        .positions
        .iter()
        .find(|record| {
            record.observations.iter().any(|observation| {
                observation.field.as_str() == "borrowing.deposit_quantity"
                    && observation.value
                        == ObservationValue::Decimal(ExactDecimal::parse("10").unwrap())
            })
        })
        .expect("KLend deposit quantity from captured RPC replay");
    assert!(
        position
            .observations
            .iter()
            .all(|observation| observation.source.origin == SourceOrigin::KlendProgram)
    );
    assert!(!io.outputs.is_empty());
    let requests = transport.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests.iter().all(|request| request.url == RPC_ENDPOINT));
    let program_body = &requests[0].body;
    assert!(program_body.contains(r#""method":"getProgramAccounts""#));
    assert!(program_body.contains(&format!(r#""params":["{KLEND_PROGRAM_ID}",{{"#)));
    assert!(program_body.contains(r#""offset":64"#));
    let wallet_bytes = wallet(WALLET_A).bytes();
    assert!(program_body.contains(&format!(r#""bytes":"{}""#, encode_base64(&wallet_bytes))));
    assert!(!program_body.contains("dataSlice"));
    assert!(!program_body.contains("cursor"));
    let account_body = &requests[1].body;
    assert!(account_body.contains(r#""method":"getAccountInfo""#));
    assert!(account_body.contains(&format!(r#""params":["{reserve}""#)));
    assert!(sleeper.sleeps().is_empty());
}

#[test]
fn live_query_without_override_uses_default_mainnet_rpc_endpoint() {
    let temp = TempDir::new("live-default-rpc");
    let mut bind_app = OfflineApp::new(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::empty_complete(),
    );
    bind_app.bind_bound(WALLET_A);

    let (_, transport) = klend_replay_rpc_transport();
    let sleeper = RecordingSleeper::new();
    let config = HostConfig::standard();
    let portfolio_transport = ScriptedTransport::empty_all(1000);
    let metrics_transport = ScriptedMetricsTransport::new(|_| {
        panic!("no metrics fields were requested in this default-RPC replay")
    });
    let (outcome, _) = run_live_query(
        &temp.path,
        default_scope(),
        &config,
        transport.clone(),
        portfolio_transport,
        metrics_transport,
        sleeper.clone(),
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.expect("default RPC query report");
    assert!(report.positions.iter().any(|record| {
        record.observations.iter().any(|observation| {
            observation.field.as_str() == "borrowing.deposit_quantity"
                && observation.value
                    == ObservationValue::Decimal(ExactDecimal::parse("10").unwrap())
        })
    }));
    let requests = transport.requests();
    assert_eq!(requests.len(), 2);
    assert!(
        requests
            .iter()
            .all(|request| request.url == DEFAULT_MAINNET_RPC_URL),
        "default mainnet RPC must be used when no override is configured"
    );
    assert!(
        requests[0]
            .body
            .contains(r#""method":"getProgramAccounts""#)
    );
    assert!(requests[1].body.contains(r#""method":"getAccountInfo""#));
    assert!(sleeper.sleeps().is_empty());
}

#[test]
fn blank_rpc_override_does_not_erase_default_or_existing_override() {
    let temp = TempDir::new("live-blank-rpc");
    let mut bind_app = OfflineApp::new(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::empty_complete(),
    );
    bind_app.bind_bound(WALLET_A);

    let default_config = HostConfig::standard().with_rpc_url("   ");
    let default_rpc = empty_program_accounts_rpc();
    let (outcome, _) = run_live_query(
        &temp.path,
        default_scope(),
        &default_config,
        default_rpc.clone(),
        ScriptedTransport::empty_all(1000),
        ScriptedMetricsTransport::new(|_| {
            panic!("no metrics fields were requested for blank default override")
        }),
        RecordingSleeper::new(),
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    let requests = default_rpc.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, DEFAULT_MAINNET_RPC_URL);

    let custom_config = HostConfig::standard()
        .with_rpc_url(RPC_ENDPOINT)
        .with_rpc_url("");
    let custom_rpc = empty_program_accounts_rpc();
    let (outcome, _) = run_live_query(
        &temp.path,
        default_scope(),
        &custom_config,
        custom_rpc.clone(),
        ScriptedTransport::empty_all(1000),
        ScriptedMetricsTransport::new(|_| {
            panic!("no metrics fields were requested for blank custom override")
        }),
        RecordingSleeper::new(),
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    let requests = custom_rpc.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, RPC_ENDPOINT);
}

#[test]
fn live_query_non_mainnet_reports_unsupported_with_zero_requests() {
    for network in [Network::Devnet, Network::Testnet] {
        let temp = TempDir::new(match network {
            Network::Devnet => "live-devnet",
            Network::Testnet => "live-testnet",
            Network::MainnetBeta => unreachable!("mainnet is not a non-mainnet case"),
        });
        let scope = Scope::new("config-default", network);
        let mut bind_app = OfflineApp::new(
            &temp.path,
            ScriptedTransport::empty_all(1000),
            ScriptedKlend::empty_complete(),
        );
        bind_app.io.address = Some(WALLET_A.to_string());
        let bind_outcome = bind_app.run_scope(scope.clone(), HostCommand::Bind, OutputMode::Json);
        assert_eq!(bind_outcome.status, HostStatus::Reported);

        let transport = ScriptedRpcTransport::new(|_| {
            panic!("non-mainnet query must not issue any RPC transport request")
        });
        let sleeper = RecordingSleeper::new();
        let configs = [
            HostConfig::standard(),
            HostConfig::standard().with_rpc_url(RPC_ENDPOINT),
        ];
        let portfolio_transport =
            ScriptedTransport::new(|_| panic!("non-mainnet portfolio must issue zero requests"));
        let metrics_transport = ScriptedMetricsTransport::new(|_| {
            panic!("non-mainnet metrics must issue zero requests")
        });
        for config in &configs {
            let (outcome, _) = run_live_query(
                &temp.path,
                scope.clone(),
                config,
                transport.clone(),
                portfolio_transport.clone(),
                metrics_transport.clone(),
                sleeper.clone(),
            );
            assert_eq!(outcome.status, HostStatus::Reported);
            let report = outcome.report.expect("non-mainnet report");
            assert_eq!(report.status, Completeness::Error);
            assert!(!report.proven_empty_scope);
            assert!(
                report
                    .issues
                    .iter()
                    .any(|issue| issue.code == IssueCode::UnsupportedNetwork)
            );
        }
        assert!(transport.requests().is_empty());
        assert_eq!(portfolio_transport.call_count(), 0);
        assert!(metrics_transport.requests().is_empty());
        assert!(sleeper.sleeps().is_empty());
    }
}

#[test]
fn live_query_default_rpc_failure_is_a_gap_without_fallback() {
    let temp = TempDir::new("live-default-rpc-failure");
    let mut bind_app = OfflineApp::new(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::empty_complete(),
    );
    bind_app.bind_bound(WALLET_A);

    let transport = ScriptedRpcTransport::new(|_| Err(RpcTransportError::ConnectionFailed));
    let sleeper = RecordingSleeper::new();
    let config = HostConfig::standard();
    let portfolio_transport = ScriptedTransport::empty_all(1000);
    let metrics_transport = ScriptedMetricsTransport::new(|_| {
        panic!("no metrics fields were requested in the default-RPC failure case")
    });
    let (outcome, _) = run_live_query(
        &temp.path,
        default_scope(),
        &config,
        transport.clone(),
        portfolio_transport,
        metrics_transport,
        sleeper.clone(),
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.expect("default RPC failure report");
    assert_ne!(report.status, Completeness::Complete);
    assert!(!report.proven_empty_scope);
    assert!(report.requires_retry);
    assert!(has_issue(&report, IssueCode::SourceFailed));
    assert!(!has_issue(&report, IssueCode::UnsupportedNetwork));
    let requests = transport.requests();
    assert_eq!(
        requests.len(),
        3,
        "bounded retries must stay on the same endpoint"
    );
    assert!(
        requests
            .iter()
            .all(|request| request.url == DEFAULT_MAINNET_RPC_URL),
        "a failing default endpoint must never fall back to another endpoint"
    );
    assert_eq!(sleeper.sleeps().len(), 2);
}

// ---------------------------------------------------------------------------
// T5 live portfolio and metrics HTTP assembly: replay, failures and overrides
// ---------------------------------------------------------------------------

#[test]
fn live_query_rejected_host_endpoints_issue_zero_requests_without_fallback() {
    let temp = TempDir::new("live-rejected-endpoints");
    let mut bind_app = OfflineApp::new(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::empty_complete(),
    );
    bind_app.bind_bound(WALLET_A);

    let sleeper = RecordingSleeper::new();
    let sleeper_probe = sleeper.clone();
    let config = HostConfig::standard().with_cli_endpoint_candidates(
        Some("http://["),
        Some(RPC_ENDPOINT),
        Some("http://["),
        Some(PORTFOLIO_BASE),
        Some("http://["),
        Some(METRICS_BASE),
    );
    let rpc_transport =
        ScriptedRpcTransport::new(|_| panic!("rejected RPC endpoint must issue zero requests"));
    let portfolio_transport =
        ScriptedTransport::new(|_| panic!("rejected portfolio endpoint must issue zero requests"));
    let metrics_transport = ScriptedMetricsTransport::new(|_| {
        panic!("rejected metrics endpoint must issue zero requests")
    });
    let (outcome, _) = run_live_query(
        &temp.path,
        default_scope(),
        &config,
        rpc_transport,
        portfolio_transport,
        metrics_transport,
        sleeper,
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.expect("rejected endpoint report");
    assert_eq!(report.status, Completeness::Error);
    assert!(!report.proven_empty_scope);
    assert!(has_issue(&report, IssueCode::SourceFailed));
    assert!(sleeper_probe.sleeps().is_empty());
}

const PORTFOLIO_BASE: &str = "https://portfolio.recorded.test";
const METRICS_BASE: &str = "https://metrics.recorded.test/v1";

fn live_query_plan() -> QueryPlan {
    QueryPlan::all_sections(AccountId::new(KLEND_PROGRAM_ID))
}

fn empty_program_accounts_rpc() -> ScriptedRpcTransport {
    ScriptedRpcTransport::new(|request| {
        if request.body.contains(r#""method":"getProgramAccounts""#) {
            Ok(RpcHttpResponse {
                status: 200,
                body: r#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":1000},"value":[]}}"#
                    .to_string(),
            })
        } else {
            panic!("unexpected RPC request body: {}", request.body)
        }
    })
}

#[test]
fn live_sources_replay_recorded_portfolio_and_metrics_json_offline() {
    let temp = TempDir::new("live-portfolio-metrics");
    let mut bind_app = OfflineApp::new(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::empty_complete(),
    );
    bind_app.bind_bound(WALLET_A);

    let multiply_array = format!(
        r#"[{{"obligation":"{OBLIGATION_A1}","market":"{MARKET_1}","netValue":"500","ltv":"0.25"}}]"#
    );
    let sections: Vec<(&str, String)> = PortfolioSection::ALL
        .iter()
        .map(|section| (section.as_str(), portfolio_section_status(true, 1003, "")))
        .collect();
    let arrays: Vec<(&str, &str)> = PortfolioSection::ALL
        .iter()
        .map(|section| {
            if *section == PortfolioSection::Multiply {
                (section.as_str(), multiply_array.as_str())
            } else {
                (section.as_str(), "[]")
            }
        })
        .collect();
    let portfolio_body = portfolio_response(&sections, &arrays);
    let portfolio_transport =
        ScriptedTransport::new(move |_| Ok(HttpResponse::ok(portfolio_body.clone())));
    let expected_metrics_url =
        format!("{METRICS_BASE}/v2/kamino-market/{MARKET_1}/obligations/{OBLIGATION_A1}/pnl");
    let metrics_transport = ScriptedMetricsTransport::new({
        let expected_metrics_url = expected_metrics_url.clone();
        move |request| {
            assert_eq!(request.url, expected_metrics_url);
            Ok(MetricsHttpResponse::ok(
                r#"{"sol":"5.4774819375123794994","usd":"-125.50","invested":{"usd":"580.9806318544943832","sol":"7.6052393825586122606"},"accountingVersion":2,"status":"complete","reasons":[]}"#,
            ))
        }
    });
    let rpc_transport = empty_program_accounts_rpc();
    let config = HostConfig::standard()
        .with_rpc_url(RPC_ENDPOINT)
        .with_portfolio_url(PORTFOLIO_BASE)
        .with_metrics_url(METRICS_BASE)
        .with_query_plan(live_query_plan());
    let (outcome, _) = run_live_query(
        &temp.path,
        default_scope(),
        &config,
        rpc_transport.clone(),
        portfolio_transport.clone(),
        metrics_transport.clone(),
        RecordingSleeper::new(),
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.expect("live query report");
    assert_eq!(report.status, Completeness::Complete);
    assert!(!has_issue(&report, IssueCode::PendingVerification));

    let portfolio_value = field_observation(&report, "multiply.net_value");
    assert_eq!(
        portfolio_value.value,
        ObservationValue::Decimal(ExactDecimal::parse("500").unwrap())
    );
    assert_eq!(portfolio_value.source.origin, SourceOrigin::PortfolioApi);
    let metric = field_observation(&report, "multiply.pnl");
    assert_eq!(
        metric.value,
        ObservationValue::Decimal(ExactDecimal::parse("-125.50").unwrap())
    );
    assert_eq!(metric.source.origin, SourceOrigin::MetricsApi);
    assert_eq!(metric.source.locator, expected_metrics_url);
    assert_eq!(metric.slot, None);
    assert_eq!(metric.data_time, None);
    assert_eq!(portfolio_transport.call_count(), 1);
    assert_eq!(
        portfolio_transport.state.borrow().calls.as_slice(),
        &[format!("{PORTFOLIO_BASE}/portfolio/{WALLET_A}")]
    );
    let metric_requests = metrics_transport.requests();
    assert_eq!(metric_requests.len(), 1);
    assert_eq!(metric_requests[0].url, expected_metrics_url);
    assert_eq!(rpc_transport.requests().len(), 1);
}

#[test]
fn live_query_without_override_uses_default_mainnet_metrics_base() {
    let temp = TempDir::new("live-default-metrics");
    let mut bind_app = OfflineApp::new(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::empty_complete(),
    );
    bind_app.bind_bound(WALLET_A);

    let multiply_array = format!(
        r#"[{{"obligation":"{OBLIGATION_A1}","market":"{MARKET_1}","netValue":"500","ltv":"0.25"}}]"#
    );
    let sections: Vec<(&str, String)> = PortfolioSection::ALL
        .iter()
        .map(|section| (section.as_str(), portfolio_section_status(true, 1003, "")))
        .collect();
    let arrays: Vec<(&str, &str)> = PortfolioSection::ALL
        .iter()
        .map(|section| {
            if *section == PortfolioSection::Multiply {
                (section.as_str(), multiply_array.as_str())
            } else {
                (section.as_str(), "[]")
            }
        })
        .collect();
    let portfolio_body = portfolio_response(&sections, &arrays);
    let portfolio_transport =
        ScriptedTransport::new(move |_| Ok(HttpResponse::ok(portfolio_body.clone())));
    let expected_metrics_url = format!(
        "https://api.kamino.finance/v2/kamino-market/{MARKET_1}/obligations/{OBLIGATION_A1}/pnl"
    );
    let metrics_transport = ScriptedMetricsTransport::new({
        let expected_metrics_url = expected_metrics_url.clone();
        move |request| {
            assert_eq!(request.url, expected_metrics_url);
            Ok(MetricsHttpResponse::ok(
                r#"{"sol":"5.4774819375123794994","usd":"-125.50","invested":{"usd":"580.9806318544943832","sol":"7.6052393825586122606"},"accountingVersion":2,"status":"complete","reasons":[]}"#,
            ))
        }
    });
    let config = HostConfig::standard()
        .with_rpc_url(RPC_ENDPOINT)
        .with_portfolio_url(PORTFOLIO_BASE);
    let (outcome, _) = run_live_query(
        &temp.path,
        default_scope(),
        &config,
        empty_program_accounts_rpc(),
        portfolio_transport.clone(),
        metrics_transport.clone(),
        RecordingSleeper::new(),
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.expect("default metrics query report");
    assert_eq!(report.status, Completeness::Complete);
    assert!(!has_issue(&report, IssueCode::PendingVerification));
    let metric = field_observation(&report, "multiply.pnl");
    assert_eq!(
        metric.value,
        ObservationValue::Decimal(ExactDecimal::parse("-125.50").unwrap())
    );
    assert_eq!(metric.source.locator, expected_metrics_url);
    let metric_requests = metrics_transport.requests();
    assert_eq!(metric_requests.len(), 1);
    assert_eq!(metric_requests[0].url, expected_metrics_url);
}

#[test]
fn live_sources_keep_http_failures_as_gaps_and_never_claim_empty() {
    let temp = TempDir::new("live-portfolio-failure");
    let mut bind_app = OfflineApp::new(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::empty_complete(),
    );
    bind_app.bind_bound(WALLET_A);

    // Portfolio 429 rate limit: all sections fail as gaps, never empty complete.
    let limited_portfolio = ScriptedTransport::new(|_| Ok(HttpResponse::new(429, "")));
    let metrics_transport = ScriptedMetricsTransport::new(|_| {
        panic!("no metrics field should be requested when no position was found")
    });
    let config = HostConfig::standard()
        .with_rpc_url(RPC_ENDPOINT)
        .with_portfolio_url(PORTFOLIO_BASE)
        .with_metrics_url(METRICS_BASE)
        .with_query_plan(live_query_plan());
    let (outcome, _) = run_live_query(
        &temp.path,
        default_scope(),
        &config,
        empty_program_accounts_rpc(),
        limited_portfolio.clone(),
        metrics_transport,
        RecordingSleeper::new(),
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.expect("rate limit report");
    assert_eq!(report.status, Completeness::Error);
    assert!(!report.proven_empty_scope);
    assert!(has_issue(&report, IssueCode::LimitReached));
    assert_eq!(limited_portfolio.call_count(), 1);

    // Portfolio success plus metrics timeout: known portfolio facts survive and
    // the metrics gap keeps the report partial with a retryable timeout issue.
    let temp = TempDir::new("live-metrics-timeout");
    let mut bind_app = OfflineApp::new(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::empty_complete(),
    );
    bind_app.bind_bound(WALLET_A);
    let multiply_array = format!(
        r#"[{{"obligation":"{OBLIGATION_A1}","market":"{MARKET_1}","netValue":"500","ltv":"0.25"}}]"#
    );
    let sections: Vec<(&str, String)> = PortfolioSection::ALL
        .iter()
        .map(|section| (section.as_str(), portfolio_section_status(true, 1003, "")))
        .collect();
    let arrays: Vec<(&str, &str)> = PortfolioSection::ALL
        .iter()
        .map(|section| {
            if *section == PortfolioSection::Multiply {
                (section.as_str(), multiply_array.as_str())
            } else {
                (section.as_str(), "[]")
            }
        })
        .collect();
    let portfolio_body = portfolio_response(&sections, &arrays);
    let portfolio_transport =
        ScriptedTransport::new(move |_| Ok(HttpResponse::ok(portfolio_body.clone())));
    let timeout_metrics = ScriptedMetricsTransport::new(|_| Err(MetricsTransportError::Timeout));
    let (outcome, _) = run_live_query(
        &temp.path,
        default_scope(),
        &config,
        empty_program_accounts_rpc(),
        portfolio_transport,
        timeout_metrics.clone(),
        RecordingSleeper::new(),
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.expect("metrics timeout report");
    assert_eq!(report.status, Completeness::Partial);
    assert!(!report.proven_empty_scope);
    assert!(has_issue(&report, IssueCode::Timeout));
    assert_eq!(
        field_observation(&report, "multiply.net_value").value,
        ObservationValue::Decimal(ExactDecimal::parse("500").unwrap())
    );
    assert_eq!(timeout_metrics.requests().len(), 1);
}

// ---------------------------------------------------------------------------
// PR5 / T14: real field projection, eight groups, KLend dedup/conflict and
// source provenance through the live host assembly (offline replay only).
// ---------------------------------------------------------------------------

const REAL_CONTRACT_WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const REAL_CONTRACT_OBLIGATION_1: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const REAL_CONTRACT_OBLIGATION_2: &str = "2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw";
const REAL_CONTRACT_MARKET_1: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const REAL_CONTRACT_MARKET_2: &str = "Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk";
const REAL_CONTRACT_RESERVE_1: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";
const REAL_CONTRACT_RESERVE_2: &str = "5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR";
const REAL_CONTRACT_USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const REAL_CONTRACT_VAULT: &str = "HDsayqAsDWy3QvANGqh2yNraqcD8Fnjgh73Mhb3WRS5E";
const REAL_CONTRACT_STRATEGY: &str = "3VXtabCgrd3RYuHa6HisufMfiE4aUk84Hu5quDFhqECD";

fn real_contract_klend_rpc() -> ScriptedRpcTransport {
    let reserve_slot = 483_058_428u64;
    let obligation_1 = ObligationSpec {
        address: REAL_CONTRACT_OBLIGATION_1.to_string(),
        market: REAL_CONTRACT_MARKET_1.to_string(),
        owner: REAL_CONTRACT_WALLET.to_string(),
        deposits: vec![DepositSpec {
            reserve: REAL_CONTRACT_RESERVE_1.to_string(),
            certificate_atoms: decimal_to_atoms("1326.112059", 6),
        }],
        borrows: Vec::new(),
        slot: 477_622_556,
        timestamp: 1_760_000_000,
    };
    let obligation_2 = ObligationSpec {
        address: REAL_CONTRACT_OBLIGATION_2.to_string(),
        market: REAL_CONTRACT_MARKET_2.to_string(),
        owner: REAL_CONTRACT_WALLET.to_string(),
        deposits: vec![DepositSpec {
            reserve: REAL_CONTRACT_RESERVE_2.to_string(),
            certificate_atoms: decimal_to_atoms("1080.510041", 6),
        }],
        borrows: Vec::new(),
        slot: 471_859_185,
        timestamp: 1_760_000_000,
    };
    let mut reserve_1 = ReserveSpec::simple(
        REAL_CONTRACT_RESERVE_1,
        REAL_CONTRACT_MARKET_1,
        REAL_CONTRACT_USDC_MINT,
        6,
        reserve_slot,
    );
    reserve_1.available_atoms = decimal_to_atoms("1326.112059", 6);
    reserve_1.collateral_supply = reserve_1.available_atoms;
    reserve_1.timestamp = 1_766_000_000;
    let mut reserve_2 = ReserveSpec::simple(
        REAL_CONTRACT_RESERVE_2,
        REAL_CONTRACT_MARKET_2,
        REAL_CONTRACT_USDC_MINT,
        6,
        reserve_slot,
    );
    reserve_2.available_atoms = decimal_to_atoms("1080.510041", 6);
    reserve_2.collateral_supply = reserve_2.available_atoms;
    reserve_2.timestamp = 1_766_000_000;

    let obligation_1_raw = obligation_1.raw();
    let obligation_2_raw = obligation_2.raw();
    let reserve_1_raw = reserve_1.raw();
    let reserve_2_raw = reserve_2.raw();
    let program_accounts_json = format!(
        r#"{{"jsonrpc":"2.0","id":1,"result":{{"context":{{"slot":{reserve_slot}}},"value":[{{"pubkey":"{}","account":{}}},{{"pubkey":"{}","account":{}}}]}}}}"#,
        obligation_1_raw.address.as_str(),
        rpc_account_object(&obligation_1_raw),
        obligation_2_raw.address.as_str(),
        rpc_account_object(&obligation_2_raw),
    );
    let account_info_1 = format!(
        r#"{{"jsonrpc":"2.0","id":1,"result":{{"context":{{"slot":{reserve_slot}}},"value":{}}}}}"#,
        rpc_account_object(&reserve_1_raw)
    );
    let account_info_2 = format!(
        r#"{{"jsonrpc":"2.0","id":1,"result":{{"context":{{"slot":{reserve_slot}}},"value":{}}}}}"#,
        rpc_account_object(&reserve_2_raw)
    );
    ScriptedRpcTransport::new(move |request| {
        if request.body.contains(r#""method":"getProgramAccounts""#) {
            Ok(RpcHttpResponse {
                status: 200,
                body: program_accounts_json.clone(),
            })
        } else if request.body.contains(REAL_CONTRACT_RESERVE_1) {
            Ok(RpcHttpResponse {
                status: 200,
                body: account_info_1.clone(),
            })
        } else if request.body.contains(REAL_CONTRACT_RESERVE_2) {
            Ok(RpcHttpResponse {
                status: 200,
                body: account_info_2.clone(),
            })
        } else {
            panic!("unexpected RPC request body: {}", request.body);
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn run_live_query_mode_with_id(
    root: &Path,
    scope: Scope,
    config: &HostConfig,
    rpc_transport: ScriptedRpcTransport,
    portfolio_transport: ScriptedTransport,
    metrics_transport: ScriptedMetricsTransport,
    sleeper: RecordingSleeper,
    mode: OutputMode,
    request_id: &str,
) -> (HostOutcome, TestIo) {
    let store = LocalStore::new(root);
    let mut tasks = RealTaskRunner::live_with_sources(
        store,
        config,
        Box::new(rpc_transport),
        Box::new(portfolio_transport),
        Box::new(metrics_transport),
        Box::new(sleeper),
    );
    let clock = FixedClock::new(Timestamp::from_millis(NOW));
    let mut io = TestIo::new();
    let request = HostRequest {
        request_id: RequestId(request_id.to_string()),
        scope,
        command: HostCommand::Query,
        mode,
    };
    let outcome = {
        let mut host = Host::new(&mut tasks, &clock, &mut io, config.clone());
        host.run(request)
    };
    (outcome, io)
}

#[test]
fn real_portfolio_contract_reconciles_with_klend_slot_mismatch_and_metrics_pnl() {
    let temp = TempDir::new("pr5-real-contract");
    let mut bind_app = OfflineApp::new(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::empty_complete(),
    );
    bind_app.bind_bound(REAL_CONTRACT_WALLET);

    let body = fixture_text("contracts/portfolio-wallet-2026-12-18.json");
    let expected_portfolio_url =
        format!("https://api.kamino.finance/portfolio/{REAL_CONTRACT_WALLET}");
    let portfolio_transport = ScriptedTransport::new({
        let expected = expected_portfolio_url.clone();
        move |request| {
            assert_eq!(request.url, expected);
            Ok(HttpResponse::ok(body.clone()))
        }
    });
    let obligation_pnl_fixture = fixture_text("contracts/metrics-obligation-pnl-2026-12-18.json");
    let metrics_transport = ScriptedMetricsTransport::new({
        let fixture = obligation_pnl_fixture.clone();
        move |request| {
            assert!(
                request.url.contains("/v2/kamino-market/")
                    && request.url.contains("/obligations/")
                    && request.url.ends_with("/pnl"),
                "unexpected metrics url {}",
                request.url
            );
            Ok(MetricsHttpResponse::ok(fixture.clone()))
        }
    });
    let mut plan = QueryPlan::all_sections(AccountId::new(KLEND_PROGRAM_ID));
    plan.required_fields.insert(
        EquityKind::Lending,
        vec![RequiredField {
            field: FieldId::new("multiply.pnl"),
            pricing: PricingBasis {
                currency: Currency::Usd,
                period: ObservationPeriod::SinceInception,
            },
        }],
    );
    let config = HostConfig::standard()
        .with_rpc_url(RPC_ENDPOINT)
        .with_query_plan(plan);

    let (json_outcome, _) = run_live_query_mode_with_id(
        &temp.path,
        default_scope(),
        &config,
        real_contract_klend_rpc(),
        portfolio_transport.clone(),
        metrics_transport.clone(),
        RecordingSleeper::new(),
        OutputMode::Json,
        "req-pr5-real",
    );
    assert_eq!(json_outcome.status, HostStatus::Reported);
    let json_report = json_outcome.report.expect("real contract query report");
    assert_eq!(
        json_report.positions.len(),
        2,
        "two obligations, no duplicates"
    );
    let obligations: BTreeSet<String> = json_report
        .positions
        .iter()
        .filter_map(|record| record_obligation(record).map(str::to_string))
        .collect();
    assert_eq!(
        obligations,
        BTreeSet::from([
            REAL_CONTRACT_OBLIGATION_1.to_string(),
            REAL_CONTRACT_OBLIGATION_2.to_string(),
        ])
    );
    assert!(json_report.positions.iter().all(|record| {
        record.group == PageGroup::Borrowing
            && record.key.kind == EquityKind::Lending
            && record
                .observations
                .iter()
                .all(|observation| map_field(&observation.field).is_some())
    }));

    let record_1 = json_report
        .positions
        .iter()
        .find(|record| record_obligation(record) == Some(REAL_CONTRACT_OBLIGATION_1))
        .unwrap();
    let find_decimal = |record: &PositionRecord, field: &str, value: &str| {
        record.observations.iter().any(|observation| {
            observation.field.as_str() == field
                && observation.value
                    == ObservationValue::Decimal(ExactDecimal::parse(value).unwrap())
        })
    };
    assert!(find_decimal(
        record_1,
        "borrowing.net_value",
        "737.60939324302273186"
    ));
    assert!(find_decimal(
        record_1,
        "borrowing.ltv",
        "0.51022263998174182702"
    ));
    assert!(find_decimal(
        record_1,
        "borrowing.applicable_yield",
        "0.063975835534544707253"
    ));
    assert!(find_decimal(
        record_1,
        "multiply.pnl",
        "152.73311112951129319"
    ));
    let quantity_units: BTreeSet<u8> = record_1
        .observations
        .iter()
        .filter(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
        .filter_map(|observation| match observation.unit {
            Unit::TokenAmount(decimals) => Some(decimals),
            _ => None,
        })
        .collect();
    assert_eq!(
        quantity_units,
        BTreeSet::from([6u8]),
        "Portfolio and KLend USDC quantity observations both use mint decimals 6"
    );
    assert!(record_1.observations.iter().any(|observation| {
        observation.field.as_str() == "borrowing.deposit_quantity"
            && observation.source.origin == SourceOrigin::KlendProgram
            && observation.slot == Some(Slot(483_058_428))
            && observation.unit == Unit::TokenAmount(6)
            && observation.value
                == ObservationValue::Decimal(ExactDecimal::parse("1326.112059").unwrap())
    }));
    assert!(record_1.observations.iter().any(|observation| {
        observation.field.as_str() == "borrowing.deposit_quantity"
            && observation.source.origin == SourceOrigin::PortfolioApi
            && observation.unit == Unit::TokenAmount(6)
            && observation.value
                == ObservationValue::Decimal(ExactDecimal::parse("1326.1120594980909914").unwrap())
    }));
    assert!(record_1.observations.iter().any(|observation| {
        observation.field.as_str() == "multiply.pnl"
            && observation.source.origin == SourceOrigin::MetricsApi
    }));
    assert!(has_issue(&json_report, IssueCode::ConflictingObservation));
    assert!(!has_issue(&json_report, IssueCode::ContractViolation));
    assert!(!has_issue(&json_report, IssueCode::UnmappedField));

    let record_2 = json_report
        .positions
        .iter()
        .find(|record| record_obligation(record) == Some(REAL_CONTRACT_OBLIGATION_2))
        .unwrap();
    assert!(find_decimal(
        record_2,
        "borrowing.net_value",
        "1080.2990506048607736"
    ));
    assert!(record_2.observations.iter().any(|observation| {
        observation.field.as_str() == "borrowing.deposit_quantity"
            && observation.source.origin == SourceOrigin::KlendProgram
            && observation.slot == Some(Slot(483_058_428))
            && observation.unit == Unit::TokenAmount(6)
            && observation.value
                == ObservationValue::Decimal(ExactDecimal::parse("1080.510041").unwrap())
    }));
    assert!(record_2.observations.iter().any(|observation| {
        observation.field.as_str() == "borrowing.deposit_quantity"
            && observation.source.origin == SourceOrigin::PortfolioApi
            && observation.unit == Unit::TokenAmount(6)
            && observation.value
                == ObservationValue::Decimal(ExactDecimal::parse("1080.5100418007232008").unwrap())
    }));
    let account_slots: BTreeSet<u64> = json_report
        .coverage
        .accounts
        .iter()
        .filter_map(|account| account.slot.map(Slot::get))
        .collect();
    assert_eq!(
        account_slots,
        BTreeSet::from([477_622_556u64, 471_859_185u64]),
        "PR3 slot mismatch keeps obligation slots on account evidence"
    );

    let metrics_urls: Vec<String> = metrics_transport
        .requests()
        .into_iter()
        .map(|request| request.url)
        .collect();
    assert!(metrics_urls.iter().any(|url| {
        url
            == &format!(
                "https://api.kamino.finance/v2/kamino-market/{REAL_CONTRACT_MARKET_1}/obligations/{REAL_CONTRACT_OBLIGATION_1}/pnl"
            )
    }));

    let portfolio_calls = portfolio_transport.state.borrow().calls.clone();
    assert_eq!(portfolio_calls, vec![expected_portfolio_url]);

    let (text_outcome, text_io) = run_live_query_mode_with_id(
        &temp.path,
        default_scope(),
        &config,
        real_contract_klend_rpc(),
        portfolio_transport,
        metrics_transport,
        RecordingSleeper::new(),
        OutputMode::Text,
        "req-pr5-real",
    );
    let text_report = text_outcome.report.expect("real contract text report");
    assert_eq!(
        text_report, json_report,
        "text and JSON project the same sealed report semantics"
    );
    let text = text_io.outputs.last().expect("text output").content.clone();
    for expected in [
        "Position [borrowing]",
        REAL_CONTRACT_OBLIGATION_1,
        REAL_CONTRACT_OBLIGATION_2,
        "field=borrowing.net_value value=737.60939324302273186 USD",
        "field=borrowing.ltv value=51.022263998174182702% unit=ratio",
        "field=borrowing.applicable_yield value=6.3975835534544707253% unit=ratio",
        "field=multiply.pnl value=152.73311112951129319 USD",
        "field=borrowing.deposit_quantity value=1326.1120594980909914",
        "field=borrowing.deposit_quantity value=1080.5100418007232008",
        "sources=",
        "conflicting_observation",
    ] {
        assert!(
            text.contains(expected),
            "text output missing {expected:?}\n{text}"
        );
    }
    assert!(!text.contains("no positions found"));
}

#[test]
fn all_eight_groups_and_supplemental_project_with_real_metrics_fixtures() {
    let temp = TempDir::new("pr5-all-groups");
    let mut bind_app = OfflineApp::new(
        &temp.path,
        ScriptedTransport::empty_all(1000),
        ScriptedKlend::empty_complete(),
    );
    bind_app.bind_bound(REAL_CONTRACT_WALLET);

    let mut body = fixture_text("public-deidentified-sample.json");
    body = body
        .replace(
            "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq",
            REAL_CONTRACT_MARKET_1,
        )
        .replace(
            "jwV7SyvqCSrVcKibYvurCCWr7DUmT7yRYPmY9QwvrGo",
            REAL_CONTRACT_OBLIGATION_1,
        )
        .replace(
            "32AnP5jEbw4UBM8MyKEHSbTzhtXr3xPrRBgiKbFGjFUo",
            REAL_CONTRACT_VAULT,
        )
        .replace(
            "365C2aTKVmZBb3FLUpVjLXDDxu6ckuVm13zbpnZGT499",
            REAL_CONTRACT_STRATEGY,
        );
    let portfolio_transport = ScriptedTransport::new(move |_| Ok(HttpResponse::ok(body.clone())));
    let obligation_fixture = fixture_text("contracts/metrics-obligation-pnl-2026-12-18.json");
    let vault_metrics_fixture = fixture_text("contracts/metrics-vault-metrics-2026-12-18.json");
    let vault_pnl_fixture = fixture_text("contracts/metrics-vault-pnl-2026-12-18.json");
    let liquidity_pnl_fixture = fixture_text("contracts/metrics-liquidity-pnl-2026-12-18.json");
    let strategy_metrics_fixture =
        fixture_text("contracts/metrics-strategy-metrics-2026-12-18.json");
    let metrics_transport = ScriptedMetricsTransport::new(move |request| {
        let url = request.url.as_str();
        let body = if url.contains("/v2/kamino-market/") && url.ends_with("/pnl") {
            &obligation_fixture
        } else if url.contains("/kvaults/users/") && url.ends_with("/pnl") {
            &vault_pnl_fixture
        } else if url.contains("/kvaults/vaults/") && url.ends_with("/metrics") {
            &vault_metrics_fixture
        } else if url.contains("/v2/strategies/") && url.ends_with("/pnl?env=mainnet-beta") {
            &liquidity_pnl_fixture
        } else if url.contains("/strategies/") && url.ends_with("/metrics?env=mainnet-beta") {
            &strategy_metrics_fixture
        } else {
            panic!("unexpected metrics url {url}");
        };
        Ok(MetricsHttpResponse::ok(body.clone()))
    });
    let config = HostConfig::standard().with_rpc_url(RPC_ENDPOINT);
    let (outcome, io) = run_live_query_mode_with_id(
        &temp.path,
        default_scope(),
        &config,
        empty_program_accounts_rpc(),
        portfolio_transport,
        metrics_transport.clone(),
        RecordingSleeper::new(),
        OutputMode::Json,
        "req-pr5-all-groups",
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.expect("all-groups report");
    let groups: BTreeSet<PageGroup> = report.groups.iter().map(|group| group.group).collect();
    assert_eq!(
        groups,
        BTreeSet::from([
            PageGroup::Borrowing,
            PageGroup::Multiply,
            PageGroup::Leverage,
            PageGroup::Earn,
            PageGroup::PrivateCredit,
            PageGroup::Liquidity,
            PageGroup::Staking,
            PageGroup::WithdrawTickets,
            PageGroup::Supplemental,
        ])
    );
    let keys: BTreeSet<String> = report
        .positions
        .iter()
        .map(|record| format!("{:?}", record.key))
        .collect();
    assert_eq!(keys.len(), report.positions.len(), "no duplicate positions");
    assert!(report.positions.iter().all(|record| {
        record
            .observations
            .iter()
            .all(|observation| map_field(&observation.field).is_some())
    }));

    let values_for = |field: &str| -> Vec<ObservationValue> {
        let values: Vec<ObservationValue> = report
            .positions
            .iter()
            .flat_map(|record| record.observations.iter())
            .filter(|observation| observation.field.as_str() == field)
            .map(|observation| observation.value.clone())
            .collect();
        assert!(!values.is_empty(), "missing field {field}");
        values
    };
    let contains_decimal = |field: &str, value: &str| {
        values_for(field).contains(&ObservationValue::Decimal(
            ExactDecimal::parse(value).unwrap(),
        ))
    };
    assert!(contains_decimal("multiply.pnl", "152.73311112951129319"));
    assert!(contains_decimal("earn.pnl_usd", "0"));
    assert!(contains_decimal("earn.apy", "0.035256142639481514"));
    assert!(contains_decimal("liquidity.strategy_pnl", "0"));
    assert!(contains_decimal("liquidity.rewards_apy", "0"));
    assert!(
        values_for("liquidity.yield_rate")
            .contains(&ObservationValue::Missing(MissingReason::FieldAbsent)),
        "absent real contract field is preserved as missing, never zero"
    );
    assert!(
        values_for("multiply.pnl")
            .contains(&ObservationValue::Missing(MissingReason::TruncatedHistory)),
        "Portfolio truncated status stays preserved alongside metrics evidence"
    );
    assert!(has_issue(&report, IssueCode::PendingVerification));
    assert!(!has_issue(&report, IssueCode::ConflictingObservation));
    assert!(!has_issue(&report, IssueCode::ContractViolation));
    assert!(!io.outputs.is_empty());

    let urls: BTreeSet<String> = metrics_transport
        .requests()
        .into_iter()
        .map(|request| request.url)
        .collect();
    assert!(urls.contains(&format!(
        "https://api.kamino.finance/v2/kamino-market/{REAL_CONTRACT_MARKET_1}/obligations/{REAL_CONTRACT_OBLIGATION_1}/pnl"
    )));
    assert!(urls.contains(&format!(
        "https://api.kamino.finance/kvaults/users/{REAL_CONTRACT_WALLET}/vaults/{REAL_CONTRACT_VAULT}/pnl"
    )));
    assert!(urls.contains(&format!(
        "https://api.kamino.finance/kvaults/vaults/{REAL_CONTRACT_VAULT}/metrics"
    )));
    assert!(urls.contains(&format!(
        "https://api.kamino.finance/v2/strategies/{REAL_CONTRACT_STRATEGY}/shareholders/{REAL_CONTRACT_WALLET}/pnl?env=mainnet-beta"
    )));
    assert!(urls.contains(&format!(
        "https://api.kamino.finance/strategies/{REAL_CONTRACT_STRATEGY}/metrics?env=mainnet-beta"
    )));
}
