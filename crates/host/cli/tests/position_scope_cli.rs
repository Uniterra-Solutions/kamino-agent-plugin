//! T37 formal four-action Scope synthetic replay and refusal matrix.
//!
//! Four complete synthetic RPC scripts derived from T29 public account bytes
//! run through the formal production CLI/Host/plugins over isolated replay
//! transports. Default and `--simulate-only`, early refusal, program simulation
//! failure, syntax error, old-confirmation Scope-only and non-target Scope
//! execution counterexamples are checked with zero signer/send/status/preview
//! effects.

mod position_support;

#[path = "../src/position_cli.rs"]
mod position_cli;

#[path = "position_cases/scope.rs"]
mod scope;

use base64::Engine as _;
use position_cli::{
    CliTerminal, ProductionHostDependencies, run_production_with,
};
use position_support::rpc::{
    configure_scope_reserve_data, fixture_plan_evidence, fixture_post_accounts,
    observed_position_fixture, scope_feed_account,
};
use position_support::wire::{WireVersion, inspect_transaction};
use position_support::*;
use scope::{
    PUBLIC_MARKET, PUBLIC_OBLIGATION, PUBLIC_RESERVE, PUBLIC_SCOPE_FEED, PUBLIC_WALLET,
    REPLAY_ENDPOINT, ReplayHandle, load_all_cases, load_case_root, load_cli_manifest,
    parse_exchanges, set_exchange_result,
};
use serde_json::{Value, json};
use uniclaviger_data::contracts::OutputMode;
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::position::{PositionAction, PositionMode, PositionRequest, PositionStatus};
use uniclaviger_data::shapes::{AccountId, Network, Scope, WalletAddress};
use uniclaviger_host::{HostRetryPolicy, HostStatus, PositionHostOutcome};
use uniclaviger_terminal::PositionReportProjectionTask;

const COMMON_FIXTURE: &str = "klend/position/common.json";
const NON_TARGET_SCOPE_RESERVE: &str = "37Jk2zkz23vkAYBT66HM2gaqJuNg2nYLsCreQAVt5MWK";
const FARM_CLI_MANIFEST: &str = "klend/position/scope/farm-cli/manifest.json";
const FARM_REPLAY_ENDPOINT: &str = "https://rpc.position-farm-mainnet.invalid/replay";
const T40_USDC_FARM_STATE: &str = "JAvnB9AKtgPsTEoKmn24Bq64UMoYcrtWtq42HHBdsPkh";
const T40_USDC_USER_STATE: &str = "4jbTo8HdSv6Wc2z6svcn7cj3eC2R8HA7uPoHQWaaXyEp";
const T40_CBBTC_FARM_STATE: &str = "9CinLHLAcMkzs4Ji8pwS2qwyz1LU46A4Ry7BNLGLubxs";
const T40_FARMS_PROGRAM: &str = "FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr";

fn base_argv(action: &str, rpc_url: &str) -> Vec<String> {
    let (command, amount_flag) = match action {
        "deposit" => ("deposit-collateral", "--liquidity-base-units"),
        "withdraw" => ("withdraw-collateral", "--collateral-base-units"),
        "repay" => ("repay", "--liquidity-base-units"),
        "borrow" => ("borrow", "--liquidity-base-units"),
        other => panic!("unknown action {other}"),
    };
    vec![
        command.to_string(),
        "--market".to_string(),
        PUBLIC_MARKET.to_string(),
        "--reserve".to_string(),
        PUBLIC_RESERVE.to_string(),
        "--obligation".to_string(),
        PUBLIC_OBLIGATION.to_string(),
        "--wallet".to_string(),
        PUBLIC_WALLET.to_string(),
        amount_flag.to_string(),
        "1000".to_string(),
        "--rpc-url".to_string(),
        rpc_url.to_string(),
        "--json".to_string(),
    ]
}

fn run_replay(
    root: &TempRoot,
    replay: &ReplayHandle,
    argv: &[String],
    env_signer_socket: Option<&str>,
) -> (PositionHostOutcome, ScriptedHostIo) {
    let clock = TestClock::standard();
    let mut io = ScriptedHostIo::new();
    let terminal = run_production_with(
        argv,
        None,
        env_signer_socket,
        ProductionHostDependencies {
            clock: &clock,
            io: &mut io,
            read_transport: Box::new(replay.read_transport()),
            tx_transport: Box::new(replay.tx_transport()),
            execution_write_transport: Box::new(replay.tx_transport()),
            retry_policy: HostRetryPolicy::standard(),
            sleeper: Box::new(RecordingSleeper::new()),
            store: root.store(),
        },
    );
    let outcome = match terminal {
        CliTerminal::Hosted(outcome) => outcome,
        CliTerminal::Exit {
            code,
            stdout,
            stderr,
        } => panic!("expected hosted outcome, got exit {code} stdout={stdout} stderr={stderr}"),
    };
    (outcome, io)
}

fn run_scripted(
    root: &TempRoot,
    rpc: &ScriptedRpc,
    argv: &[String],
    env_signer_socket: Option<&str>,
) -> (PositionHostOutcome, ScriptedHostIo) {
    let clock = TestClock::standard();
    let mut io = ScriptedHostIo::new();
    let terminal = run_production_with(
        argv,
        None,
        env_signer_socket,
        ProductionHostDependencies {
            clock: &clock,
            io: &mut io,
            read_transport: Box::new(rpc.read_transport()),
            tx_transport: Box::new(rpc.tx_transport()),
            execution_write_transport: Box::new(rpc.tx_transport()),
            retry_policy: HostRetryPolicy::standard(),
            sleeper: Box::new(RecordingSleeper::new()),
            store: root.store(),
        },
    );
    let outcome = match terminal {
        CliTerminal::Hosted(outcome) => outcome,
        CliTerminal::Exit {
            code,
            stdout,
            stderr,
        } => panic!("expected hosted outcome, got exit {code} stdout={stdout} stderr={stderr}"),
    };
    (outcome, io)
}

fn pyth_preview_digest_for(
    root: &TempRoot,
    request: &PositionRequest,
    argv: &[String],
    endpoint: &str,
) -> uniclaviger_data::write::ConfirmationDigest {
    let (lookup, program_accounts, _present) = observed_position_fixture(
        COMMON_FIXTURE,
        request.reserve().as_str(),
        Some(request.wallet().expect("request wallet").as_str()),
        Some(10_000_000_000),
    );
    let (_snapshot, plan, _evidence, required) =
        fixture_plan_evidence(request, &lookup, &program_accounts);
    let rpc = ScriptedRpc::empty(endpoint);
    rpc.set_account_lookup(lookup, program_accounts);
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
        json!({"context": {"slot": FIXED_SLOT}, "value": 5_000u64}),
    );
    for _ in plan.rent() {
        rpc.push_http_json(
            "getMinimumBalanceForRentExemption",
            200,
            json!({"context": {"slot": FIXED_SLOT}, "value": 2_039_280u64}),
        );
    }
    rpc.push_http_json(
        "simulateTransaction",
        200,
        json!({
            "context": {"slot": FIXED_SLOT},
            "value": {
                "err": null,
                "logs": [],
                "unitsConsumed": 12_345u64,
                "accounts": fixture_post_accounts(&plan, &required, FIXED_SLOT),
            },
        }),
    );
    let (outcome, io) = run_scripted(root, &rpc, argv, None);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("Pyth preview report");
    assert_eq!(report.status(), PositionStatus::Simulated);
    report
        .confirmation_digest()
        .expect("Pyth preview digest for old valid confirmation")
}

fn pyth_preview_digest(root: &TempRoot) -> uniclaviger_data::write::ConfirmationDigest {
    let request = PositionRequest::new(
        Scope::new("default", Network::MainnetBeta),
        Some(WalletAddress::parse(PUBLIC_WALLET).unwrap()),
        AccountId::new(PUBLIC_MARKET),
        Some(AccountId::new(PUBLIC_OBLIGATION)),
        AccountId::new(PUBLIC_RESERVE),
        PositionAction::deposit(1_000).unwrap(),
        PositionMode::Simulate,
    )
    .unwrap();
    let argv = base_argv("deposit", REPLAY_ENDPOINT);
    pyth_preview_digest_for(root, &request, &argv, REPLAY_ENDPOINT)
}

fn load_farm_case(id: &str) -> Value {
    scope::load_json(&format!("rpc/position-farm-mainnet/replay/{id}.json"))
}

fn farm_argv(fixture: &Value) -> Vec<String> {
    fixture["argv"]
        .as_array()
        .expect("farm argv")
        .iter()
        .map(|value| value.as_str().expect("farm argv string").to_string())
        .collect()
}

fn mutate_account_data(value: &mut Value, mutate: impl FnOnce(&mut Vec<u8>)) {
    let encoded = value["data"][0].as_str().expect("account data");
    let mut data = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .expect("account base64");
    mutate(&mut data);
    value["data"][0] = json!(base64::engine::general_purpose::STANDARD.encode(data));
}

fn clear_target_farm_and_stale(value: &mut Value) {
    mutate_account_data(value, |data| {
        data[24] = 0;
        data[64..96].fill(0);
    });
}

fn clear_obligation_stale(value: &mut Value) {
    mutate_account_data(value, |data| data[24] = 0);
}

fn mutate_farm_replay_non_target_only(
    fixture: &mut Value,
    target_reserve: &str,
    obligation: &str,
    target_farm_state: &str,
    target_user_state: &str,
) {
    let exchanges = fixture["exchanges"].as_array_mut().expect("farm exchanges");
    let mut kept = Vec::with_capacity(exchanges.len());
    for mut exchange in exchanges.drain(..) {
        let method = exchange["method"].as_str().expect("method").to_string();
        if method == "getAccountInfo" {
            let address = exchange["params"][0]
                .as_str()
                .expect("account address")
                .to_string();
            if address == target_farm_state || address == target_user_state {
                continue;
            }
            if address == target_reserve {
                clear_target_farm_and_stale(&mut exchange["result"]["value"]);
            } else if address == obligation {
                clear_obligation_stale(&mut exchange["result"]["value"]);
            }
            kept.push(exchange);
        } else if method == "getMultipleAccounts" {
            let addresses = exchange["params"][0]
                .as_array()
                .expect("gma addresses")
                .clone();
            let values = exchange["result"]["value"]
                .as_array()
                .expect("gma values")
                .clone();
            let mut kept_addresses = Vec::new();
            let mut kept_values = Vec::new();
            for (address, mut value) in addresses.into_iter().zip(values) {
                let address_text = address.as_str().expect("gma address").to_string();
                if address_text == target_farm_state || address_text == target_user_state {
                    continue;
                }
                if address_text == target_reserve {
                    clear_target_farm_and_stale(&mut value);
                } else if address_text == obligation {
                    clear_obligation_stale(&mut value);
                }
                kept_addresses.push(address);
                kept_values.push(value);
            }
            exchange["params"][0] = json!(kept_addresses);
            exchange["result"]["value"] = json!(kept_values);
            kept.push(exchange);
        } else {
            kept.push(exchange);
        }
    }
    *exchanges = kept;
}

#[test]
fn synthetic_four_action_scope_scripts_replay_default_and_simulate_only() {
    let manifest = load_cli_manifest();
    assert_eq!(manifest["synthetic"], Value::Bool(true));
    assert_eq!(manifest["cases"].as_array().unwrap().len(), 4);
    let cases = load_all_cases();
    assert_eq!(cases.len(), 4);
    for case in &cases {
        assert_eq!(case.root["synthetic"], Value::Bool(true));
        assert_eq!(case.root["publicVector"]["wallet"], PUBLIC_WALLET);
        assert_eq!(case.root["publicVector"]["market"], PUBLIC_MARKET);
        assert_eq!(case.root["publicVector"]["obligation"], PUBLIC_OBLIGATION);
        assert_eq!(case.root["publicVector"]["reserve"], PUBLIC_RESERVE);
        assert_eq!(case.root["publicVector"]["scopeFeed"], PUBLIC_SCOPE_FEED);
        assert_eq!(case.expected["status"], "simulated");
        assert_eq!(case.expected["submitted"], false);
        assert_eq!(case.expected["synthetic"], true);
        assert_eq!(case.expected["warning"], "SimulationOnly");
        assert_eq!(case.argv, base_argv(&case.id, REPLAY_ENDPOINT));
        let fixture_fee = case
            .exchanges
            .iter()
            .find(|exchange| exchange.method == "getFeeForMessage")
            .expect("fee exchange")
            .result["value"]
            .as_u64()
            .expect("numeric fee quote");
        assert!(fixture_fee <= 5_000, "fee quote must respect fee bound");
        for simulate_only in [false, true] {
            let root = TempRoot::new(&format!("t37-cli-{}-{simulate_only}", case.id));
            let key = RuntimeKey::generate();
            let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
            let replay = ReplayHandle::from_case(case);
            let mut argv = case.argv.clone();
            if simulate_only {
                argv.push("--simulate-only".to_string());
            }
            argv.push("--signer-socket".to_string());
            argv.push(signer.socket_path().as_str().to_string());
            let (outcome, io) =
                run_replay(&root, &replay, &argv, Some(signer.socket_path().as_str()));
            assert_eq!(
                outcome.status,
                HostStatus::Reported,
                "{}: {:?}",
                case.id,
                outcome.errors
            );
            assert_eq!(position_outcome_exit_code(&outcome), 0, "{}", case.id);
            assert!(outcome.output_written);
            assert_eq!(io.outputs.len(), 1, "{} exactly one report", case.id);
            io.assert_no_prompts();
            let report = outcome.report.as_ref().expect("simulated report");
            assert_eq!(report.status(), PositionStatus::Simulated, "{}", case.id);
            assert_eq!(report.submitted(), Some(false));
            assert!(report.signature().is_none());
            assert!(report.confirmation_digest().is_none());
            assert!(report.expires_at().is_none());
            assert!(report.error().is_none());
            assert!(report.next_action().is_none());
            assert!(
                report
                    .warnings()
                    .iter()
                    .any(|warning| warning == "SimulationOnly"),
                "{} missing SimulationOnly warning",
                case.id
            );
            assert!(report.quote().is_some());
            assert!(report.risk().is_some());
            assert!(report.simulation().is_some());
            assert!(!report.accounts().is_empty());
            let fees = report.fees().expect("fees present");
            assert!(fees.network_fee_lamports().unwrap_or(0) <= 5_000);
            assert!(fees.rent_lamports() <= 10_000_000);
            assert!(report.total_rent_lamports() <= 10_000_000);
            assert_eq!(report.rent().is_empty(), true, "existing ATA has no rent");
            let document: Value = serde_json::from_str(&io.outputs[0].content).unwrap();
            assert_eq!(document["schemaVersion"], "tx-output/v2");
            assert_eq!(document["mode"], "simulate");
            assert_eq!(document["status"], "simulated");
            assert_eq!(document["submitted"], false);
            assert!(document["signature"].is_null());
            assert!(document["confirmationDigest"].is_null());
            assert!(document["expiresAt"].is_null());
            assert!(document["nextAction"].is_null());
            assert_eq!(document["wallet"], PUBLIC_WALLET);
            assert_eq!(document["market"], PUBLIC_MARKET);
            assert_eq!(document["obligation"], PUBLIC_OBLIGATION);
            assert_eq!(document["reserve"], PUBLIC_RESERVE);
            assert_eq!(document["command"], case.command);
            assert_eq!(
                PositionReportProjectionTask::run(report, OutputMode::Json),
                ProcessResult::Completed(io.outputs[0].clone())
            );
            assert!(
                root.snapshot_files().is_empty(),
                "Scope simulate must not write a preview record"
            );
            assert_eq!(
                replay.remaining(),
                0,
                "{} all script exchanges used",
                case.id
            );
            let methods = replay.methods();
            assert_eq!(
                methods
                    .iter()
                    .filter(|method| method.as_str() == "simulateTransaction")
                    .count(),
                1,
                "{}",
                case.id
            );
            assert!(!methods.iter().any(|method| matches!(
                method.as_str(),
                "sendTransaction" | "getSignatureStatuses" | "getSlot" | "getBlockTime"
            )));
            assert_eq!(
                methods
                    .iter()
                    .filter(|method| method.as_str() == "getMultipleAccounts")
                    .count(),
                1
            );
            let trace = replay.trace();
            let batch = trace
                .iter()
                .find(|entry| entry.method == "getMultipleAccounts")
                .unwrap();
            assert_eq!(batch.transport, "read");
            assert_eq!(batch.params[1]["commitment"], "confirmed");
            assert_eq!(batch.params[1]["encoding"], "base64");
            let slot_b = case.slots["B"].as_u64().unwrap();
            let blockhash_slot = case.slots["blockhashContextSlot"].as_u64().unwrap();
            assert_eq!(batch.params[1]["minContextSlot"], slot_b);
            let addresses = batch.params[0].as_array().unwrap();
            assert_eq!(
                addresses
                    .iter()
                    .filter(|address| address.as_str() == Some(PUBLIC_SCOPE_FEED))
                    .count(),
                1
            );
            let latest = trace
                .iter()
                .find(|entry| entry.method == "getLatestBlockhash")
                .unwrap();
            assert_eq!(latest.transport, "tx");
            assert_eq!(latest.params[0]["minContextSlot"], slot_b);
            let fee = trace
                .iter()
                .find(|entry| entry.method == "getFeeForMessage")
                .unwrap();
            assert_eq!(fee.transport, "tx");
            assert_eq!(fee.params[1]["minContextSlot"], blockhash_slot);
            let simulate = trace
                .iter()
                .find(|entry| entry.method == "simulateTransaction")
                .unwrap();
            assert_eq!(simulate.transport, "tx");
            assert_eq!(simulate.params[1]["encoding"], "base64");
            assert_eq!(simulate.params[1]["commitment"], "confirmed");
            assert_eq!(simulate.params[1]["sigVerify"], false);
            assert_eq!(simulate.params[1]["replaceRecentBlockhash"], false);
            assert_eq!(simulate.params[1]["minContextSlot"], blockhash_slot);
            assert!(simulate.params[1]["minContextSlot"].as_u64().unwrap() > slot_b);
            let payload = base64::engine::general_purpose::STANDARD
                .decode(simulate.params[0].as_str().unwrap())
                .unwrap();
            let inspected = inspect_transaction(&payload, &[]).expect("valid v0 envelope");
            assert_eq!(inspected.message.version, WireVersion::V0);
            assert_eq!(inspected.signatures.len(), 1);
            assert_eq!(inspected.signatures[0], [0u8; 64]);
            assert_eq!(
                inspected.message.account_keys[0],
                bs58::decode(PUBLIC_WALLET).into_vec().unwrap().as_slice()
            );
            assert_eq!(
                inspected.message.recent_blockhash,
                bs58::decode(FIXED_BLOCKHASH).into_vec().unwrap().as_slice()
            );
            let response_accounts = &case
                .exchanges
                .iter()
                .find(|exchange| exchange.method == "simulateTransaction")
                .unwrap()
                .result["value"]["accounts"];
            assert_eq!(
                response_accounts.as_array().unwrap().len(),
                simulate.params[1]["accounts"]["addresses"]
                    .as_array()
                    .unwrap()
                    .len()
            );
            assert_eq!(
                case.exchanges
                    .iter()
                    .find(|exchange| exchange.method == "simulateTransaction")
                    .unwrap()
                    .result["value"]["err"],
                Value::Null
            );
            for entry in &trace {
                assert_eq!(entry.url, REPLAY_ENDPOINT);
            }
            let stats = signer.stats();
            assert_eq!(stats.connections, 0);
            assert_eq!(stats.identity_calls, 0);
            assert_eq!(stats.sign_calls, 0);
            assert!(signer.requests().is_empty());
            assert_eq!(
                replay.tx_calls(),
                vec![
                    "getLatestBlockhash".to_string(),
                    "getFeeForMessage".to_string(),
                    "simulateTransaction".to_string(),
                ]
            );
        }
    }
}

#[test]
fn early_refusal_simulation_failure_and_syntax_error_exit_codes() {
    // Early refusal before simulation: the fee quote exceeds the network fee
    // bound; zero simulation calls and one complete refused report.
    let mut exchanges = parse_exchanges(&load_case_root("deposit"));
    let mut fee_result = exchanges
        .iter()
        .find(|exchange| exchange.method == "getFeeForMessage")
        .expect("fee exchange")
        .result
        .clone();
    fee_result["value"] = json!(5_001u64);
    set_exchange_result(&mut exchanges, "getFeeForMessage", fee_result);
    let root = TempRoot::new("t37-early-refusal");
    let key = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
    let replay = ReplayHandle::new(REPLAY_ENDPOINT, exchanges);
    let argv = base_argv("deposit", REPLAY_ENDPOINT);
    let (outcome, io) = run_replay(&root, &replay, &argv, None);
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(position_outcome_exit_code(&outcome), 1);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("early refusal report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(
        report.error(),
        Some(uniclaviger_data::position::PositionError::FeeExceeded)
    );
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.confirmation_digest().is_none());
    assert!(report.expires_at().is_none());
    assert!(report.simulation().is_none());
    assert!(root.snapshot_files().is_empty());
    let methods = replay.methods();
    assert!(!methods.iter().any(|method| matches!(
        method.as_str(),
        "simulateTransaction" | "sendTransaction" | "getSignatureStatuses"
    )));
    assert_eq!(
        replay.remaining(),
        1,
        "only the unused simulate exchange remains"
    );
    let document: Value = serde_json::from_str(&io.outputs[0].content).unwrap();
    assert_eq!(document["status"], "refused");
    assert_eq!(document["error"], "FeeExceeded");
    assert_eq!(document["submitted"], false);
    assert!(document["signature"].is_null());
    assert_eq!(signer.stats().connections, 0);

    // Actual simulation failure: one simulate call, exit 1, no preview/send.
    let mut exchanges = parse_exchanges(&load_case_root("deposit"));
    let simulate_result = exchanges
        .iter()
        .find(|exchange| exchange.method == "simulateTransaction")
        .unwrap()
        .result
        .clone();
    let mut failed_result = simulate_result;
    failed_result["value"]["err"] = json!({"InstructionError": [0, {"Custom": 1}]});
    set_exchange_result(&mut exchanges, "simulateTransaction", failed_result);
    let root = TempRoot::new("t37-sim-failed");
    let key = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
    let replay = ReplayHandle::new(REPLAY_ENDPOINT, exchanges);
    let (outcome, io) = run_replay(&root, &replay, &argv, None);
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(position_outcome_exit_code(&outcome), 1);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("simulation failed report");
    assert_eq!(report.status(), PositionStatus::SimulationFailed);
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.confirmation_digest().is_none());
    assert!(report.expires_at().is_none());
    assert!(root.snapshot_files().is_empty());
    assert_eq!(replay.remaining(), 0);
    assert_eq!(
        replay
            .methods()
            .iter()
            .filter(|method| method.as_str() == "simulateTransaction")
            .count(),
        1
    );
    assert!(
        !replay
            .methods()
            .iter()
            .any(|method| matches!(method.as_str(), "sendTransaction" | "getSignatureStatuses"))
    );
    let document: Value = serde_json::from_str(&io.outputs[0].content).unwrap();
    assert_eq!(document["status"], "simulation_failed");
    assert_eq!(document["submitted"], false);
    assert!(document["signature"].is_null());
    assert_eq!(signer.stats().connections, 0);

    // Syntax error: exit 2, stderr only, zero RPC or signer calls.
    let root = TempRoot::new("t37-syntax");
    let replay = ReplayHandle::new(REPLAY_ENDPOINT, Vec::new());
    let mut argv = base_argv("repay", REPLAY_ENDPOINT);
    let amount_index = argv
        .iter()
        .position(|arg| arg == "--liquidity-base-units")
        .unwrap();
    argv.drain(amount_index..amount_index + 2);
    let clock = TestClock::standard();
    let mut io = ScriptedHostIo::new();
    let terminal = run_production_with(
        &argv,
        None,
        None,
        ProductionHostDependencies {
            clock: &clock,
            io: &mut io,
            read_transport: Box::new(replay.read_transport()),
            tx_transport: Box::new(replay.tx_transport()),
            execution_write_transport: Box::new(replay.tx_transport()),
            retry_policy: HostRetryPolicy::standard(),
            sleeper: Box::new(RecordingSleeper::new()),
            store: root.store(),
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
        CliTerminal::Hosted(_) => panic!("syntax error must not host"),
    }
    assert!(replay.methods().is_empty());
    assert!(replay.trace().is_empty());
    assert!(io.outputs.is_empty());
}

#[test]
fn scope_only_and_non_target_scope_old_confirmation_execute_are_refused() {
    // 1. Scope-only (T29 synthetic deposit script): old valid Pyth preview is
    // loaded, then the Scope replan returns ExecutionDisabled before any effect.
    let root = TempRoot::new("t37-scope-execute");
    let digest = pyth_preview_digest(&root);
    let files_before = root.snapshot_files();
    let case = load_all_cases()
        .into_iter()
        .find(|case| case.id == "deposit")
        .unwrap();
    let key = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
    let replay = ReplayHandle::from_case(&case);
    let mut argv = case.argv.clone();
    argv.push("--execute".to_string());
    argv.push("--confirm-digest".to_string());
    argv.push(digest.to_hex());
    argv.push("--signer-socket".to_string());
    argv.push(signer.socket_path().as_str().to_string());
    let (outcome, io) = run_replay(&root, &replay, &argv, Some(signer.socket_path().as_str()));
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(position_outcome_exit_code(&outcome), 1);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("Scope execute refusal");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(
        report.error(),
        Some(uniclaviger_data::position::PositionError::ExecutionDisabled)
    );
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.simulation().is_none());
    assert_eq!(root.snapshot_files().len(), files_before.len());
    let methods = replay.methods();
    assert!(!methods.iter().any(|method| matches!(
        method.as_str(),
        "simulateTransaction" | "sendTransaction" | "getSignatureStatuses" | "getLatestBlockhash"
    )));
    assert!(replay.tx_calls().is_empty());
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "getMultipleAccounts")
            .count(),
        1
    );
    assert!(replay.remaining() > 0, "tx tail must remain unconsumed");
    let stats = signer.stats();
    assert_eq!(stats.connections, 0);
    assert_eq!(stats.identity_calls, 0);
    assert_eq!(stats.sign_calls, 0);
    assert!(signer.requests().is_empty());
    let document: Value = serde_json::from_str(&io.outputs[0].content).unwrap();
    assert_eq!(document["status"], "refused");
    assert_eq!(document["error"], "ExecutionDisabled");
    assert_eq!(document["submitted"], false);
    assert!(document["signature"].is_null());
    assert!(document["confirmationDigest"].is_null());

    // 2. Non-target Scope: target reserve stays Pyth but an obligation borrow
    // reserve uses Scope; the formal replan is still SimulationOnly and the
    // old valid confirmation is refused with ExecutionDisabled.
    let root = TempRoot::new("t37-nontarget-scope-execute");
    let digest = pyth_preview_digest(&root);
    let files_before = root.snapshot_files();
    let (mut lookup, program_accounts, _present) = observed_position_fixture(
        COMMON_FIXTURE,
        PUBLIC_RESERVE,
        Some(PUBLIC_WALLET),
        Some(10_000_000_000),
    );
    if let Some(Some(account)) = lookup.get_mut(NON_TARGET_SCOPE_RESERVE) {
        account.data[64..96].fill(0);
        account.data[96..128].fill(0);
        configure_scope_reserve_data(&mut account.data, PUBLIC_SCOPE_FEED);
    }
    lookup.insert(
        PUBLIC_SCOPE_FEED.to_string(),
        Some(scope_feed_account(
            PUBLIC_SCOPE_FEED,
            FIXED_SLOT,
            FIXED_NOW_MILLIS / 1000,
            1_000_000,
            6,
        )),
    );
    let rpc = ScriptedRpc::empty(REPLAY_ENDPOINT);
    rpc.set_account_lookup(lookup, program_accounts);
    rpc.push_http_json("getGenesisHash", 200, json!(FIXED_GENESIS_HASH));
    let key = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
    let mut argv = base_argv("deposit", REPLAY_ENDPOINT);
    argv.push("--execute".to_string());
    argv.push("--confirm-digest".to_string());
    argv.push(digest.to_hex());
    argv.push("--signer-socket".to_string());
    argv.push(signer.socket_path().as_str().to_string());
    let (outcome, io) = run_scripted(&root, &rpc, &argv, Some(signer.socket_path().as_str()));
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(position_outcome_exit_code(&outcome), 1);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("non-target Scope refusal");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(
        report.error(),
        Some(uniclaviger_data::position::PositionError::ExecutionDisabled)
    );
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.simulation().is_none());
    assert_eq!(root.snapshot_files().len(), files_before.len());
    assert!(
        outcome.task_order.iter().any(|kind| *kind
            == uniclaviger_component_task_contract::contracts::TaskKind::DecodeScopePrices),
        "non-target Scope must still trigger Scope decode before refusing execute"
    );
    assert!(!rpc.methods().iter().any(|method| matches!(
        method.as_str(),
        "simulateTransaction" | "sendTransaction" | "getSignatureStatuses" | "getLatestBlockhash"
    )));
    let stats = signer.stats();
    assert_eq!(stats.connections, 0);
    assert_eq!(stats.identity_calls, 0);
    assert_eq!(stats.sign_calls, 0);
    assert!(signer.requests().is_empty());
    let document: Value = serde_json::from_str(&io.outputs[0].content).unwrap();
    assert_eq!(document["status"], "refused");
    assert_eq!(document["error"], "ExecutionDisabled");
    assert_eq!(document["submitted"], false);
    assert!(document["signature"].is_null());
    assert!(document["confirmationDigest"].is_null());
}

#[test]
fn t47_stale_farm_four_action_replay_default_and_simulate_only() {
    let manifest = scope::load_json(FARM_CLI_MANIFEST);
    assert_eq!(manifest["synthetic"], Value::Bool(true));
    assert_eq!(manifest["fixtureSet"], "klend/position/scope/farm-cli");
    assert_eq!(
        manifest["baseCaptureSha256"],
        "c2f811650e2d797e7162cc03df8954cec64552ff2fc87bf70353211306483ad6"
    );
    let cases = manifest["cases"].as_array().expect("farm manifest cases");
    assert_eq!(cases.len(), 4);
    let mut seen = Vec::new();
    for case in cases {
        let id = case["id"].as_str().expect("case id");
        seen.push(id.to_string());
        let fixture_key = case["fixture"].as_str().expect("fixture path");
        let fixture = scope::load_json(fixture_key);
        assert_eq!(fixture["synthetic"], Value::Bool(true));
        assert_eq!(fixture["caseId"], id);
        assert_eq!(fixture["expected"]["status"], "simulated");
        assert_eq!(fixture["expected"]["exitCode"], 0);
        assert_eq!(fixture["expected"]["submitted"], false);
        assert_eq!(fixture["expected"]["simulateTransactionCalls"], 1);
        assert_eq!(fixture["expected"]["signerContacts"], 0);
        assert_eq!(fixture["expected"]["sendTransactionCalls"], 0);
        assert_eq!(fixture["expected"]["signatureStatusCalls"], 0);
        assert_eq!(fixture["expected"]["previewFiles"], 0);
        assert_eq!(fixture["expected"]["warning"], "SimulationOnly");
        assert_eq!(fixture["syntheticSimulationResponse"], Value::Bool(true));
        assert_eq!(fixture["explorationResponsesSynthetic"], Value::Bool(true));
        let tokens = &fixture["publicVector"];
        let argv = farm_argv(&fixture);
        assert_eq!(argv, case_argv_strings(&fixture));
        for simulate_only in [false, true] {
            let root = TempRoot::new(&format!("t47-farm-cli-{id}-{simulate_only}"));
            let key = RuntimeKey::generate();
            let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
            let replay = ReplayHandle::new(FARM_REPLAY_ENDPOINT, parse_exchanges(&fixture));
            let mut run_argv = argv.clone();
            if simulate_only {
                run_argv.push("--simulate-only".to_string());
            }
            run_argv.push("--signer-socket".to_string());
            run_argv.push(signer.socket_path().as_str().to_string());
            let (outcome, io) = run_replay(
                &root,
                &replay,
                &run_argv,
                Some(signer.socket_path().as_str()),
            );
            assert_eq!(
                outcome.status,
                HostStatus::Reported,
                "{id}: {:?}",
                outcome.errors
            );
            assert_eq!(position_outcome_exit_code(&outcome), 0, "{id}");
            assert_eq!(io.outputs.len(), 1, "{id}");
            io.assert_no_prompts();
            let report = outcome.report.as_ref().expect("farm simulated report");
            assert_eq!(report.status(), PositionStatus::Simulated, "{id}");
            assert_eq!(report.submitted(), Some(false));
            assert!(report.signature().is_none());
            assert!(report.confirmation_digest().is_none());
            assert!(report.expires_at().is_none());
            assert!(report.next_action().is_none());
            assert!(report.error().is_none());
            assert!(
                report
                    .warnings()
                    .iter()
                    .any(|warning| warning == "SimulationOnly")
            );
            assert!(
                report
                    .warnings()
                    .iter()
                    .all(|warning| warning != "PreviewExpiresIn300Seconds")
            );
            assert!(report.quote().is_some());
            assert!(report.risk().is_some());
            assert!(report.simulation().is_some());
            assert!(!report.accounts().is_empty());
            let fees = report.fees().expect("fees present");
            assert!(fees.network_fee_lamports().unwrap_or(0) <= 5_000);
            assert!(fees.rent_lamports() <= 10_000_000);
            assert!(report.rent().is_empty(), "existing accounts add no rent");
            assert!(root.snapshot_files().is_empty(), "no preview may be stored");
            let stats = signer.stats();
            assert_eq!(stats.connections, 0);
            assert_eq!(stats.identity_calls, 0);
            assert_eq!(stats.sign_calls, 0);
            assert!(signer.requests().is_empty());
            assert_eq!(replay.remaining(), 0, "{id}: all exchanges used");
            assert_eq!(
                replay.tx_calls(),
                vec![
                    "getLatestBlockhash".to_string(),
                    "getFeeForMessage".to_string(),
                    "simulateTransaction".to_string(),
                ]
            );
            let methods = replay.methods();
            assert_eq!(
                methods
                    .iter()
                    .filter(|method| method.as_str() == "simulateTransaction")
                    .count(),
                1
            );
            assert_eq!(
                methods
                    .iter()
                    .filter(|method| method.as_str() == "getMultipleAccounts")
                    .count(),
                1
            );
            assert!(!methods.iter().any(|method| matches!(
                method.as_str(),
                "sendTransaction" | "getSignatureStatuses" | "getSlot" | "getBlockTime"
            )));
            let output: Value = serde_json::from_str(&io.outputs[0].content).unwrap();
            assert_eq!(output["schemaVersion"], "tx-output/v2");
            assert_eq!(output["mode"], "simulate");
            assert_eq!(output["status"], "simulated");
            assert_eq!(output["submitted"], false);
            assert!(output["signature"].is_null());
            assert!(output["confirmationDigest"].is_null());
            assert!(output["expiresAt"].is_null());
            assert!(output["nextAction"].is_null());
            assert_eq!(output["command"], fixture["command"]);
            assert_eq!(output["wallet"], tokens["wallet"]);
            assert_eq!(output["market"], tokens["market"]);
            assert_eq!(output["obligation"], tokens["obligation"]);
            assert_eq!(output["reserve"], tokens["reserve"]);
            let trace = replay.trace();
            let batch = trace
                .iter()
                .find(|entry| entry.method == "getMultipleAccounts")
                .unwrap();
            assert_eq!(batch.transport, "read");
            assert_eq!(batch.params[1]["commitment"], "confirmed");
            assert_eq!(batch.params[1]["encoding"], "base64");
            let slot_b = fixture["slots"]["B"].as_u64().unwrap();
            let slot_f = fixture["slots"]["F"].as_u64().unwrap();
            let blockhash_slot = fixture["slots"]["blockhashContextSlot"].as_u64().unwrap();
            assert!(slot_b > slot_f);
            assert!(blockhash_slot > slot_b);
            assert_eq!(batch.params[1]["minContextSlot"], slot_f);
            let batch_addresses: Vec<&str> = batch.params[0]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap())
                .collect();
            assert!(batch_addresses.contains(&T40_FARMS_PROGRAM));
            let collateral = matches!(id, "deposit" | "withdraw");
            for farm in [
                T40_USDC_FARM_STATE,
                T40_USDC_USER_STATE,
                T40_CBBTC_FARM_STATE,
            ] {
                assert_eq!(
                    batch_addresses.contains(&farm),
                    collateral,
                    "{id}: Farm role demand side mismatch for {farm}"
                );
            }
            let latest = trace
                .iter()
                .find(|entry| entry.method == "getLatestBlockhash")
                .unwrap();
            assert_eq!(latest.transport, "tx");
            assert_eq!(latest.params[0]["minContextSlot"], slot_b);
            let fee = trace
                .iter()
                .find(|entry| entry.method == "getFeeForMessage")
                .unwrap();
            assert_eq!(fee.transport, "tx");
            assert_eq!(fee.params[1]["minContextSlot"], blockhash_slot);
            let simulate = trace
                .iter()
                .find(|entry| entry.method == "simulateTransaction")
                .unwrap();
            assert_eq!(simulate.transport, "tx");
            assert_eq!(simulate.params[1]["encoding"], "base64");
            assert_eq!(simulate.params[1]["commitment"], "confirmed");
            assert_eq!(simulate.params[1]["sigVerify"], false);
            assert_eq!(simulate.params[1]["replaceRecentBlockhash"], false);
            assert_eq!(simulate.params[1]["minContextSlot"], blockhash_slot);
            let payload = base64::engine::general_purpose::STANDARD
                .decode(simulate.params[0].as_str().unwrap())
                .unwrap();
            let inspected = inspect_transaction(&payload, &[]).expect("valid v0 envelope");
            assert_eq!(inspected.message.version, WireVersion::V0);
            assert_eq!(inspected.signatures.len(), 1);
            assert_eq!(inspected.signatures[0], [0u8; 64]);
            for entry in &trace {
                assert_eq!(entry.url, FARM_REPLAY_ENDPOINT);
            }
        }
    }
    seen.sort();
    assert_eq!(seen, vec!["borrow", "deposit", "repay", "withdraw"]);
}

fn case_argv_strings(fixture: &Value) -> Vec<String> {
    fixture["argv"]
        .as_array()
        .expect("fixture argv")
        .iter()
        .map(|value| value.as_str().expect("argv string").to_string())
        .collect()
}

#[test]
fn t47_stale_farm_refusal_matrix_early_failed_and_syntax() {
    let deposit = load_farm_case("deposit");
    let argv = farm_argv(&deposit);
    let root = TempRoot::new("t47-farm-early-refusal");
    let key = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
    let mut exchanges = parse_exchanges(&deposit);
    let mut fee_result = exchanges
        .iter()
        .find(|exchange| exchange.method == "getFeeForMessage")
        .expect("fee exchange")
        .result
        .clone();
    fee_result["value"] = json!(5_001u64);
    set_exchange_result(&mut exchanges, "getFeeForMessage", fee_result);
    let replay = ReplayHandle::new(FARM_REPLAY_ENDPOINT, exchanges);
    let mut run_argv = argv.clone();
    run_argv.push("--signer-socket".to_string());
    run_argv.push(signer.socket_path().as_str().to_string());
    let (outcome, io) = run_replay(
        &root,
        &replay,
        &run_argv,
        Some(signer.socket_path().as_str()),
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(position_outcome_exit_code(&outcome), 1);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("early refused report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(
        report.error(),
        Some(uniclaviger_data::position::PositionError::FeeExceeded)
    );
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.confirmation_digest().is_none());
    assert!(report.expires_at().is_none());
    assert!(report.simulation().is_none());
    assert!(root.snapshot_files().is_empty());
    let methods = replay.methods();
    assert!(!methods.iter().any(|method| matches!(
        method.as_str(),
        "simulateTransaction" | "sendTransaction" | "getSignatureStatuses"
    )));
    assert_eq!(
        replay.remaining(),
        1,
        "only unused simulate exchange remains"
    );
    assert_eq!(
        replay.tx_calls(),
        vec!["getLatestBlockhash", "getFeeForMessage"]
    );
    let stats = signer.stats();
    assert_eq!(stats.connections, 0);
    assert_eq!(stats.sign_calls, 0);
    let document: Value = serde_json::from_str(&io.outputs[0].content).unwrap();
    assert_eq!(document["status"], "refused");
    assert_eq!(document["error"], "FeeExceeded");
    assert_eq!(document["submitted"], false);
    assert!(document["signature"].is_null());
    assert!(document["confirmationDigest"].is_null());

    // Failed simulation: exactly one simulate, exit 1, no preview/signer/send/status.
    let failed_root = TempRoot::new("t47-farm-sim-failed");
    let failed_key = RuntimeKey::generate();
    let failed_signer = FakeSignerServer::start(failed_root.path(), failed_key, SignerMode::Normal);
    let mut exchanges = parse_exchanges(&deposit);
    let simulate_result = exchanges
        .iter()
        .find(|exchange| exchange.method == "simulateTransaction")
        .expect("simulate exchange")
        .result
        .clone();
    let mut failed_result = simulate_result;
    failed_result["value"]["err"] = json!({"InstructionError": [0, {"Custom": 1}]});
    set_exchange_result(&mut exchanges, "simulateTransaction", failed_result);
    let replay = ReplayHandle::new(FARM_REPLAY_ENDPOINT, exchanges);
    let mut run_argv = argv.clone();
    run_argv.push("--signer-socket".to_string());
    run_argv.push(failed_signer.socket_path().as_str().to_string());
    let (outcome, io) = run_replay(
        &failed_root,
        &replay,
        &run_argv,
        Some(failed_signer.socket_path().as_str()),
    );
    assert_eq!(outcome.status, HostStatus::Reported);
    assert_eq!(position_outcome_exit_code(&outcome), 1);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("failed simulation report");
    assert_eq!(report.status(), PositionStatus::SimulationFailed);
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.confirmation_digest().is_none());
    assert!(report.expires_at().is_none());
    assert!(failed_root.snapshot_files().is_empty());
    assert_eq!(replay.remaining(), 0);
    assert_eq!(
        replay
            .methods()
            .iter()
            .filter(|method| method.as_str() == "simulateTransaction")
            .count(),
        1
    );
    assert!(
        !replay
            .methods()
            .iter()
            .any(|method| matches!(method.as_str(), "sendTransaction" | "getSignatureStatuses"))
    );
    let stats = failed_signer.stats();
    assert_eq!(stats.connections, 0);
    assert_eq!(stats.sign_calls, 0);
    let document: Value = serde_json::from_str(&io.outputs[0].content).unwrap();
    assert_eq!(document["status"], "simulation_failed");
    assert_eq!(document["submitted"], false);
    assert!(document["signature"].is_null());

    // Syntax error: exit 2, stderr only, zero RPC or signer calls.
    let syntax_root = TempRoot::new("t47-farm-syntax");
    let syntax_replay = ReplayHandle::new(FARM_REPLAY_ENDPOINT, Vec::new());
    let mut bad_argv = argv.clone();
    let amount_index = bad_argv
        .iter()
        .position(|arg| arg == "--liquidity-base-units")
        .expect("amount flag");
    bad_argv.drain(amount_index..amount_index + 2);
    let clock = TestClock::standard();
    let mut io = ScriptedHostIo::new();
    let terminal = run_production_with(
        &bad_argv,
        None,
        None,
        ProductionHostDependencies {
            clock: &clock,
            io: &mut io,
            read_transport: Box::new(syntax_replay.read_transport()),
            tx_transport: Box::new(syntax_replay.tx_transport()),
            execution_write_transport: Box::new(syntax_replay.tx_transport()),
            retry_policy: HostRetryPolicy::standard(),
            sleeper: Box::new(RecordingSleeper::new()),
            store: syntax_root.store(),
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
        CliTerminal::Hosted(_) => panic!("syntax error must not host"),
    }
    assert!(syntax_replay.methods().is_empty());
    assert!(io.outputs.is_empty());
}

#[test]
fn t47_stale_farm_old_confirmation_execute_is_execution_disabled_for_target_and_non_target() {
    let fixture = load_farm_case("deposit");
    let argv = farm_argv(&fixture);
    let request = PositionRequest::new(
        Scope::new("default", Network::MainnetBeta),
        Some(WalletAddress::parse(PUBLIC_WALLET).unwrap()),
        AccountId::new(PUBLIC_MARKET),
        Some(AccountId::new(PUBLIC_OBLIGATION)),
        AccountId::new(PUBLIC_RESERVE),
        PositionAction::deposit(100).unwrap(),
        PositionMode::Simulate,
    )
    .unwrap();

    // Named target stale/Farm replay: target USDC Farm plus non-target cbBTC Farm/stale.
    let root = TempRoot::new("t47-farm-old-confirm");
    let digest = pyth_preview_digest_for(&root, &request, &argv, FARM_REPLAY_ENDPOINT);
    let files_before = root.snapshot_files();
    assert!(!files_before.is_empty());
    let key = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
    let replay = ReplayHandle::new(FARM_REPLAY_ENDPOINT, parse_exchanges(&fixture));
    let mut execute_argv = argv.clone();
    execute_argv.push("--execute".to_string());
    execute_argv.push("--confirm-digest".to_string());
    execute_argv.push(digest.to_hex());
    execute_argv.push("--signer-socket".to_string());
    execute_argv.push(signer.socket_path().as_str().to_string());
    let (outcome, io) = run_replay(
        &root,
        &replay,
        &execute_argv,
        Some(signer.socket_path().as_str()),
    );
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(position_outcome_exit_code(&outcome), 1);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("farm execute refusal");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(
        report.error(),
        Some(uniclaviger_data::position::PositionError::ExecutionDisabled)
    );
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.simulation().is_none());
    assert_eq!(root.snapshot_files().len(), files_before.len());
    let methods = replay.methods();
    assert!(!methods.iter().any(|method| matches!(
        method.as_str(),
        "simulateTransaction" | "sendTransaction" | "getSignatureStatuses" | "getLatestBlockhash"
    )));
    assert!(replay.tx_calls().is_empty());
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "getMultipleAccounts")
            .count(),
        1
    );
    assert!(replay.remaining() > 0, "tx tail remains unconsumed");
    assert_eq!(signer.stats().connections, 0);
    assert_eq!(signer.stats().identity_calls, 0);
    assert_eq!(signer.stats().sign_calls, 0);
    assert!(signer.requests().is_empty());
    assert!(
        outcome.task_order.iter().any(|kind| *kind
            == uniclaviger_component_task_contract::contracts::TaskKind::DecodeScopePrices)
    );
    let document: Value = serde_json::from_str(&io.outputs[0].content).unwrap();
    assert_eq!(document["status"], "refused");
    assert_eq!(document["error"], "ExecutionDisabled");
    assert_eq!(document["submitted"], false);
    assert!(document["signature"].is_null());
    assert!(document["confirmationDigest"].is_null());

    // Non-target-only Farm/stale: clear target Farm and target/obligation stale
    // flags in both exploration and final batch, leaving only non-target cbBTC
    // collateral Farm/stale as the restricted extension trigger.
    let mut non_target_fixture = fixture.clone();
    let target_reserve = fixture["publicVector"]["usdcReserve"]
        .as_str()
        .expect("usdc reserve");
    let obligation = fixture["publicVector"]["obligation"]
        .as_str()
        .expect("obligation");
    mutate_farm_replay_non_target_only(
        &mut non_target_fixture,
        target_reserve,
        obligation,
        T40_USDC_FARM_STATE,
        T40_USDC_USER_STATE,
    );
    let non_target_root = TempRoot::new("t47-farm-nontarget-old-confirm");
    let non_target_digest =
        pyth_preview_digest_for(&non_target_root, &request, &argv, FARM_REPLAY_ENDPOINT);
    let non_target_files = non_target_root.snapshot_files();
    assert!(!non_target_files.is_empty());
    let non_target_key = RuntimeKey::generate();
    let non_target_signer =
        FakeSignerServer::start(non_target_root.path(), non_target_key, SignerMode::Normal);
    let replay = ReplayHandle::new(FARM_REPLAY_ENDPOINT, parse_exchanges(&non_target_fixture));
    let mut non_target_argv = argv.clone();
    non_target_argv.push("--execute".to_string());
    non_target_argv.push("--confirm-digest".to_string());
    non_target_argv.push(non_target_digest.to_hex());
    non_target_argv.push("--signer-socket".to_string());
    non_target_argv.push(non_target_signer.socket_path().as_str().to_string());
    let (outcome, io) = run_replay(
        &non_target_root,
        &replay,
        &non_target_argv,
        Some(non_target_signer.socket_path().as_str()),
    );
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(position_outcome_exit_code(&outcome), 1);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("non-target farm refusal");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(
        report.error(),
        Some(uniclaviger_data::position::PositionError::ExecutionDisabled)
    );
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.simulation().is_none());
    assert_eq!(
        non_target_root.snapshot_files().len(),
        non_target_files.len()
    );
    let methods = replay.methods();
    assert!(!methods.iter().any(|method| matches!(
        method.as_str(),
        "simulateTransaction" | "sendTransaction" | "getSignatureStatuses" | "getLatestBlockhash"
    )));
    assert!(replay.tx_calls().is_empty());
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "getMultipleAccounts")
            .count(),
        1
    );
    assert!(
        outcome.task_order.iter().any(|kind| *kind
            == uniclaviger_component_task_contract::contracts::TaskKind::DecodeScopePrices),
        "non-target stale/Farm must trigger Scope decode before refusing execute"
    );
    assert_eq!(non_target_signer.stats().connections, 0);
    assert_eq!(non_target_signer.stats().sign_calls, 0);
    assert!(non_target_signer.requests().is_empty());
    let document: Value = serde_json::from_str(&io.outputs[0].content).unwrap();
    assert_eq!(document["status"], "refused");
    assert_eq!(document["error"], "ExecutionDisabled");
    assert_eq!(document["submitted"], false);
}

const BTU_FIXTURE: &str = "rpc/position-btu-mainnet/withdraw-100.json";
const BTU_REPLAY_ENDPOINT: &str = "https://rpc.position-btu-mainnet.invalid/replay";
const BTU_MARKET: &str = "Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk";
const BTU_OBLIGATION: &str = "2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw";
const BTU_RESERVE: &str = "5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR";
const BTU_SCOPE_FEED: &str = "3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH";

#[test]
fn btu_twap_disabled_scope_withdraw_simulate_only_replay_and_all_liquidity_refusal() {
    let fixture = scope::load_json(BTU_FIXTURE);
    assert_eq!(fixture["synthetic"], Value::Bool(false));
    assert_eq!(fixture["capture"], "public-mainnet-read-only-simulation");
    assert_eq!(fixture["expected"]["status"], "simulated");
    assert_eq!(fixture["expected"]["exitCode"], 0);
    assert_eq!(fixture["expected"]["submitted"], false);
    assert_eq!(fixture["expected"]["warning"], "PreviewExpiresIn300Seconds");
    assert_eq!(fixture["expected"]["simulateTransactionCalls"], 1);
    assert_eq!(fixture["expected"]["sendTransactionCalls"], 0);
    assert_eq!(fixture["expected"]["signatureStatusCalls"], 0);
    assert_eq!(fixture["expected"]["signerContacts"], 0);
    assert_eq!(fixture["expected"]["previewFiles"], 1);
    let fixture_argv = case_argv_strings(&fixture);
    assert_eq!(fixture_argv[0], "withdraw-collateral");
    assert_eq!(
        fixture["argv"][fixture_argv
            .iter()
            .position(|arg| arg == "--rpc-url")
            .unwrap()
            + 1],
        BTU_REPLAY_ENDPOINT
    );
    for (flag, expected) in [
        ("--market", BTU_MARKET),
        ("--reserve", BTU_RESERVE),
        ("--obligation", BTU_OBLIGATION),
        ("--wallet", PUBLIC_WALLET),
        ("--collateral-base-units", "100"),
    ] {
        let index = fixture_argv.iter().position(|arg| arg == flag).unwrap();
        assert_eq!(fixture_argv[index + 1], expected, "{flag}");
    }

    for simulate_only in [false, true] {
        let root = TempRoot::new(&format!("btu-cli-withdraw-{simulate_only}"));
        let key = RuntimeKey::generate();
        let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
        let replay = ReplayHandle::new(BTU_REPLAY_ENDPOINT, parse_exchanges(&fixture));
        let mut argv = fixture_argv.clone();
        if simulate_only {
            argv.push("--simulate-only".to_string());
        }
        argv.push("--signer-socket".to_string());
        argv.push(signer.socket_path().as_str().to_string());
        let (outcome, io) = run_replay(&root, &replay, &argv, Some(signer.socket_path().as_str()));
        assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
        assert_eq!(position_outcome_exit_code(&outcome), 0);
        assert_eq!(io.outputs.len(), 1);
        io.assert_no_prompts();
        let report = outcome.report.as_ref().expect("Btu simulated report");
        assert_eq!(report.status(), PositionStatus::Simulated);
        assert_eq!(report.submitted(), Some(false));
        assert!(report.signature().is_none());
        let digest = report
            .confirmation_digest()
            .expect("verified-market executable simulation digest");
        assert_eq!(digest.to_hex().len(), 64);
        assert!(digest.to_hex().bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert!(report.expires_at().is_some());
        assert!(report.next_action().is_some());
        assert!(report.error().is_none());
        assert!(
            report
                .warnings()
                .iter()
                .all(|warning| warning != "SimulationOnly")
        );
        assert!(
            report
                .warnings()
                .iter()
                .any(|warning| warning == "PreviewExpiresIn300Seconds")
        );
        assert!(report.quote().is_some());
        assert!(report.risk().is_some());
        assert!(report.simulation().is_some());
        assert_eq!(report.accounts().len(), 15);
        assert!(report.rent().is_empty());
        assert_eq!(report.total_rent_lamports(), 0);
        let fees = report.fees().expect("fees present");
        assert!(fees.network_fee_lamports().unwrap_or(0) <= 5_000);
        assert!(fees.rent_lamports() <= 10_000_000);
        let preview_files = root.snapshot_files();
        assert!(
            preview_files.iter().any(|file| {
                file.relative_path.contains("position-previews/v2")
                    && file.relative_path.ends_with(".json")
            }),
            "verified-market executable simulation stores one preview record"
        );
        let stats = signer.stats();
        assert_eq!(stats.connections, 0);
        assert_eq!(stats.identity_calls, 0);
        assert_eq!(stats.sign_calls, 0);
        assert!(signer.requests().is_empty());
        assert_eq!(replay.remaining(), 0, "all captured exchanges used");
        assert_eq!(
            replay.tx_calls(),
            vec![
                "getLatestBlockhash".to_string(),
                "getFeeForMessage".to_string(),
                "simulateTransaction".to_string(),
            ]
        );
        let methods = replay.methods();
        assert_eq!(
            methods
                .iter()
                .filter(|method| method.as_str() == "simulateTransaction")
                .count(),
            1
        );
        assert_eq!(
            methods
                .iter()
                .filter(|method| method.as_str() == "getMultipleAccounts")
                .count(),
            1
        );
        assert!(!methods.iter().any(|method| matches!(
            method.as_str(),
            "sendTransaction" | "getSignatureStatuses" | "getSlot" | "getBlockTime"
        )));
        let trace = replay.trace();
        let batch = trace
            .iter()
            .find(|entry| entry.method == "getMultipleAccounts")
            .unwrap();
        assert_eq!(batch.transport, "read");
        assert_eq!(batch.params[1]["commitment"], "confirmed");
        assert_eq!(batch.params[1]["encoding"], "base64");
        let slot_b = fixture["slots"]["B"].as_u64().unwrap();
        let blockhash_slot = fixture["slots"]["blockhashContextSlot"].as_u64().unwrap();
        assert_eq!(batch.params[1]["minContextSlot"], slot_b);
        let batch_addresses = batch.params[0].as_array().unwrap();
        assert_eq!(
            batch_addresses
                .iter()
                .filter(|address| address.as_str() == Some(BTU_SCOPE_FEED))
                .count(),
            1
        );
        assert!(
            batch_addresses
                .iter()
                .any(|address| address.as_str() == Some(T40_FARMS_PROGRAM)),
            "stale obligation extension must demand the Farms program"
        );
        for absent_farm in [
            T40_USDC_FARM_STATE,
            T40_USDC_USER_STATE,
            T40_CBBTC_FARM_STATE,
        ] {
            assert!(
                !batch_addresses
                    .iter()
                    .any(|address| address.as_str() == Some(absent_farm)),
                "empty Farm configuration must not demand {absent_farm}"
            );
        }
        let fee = trace
            .iter()
            .find(|entry| entry.method == "getFeeForMessage")
            .unwrap();
        assert_eq!(fee.params[1]["minContextSlot"], blockhash_slot);
        let simulate = trace
            .iter()
            .find(|entry| entry.method == "simulateTransaction")
            .unwrap();
        assert_eq!(simulate.transport, "tx");
        assert_eq!(simulate.params[1]["sigVerify"], false);
        assert_eq!(simulate.params[1]["replaceRecentBlockhash"], false);
        assert_eq!(simulate.params[1]["minContextSlot"], blockhash_slot);
        let payload = base64::engine::general_purpose::STANDARD
            .decode(simulate.params[0].as_str().unwrap())
            .unwrap();
        let inspected = inspect_transaction(&payload, &[]).expect("valid v0 envelope");
        assert_eq!(inspected.message.version, WireVersion::V0);
        assert_eq!(inspected.signatures.len(), 1);
        assert_eq!(inspected.signatures[0], [0u8; 64]);
        for entry in &trace {
            assert_eq!(entry.url, BTU_REPLAY_ENDPOINT);
        }
        let document: Value = serde_json::from_str(&io.outputs[0].content).unwrap();
        assert_eq!(document["schemaVersion"], "tx-output/v2");
        assert_eq!(document["mode"], "simulate");
        assert_eq!(document["status"], "simulated");
        assert_eq!(document["submitted"], false);
        assert!(document["signature"].is_null());
        let digest_text = document["confirmationDigest"]
            .as_str()
            .expect("verified-market confirmation digest");
        assert_eq!(digest_text.len(), 64);
        assert!(digest_text.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert!(document["expiresAt"].is_string());
        assert!(document["nextAction"].is_string());
        assert_eq!(document["command"], "withdraw-collateral");
        assert_eq!(document["wallet"], PUBLIC_WALLET);
        assert_eq!(document["market"], BTU_MARKET);
        assert_eq!(document["obligation"], BTU_OBLIGATION);
        assert_eq!(document["reserve"], BTU_RESERVE);
        assert_eq!(document["quote"]["expectedLiquidity"], "102");
        assert_eq!(document["warnings"], json!(["PreviewExpiresIn300Seconds"]));
    }

    // The same captured market state rejects --all for the proven liquidity
    // shortfall (available liquidity below full position), never as an
    // unsupported oracle configuration.
    let mut all_argv = fixture_argv.clone();
    let amount_index = all_argv
        .iter()
        .position(|arg| arg == "--collateral-base-units")
        .unwrap();
    all_argv[amount_index] = "--all".to_string();
    all_argv.remove(amount_index + 1);
    let root = TempRoot::new("btu-cli-withdraw-all-liquidity");
    let key = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
    let replay = ReplayHandle::new(BTU_REPLAY_ENDPOINT, parse_exchanges(&fixture));
    let mut run_argv = all_argv.clone();
    run_argv.push("--signer-socket".to_string());
    run_argv.push(signer.socket_path().as_str().to_string());
    let (outcome, io) = run_replay(
        &root,
        &replay,
        &run_argv,
        Some(signer.socket_path().as_str()),
    );
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(position_outcome_exit_code(&outcome), 1);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("Btu --all refusal report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(
        report.error(),
        Some(uniclaviger_data::position::PositionError::Write {
            code: uniclaviger_data::write::WriteErrorCode::InsufficientLiquidity,
        })
    );
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.confirmation_digest().is_none());
    assert!(report.expires_at().is_none());
    assert!(report.simulation().is_none());
    assert!(report.accounts().is_empty());
    assert!(root.snapshot_files().is_empty());
    let methods = replay.methods();
    assert!(!methods.iter().any(|method| matches!(
        method.as_str(),
        "getLatestBlockhash"
            | "getFeeForMessage"
            | "simulateTransaction"
            | "sendTransaction"
            | "getSignatureStatuses"
    )));
    assert_eq!(replay.remaining(), 3, "tx tail remains unconsumed");
    assert!(replay.tx_calls().is_empty());
    let stats = signer.stats();
    assert_eq!(stats.connections, 0);
    assert_eq!(stats.identity_calls, 0);
    assert_eq!(stats.sign_calls, 0);
    assert!(signer.requests().is_empty());
    let document: Value = serde_json::from_str(&io.outputs[0].content).unwrap();
    assert_eq!(document["status"], "refused");
    assert_eq!(document["error"], "InsufficientLiquidity");
    assert_eq!(document["submitted"], false);
    assert!(document["signature"].is_null());
    assert!(document["confirmationDigest"].is_null());
}

#[test]
fn btu_verified_market_execute_replans_resimulates_and_stops_at_signer_identity() {
    let fixture = scope::load_json(BTU_FIXTURE);
    let fixture_argv = case_argv_strings(&fixture);
    let root = TempRoot::new("btu-cli-execute-allow-boundary");

    // First produce the verified-market executable preview with no signer.
    let preview_replay = ReplayHandle::new(BTU_REPLAY_ENDPOINT, parse_exchanges(&fixture));
    let (preview_outcome, preview_io) = run_replay(&root, &preview_replay, &fixture_argv, None);
    assert_eq!(
        preview_outcome.status,
        HostStatus::Reported,
        "{:?}",
        preview_outcome.errors
    );
    assert_eq!(position_outcome_exit_code(&preview_outcome), 0);
    assert_eq!(preview_io.outputs.len(), 1);
    let preview_report = preview_outcome.report.as_ref().expect("BTU preview report");
    assert_eq!(preview_report.status(), PositionStatus::Simulated);
    let digest = preview_report
        .confirmation_digest()
        .expect("verified-market preview digest");
    let files_before = root.snapshot_files();
    assert!(
        files_before
            .iter()
            .any(|file| file.relative_path.contains("position-previews/v2"))
    );

    // Execute replans and re-simulates the same verified market/reserve, then
    // reaches the independent signer identity gate (never ExecutionDisabled).
    let key = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
    let execute_replay = ReplayHandle::new(BTU_REPLAY_ENDPOINT, parse_exchanges(&fixture));
    let mut execute_argv = fixture_argv.clone();
    execute_argv.push("--execute".to_string());
    execute_argv.push("--confirm-digest".to_string());
    execute_argv.push(digest.to_hex());
    execute_argv.push("--signer-socket".to_string());
    execute_argv.push(signer.socket_path().as_str().to_string());
    let (outcome, io) = run_replay(
        &root,
        &execute_replay,
        &execute_argv,
        Some(signer.socket_path().as_str()),
    );
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(position_outcome_exit_code(&outcome), 1);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("BTU execute report");
    assert_eq!(report.status(), PositionStatus::Rejected);
    assert_eq!(
        report.error(),
        Some(uniclaviger_data::position::PositionError::Write {
            code: uniclaviger_data::write::WriteErrorCode::SignerIdentityMismatch,
        })
    );
    assert_ne!(
        report.error(),
        Some(uniclaviger_data::position::PositionError::ExecutionDisabled)
    );
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert_eq!(
        execute_replay.tx_calls(),
        vec![
            "getLatestBlockhash".to_string(),
            "getFeeForMessage".to_string(),
            "simulateTransaction".to_string(),
        ],
        "execute must replan, compile, and resimulate before the signer gate"
    );
    assert_eq!(execute_replay.remaining(), 0);
    let methods = execute_replay.methods();
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "simulateTransaction")
            .count(),
        1,
        "only the execute replan simulation runs on this replay handle"
    );
    assert!(
        !methods
            .iter()
            .any(|method| matches!(method.as_str(), "sendTransaction" | "getSignatureStatuses"))
    );
    let stats = signer.stats();
    assert_eq!(stats.connections, 1);
    assert_eq!(stats.identity_calls, 1);
    assert_eq!(stats.sign_calls, 0);
    assert_eq!(
        root.snapshot_files().len(),
        files_before.len(),
        "signer identity mismatch must not mutate the original preview"
    );
    let document: Value = serde_json::from_str(&io.outputs[0].content).unwrap();
    assert_eq!(document["status"], "rejected");
    assert_eq!(document["error"], "SignerIdentityMismatch");
    assert_eq!(document["submitted"], false);
    assert!(document["signature"].is_null());
}
