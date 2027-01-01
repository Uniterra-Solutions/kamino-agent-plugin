//! T27 formal CLI wiring acceptance for the four position commands.
//!
//! Every case drives the same argv -> Host entry through the real K public
//! observed reader/planner and T24 simulation evidence validation, with T05
//! scripted transports, fixed clock, temp store and isolated signer. Business
//! failures always seal exactly one stdout report and exit 1 with empty stderr;
//! syntax errors exit 2 on stderr only; simulations are zero-effect.

mod position_support;

#[path = "../src/position_cli.rs"]
mod position_cli;

#[rustfmt::skip]
#[path = "position_cases/deposit.rs"]
mod deposit;

#[path = "position_cases/withdraw.rs"]
mod withdraw;

#[path = "position_cases/repay.rs"]
mod repay;

#[path = "position_cases/borrow.rs"]
mod borrow;

#[path = "position_cases/mainnet.rs"]
mod mainnet;

use std::time::Duration;

use base64::Engine as _;

use serde_json::{Value, json};
use uniclaviger_component_task_contract::contracts::TaskContract;
use uniclaviger_data::contracts::{AddressCandidate, ProcessResult, RenderedOutput};
use uniclaviger_data::position::{
    PositionError, PositionStatus, PositionTaskResult, WithdrawAmount,
};
use uniclaviger_data::shapes::{
    Network, RequestId, Revision, SafeError, SafeErrorCode, Scope, Timestamp, WalletAddress,
};
use uniclaviger_host::{
    HostIo, HostRetryPolicy, HostStatus, PositionHostOutcome, PositionNonceSource, RealTaskRunner,
};
use uniclaviger_rpc::PositionReadEndpoint;
use uniclaviger_terminal::parse_position_argv;

use position_cli::{
    CliTerminal, HostDependencies, KlendPlannerAdapter, run_with, run_with_env,
};
use position_support::rpc::{
    fixture_plan_evidence, fixture_post_accounts, observed_position_fixture,
    push_observed_read_preamble,
};
use position_support::*;

const ENDPOINT: &str = "https://rpc.position-cli.invalid/rpc";
const COMMON_FIXTURE: &str = "klend/position/common.json";
const COMMON_WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const OBLIGATION: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const TARGET_RESERVE: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const DEPOSIT_RESERVE: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";
const BORROW_FEE_RESERVE: &str = "5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR";

struct FixedNonce {
    calls: usize,
}

impl FixedNonce {
    fn new() -> Self {
        Self { calls: 0 }
    }
}

impl PositionNonceSource for FixedNonce {
    fn next_nonce(&mut self, now: Timestamp) -> String {
        assert_eq!(now.as_millis(), FIXED_NOW_MILLIS);
        self.calls += 1;
        FIXED_NONCE.to_string()
    }
}

struct CapturingFailIo {
    outputs: Vec<RenderedOutput>,
    diagnostics: Vec<String>,
    fail_write: bool,
}

impl CapturingFailIo {
    fn new(fail_write: bool) -> Self {
        Self {
            outputs: Vec::new(),
            diagnostics: Vec::new(),
            fail_write,
        }
    }
}

impl HostIo for CapturingFailIo {
    fn read_address(&mut self) -> ProcessResult<AddressCandidate> {
        ProcessResult::Refused(SafeError::new(
            SafeErrorCode::InvalidInput,
            "not used in position CLI test",
        ))
    }

    fn write_output(&mut self, rendered: &RenderedOutput) -> ProcessResult<()> {
        if self.fail_write {
            return ProcessResult::Failed(SafeError::new(
                SafeErrorCode::OutputFailed,
                "injected output write failure",
            ));
        }
        self.outputs.push(rendered.clone());
        ProcessResult::Completed(())
    }

    fn write_diagnostic(&mut self, message: &str) -> ProcessResult<()> {
        self.diagnostics.push(message.to_string());
        ProcessResult::Completed(())
    }
}

struct CliCapture {
    outcome: PositionHostOutcome,
    io: ScriptedHostIo,
    rpc: ScriptedRpc,
    nonce: FixedNonce,
}

fn action_command(action: ActionFixture) -> (&'static str, &'static str, &'static str) {
    match action {
        ActionFixture::Deposit => (COMMON_FIXTURE, TARGET_RESERVE, "deposit-collateral"),
        ActionFixture::Withdraw => (COMMON_FIXTURE, DEPOSIT_RESERVE, "withdraw-collateral"),
        ActionFixture::Repay => (COMMON_FIXTURE, BORROW_FEE_RESERVE, "repay"),
        ActionFixture::Borrow => (COMMON_FIXTURE, TARGET_RESERVE, "borrow"),
    }
}

#[derive(Clone, Copy)]
enum ActionFixture {
    Deposit,
    Withdraw,
    Repay,
    Borrow,
}

fn base_argv(action: ActionFixture, wallet: Option<&str>, json: bool) -> Vec<String> {
    let (_, reserve, command) = action_command(action);
    let mut argv: Vec<String> = vec![
        command.to_string(),
        "--market".to_string(),
        MARKET.to_string(),
        "--reserve".to_string(),
        reserve.to_string(),
        "--obligation".to_string(),
        OBLIGATION.to_string(),
    ];
    if let Some(wallet) = wallet {
        argv.push("--wallet".to_string());
        argv.push(wallet.to_string());
    }
    match action {
        ActionFixture::Deposit => {
            argv.push("--liquidity-base-units".to_string());
            argv.push("1000".to_string());
        }
        ActionFixture::Withdraw => {
            argv.push("--collateral-base-units".to_string());
            argv.push("1000000".to_string());
        }
        ActionFixture::Repay => {
            argv.push("--liquidity-base-units".to_string());
            argv.push("40".to_string());
        }
        ActionFixture::Borrow => {
            argv.push("--liquidity-base-units".to_string());
            argv.push("100".to_string());
        }
    }
    if json {
        argv.push("--json".to_string());
    }
    argv
}

fn target_ata_amount(action: ActionFixture) -> Option<u64> {
    match action {
        ActionFixture::Deposit | ActionFixture::Repay => Some(10_000_000_000),
        ActionFixture::Withdraw | ActionFixture::Borrow => None,
    }
}

fn parse_request(argv: &[String], wallet: &str) -> uniclaviger_data::position::PositionRequest {
    match parse_position_argv(argv, None, None) {
        uniclaviger_terminal::PositionParseOutcome::Parsed(parsed) => {
            let request = parsed.request().clone();
            if request.wallet().is_some() {
                request
            } else {
                uniclaviger_data::position::PositionRequest::new(
                    request.scope().clone(),
                    Some(WalletAddress::parse(wallet).unwrap()),
                    request.market().clone(),
                    request.obligation().cloned(),
                    request.reserve().clone(),
                    request.action(),
                    request.mode(),
                )
                .unwrap()
            }
        }
        other => panic!("expected parsed request, got {other:?}"),
    }
}

fn prepare_rpc_for_action(
    action: ActionFixture,
    argv: &[String],
    wallet: &str,
    fee: u64,
    rent_override: Option<u64>,
) -> (ScriptedRpc, uniclaviger_data::position::PositionPlan) {
    prepare_rpc_for_action_inner(action, argv, wallet, fee, rent_override, false)
}

fn prepare_rpc_for_action_inner(
    action: ActionFixture,
    argv: &[String],
    wallet: &str,
    fee: u64,
    rent_override: Option<u64>,
    corrupt_simulation: bool,
) -> (ScriptedRpc, uniclaviger_data::position::PositionPlan) {
    let (fixture, target_reserve, _) = action_command(action);
    let request = parse_request(argv, wallet);
    let (lookup, program_accounts, _present) = observed_position_fixture(
        fixture,
        target_reserve,
        Some(wallet),
        target_ata_amount(action),
    );
    let (_snapshot, plan, _evidence, required) =
        fixture_plan_evidence(&request, &lookup, &program_accounts);
    let rpc = ScriptedRpc::empty(ENDPOINT);
    rpc.set_account_lookup(lookup, program_accounts);
    push_observed_read_preamble(&rpc, FIXED_SLOT, 1_700_000_000);
    rpc.push_http_json(
        "getLatestBlockhash",
        200,
        json!({
            "context": {"slot": FIXED_SLOT},
            "value": {
                "blockhash": FIXED_BLOCKHASH,
                "lastValidBlockHeight": FIXED_LAST_VALID_BLOCK_HEIGHT,
            },
        }),
    );
    rpc.push_http_json(
        "getFeeForMessage",
        200,
        json!({"context": {"slot": FIXED_SLOT}, "value": fee}),
    );
    let rent_value = rent_override.unwrap_or(0);
    for estimate in plan.rent() {
        let lamports = if rent_override.is_some() {
            rent_value
        } else {
            estimate.lamports()
        };
        rpc.push_http_json("getMinimumBalanceForRentExemption", 200, json!(lamports));
    }
    let mut post_accounts = fixture_post_accounts(&plan, &required, FIXED_SLOT);
    if corrupt_simulation {
        if let Some(first) = post_accounts.first_mut() {
            if let Some(object) = first.as_object_mut() {
                object.insert("data".to_string(), json!(["AQ==", "base64"]));
            }
        }
    }
    rpc.push_http_json(
        "simulateTransaction",
        200,
        json!({
            "context": {"slot": FIXED_SLOT},
            "value": {
                "err": null,
                "logs": [],
                "unitsConsumed": 12345u64,
                "accounts": post_accounts,
            },
        }),
    );
    (rpc, plan)
}

fn run_real(
    root: &TempRoot,
    action: ActionFixture,
    argv: &[String],
    wallet: &str,
    fee: u64,
    rent_override: Option<u64>,
) -> CliCapture {
    let (rpc, _plan) = prepare_rpc_for_action(action, argv, wallet, fee, rent_override);
    run_real_with_rpc(root, argv, rpc, HostRetryPolicy::standard())
}

fn run_real_with_rpc(
    root: &TempRoot,
    argv: &[String],
    rpc: ScriptedRpc,
    retry_policy: HostRetryPolicy,
) -> CliCapture {
    let mut tasks = RealTaskRunner::offline(root.store());
    let clock = TestClock::standard();
    let mut io = ScriptedHostIo::new();
    let mut planner = KlendPlannerAdapter;
    let mut nonce = FixedNonce::new();
    let terminal = run_with(
        argv,
        None,
        HostDependencies {
            tasks: &mut tasks,
            clock: &clock,
            io: &mut io,
            read_transport: Box::new(rpc.read_transport()),
            tx_transport: Box::new(rpc.tx_transport()),
            retry_policy,
            sleeper: Box::new(RecordingSleeper::new()),
            store: root.store(),
            planner: &mut planner,
            nonce: &mut nonce,
            request_id: RequestId(FIXED_REQUEST_ID.to_string()),
        },
    );
    let outcome = match terminal {
        CliTerminal::Hosted(outcome) => outcome,
        CliTerminal::Exit {
            code,
            stdout,
            stderr,
        } => panic!("expected hosted run, got exit {code} stdout={stdout} stderr={stderr}"),
    };
    CliCapture {
        outcome,
        io,
        rpc,
        nonce,
    }
}

fn output_content(run: &CliCapture) -> &str {
    run.io
        .outputs
        .first()
        .map(|output| output.content.as_str())
        .unwrap_or("")
}

fn assert_single_delivery(run: &CliCapture, expected_exit: u8) {
    assert_eq!(run.outcome.status, HostStatus::Reported);
    assert!(run.outcome.output_written);
    assert_eq!(run.io.outputs.len(), 1, "exactly one stdout document");
    run.io.assert_no_prompts();
    assert_eq!(
        position_outcome_exit_code(&run.outcome),
        expected_exit,
        "outcome status={:?} report status={:?} error={:?} errors={:?} task_order={:?}",
        run.outcome.status,
        run.outcome.report.as_ref().map(|r| r.status()),
        run.outcome.report.as_ref().and_then(|r| r.error()),
        run.outcome.errors,
        run.outcome.task_order
    );
    assert_eq!(
        run.outcome.acquired_resources.len(),
        run.outcome.released_resources.len()
    );
    for resource in &run.outcome.acquired_resources {
        assert!(run.outcome.released_resources.contains(resource));
    }
    run.rpc.assert_single_endpoint(ENDPOINT);
    assert!(run.rpc.sent_transaction_bytes().is_empty());
    assert!(
        !run.rpc
            .methods()
            .iter()
            .any(|method| method == "getSignatureStatuses")
    );
}

fn assert_simulated_report(run: &CliCapture, json_output: bool, _simulate_only: bool) {
    assert_single_delivery(run, 0);
    let report = run.outcome.report.as_ref().expect("simulated report");
    assert_eq!(report.status(), PositionStatus::Simulated);
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.error().is_none());
    assert!(report.simulation().is_some());
    assert!(report.confirmation_digest().is_some());
    assert_eq!(run.nonce.calls, 1);
    let content = output_content(run);
    assert!(!content.is_empty());
    assert!(content.contains("tx-output/v2"));
    assert!(content.contains("simulated"));
    if json_output {
        let document: Value = serde_json::from_str(content).expect("JSON output");
        assert_eq!(document["schemaVersion"], "tx-output/v2");
        assert_eq!(document["status"], "simulated");
        assert_eq!(document["submitted"], false);
        assert_eq!(document["mode"], "simulate");
        assert!(document["confirmationDigest"].as_str().is_some());
        assert!(document["simulation"].is_object());
    } else {
        assert!(content.contains("Status: simulated"));
    }
    let methods = run.rpc.methods();
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "simulateTransaction")
            .count(),
        1
    );
    assert!(methods.iter().any(|method| method == "getProgramAccounts"));
    assert!(methods.iter().any(|method| method == "getAccountInfo"));
    assert!(methods.iter().any(|method| method == "getLatestBlockhash"));
    assert!(methods.iter().any(|method| method == "getFeeForMessage"));
    assert!(methods.iter().any(|method| method == "simulateTransaction"));
    assert!(
        run.outcome.task_order.contains(
            &uniclaviger_component_task_contract::contracts::ReadPositionSnapshotTask::descriptor()
                .kind
        )
    );
    assert!(run.outcome.task_order.contains(
        &uniclaviger_component_task_contract::contracts::PositionPlannerTask::descriptor().kind
    ));
    assert!(
        run.outcome.task_order.contains(
            &uniclaviger_component_task_contract::contracts::ProjectPositionOutputTask::descriptor(
            )
            .kind
        )
    );
}

#[test]
fn four_commands_default_and_simulate_only_text_and_json_simulate_with_zero_effects() {
    for action in [
        ActionFixture::Deposit,
        ActionFixture::Withdraw,
        ActionFixture::Repay,
        ActionFixture::Borrow,
    ] {
        for simulate_only in [false, true] {
            for json_output in [false, true] {
                let mut argv = base_argv(action, Some(COMMON_WALLET), json_output);
                argv.push("--rpc-url".to_string());
                argv.push(ENDPOINT.to_string());
                if simulate_only {
                    argv.push("--simulate-only".to_string());
                }
                let root = TempRoot::new("t27-cli-matrix");
                let run = run_real(&root, action, &argv, COMMON_WALLET, 5_000, None);
                assert_simulated_report(&run, json_output, simulate_only);
            }
        }
    }
}

#[test]
fn binding_wallet_matches_explicit_wallet_and_explicit_wallet_never_touches_binding() {
    let root = TempRoot::new("t27-cli-wallet");
    let bound = WalletAddress::parse(COMMON_WALLET).unwrap();
    let scope = Scope::new("default", Network::MainnetBeta);
    assert!(matches!(
        bind_wallet(&root, &scope, Revision::INITIAL, &bound),
        uniclaviger_data::contracts::StoreWriteResult::Applied(_)
    ));
    let before = read_binding(&root, &scope);
    let files_before = root.snapshot_files();

    for action in [
        ActionFixture::Deposit,
        ActionFixture::Withdraw,
        ActionFixture::Repay,
        ActionFixture::Borrow,
    ] {
        for simulate_only in [false, true] {
            for json_output in [false, true] {
                let mut argv = base_argv(action, None, json_output);
                argv.push("--rpc-url".to_string());
                argv.push(ENDPOINT.to_string());
                if simulate_only {
                    argv.push("--simulate-only".to_string());
                }
                let root = TempRoot::new("t27-cli-bind");
                let _ = bind_wallet(&root, &scope, Revision::INITIAL, &bound);
                let run = run_real(&root, action, &argv, COMMON_WALLET, 5_000, None);
                assert_simulated_report(&run, json_output, simulate_only);
                assert_eq!(
                    run.outcome.report.as_ref().unwrap().wallet_opt(),
                    Some(&bound)
                );
            }
        }
    }
    assert_eq!(read_binding(&root, &scope), before);

    // An explicit wallet in a different scope with a corrupt binding never
    // reads or modifies that binding.
    let corrupt_root = TempRoot::new("t27-cli-explicit");
    corrupt_root.write_file("default/mainnet-beta.json", b"{not-json");
    let snapshot_before = corrupt_root.snapshot_files();
    let mut argv = base_argv(ActionFixture::Deposit, Some(COMMON_WALLET), true);
    argv.push("--rpc-url".to_string());
    argv.push(ENDPOINT.to_string());
    let run = run_real(
        &corrupt_root,
        ActionFixture::Deposit,
        &argv,
        COMMON_WALLET,
        5_000,
        None,
    );
    assert_simulated_report(&run, true, false);
    let snapshot_after = corrupt_root.snapshot_files();
    let binding_before = snapshot_before
        .iter()
        .find(|file| file.relative_path == "default/mainnet-beta.json")
        .unwrap();
    let binding_after = snapshot_after
        .iter()
        .find(|file| file.relative_path == "default/mainnet-beta.json")
        .unwrap();
    assert_eq!(binding_before, binding_after);
    let _ = files_before;
}

#[test]
fn early_refusal_no_wallet_planner_error_and_unauthorized_execute_are_sealed_exit_1() {
    // With no wallet and no binding the Host still seals one report and exit 1.
    let root = TempRoot::new("t27-cli-early");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    let argv = vec![
        "deposit-collateral".to_string(),
        "--market".to_string(),
        MARKET.to_string(),
        "--reserve".to_string(),
        TARGET_RESERVE.to_string(),
        "--liquidity-base-units".to_string(),
        "1000".to_string(),
        "--rpc-url".to_string(),
        ENDPOINT.to_string(),
        "--json".to_string(),
    ];
    let run = run_real_with_rpc(&root, &argv, rpc, HostRetryPolicy::standard());
    assert_single_delivery(&run, 1);
    let report = run.outcome.report.as_ref().unwrap();
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(
        report.error(),
        Some(PositionError::UnsupportedConfiguration)
    );
    assert_eq!(report.submitted(), Some(false));
    assert!(report.mint_opt().is_none());
    assert!(!report.missing_reasons().is_empty());
    run.rpc.assert_no_calls();

    // Planner original error code is preserved in a sealed refusal report.
    let mut argv = base_argv(ActionFixture::Repay, Some(COMMON_WALLET), true);
    argv.push("--rpc-url".to_string());
    argv.push(ENDPOINT.to_string());
    let deposit_or_repay = "1000000000000".to_string();
    let amount_index = argv
        .iter()
        .position(|arg| arg == "--liquidity-base-units")
        .unwrap()
        + 1;
    argv[amount_index] = deposit_or_repay;
    let request = parse_request(&argv, COMMON_WALLET);
    let (lookup, program_accounts, _) = observed_position_fixture(
        COMMON_FIXTURE,
        BORROW_FEE_RESERVE,
        Some(COMMON_WALLET),
        Some(10_000_000_000),
    );
    let rpc = ScriptedRpc::empty(ENDPOINT);
    rpc.set_account_lookup(lookup, program_accounts);
    push_observed_read_preamble(&rpc, FIXED_SLOT, 1_700_000_000);
    let _ = request;
    let run = run_real_with_rpc(&root, &argv, rpc, HostRetryPolicy::standard());
    assert_single_delivery(&run, 1);
    let report = run.outcome.report.as_ref().unwrap();
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(
        report.error().map(|error| error.code()),
        Some("RepayExceedsDebt")
    );
    assert!(
        !run.rpc
            .methods()
            .iter()
            .any(|method| method == "simulateTransaction")
    );
    assert!(
        root.snapshot_files()
            .iter()
            .all(|file| !file.relative_path.contains("position-previews"))
    );

    // Unauthorized execute is refused at policy time with zero RPC or preview.
    let exec_root = TempRoot::new("t27-cli-exec");
    let mut argv = base_argv(ActionFixture::Deposit, Some(COMMON_WALLET), true);
    argv.push("--rpc-url".to_string());
    argv.push(ENDPOINT.to_string());
    argv.push("--execute".to_string());
    argv.push("--confirm-digest".to_string());
    argv.push("ab".repeat(32));
    let rpc = ScriptedRpc::empty(ENDPOINT);
    let run = run_real_with_rpc(&exec_root, &argv, rpc, HostRetryPolicy::standard());
    assert_single_delivery(&run, 1);
    let report = run.outcome.report.as_ref().unwrap();
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.error(), Some(PositionError::ExecutionDisabled));
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert_eq!(run.nonce.calls, 0);
    run.rpc.assert_no_calls();
    assert!(
        exec_root
            .snapshot_files()
            .iter()
            .all(|file| !file.relative_path.contains("position-previews"))
    );
}

#[test]
fn read_rate_limit_and_timeout_are_bounded_and_sealed_on_one_endpoint() {
    let root = TempRoot::new("t27-cli-retry");
    // One timeout then success on the same endpoint simulates normally.
    let mut argv = base_argv(ActionFixture::Deposit, Some(COMMON_WALLET), true);
    argv.push("--rpc-url".to_string());
    argv.push(ENDPOINT.to_string());
    let (rpc, _plan) =
        prepare_rpc_for_action(ActionFixture::Deposit, &argv, COMMON_WALLET, 5_000, None);
    // Replace the lookup fallback for getProgramAccounts with one explicit
    // timeout; the next call falls back to the fixture program accounts.
    rpc.push_transport_error("getProgramAccounts", ScriptResponse::TransportTimeout);
    let run = run_real_with_rpc(&root, &argv, rpc, HostRetryPolicy::standard());
    assert_simulated_report(&run, true, false);
    assert_eq!(
        run.rpc
            .methods()
            .iter()
            .filter(|method| method.as_str() == "getProgramAccounts")
            .count(),
        2
    );

    // Exhausted timeouts and 429s seal a refusal report with zero tx effects.
    for timeout in [true, false] {
        let rpc = ScriptedRpc::empty(ENDPOINT);
        let (lookup, program_accounts, _) = observed_position_fixture(
            COMMON_FIXTURE,
            TARGET_RESERVE,
            Some(COMMON_WALLET),
            Some(10_000_000_000),
        );
        rpc.set_account_lookup(lookup, program_accounts);
        push_observed_read_preamble(&rpc, FIXED_SLOT, 1_700_000_000);
        for _ in 0..2 {
            if timeout {
                rpc.push_transport_error("getProgramAccounts", ScriptResponse::TransportTimeout);
            } else {
                rpc.push_http_body("getProgramAccounts", 429, "{}");
            }
        }
        let run = run_real_with_rpc(
            &root,
            &argv,
            rpc,
            HostRetryPolicy::new(1, Duration::from_millis(10), Duration::from_millis(50)),
        );
        assert_single_delivery(&run, 1);
        let report = run.outcome.report.as_ref().unwrap();
        assert_eq!(report.status(), PositionStatus::Refused);
        assert_eq!(report.error(), Some(PositionError::SnapshotIncomplete));
        assert_eq!(
            run.rpc
                .methods()
                .iter()
                .filter(|method| method.as_str() == "getProgramAccounts")
                .count(),
            2
        );
        assert!(
            !run.rpc
                .methods()
                .iter()
                .any(|method| method == "simulateTransaction")
        );
    }
}

#[test]
fn fee_rent_quote_failures_refuse_before_simulation_and_store() {
    let root = TempRoot::new("t27-cli-fee-rent");
    let mut argv = base_argv(ActionFixture::Deposit, Some(COMMON_WALLET), true);
    argv.push("--rpc-url".to_string());
    argv.push(ENDPOINT.to_string());
    let run = run_real(
        &root,
        ActionFixture::Deposit,
        &argv,
        COMMON_WALLET,
        5_001,
        None,
    );
    assert_single_delivery(&run, 1);
    let report = run.outcome.report.as_ref().unwrap();
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.error(), Some(PositionError::FeeExceeded));
    assert_eq!(run.nonce.calls, 0);
    assert!(
        !run.rpc
            .methods()
            .iter()
            .any(|method| method == "simulateTransaction")
    );
    assert!(
        root.snapshot_files()
            .iter()
            .all(|file| !file.relative_path.contains("position-previews"))
    );

    // Rent bound failure is refused before simulateTransaction.
    let rent_root = TempRoot::new("t27-cli-rent");
    let mut argv = base_argv(ActionFixture::Borrow, Some(COMMON_WALLET), true);
    argv.push("--rpc-url".to_string());
    argv.push(ENDPOINT.to_string());
    let run = run_real(
        &rent_root,
        ActionFixture::Borrow,
        &argv,
        COMMON_WALLET,
        5_000,
        Some(10_000_001),
    );
    assert_single_delivery(&run, 1);
    let report = run.outcome.report.as_ref().unwrap();
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(
        report.error().map(|error| error.code()),
        Some("BoundsExceeded")
    );
    assert!(
        !run.rpc
            .methods()
            .iter()
            .any(|method| method == "simulateTransaction")
    );
}

#[test]
fn store_and_output_write_failures_preserve_sealed_evidence_and_safe_diagnostic() {
    // Preview store failure still reports simulated with no usable digest.
    let store_root = TempRoot::new("t27-cli-store");
    store_root.write_file("position-previews", b"blocked");
    let mut argv = base_argv(ActionFixture::Deposit, Some(COMMON_WALLET), true);
    argv.push("--rpc-url".to_string());
    argv.push(ENDPOINT.to_string());
    let run = run_real(
        &store_root,
        ActionFixture::Deposit,
        &argv,
        COMMON_WALLET,
        5_000,
        None,
    );
    assert_single_delivery(&run, 0);
    let report = run.outcome.report.as_ref().unwrap();
    assert_eq!(report.status(), PositionStatus::Simulated);
    assert!(report.confirmation_digest().is_none());
    assert!(
        report
            .warnings()
            .iter()
            .any(|warning| warning == "PreviewUnavailable")
    );

    // Output write failure after a sealed report keeps report/rendered and
    // emits one safe diagnostic line without a second stdout document.
    let fail_root = TempRoot::new("t27-cli-write-fail");
    let (rpc, _plan) =
        prepare_rpc_for_action(ActionFixture::Deposit, &argv, COMMON_WALLET, 5_000, None);
    let mut tasks = RealTaskRunner::offline(fail_root.store());
    let clock = TestClock::standard();
    let mut io = CapturingFailIo::new(true);
    let mut planner = KlendPlannerAdapter;
    let mut nonce = FixedNonce::new();
    let terminal = run_with(
        &argv,
        None,
        HostDependencies {
            tasks: &mut tasks,
            clock: &clock,
            io: &mut io,
            read_transport: Box::new(rpc.read_transport()),
            tx_transport: Box::new(rpc.tx_transport()),
            retry_policy: HostRetryPolicy::standard(),
            sleeper: Box::new(RecordingSleeper::new()),
            store: fail_root.store(),
            planner: &mut planner,
            nonce: &mut nonce,
            request_id: RequestId(FIXED_REQUEST_ID.to_string()),
        },
    );
    let outcome = match terminal {
        CliTerminal::Hosted(outcome) => outcome,
        _ => panic!("expected hosted outcome"),
    };
    assert_eq!(outcome.status, HostStatus::OutputFailed);
    assert!(outcome.report.is_some(), "sealed report is preserved");
    assert!(
        outcome.rendered.is_some(),
        "projected document is preserved"
    );
    assert!(!outcome.output_written);
    assert!(io.outputs.is_empty(), "no partial stdout document");
    assert_eq!(io.diagnostics.len(), 1);
    assert!(io.diagnostics[0].contains("could not be written"));
    assert_eq!(position_outcome_exit_code(&outcome), 1);
}

#[test]
fn simulation_evidence_mismatch_is_simulation_failed_with_sealed_report() {
    let root = TempRoot::new("t27-cli-sim-mismatch");
    let mut argv = base_argv(ActionFixture::Deposit, Some(COMMON_WALLET), true);
    argv.push("--rpc-url".to_string());
    argv.push(ENDPOINT.to_string());
    let (rpc, _plan) = prepare_rpc_for_action_inner(
        ActionFixture::Deposit,
        &argv,
        COMMON_WALLET,
        5_000,
        None,
        true,
    );
    let run = run_real_with_rpc(&root, &argv, rpc, HostRetryPolicy::standard());
    assert_single_delivery(&run, 1);
    let report = run
        .outcome
        .report
        .as_ref()
        .expect("simulation failure report");
    assert_eq!(report.status(), PositionStatus::SimulationFailed);
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert_eq!(run.nonce.calls, 0);
    assert!(
        report
            .error()
            .is_some_and(|error| error.code() == "SimulationFailed"),
        "unexpected error {:?}",
        report.error()
    );
    assert!(
        root.snapshot_files()
            .iter()
            .all(|file| !file.relative_path.contains("position-previews"))
    );
}

#[test]
fn syntax_errors_exit_2_on_stderr_before_store_or_rpc() {
    let root = TempRoot::new("t27-cli-syntax");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    let mut tasks = RealTaskRunner::offline(root.store());
    let clock = TestClock::standard();
    let mut io = ScriptedHostIo::new();
    let mut planner = KlendPlannerAdapter;
    let mut nonce = FixedNonce::new();
    for argv in [
        vec![
            "repay".to_string(),
            "--liquidity-base-units".to_string(),
            "0".to_string(),
        ],
        vec![
            "deposit-collateral".to_string(),
            "--market".to_string(),
            MARKET.to_string(),
            "--reserve".to_string(),
            TARGET_RESERVE.to_string(),
            "--liquidity-base-units".to_string(),
            "1".to_string(),
            "--execute".to_string(),
        ],
        vec![
            "borrow".to_string(),
            "--market".to_string(),
            MARKET.to_string(),
            "--reserve".to_string(),
            TARGET_RESERVE.to_string(),
            "--liquidity-base-units".to_string(),
            "1".to_string(),
            "--yes".to_string(),
        ],
    ] {
        let terminal = run_with(
            &argv,
            None,
            HostDependencies {
                tasks: &mut tasks,
                clock: &clock,
                io: &mut io,
                read_transport: Box::new(rpc.read_transport()),
                tx_transport: Box::new(rpc.tx_transport()),
                retry_policy: HostRetryPolicy::standard(),
                sleeper: Box::new(RecordingSleeper::new()),
                store: root.store(),
                planner: &mut planner,
                nonce: &mut nonce,
                request_id: RequestId(FIXED_REQUEST_ID.to_string()),
            },
        );
        match terminal {
            CliTerminal::Exit {
                code,
                stdout,
                stderr,
            } => {
                assert_eq!(code, 2);
                assert!(stdout.is_empty());
                assert!(!stderr.is_empty());
            }
            _ => panic!("expected syntax exit for {argv:?}"),
        }
    }
    rpc.assert_no_calls();
    io.assert_no_prompts();
}

// ---------------------------------------------------------------------------
// T28 public mainnet real-vector replay and complete feasible-vector evidence.
// ---------------------------------------------------------------------------

struct RecordedRun {
    outcome: PositionHostOutcome,
    io: ScriptedHostIo,
    replay: mainnet::ReplayHandle,
    signer_stats: SignerStats,
}

fn run_recorded_case(
    root: &TempRoot,
    case: &mainnet::RecordedCase,
    exchanges: Vec<mainnet::RecordedExchange>,
    simulate_only: bool,
) -> RecordedRun {
    let replay = mainnet::ReplayHandle::new(case.source_endpoint.clone(), exchanges);
    let key = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
    let socket_text = signer
        .path()
        .to_str()
        .expect("utf8 fake signer socket path")
        .to_string();
    let endpoint = PositionReadEndpoint::parse(&case.source_endpoint)
        .expect("recorded source endpoint is a valid mainnet endpoint");
    let mut tasks = RealTaskRunner::production_d1_b(
        root.store(),
        endpoint,
        Box::new(replay.tx_transport()),
        Some(signer.socket_path()),
    );
    let clock = TestClock::standard();
    let mut io = ScriptedHostIo::new();
    let mut planner = KlendPlannerAdapter;
    let mut nonce = FixedNonce::new();
    let mut argv = case.argv.clone();
    if simulate_only {
        argv.push("--simulate-only".to_string());
    }
    argv.push("--rpc-url".to_string());
    argv.push(case.source_endpoint.clone());
    let terminal = run_with_env(
        &argv,
        None,
        Some(&socket_text),
        HostDependencies {
            tasks: &mut tasks,
            clock: &clock,
            io: &mut io,
            read_transport: Box::new(replay.read_transport()),
            tx_transport: Box::new(replay.tx_transport()),
            retry_policy: HostRetryPolicy::standard(),
            sleeper: Box::new(RecordingSleeper::new()),
            store: root.store(),
            planner: &mut planner,
            nonce: &mut nonce,
            request_id: RequestId(FIXED_REQUEST_ID.to_string()),
        },
    );
    let outcome = match terminal {
        CliTerminal::Hosted(outcome) => outcome,
        CliTerminal::Exit {
            code,
            stdout,
            stderr,
        } => {
            panic!("expected hosted recorded run, got exit {code} stdout={stdout} stderr={stderr}")
        }
    };
    let signer_stats = signer.stats();
    assert_eq!(signer_stats.connections, 0);
    assert_eq!(signer_stats.identity_calls, 0);
    assert_eq!(signer_stats.sign_calls, 0);
    assert!(signer.requests().is_empty());
    RecordedRun {
        outcome,
        io,
        replay,
        signer_stats,
    }
}

#[test]
fn mainnet_vector_manifest_preserves_real_recordings_and_expected_decisions() {
    mainnet::validate_manifest_shape();
    let manifest = mainnet::load_manifest();
    assert_eq!(
        manifest["sourceEndpoint"],
        "https://api.mainnet-beta.solana.com"
    );
    assert_eq!(manifest["secretMaterial"], false);
    let vector = &manifest["publicVector"];
    assert_eq!(vector["wallet"], COMMON_WALLET);
    assert_eq!(vector["market"], MARKET);
    assert_eq!(vector["obligation"], OBLIGATION);
    assert_eq!(vector["reserve"], DEPOSIT_RESERVE);
    let cases = mainnet::load_all_cases();
    for case in &cases {
        assert_eq!(case.public_vector, *vector);
        assert!(case.argv.contains(&"--json".to_string()));
        assert!(case.argv.contains(&case.command));
        assert_eq!(
            case.expected["incompleteSimulation"],
            Value::Bool(true),
            "{}",
            case.id
        );
        assert_eq!(case.expected["lastRpcMethod"], "getAccountInfo");
        assert_eq!(case.expected["exitCode"], 1);
        assert_eq!(case.expected["stderr"], "");
        assert_eq!(case.expected_output["schemaVersion"], "tx-output/v2");
        assert_eq!(case.expected_output["status"], "refused");
        assert_eq!(case.expected_output["submitted"], false);
        assert!(case.expected_output["signature"].is_null());
        assert!(case.expected_output["simulation"].is_null());
        assert!(!case.address_order.is_empty());
        assert!(case.recorded_slots["getSlot"].as_u64().is_some());
        assert!(
            case.recorded_slots["blockTimeUnixSeconds"]
                .as_i64()
                .is_some()
        );
        assert!(case.recorded_slots["scanSlot"].as_u64().is_some());
    }
    let complete = manifest["completeFeasibleVectors"]
        .as_array()
        .expect("four complete feasible vectors");
    assert_eq!(complete.len(), 4);
    let operations: std::collections::BTreeSet<&str> = complete
        .iter()
        .map(|entry| entry["operation"].as_str().expect("operation"))
        .collect();
    assert_eq!(
        operations,
        ["deposit", "borrow", "repay", "withdraw"]
            .into_iter()
            .collect()
    );
}

#[test]
fn recorded_mainnet_four_commands_replay_named_refusal_zero_effects_and_exact_output() {
    let cases = mainnet::load_all_cases();
    assert_eq!(cases.len(), 4);
    for case in &cases {
        for simulate_only in [false, true] {
            let root = TempRoot::new("t28-mainnet");
            let run = run_recorded_case(&root, case, case.exchanges.clone(), simulate_only);
            assert_eq!(run.outcome.status, HostStatus::Reported);
            assert!(run.outcome.output_written);
            assert_eq!(run.io.outputs.len(), 1, "exactly one stdout report");
            run.io.assert_no_prompts();
            assert_eq!(position_outcome_exit_code(&run.outcome), 1, "{}", case.id);
            assert_eq!(
                run.outcome.acquired_resources.len(),
                run.outcome.released_resources.len(),
                "all resources released"
            );
            let report = run.outcome.report.as_ref().expect("sealed report");
            assert_eq!(report.status(), PositionStatus::Refused);
            assert_eq!(
                report.error().map(|error| error.code()),
                Some("UnsupportedConfiguration")
            );
            assert_eq!(report.submitted(), Some(false));
            assert!(report.signature().is_none());
            assert!(report.simulation().is_none());
            let actual: Value = serde_json::from_str(&run.io.outputs[0].content)
                .expect("recorded refusal stdout is JSON");
            assert_eq!(
                actual, case.expected_output,
                "replayed output must match recorded expected output for {}",
                case.id
            );
            let methods = run.replay.methods();
            // T28 historical recordings contain the pre-T35 getSlot/
            // getBlockTime Host preamble which the formal single-batch read
            // no longer issues. The recorded prefix must still replay in its
            // original order; after it, only the historical compatibility
            // tail (post-capture optional reads and the single final batch) is
            // allowed. Complete new scripts belong to T37.
            let recorded_methods: Vec<String> = case
                .exchanges
                .iter()
                .filter(|exchange| !matches!(exchange.method.as_str(), "getSlot" | "getBlockTime"))
                .map(|exchange| exchange.method.clone())
                .collect();
            assert!(
                methods.len() >= recorded_methods.len(),
                "{}: recorded historical prefix must be consumed",
                case.id
            );
            assert_eq!(
                &methods[..recorded_methods.len()],
                recorded_methods.as_slice(),
                "{}",
                case.id
            );
            assert!(
                methods[recorded_methods.len()..]
                    .iter()
                    .all(|method| matches!(
                        method.as_str(),
                        "getAccountInfo" | "getMultipleAccounts"
                    )),
                "{}: only historical compatibility tail may follow the recording",
                case.id
            );
            assert_eq!(
                run.replay.remaining_exchanges(),
                0,
                "all recorded exchanges consumed"
            );
            let trace = run.replay.trace();
            let historical_last = recorded_methods
                .len()
                .checked_sub(1)
                .expect("recorded methods");
            let last = trace
                .get(historical_last)
                .expect("historical last recorded RPC");
            assert_eq!(
                last.method,
                case.expected["lastRpcMethod"]
                    .as_str()
                    .expect("last method")
            );
            assert_eq!(
                last.params[0].as_str(),
                Some(
                    case.expected["lastRpcAddress"]
                        .as_str()
                        .expect("last address")
                )
            );
            assert!(
                !methods.iter().any(|method| matches!(
                    method.as_str(),
                    "simulateTransaction" | "sendTransaction" | "getSignatureStatuses"
                )),
                "refusal must have zero simulate/send/status calls"
            );
            assert_eq!(run.replay.tx_calls(), Vec::<String>::new());
            assert_eq!(run.replay.sent_transaction_count(), 0);
            assert_eq!(run.signer_stats.connections, 0);
            assert_eq!(run.signer_stats.identity_calls, 0);
            assert_eq!(run.signer_stats.sign_calls, 0);
            assert_eq!(run.signer_stats.unknown_frames, 0);
            assert!(
                root.snapshot_files()
                    .iter()
                    .all(|file| !file.relative_path.contains("position-previews")),
                "refusal before simulation must not store previews"
            );
            println!(
                "t28 mainnet replay case={} simulate_only={} stdout_exit={} decision={} simulation=incomplete_simulation last_rpc={} last_address={} rpc_calls={} simulate_calls=0 signer_contacts=0 send_calls=0 status_calls=0",
                case.id,
                simulate_only,
                1,
                "UnsupportedConfiguration",
                last.method,
                last.params[0].as_str().unwrap_or(""),
                methods.len()
            );
        }
    }
}

#[test]
fn recorded_mainnet_local_counterexamples_missing_field_bad_slot_wrong_bytes_and_error_refuse() {
    let case = mainnet::load_case("deposit_1000");
    assert!(!case.exchanges.is_empty());

    let mutate_last_account =
        |label: &'static str, mutator: &dyn Fn(&mut Value), expected_code: &str| {
            let mut exchanges = case.exchanges.clone();
            let last_index = exchanges
                .iter()
                .rposition(|exchange| exchange.method == "getAccountInfo")
                .expect("last getAccountInfo");
            mutator(&mut exchanges[last_index].response);
            let root = TempRoot::new("t28-counter");
            let run = run_recorded_case(&root, &case, exchanges, true);
            assert_eq!(run.outcome.status, HostStatus::Reported, "{label}");
            assert!(run.outcome.output_written, "{label}");
            assert_eq!(run.io.outputs.len(), 1, "{label}: exactly one report");
            run.io.assert_no_prompts();
            assert_eq!(position_outcome_exit_code(&run.outcome), 1, "{label}");
            let report = run.outcome.report.as_ref().expect("counterexample report");
            assert_eq!(report.status(), PositionStatus::Refused, "{label}");
            assert_eq!(
                report.error().map(|error| error.code()),
                Some(expected_code),
                "{label}: named decision code"
            );
            assert_eq!(report.submitted(), Some(false), "{label}");
            assert!(report.signature().is_none(), "{label}");
            assert!(report.simulation().is_none(), "{label}");
            assert_eq!(run.replay.tx_calls(), Vec::<String>::new(), "{label}");
            assert_eq!(run.replay.sent_transaction_count(), 0, "{label}");
            assert_eq!(run.signer_stats.connections, 0, "{label}");
            assert_eq!(run.signer_stats.identity_calls, 0, "{label}");
            assert_eq!(run.signer_stats.sign_calls, 0, "{label}");
            let methods = run.replay.methods();
            assert!(
                !methods.iter().any(|method| matches!(
                    method.as_str(),
                    "simulateTransaction" | "sendTransaction" | "getSignatureStatuses"
                )),
                "{label}: zero tx/send/status calls"
            );
            let output: Value = serde_json::from_str(&run.io.outputs[0].content)
                .expect("counterexample stdout JSON");
            assert_eq!(output["status"], "refused", "{label}");
            assert_eq!(output["submitted"], false, "{label}");
            assert!(output["signature"].is_null(), "{label}");
        };

    // Missing field in a recorded public account response.
    mutate_last_account(
        "missing_field",
        &|response| {
            response["result"]["value"]
                .as_object_mut()
                .expect("recorded account value object")
                .remove("data");
        },
        "SnapshotIncomplete",
    );
    // Bad/non-numeric RPC context slot for a recorded public account.
    mutate_last_account(
        "bad_slot",
        &|response| {
            response["result"]["context"]["slot"] = json!("not-a-slot");
        },
        "SnapshotIncomplete",
    );

    // Wrong public account bytes: corrupt the recorded market discriminator.
    let mut wrong_bytes = case.exchanges.clone();
    let market_index = 4usize;
    assert_eq!(wrong_bytes[market_index].method, "getAccountInfo");
    let encoded = wrong_bytes[market_index].response["result"]["value"]["data"][0]
        .as_str()
        .expect("recorded market base64")
        .to_string();
    let mut data = base64::engine::general_purpose::STANDARD
        .decode(&encoded)
        .expect("market base64 decode");
    data[0] ^= 0xff;
    wrong_bytes[market_index].response["result"]["value"]["data"][0] =
        json!(base64::engine::general_purpose::STANDARD.encode(&data));
    let root = TempRoot::new("t28-counter-bytes");
    let run = run_recorded_case(&root, &case, wrong_bytes, false);
    assert_eq!(run.outcome.status, HostStatus::Reported);
    assert_eq!(position_outcome_exit_code(&run.outcome), 1);
    let report = run.outcome.report.as_ref().expect("wrong bytes report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(
        report.error().map(|error| error.code()),
        Some("ReserveMarketMismatch")
    );
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.simulation().is_none());
    assert_eq!(run.replay.tx_calls(), Vec::<String>::new());
    assert_eq!(run.replay.sent_transaction_count(), 0);
    assert_eq!(run.signer_stats.connections, 0);
    assert!(!run.replay.methods().iter().any(|method| matches!(
        method.as_str(),
        "simulateTransaction" | "sendTransaction" | "getSignatureStatuses"
    )));

    // Recorded account source returns an RPC refusal/error body.
    mutate_last_account(
        "rpc_refusal",
        &|response| {
            *response = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "error": {"code": 429, "message": "Connection rate limits exceeded"}
            });
        },
        "SnapshotIncomplete",
    );
}

#[test]
fn four_complete_feasible_vectors_prove_simulate_transaction_and_zero_signer_send_status() {
    for action in [
        ActionFixture::Deposit,
        ActionFixture::Withdraw,
        ActionFixture::Repay,
        ActionFixture::Borrow,
    ] {
        let root = TempRoot::new("t28-feasible");
        let mut argv = base_argv(action, Some(COMMON_WALLET), true);
        argv.push("--rpc-url".to_string());
        argv.push(ENDPOINT.to_string());
        let (rpc, plan) = prepare_rpc_for_action(action, &argv, COMMON_WALLET, 5_000, None);
        assert!(!plan.instructions().is_empty());
        let key = RuntimeKey::generate();
        let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
        let socket_text = signer
            .path()
            .to_str()
            .expect("utf8 fake signer socket path")
            .to_string();
        let endpoint = PositionReadEndpoint::parse(ENDPOINT).expect("test endpoint");
        let mut tasks = RealTaskRunner::production_d1_b(
            root.store(),
            endpoint,
            Box::new(rpc.tx_transport()),
            Some(signer.socket_path()),
        );
        let clock = TestClock::standard();
        let mut io = ScriptedHostIo::new();
        let mut planner = KlendPlannerAdapter;
        let mut nonce = FixedNonce::new();
        let terminal = run_with_env(
            &argv,
            None,
            Some(&socket_text),
            HostDependencies {
                tasks: &mut tasks,
                clock: &clock,
                io: &mut io,
                read_transport: Box::new(rpc.read_transport()),
                tx_transport: Box::new(rpc.tx_transport()),
                retry_policy: HostRetryPolicy::standard(),
                sleeper: Box::new(RecordingSleeper::new()),
                store: root.store(),
                planner: &mut planner,
                nonce: &mut nonce,
                request_id: RequestId(FIXED_REQUEST_ID.to_string()),
            },
        );
        let outcome = match terminal {
            CliTerminal::Hosted(outcome) => outcome,
            CliTerminal::Exit {
                code,
                stdout,
                stderr,
            } => panic!(
                "expected hosted complete vector, got exit {code} stdout={stdout} stderr={stderr}"
            ),
        };
        let capture = CliCapture {
            outcome,
            io,
            rpc,
            nonce,
        };
        assert_simulated_report(&capture, true, false);
        signer.assert_zero_contact();
        let methods = capture.rpc.methods();
        assert_eq!(
            methods
                .iter()
                .filter(|method| method.as_str() == "simulateTransaction")
                .count(),
            1,
            "complete feasible vector needs exactly one simulateTransaction"
        );
        assert!(
            methods.iter().any(|method| method == "getLatestBlockhash"),
            "complete feasible vector must obtain blockhash"
        );
        assert!(!methods.iter().any(|method| method == "sendTransaction"));
        assert!(
            !methods
                .iter()
                .any(|method| method == "getSignatureStatuses")
        );
        assert!(capture.rpc.sent_transaction_bytes().is_empty());
        let signer_stats = signer.stats();
        assert_eq!(signer_stats.connections, 0);
        assert_eq!(signer_stats.identity_calls, 0);
        assert_eq!(signer_stats.sign_calls, 0);
        assert_eq!(signer_stats.unknown_frames, 0);
    }
}

#[test]
fn binary_root_recognition_help_version_aliases_and_errors_are_offline() {
    let harness = CliHarness::new("i02a-root");
    let before = harness.root().snapshot_files();
    let root_help_marker = "usage: uniclaviger <bind|view|show|unbind|clear|query>";
    for argv in [
        &["--help"][..],
        &["-h"][..],
        &["help"][..],
        &["bind", "--help"][..],
        &["view", "-h"][..],
        &["show", "--help"][..],
        &["positions", "--help"][..],
        &["help", "repay"][..],
        &["repay", "--help"][..],
        &["deposit-collateral", "-h"][..],
    ] {
        let run = harness.run_with_env(
            argv,
            &[("UNICLAVIGER_SIGNER_SOCKET", "relative-signer.sock")],
        );
        assert_eq!(run.code, 0, "argv {argv:?}: {}", run.stderr);
        assert!(run.stderr.is_empty(), "argv {argv:?}");
        if argv.contains(&"repay") || argv.contains(&"deposit-collateral") {
            assert!(
                run.stdout.starts_with(
                    "usage: uniclaviger <deposit-collateral|withdraw-collateral|repay|borrow>"
                ),
                "argv {argv:?}: {}",
                run.stdout
            );
        } else {
            assert!(
                run.stdout.starts_with(root_help_marker),
                "argv {argv:?}: {}",
                run.stdout
            );
        }
    }
    for argv in [
        &["--version"][..],
        &["-V"][..],
        &["version"][..],
        &["version", "bind"][..],
    ] {
        let run = harness.run(argv);
        assert_eq!(run.code, 0, "argv {argv:?}: {}", run.stderr);
        assert_eq!(
            run.stdout,
            format!("uniclaviger {}\n", env!("CARGO_PKG_VERSION")),
            "argv {argv:?}"
        );
        assert!(run.stderr.is_empty());
    }
    // Error precedence and exit codes are unchanged; errors are stderr-only.
    for (argv, expected) in [
        (&["--bad", "--help"][..], "unsupported option"),
        (
            &["--network", "bad", "--help"][..],
            "unsupported network name",
        ),
        (&["--network"][..], "missing network name"),
        (&["--config", ""][..], "configuration id must not be empty"),
        (&["bind", "extra"][..], "unexpected extra argument"),
        (&["bind", "--market", "x"][..], "unsupported option"),
        (&["nosuch"][..], "unsupported command"),
    ] {
        let run = harness.run(argv);
        assert_eq!(run.code, 2, "argv {argv:?}");
        assert!(run.stdout.is_empty(), "argv {argv:?}");
        assert_eq!(run.stderr.trim(), expected, "argv {argv:?}");
    }
    let missing = harness.run(&[]);
    assert_eq!(missing.code, 2);
    assert!(missing.stdout.is_empty());
    assert!(missing.stderr.starts_with(root_help_marker));
    assert_eq!(
        harness.root().snapshot_files().len(),
        before.len(),
        "help/version/syntax must create no store files"
    );
}

#[allow(dead_code)]
fn _type_anchors(
    _: Option<PositionTaskResult<()>>,
    _: Option<WithdrawAmount>,
    _: Option<WithdrawAmount>,
) {
}
