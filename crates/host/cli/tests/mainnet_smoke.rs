//! Opt-in read-only mainnet smoke test.
//!
//! This test is ignored by default and is never part of `cargo test` or CI.
//! To run it manually against the default public mainnet endpoints:
//!
//! `UNICLAVIGER_RUN_MAINNET_SMOKE=1 cargo test --locked -p uniclaviger-host --test mainnet_smoke -- --ignored --nocapture`
//!
//! The public wallet defaults to the 2026-12-18 contract capture wallet and
//! can be overridden with `UNICLAVIGER_SMOKE_WALLET`. The test only uses a temporary
//! local setting directory, performs no signature or transaction and does not
//! require keychain credentials. It asserts a parsed report without setting
//! error/unbound and without 404/stub endpoint failures; it does not assert
//! exact market values or latency parity.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use solana_pubkey::Pubkey;
use uniclaviger_cctp::{IrisHttpRequest, IrisHttpResponse, IrisHttpTransport, IrisTransportError};
use uniclaviger_data::contracts::*;
use uniclaviger_data::position::PositionStatus;

fn smoke_status_label(status: PositionStatus) -> &'static str {
    match status {
        PositionStatus::Simulated => "simulated",
        PositionStatus::Confirmed => "confirmed",
        PositionStatus::Refused => "refused",
        PositionStatus::SimulationFailed => "simulation_failed",
        PositionStatus::NeedsPreview => "needs_preview",
        PositionStatus::Failed => "failed",
        PositionStatus::Rejected => "rejected",
        PositionStatus::Unknown => "unknown",
    }
}
use uniclaviger_data::shapes::*;
use uniclaviger_data::write::SimulationOutcome;
use uniclaviger_evm::{EvmHttpRequest, EvmHttpResponse, EvmRpcTransport, EvmTransportError};
use uniclaviger_host::host::bridge::{BridgeRunConfig, UnavailableSignerPort};
use uniclaviger_host::{
    DEFAULT_CONFIG_ID, DEFAULT_MAINNET_RPC_URL, Host, HostCommand, HostConfig, HostIo, HostRequest,
    HostRetryPolicy, HostSleeper, HostStatus, RealTaskRunner, SystemClock,
};
use uniclaviger_rpc::{RpcHttpRequest, RpcHttpResponse, RpcTransport, RpcTransportError};
use uniclaviger_store::LocalStore;
use uniclaviger_tx_submit::{
    RpcHttpRequest as SolRpcRequest, RpcHttpResponse as SolRpcResponse,
    RpcTransportError as SolTransportError, SolanaRpcTransport,
};

#[path = "../src/position_cli.rs"]
mod position_cli;

#[path = "../src/bridge_cli.rs"]
mod bridge_cli;

use position_cli::{CliTerminal, ProductionHostDependencies, run_production_with};

const DEFAULT_SMOKE_WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";

struct TempSmokeDir {
    path: PathBuf,
}

impl TempSmokeDir {
    fn new() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time must be after epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "uniclaviger-mainnet-smoke-{}-{nanos}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).expect("create temporary smoke config directory");
        Self { path }
    }
}

impl Drop for TempSmokeDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct SmokeIo {
    address: Option<String>,
    outputs: Vec<RenderedOutput>,
}

impl SmokeIo {
    fn new(address: Option<String>) -> Self {
        Self {
            address,
            outputs: Vec::new(),
        }
    }
}

impl HostIo for SmokeIo {
    fn read_address(&mut self) -> ProcessResult<AddressCandidate> {
        match &self.address {
            Some(address) => {
                ProcessResult::Completed(AddressCandidate::from_input(address.clone()))
            }
            None => ProcessResult::Refused(SafeError::new(
                SafeErrorCode::InvalidInput,
                "no public address was supplied to the smoke test",
            )),
        }
    }

    fn write_output(&mut self, rendered: &RenderedOutput) -> ProcessResult<()> {
        self.outputs.push(rendered.clone());
        ProcessResult::Completed(())
    }
}

fn smoke_config() -> HostConfig {
    // Keep the default mainnet endpoints untouched; only bound runtime waits so
    // a manual smoke run cannot hang indefinitely.
    HostConfig::standard()
        .with_rpc_timeout(Duration::from_secs(6))
        .with_retry_policy(HostRetryPolicy::new(
            1,
            Duration::from_millis(50),
            Duration::from_millis(50),
        ))
}

fn run_command(
    store: &LocalStore,
    config: &HostConfig,
    io: &mut SmokeIo,
    command: HostCommand,
    request_id: &str,
) -> uniclaviger_host::HostOutcome {
    let clock: SystemClock = SystemClock;
    let mut tasks = RealTaskRunner::live(store.clone(), config);
    let mut host = Host::new(&mut tasks, &clock, io, config.clone());
    host.run(HostRequest {
        request_id: RequestId(request_id.to_string()),
        scope: Scope::new(DEFAULT_CONFIG_ID, Network::MainnetBeta),
        command,
        mode: OutputMode::Json,
    })
}

#[test]
#[ignore = "requires network; opt in with UNICLAVIGER_RUN_MAINNET_SMOKE=1"]
fn mainnet_smoke_query_returns_parsed_report_without_stub_failures() {
    if std::env::var("UNICLAVIGER_RUN_MAINNET_SMOKE")
        .ok()
        .as_deref()
        != Some("1")
    {
        println!(
            "skipping mainnet smoke: set UNICLAVIGER_RUN_MAINNET_SMOKE=1 to opt in (requires network)"
        );
        return;
    }

    let wallet_text = std::env::var("UNICLAVIGER_SMOKE_WALLET")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_SMOKE_WALLET.to_string());
    let wallet = WalletAddress::parse(&wallet_text)
        .expect("UNICLAVIGER_SMOKE_WALLET or default smoke wallet must be a public address");
    let canonical_wallet = wallet.as_str().to_string();

    let temp = TempSmokeDir::new();
    let store = LocalStore::new(&temp.path);
    let config = smoke_config();

    let mut bind_io = SmokeIo::new(Some(canonical_wallet.clone()));
    let bind = run_command(
        &store,
        &config,
        &mut bind_io,
        HostCommand::Bind,
        "req-mainnet-smoke-bind",
    );
    assert_eq!(
        bind.status,
        HostStatus::Reported,
        "binding a public wallet must report without network"
    );
    assert!(bind.output_written, "bind output must be written");
    let bind_report = bind.report.as_ref().expect("bind must produce a report");
    assert_eq!(
        bind_report.binding.wallet().map(|bound| bound.as_str()),
        Some(canonical_wallet.as_str()),
        "temp setting must hold the requested public wallet"
    );

    let mut query_io = SmokeIo::new(None);
    let query = run_command(
        &store,
        &config,
        &mut query_io,
        HostCommand::Query,
        "req-mainnet-smoke-query",
    );
    assert_eq!(
        query.status,
        HostStatus::Reported,
        "query must reach a report through the real host/CLI path"
    );
    assert!(query.output_written, "query output must be written");
    let report = query.report.as_ref().expect("query must produce a report");
    assert_eq!(
        report.binding.wallet().map(|bound| bound.as_str()),
        Some(canonical_wallet.as_str()),
        "query report must not be unbound or a setting error"
    );
    let target = report
        .target
        .as_ref()
        .expect("query report must carry the frozen target");
    assert_eq!(target.wallet.as_str(), canonical_wallet.as_str());
    assert_ne!(
        report.status,
        Completeness::Error,
        "real portfolio contract evidence must yield a non-error report"
    );
    assert!(
        report
            .coverage
            .sections
            .iter()
            .any(|section| section.outcome == SectionOutcome::Responded),
        "report must include parsed portfolio section evidence"
    );
    assert!(
        !report.positions.is_empty(),
        "public smoke wallet must yield at least one parsed position record"
    );

    for issue in &report.issues {
        assert_ne!(
            issue.code,
            IssueCode::UnsupportedNetwork,
            "mainnet smoke must not report UnsupportedNetwork: {}",
            issue.reason
        );
        if issue.code == IssueCode::SourceFailed {
            let reason = issue.reason.to_ascii_lowercase();
            assert!(
                !reason.contains("http 404") && !reason.contains("404"),
                "source failure must not come from a 404/stub endpoint: {}",
                issue.reason
            );
        }
    }

    let rendered = query
        .rendered
        .as_ref()
        .expect("query must produce rendered output");
    assert!(
        !rendered.content.is_empty(),
        "rendered output must not be empty"
    );
    let issue_codes: Vec<IssueCode> = report.issues.iter().map(|issue| issue.code).collect();
    println!(
        "mainnet smoke ok: wallet={canonical_wallet} status={:?} positions={} sections={} issues={issue_codes:?}",
        report.status,
        report.positions.len(),
        report.coverage.sections.len()
    );
}

// ---------------------------------------------------------------------------
// Opt-in mainnet SIMULATION smoke (separate from the read-only query smoke).
//
// This test never reads a key, never contacts a signer, never signs, never
// executes and never broadcasts a transaction. It drives the formal T27
// Host position entry over real read-only mainnet RPC calls (single final
// getMultipleAccounts batch plus same-batch Clock; no getSlot/getBlockTime pre-read)
// and, when a full observed snapshot can be planned, an unsigned
// `simulateTransaction` request with `sigVerify=false` /
// `replaceRecentBlockhash=false`. It never calls
// `sendTransaction` or `getSignatureStatuses`. The outcome is printed as an
// observation and is not a release gate or a price/latency parity check.
//
// Default public example: wallet Cv4Yf4... (market 7u3He... / obligation
// FWNcAv... / reserve D6q6...). Override with UNICLAVIGER_SMOKE_WALLET,
// UNICLAVIGER_SMOKE_MARKET, UNICLAVIGER_SMOKE_OBLIGATION, UNICLAVIGER_SMOKE_RESERVE and
// UNICLAVIGER_RPC_URL. Optional: UNICLAVIGER_SMOKE_OPERATION=deposit|withdraw|repay|borrow
// (default all four), UNICLAVIGER_SMOKE_LIQUIDITY_BASE_UNITS (default 1000),
// UNICLAVIGER_SMOKE_COLLATERAL_BASE_UNITS (default 1000) or UNICLAVIGER_SMOKE_ALL=1.
// T47 examples: UNICLAVIGER_SMOKE_OPERATION=withdraw
// UNICLAVIGER_SMOKE_COLLATERAL_BASE_UNITS=1000, or deposit with
// UNICLAVIGER_SMOKE_LIQUIDITY_BASE_UNITS=100. The smoke explicitly checks and
// prints simulated/exit0/submitted=false/null signature,digest,expiry,
// nextAction/SimulationOnly/no preview/no signer/send/status; cargo exit 0 is
// not treated as success evidence and T47 does not run this ignored test.
// ---------------------------------------------------------------------------

const DEFAULT_SMOKE_MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const DEFAULT_SMOKE_OBLIGATION: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const DEFAULT_SMOKE_RESERVE: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";

fn env_text(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn parse_public_account(key: &str, default: &str) -> AccountId {
    let text = env_text(key).unwrap_or_else(|| default.to_string());
    Pubkey::from_str(&text).unwrap_or_else(|_| panic!("{key} must be a public account address"));
    AccountId::new(text)
}

/// Explicit observation labels so manual smoke output cannot confuse an early
/// fail-closed refusal, a program simulation error and a passed simulation.
fn print_incomplete_simulation(stage: &str, reason: &str) {
    println!(
        "mainnet simulation smoke observation: status=incomplete_simulation stage={stage} reason={reason} (no signature, no send)"
    );
}

fn print_simulation_failed(error: &str, units_consumed: Option<u64>) {
    println!(
        "mainnet simulation smoke observation: status=simulation_failed stage=simulate program_error={error} units_consumed={units_consumed:?} (no signature, no send)"
    );
}

#[derive(Clone)]
struct SmokeTransportInner {
    agent: ureq::Agent,
    methods: Rc<RefCell<Vec<String>>>,
}

impl SmokeTransportInner {
    fn new(timeout: Duration, methods: Rc<RefCell<Vec<String>>>) -> Self {
        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(timeout)
            .timeout_read(timeout)
            .timeout_write(timeout)
            .timeout(timeout)
            .build();
        Self { agent, methods }
    }

    fn post_json(&self, url: &str, body: &str) -> Result<(u16, String), &'static str> {
        let parsed: serde_json::Value =
            serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
        let method = parsed["method"].as_str().unwrap_or("").to_string();
        assert_ne!(
            method, "sendTransaction",
            "mainnet simulation smoke must never call sendTransaction"
        );
        assert_ne!(
            method, "getSignatureStatuses",
            "mainnet simulation smoke must never call getSignatureStatuses"
        );
        assert!(
            matches!(
                method.as_str(),
                "getGenesisHash"
                    | "getProgramAccounts"
                    | "getAccountInfo"
                    | "getMultipleAccounts"
                    | "getLatestBlockhash"
                    | "getFeeForMessage"
                    | "getMinimumBalanceForRentExemption"
                    | "getBalance"
                    | "simulateTransaction"
            ),
            "mainnet simulation smoke must only issue read/simulation RPC methods, got {method:?}"
        );
        self.methods.borrow_mut().push(method);
        match self
            .agent
            .post(url)
            .set("Content-Type", "application/json")
            .send_string(body)
        {
            Ok(response) => {
                let status = response.status();
                response
                    .into_string()
                    .map(|body| (status, body))
                    .map_err(|_| "connection_failed")
            }
            Err(ureq::Error::Status(status, response)) => response
                .into_string()
                .map(|body| (status, body))
                .map_err(|_| "connection_failed"),
            Err(ureq::Error::Transport(transport)) => {
                let message = transport.to_string().to_ascii_lowercase();
                if message.contains("timed out") || message.contains("timeout") {
                    Err("timeout")
                } else {
                    Err("connection_failed")
                }
            }
        }
    }
}

struct SmokeReadTransport(SmokeTransportInner);

impl RpcTransport for SmokeReadTransport {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        match self.0.post_json(&request.url, &request.body) {
            Ok((status, body)) => Ok(RpcHttpResponse { status, body }),
            Err("timeout") => Err(RpcTransportError::Timeout),
            Err(_) => Err(RpcTransportError::ConnectionFailed),
        }
    }
}

struct SmokeTxTransport(SmokeTransportInner);

impl SolanaRpcTransport for SmokeTxTransport {
    fn post(&self, request: &SolRpcRequest) -> Result<SolRpcResponse, SolTransportError> {
        match self.0.post_json(&request.url, &request.body) {
            Ok((status, body)) => Ok(SolRpcResponse { status, body }),
            Err("timeout") => Err(SolTransportError::Timeout),
            Err(_) => Err(SolTransportError::ConnectionFailed),
        }
    }
}

struct SmokeSleeper;

impl HostSleeper for SmokeSleeper {
    fn sleep(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

fn smoke_argv(
    operation: &str,
    wallet: &str,
    market: &AccountId,
    obligation: &AccountId,
    reserve: &AccountId,
    rpc_url: &str,
) -> Vec<String> {
    let command = match operation {
        "deposit" => "deposit-collateral",
        "withdraw" => "withdraw-collateral",
        "repay" => "repay",
        "borrow" => "borrow",
        other => panic!("unsupported UNICLAVIGER_SMOKE_OPERATION {other:?}"),
    };
    let mut argv = vec![
        command.to_string(),
        "--market".to_string(),
        market.as_str().to_string(),
        "--reserve".to_string(),
        reserve.as_str().to_string(),
        "--obligation".to_string(),
        obligation.as_str().to_string(),
        "--wallet".to_string(),
        wallet.to_string(),
        "--rpc-url".to_string(),
        rpc_url.to_string(),
        "--json".to_string(),
    ];
    match operation {
        "deposit" | "repay" | "borrow" => {
            let text = env_text("UNICLAVIGER_SMOKE_LIQUIDITY_BASE_UNITS")
                .unwrap_or_else(|| "1000".to_string());
            text.parse::<u64>()
                .expect("UNICLAVIGER_SMOKE_LIQUIDITY_BASE_UNITS must be a u64");
            argv.push("--liquidity-base-units".to_string());
            argv.push(text);
        }
        "withdraw" => {
            if std::env::var("UNICLAVIGER_SMOKE_ALL").ok().as_deref() == Some("1") {
                argv.push("--all".to_string());
            } else {
                let text = env_text("UNICLAVIGER_SMOKE_COLLATERAL_BASE_UNITS")
                    .unwrap_or_else(|| "1000".to_string());
                text.parse::<u64>()
                    .expect("UNICLAVIGER_SMOKE_COLLATERAL_BASE_UNITS must be a u64");
                argv.push("--collateral-base-units".to_string());
                argv.push(text);
            }
        }
        _ => unreachable!(),
    }
    argv
}

fn smoke_operations() -> Vec<String> {
    match env_text("UNICLAVIGER_SMOKE_OPERATION") {
        None => vec![
            "deposit".to_string(),
            "withdraw".to_string(),
            "repay".to_string(),
            "borrow".to_string(),
        ],
        Some(selected) if selected == "all" => vec![
            "deposit".to_string(),
            "withdraw".to_string(),
            "repay".to_string(),
            "borrow".to_string(),
        ],
        Some(selected)
            if matches!(
                selected.as_str(),
                "deposit" | "withdraw" | "repay" | "borrow"
            ) =>
        {
            vec![selected]
        }
        Some(other) => panic!(
            "UNICLAVIGER_SMOKE_OPERATION must be deposit, withdraw, repay, borrow or all, got {other:?}"
        ),
    }
}

fn smoke_preview_file_count(root: &std::path::Path) -> usize {
    fn walk(dir: &std::path::Path, count: &mut usize) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.file_type().is_dir() => walk(&path, count),
                Ok(metadata) if metadata.file_type().is_file() => *count += 1,
                _ => {}
            }
        }
    }
    let mut count = 0usize;
    walk(root, &mut count);
    count
}

#[test]
#[ignore = "requires network; opt in with UNICLAVIGER_RUN_MAINNET_SMOKE=1"]
fn mainnet_collateral_simulation_smoke_builds_unsigned_tx_without_signing() {
    if std::env::var("UNICLAVIGER_RUN_MAINNET_SMOKE")
        .ok()
        .as_deref()
        != Some("1")
    {
        println!(
            "skipping mainnet simulation smoke: set UNICLAVIGER_RUN_MAINNET_SMOKE=1 to opt in (requires network)"
        );
        return;
    }

    let wallet_text =
        env_text("UNICLAVIGER_SMOKE_WALLET").unwrap_or_else(|| DEFAULT_SMOKE_WALLET.to_string());
    let wallet = WalletAddress::parse(&wallet_text)
        .expect("UNICLAVIGER_SMOKE_WALLET or default smoke wallet must be a public address");
    let market = parse_public_account("UNICLAVIGER_SMOKE_MARKET", DEFAULT_SMOKE_MARKET);
    let obligation = parse_public_account("UNICLAVIGER_SMOKE_OBLIGATION", DEFAULT_SMOKE_OBLIGATION);
    let reserve = parse_public_account("UNICLAVIGER_SMOKE_RESERVE", DEFAULT_SMOKE_RESERVE);
    let rpc_url =
        env_text("UNICLAVIGER_RPC_URL").unwrap_or_else(|| DEFAULT_MAINNET_RPC_URL.to_string());
    let rpc_timeout = Duration::from_secs(10);

    for operation in smoke_operations() {
        let temp = TempSmokeDir::new();
        let store = LocalStore::new(&temp.path);
        let methods = Rc::new(RefCell::new(Vec::<String>::new()));
        let shared = SmokeTransportInner::new(rpc_timeout, Rc::clone(&methods));
        let argv = smoke_argv(
            &operation,
            wallet.as_str(),
            &market,
            &obligation,
            &reserve,
            &rpc_url,
        );
        let clock = SystemClock;
        let mut io = SmokeIo::new(None);
        let terminal = run_production_with(
            &argv,
            None,
            None,
            ProductionHostDependencies {
                clock: &clock,
                io: &mut io,
                read_transport: Box::new(SmokeReadTransport(shared.clone())),
                tx_transport: Box::new(SmokeTxTransport(shared.clone())),
                execution_write_transport: Box::new(SmokeTxTransport(shared.clone())),
                retry_policy: HostRetryPolicy::new(
                    1,
                    Duration::from_millis(50),
                    Duration::from_millis(50),
                ),
                sleeper: Box::new(SmokeSleeper),
                store,
            },
        );
        let called: Vec<String> = methods.borrow().clone();
        let send_calls = called
            .iter()
            .filter(|method| method.as_str() == "sendTransaction")
            .count();
        let status_calls = called
            .iter()
            .filter(|method| method.as_str() == "getSignatureStatuses")
            .count();
        let simulate_calls = called
            .iter()
            .filter(|method| method.as_str() == "simulateTransaction")
            .count();
        assert_eq!(
            send_calls, 0,
            "simulation smoke must never call sendTransaction"
        );
        assert_eq!(
            status_calls, 0,
            "simulation smoke must never call getSignatureStatuses"
        );
        let preview_files = smoke_preview_file_count(&temp.path);
        let observed_exit_code: i64;
        let mut observed_simulated = false;
        match terminal {
            CliTerminal::Exit {
                code,
                stdout: _,
                stderr: _,
            } => {
                observed_exit_code = i64::from(code);
                print_incomplete_simulation("parse", &format!("syntax_or_help_exit_{code}"));
                println!(
                    "mainnet simulation smoke checks: operation={} simulated=false exit_code={} status=incomplete_simulation preview_files={} signer_contacts=0 send_calls={} status_calls={} simulate_calls={} checks_passed=false",
                    operation, code, preview_files, send_calls, status_calls, simulate_calls
                );
            }
            CliTerminal::Hosted(outcome) => {
                let exit_code = if outcome.status == HostStatus::Reported {
                    outcome
                        .report
                        .as_ref()
                        .map(uniclaviger_terminal::position_report_exit_code)
                        .unwrap_or(1)
                } else {
                    1
                };
                observed_exit_code = i64::from(exit_code);
                match (outcome.status, outcome.report.as_ref()) {
                    (HostStatus::Reported, Some(report)) => match report.status() {
                        PositionStatus::Simulated => {
                            let passed = matches!(
                                report.simulation().map(|receipt| receipt.outcome()),
                                Some(SimulationOutcome::Passed { .. })
                            );
                            if passed {
                                let warnings = report.warnings();
                                let checks = exit_code == 0
                                    && report.submitted() == Some(false)
                                    && report.signature().is_none()
                                    && report.confirmation_digest().is_none()
                                    && report.expires_at().is_none()
                                    && report.next_action().is_none()
                                    && report.error().is_none()
                                    && warnings.iter().any(|warning| warning == "SimulationOnly")
                                    && preview_files == 0
                                    && send_calls == 0
                                    && status_calls == 0
                                    && simulate_calls == 1;
                                observed_simulated = checks;
                                println!(
                                    "mainnet simulation smoke checks: operation={} simulated={} exit_code={} status=simulated submitted={:?} signature=null confirmationDigest=null expiresAt=null nextAction=null warnings={:?} preview_files={} signer_contacts=0 send_calls={} status_calls={} simulate_calls={} checks_passed={}",
                                    operation,
                                    checks,
                                    exit_code,
                                    report.submitted(),
                                    warnings,
                                    preview_files,
                                    send_calls,
                                    status_calls,
                                    simulate_calls,
                                    checks
                                );
                                assert!(
                                    checks,
                                    "explicit mainnet simulation smoke checks failed: operation={} exit_code={} status={:?} submitted={:?} preview_files={} send_calls={} status_calls={} simulate_calls={} warnings={:?}",
                                    operation,
                                    exit_code,
                                    report.status(),
                                    report.submitted(),
                                    preview_files,
                                    send_calls,
                                    status_calls,
                                    simulate_calls,
                                    warnings
                                );
                                assert!(
                                    simulate_calls == 1,
                                    "passed simulation smoke must have called simulateTransaction exactly once"
                                );
                                println!(
                                    "mainnet simulation smoke ok: operation={} wallet={} market={} obligation={} reserve={} status=passed exit_code={} simulated=true submitted=false signature=null confirmationDigest=null expiresAt=null nextAction=null warnings={:?} preview_files={} signer_contacts=0 send_calls={} status_calls={} simulate_calls={} rpc_methods={called:?} (no signature, no send)",
                                    operation,
                                    wallet.as_str(),
                                    market.as_str(),
                                    obligation.as_str(),
                                    reserve.as_str(),
                                    exit_code,
                                    warnings,
                                    preview_files,
                                    send_calls,
                                    status_calls,
                                    simulate_calls
                                );
                            } else {
                                print_simulation_failed("missing_passed_receipt", None);
                                println!(
                                    "mainnet simulation smoke checks: operation={} simulated=false exit_code={} status=simulation_failed simulated_receipt_missing preview_files={} signer_contacts=0 send_calls={} status_calls={} simulate_calls={} checks_passed=false",
                                    operation,
                                    exit_code,
                                    preview_files,
                                    send_calls,
                                    status_calls,
                                    simulate_calls
                                );
                            }
                        }
                        PositionStatus::SimulationFailed => {
                            if let Some(SimulationOutcome::Failed {
                                error,
                                units_consumed,
                            }) = report.simulation().map(|receipt| receipt.outcome())
                            {
                                print_simulation_failed(error.as_str(), *units_consumed);
                            } else {
                                print_simulation_failed(
                                    report
                                        .error()
                                        .map(|error| error.code())
                                        .unwrap_or("SimulationFailed"),
                                    None,
                                );
                            }
                            println!(
                                "mainnet simulation smoke checks: operation={} simulated=false exit_code={} status=simulation_failed preview_files={} signer_contacts=0 send_calls={} status_calls={} simulate_calls={} checks_passed=false",
                                operation,
                                exit_code,
                                preview_files,
                                send_calls,
                                status_calls,
                                simulate_calls
                            );
                        }
                        other => {
                            print_incomplete_simulation(
                                "host_decision",
                                &format!(
                                    "status={} error={}",
                                    smoke_status_label(other),
                                    report.error().map(|error| error.code()).unwrap_or("none")
                                ),
                            );
                            println!(
                                "mainnet simulation smoke checks: operation={} simulated=false exit_code={} status=incomplete_simulation host_status={} error={} preview_files={} signer_contacts=0 send_calls={} status_calls={} simulate_calls={} checks_passed=false",
                                operation,
                                exit_code,
                                smoke_status_label(other),
                                report.error().map(|error| error.code()).unwrap_or("none"),
                                preview_files,
                                send_calls,
                                status_calls,
                                simulate_calls
                            );
                        }
                    },
                    _ => {
                        print_incomplete_simulation("host_outcome", "output_or_contract_failure");
                        println!(
                            "mainnet simulation smoke checks: operation={} simulated=false exit_code={} status=incomplete_simulation preview_files={} signer_contacts=0 send_calls={} status_calls={} simulate_calls={} checks_passed=false",
                            operation,
                            exit_code,
                            preview_files,
                            send_calls,
                            status_calls,
                            simulate_calls
                        );
                    }
                }
            }
        }
        println!(
            "mainnet simulation smoke observation summary: operation={} exit_code={} simulated={} rpc_methods={called:?} preview_files={} simulate_calls={} signer_contacts=0 send_calls={} status_calls={}",
            operation,
            observed_exit_code,
            observed_simulated,
            preview_files,
            simulate_calls,
            send_calls,
            status_calls
        );
    }
}

// ---------------------------------------------------------------------------
// Opt-in read-only Solana bridge burn simulate smoke.
//
// This test never reads keys, never contacts a signer, never signs, never
// executes and never broadcasts. It drives the formal bridge CLI simulate-only
// path over the public Solana mainnet RPC and forbids sendTransaction,
// getSignatureStatuses and EVM write methods on the recording transport.
// It is observation-only and not CI; release checklist requires running the
// read-only bridge simulation smoke once manually and recording observation.
// ---------------------------------------------------------------------------

struct BridgeSmokeTransportInner {
    methods: Rc<RefCell<Vec<String>>>,
    timeout: Duration,
}

impl BridgeSmokeTransportInner {
    fn new(timeout: Duration, methods: Rc<RefCell<Vec<String>>>) -> Self {
        Self { methods, timeout }
    }

    fn post_json(&self, url: &str, body: &str) -> Result<(u16, String), &'static str> {
        let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        let method = parsed["method"].as_str().unwrap_or("").to_string();
        for forbidden in [
            "sendTransaction",
            "getSignatureStatuses",
            "eth_sendRawTransaction",
            "eth_getTransactionReceipt",
        ] {
            assert_ne!(
                method, forbidden,
                "Solana bridge simulation smoke must never call {forbidden}"
            );
        }
        self.methods.borrow_mut().push(method);
        let agent = ureq::AgentBuilder::new().timeout(self.timeout).build();
        match agent
            .post(url)
            .set("Content-Type", "application/json")
            .send_string(body)
        {
            Ok(response) => Ok((
                response.status(),
                response.into_string().unwrap_or_default(),
            )),
            Err(ureq::Error::Status(status, response)) => {
                Ok((status, response.into_string().unwrap_or_default()))
            }
            Err(ureq::Error::Transport(transport)) => {
                let message = transport.to_string().to_ascii_lowercase();
                if message.contains("timed out") || message.contains("timeout") {
                    Err("timeout")
                } else {
                    Err("connection_failed")
                }
            }
        }
    }

    fn get(
        &self,
        request: &IrisHttpRequest,
    ) -> Result<(u16, String, Option<String>), &'static str> {
        assert_eq!(
            request.header("User-Agent"),
            Some(uniclaviger_cctp::IRIS_USER_AGENT)
        );
        assert_eq!(request.header("Accept"), Some("application/json"));
        self.methods.borrow_mut().push("iris_get".to_string());
        let agent = ureq::AgentBuilder::new().timeout(self.timeout).build();
        let mut pending = agent.get(&request.url);
        for (name, value) in &request.headers {
            pending = pending.set(name, value);
        }
        match pending.call() {
            Ok(response) => {
                let status = response.status();
                let content_type = response.header("Content-Type").map(str::to_string);
                Ok((
                    status,
                    response.into_string().unwrap_or_default(),
                    content_type,
                ))
            }
            Err(ureq::Error::Status(status, response)) => {
                let content_type = response.header("Content-Type").map(str::to_string);
                Ok((
                    status,
                    response.into_string().unwrap_or_default(),
                    content_type,
                ))
            }
            Err(ureq::Error::Transport(transport)) => {
                let message = transport.to_string().to_ascii_lowercase();
                if message.contains("timed out") || message.contains("timeout") {
                    Err("timeout")
                } else {
                    Err("connection_failed")
                }
            }
        }
    }
}

#[derive(Clone)]
struct BridgeSmokeTransport(Rc<BridgeSmokeTransportInner>);

impl EvmRpcTransport for BridgeSmokeTransport {
    fn post(&self, request: &EvmHttpRequest) -> Result<EvmHttpResponse, EvmTransportError> {
        match self.0.post_json(&request.url, &request.body) {
            Ok((status, body)) => Ok(EvmHttpResponse { status, body }),
            Err("timeout") => Err(EvmTransportError::Timeout),
            Err(_) => Err(EvmTransportError::ConnectionFailed),
        }
    }
}

impl RpcTransport for BridgeSmokeTransport {
    fn post(&self, request: &RpcHttpRequest) -> Result<RpcHttpResponse, RpcTransportError> {
        match self.0.post_json(&request.url, &request.body) {
            Ok((status, body)) => Ok(RpcHttpResponse { status, body }),
            Err("timeout") => Err(RpcTransportError::Timeout),
            Err(_) => Err(RpcTransportError::ConnectionFailed),
        }
    }
}

impl SolanaRpcTransport for BridgeSmokeTransport {
    fn post(&self, request: &SolRpcRequest) -> Result<SolRpcResponse, SolTransportError> {
        match self.0.post_json(&request.url, &request.body) {
            Ok((status, body)) => Ok(SolRpcResponse { status, body }),
            Err("timeout") => Err(SolTransportError::Timeout),
            Err(_) => Err(SolTransportError::ConnectionFailed),
        }
    }
}

impl IrisHttpTransport for BridgeSmokeTransport {
    fn get(&self, request: &IrisHttpRequest) -> Result<IrisHttpResponse, IrisTransportError> {
        match self.0.get(request) {
            Ok((status, body, content_type)) => {
                let mut response = IrisHttpResponse::new(status, body);
                if let Some(content_type) = content_type {
                    response = response.with_content_type(content_type);
                }
                Ok(response)
            }
            Err("timeout") => Err(IrisTransportError::Timeout),
            Err(_) => Err(IrisTransportError::ConnectionFailed),
        }
    }
}

#[test]
#[ignore = "requires network; opt in with UNICLAVIGER_RUN_MAINNET_SMOKE=1"]
fn mainnet_solana_bridge_burn_simulation_smoke_is_read_only() {
    if std::env::var("UNICLAVIGER_RUN_MAINNET_SMOKE")
        .ok()
        .as_deref()
        != Some("1")
    {
        println!(
            "skipping Solana bridge simulation smoke: set UNICLAVIGER_RUN_MAINNET_SMOKE=1 to opt in (requires network)"
        );
        return;
    }
    let payer = env_text("UNICLAVIGER_SMOKE_PAYER")
        .or_else(|| env_text("UNICLAVIGER_SMOKE_WALLET"))
        .unwrap_or_else(|| DEFAULT_SMOKE_WALLET.to_string());
    let recipient = env_text("UNICLAVIGER_SMOKE_RECIPIENT")
        .unwrap_or_else(|| "0x1111111111111111111111111111111111111111".to_string());
    let amount = env_text("UNICLAVIGER_SMOKE_AMOUNT").unwrap_or_else(|| "0.000001".to_string());
    let fee_bound =
        env_text("UNICLAVIGER_SMOKE_FEE_BOUND").unwrap_or_else(|| "0.000000".to_string());
    let mode = env_text("UNICLAVIGER_SMOKE_MODE").unwrap_or_else(|| "standard".to_string());
    let rpc_url =
        env_text("UNICLAVIGER_RPC_URL").unwrap_or_else(|| DEFAULT_MAINNET_RPC_URL.to_string());
    let timeout = Duration::from_secs(10);
    let temp = TempSmokeDir::new();
    let store = LocalStore::new(&temp.path);
    let methods = Rc::new(RefCell::new(Vec::<String>::new()));
    let shared = Rc::new(BridgeSmokeTransportInner::new(timeout, Rc::clone(&methods)));
    let transport = BridgeSmokeTransport(Rc::clone(&shared));
    let argv = vec![
        "burn".to_string(),
        "--source".to_string(),
        "solana-mainnet-beta".to_string(),
        "--destination".to_string(),
        "arbitrum-one".to_string(),
        "--payer".to_string(),
        payer.clone(),
        "--recipient".to_string(),
        recipient.clone(),
        "--amount".to_string(),
        amount.clone(),
        "--fee-bound".to_string(),
        fee_bound.clone(),
        "--mode".to_string(),
        mode.clone(),
        "--json".to_string(),
    ];
    let clock = SystemClock;
    let mut signer = UnavailableSignerPort::new();
    let deps = bridge_cli::HostDependencies {
        clock: &clock,
        sleeper: &SmokeSleeper,
        store,
        solana_transport: &transport,
        solana_read_transport: &transport,
        ethereum_transport: &transport,
        arbitrum_transport: &transport,
        iris_transport: &transport,
        signer: &mut signer,
        solana_rpc_url: Some(rpc_url),
        config: BridgeRunConfig::immediate(),
    };
    let terminal = bridge_cli::run_with_env(&argv, None, None, None, deps);
    let called: Vec<String> = methods.borrow().clone();
    assert_eq!(
        called
            .iter()
            .filter(|method| method.as_str() == "simulateTransaction")
            .count(),
        1,
        "Solana bridge simulate-only smoke must call simulateTransaction exactly once"
    );
    assert!(
        !called.iter().any(|method| method == "iris_get"),
        "Solana bridge burn simulation must not contact Iris"
    );
    assert!(
        !called.iter().any(|method| method.starts_with("eth_")),
        "Solana bridge burn simulation must not contact EVM RPC"
    );
    match terminal {
        bridge_cli::BridgeCliTerminal::Exit {
            code,
            stdout,
            stderr,
        } => {
            println!(
                "mainnet Solana bridge burn simulation smoke observation: exit={} status=incomplete_simulation stage=syntax_or_help stdout_len={} stderr_present={} rpc_methods={called:?} signer_contacts=0 send_calls=0 status_calls=0",
                code,
                stdout.len(),
                !stderr.is_empty()
            );
        }
        bridge_cli::BridgeCliTerminal::Hosted(outcome) => {
            let report = &outcome.report;
            let step_result = serde_json::to_value(report.step_result())
                .unwrap()
                .as_str()
                .unwrap_or_default()
                .to_string();
            let transfer_status = serde_json::to_value(report.transfer_status())
                .unwrap()
                .as_str()
                .unwrap_or_default()
                .to_string();
            let submitted = serde_json::to_value(report.submitted())
                .unwrap()
                .as_str()
                .unwrap_or_default()
                .to_string();
            let diagnostics_category = report.diagnostics().map(|diagnostic| {
                serde_json::to_value(diagnostic.category())
                    .unwrap()
                    .as_str()
                    .unwrap_or_default()
                    .to_string()
            });
            println!(
                "mainnet Solana bridge burn simulation smoke observation: exit={} stepResult={} transferStatus={} submitted={} transferId={:?} confirmationDigest={} messageId={} diagnosticsCategory={:?} error={:?} rpc_methods={called:?} signer_contacts=0 send_calls=0 status_calls=0",
                outcome.exit_code,
                step_result,
                transfer_status,
                submitted,
                report.transfer_id().map(|id| id.as_str()),
                report.confirmation_digest().is_some(),
                report.message_id().is_some(),
                diagnostics_category,
                report.error().map(|error| error.code().as_str()),
            );
            assert_eq!(
                called
                    .iter()
                    .filter(|method| method.as_str() == "simulateTransaction")
                    .count(),
                1
            );
            if outcome.exit_code == 0 {
                assert_eq!(
                    report.step_result(),
                    uniclaviger_data::bridge::BridgeStepResult::Simulated
                );
                assert_eq!(
                    report.submitted(),
                    uniclaviger_data::bridge::SubmittedState::False
                );
                assert!(report.confirmation_digest().is_some());
                assert!(report.message_id().is_some());
                assert!(report.error().is_none());
                println!(
                    "mainnet Solana bridge burn simulation smoke ok: payer={} recipient={} amount={} feeBound={} mode={} stepResult=simulated submitted=false confirmationDigest=present messageId=present (no signature, no send, no status)",
                    payer, recipient, amount, fee_bound, mode
                );
            } else {
                println!(
                    "mainnet Solana bridge burn simulation smoke: observation only (exit {}), no signature and no send; see diagnostics above",
                    outcome.exit_code
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Opt-in read-only Iris attestation smoke.
//
// This test never reads keys, never contacts a signer, never signs, never
// executes and never broadcasts. It sends one read-only Iris GET with the
// production transport header contract (User-Agent: uniclaviger/<version> and
// Accept: application/json), and records whether a known public Solana source
// transaction resolves to ready/pending instead of a Cloudflare/HTTP error.
// Observation-only and not CI; release checklist requires running it manually
// and recording the observed classification.
// ---------------------------------------------------------------------------

#[test]
#[ignore = "requires network; opt in with UNICLAVIGER_RUN_MAINNET_SMOKE=1"]
fn mainnet_iris_attestation_read_only_smoke_uses_required_headers() {
    if std::env::var("UNICLAVIGER_RUN_MAINNET_SMOKE")
        .ok()
        .as_deref()
        != Some("1")
    {
        println!(
            "skipping Iris attestation smoke: set UNICLAVIGER_RUN_MAINNET_SMOKE=1 to opt in (requires network)"
        );
        return;
    }
    let signature = env_text("UNICLAVIGER_SMOKE_STATUS_TX_SIGNATURE").unwrap_or_else(|| {
        "35Uy5UnGB8dV26x5WqMeD66PK3kcE9N2tXGdAkK4jifFiLztiLczc4Qzx7Gf9Y2cPGsgY8jMFfoDc239842e7NNm"
            .to_string()
    });
    let iris_url = env_text("UNICLAVIGER_IRIS_URL")
        .unwrap_or_else(|| "https://iris-api.circle.com".to_string());
    let timeout = Duration::from_secs(15);
    let methods = Rc::new(RefCell::new(Vec::<String>::new()));
    let shared = Rc::new(BridgeSmokeTransportInner::new(timeout, Rc::clone(&methods)));
    let transport = BridgeSmokeTransport(Rc::clone(&shared));
    let config = match uniclaviger_cctp::ResolveEndpointTask::new()
        .run(uniclaviger_cctp::ResolveEndpointInput { base_url: iris_url })
    {
        uniclaviger_cctp::ResolveEndpointOutcome::Endpoint(config) => config,
        uniclaviger_cctp::ResolveEndpointOutcome::Rejected(error) => {
            panic!("valid Iris URL rejected: {error}");
        }
    };
    let task = uniclaviger_cctp::ReadAttestationTask::new(&transport, config);
    let observed_at = Timestamp::from_millis(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_millis() as i64,
    );
    let request = uniclaviger_cctp::IrisAttestationRequest {
        source_domain: uniclaviger_data::bridge::CctpDomain::new(5).unwrap(),
        transaction_hash: signature.clone(),
        expected_message_id: None,
    };
    let outcome = task.run(&request, observed_at, Some(1));
    let called = methods.borrow().clone();
    assert_eq!(called, vec!["iris_get".to_string()]);
    assert!(
        matches!(
            outcome.result_class,
            uniclaviger_cctp::IrisAttestationResultClass::Ready
                | uniclaviger_cctp::IrisAttestationResultClass::Pending
                | uniclaviger_cctp::IrisAttestationResultClass::RateLimited
        ),
        "read-only Iris smoke must not classify as unavailable/refused: {:?} {:?} {:?}",
        outcome.result_class,
        outcome.error_code,
        outcome.reason
    );
    if let Some(diagnostic) = outcome.diagnostic.as_ref() {
        panic!("read-only Iris smoke returned structured failure diagnostic: {diagnostic:?}");
    }
    println!(
        "mainnet Iris attestation smoke observation: classification={:?} http-error=none diagnostic=none messageId={:?} nextAction={:?} (read-only, no signature, no send)",
        outcome.result_class,
        outcome.message_id.map(|id| id.to_hex()),
        outcome.next_action
    );
}
