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

use std::time::Duration;

use kamino_agent_component_task_contract::contracts::TaskContract;
use kamino_agent_data::contracts::{AddressCandidate, ProcessResult, RenderedOutput};
use kamino_agent_data::position::{
    PositionError, PositionStatus, PositionTaskResult, WithdrawAmount,
};
use kamino_agent_data::shapes::{
    Network, RequestId, Revision, SafeError, SafeErrorCode, Scope, Timestamp, WalletAddress,
};
use kamino_agent_host::{
    HostIo, HostRetryPolicy, HostStatus, PositionHostOutcome, PositionNonceSource, RealTaskRunner,
};
use kamino_agent_plugin_terminal::parse_position_argv;
use serde_json::{Value, json};

use position_cli::{
    CliTerminal, HostDependencies, KlendPlannerAdapter, hosted_exit_code, run_with,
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

fn parse_request(argv: &[String], wallet: &str) -> kamino_agent_data::position::PositionRequest {
    match parse_position_argv(argv, None) {
        kamino_agent_plugin_terminal::PositionParseOutcome::Parsed(parsed) => {
            let request = parsed.request().clone();
            if request.wallet().is_some() {
                request
            } else {
                kamino_agent_data::position::PositionRequest::new(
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
) -> (ScriptedRpc, kamino_agent_data::position::PositionPlan) {
    prepare_rpc_for_action_inner(action, argv, wallet, fee, rent_override, false)
}

fn prepare_rpc_for_action_inner(
    action: ActionFixture,
    argv: &[String],
    wallet: &str,
    fee: u64,
    rent_override: Option<u64>,
    corrupt_simulation: bool,
) -> (ScriptedRpc, kamino_agent_data::position::PositionPlan) {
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
        hosted_exit_code(&run.outcome),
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
            &kamino_agent_component_task_contract::contracts::ReadPositionSnapshotTask::descriptor(
            )
            .kind
        )
    );
    assert!(run.outcome.task_order.contains(
        &kamino_agent_component_task_contract::contracts::PositionPlannerTask::descriptor().kind
    ));
    assert!(run.outcome.task_order.contains(
        &kamino_agent_component_task_contract::contracts::ProjectPositionOutputTask::descriptor().kind
    ));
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
        kamino_agent_data::contracts::StoreWriteResult::Applied(_)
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
    assert_eq!(hosted_exit_code(&outcome), 1);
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

#[allow(dead_code)]
fn _type_anchors(
    _: Option<PositionTaskResult<()>>,
    _: Option<WithdrawAmount>,
    _: Option<WithdrawAmount>,
) {
}
