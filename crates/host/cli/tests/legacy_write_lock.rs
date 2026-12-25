//! T01 legacy write lock: old write commands refuse before any signer read,
//! confirmation prompt, account read or RPC dispatch, with zero signatures and
//! zero submissions. All transports are offline doubles.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::net::TcpListener;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use kamino_agent_component_positions_query::query_task::{
    QueryReply, QueryTaskInput, QueryTaskOutcome,
};
use kamino_agent_component_task_contract::contracts::*;
use kamino_agent_component_wallet_binding::binding_task::{BindingTaskInput, BindingTaskOutcome};
use kamino_agent_data::contracts::*;
use kamino_agent_data::shapes::*;
use kamino_agent_data::signer::{SignedMessage, SignerIdentity, SignerProvider, SignerState};
use kamino_agent_data::write::*;
use kamino_agent_host::{
    FixedClock, Host, HostConfig, HostIo, HostSleeper, HostStatus, HostTasks, RealTaskRunner,
    WriteHostOutcome, WriteHostRequest,
};
use kamino_agent_plugin_klend::{
    AccountResponse, AccountScanQuery, DepositPlanRequest, KlendAccountSource,
    ObligationDiscoveryRequest, ObligationTargetRequest, ReserveTargetRequest, ScanPage,
    WithdrawPlanRequest,
};
use kamino_agent_plugin_metrics::MetricTable;
use kamino_agent_plugin_portfolio::{
    HttpRequest, HttpResponse, HttpTransport, PortfolioConfig, TransportError,
};
use kamino_agent_plugin_solana_tx::{AssembleRequest, CompileRequest};
use kamino_agent_plugin_store::LocalStore;
use kamino_agent_plugin_terminal::{TerminalIo, WriteConfirmationAnswer};
use kamino_agent_plugin_tx_submit::{
    Blockhash, RpcHttpRequest as SolRpcRequest, RpcHttpResponse as SolRpcResponse,
    RpcTransportError as SolTransportError, SendOutcome, SignatureStatus, SolanaRpcTransport,
};

const WALLET: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const RESERVE: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";

fn wallet() -> WalletAddress {
    WalletAddress::parse(WALLET).unwrap()
}

fn request(mode: OutputMode) -> WriteHostRequest {
    WriteHostRequest {
        request_id: RequestId("req-legacy-lock".to_string()),
        scope: Scope::new("default", Network::MainnetBeta),
        operation: WriteOperation::DepositCollateral,
        mode,
        wallet: Some(wallet()),
        market: AccountId::new(MARKET),
        obligation: None,
        reserve: AccountId::new(RESERVE),
        amount: AmountSpec::LiquidityBaseUnits(1_000_001),
        confirm_digest: None,
    }
}

struct SpyTasks {
    calls: Rc<RefCell<Vec<&'static str>>>,
}

impl SpyTasks {
    fn new(calls: Rc<RefCell<Vec<&'static str>>>) -> Self {
        Self { calls }
    }

    fn record(&mut self, name: &'static str) {
        self.calls.borrow_mut().push(name);
    }
}

impl HostTasks for SpyTasks {
    fn binding_task(
        &mut self,
        _task: TaskDescriptor,
        _input: BindingTaskInput,
    ) -> BindingTaskOutcome {
        self.record("binding_task");
        unreachable!("legacy write must not enter the binding task")
    }

    fn query_task(&mut self, _task: TaskDescriptor, _input: QueryTaskInput) -> QueryTaskOutcome {
        self.record("query_task");
        unreachable!("legacy write must not enter the query task")
    }

    fn query_task_intruder(&mut self, _task: TaskDescriptor, _reply: QueryReply) -> SafeError {
        self.record("query_task_intruder");
        SafeError::new(SafeErrorCode::ContractViolation, "unused")
    }

    fn validate_address(
        &mut self,
        _task: TaskDescriptor,
        _input: AddressCandidate,
    ) -> ProcessResult<WalletAddress> {
        self.record("validate_address");
        ProcessResult::Failed(SafeError::new(SafeErrorCode::ContractViolation, "unused"))
    }

    fn read_binding(&mut self, _task: TaskDescriptor, _input: Scope) -> ProcessResult<Binding> {
        self.record("read_binding");
        ProcessResult::Failed(SafeError::new(SafeErrorCode::ContractViolation, "unused"))
    }

    fn confirm_rebind(
        &mut self,
        _task: TaskDescriptor,
        _input: RebindConfirmation,
    ) -> ProcessResult<ConfirmationOutcome> {
        self.record("confirm_rebind");
        ProcessResult::Failed(SafeError::new(SafeErrorCode::ContractViolation, "unused"))
    }

    fn store_binding(
        &mut self,
        _task: TaskDescriptor,
        _input: ConditionalWriteProposal,
    ) -> StoreWriteResult {
        self.record("store_binding");
        unreachable!("legacy write must not write the binding store")
    }

    fn collect_portfolio(
        &mut self,
        _task: TaskDescriptor,
        _input: PortfolioReadRequest,
    ) -> ExternalEvidence {
        self.record("collect_portfolio");
        unreachable!("legacy write must not call portfolio RPC")
    }

    fn collect_klend(
        &mut self,
        _task: TaskDescriptor,
        _input: KlendReadRequest,
    ) -> ExternalEvidence {
        self.record("collect_klend");
        unreachable!("legacy write must not call klend RPC")
    }

    fn collect_metrics(
        &mut self,
        _task: TaskDescriptor,
        _input: MetricsReadRequest,
    ) -> ExternalEvidence {
        self.record("collect_metrics");
        unreachable!("legacy write must not call metrics RPC")
    }

    fn project_output(
        &mut self,
        _task: TaskDescriptor,
        input: OutputRequest,
    ) -> ProcessResult<RenderedOutput> {
        let _ = input;
        self.record("project_output");
        unreachable!("legacy write must not project a read-only output")
    }

    fn signer_identity(
        &mut self,
        _socket: &SignerSocketPath,
    ) -> Result<SignerIdentity, WriteErrorCode> {
        self.record("signer_identity");
        SignerIdentity::new(
            kamino_agent_data::signer::SIGNER_PROTOCOL_VERSION,
            kamino_agent_data::signer::SignatureScheme::Ed25519,
            SignerPublicKey::from_bytes(wallet().bytes()),
            vec![Network::MainnetBeta],
            SignerProvider::OpenSsl,
            SignerState::Unlocked,
        )
        .map_err(|_| WriteErrorCode::SignerUnavailable)
    }

    fn discover_klend_obligations(
        &mut self,
        _task: TaskDescriptor,
        _request: ObligationDiscoveryRequest,
    ) -> Result<ObligationResolution, WriteErrorCode> {
        self.record("discover_klend_obligations");
        Err(WriteErrorCode::ContractViolation)
    }

    fn read_reserve_target(
        &mut self,
        _task: TaskDescriptor,
        _request: ReserveTargetRequest,
    ) -> Result<ReserveSnapshot, WriteErrorCode> {
        self.record("read_reserve_target");
        Err(WriteErrorCode::ContractViolation)
    }

    fn read_obligation_target(
        &mut self,
        _task: TaskDescriptor,
        _request: ObligationTargetRequest,
    ) -> Result<ObligationSnapshot, WriteErrorCode> {
        self.record("read_obligation_target");
        Err(WriteErrorCode::ContractViolation)
    }

    fn read_rent_exemption(
        &mut self,
        _bytes: u32,
        _slot: Slot,
    ) -> Result<RentEstimate, WriteErrorCode> {
        self.record("read_rent_exemption");
        Err(WriteErrorCode::RentEstimateUnavailable)
    }

    fn read_wallet_balance(&mut self, _wallet: &WalletAddress) -> Option<u64> {
        self.record("read_wallet_balance");
        None
    }

    fn plan_klend_deposit(
        &mut self,
        _task: TaskDescriptor,
        _request: DepositPlanRequest,
    ) -> Result<TransactionPlan, WriteErrorCode> {
        self.record("plan_klend_deposit");
        Err(WriteErrorCode::ContractViolation)
    }

    fn plan_klend_withdraw(
        &mut self,
        _task: TaskDescriptor,
        _request: WithdrawPlanRequest,
    ) -> Result<TransactionPlan, WriteErrorCode> {
        self.record("plan_klend_withdraw");
        Err(WriteErrorCode::ContractViolation)
    }

    fn latest_blockhash(&mut self) -> Result<Blockhash, WriteErrorCode> {
        self.record("latest_blockhash");
        Err(WriteErrorCode::ContractViolation)
    }

    fn compile_transaction(
        &mut self,
        _task: TaskDescriptor,
        _request: CompileRequest,
    ) -> Result<(UnsignedMessage, MessageDigest), WriteErrorCode> {
        self.record("compile_transaction");
        Err(WriteErrorCode::ContractViolation)
    }

    fn simulate_transaction(
        &mut self,
        _task: TaskDescriptor,
        _message: &UnsignedMessage,
    ) -> Result<SimulationOutcome, WriteErrorCode> {
        self.record("simulate_transaction");
        Err(WriteErrorCode::SimulationFailed)
    }

    fn fee_for_message(&mut self, _message: &UnsignedMessage) -> Option<u64> {
        self.record("fee_for_message");
        None
    }

    fn sign_message(
        &mut self,
        _task: TaskDescriptor,
        _request_id: RequestId,
        _message: &UnsignedMessage,
        _context: &str,
        _expected_signer: &SignerPublicKey,
    ) -> Result<SignedMessage, WriteErrorCode> {
        self.record("sign_message");
        Err(WriteErrorCode::SignerUnavailable)
    }

    fn assemble_signed_transaction(
        &mut self,
        _request: AssembleRequest,
    ) -> Result<SignedTransaction, WriteErrorCode> {
        self.record("assemble_signed_transaction");
        Err(WriteErrorCode::SignerIdentityMismatch)
    }

    fn submit_transaction(
        &mut self,
        _task: TaskDescriptor,
        _signed: &SignedTransaction,
    ) -> Result<SendOutcome, WriteErrorCode> {
        self.record("submit_transaction");
        Err(WriteErrorCode::SubmitUnknown)
    }

    fn resend_transaction(
        &mut self,
        _signed: &SignedTransaction,
    ) -> Result<SendOutcome, WriteErrorCode> {
        self.record("resend_transaction");
        Err(WriteErrorCode::SubmitUnknown)
    }

    fn signature_status(
        &mut self,
        _task: TaskDescriptor,
        _signature: &SignatureBytes,
    ) -> Result<SignatureStatus, WriteErrorCode> {
        self.record("signature_status");
        Err(WriteErrorCode::SubmitUnknown)
    }

    fn block_height(&mut self) -> Result<u64, WriteErrorCode> {
        self.record("block_height");
        Err(WriteErrorCode::ContractViolation)
    }

    fn project_write_preview(
        &mut self,
        _task: TaskDescriptor,
        _preview: Preview,
        _mode: OutputMode,
    ) -> ProcessResult<RenderedOutput> {
        self.record("project_write_preview");
        ProcessResult::Failed(SafeError::new(SafeErrorCode::ContractViolation, "unused"))
    }

    fn project_write_report(
        &mut self,
        _task: TaskDescriptor,
        report: WriteReport,
        mode: OutputMode,
    ) -> ProcessResult<RenderedOutput> {
        assert_eq!(report.status(), WriteStatus::Refused);
        self.record("project_write_report");
        ProcessResult::Completed(RenderedOutput {
            mode,
            content: "legacy refused".to_string(),
        })
    }
}

struct SpyIo {
    calls: Rc<RefCell<Vec<&'static str>>>,
    outputs: Vec<RenderedOutput>,
}

impl SpyIo {
    fn new(calls: Rc<RefCell<Vec<&'static str>>>) -> Self {
        Self {
            calls,
            outputs: Vec::new(),
        }
    }
}

impl HostIo for SpyIo {
    fn read_address(&mut self) -> ProcessResult<AddressCandidate> {
        self.calls.borrow_mut().push("read_address");
        ProcessResult::Completed(AddressCandidate::from_input(WALLET.to_string()))
    }

    fn write_output(&mut self, rendered: &RenderedOutput) -> ProcessResult<()> {
        self.calls.borrow_mut().push("write_output");
        self.outputs.push(rendered.clone());
        ProcessResult::Completed(())
    }

    fn confirm_write(
        &mut self,
        _preview: &Preview,
        _mode: OutputMode,
    ) -> ProcessResult<WriteConfirmationAnswer> {
        self.calls.borrow_mut().push("confirm_write");
        ProcessResult::Completed(WriteConfirmationAnswer::Confirmed)
    }
}

struct ZeroSleeper;

impl HostSleeper for ZeroSleeper {
    fn sleep(&self, _duration: Duration) {}
}

fn locked_config() -> HostConfig {
    HostConfig::standard()
        .with_rpc_url("https://override.invalid/rpc")
        .with_portfolio_url("https://override.invalid/portfolio")
        .with_metrics_url("https://override.invalid/metrics")
        .with_signer_socket(SignerSocketPath::parse("/tmp/kamino-legacy-lock.sock").unwrap())
        .with_write_attempts(3, 2)
        .with_write_confirmation_ttl(Duration::from_secs(300))
}

fn run_spy(
    request: WriteHostRequest,
    config: HostConfig,
) -> (WriteHostOutcome, Vec<&'static str>, Vec<RenderedOutput>) {
    let calls = Rc::new(RefCell::new(Vec::new()));
    let mut tasks = SpyTasks::new(Rc::clone(&calls));
    let mut io = SpyIo::new(Rc::clone(&calls));
    let clock = FixedClock::new(Timestamp::from_millis(1_700_000_000_000));
    let mut host = Host::new_with_sleeper(&mut tasks, &clock, &mut io, config, &ZeroSleeper);
    let outcome = host.run_write(request);
    let recorded = calls.borrow().clone();
    (outcome, recorded, io.outputs)
}

#[test]
fn legacy_host_refuses_before_signer_confirmation_rpc_and_binding_calls() {
    let mut cases = Vec::new();
    cases.push((request(OutputMode::Json), false));
    cases.push((request(OutputMode::Text), true));
    let mut with_digest = request(OutputMode::Json);
    with_digest.confirm_digest = Some(ConfirmationDigest::from_bytes([0x44u8; 32]));
    cases.push((with_digest, false));
    let mut no_wallet = request(OutputMode::Json);
    no_wallet.wallet = None;
    cases.push((no_wallet, false));
    let mut withdraw = request(OutputMode::Text);
    withdraw.operation = WriteOperation::WithdrawCollateral;
    withdraw.amount = AmountSpec::AllCollateral;
    cases.push((withdraw, true));
    let mut other_network = request(OutputMode::Json);
    other_network.scope = Scope::new("default", Network::Devnet);
    cases.push((other_network, false));

    for (request, _tty) in cases {
        let expected_operation = request.operation;
        let (outcome, calls, outputs) = run_spy(request, locked_config());
        assert_eq!(outcome.status, HostStatus::Reported);
        assert!(outcome.preview.is_none(), "no preview may be fabricated");
        assert!(outcome.output_written);
        assert_eq!(outputs.len(), 1);
        assert_eq!(outcome.task_order, vec![TaskKind::ProjectWriteOutput]);
        assert_eq!(
            calls,
            vec!["project_write_report", "write_output"],
            "no signer, confirmation, binding, account or RPC call is allowed"
        );
        let report = outcome.report.expect("refused report");
        assert_eq!(report.status(), WriteStatus::Refused);
        assert_eq!(report.operation(), expected_operation);
        assert_eq!(
            report.error_code(),
            Some(WriteErrorCode::UnsupportedOperation)
        );
        assert!(report.signature().is_none());
        assert!(report.slot().is_none());
        assert!(report.confirmed_at().is_none());
        assert!(report.preview_digest().is_none());
        assert_eq!(
            outcome.acquired_resources,
            vec!["write-task", "output-task"],
            "legacy path only acquires its lifecycle and output resource"
        );
        assert_eq!(
            outcome.released_resources,
            vec!["output-task", "write-task"],
            "every legacy resource is released"
        );
    }
}

// ------------------------- direct RealTaskRunner + URL override lock -------------------------

struct TempRoot {
    path: PathBuf,
}

impl TempRoot {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "kamino-legacy-lock-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct DummyPortfolio;
impl HttpTransport for DummyPortfolio {
    fn send(&self, _request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        Err(TransportError::ConnectionFailed)
    }
}

struct CountingSource {
    calls: Rc<RefCell<Vec<&'static str>>>,
}
impl KlendAccountSource for CountingSource {
    fn scan_program_accounts(&mut self, _query: &AccountScanQuery) -> ScanPage {
        self.calls.borrow_mut().push("scan_program_accounts");
        ScanPage::Failed {
            reason: StopReason::SourceFailed,
            context_slot: None,
        }
    }
    fn get_account(&mut self, _address: &AccountId) -> AccountResponse {
        self.calls.borrow_mut().push("get_account");
        AccountResponse::NotFound { context_slot: None }
    }
}

struct DummyTerminal;
impl TerminalIo for DummyTerminal {
    fn write_prompt(&mut self, _prompt: &str) -> Result<(), SafeError> {
        Ok(())
    }
    fn read_line(&mut self) -> Result<Option<String>, SafeError> {
        Ok(None)
    }
    fn write_output(&mut self, _content: &str) -> Result<(), SafeError> {
        Ok(())
    }
}

struct CountingRpc {
    calls: Rc<RefCell<Vec<String>>>,
}
impl SolanaRpcTransport for CountingRpc {
    fn post(&self, request: &SolRpcRequest) -> Result<SolRpcResponse, SolTransportError> {
        self.calls.borrow_mut().push(request.body.clone());
        Err(SolTransportError::ConnectionFailed)
    }
}

#[test]
fn legacy_direct_real_runner_with_url_override_refuses_without_rpc_or_signer_contact() {
    let root = TempRoot::new("runner");
    let source_calls = Rc::new(RefCell::new(Vec::new()));
    let rpc_calls = Rc::new(RefCell::new(Vec::new()));
    let store = LocalStore::new(&root.path);
    let signer_socket = root.path.join("sign.sock");
    let listener = UnixListener::bind(&signer_socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let config = HostConfig::standard()
        .with_rpc_url("https://override.invalid/rpc")
        .with_signer_socket(SignerSocketPath::parse(signer_socket.to_str().unwrap()).unwrap());
    let mut runner = RealTaskRunner::new(
        store,
        Box::new(DummyPortfolio),
        PortfolioConfig::default(),
        Box::new(CountingSource {
            calls: Rc::clone(&source_calls),
        }),
        Box::new(MetricTable::new()),
        Box::new(DummyTerminal),
    )
    .with_write_transport(Box::new(CountingRpc {
        calls: Rc::clone(&rpc_calls),
    }))
    .with_write_rpc_url("https://override.invalid/write-rpc")
    .with_signer_socket(SignerSocketPath::parse(signer_socket.to_str().unwrap()).unwrap());
    let calls = Rc::new(RefCell::new(Vec::new()));
    let mut io = SpyIo::new(Rc::clone(&calls));
    let clock = FixedClock::new(Timestamp::from_millis(1_700_000_000_000));
    let mut host = Host::new_with_sleeper(&mut runner, &clock, &mut io, config, &ZeroSleeper);
    let outcome = host.run_write(request(OutputMode::Json));
    let report = outcome.report.as_ref().expect("refused report");
    assert_eq!(report.status(), WriteStatus::Refused);
    assert_eq!(
        report.error_code(),
        Some(WriteErrorCode::UnsupportedOperation)
    );
    assert!(outcome.preview.is_none());
    assert!(
        rpc_calls.borrow().is_empty(),
        "URL override never dispatches"
    );
    assert!(
        source_calls.borrow().is_empty(),
        "account source never reads"
    );
    match listener.accept() {
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
        Ok(_) => panic!("signer socket received a connection"),
        Err(error) => panic!("signer listener error: {error}"),
    }
    assert_eq!(calls.borrow().clone(), vec!["write_output"]);
}

#[test]
fn legacy_cli_binary_refuses_before_any_signer_or_rpc_connection() {
    let root = TempRoot::new("binary");
    let config_home = root.path.join("xdg");
    fs::create_dir_all(&config_home).unwrap();
    let signer_socket = root.path.join("sign.sock");
    let unix_listener = UnixListener::bind(&signer_socket).unwrap();
    unix_listener.set_nonblocking(true).unwrap();
    let tcp_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    tcp_listener.set_nonblocking(true).unwrap();
    let rpc_url = format!("http://{}/rpc", tcp_listener.local_addr().unwrap());
    let binary = env!("CARGO_BIN_EXE_kamino-agent");
    let output = Command::new(binary)
        .args([
            "deposit-collateral",
            "--market",
            MARKET,
            "--reserve",
            RESERVE,
            "--liquidity-base-units",
            "1000000",
            "--wallet",
            WALLET,
            "--json",
            "--rpc-url",
            &rpc_url,
        ])
        .env("XDG_CONFIG_HOME", &config_home)
        .env("KAMINO_SIGNER_SOCKET", &signer_socket)
        .env("KAMINO_RPC_URL", &rpc_url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .expect("run kamino-agent binary");
    let code = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(code, 1, "stderr: {stderr}");
    let report: serde_json::Value = serde_json::from_str(&stdout).expect("refusal JSON");
    assert_eq!(report["schemaVersion"], "tx-output/v1");
    assert_eq!(report["status"], "refused");
    assert_eq!(report["errorCode"], "UnsupportedOperation");
    assert!(report["signature"].is_null());
    assert!(report["slot"].is_null());
    assert!(report.get("confirmationDigest").is_none() || report["confirmationDigest"].is_null());
    assert!(!stdout.contains("passphrase"));
    assert!(!stderr.contains("passphrase"));
    match unix_listener.accept() {
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
        Ok(_) => panic!("CLI binary connected to the signer socket"),
        Err(error) => panic!("signer listener error: {error}"),
    }
    match tcp_listener.accept() {
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
        Ok(_) => panic!("CLI binary dispatched an RPC connection"),
        Err(error) => panic!("RPC listener error: {error}"),
    }
}

// Keep the unused route types linked into the offline harness for later tasks.
#[allow(dead_code)]
fn _offline_types_are_constructible(_: BTreeMap<String, ChainAccount>, _: &UnixStream, _: &Path) {}
