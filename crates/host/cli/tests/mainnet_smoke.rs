//! Opt-in read-only mainnet smoke test.
//!
//! This test is ignored by default and is never part of `cargo test` or CI.
//! To run it manually against the default public mainnet endpoints:
//!
//! `KAMINO_RUN_MAINNET_SMOKE=1 cargo test --locked -p kamino-agent-host --test mainnet_smoke -- --ignored --nocapture`
//!
//! The public wallet defaults to the 2026-12-18 contract capture wallet and
//! can be overridden with `KAMINO_SMOKE_WALLET`. The test only uses a temporary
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

use kamino_agent_component_task_contract::contracts::{
    CompileTransactionTask, DiscoverKlendObligationsTask, PlanKlendDepositCollateralTask,
    PlanKlendWithdrawCollateralTask, ReadObligationTargetTask, SimulateTransactionTask,
    TaskContract,
};
use kamino_agent_data::contracts::*;
use kamino_agent_data::shapes::*;
use kamino_agent_data::write::{
    AmountSpec, FeeBound, ObligationResolution, PolicyVersion, QuoteBounds, RentBound,
    SimulationOutcome, WriteIntent, WriteOperation,
};
use kamino_agent_host::{
    DEFAULT_CONFIG_ID, DEFAULT_MAINNET_RPC_URL, Host, HostCommand, HostConfig, HostIo, HostRequest,
    HostRetryPolicy, HostStatus, HostTasks, KLEND_PROGRAM_ID, RealTaskRunner, SystemClock,
};
use kamino_agent_plugin_klend::{
    CollateralPlanContext, DepositPlanRequest, ObligationDiscoveryRequest, ObligationTargetRequest,
    ReserveTargetRequest, WithdrawPlanRequest,
};
use kamino_agent_plugin_solana_tx::CompileRequest;
use kamino_agent_plugin_store::LocalStore;
use kamino_agent_plugin_tx_submit::{
    RpcHttpRequest as SolRpcRequest, RpcHttpResponse as SolRpcResponse,
    RpcTransportError as SolTransportError, SolanaRpcTransport,
};
use solana_pubkey::Pubkey;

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
            "kamino-agent-mainnet-smoke-{}-{nanos}-{}",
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
) -> kamino_agent_host::HostOutcome {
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
#[ignore = "requires network; opt in with KAMINO_RUN_MAINNET_SMOKE=1"]
fn mainnet_smoke_query_returns_parsed_report_without_stub_failures() {
    if std::env::var("KAMINO_RUN_MAINNET_SMOKE").ok().as_deref() != Some("1") {
        println!(
            "skipping mainnet smoke: set KAMINO_RUN_MAINNET_SMOKE=1 to opt in (requires network)"
        );
        return;
    }

    let wallet_text = std::env::var("KAMINO_SMOKE_WALLET")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DEFAULT_SMOKE_WALLET.to_string());
    let wallet = WalletAddress::parse(&wallet_text)
        .expect("KAMINO_SMOKE_WALLET or default smoke wallet must be a public address");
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
// This test never reads a key, never calls the signer, never signs and never
// broadcasts a transaction. It only discovers real mainnet accounts, builds the
// canonical unsigned transaction message and calls `simulateTransaction` with
// `sigVerify=false` / `replaceRecentBlockhash=false`. The outcome is printed as
// an observation and is not a release gate or a price/latency parity check.
//
// Default public example: wallet Cv4Yf4... (market 7u3He... / obligation
// FWNcAv... / reserve D6q6...). Override with KAMINO_SMOKE_WALLET,
// KAMINO_SMOKE_MARKET, KAMINO_SMOKE_OBLIGATION and KAMINO_SMOKE_RESERVE.
// Optional: KAMINO_SMOKE_OPERATION=deposit|withdraw (default deposit),
// KAMINO_SMOKE_LIQUIDITY_BASE_UNITS (default 1000000) for deposit,
// KAMINO_SMOKE_COLLATERAL_BASE_UNITS or KAMINO_SMOKE_ALL=1 for withdraw, and
// KAMINO_RPC_URL for a public mainnet RPC endpoint override.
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

/// Forwards JSON-RPC to the real mainnet endpoint while asserting that the
/// simulation smoke only ever issues read/simulation methods and never
/// `sendTransaction` or signature-status calls.
struct RecordingSimulationTransport {
    agent: ureq::Agent,
    methods: Rc<RefCell<Vec<String>>>,
}

impl RecordingSimulationTransport {
    fn new(timeout: Duration, methods: Rc<RefCell<Vec<String>>>) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(timeout)
            .timeout_read(timeout)
            .timeout_write(timeout)
            .timeout(timeout)
            .build();
        Self { agent, methods }
    }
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
impl SolanaRpcTransport for RecordingSimulationTransport {
    fn post(&self, request: &SolRpcRequest) -> Result<SolRpcResponse, SolTransportError> {
        let method = serde_json::from_str::<serde_json::Value>(&request.body)
            .ok()
            .and_then(|root| root["method"].as_str().map(str::to_string))
            .unwrap_or_default();
        assert!(
            matches!(
                method.as_str(),
                "getLatestBlockhash"
                    | "simulateTransaction"
                    | "getFeeForMessage"
                    | "getMinimumBalanceForRentExemption"
                    | "getBalance"
            ),
            "simulation smoke must not call write RPC method {method:?}"
        );
        assert_ne!(
            method, "sendTransaction",
            "simulation smoke must never send a transaction"
        );
        self.methods.borrow_mut().push(method);
        match self
            .agent
            .post(&request.url)
            .set("Content-Type", "application/json")
            .send_string(&request.body)
        {
            Ok(response) => {
                let status = response.status();
                response
                    .into_string()
                    .map(|body| SolRpcResponse { status, body })
                    .map_err(|_| SolTransportError::ConnectionFailed)
            }
            Err(ureq::Error::Status(status, response)) => response
                .into_string()
                .map(|body| SolRpcResponse { status, body })
                .map_err(|_| SolTransportError::ConnectionFailed),
            Err(ureq::Error::Transport(transport)) => {
                let message = transport.to_string().to_ascii_lowercase();
                if message.contains("timed out") || message.contains("timeout") {
                    Err(SolTransportError::Timeout)
                } else {
                    Err(SolTransportError::ConnectionFailed)
                }
            }
        }
    }
}

#[test]
#[ignore = "requires network; opt in with KAMINO_RUN_MAINNET_SMOKE=1"]
fn mainnet_collateral_simulation_smoke_builds_unsigned_tx_without_signing() {
    if std::env::var("KAMINO_RUN_MAINNET_SMOKE").ok().as_deref() != Some("1") {
        println!(
            "skipping mainnet simulation smoke: set KAMINO_RUN_MAINNET_SMOKE=1 to opt in (requires network)"
        );
        return;
    }

    let wallet_text =
        env_text("KAMINO_SMOKE_WALLET").unwrap_or_else(|| DEFAULT_SMOKE_WALLET.to_string());
    let wallet = WalletAddress::parse(&wallet_text)
        .expect("KAMINO_SMOKE_WALLET or default smoke wallet must be a public address");
    let market = parse_public_account("KAMINO_SMOKE_MARKET", DEFAULT_SMOKE_MARKET);
    let obligation = parse_public_account("KAMINO_SMOKE_OBLIGATION", DEFAULT_SMOKE_OBLIGATION);
    let reserve = parse_public_account("KAMINO_SMOKE_RESERVE", DEFAULT_SMOKE_RESERVE);
    let operation = match env_text("KAMINO_SMOKE_OPERATION")
        .unwrap_or_else(|| "deposit".to_string())
        .as_str()
    {
        "deposit" => WriteOperation::DepositCollateral,
        "withdraw" => WriteOperation::WithdrawCollateral,
        other => panic!("KAMINO_SMOKE_OPERATION must be deposit or withdraw, got {other:?}"),
    };
    let amount = match operation {
        WriteOperation::DepositCollateral => {
            let text = env_text("KAMINO_SMOKE_LIQUIDITY_BASE_UNITS")
                .unwrap_or_else(|| "1000000".to_string());
            AmountSpec::LiquidityBaseUnits(
                text.parse::<u64>()
                    .expect("KAMINO_SMOKE_LIQUIDITY_BASE_UNITS must be a u64"),
            )
        }
        WriteOperation::WithdrawCollateral => {
            if std::env::var("KAMINO_SMOKE_ALL").ok().as_deref() == Some("1") {
                AmountSpec::AllCollateral
            } else {
                let text = env_text("KAMINO_SMOKE_COLLATERAL_BASE_UNITS")
                    .expect("withdraw smoke requires KAMINO_SMOKE_COLLATERAL_BASE_UNITS or KAMINO_SMOKE_ALL=1");
                AmountSpec::CollateralBaseUnits(
                    text.parse::<u64>()
                        .expect("KAMINO_SMOKE_COLLATERAL_BASE_UNITS must be a u64"),
                )
            }
        }
    };

    let temp = TempSmokeDir::new();
    let store = LocalStore::new(&temp.path);
    let rpc_url = env_text("KAMINO_RPC_URL").unwrap_or_else(|| DEFAULT_MAINNET_RPC_URL.to_string());
    let rpc_timeout = Duration::from_secs(10);
    let config = HostConfig::standard()
        .with_rpc_url(rpc_url.clone())
        .with_rpc_timeout(rpc_timeout)
        .with_retry_policy(HostRetryPolicy::new(
            1,
            Duration::from_millis(50),
            Duration::from_millis(50),
        ));
    let methods = Rc::new(RefCell::new(Vec::<String>::new()));
    let transport = RecordingSimulationTransport::new(rpc_timeout, Rc::clone(&methods));
    let mut runner = RealTaskRunner::live(store, &config)
        .with_write_transport(Box::new(transport))
        .with_write_rpc_url(rpc_url);

    let program_id = AccountId::new(KLEND_PROGRAM_ID);
    let resolution = match runner.discover_klend_obligations(
        DiscoverKlendObligationsTask::descriptor(),
        ObligationDiscoveryRequest {
            program_id: program_id.clone(),
            wallet: wallet.clone(),
            market: market.clone(),
            operation,
            requested_obligation: Some(obligation.clone()),
        },
    ) {
        Ok(resolution) => resolution,
        Err(code) => {
            print_incomplete_simulation("discover_obligations", code.as_str());
            return;
        }
    };
    let ObligationResolution::UseExisting { address } = &resolution else {
        print_incomplete_simulation("discover_obligations", "unexpected_create_new");
        return;
    };
    assert_eq!(address, &obligation);

    if let Err(code) = runner.read_obligation_target(
        ReadObligationTargetTask::descriptor(),
        ObligationTargetRequest {
            program_id: program_id.clone(),
            wallet: wallet.clone(),
            market: market.clone(),
            obligation: obligation.clone(),
        },
    ) {
        print_incomplete_simulation("read_obligation_target", code.as_str());
        return;
    }

    let reserve_snapshot = match runner.read_reserve_target(
        ReadObligationTargetTask::descriptor(),
        ReserveTargetRequest {
            program_id: program_id.clone(),
            market: market.clone(),
            reserve: reserve.clone(),
        },
    ) {
        Ok(snapshot) => snapshot,
        Err(code) => {
            print_incomplete_simulation("read_reserve_target", code.as_str());
            return;
        }
    };
    let wallet_sol_balance = runner.read_wallet_balance(&wallet);
    let ata_rent = if operation == WriteOperation::WithdrawCollateral {
        match runner.read_rent_exemption(165, reserve_snapshot.slot()) {
            Ok(rent) => Some(rent),
            Err(code) => {
                print_incomplete_simulation("read_ata_rent", code.as_str());
                return;
            }
        }
    } else {
        None
    };

    let provisional_intent = WriteIntent::new(
        operation,
        Network::MainnetBeta,
        wallet.clone(),
        market.clone(),
        obligation.clone(),
        ObligationResolution::UseExisting {
            address: obligation.clone(),
        },
        reserve.clone(),
        reserve_snapshot.liquidity_mint().clone(),
        amount,
        FeeBound::new(5_000).expect("fee bound"),
        RentBound::new(10_000_000).expect("rent bound"),
        QuoteBounds::new(0, u64::MAX).expect("provisional bounds"),
        PolicyVersion(1),
        "kamino-cli-write-v1".to_string(),
    )
    .expect("provisional intent");
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let context = CollateralPlanContext {
        program_id: program_id.clone(),
        wallet_sol_balance,
        user_metadata_rent: None,
        obligation_rent: None,
        ata_rent,
        lookup_table_addresses: Vec::new(),
        lookup_table_accounts: Vec::new(),
        current_timestamp: Some(now_secs),
    };
    let plan = match operation {
        WriteOperation::DepositCollateral => runner.plan_klend_deposit(
            PlanKlendDepositCollateralTask::descriptor(),
            DepositPlanRequest {
                intent: provisional_intent,
                context,
            },
        ),
        WriteOperation::WithdrawCollateral => runner.plan_klend_withdraw(
            PlanKlendWithdrawCollateralTask::descriptor(),
            WithdrawPlanRequest {
                intent: provisional_intent,
                context,
            },
        ),
    };
    let plan = match plan {
        Ok(plan) => plan,
        Err(code) => {
            println!(
                "mainnet simulation smoke observation: status=incomplete_simulation stage=plan reason={} wallet={} market={} obligation={} reserve={} (no signature, no send)",
                code.as_str(),
                wallet.as_str(),
                market.as_str(),
                obligation.as_str(),
                reserve.as_str()
            );
            return;
        }
    };
    let instruction_kinds: Vec<String> = plan
        .instructions()
        .iter()
        .map(|instruction| format!("{:?}", instruction.kind()))
        .collect();

    let blockhash = match runner.latest_blockhash() {
        Ok(blockhash) => blockhash,
        Err(code) => {
            print_incomplete_simulation("get_latest_blockhash", code.as_str());
            return;
        }
    };
    let (message, digest) = match runner.compile_transaction(
        CompileTransactionTask::descriptor(),
        CompileRequest {
            plan,
            fee_payer: AccountId::new(wallet.as_str()),
            recent_blockhash: blockhash.blockhash,
            lookup_tables: Vec::new(),
        },
    ) {
        Ok(compiled) => compiled,
        Err(code) => {
            print_incomplete_simulation("compile", code.as_str());
            return;
        }
    };

    let simulation =
        match runner.simulate_transaction(SimulateTransactionTask::descriptor(), &message) {
            Ok(simulation @ SimulationOutcome::Passed { .. }) => simulation,
            Ok(SimulationOutcome::Failed {
                error,
                units_consumed,
            }) => {
                print_simulation_failed(error.as_str(), units_consumed);
                return;
            }
            Err(code) => {
                print_incomplete_simulation("simulate", code.as_str());
                return;
            }
        };

    let methods = methods.borrow();
    assert!(
        methods.iter().any(|method| method == "getLatestBlockhash"),
        "simulation smoke must fetch a fresh blockhash"
    );
    assert!(
        methods.iter().any(|method| method == "simulateTransaction"),
        "simulation smoke must call simulateTransaction"
    );
    assert!(
        !methods.iter().any(|method| method == "sendTransaction"),
        "simulation smoke must not call sendTransaction"
    );
    assert!(
        !methods
            .iter()
            .any(|method| method == "getSignatureStatuses"),
        "simulation smoke must not poll transaction signatures"
    );

    println!(
        "mainnet simulation smoke observation: status=passed wallet={} market={} obligation={} reserve={} operation={:?} instructions={instruction_kinds:?} message_bytes={} digest={} outcome={simulation:?} rpc_methods={methods:?}",
        wallet.as_str(),
        market.as_str(),
        obligation.as_str(),
        reserve.as_str(),
        operation,
        message.len(),
        digest.to_hex()
    );
    println!("mainnet simulation smoke ok: unsigned simulation passed (no signature, no send)");
}
