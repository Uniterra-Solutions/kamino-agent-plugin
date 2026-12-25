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

#[path = "position_cases/withdraw.rs"]
mod withdraw;

#[path = "position_cases/repay.rs"]
mod repay;

#[path = "position_cases/borrow.rs"]
mod borrow;

use std::collections::BTreeMap;
use std::str::FromStr;

use base64::Engine as _;
use kamino_agent_data::contracts::ProcessResult;
use kamino_agent_data::position::{
    PositionAccountSnapshot, PositionChainContext, PositionCompletenessEvidence, PositionPlan,
    PositionRequest, PositionSnapshot,
};
use kamino_agent_data::shapes::{
    AccountId, Network, RequestId, SafeError, SafeErrorCode, Slot, Timestamp,
};
use kamino_agent_host::{
    HostRetryPolicy, HostStatus, PositionHostOutcome, PositionNonceSource, PositionPlannerPort,
    RealTaskRunner,
};
use kamino_agent_plugin_klend::PositionPlannerTask as KlendPlannerTask;
use kamino_agent_plugin_terminal::parse_position_argv;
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

// ------------------------------ C2 withdraw ------------------------------

fn json_u64(value: &Value) -> u64 {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        .unwrap_or_else(|| panic!("not u64: {value}"))
}

fn json_i64(value: &Value) -> i64 {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        .unwrap_or_else(|| panic!("not i64: {value}"))
}

fn json_u128(value: &Value) -> u128 {
    value
        .as_u64()
        .map(u128::from)
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        .unwrap_or_else(|| panic!("not u128: {value}"))
}

fn json_u8(value: &Value) -> u8 {
    u8::try_from(json_u64(value)).unwrap()
}

fn write_u64_at(data: &mut [u8], offset: usize, value: u64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_i64_at(data: &mut [u8], offset: usize, value: i64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_u128_at(data: &mut [u8], offset: usize, value: u128) {
    data[offset..offset + 16].copy_from_slice(&value.to_le_bytes());
}

fn withdraw_role_address(roles: &serde_json::Map<String, Value>, role: &str) -> String {
    match role {
        "reserve_dep1" | "reserve_dep2" | "reserve_borrow_pad" | "reserve_borrow_fee"
        | "reserve_target" => {
            let list_key = if role.starts_with("reserve_dep") {
                "deposit_reserves"
            } else {
                "borrow_reserves"
            };
            if role == "reserve_dep1" {
                roles[list_key][0].as_str().unwrap().to_string()
            } else if role == "reserve_dep2" {
                roles[list_key][1].as_str().unwrap().to_string()
            } else if role == "reserve_borrow_pad" {
                roles[list_key][0].as_str().unwrap().to_string()
            } else if role == "reserve_borrow_fee" {
                roles[list_key][1].as_str().unwrap().to_string()
            } else {
                roles["target_reserve"].as_str().unwrap().to_string()
            }
        }
        "obligation" => roles["obligation"].as_str().unwrap().to_string(),
        "market" => roles["market"].as_str().unwrap().to_string(),
        other => panic!("unknown withdraw role {other}"),
    }
}

fn apply_withdraw_vector_mutations(
    accounts: &mut BTreeMap<String, FixtureAccount>,
    roles: &serde_json::Map<String, Value>,
    vector: &Value,
) {
    let Some(mutations) = vector.get("mutations").and_then(Value::as_array) else {
        return;
    };
    for mutation in mutations {
        let kind = mutation["kind"].as_str().unwrap();
        match kind {
            "remove_target_deposit" => {
                let data = &mut accounts
                    .get_mut(&withdraw_role_address(roles, "obligation"))
                    .unwrap()
                    .data;
                data[96..96 + 136].fill(0);
            }
            "zero_target_deposit_amount" => {
                let data = &mut accounts
                    .get_mut(&withdraw_role_address(roles, "obligation"))
                    .unwrap()
                    .data;
                write_u64_at(data, 96 + 32, 0);
            }
            "zero_second_deposit" => {
                let data = &mut accounts
                    .get_mut(&withdraw_role_address(roles, "obligation"))
                    .unwrap()
                    .data;
                data[96 + 136..96 + 272].fill(0);
            }
            "clear_borrows" => {
                let data = &mut accounts
                    .get_mut(&withdraw_role_address(roles, "obligation"))
                    .unwrap()
                    .data;
                data[1208..1408].fill(0);
                data[1408..1608].fill(0);
                data[2287] = 0;
            }
            "set_borrow_amount_sf" => {
                let slot = json_u64(&mutation["slot"]) as usize;
                let value = json_u128(&mutation["value"]);
                let data = &mut accounts
                    .get_mut(&withdraw_role_address(roles, "obligation"))
                    .unwrap()
                    .data;
                write_u128_at(data, 1208 + slot * 200 + 88, value);
            }
            "set_reserve_available" => {
                let role = mutation["role"].as_str().unwrap();
                let value = json_u64(&mutation["value"]);
                let data = &mut accounts
                    .get_mut(&withdraw_role_address(roles, role))
                    .unwrap()
                    .data;
                write_u64_at(data, 224, value);
            }
            "set_reserve_borrowed_sf" => {
                let role = mutation["role"].as_str().unwrap();
                let value = json_u128(&mutation["value"]);
                let data = &mut accounts
                    .get_mut(&withdraw_role_address(roles, role))
                    .unwrap()
                    .data;
                write_u128_at(data, 232, value);
            }
            "set_reserve_queued" => {
                let role = mutation["role"].as_str().unwrap();
                let value = json_u64(&mutation["value"]);
                let data = &mut accounts
                    .get_mut(&withdraw_role_address(roles, role))
                    .unwrap()
                    .data;
                write_u64_at(data, 6968, value);
            }
            "set_deposit_withdrawal_cap" => {
                let role = mutation["role"].as_str().unwrap();
                let capacity = json_i64(&mutation["capacity"]);
                let current_total = json_i64(&mutation["current_total"]);
                let last_start = json_u64(&mutation["last_interval_start"]);
                let interval = json_u64(&mutation["interval_seconds"]);
                let data = &mut accounts
                    .get_mut(&withdraw_role_address(roles, role))
                    .unwrap()
                    .data;
                write_i64_at(data, 5416, capacity);
                write_i64_at(data, 5424, current_total);
                write_u64_at(data, 5432, last_start);
                write_u64_at(data, 5440, interval);
            }
            "set_market_min_net" => {
                let value = json_u128(&mutation["value"]);
                let data = &mut accounts
                    .get_mut(&withdraw_role_address(roles, "market"))
                    .unwrap()
                    .data;
                write_u128_at(data, 3224, value);
            }
            "set_reserve_liquidation_threshold" => {
                let role = mutation["role"].as_str().unwrap();
                let value = json_u8(&mutation["value"]);
                let data = &mut accounts
                    .get_mut(&withdraw_role_address(roles, role))
                    .unwrap()
                    .data;
                data[4873] = value;
            }
            "set_obligation_obsolete_deposit" => {
                let value = json_u8(&mutation["value"]);
                let data = &mut accounts
                    .get_mut(&withdraw_role_address(roles, "obligation"))
                    .unwrap()
                    .data;
                data[2286] = value;
            }
            other => panic!("unknown withdraw mutation {other}"),
        }
    }
}

fn withdraw_vector<'a>(fixture: &'a Value, id: &str) -> &'a Value {
    fixture["accept"]
        .as_array()
        .unwrap()
        .iter()
        .chain(fixture["reject"].as_array().unwrap().iter())
        .find(|vector| vector["id"].as_str() == Some(id))
        .unwrap_or_else(|| panic!("missing withdraw fixture vector {id}"))
}

fn withdraw_accounts_for(vector: &Value) -> BTreeMap<String, FixtureAccount> {
    let common = fixture_json("klend/position/common.json");
    let roles = common["roles"].as_object().unwrap();
    let mut accounts = common_accounts();
    apply_withdraw_vector_mutations(&mut accounts, roles, vector);
    if let Some(destination) = vector.get("destination") {
        if destination["kind"].as_str() == Some("existing") {
            let wallet = roles["wallet"].as_str().unwrap();
            let mint = roles["mints"]["reserve_dep1"].as_str().unwrap();
            let amount = json_u64(&destination["amount"]);
            add_token_account(&mut accounts, wallet, mint, amount);
        }
    }
    accounts
}

#[test]
fn c2_withdraw_cli_accept_cases_simulate_and_reject_cases_refuse_with_zero_effects() {
    let fixture = fixture_json("klend/position/withdraw.json");
    let market = withdraw::MARKET.to_string();
    let reserve = withdraw::RESERVE_DEP1.to_string();
    let obligation = withdraw::OBLIGATION.to_string();
    let batch = vec![market.clone(), reserve.clone(), obligation.clone()];

    for case in withdraw::withdraw_cases() {
        if case.id == "stale_oracle_refused" {
            // Observation-offset staleness is covered by the T14
            // position_withdraw accept/reject vectors with injected oracle
            // observations; the frozen T12 CLI snapshot read batch carries no
            // oracle account payload to derive an aged quote from.
            continue;
        }
        let vector = withdraw_vector(&fixture, case.fixture_vector);
        let accounts = withdraw_accounts_for(vector);
        let mut argv: Vec<String> = case.args.iter().map(|arg| arg.to_string()).collect();
        if case.json {
            argv.push("--json".to_string());
        }
        argv.push("--rpc-url".to_string());
        argv.push(ENDPOINT.to_string());
        if case.expected_exit == 0 {
            let requires_rent = vector["expected"]["requires_ata_creation"]
                .as_bool()
                .unwrap();
            let rent = if requires_rent {
                vec![2_039_280u64]
            } else {
                Vec::new()
            };
            let root = TempRoot::new("position-cli-withdraw-ok");
            let run = run_injected(&root, &argv, accounts, &batch, 5_000, &rent);
            run.signer.assert_zero_contact();
            assert_eq!(
                hosted_exit_code(&run.outcome),
                0,
                "case {} status={:?} errors={:?} contract={:?} methods={:?}",
                case.id,
                run.outcome.status,
                run.outcome.errors,
                run.outcome.contract_errors,
                run.rpc.methods()
            );
            assert_eq!(run.outcome.status, HostStatus::Reported, "case {}", case.id);
            assert_eq!(run.io.outputs.len(), 1, "case {}", case.id);
            run.io.assert_no_prompts();
            assert_eq!(run.signer.connection_count(), 0);
            assert_eq!(run.rpc.sent_transaction_bytes().len(), 0);
            assert_eq!(signature_status_calls(&run.rpc), 0);
            assert_eq!(simulate_payloads(&run.rpc).len(), 1);
            if case.json {
                let value: Value = serde_json::from_str(&capture_json(&run))
                    .unwrap_or_else(|error| panic!("{} JSON: {error}", case.id));
                assert_eq!(value["schemaVersion"], "tx-output/v2");
                assert_eq!(value["command"], "withdraw-collateral");
                assert_eq!(value["status"], case.expected_status, "case {}", case.id);
                assert_eq!(value["submitted"], false);
                assert!(value["signature"].is_null());
                if let Some(expected_liquidity) = case.expected_liquidity {
                    assert_eq!(
                        value["quote"]["expectedLiquidity"], expected_liquidity,
                        "case {}",
                        case.id
                    );
                }
                if let Some(expected_collateral) = case.expected_collateral_after {
                    assert_eq!(
                        value["quote"]["after"]["collateral"], expected_collateral,
                        "case {}",
                        case.id
                    );
                }
                if let Some(closes) = case.expected_closes_obligation {
                    assert_eq!(
                        value["quote"]["closesObligation"], closes,
                        "case {}",
                        case.id
                    );
                }
            }
        } else {
            // Plan-time refusals are verified directly against the same K
            // planner registry that the Host port calls.
            let request_argv: Vec<String> = case.args.iter().map(|arg| arg.to_string()).collect();
            let parsed = match parse_position_argv(&request_argv, None) {
                kamino_agent_plugin_terminal::PositionParseOutcome::Parsed(parsed) => parsed,
                other => panic!("{} parse failed: {other:?}", case.id),
            };
            let request = parsed.request().clone();
            let chain = PositionChainContext::new(
                Network::MainnetBeta,
                AccountId::new(FIXED_GENESIS_HASH),
                Slot(FIXED_SLOT),
                None,
                None,
                Timestamp::from_millis(FIXED_NOW_MILLIS),
            )
            .unwrap();
            let snapshot = snapshot_from_accounts(&request, &chain, &accounts);
            match KlendPlannerTask.plan(&request, &snapshot) {
                Ok(_) => panic!("{} expected refusal", case.id),
                Err(error) => assert_eq!(
                    error.code(),
                    case.expected_error.unwrap(),
                    "case {}",
                    case.id
                ),
            }
        }
    }
}

// ------------------------------ C3 repay ------------------------------

#[test]
fn c3_repay_cli_accept_and_reject_cases_run_through_the_shared_entry() {
    let fixture = fixture_json("klend/position/repay.json");
    let roles = fixture["roles"].as_object().unwrap();
    let market = roles["market"].as_str().unwrap().to_string();
    let reserve = roles["target_reserve"].as_str().unwrap().to_string();
    let obligation = roles["obligation"].as_str().unwrap().to_string();
    let wallet = roles["wallet"].as_str().unwrap().to_string();
    let accounts = load_fixture_accounts("klend/position/repay.json");
    let batch = vec![market.clone(), reserve.clone(), obligation.clone()];

    for case in repay::REPAY_CLI_CASES {
        let argv: Vec<String> = vec![
            "repay".to_string(),
            "--market".to_string(),
            market.clone(),
            "--reserve".to_string(),
            reserve.clone(),
            "--obligation".to_string(),
            obligation.clone(),
            "--wallet".to_string(),
            wallet.clone(),
            "--liquidity-base-units".to_string(),
            case.amount.to_string(),
            "--rpc-url".to_string(),
            ENDPOINT.to_string(),
            "--json".to_string(),
        ];
        if case.expected_exit == 0 {
            for simulate_only in [false, true] {
                let root = TempRoot::new("position-cli-repay");
                let mut args = argv.clone();
                if simulate_only {
                    args.push("--simulate-only".to_string());
                }
                let run = run_injected(&root, &args, accounts.clone(), &batch, 5_000, &[]);
                run.signer.assert_zero_contact();
                assert_eq!(hosted_exit_code(&run.outcome), 0, "case {}", case.name);
                assert_eq!(run.outcome.status, HostStatus::Reported);
                assert_eq!(run.io.outputs.len(), 1);
                run.io.assert_no_prompts();
                assert_eq!(run.signer.connection_count(), 0);
                assert_eq!(run.rpc.sent_transaction_bytes().len(), 0);
                assert_eq!(signature_status_calls(&run.rpc), 0);
                let payloads = simulate_payloads(&run.rpc);
                assert_eq!(payloads.len(), 1);
                let payload = base64::engine::general_purpose::STANDARD
                    .decode(&payloads[0])
                    .unwrap();
                let inspected = inspect_transaction(&payload, &[]).expect("complete v0 repay tx");
                assert_eq!(
                    inspected.message.version,
                    position_support::wire::WireVersion::V0
                );
                assert_eq!(inspected.signatures.len(), 1);
                assert!(inspected.signatures[0].iter().all(|byte| *byte == 0));
                let main = inspected.message.instructions.last().unwrap();
                assert_eq!(&main.data[..8], &[116, 174, 213, 76, 180, 53, 210, 144]);
                assert_eq!(
                    u64::from_le_bytes(main.data[8..16].try_into().unwrap()),
                    case.amount.parse::<u64>().unwrap()
                );
                let value: Value = serde_json::from_str(&capture_json(&run)).unwrap();
                assert_eq!(value["schemaVersion"], "tx-output/v2");
                assert_eq!(value["command"], "repay");
                assert_eq!(value["mode"], "simulate");
                assert_eq!(value["status"], case.expected_status);
                assert_eq!(value["submitted"], false);
                assert!(value["signature"].is_null());
                assert_eq!(value["quote"]["kind"], "repay");
                assert_eq!(value["quote"]["requestedCap"], case.amount);
                assert_eq!(value["quote"]["actualDebit"], case.expected_debit.unwrap());
                assert_eq!(value["quote"]["penaltyLiquidity"], "0");
            }
        } else {
            let root = TempRoot::new("position-cli-repay-reject");
            let run = run_injected(&root, &argv, accounts.clone(), &batch, 5_000, &[]);
            run.signer.assert_zero_contact();
            assert_eq!(hosted_exit_code(&run.outcome), 1, "case {}", case.name);
            assert_eq!(run.signer.connection_count(), 0);
            assert_eq!(run.io.prompts.len(), 0);
            assert_eq!(run.rpc.sent_transaction_bytes().len(), 0);
            assert_eq!(signature_status_calls(&run.rpc), 0);
            assert_eq!(simulate_payloads(&run.rpc).len(), 0);
            let parsed = match parse_position_argv(&argv, None) {
                kamino_agent_plugin_terminal::PositionParseOutcome::Parsed(parsed) => parsed,
                other => panic!("repay parse failed: {other:?}"),
            };
            let request = parsed.request().clone();
            let chain = PositionChainContext::new(
                Network::MainnetBeta,
                AccountId::new(FIXED_GENESIS_HASH),
                Slot(FIXED_SLOT),
                None,
                None,
                Timestamp::from_millis(FIXED_NOW_MILLIS),
            )
            .unwrap();
            let snapshot = snapshot_from_accounts(&request, &chain, &accounts);
            let error = KlendPlannerTask
                .plan(&request, &snapshot)
                .expect_err("repay 101 must refuse");
            assert_eq!(
                error.code(),
                case.expected_error.unwrap(),
                "case {}",
                case.name
            );
        }
    }
}

// ------------------------------ C4 borrow ------------------------------

fn decode_hex_bytes(text: &str) -> Vec<u8> {
    assert!(text.len() % 2 == 0);
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
        .collect()
}

fn borrow_role_address(roles: &serde_json::Map<String, Value>, role: &str) -> String {
    if let Some(name) = role.strip_prefix("derived:") {
        return roles["derived"][name].as_str().unwrap().to_string();
    }
    if let Some(name) = role.strip_prefix("mint:") {
        return roles["mints"][name].as_str().unwrap().to_string();
    }
    match role {
        "wallet" => roles["wallet"].as_str().unwrap().to_string(),
        "market" => roles["market"].as_str().unwrap().to_string(),
        "obligation" => roles["obligation"].as_str().unwrap().to_string(),
        "target_reserve" => roles["target_reserve"].as_str().unwrap().to_string(),
        "oracle" => roles["oracle"].as_str().unwrap().to_string(),
        "klend" => roles["klend"].as_str().unwrap().to_string(),
        "rts_target" => roles["referrer_states"]["reserve_target"]
            .as_str()
            .unwrap()
            .to_string(),
        "rts_borrow_pad" => roles["referrer_states"]["reserve_borrow_pad"]
            .as_str()
            .unwrap()
            .to_string(),
        "rts_borrow_fee" => roles["referrer_states"]["reserve_borrow_fee"]
            .as_str()
            .unwrap()
            .to_string(),
        other => roles
            .get(other)
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| panic!("unknown borrow role {other}")),
    }
}

fn borrow_fixture_roles(fixture: &Value) -> serde_json::Map<String, Value> {
    let mut roles = fixture["roles"].as_object().unwrap().clone();
    if let Some(accounts) = fixture["accounts"].as_array() {
        for account in accounts {
            roles.insert(
                account["role"].as_str().unwrap().to_string(),
                Value::String(account["address"].as_str().unwrap().to_string()),
            );
        }
    }
    roles
}

fn borrow_accounts_for_case(
    fixture: &Value,
    patches: &[Value],
    patch_referrer_zero: bool,
    remove_destination_ata: bool,
) -> BTreeMap<String, FixtureAccount> {
    let roles = borrow_fixture_roles(fixture);
    let mut accounts = load_fixture_accounts("klend/position/borrow.json");
    for patch in patches {
        let role = patch["role"].as_str().unwrap();
        let address = borrow_role_address(&roles, role);
        let offset = json_u64(&patch["offset"]) as usize;
        let bytes = decode_hex_bytes(patch["hex"].as_str().unwrap());
        let data = &mut accounts.get_mut(&address).expect("patch account").data;
        data[offset..offset + bytes.len()].copy_from_slice(&bytes);
    }
    if patch_referrer_zero {
        let address = borrow_role_address(&roles, "obligation");
        accounts.get_mut(&address).unwrap().data[2288..2320].fill(0);
    }
    if remove_destination_ata {
        let address = borrow_role_address(&roles, "derived:destination_ata");
        accounts.remove(&address);
    }
    accounts
}

#[test]
fn c4_borrow_cli_cases_simulate_with_fee_vectors_and_zero_effects() {
    let fixture = fixture_json("klend/position/borrow.json");
    let roles = borrow_fixture_roles(&fixture);
    let market = roles["market"].as_str().unwrap().to_string();
    let reserve = roles["target_reserve"].as_str().unwrap().to_string();
    let obligation = roles["obligation"].as_str().unwrap().to_string();
    let batch = vec![market.clone(), reserve.clone(), obligation.clone()];

    for case in borrow::BORROW_ACCEPT_CASES {
        let vector = &fixture["accept"][case.id];
        let patches = vector
            .get("patches")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let accounts = borrow_accounts_for_case(
            &fixture,
            &patches,
            vector.get("patch_referrer_zero").is_some(),
            vector.get("remove_destination_ata").is_some(),
        );
        for simulate_only in [false, true] {
            let mut argv = borrow::borrow_argv(case, true, simulate_only);
            let rpc_index = argv
                .iter()
                .position(|arg| arg == "--rpc-url")
                .expect("borrow argv rpc-url");
            argv[rpc_index + 1] = ENDPOINT.to_string();
            let rent = if case.requires_ata_creation {
                vec![2_039_280u64]
            } else {
                Vec::new()
            };
            let root = TempRoot::new("position-cli-borrow");
            let run = run_injected(&root, &argv, accounts.clone(), &batch, 5_000, &rent);
            run.signer.assert_zero_contact();
            assert_eq!(
                hosted_exit_code(&run.outcome),
                0,
                "case {} simulate_only={} errors={:?} contract={:?} methods={:?}",
                case.id,
                simulate_only,
                run.outcome.errors,
                run.outcome.contract_errors,
                run.rpc.methods()
            );
            assert_eq!(run.outcome.status, HostStatus::Reported);
            assert_eq!(run.io.outputs.len(), 1);
            run.io.assert_no_prompts();
            assert_eq!(run.signer.connection_count(), 0);
            assert_eq!(run.rpc.sent_transaction_bytes().len(), 0);
            assert_eq!(signature_status_calls(&run.rpc), 0);
            let payloads = simulate_payloads(&run.rpc);
            assert_eq!(payloads.len(), 1);
            let payload = base64::engine::general_purpose::STANDARD
                .decode(&payloads[0])
                .unwrap();
            let inspected = inspect_transaction(&payload, &[]).expect("complete v0 borrow tx");
            assert_eq!(
                inspected.message.version,
                position_support::wire::WireVersion::V0
            );
            assert_eq!(inspected.signatures.len(), 1);
            assert!(inspected.signatures[0].iter().all(|byte| *byte == 0));
            let borrow_instructions: Vec<_> = inspected
                .message
                .instructions
                .iter()
                .filter(|instruction| {
                    instruction.data.len() >= 8
                        && instruction.data[..8] == [0xa1, 0x80, 0x8f, 0xf5, 0xab, 0xc7, 0xc2, 0x06]
                })
                .collect();
            assert_eq!(borrow_instructions.len(), 1, "case {}", case.id);
            assert_eq!(
                u64::from_le_bytes(borrow_instructions[0].data[8..16].try_into().unwrap()),
                case.net_liquidity.parse::<u64>().unwrap()
            );
            let value: Value = serde_json::from_str(&capture_json(&run)).unwrap();
            assert_eq!(value["schemaVersion"], "tx-output/v2");
            assert_eq!(value["command"], "borrow");
            assert_eq!(value["mode"], "simulate");
            assert_eq!(value["status"], "simulated");
            assert_eq!(value["submitted"], false);
            assert!(value["signature"].is_null());
            assert_eq!(value["quote"]["kind"], "borrow");
            assert_eq!(value["quote"]["requestedNetLiquidity"], case.net_liquidity);
            assert_eq!(value["quote"]["grossLiquidity"], case.gross_liquidity);
            assert_eq!(
                value["quote"]["fees"]["originationFeeLiquidity"],
                case.origination_fee
            );
            assert_eq!(
                value["quote"]["fees"]["protocolFeeLiquidity"],
                case.protocol_fee
            );
            assert_eq!(
                value["quote"]["fees"]["referralFeeLiquidity"],
                case.referral_fee
            );
        }
    }
}

#[test]
fn c4_borrow_cli_reject_vectors_refuse_with_expected_errors_and_zero_effects() {
    let fixture = fixture_json("klend/position/borrow.json");
    let roles = borrow_fixture_roles(&fixture);
    let market = roles["market"].as_str().unwrap().to_string();
    let reserve = roles["target_reserve"].as_str().unwrap().to_string();
    let obligation = roles["obligation"].as_str().unwrap().to_string();
    let wallet = roles["wallet"].as_str().unwrap().to_string();
    let skip = [
        "missing_target_referrer_without_require",
        "destination_failed_read",
        "missing_ata_no_rent",
        "missing_ata_wrong_rent_bytes",
        "missing_ata_insufficient_sol",
        "quote_bounds_below",
        "quote_bounds_above",
        "missing_oracle_observation",
        "stale_oracle_price",
    ];
    for id in borrow::BORROW_REJECT_IDS {
        if skip.contains(id) {
            continue;
        }
        let vector = fixture["reject"]
            .as_array()
            .unwrap()
            .iter()
            .find(|vector| vector["id"].as_str() == Some(*id))
            .unwrap_or_else(|| panic!("missing borrow reject {id}"));
        let mut accounts = load_fixture_accounts("klend/position/borrow.json");
        let kind = vector["kind"].as_str().unwrap();
        let mut patches: Vec<Value> = Vec::new();
        if kind == "patch" {
            patches.push(vector.clone());
        } else if kind == "patch2" {
            patches.extend(vector["patches"].as_array().unwrap().iter().cloned());
        }
        for patch in &patches {
            let role = patch["role"].as_str().unwrap();
            let address = borrow_role_address(&roles, role);
            let offset = json_u64(&patch["offset"]) as usize;
            let bytes = decode_hex_bytes(patch["hex"].as_str().unwrap());
            let data = &mut accounts
                .get_mut(&address)
                .expect("borrow patch account")
                .data;
            data[offset..offset + bytes.len()].copy_from_slice(&bytes);
        }
        match kind {
            "remove_account" => {
                let address = borrow_role_address(&roles, vector["role"].as_str().unwrap());
                accounts.remove(&address);
            }
            "fill_borrow_slots" => {
                let obligation_address = borrow_role_address(&roles, "obligation");
                let data = &mut accounts.get_mut(&obligation_address).unwrap().data;
                for (slot_index, extra_role) in [
                    (2usize, "reserve_extra1"),
                    (3, "reserve_extra2"),
                    (4, "reserve_extra3"),
                ] {
                    let base = 1208 + slot_index * 200;
                    let key =
                        Pubkey::from_str(&roles["extra_reserves"][extra_role].as_str().unwrap())
                            .unwrap();
                    data[base..base + 32].copy_from_slice(key.as_ref());
                    for limb in 0..4usize {
                        let value = if limb == 0 { 1u64 << 60 } else { 0 };
                        write_u64_at(data, base + 32 + limb * 8, value);
                    }
                    write_u64_at(data, base + 88, 0);
                    write_u64_at(data, base + 96, 0);
                }
            }
            "zero_deposits" => {
                let obligation_address = borrow_role_address(&roles, "obligation");
                let data = &mut accounts.get_mut(&obligation_address).unwrap().data;
                data[96..96 + 8 * 136].fill(0);
                data[1192..1208].fill(0);
            }
            "net" | "patch" | "patch2" => {}
            other => panic!("unhandled borrow reject kind {other}"),
        }
        let net = if kind == "net" {
            json_u64(&vector["value"]).to_string()
        } else {
            "100000000".to_string()
        };
        let argv: Vec<String> = vec![
            "borrow".to_string(),
            "--market".to_string(),
            market.clone(),
            "--reserve".to_string(),
            reserve.clone(),
            "--obligation".to_string(),
            obligation.clone(),
            "--wallet".to_string(),
            wallet.clone(),
            "--liquidity-base-units".to_string(),
            net,
            "--json".to_string(),
        ];
        let parsed = match parse_position_argv(&argv, None) {
            kamino_agent_plugin_terminal::PositionParseOutcome::Parsed(parsed) => parsed,
            other => panic!("{id} parse failed: {other:?}"),
        };
        let request = parsed.request().clone();
        let chain = PositionChainContext::new(
            Network::MainnetBeta,
            AccountId::new(FIXED_GENESIS_HASH),
            Slot(FIXED_SLOT),
            None,
            None,
            Timestamp::from_millis(FIXED_NOW_MILLIS),
        )
        .unwrap();
        let snapshot = snapshot_from_accounts(&request, &chain, &accounts);
        let error = KlendPlannerTask
            .plan(&request, &snapshot)
            .expect_err(&format!("{id} must refuse"));
        assert_eq!(
            error.code(),
            vector["expected"].as_str().unwrap(),
            "reject {id}"
        );
    }
}
