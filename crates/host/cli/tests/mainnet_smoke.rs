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

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kamino_agent_data::contracts::*;
use kamino_agent_data::shapes::*;
use kamino_agent_host::{
    DEFAULT_CONFIG_ID, Host, HostCommand, HostConfig, HostIo, HostRequest, HostRetryPolicy,
    HostStatus, RealTaskRunner, SystemClock,
};
use kamino_agent_plugin_store::LocalStore;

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
