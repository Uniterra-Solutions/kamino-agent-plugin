//! T17 staged operation CLI acceptance (C1 deposit; later C2–C4 add withdraw,
//! repay and borrow). Every case calls the same shared argv -> Host entry used
//! by the binary with T05 isolated transports, inspects the complete v0
//! simulate payload independently and proves zero signer, prompt, send and
//! status effects.

mod position_support;

#[path = "../src/position_cli.rs"]
mod position_cli;

#[rustfmt::skip]
#[path = "position_cases/deposit.rs"]
mod deposit;

use std::collections::BTreeMap;
use std::str::FromStr;

use base64::Engine as _;
use kamino_agent_data::contracts::ProcessResult;
use kamino_agent_data::position::{
    PositionAccountSnapshot, PositionChainContext, PositionCompletenessEvidence, PositionPlan,
    PositionRequest, PositionSnapshot,
};
use kamino_agent_data::shapes::{AccountId, RequestId, SafeError, SafeErrorCode, Timestamp};
use kamino_agent_host::{
    HostRetryPolicy, HostStatus, PositionHostOutcome, PositionNonceSource, PositionPlannerPort,
    RealTaskRunner,
};
use kamino_agent_plugin_klend::PositionPlannerTask as KlendPlannerTask;
use serde_json::{Value, json};
use solana_pubkey::Pubkey;

use deposit::{DepositCliCapture, assert_deposit_cli_simulated};
use position_cli::{CliTerminal, HostDependencies, hosted_exit_code, run_with};
use position_support::*;

const ENDPOINT: &str = "https://rpc.position-cli.invalid/rpc";
const FIXTURE_NONCE: &str = "nonce_01-AbC";
const TOKEN_LEGACY_BYTES: [u8; 32] = [
    6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237,
    95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
];
const ATA_PROGRAM_BYTES: [u8; 32] = [
    140, 151, 37, 143, 78, 36, 137, 241, 187, 61, 16, 41, 20, 142, 13, 131, 11, 90, 19, 153, 218,
    255, 16, 132, 4, 142, 123, 216, 219, 233, 248, 89,
];

fn token_legacy_program() -> Pubkey {
    Pubkey::new_from_array(TOKEN_LEGACY_BYTES)
}

fn ata_program() -> Pubkey {
    Pubkey::new_from_array(ATA_PROGRAM_BYTES)
}

#[derive(Clone)]
struct FixtureAccount {
    owner: String,
    data: Vec<u8>,
    lamports: u64,
}

fn load_fixture_accounts(relative: &str) -> BTreeMap<String, FixtureAccount> {
    let path = fixture_path(relative);
    let root: Value = serde_json::from_str(
        &std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read {}: {error}", path.display())),
    )
    .expect("fixture JSON");
    let mut accounts = BTreeMap::new();
    if let Some(list) = root.get("accounts").and_then(Value::as_array) {
        for entry in list {
            let address = entry["address"]
                .as_str()
                .expect("account address")
                .to_string();
            let owner = entry["owner"].as_str().expect("account owner").to_string();
            let data = base64::engine::general_purpose::STANDARD
                .decode(entry["data_base64"].as_str().expect("data_base64"))
                .expect("fixture base64");
            let lamports = entry
                .get("lamports")
                .and_then(Value::as_u64)
                .unwrap_or(1_000_000);
            accounts.insert(
                address,
                FixtureAccount {
                    owner,
                    data,
                    lamports,
                },
            );
        }
    }
    accounts
}

fn fixture_json(relative: &str) -> Value {
    let path = fixture_path(relative);
    serde_json::from_str(
        &std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read {}: {error}", path.display())),
    )
    .expect("fixture JSON")
}

fn common_roles() -> serde_json::Map<String, Value> {
    fixture_json("klend/position/common.json")["roles"]
        .as_object()
        .expect("common roles")
        .clone()
}

fn common_accounts() -> BTreeMap<String, FixtureAccount> {
    load_fixture_accounts("klend/position/common.json")
}

fn add_token_account(
    accounts: &mut BTreeMap<String, FixtureAccount>,
    owner: &str,
    mint: &str,
    amount: u64,
) -> String {
    let token_program = token_legacy_program();
    let ata_program = ata_program();
    let ata = Pubkey::find_program_address(
        &[
            Pubkey::from_str(owner).unwrap().as_ref(),
            token_program.as_ref(),
            Pubkey::from_str(mint).unwrap().as_ref(),
        ],
        &ata_program,
    )
    .0
    .to_string();
    let mut data = vec![0u8; 165];
    data[..32].copy_from_slice(Pubkey::from_str(mint).unwrap().as_ref());
    data[32..64].copy_from_slice(Pubkey::from_str(owner).unwrap().as_ref());
    data[64..72].copy_from_slice(&amount.to_le_bytes());
    data[108] = 1;
    accounts.insert(
        ata.clone(),
        FixtureAccount {
            owner: token_legacy_program().to_string(),
            data,
            lamports: 2_039_280,
        },
    );
    ata
}

fn snapshot_from_accounts(
    request: &PositionRequest,
    chain: &PositionChainContext,
    accounts: &BTreeMap<String, FixtureAccount>,
) -> PositionSnapshot {
    let wallet = request.wallet().cloned().expect("resolved wallet");
    let mut entries: Vec<PositionAccountSnapshot> = accounts
        .iter()
        .map(|(address, account)| {
            PositionAccountSnapshot::new(
                AccountId::new(address.clone()),
                AccountId::new(account.owner.clone()),
                account.lamports,
                account.data.clone(),
            )
            .expect("valid fixture account")
        })
        .collect();
    entries.sort_by(|a, b| a.address().as_str().cmp(b.address().as_str()));
    let evidence = PositionCompletenessEvidence::new(
        AccountId::new(KLEND_PROGRAM_ID),
        chain.slot(),
        1,
        u32::try_from(entries.len()).unwrap(),
        true,
        true,
    )
    .unwrap();
    PositionSnapshot::new(
        request.scope().clone(),
        chain.clone(),
        evidence,
        wallet,
        request.market().clone(),
        request.obligation().cloned(),
        request.reserve().clone(),
        entries,
    )
    .unwrap()
}

/// Offline planner port: builds the complete raw fixture snapshot from the
/// fixture account set and delegates to the single K `PositionPlannerTask`.
struct FixturePlanner {
    accounts: BTreeMap<String, FixtureAccount>,
}

impl PositionPlannerPort for FixturePlanner {
    fn plan_position(
        &mut self,
        _task: kamino_agent_component_task_contract::contracts::TaskDescriptor,
        input: (PositionRequest, PositionSnapshot),
    ) -> ProcessResult<PositionPlan> {
        let (request, host_snapshot) = input;
        let full_snapshot = snapshot_from_accounts(&request, host_snapshot.chain(), &self.accounts);
        match KlendPlannerTask.plan(&request, &full_snapshot) {
            Ok(plan) => ProcessResult::Completed(plan),
            Err(error) => {
                ProcessResult::Refused(SafeError::new(SafeErrorCode::InvalidInput, error.code()))
            }
        }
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

fn read_account_json(account: &FixtureAccount) -> Value {
    json!({
        "lamports": account.lamports,
        "owner": account.owner,
        "data": [base64::engine::general_purpose::STANDARD.encode(&account.data), "base64"],
        "executable": false,
        "rentEpoch": 0u64,
    })
}

struct CliRun {
    outcome: PositionHostOutcome,
    io: ScriptedHostIo,
    nonce: FixedNonce,
    rpc: ScriptedRpc,
    signer: FakeSignerServer,
}

fn push_read_script(
    rpc: &ScriptedRpc,
    accounts: &BTreeMap<String, FixtureAccount>,
    batch: &[String],
) {
    rpc.push_http_json("getGenesisHash", 200, json!(FIXED_GENESIS_HASH));
    rpc.push_http_json(
        "getProgramAccounts",
        200,
        json!({"context": {"slot": FIXED_SLOT}, "value": []}),
    );
    let values: Vec<Value> = batch
        .iter()
        .map(|address| read_account_json(accounts.get(address).expect("batch fixture account")))
        .collect();
    rpc.push_http_json(
        "getMultipleAccounts",
        200,
        json!({"context": {"slot": FIXED_SLOT}, "value": values}),
    );
}

fn push_tx_script(rpc: &ScriptedRpc, fee: u64, rent_responses: &[u64]) {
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
    for rent in rent_responses {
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
                "accounts": [
                    {"lamports": 8_000u64, "owner": KLEND_PROGRAM_ID, "data": ["Ag==", "base64"], "executable": false, "rentEpoch": 0u64},
                    {"lamports": 8_001u64, "owner": KLEND_PROGRAM_ID, "data": ["Ag==", "base64"], "executable": false, "rentEpoch": 0u64},
                    {"lamports": 8_002u64, "owner": KLEND_PROGRAM_ID, "data": ["Ag==", "base64"], "executable": false, "rentEpoch": 0u64},
                ],
            },
        }),
    );
}

fn run_injected(
    root: &TempRoot,
    argv: &[String],
    accounts: BTreeMap<String, FixtureAccount>,
    batch: &[String],
    fee: u64,
    rent_responses: &[u64],
) -> CliRun {
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_read_script(&rpc, &accounts, batch);
    push_tx_script(&rpc, fee, rent_responses);
    let signer = FakeSignerServer::start(root.path(), RuntimeKey::generate(), SignerMode::Normal);
    let mut tasks = RealTaskRunner::offline(root.store());
    let clock = TestClock::standard();
    let mut io = ScriptedHostIo::new();
    let mut planner = FixturePlanner { accounts };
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
            panic!("expected hosted CLI run, got exit {code} stdout={stdout} stderr={stderr}")
        }
    };
    CliRun {
        outcome,
        io,
        nonce,
        rpc,
        signer,
    }
}

fn capture_json(run: &CliRun) -> String {
    run.io
        .outputs
        .first()
        .map(|output| output.content.clone())
        .unwrap_or_default()
}

fn simulate_payloads(rpc: &ScriptedRpc) -> Vec<String> {
    rpc.trace()
        .into_iter()
        .filter(|entry| entry.method == "simulateTransaction")
        .map(|entry| {
            entry.params[0]
                .as_str()
                .expect("simulate payload")
                .to_string()
        })
        .collect()
}

fn signature_status_calls(rpc: &ScriptedRpc) -> usize {
    rpc.methods()
        .iter()
        .filter(|method| method.as_str() == "getSignatureStatuses")
        .count()
}

// ------------------------------ C1 deposit ------------------------------

fn deposit_cli_run(simulate_only: bool, json_output: bool) -> (DepositCliCapture, CliRun) {
    let root = TempRoot::new("position-cli-deposit");
    let roles = common_roles();
    let market = roles["market"].as_str().unwrap().to_string();
    let obligation = roles["obligation"].as_str().unwrap().to_string();
    let wallet = roles["wallet"].as_str().unwrap().to_string();
    let reserve = roles["target_reserve"].as_str().unwrap().to_string();
    let mint = roles["mints"]["reserve_target"]
        .as_str()
        .unwrap()
        .to_string();
    let mut accounts = common_accounts();
    let source_ata = add_token_account(&mut accounts, &wallet, &mint, 10_000_000);
    let mut argv: Vec<String> = vec![
        "deposit-collateral".to_string(),
        "--market".to_string(),
        market.clone(),
        "--reserve".to_string(),
        reserve.clone(),
        "--obligation".to_string(),
        obligation.clone(),
        "--wallet".to_string(),
        wallet.clone(),
        "--liquidity-base-units".to_string(),
        "1000001".to_string(),
        "--rpc-url".to_string(),
        ENDPOINT.to_string(),
    ];
    if simulate_only {
        argv.push("--simulate-only".to_string());
    }
    if json_output {
        argv.push("--json".to_string());
    }
    let batch = vec![market.clone(), reserve.clone(), obligation.clone()];
    let run = run_injected(&root, &argv, accounts, &batch, 5_000, &[]);
    run.signer.assert_zero_contact();
    assert_eq!(run.nonce.calls, 1);
    assert_eq!(run.outcome.status, HostStatus::Reported);
    assert!(run.outcome.output_written);
    assert_eq!(run.io.outputs.len(), 1);
    run.io.assert_no_prompts();
    run.rpc.assert_single_endpoint(ENDPOINT);
    assert_eq!(
        run.rpc.methods(),
        vec![
            "getGenesisHash",
            "getProgramAccounts",
            "getMultipleAccounts",
            "getLatestBlockhash",
            "getFeeForMessage",
            "simulateTransaction",
        ]
    );
    let source_ata = if source_ata.is_empty() {
        String::new()
    } else {
        source_ata
    };
    let mut refresh = Vec::new();
    for key in ["deposit_reserves", "borrow_reserves"] {
        for value in roles[key].as_array().unwrap() {
            refresh.push(value.as_str().unwrap().to_string());
        }
    }
    refresh.push(reserve.clone());
    let capture = DepositCliCapture {
        exit_code: i32::from(hosted_exit_code(&run.outcome)),
        stdout: capture_json(&run),
        stderr: String::new(),
        simulate_payloads_base64: simulate_payloads(&run.rpc),
        send_calls: run.rpc.sent_transaction_bytes().len(),
        signature_status_calls: signature_status_calls(&run.rpc),
        signer_contacts: run.signer.connection_count(),
        prompts: run.io.prompts.len(),
        wallet: wallet.clone(),
        market,
        obligation,
        reserve,
        mint,
        token_program: token_legacy_program().to_string(),
        source_ata,
        requested_liquidity: 1_000_001,
        expected_actual_liquidity: 1_000_001,
        expected_minted_collateral: 1_000_001,
        expected_refresh_reserves: refresh,
    };
    (capture, run)
}

#[test]
fn c1_deposit_cli_simulates_default_and_simulate_only_with_zero_effects() {
    for simulate_only in [false, true] {
        let (capture, _run) = deposit_cli_run(simulate_only, true);
        assert_deposit_cli_simulated(&capture);
    }
}
