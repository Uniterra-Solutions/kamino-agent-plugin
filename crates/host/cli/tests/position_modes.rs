//! T17 C0 CLI grammar, mode matrix, endpoint and unauthorized-execute gate.
//!
//! The tests call the same argv -> Host entry used by the binary with the
//! isolated offline transports from T05. Default simulate and
//! `--simulate-only` must be identical, TTY/pipe and text/JSON must never
//! prompt, contact a signer, submit or query signature status, and a complete
//! execute request must be refused with `ExecutionDisabled` before any
//! compile, signer, send or status effect.

mod position_support;

#[path = "../src/position_cli.rs"]
mod position_cli;

use std::cell::RefCell;
use std::rc::Rc;

use base64::Engine as _;
use serde_json::{Value, json};
use uniclaviger_component_task_contract::contracts::{
    PositionPlannerTask as PlannerDescriptor, TaskContract,
};
use uniclaviger_data::contracts::OutputMode;
use uniclaviger_data::position::{
    PlannedPosition, PositionAction, PositionError, PositionMode, PositionPlan, PositionPlanUsage,
    PositionPlanningInput, PositionRequest, PositionSnapshot, PositionStatus, PositionTaskResult,
};
use uniclaviger_data::shapes::{AccountId, RequestId, Timestamp};
use uniclaviger_data::write::ConfirmationDigest;
use uniclaviger_host::{
    HostConfig, HostRetryPolicy, HostStatus, HostTasks, PositionHostOutcome, PositionHostRequest,
    PositionNonceSource, PositionPlannerPort, RealTaskRunner,
};
use uniclaviger_rpc::PositionReadEndpoint;
use uniclaviger_terminal::{RootHelpTopic, RootParseOutcome, parse_root_argv};

use position_cli::{CliTerminal, HostDependencies, hosted_exit_code, run_with, run_with_env};
use position_support::rpc::{scripted_observed_snapshot, scripted_post_accounts};
use position_support::*;

const ENDPOINT: &str = "https://rpc.position-harness.invalid/rpc";
const FIXTURE_NONCE: &str = "nonce_01-AbC";

fn fixture_vector() -> Value {
    let path = fixture_path("transactions/position-digest.json");
    let root: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    root["vectors"][0].clone()
}

fn compilable_plan() -> PositionPlan {
    let vector = fixture_vector();
    let mut value = vector["plan"].clone();
    let wallet = value["wallet"].clone();
    let market = value["market"].clone();
    let obligation = value["obligation"].clone();
    let reserve = value["reserve"].clone();
    let mint = value["liquidityMint"].clone();
    let compute_budget_program = format!("ComputeBudget{}", "1".repeat(30));
    value["instructions"] = json!([
        {
            "kind": "compute_budget",
            "program_id": compute_budget_program,
            "accounts": [],
            "data": [2, 64, 66, 15, 0],
        },
        {
            "kind": "repay_v2",
            "program_id": KLEND_PROGRAM_ID,
            "accounts": [
                {"address": wallet, "is_signer": true, "is_writable": true},
                {"address": obligation, "is_signer": false, "is_writable": true},
                {"address": market, "is_signer": false, "is_writable": false},
                {"address": reserve, "is_signer": false, "is_writable": true},
                {"address": mint, "is_signer": false, "is_writable": false},
            ],
            "data": [116, 174, 213, 76, 180, 53, 210, 144, 40, 0, 0, 0, 0, 0, 0, 0],
        },
    ]);
    serde_json::from_value(value).unwrap()
}

fn argv_for(plan: &PositionPlan, mode: PositionMode, json: bool) -> Vec<String> {
    let amount = match plan.action() {
        PositionAction::Repay(cap) => cap.get().to_string(),
        _ => panic!("mode fixture must be repay"),
    };
    let mut argv = vec![
        "repay".to_string(),
        "--market".to_string(),
        plan.market().as_str().to_string(),
        "--reserve".to_string(),
        plan.reserve().as_str().to_string(),
        "--obligation".to_string(),
        plan.obligation().unwrap().as_str().to_string(),
        "--wallet".to_string(),
        plan.wallet().as_str().to_string(),
        "--liquidity-base-units".to_string(),
        amount,
        "--config".to_string(),
        plan.scope().config_id.0.clone(),
        "--rpc-url".to_string(),
        ENDPOINT.to_string(),
    ];
    match mode {
        PositionMode::Simulate => {}
        PositionMode::Execute(digest) => {
            argv.push("--execute".to_string());
            argv.push("--confirm-digest".to_string());
            argv.push(digest.to_hex());
        }
    }
    if json {
        argv.push("--json".to_string());
    }
    argv
}

fn batch_addresses(plan: &PositionPlan) -> Vec<AccountId> {
    let mut out = Vec::new();
    for address in [
        plan.market().clone(),
        plan.reserve().clone(),
        plan.obligation().cloned().unwrap(),
    ] {
        if !out.contains(&address) {
            out.push(address);
        }
    }
    out
}

fn read_accounts(plan: &PositionPlan, data: &str) -> Vec<Value> {
    batch_addresses(plan)
        .iter()
        .enumerate()
        .map(|(index, _)| {
            json!({
                "lamports": 7_000u64 + index as u64,
                "owner": KLEND_PROGRAM_ID,
                "data": [data, "base64"],
                "executable": false,
                "rentEpoch": 0u64,
            })
        })
        .collect()
}

fn push_script(rpc: &ScriptedRpc, plan: &PositionPlan, fee: u64, rent: u64) {
    rpc.push_http_json("getGenesisHash", 200, json!(FIXED_GENESIS_HASH));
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
    for _ in plan.rent() {
        rpc.push_http_json("getMinimumBalanceForRentExemption", 200, json!(rent));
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
                "accounts": read_accounts(plan, "Ag=="),
            },
        }),
    );
}

struct ScriptedPlanner {
    plan: PositionPlan,
    descriptors: Rc<RefCell<Vec<uniclaviger_component_task_contract::contracts::TaskDescriptor>>>,
}

impl ScriptedPlanner {
    fn new(plan: PositionPlan) -> Self {
        Self {
            plan,
            descriptors: Rc::new(RefCell::new(Vec::new())),
        }
    }
}

impl PositionPlannerPort for ScriptedPlanner {
    fn describe_prices(
        &mut self,
        task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
        request: &PositionRequest,
        snapshot: &PositionSnapshot,
    ) -> PositionTaskResult<uniclaviger_data::oracle::PriceDemand> {
        scripted_describe_prices(task, request, snapshot)
    }

    fn decode_scope_prices(
        &mut self,
        task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
        input: uniclaviger_data::oracle::OracleDecodeInput,
    ) -> PositionTaskResult<uniclaviger_data::oracle::OracleDecodeAnswer> {
        scripted_decode_scope_prices(task, input)
    }
    fn plan_position_input(
        &mut self,
        task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
        _input: PositionPlanningInput,
    ) -> PositionTaskResult<PlannedPosition> {
        self.descriptors.borrow_mut().push(task);
        PositionTaskResult::Completed(PlannedPosition::new(
            self.plan.clone(),
            PositionPlanUsage::ExecuteAllowed,
        ))
    }

    fn read_position_snapshot(
        &mut self,
        _task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
        _source: &mut dyn uniclaviger_klend::KlendAccountSource,
        _batch: &mut dyn FnMut(
            uniclaviger_data::position::PositionBatchInput,
        )
            -> PositionTaskResult<uniclaviger_data::position::ObservedBatch>,
        _input: uniclaviger_data::position::PositionReadInput,
        genesis_hash: AccountId,
        observed_at: Timestamp,
    ) -> PositionTaskResult<PositionSnapshot> {
        PositionTaskResult::Completed(scripted_observed_snapshot(
            &self.plan,
            genesis_hash,
            None,
            observed_at,
        ))
    }

    fn simulation_post_accounts(
        &mut self,
        _task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
        _plan: &PositionPlan,
        snapshot: &PositionSnapshot,
        _selection_review_slot: Option<uniclaviger_data::shapes::Slot>,
        _blockhash_context_slot: uniclaviger_data::shapes::Slot,
    ) -> PositionTaskResult<(
        uniclaviger_data::shapes::Slot,
        Vec<uniclaviger_data::position::PositionAccountSnapshot>,
    )> {
        PositionTaskResult::Completed(scripted_post_accounts(snapshot))
    }

    fn validate_simulation(
        &mut self,
        _task: uniclaviger_component_task_contract::contracts::TaskDescriptor,
        _plan: &PositionPlan,
        _snapshot: &PositionSnapshot,
        _selection_review_slot: Option<uniclaviger_data::shapes::Slot>,
        _blockhash_context_slot: uniclaviger_data::shapes::Slot,
        receipt: &uniclaviger_data::position::SimulationReceipt,
    ) -> PositionTaskResult<uniclaviger_data::position::SimulationReceipt> {
        PositionTaskResult::Completed(receipt.clone())
    }
}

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
        FIXTURE_NONCE.to_string()
    }
}

fn run_cli(
    root: &TempRoot,
    rpc: ScriptedRpc,
    argv: &[String],
    planner: &mut ScriptedPlanner,
    nonce: &mut FixedNonce,
    io: &mut ScriptedHostIo,
) -> PositionHostOutcome {
    let mut tasks = RealTaskRunner::offline(root.store());
    let clock = TestClock::standard();
    let terminal = run_with(
        argv,
        None,
        HostDependencies {
            tasks: &mut tasks,
            clock: &clock,
            io,
            read_transport: Box::new(rpc.read_transport()),
            tx_transport: Box::new(rpc.tx_transport()),
            retry_policy: HostRetryPolicy::standard(),
            sleeper: Box::new(RecordingSleeper::new()),
            store: root.store(),
            planner,
            nonce,
            request_id: RequestId(FIXED_REQUEST_ID.to_string()),
        },
    );
    match terminal {
        CliTerminal::Hosted(outcome) => outcome,
        CliTerminal::Exit {
            code,
            stdout,
            stderr,
        } => panic!("expected hosted outcome, got exit {code} stdout={stdout} stderr={stderr}"),
    }
}

#[test]
fn simulate_and_simulate_only_are_identical_across_text_json_tty_pipe_and_missing_signer() {
    let plan = compilable_plan();
    let root = TempRoot::new("modes-matrix");
    let missing = missing_socket_path(root.path());
    assert!(!missing.as_str().contains("PRIVATE KEY"));
    for json_output in [false, true] {
        for simulate_only in [false, true] {
            let rpc = ScriptedRpc::empty(ENDPOINT);
            push_script(&rpc, &plan, 5_000, 2_000_000);
            let mut argv = argv_for(&plan, PositionMode::Simulate, json_output);
            if simulate_only {
                argv.push("--simulate-only".to_string());
            }
            let mut planner = ScriptedPlanner::new(plan.clone());
            let mut nonce = FixedNonce::new();
            let mut io = ScriptedHostIo::new();
            let outcome = run_cli(&root, rpc.clone(), &argv, &mut planner, &mut nonce, &mut io);
            assert_eq!(outcome.status, HostStatus::Reported);
            assert!(outcome.output_written);
            assert_eq!(io.outputs.len(), 1);
            io.assert_no_prompts();
            assert_eq!(
                io.outputs[0].mode,
                if json_output {
                    OutputMode::Json
                } else {
                    OutputMode::Text
                }
            );
            let report = outcome.report.as_ref().expect("simulate report");
            assert_eq!(report.status(), PositionStatus::Simulated);
            assert_eq!(report.mode().as_str(), "simulate");
            assert_eq!(report.submitted(), Some(false));
            assert!(report.signature().is_none());
            assert_eq!(nonce.calls, 1);
            assert_eq!(
                planner.descriptors.borrow().as_slice(),
                &[PlannerDescriptor::descriptor()]
            );
            rpc.assert_single_endpoint(ENDPOINT);
            assert_eq!(
                rpc.methods(),
                vec![
                    "getGenesisHash",
                    "getLatestBlockhash",
                    "getFeeForMessage",
                    "getMinimumBalanceForRentExemption",
                    "simulateTransaction",
                ]
            );
            assert!(rpc.sent_transaction_bytes().is_empty());
            // The independent wire inspector sees a complete v0 envelope with
            // one zero placeholder signature and no real signature.
            let trace = rpc.trace();
            let sim_entry = trace
                .iter()
                .find(|entry| entry.method == "simulateTransaction")
                .expect("simulate call");
            let payload = base64::engine::general_purpose::STANDARD
                .decode(sim_entry.params[0].as_str().unwrap())
                .unwrap();
            let inspected = inspect_transaction(&payload, &[]).expect("complete v0 envelope");
            assert_eq!(inspected.message.version, WireVersion::V0);
            assert_eq!(inspected.signatures.len(), 1);
            assert!(inspected.signatures[0].iter().all(|byte| *byte == 0));
            assert_eq!(sim_entry.params[1]["sigVerify"], false);
            assert_eq!(sim_entry.params[1]["commitment"], "confirmed");
            assert_eq!(sim_entry.params[1]["replaceRecentBlockhash"], false);
            // No prompts, no signer contact and no status lookup.
            assert!(
                !rpc.methods()
                    .iter()
                    .any(|method| method == "getSignatureStatuses")
            );
        }
    }
}

#[test]
fn unauthorized_complete_execute_is_refused_with_zero_effects() {
    let plan = compilable_plan();
    let root = TempRoot::new("modes-execute");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_script(&rpc, &plan, 5_000, 2_000_000);
    let digest = ConfirmationDigest::from_bytes([0x5a; 32]);
    let argv = argv_for(&plan, PositionMode::Execute(digest), true);
    let mut planner = ScriptedPlanner::new(plan.clone());
    let mut nonce = FixedNonce::new();
    let mut io = ScriptedHostIo::new();
    let outcome = run_cli(&root, rpc.clone(), &argv, &mut planner, &mut nonce, &mut io);
    assert_eq!(outcome.status, HostStatus::Reported);
    assert!(outcome.output_written);
    assert_eq!(io.outputs.len(), 1);
    io.assert_no_prompts();
    let report = outcome.report.as_ref().expect("refusal report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.error(), Some(PositionError::ExecutionDisabled));
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert_eq!(
        nonce.calls, 0,
        "refused execute must not issue a preview nonce"
    );
    assert_eq!(hosted_exit_code(&outcome), 1);
    // Policy refusal happens before any chain read, blockhash, fee, rent,
    // simulate, send or status call.
    assert!(rpc.methods().is_empty());
    assert!(rpc.sent_transaction_bytes().is_empty());
    assert!(
        root.snapshot_files()
            .iter()
            .all(|entry| !entry.relative_path.contains("position-previews"))
    );
}

#[test]
fn syntax_errors_and_endpoint_errors_exit_2_without_stdout_or_rpc() {
    let root = TempRoot::new("modes-syntax");
    let plan = compilable_plan();
    let rpc = ScriptedRpc::empty(ENDPOINT);
    let mut planner = ScriptedPlanner::new(plan.clone());
    let mut nonce = FixedNonce::new();
    let mut io = ScriptedHostIo::new();
    let mut tasks = RealTaskRunner::offline(root.store());
    let clock = TestClock::standard();
    let cases: Vec<Vec<String>> = vec![
        vec![
            "withdraw-collateral".to_string(),
            "--market".to_string(),
            plan.market().as_str().to_string(),
            "--reserve".to_string(),
            plan.reserve().as_str().to_string(),
            "--collateral-base-units".to_string(),
            "1".to_string(),
            "--yes".to_string(),
        ],
        vec![
            "repay".to_string(),
            "--market".to_string(),
            plan.market().as_str().to_string(),
            "--reserve".to_string(),
            plan.reserve().as_str().to_string(),
            "--liquidity-base-units".to_string(),
            "40".to_string(),
            "--simulate-only".to_string(),
            "--execute".to_string(),
            "--confirm-digest".to_string(),
            "5a".repeat(32),
        ],
        vec![
            "borrow".to_string(),
            "--market".to_string(),
            plan.market().as_str().to_string(),
            "--reserve".to_string(),
            plan.reserve().as_str().to_string(),
            "--liquidity-base-units".to_string(),
            "0".to_string(),
        ],
        vec![
            "repay".to_string(),
            "--market".to_string(),
            plan.market().as_str().to_string(),
            "--reserve".to_string(),
            plan.reserve().as_str().to_string(),
            "--liquidity-base-units".to_string(),
            "40".to_string(),
            "--rpc-url".to_string(),
            "http://[".to_string(),
        ],
        vec![
            "repay".to_string(),
            "--market".to_string(),
            plan.market().as_str().to_string(),
            "--reserve".to_string(),
            plan.reserve().as_str().to_string(),
            "--liquidity-base-units".to_string(),
            "40".to_string(),
            "--execute".to_string(),
        ],
        vec![
            "repay".to_string(),
            "--market".to_string(),
            plan.market().as_str().to_string(),
            "--reserve".to_string(),
            plan.reserve().as_str().to_string(),
            "--liquidity-base-units".to_string(),
            "40".to_string(),
            "--confirm-digest".to_string(),
            "ab".repeat(32),
        ],
        vec![
            "repay".to_string(),
            "--market".to_string(),
            plan.market().as_str().to_string(),
            "--reserve".to_string(),
            plan.reserve().as_str().to_string(),
            "--liquidity-base-units".to_string(),
            "40".to_string(),
            "--simulate-only".to_string(),
            "--confirm-digest".to_string(),
            "ab".repeat(32),
        ],
    ];
    for argv in cases {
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
                assert_eq!(code, 2, "argv {argv:?}");
                assert!(stdout.is_empty());
                assert!(!stderr.is_empty());
                assert!(!stderr.contains("PRIVATE KEY"));
            }
            CliTerminal::Hosted(_) => panic!("expected syntax exit for {argv:?}"),
        }
    }
    rpc.assert_no_calls();
    io.assert_no_prompts();
}

#[test]
fn binary_help_invalid_mode_and_unauthorized_execute_are_offline() {
    let harness = CliHarness::new("modes-bin");
    let help = harness.run(&["--help"]);
    help.assert_exit(0);
    assert!(
        help.stdout
            .starts_with("usage: uniclaviger <bind|view|show|unbind|clear|query>"),
        "root help must keep the read/bind command group: {}",
        help.stdout
    );
    for command in [
        "bind",
        "view",
        "show",
        "unbind",
        "clear",
        "query",
        "deposit-collateral",
        "withdraw-collateral",
        "repay",
        "borrow",
    ] {
        assert!(help.stdout.contains(command), "help missing {command}");
    }
    help.assert_no_sensitive_output();
    help.assert_no_root_path(harness.root());

    // Bare help, read/bind command help and their `-h`/`help` forms keep the
    // root parser output and never fall into the position-only help text.
    for argv in [
        vec!["-h"],
        vec!["help"],
        vec!["bind", "--help"],
        vec!["view", "-h"],
        vec!["show", "--help"],
        vec!["unbind", "--help"],
        vec!["clear", "--help"],
        vec!["query", "--help"],
    ] {
        let root_help = harness.run(&argv);
        root_help.assert_exit(0);
        assert_eq!(
            root_help.stdout, help.stdout,
            "command help must stay root help for {argv:?}"
        );
        root_help.assert_no_sensitive_output();
    }
    assert!(
        help.stdout.contains("--signer-socket <path>"),
        "root help must list the position signer socket option"
    );
    let position_help = harness.run(&["repay", "--help"]);
    position_help.assert_exit(0);
    assert_ne!(position_help.stdout, help.stdout);
    assert!(
        position_help
            .stdout
            .contains("usage: uniclaviger <deposit-collateral|withdraw-collateral|repay|borrow>"),
        "position command help must use position help: {}",
        position_help.stdout
    );
    assert!(
        position_help.stdout.contains("--signer-socket <path>"),
        "position command help must list --signer-socket: {}",
        position_help.stdout
    );
    position_help.assert_no_sensitive_output();

    // Bare deposit/withdraw now take the v2 default-simulate entry, never the
    // legacy v1 refusal document. The endpoint is an immediately refusing
    // local port, so no real RPC success is claimed.
    for command in ["deposit-collateral", "withdraw-collateral"] {
        let mut args = vec![
            command,
            "--market",
            MARKET_7U3,
            "--reserve",
            RESERVE_7U3,
            "--wallet",
            VECTOR_WALLET,
            "--json",
        ];
        if command == "deposit-collateral" {
            args.extend(["--liquidity-base-units", "1000"]);
        } else {
            args.extend(["--collateral-base-units", "1000"]);
        }
        let bare = harness.run(&args);
        bare.assert_exit(1);
        assert!(
            !bare.stdout.is_empty(),
            "business refusal must seal one report for {command}"
        );
        let document = bare.json();
        assert_eq!(document["schemaVersion"], "tx-output/v2");
        assert_eq!(document["status"], "refused");
        assert_eq!(document["error"], "SnapshotIncomplete");
        assert!(bare.stderr.is_empty());
        bare.assert_no_sensitive_output();
    }

    let invalid = harness.run(&[
        "repay",
        "--market",
        MARKET_7U3,
        "--reserve",
        RESERVE_7U3,
        "--liquidity-base-units",
        "40",
        "--simulate-only",
        "--execute",
        "--confirm-digest",
        &"ab".repeat(32),
    ]);
    invalid.assert_exit(2);
    assert!(invalid.stdout.is_empty());
    invalid.assert_no_sensitive_output();

    let root = TempRoot::new("modes-bin-signer");
    let runtime = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), runtime, SignerMode::Normal);
    let signer_socket = signer.socket_path().as_str().to_string();
    let digest = "cd".repeat(32);
    let outcome = harness.run_with_env(
        &[
            "deposit-collateral",
            "--market",
            MARKET_7U3,
            "--reserve",
            RESERVE_7U3,
            "--liquidity-base-units",
            "1000",
            "--wallet",
            VECTOR_WALLET,
            "--execute",
            "--confirm-digest",
            &digest,
            "--json",
            "--rpc-url",
            "http://127.0.0.1:1/never-called",
        ],
        &[("UNICLAVIGER_SIGNER_SOCKET", &signer_socket)],
    );
    outcome.assert_exit(1);
    let document = outcome.json();
    assert_eq!(document["schemaVersion"], "tx-output/v2");
    assert_eq!(document["status"], "refused");
    assert_eq!(document["error"], "PreviewUnavailable");
    assert!(outcome.stderr.is_empty());
    outcome.assert_no_sensitive_output();
    signer.assert_zero_contact();
}

#[test]
fn bare_deposit_and_withdraw_route_to_the_v2_entry_and_simulate_only_is_equivalent() {
    for command in [
        "deposit-collateral",
        "withdraw-collateral",
        "repay",
        "borrow",
    ] {
        let bare = vec![command.to_string()];
        assert!(
            matches!(parse_root_argv(&bare), RootParseOutcome::Position),
            "bare {command} must route to the v2 entry"
        );
        let simulate = vec![command.to_string(), "--simulate-only".to_string()];
        assert!(matches!(
            parse_root_argv(&simulate),
            RootParseOutcome::Position
        ));
    }
    for command in [
        "deposit-collateral",
        "withdraw-collateral",
        "repay",
        "borrow",
    ] {
        assert!(matches!(
            parse_root_argv(&[command.to_string(), "--help".to_string()]),
            RootParseOutcome::Help(RootHelpTopic::Position)
        ));
    }
    for argv in [
        vec!["--help".to_string()],
        vec!["-h".to_string()],
        vec!["help".to_string()],
        vec!["bind".to_string(), "--help".to_string()],
        vec!["view".to_string(), "--help".to_string()],
        vec!["show".to_string(), "--help".to_string()],
        vec!["unbind".to_string(), "--help".to_string()],
        vec!["clear".to_string(), "--help".to_string()],
        vec!["query".to_string(), "--help".to_string()],
    ] {
        assert!(
            !matches!(
                parse_root_argv(&argv),
                RootParseOutcome::Position | RootParseOutcome::Help(RootHelpTopic::Position)
            ),
            "root/read help must stay on root parser: {argv:?}"
        );
    }
}

#[test]
fn signer_socket_option_grammar_errors_exit_2_and_only_execute_reads_env() {
    let plan = compilable_plan();
    let root = TempRoot::new("modes-signer-grammar");
    let digest = ConfirmationDigest::from_bytes([0x5a; 32]);

    let mut missing_value = argv_for(&plan, PositionMode::Simulate, true);
    missing_value.push("--signer-socket".to_string());

    let mut invalid_flag = argv_for(&plan, PositionMode::Simulate, true);
    invalid_flag.extend([
        "--signer-socket".to_string(),
        "relative-signer.sock".to_string(),
    ]);

    let mut duplicate_flag = argv_for(&plan, PositionMode::Simulate, true);
    duplicate_flag.extend([
        "--signer-socket".to_string(),
        "/tmp/first-signer.sock".to_string(),
        "--signer-socket".to_string(),
        "/tmp/second-signer.sock".to_string(),
    ]);

    let mut execute_invalid_flag = argv_for(&plan, PositionMode::Execute(digest), true);
    execute_invalid_flag.extend([
        "--signer-socket".to_string(),
        "relative-signer.sock".to_string(),
    ]);

    let execute_env = argv_for(&plan, PositionMode::Execute(digest), true);

    let cases: Vec<(Vec<String>, Option<&str>, &str)> = vec![
        (missing_value, None, "missing signer socket path"),
        (invalid_flag, None, "invalid signer socket path"),
        (duplicate_flag, None, "duplicate option"),
        (execute_invalid_flag, None, "invalid signer socket path"),
        (
            execute_env,
            Some("relative-env-signer.sock"),
            "invalid signer socket path",
        ),
    ];

    for (argv, env_signer, expected) in cases {
        let rpc = ScriptedRpc::empty(ENDPOINT);
        let mut tasks = RealTaskRunner::offline(root.store());
        let clock = TestClock::standard();
        let mut io = ScriptedHostIo::new();
        let mut planner = ScriptedPlanner::new(plan.clone());
        let mut nonce = FixedNonce::new();
        let terminal = run_with_env(
            &argv,
            None,
            env_signer,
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
                assert_eq!(code, 2, "argv {argv:?}");
                assert!(stdout.is_empty(), "syntax error must not write stdout");
                assert_eq!(stderr, expected, "argv {argv:?}");
                assert!(!stderr.contains("signer.sock"));
            }
            CliTerminal::Hosted(_) => panic!("expected syntax exit for {argv:?}"),
        }
        rpc.assert_no_calls();
        io.assert_no_prompts();
    }
}

#[test]
fn host_config_and_endpoint_labels_are_frozen_for_modes() {
    // Keep the Host configuration surface referenced so mode tests exercise
    // the same standard policy envelope as production.
    let config = HostConfig::standard().with_rpc_url(ENDPOINT);
    assert_eq!(config, HostConfig::standard().with_rpc_url(ENDPOINT));
    let endpoint = PositionReadEndpoint::parse(ENDPOINT).unwrap();
    assert_eq!(endpoint.as_str(), ENDPOINT);
    let _ = HostPositionSessionMarker;
}

struct HostPositionSessionMarker;

#[allow(dead_code)]
fn _types(_: Option<PositionHostOutcome>, _: &dyn HostTasks, _: Option<PositionHostRequest>) {}
