//! T35 formal Host wiring and simulation context tests.
//!
//! Uses only offline scripted transports and checked in-process facts. The
//! production adapter calls Q's single final batch, K's describe/plan entries,
//! the Scope decode plugin task and C's single decision machine. Negative
//! cases include wrong descriptors, decode failures, stale/old confirmation
//! attempts and T>B slot floors before positive simulation evidence.

mod position_support;

#[path = "../src/position_cli.rs"]
mod position_cli;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use base64::Engine as _;
use position_cli::{
    CliTerminal, KlendPlannerAdapter, ProductionHostDependencies, hosted_exit_code,
    run_production_with,
};
use position_support::rpc::{
    FixtureKlendSource, convert_lookup_to_scope, fixture_post_accounts, observed_position_fixture,
};
use position_support::*;
use serde_json::{Value, json};
use uniclaviger_component_task_contract::contracts::{
    DecodeScopePricesTask as DecodeScopeContract, DescribePricesTask as DescribeContract,
    PositionPlannerTask, PreviewStoreTask, ReadPositionSnapshotTask, TaskContract, TaskKind,
};
use uniclaviger_data::contracts::OutputMode;
use uniclaviger_data::oracle::{OracleDecodeAnswer, OraclePlanEvidence, PriceDemand};
use uniclaviger_data::position::{
    ObservedAccountEntry, ObservedBatch, PlannedPosition, PositionAccountSnapshot, PositionAction,
    PositionBatchInput, PositionError, PositionMode, PositionPlan, PositionPlanUsage,
    PositionPlanningInput, PositionReadInput, PositionRequest, PositionSnapshot, PositionStatus,
    PositionTaskResult,
};
use uniclaviger_data::shapes::{
    AccountId, ChainAccount, Network, RequestId, Scope, Slot, Timestamp, WalletAddress,
};
use uniclaviger_data::write::{ConfirmationDigest, WriteErrorCode};
use uniclaviger_host::{
    HostPositionSession, HostRetryPolicy, HostStatus, PositionHostOutcome, PositionHostRequest,
    PositionNonceSource, PositionPlannerPort, RealTaskRunner,
};
use uniclaviger_klend::{
    DescribePostAccountsTask, DescribePricesTask as KlendDescribePricesTask,
    PositionPlannerTask as KlendPlannerTask, PostAccountsDemand, ReadSnapshotStep,
    ReadSnapshotTask,
};
use uniclaviger_rpc::{
    PositionReadEndpoint, RpcHttpRequest as ReadHttpRequest, RpcHttpResponse as ReadHttpResponse,
    RpcTransport as PositionReadTransport, RpcTransportError as ReadTransportError,
};
use uniclaviger_scope::DecodeScopePricesTask as ScopeDecodePricesTask;
use uniclaviger_tx_submit::{
    RpcHttpRequest as TxHttpRequest, RpcHttpResponse as TxHttpResponse,
    RpcTransportError as TxTransportError, SolanaRpcTransport,
};

const ENDPOINT: &str = "https://rpc.position-scope-wiring.invalid/rpc";
const FIXTURE_NONCE: &str = "nonce_01-AbC";
const COMMON_FIXTURE: &str = "klend/position/common.json";
const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const OBLIGATION: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const TARGET_RESERVE: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const SCOPE_FEED: &str = "3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH";

struct FixedNonce {
    calls: usize,
}

impl PositionNonceSource for FixedNonce {
    fn next_nonce(&mut self, _now: Timestamp) -> String {
        self.calls += 1;
        FIXTURE_NONCE.to_string()
    }
}

struct InMemoryBatchSource {
    lookup: BTreeMap<String, Option<ChainAccount>>,
    lamports: BTreeMap<String, u64>,
    slot: u64,
}

impl InMemoryBatchSource {
    fn read_batch(&mut self, input: PositionBatchInput) -> PositionTaskResult<ObservedBatch> {
        let mut entries = Vec::with_capacity(input.demand().addresses().len());
        for address in input.demand().addresses() {
            let Some(entry) = self.lookup.get(address.as_str()) else {
                panic!("missing fixture batch account {}", address.as_str());
            };
            match entry {
                Some(account) => {
                    let lamports = self
                        .lamports
                        .get(address.as_str())
                        .copied()
                        .unwrap_or(1_000_000);
                    let executable = address.as_str() == token_program();
                    let snapshot = PositionAccountSnapshot::with_executable(
                        address.clone(),
                        account.owner.clone(),
                        lamports,
                        executable,
                        account.data.clone(),
                    )
                    .unwrap();
                    entries.push(ObservedAccountEntry::present(snapshot).unwrap());
                }
                None => entries.push(ObservedAccountEntry::absent(address.clone()).unwrap()),
            }
        }
        let batch = ObservedBatch::new(
            input.demand().clone(),
            input.scan().scan_slot(),
            input.exploration_high_slot(),
            Slot(self.slot),
            input.min_context_slot(),
            entries,
        )
        .unwrap();
        PositionTaskResult::Completed(batch)
    }
}

fn read_snapshot(
    source: &mut dyn uniclaviger_klend::KlendAccountSource,
    batch: &mut impl FnMut(PositionBatchInput) -> PositionTaskResult<ObservedBatch>,
    input: PositionReadInput,
    genesis_hash: AccountId,
    observed_at: Timestamp,
) -> PositionTaskResult<PositionSnapshot> {
    let mut task = ReadSnapshotTask::new();
    let mut step = task.start(source, input, genesis_hash, observed_at);
    loop {
        match step {
            ReadSnapshotStep::Batch(batch_input) => {
                let answer = batch(batch_input);
                step = task.accept_batch(source, answer);
            }
            ReadSnapshotStep::Done(result) => return result,
        }
    }
}

struct PlanBundle {
    request: PositionRequest,
    snapshot: PositionSnapshot,
    planned: PlannedPosition,
    planning: PositionPlanningInput,
    evidence: PostAccountsDemand,
    required: Vec<PositionAccountSnapshot>,
    decode_input: Option<uniclaviger_data::oracle::OracleDecodeInput>,
}

fn scope_request(mode: PositionMode, obligation: Option<&str>) -> PositionRequest {
    PositionRequest::new(
        Scope::new("default", Network::MainnetBeta),
        Some(WalletAddress::parse(WALLET).unwrap()),
        AccountId::new(MARKET),
        obligation.map(AccountId::new),
        AccountId::new(TARGET_RESERVE),
        PositionAction::deposit(1_000).unwrap(),
        mode,
    )
    .unwrap()
}

fn pyth_lookup(target_amount: u64) -> (BTreeMap<String, Option<ChainAccount>>, Vec<ChainAccount>) {
    let (lookup, program_accounts, _present) = observed_position_fixture(
        COMMON_FIXTURE,
        TARGET_RESERVE,
        Some(WALLET),
        Some(target_amount),
    );
    (lookup, program_accounts)
}

fn scope_lookup_pair(
    exploration_amount: u64,
    batch_amount: u64,
) -> (
    BTreeMap<String, Option<ChainAccount>>,
    BTreeMap<String, Option<ChainAccount>>,
    Vec<ChainAccount>,
) {
    let (mut exploration, program_accounts) = pyth_lookup(batch_amount);
    convert_lookup_to_scope(
        &mut exploration,
        SCOPE_FEED,
        FIXED_SLOT,
        FIXED_NOW_MILLIS / 1000,
    );
    let mut batch = exploration.clone();
    let ata = derive_ata(&WalletAddress::parse(WALLET).unwrap(), USDC_MINT);
    if let Some(Some(account)) = exploration.get_mut(&ata) {
        account.data[64..72].copy_from_slice(&exploration_amount.to_le_bytes());
    }
    if let Some(Some(account)) = batch.get_mut(&ata) {
        account.data[64..72].copy_from_slice(&batch_amount.to_le_bytes());
    }
    (exploration, batch, program_accounts)
}

fn compute_bundle(
    lookup: &BTreeMap<String, Option<ChainAccount>>,
    program_accounts: &[ChainAccount],
    request: &PositionRequest,
    lamports: &BTreeMap<String, u64>,
) -> PlanBundle {
    let input = PositionReadInput::new(request.clone(), None).unwrap();
    let mut source = FixtureKlendSource::new(lookup.clone(), program_accounts.to_vec(), FIXED_SLOT);
    let mut batch = InMemoryBatchSource {
        lookup: lookup.clone(),
        lamports: lamports.clone(),
        slot: FIXED_SLOT,
    };
    let snapshot = match read_snapshot(
        &mut source,
        &mut |batch_input| batch.read_batch(batch_input),
        input,
        AccountId::new(FIXED_GENESIS_HASH),
        Timestamp::from_millis(FIXED_NOW_MILLIS),
    ) {
        PositionTaskResult::Completed(snapshot) => snapshot,
        PositionTaskResult::Failed(failure) => panic!("scope fixture read failed: {failure:?}"),
    };
    let work = match KlendDescribePricesTask.describe_prices(request, &snapshot) {
        PositionTaskResult::Completed(work) => work,
        PositionTaskResult::Failed(failure) => panic!("describe failed: {failure:?}"),
    };
    let (decode_input, evidence) = match work {
        PriceDemand::NoExternalDecode => (None, OraclePlanEvidence::NoExternalDecode),
        PriceDemand::DecodeScopePrices(decode_input) => {
            let answer = ScopeDecodePricesTask.run(&decode_input);
            (
                Some(decode_input),
                OraclePlanEvidence::DecodeScopePrices(answer),
            )
        }
    };
    let planning = PositionPlanningInput::new(request.clone(), snapshot.clone(), evidence).unwrap();
    let mut adapter = KlendPlannerAdapter;
    let planned =
        match adapter.plan_position_input(PositionPlannerTask::descriptor(), planning.clone()) {
            PositionTaskResult::Completed(planned) => planned,
            PositionTaskResult::Failed(failure) => panic!("scope fixture plan failed: {failure:?}"),
        };
    let evidence = match DescribePostAccountsTask.describe_post_accounts(
        planned.plan(),
        &snapshot,
        snapshot.selection_review_slot(),
        Slot(FIXED_SLOT),
    ) {
        PositionTaskResult::Completed(evidence) => evidence,
        PositionTaskResult::Failed(failure) => panic!("scope fixture evidence failed: {failure:?}"),
    };
    let required = match evidence.required_post_accounts() {
        PositionTaskResult::Completed(required) => required,
        PositionTaskResult::Failed(failure) => panic!("scope fixture required failed: {failure:?}"),
    };
    PlanBundle {
        request: request.clone(),
        snapshot,
        planned,
        planning,
        evidence,
        required,
        decode_input,
    }
}

fn push_simulate_script(
    rpc: &ScriptedRpc,
    plan: &PositionPlan,
    required: &[PositionAccountSnapshot],
    blockhash_slot: u64,
    simulate_slot: u64,
) {
    rpc.push_http_json("getGenesisHash", 200, json!(FIXED_GENESIS_HASH));
    rpc.push_http_json(
        "getLatestBlockhash",
        200,
        json!({
            "context": {"slot": blockhash_slot},
            "value": {
                "blockhash": FIXED_BLOCKHASH,
                "lastValidBlockHeight": FIXED_LAST_VALID_BLOCK_HEIGHT,
            },
        }),
    );
    rpc.push_http_json(
        "getFeeForMessage",
        200,
        json!({"context": {"slot": blockhash_slot}, "value": 5_000u64}),
    );
    for _ in plan.rent() {
        rpc.push_http_json(
            "getMinimumBalanceForRentExemption",
            200,
            json!({"context": {"slot": blockhash_slot}, "value": 2_000_000u64}),
        );
    }
    rpc.push_http_json(
        "simulateTransaction",
        200,
        json!({
            "context": {"slot": simulate_slot},
            "value": {
                "err": null,
                "logs": [],
                "unitsConsumed": 12345u64,
                "accounts": fixture_post_accounts(plan, required, simulate_slot),
            },
        }),
    );
}

fn run_host(
    root: &TempRoot,
    rpc: &ScriptedRpc,
    request: PositionRequest,
    signer_socket: Option<&uniclaviger_data::write::SignerSocketPath>,
) -> (PositionHostOutcome, ScriptedHostIo, FixedNonce) {
    let endpoint = PositionReadEndpoint::parse(ENDPOINT).unwrap();
    let clock = TestClock::standard();
    let mut io = ScriptedHostIo::new();
    let mut tasks = RealTaskRunner::production_d1_b(
        root.store(),
        endpoint.clone(),
        Box::new(rpc.tx_transport()),
        signer_socket.cloned(),
    );
    let mut planner = KlendPlannerAdapter;
    let mut nonce = FixedNonce { calls: 0 };
    let outcome = {
        let mut session = HostPositionSession::new(
            &mut tasks,
            &clock,
            &mut io,
            endpoint,
            Box::new(rpc.read_transport()),
            Box::new(rpc.tx_transport()),
            HostRetryPolicy::standard(),
            Box::new(RecordingSleeper::new()),
            root.store(),
            &mut planner,
            &mut nonce,
        );
        session.run(PositionHostRequest {
            request_id: RequestId(FIXED_REQUEST_ID.to_string()),
            request,
            output_mode: OutputMode::Json,
        })
    };
    (outcome, io, nonce)
}

fn write_token_amount(lookup: &mut BTreeMap<String, Option<ChainAccount>>, amount: u64) {
    let ata = derive_ata(&WalletAddress::parse(WALLET).unwrap(), USDC_MINT);
    let entry = lookup.get_mut(&ata).expect("target ATA account");
    if let Some(account) = entry {
        account.data[64..72].copy_from_slice(&amount.to_le_bytes());
    }
}

// ---------------------------------------------------------------------------
// T46 stale/Farm formal entry fixtures and dynamic scripted RPC
// ---------------------------------------------------------------------------

fn t40_json(relative: &str) -> Value {
    let path = fixture_path(relative);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    serde_json::from_str(&text).expect("T40 JSON")
}

#[derive(Clone)]
struct T40Material {
    roles: BTreeMap<String, String>,
    values: BTreeMap<String, Value>,
    gpa_result: Value,
    genesis: String,
    scan_slot: u64,
    batch_slot: u64,
}

impl T40Material {
    fn load() -> Self {
        let raw = t40_json("rpc/position-farm-mainnet/raw/farm-batch-capture.json");
        let manifest = t40_json("rpc/position-farm-mainnet/manifest.json");
        let exchanges = raw["exchanges"].as_array().expect("exchanges");
        let genesis = exchanges
            .iter()
            .find(|exchange| exchange["method"].as_str() == Some("getGenesisHash"))
            .and_then(|exchange| exchange["response"]["result"].as_str())
            .expect("T40 genesis hash")
            .to_string();
        let gpa = exchanges
            .iter()
            .find(|exchange| exchange["method"].as_str() == Some("getProgramAccounts"))
            .expect("T40 getProgramAccounts")
            .clone();
        let gpa_result = gpa["response"]["result"].clone();
        let scan_slot = gpa_result["context"]["slot"]
            .as_u64()
            .expect("T40 scan slot");
        let gma = exchanges
            .iter()
            .find(|exchange| exchange["method"].as_str() == Some("getMultipleAccounts"))
            .expect("T40 getMultipleAccounts")
            .clone();
        let addresses: Vec<String> = gma["params"][0]
            .as_array()
            .expect("T40 gma addresses")
            .iter()
            .map(|value| value.as_str().expect("address").to_string())
            .collect();
        let result = &gma["response"]["result"];
        let batch_slot = result["context"]["slot"].as_u64().expect("T40 batch slot");
        let response_values = result["value"].as_array().expect("T40 gma values");
        assert_eq!(addresses.len(), response_values.len());
        let mut values = BTreeMap::new();
        for (address, value) in addresses.iter().zip(response_values) {
            values.insert(address.clone(), value.clone());
        }
        let mut roles = BTreeMap::new();
        for (role, address) in manifest["roles"].as_object().expect("T40 roles") {
            roles.insert(
                role.clone(),
                address.as_str().expect("role address").to_string(),
            );
        }
        Self {
            roles,
            values,
            gpa_result,
            genesis,
            scan_slot,
            batch_slot,
        }
    }

    fn role(&self, role: &str) -> String {
        self.roles
            .get(role)
            .unwrap_or_else(|| panic!("missing T40 role {role}"))
            .clone()
    }

    fn value_account(&self, address: &str, slot: u64) -> ChainAccount {
        let value = self
            .values
            .get(address)
            .unwrap_or_else(|| panic!("missing T40 account {address}"));
        let data = base64::engine::general_purpose::STANDARD
            .decode(value["data"][0].as_str().expect("T40 data"))
            .expect("T40 data base64");
        ChainAccount {
            address: AccountId::new(address.to_string()),
            owner: AccountId::new(value["owner"].as_str().expect("T40 owner")),
            data,
            slot: Some(Slot(slot)),
        }
    }

    fn snapshot(&self, address: &str) -> PositionAccountSnapshot {
        let value = self
            .values
            .get(address)
            .unwrap_or_else(|| panic!("missing T40 account {address}"));
        let data = base64::engine::general_purpose::STANDARD
            .decode(value["data"][0].as_str().expect("T40 data"))
            .expect("T40 data base64");
        PositionAccountSnapshot::with_executable(
            AccountId::new(address.to_string()),
            AccountId::new(value["owner"].as_str().expect("T40 owner")),
            value["lamports"].as_u64().expect("T40 lamports"),
            value["executable"].as_bool().unwrap_or(false),
            data,
        )
        .expect("T40 account snapshot")
    }

    fn program_accounts(&self) -> Vec<ChainAccount> {
        let mut accounts = Vec::new();
        for item in self.gpa_result["value"].as_array().expect("T40 gpa values") {
            let address = item["pubkey"].as_str().expect("T40 gpa pubkey");
            let account = &item["account"];
            let data = base64::engine::general_purpose::STANDARD
                .decode(account["data"][0].as_str().expect("T40 gpa data"))
                .expect("T40 gpa data base64");
            accounts.push(ChainAccount {
                address: AccountId::new(address.to_string()),
                owner: AccountId::new(account["owner"].as_str().expect("T40 gpa owner")),
                data,
                slot: Some(Slot(self.scan_slot)),
            });
        }
        accounts
    }

    fn lookup(&self) -> BTreeMap<String, Option<ChainAccount>> {
        self.values
            .keys()
            .map(|address| {
                (
                    address.clone(),
                    Some(self.value_account(address, self.batch_slot)),
                )
            })
            .collect()
    }

    fn set_data(&mut self, address: &str, data: Vec<u8>) {
        let value = self
            .values
            .get_mut(address)
            .unwrap_or_else(|| panic!("missing T40 account {address}"));
        value["data"][0] = json!(base64::engine::general_purpose::STANDARD.encode(data));
    }

    fn mutate_data(&mut self, address: &str, mutate: impl FnOnce(&mut Vec<u8>)) {
        let value = &self.values[address];
        let mut data = base64::engine::general_purpose::STANDARD
            .decode(value["data"][0].as_str().expect("T40 data"))
            .expect("T40 data base64");
        mutate(&mut data);
        self.set_data(address, data);
    }

    fn set_token_amount(&mut self, address: &str, amount: u64) {
        self.mutate_data(address, |data| {
            data[64..72].copy_from_slice(&amount.to_le_bytes())
        });
    }

    fn set_farm_debt(&mut self, reserve: &str) {
        self.mutate_data(reserve, |data| {
            let collateral = data[64..96].to_vec();
            data[96..128].copy_from_slice(&collateral);
        });
    }
}

struct T40BatchSource {
    material: T40Material,
}

impl T40BatchSource {
    fn read_batch(&mut self, input: PositionBatchInput) -> PositionTaskResult<ObservedBatch> {
        let mut entries = Vec::with_capacity(input.demand().addresses().len());
        for address in input.demand().addresses() {
            entries.push(
                ObservedAccountEntry::present(self.material.snapshot(address.as_str())).unwrap(),
            );
        }
        PositionTaskResult::from_result(
            ObservedBatch::new(
                input.demand().clone(),
                input.scan().scan_slot(),
                input.exploration_high_slot(),
                Slot(self.material.batch_slot),
                input.min_context_slot(),
                entries,
            )
            .map_err(|_| PositionError::SnapshotIncomplete),
        )
    }
}

struct T40Bundle {
    request: PositionRequest,
    planned: PlannedPosition,
    required: Vec<PositionAccountSnapshot>,
}

fn t40_action(slot: u64) -> PositionAction {
    match slot {
        0 => PositionAction::deposit(100).unwrap(),
        1 => PositionAction::withdraw_collateral(1_000).unwrap(),
        2 => PositionAction::repay(100).unwrap(),
        3 => PositionAction::borrow(1_000_000).unwrap(),
        _ => panic!("unknown T40 operation slot"),
    }
}

fn t40_request(material: &T40Material, action: PositionAction) -> PositionRequest {
    let target = match action {
        PositionAction::Deposit(_) | PositionAction::Withdraw(_) | PositionAction::Borrow(_) => {
            material.role("usdcReserve")
        }
        PositionAction::Repay(_) => material.role("debtReserve"),
    };
    PositionRequest::new(
        Scope::new("default", Network::MainnetBeta),
        Some(WalletAddress::parse(material.role("payerWallet").as_str()).unwrap()),
        AccountId::new(material.role("market")),
        Some(AccountId::new(material.role("obligation"))),
        AccountId::new(target),
        action,
        PositionMode::Simulate,
    )
    .unwrap()
}

fn t40_material_for_action(action: PositionAction) -> T40Material {
    let mut material = T40Material::load();
    if matches!(action, PositionAction::Repay(_)) {
        let wallet_ata = material.role("cbbtcWalletAta");
        material.set_token_amount(&wallet_ata, 10_000_000);
    }
    material
}

fn t40_snapshot(
    material: &T40Material,
    action: PositionAction,
) -> (PositionRequest, PositionSnapshot) {
    let request = t40_request(material, action);
    let input = PositionReadInput::new(request.clone(), None).unwrap();
    let mut source = FixtureKlendSource::new(
        material.lookup(),
        material.program_accounts(),
        material.scan_slot,
    );
    let mut batch = T40BatchSource {
        material: material.clone(),
    };
    let snapshot = match read_snapshot(
        &mut source,
        &mut |batch_input| batch.read_batch(batch_input),
        input,
        AccountId::new(material.genesis.clone()),
        Timestamp::from_millis(material.batch_slot as i64 * 1000),
    ) {
        PositionTaskResult::Completed(snapshot) => snapshot,
        PositionTaskResult::Failed(failure) => panic!("T40 read failed: {failure:?}"),
    };
    (request, snapshot)
}

fn t40_bundle(material: &T40Material, action: PositionAction) -> T40Bundle {
    let (request, snapshot) = t40_snapshot(material, action);
    let work = match KlendDescribePricesTask.describe_prices(&request, &snapshot) {
        PositionTaskResult::Completed(work) => work,
        PositionTaskResult::Failed(failure) => panic!("T40 describe failed: {failure:?}"),
    };
    let evidence = match work {
        PriceDemand::NoExternalDecode => OraclePlanEvidence::NoExternalDecode,
        PriceDemand::DecodeScopePrices(decode_input) => {
            let answer = ScopeDecodePricesTask.run(&decode_input);
            OraclePlanEvidence::DecodeScopePrices(answer)
        }
    };
    let planning = PositionPlanningInput::new(request.clone(), snapshot.clone(), evidence).unwrap();
    let mut adapter = KlendPlannerAdapter;
    let planned = match adapter.plan_position_input(PositionPlannerTask::descriptor(), planning) {
        PositionTaskResult::Completed(planned) => planned,
        PositionTaskResult::Failed(failure) => {
            panic!("T40 plan failed for {action:?}: {failure:?}")
        }
    };
    let simulation = match DescribePostAccountsTask.describe_post_accounts(
        planned.plan(),
        &snapshot,
        snapshot.selection_review_slot(),
        Slot(material.batch_slot),
    ) {
        PositionTaskResult::Completed(evidence) => evidence,
        PositionTaskResult::Failed(failure) => panic!("T40 evidence failed: {failure:?}"),
    };
    let required = match simulation.required_post_accounts() {
        PositionTaskResult::Completed(required) => required,
        PositionTaskResult::Failed(failure) => panic!("T40 required failed: {failure:?}"),
    };
    T40Bundle {
        request,
        planned,
        required,
    }
}

fn t40_post_accounts(material: &T40Material, bundle: &T40Bundle, receipt_slot: u64) -> Vec<Value> {
    let plan = bundle.planned.plan();
    let mut post = fixture_post_accounts(plan, &bundle.required, receipt_slot);
    let collateral_after = match plan.quote() {
        uniclaviger_data::position::PositionQuote::Deposit(quote) => quote.after().collateral(),
        uniclaviger_data::position::PositionQuote::Withdraw(quote) => quote.after().collateral(),
        uniclaviger_data::position::PositionQuote::Repay(quote) => quote.after().collateral(),
        uniclaviger_data::position::PositionQuote::Borrow(quote) => quote.after().collateral(),
    };
    let farm_address = material.role("usdcFarmState");
    let user_address = material.role("usdcUserState");
    let farm_index = bundle
        .required
        .iter()
        .position(|account| account.address().as_str() == farm_address.as_str());
    let user_index = bundle
        .required
        .iter()
        .position(|account| account.address().as_str() == user_address.as_str());
    if let (Some(farm_index), Some(user_index)) = (farm_index, user_index) {
        let user_before = bundle.required[user_index].data();
        let stake_before = u128::from_le_bytes(user_before[408..424].try_into().unwrap()) as u64;
        let farm_before = bundle.required[farm_index].data();
        let total_before = u64::from_le_bytes(farm_before[7248..7256].try_into().unwrap());
        let delta = i128::from(collateral_after) - i128::from(stake_before);
        let total_after = (i128::from(total_before) + delta) as u64;
        let mut farm_data = farm_before.to_vec();
        farm_data[7248..7256].copy_from_slice(&total_after.to_le_bytes());
        farm_data[7408..7424].copy_from_slice(&u128::from(total_after).to_le_bytes());
        post[farm_index]["data"][0] =
            json!(base64::engine::general_purpose::STANDARD.encode(&farm_data));
        let mut user_data = user_before.to_vec();
        user_data[408..424].copy_from_slice(&u128::from(collateral_after).to_le_bytes());
        post[user_index]["data"][0] =
            json!(base64::engine::general_purpose::STANDARD.encode(&user_data));
    }
    post
}

#[derive(Clone)]
enum T40Simulate {
    Success(Vec<Value>),
    Failed(Vec<Value>),
    Timeout,
    Disallowed,
}

#[derive(Clone)]
struct T40RpcState {
    material: T40Material,
    simulate: T40Simulate,
    methods: Vec<String>,
    batch_addresses: Vec<String>,
    simulate_accounts_requested: Vec<String>,
    sent_transactions: Vec<Vec<u8>>,
}

#[derive(Clone)]
struct T40Rpc {
    endpoint: String,
    state: Rc<RefCell<T40RpcState>>,
}

impl T40Rpc {
    fn new(material: T40Material, simulate: T40Simulate) -> Self {
        Self {
            endpoint: ENDPOINT.to_string(),
            state: Rc::new(RefCell::new(T40RpcState {
                material,
                simulate,
                methods: Vec::new(),
                batch_addresses: Vec::new(),
                simulate_accounts_requested: Vec::new(),
                sent_transactions: Vec::new(),
            })),
        }
    }

    fn methods(&self) -> Vec<String> {
        self.state.borrow().methods.clone()
    }

    fn batch_addresses(&self) -> Vec<String> {
        self.state.borrow().batch_addresses.clone()
    }

    fn simulate_accounts_requested(&self) -> Vec<String> {
        self.state.borrow().simulate_accounts_requested.clone()
    }

    fn sent_transactions(&self) -> Vec<Vec<u8>> {
        self.state.borrow().sent_transactions.clone()
    }

    fn dispatch(&self, url: &str, body: &str) -> Result<(u16, String), T40DispatchError> {
        assert_eq!(url, self.endpoint, "T40 RPC escaped declared endpoint");
        let parsed: Value = serde_json::from_str(body).expect("T40 request JSON");
        let method = parsed["method"].as_str().expect("T40 method").to_string();
        let params = parsed.get("params").cloned().unwrap_or(Value::Null);
        let id = parsed.get("id").cloned().unwrap_or(json!(1));
        let mut state = self.state.borrow_mut();
        state.methods.push(method.clone());
        let result = match method.as_str() {
            "getGenesisHash" => json!(state.material.genesis),
            "getSlot" => json!(state.material.scan_slot),
            "getProgramAccounts" => state.material.gpa_result.clone(),
            "getAccountInfo" => {
                let address = params[0].as_str().expect("getAccountInfo address");
                let value = state
                    .material
                    .values
                    .get(address)
                    .cloned()
                    .unwrap_or(Value::Null);
                json!({"context": {"slot": state.material.scan_slot}, "value": value})
            }
            "getMultipleAccounts" => {
                let addresses: Vec<String> = params[0]
                    .as_array()
                    .expect("getMultipleAccounts addresses")
                    .iter()
                    .map(|value| value.as_str().expect("address").to_string())
                    .collect();
                let values: Vec<Value> = addresses
                    .iter()
                    .map(|address| {
                        state
                            .material
                            .values
                            .get(address)
                            .cloned()
                            .unwrap_or(Value::Null)
                    })
                    .collect();
                let slot = state.material.batch_slot;
                state.batch_addresses = addresses;
                json!({"context": {"slot": slot}, "value": values})
            }
            "getLatestBlockhash" => {
                let slot = state.material.batch_slot;
                json!({
                    "context": {"slot": slot},
                    "value": {
                        "blockhash": FIXED_BLOCKHASH,
                        "lastValidBlockHeight": FIXED_LAST_VALID_BLOCK_HEIGHT,
                    },
                })
            }
            "getFeeForMessage" => {
                let slot = state.material.batch_slot;
                json!({"context": {"slot": slot}, "value": 5_000u64})
            }
            "getMinimumBalanceForRentExemption" => {
                let slot = state.material.batch_slot;
                json!({"context": {"slot": slot}, "value": 2_000_000u64})
            }
            "simulateTransaction" => {
                let accounts_request = params
                    .get(1)
                    .and_then(|config| config.get("accounts"))
                    .and_then(|accounts| accounts.get("addresses"))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let requested: Vec<String> = accounts_request
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect();
                let slot = state.material.batch_slot;
                let scenario = state.simulate.clone();
                state.simulate_accounts_requested = requested;
                match scenario {
                    T40Simulate::Success(post) => json!({
                        "context": {"slot": slot},
                        "value": {
                            "err": null,
                            "logs": [],
                            "unitsConsumed": 12345u64,
                            "accounts": post,
                        },
                    }),
                    T40Simulate::Failed(post) => json!({
                        "context": {"slot": slot},
                        "value": {
                            "err": {"InstructionError": [0, "Custom"]},
                            "logs": [],
                            "unitsConsumed": 12345u64,
                            "accounts": post,
                        },
                    }),
                    T40Simulate::Timeout => {
                        return Err(T40DispatchError::Timeout);
                    }
                    T40Simulate::Disallowed => panic!("unexpected simulateTransaction"),
                }
            }
            "sendTransaction" => {
                state.sent_transactions.push(Vec::new());
                panic!("unexpected sendTransaction in T46 simulate/reject path");
            }
            "getSignatureStatuses" => panic!("unexpected getSignatureStatuses in T46 path"),
            other => panic!("unexpected T40 RPC method {other}"),
        };
        Ok((
            200,
            json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string(),
        ))
    }
}

#[derive(Debug, Clone, Copy)]
enum T40DispatchError {
    Timeout,
}

impl PositionReadTransport for T40Rpc {
    fn post(&self, request: &ReadHttpRequest) -> Result<ReadHttpResponse, ReadTransportError> {
        match self.dispatch(&request.url, &request.body) {
            Ok((status, body)) => Ok(ReadHttpResponse { status, body }),
            Err(T40DispatchError::Timeout) => Err(ReadTransportError::Timeout),
        }
    }
}

impl SolanaRpcTransport for T40Rpc {
    fn post(&self, request: &TxHttpRequest) -> Result<TxHttpResponse, TxTransportError> {
        match self.dispatch(&request.url, &request.body) {
            Ok((status, body)) => Ok(TxHttpResponse { status, body }),
            Err(T40DispatchError::Timeout) => Err(TxTransportError::Timeout),
        }
    }
}

fn run_t40_host(
    root: &TempRoot,
    rpc: &T40Rpc,
    request: PositionRequest,
    signer_socket: Option<&uniclaviger_data::write::SignerSocketPath>,
) -> (PositionHostOutcome, ScriptedHostIo, FixedNonce) {
    let endpoint = PositionReadEndpoint::parse(ENDPOINT).unwrap();
    let clock = TestClock::standard();
    let mut io = ScriptedHostIo::new();
    let mut tasks = RealTaskRunner::production_d1_b(
        root.store(),
        endpoint.clone(),
        Box::new(rpc.clone()),
        signer_socket.cloned(),
    );
    let mut planner = KlendPlannerAdapter;
    let mut nonce = FixedNonce { calls: 0 };
    let outcome = {
        let mut session = HostPositionSession::new(
            &mut tasks,
            &clock,
            &mut io,
            endpoint,
            Box::new(rpc.clone()),
            Box::new(rpc.clone()),
            HostRetryPolicy::standard(),
            Box::new(RecordingSleeper::new()),
            root.store(),
            &mut planner,
            &mut nonce,
        );
        session.run(PositionHostRequest {
            request_id: RequestId(FIXED_REQUEST_ID.to_string()),
            request,
            output_mode: OutputMode::Json,
        })
    };
    (outcome, io, nonce)
}

fn assert_simulation_only_report_has_no_effects(
    outcome: &PositionHostOutcome,
    io: &ScriptedHostIo,
    root: &TempRoot,
    rpc: &T40Rpc,
    signer: &FakeSignerServer,
) {
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(io.outputs.len(), 1);
    io.assert_no_prompts();
    let report = outcome.report.as_ref().expect("T40 report");
    assert_eq!(report.status(), PositionStatus::Simulated);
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
            .any(|warning| warning == "SimulationOnly")
    );
    assert!(
        report
            .warnings()
            .iter()
            .all(|warning| warning != "PreviewExpiresIn300Seconds")
    );
    assert!(root.snapshot_files().is_empty(), "no preview may be stored");
    signer.assert_zero_contact();
    assert!(signer.requests().is_empty());
    assert!(rpc.sent_transactions().is_empty());
    let methods = rpc.methods();
    assert!(
        !methods
            .iter()
            .any(|method| matches!(method.as_str(), "sendTransaction" | "getSignatureStatuses"))
    );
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
    assert!(
        !methods
            .iter()
            .any(|method| matches!(method.as_str(), "getSlot" | "getBlockTime"))
    );
    assert!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::ReadPositionSnapshot)
            .count()
            == 1
    );
    assert!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::ReadPositionBatch)
            .count()
            == 1
    );
    assert!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::DecodeScopePrices)
            .count()
            == 1
    );
    assert!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::PlanPosition)
            .count()
            == 1
    );
    assert!(!outcome.task_order.contains(&TaskKind::PreviewStore));
}

fn assert_refusal_or_failure_has_no_effects(
    outcome: &PositionHostOutcome,
    io: &ScriptedHostIo,
    root: &TempRoot,
    rpc: &T40Rpc,
    signer: &FakeSignerServer,
) {
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(io.outputs.len(), 1);
    io.assert_no_prompts();
    let report = outcome.report.as_ref().expect("T40 refusal report");
    assert_ne!(report.status(), PositionStatus::Simulated);
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.confirmation_digest().is_none());
    assert!(report.expires_at().is_none());
    assert!(report.simulation().is_none());
    assert!(root.snapshot_files().is_empty(), "no preview may be stored");
    signer.assert_zero_contact();
    assert!(signer.requests().is_empty());
    assert!(rpc.sent_transactions().is_empty());
    let methods = rpc.methods();
    assert!(
        !methods
            .iter()
            .any(|method| matches!(method.as_str(), "sendTransaction" | "getSignatureStatuses"))
    );
    assert!(!outcome.task_order.contains(&TaskKind::PreviewStore));
}

#[test]
fn t46_stale_farm_four_operations_formal_simulation_only_and_zero_effects() {
    let root = TempRoot::new("t46-farm-four-ops");
    let key = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
    let socket = signer.socket_path();
    let mut extra_checks: Vec<String> = Vec::new();
    for slot in 0..4u64 {
        let action = t40_action(slot);
        let material = t40_material_for_action(action);
        let bundle = t40_bundle(&material, action);
        assert_eq!(
            bundle.planned.usage(),
            PositionPlanUsage::SimulationOnly,
            "stale/Farm extension must be SimulationOnly for {action:?}"
        );
        let post = t40_post_accounts(&material, &bundle, material.batch_slot);
        let rpc = T40Rpc::new(material.clone(), T40Simulate::Success(post));
        let (outcome, io, _nonce) =
            run_t40_host(&root, &rpc, bundle.request.clone(), Some(&socket));
        assert_simulation_only_report_has_no_effects(&outcome, &io, &root, &rpc, &signer);
        let requested = rpc.simulate_accounts_requested();
        assert_eq!(requested.len(), bundle.required.len());
        assert_eq!(
            requested,
            bundle
                .required
                .iter()
                .map(|account| account.address().as_str().to_string())
                .collect::<Vec<_>>()
        );
        assert!(
            rpc.batch_addresses()
                .iter()
                .any(|address| address == &material.role("farmsProgram"))
        );
        extra_checks.push(format!("{action:?} success"));
    }
    assert_eq!(extra_checks.len(), 4);
}

#[test]
fn t46_stale_farm_four_operations_early_rejection_has_no_effects() {
    let root = TempRoot::new("t46-farm-four-early");
    let key = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
    let socket = signer.socket_path();
    for slot in 0..4u64 {
        let action = t40_action(slot);
        let mut material = t40_material_for_action(action);
        let request = t40_request(&material, action);
        let target = request.reserve().as_str().to_string();
        material.set_farm_debt(&target);
        let rpc = T40Rpc::new(material, T40Simulate::Disallowed);
        let (outcome, io, _nonce) = run_t40_host(&root, &rpc, request, Some(&socket));
        assert_refusal_or_failure_has_no_effects(&outcome, &io, &root, &rpc, &signer);
        let report = outcome.report.as_ref().unwrap();
        assert_eq!(report.status(), PositionStatus::Refused);
        assert_eq!(
            report.error(),
            Some(PositionError::UnsupportedConfiguration)
        );
        let methods = rpc.methods();
        assert!(!methods.iter().any(|method| matches!(
            method.as_str(),
            "simulateTransaction" | "getLatestBlockhash" | "getFeeForMessage"
        )));
    }
}

#[test]
fn t46_stale_farm_four_operations_timeout_and_failed_simulation_have_no_effects() {
    let root = TempRoot::new("t46-farm-four-fail");
    let key = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
    let socket = signer.socket_path();
    for slot in 0..4u64 {
        let action = t40_action(slot);
        let material = t40_material_for_action(action);
        let bundle = t40_bundle(&material, action);
        for timeout in [true, false] {
            let rpc = if timeout {
                T40Rpc::new(material.clone(), T40Simulate::Timeout)
            } else {
                let post = t40_post_accounts(&material, &bundle, material.batch_slot);
                T40Rpc::new(material.clone(), T40Simulate::Failed(post))
            };
            let (outcome, io, _nonce) =
                run_t40_host(&root, &rpc, bundle.request.clone(), Some(&socket));
            assert_refusal_or_failure_has_no_effects(&outcome, &io, &root, &rpc, &signer);
            let report = outcome.report.as_ref().unwrap();
            assert_eq!(report.status(), PositionStatus::SimulationFailed);
            assert_eq!(
                rpc.methods()
                    .iter()
                    .filter(|method| method.as_str() == "simulateTransaction")
                    .count(),
                1
            );
        }
    }
}

#[test]
fn t46_old_valid_confirmation_replanned_with_stale_farm_is_execution_disabled() {
    let root = TempRoot::new("t46-farm-old-confirm");
    let key = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
    let socket = signer.socket_path();
    let material = T40Material::load();
    let preview_request = t40_request(
        &material,
        PositionAction::withdraw_collateral(1_000).unwrap(),
    );
    let (lookup, program_accounts, _present) = observed_position_fixture(
        COMMON_FIXTURE,
        preview_request.reserve().as_str(),
        Some(preview_request.wallet().unwrap().as_str()),
        Some(0),
    );
    let preview_bundle = compute_bundle(
        &lookup,
        &program_accounts,
        &preview_request,
        &BTreeMap::new(),
    );
    assert_eq!(
        preview_bundle.planned.usage(),
        PositionPlanUsage::ExecuteAllowed
    );
    let preview_rpc = ScriptedRpc::empty(ENDPOINT);
    preview_rpc.set_account_lookup(lookup, program_accounts);
    push_simulate_script(
        &preview_rpc,
        preview_bundle.planned.plan(),
        &preview_bundle.required,
        FIXED_SLOT,
        FIXED_SLOT,
    );
    let (preview_outcome, _io, _nonce) =
        run_host(&root, &preview_rpc, preview_request.clone(), None);
    assert_eq!(
        preview_outcome.status,
        HostStatus::Reported,
        "{:?}",
        preview_outcome.errors
    );
    let preview_report = preview_outcome.report.as_ref().expect("preview report");
    assert_eq!(preview_report.status(), PositionStatus::Simulated);
    let digest = preview_report
        .confirmation_digest()
        .expect("old valid confirmation digest");
    let files_before = root.snapshot_files();
    assert!(!files_before.is_empty());

    let execute_request = PositionRequest::new(
        preview_request.scope().clone(),
        preview_request.wallet().cloned(),
        preview_request.market().clone(),
        preview_request.obligation().cloned(),
        preview_request.reserve().clone(),
        preview_request.action(),
        PositionMode::Execute(digest),
    )
    .unwrap();
    let rpc = T40Rpc::new(material, T40Simulate::Disallowed);
    let (outcome, io, nonce) = run_t40_host(&root, &rpc, execute_request, Some(&socket));
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("execute report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.error(), Some(PositionError::ExecutionDisabled));
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.simulation().is_none());
    assert_eq!(nonce.calls, 0);
    assert_eq!(root.snapshot_files().len(), files_before.len());
    signer.assert_zero_contact();
    assert!(signer.requests().is_empty());
    assert!(rpc.sent_transactions().is_empty());
    let methods = rpc.methods();
    assert!(!methods.iter().any(|method| matches!(
        method.as_str(),
        "simulateTransaction" | "sendTransaction" | "getSignatureStatuses" | "getLatestBlockhash"
    )));
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "getMultipleAccounts")
            .count(),
        1
    );
}

#[test]
fn scope_wiring_uses_one_batch_b_values_shared_feed_decode_and_simulation_only() {
    let request = scope_request(PositionMode::Simulate, Some(OBLIGATION));
    let (exploration, batch_lookup, program_accounts) = scope_lookup_pair(1, 10_000_000_000);
    let ata = derive_ata(&WalletAddress::parse(WALLET).unwrap(), USDC_MINT);
    // Ensure the exploration account is actually low while B carries enough.
    let mut exploration = exploration;
    write_token_amount(&mut exploration, 1);
    let mut batch_lookup = batch_lookup;
    write_token_amount(&mut batch_lookup, 10_000_000_000);
    let mut lamports = BTreeMap::new();
    lamports.insert(TARGET_RESERVE.to_string(), 9_876_543u64);
    lamports.insert(ata.clone(), 7_654_321u64);
    let bundle = compute_bundle(&batch_lookup, &program_accounts, &request, &lamports);
    assert_eq!(bundle.planned.usage(), PositionPlanUsage::SimulationOnly);
    assert!(bundle.decode_input.is_some());

    let rpc = ScriptedRpc::empty(ENDPOINT);
    rpc.set_account_lookup(exploration, program_accounts.clone());
    rpc.set_batch_lookup(batch_lookup);
    rpc.set_batch_lamports(lamports);
    push_simulate_script(
        &rpc,
        bundle.planned.plan(),
        &bundle.required,
        FIXED_SLOT,
        FIXED_SLOT,
    );
    let root = TempRoot::new("t35-scope-sim");
    let (outcome, io, nonce) = run_host(&root, &rpc, request, None);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert!(outcome.output_written);
    assert_eq!(io.outputs.len(), 1);
    io.assert_no_prompts();
    let report = outcome.report.as_ref().expect("scope report");
    assert_eq!(report.status(), PositionStatus::Simulated);
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.confirmation_digest().is_none());
    assert!(report.expires_at().is_none());
    assert!(report.warnings().iter().any(|w| w == "SimulationOnly"));
    assert!(nonce.calls >= 1);
    assert!(
        root.snapshot_files().is_empty(),
        "Scope plan never stores a preview"
    );

    assert_eq!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::ReadPositionSnapshot)
            .count(),
        1
    );
    assert_eq!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::ReadPositionBatch)
            .count(),
        1
    );
    assert_eq!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::DescribePrices)
            .count(),
        1
    );
    assert_eq!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::DecodeScopePrices)
            .count(),
        1
    );
    assert_eq!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::PlanPosition)
            .count(),
        1
    );
    assert!(
        outcome
            .task_order
            .contains(&TaskKind::SimulatePositionTransaction)
    );
    let methods = rpc.methods();
    assert!(
        !methods
            .iter()
            .any(|method| method == "getSlot" || method == "getBlockTime")
    );
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "getMultipleAccounts")
            .count(),
        1
    );
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "simulateTransaction")
            .count(),
        1
    );
    assert!(
        !methods
            .iter()
            .any(|method| matches!(method.as_str(), "sendTransaction" | "getSignatureStatuses"))
    );
    rpc.assert_single_endpoint(ENDPOINT);
    let trace = rpc.trace();
    let batch_call = trace
        .iter()
        .find(|entry| entry.method == "getMultipleAccounts")
        .unwrap();
    let addresses = batch_call.params[0].as_array().unwrap();
    assert_eq!(
        addresses
            .iter()
            .filter(|address| address.as_str() == Some(SCOPE_FEED))
            .count(),
        1,
        "the shared feed is requested once in the final batch"
    );
    assert_eq!(
        addresses
            .iter()
            .filter(|address| address.as_str() == Some(TARGET_RESERVE))
            .count(),
        1
    );
    let sim = trace
        .iter()
        .find(|entry| entry.method == "simulateTransaction")
        .unwrap();
    assert_eq!(sim.params[1]["minContextSlot"], FIXED_SLOT);
    // The report contains the B source balance, not the exploration amount.
    let output = &io.outputs[0].content;
    let document: Value = serde_json::from_str(output).unwrap();
    let text = document.to_string();
    assert!(
        text.contains("10000000000"),
        "B source balance must reach the report: {text}"
    );
    assert!(!text.contains("\"sourceBalanceBefore\":\"1\""));
}

#[test]
fn pyth_path_records_describe_but_never_decodes_scope() {
    let request = scope_request(PositionMode::Simulate, Some(OBLIGATION));
    let (lookup, program_accounts) = pyth_lookup(10_000_000_000);
    let lamports = BTreeMap::new();
    let bundle = compute_bundle(&lookup, &program_accounts, &request, &lamports);
    assert_eq!(bundle.planned.usage(), PositionPlanUsage::ExecuteAllowed);
    assert!(bundle.decode_input.is_none());
    let rpc = ScriptedRpc::empty(ENDPOINT);
    rpc.set_account_lookup(lookup, program_accounts);
    push_simulate_script(
        &rpc,
        bundle.planned.plan(),
        &bundle.required,
        FIXED_SLOT,
        FIXED_SLOT,
    );
    let root = TempRoot::new("t35-pyth-nodecode");
    let (outcome, io, _nonce) = run_host(&root, &rpc, request, None);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("pyth report");
    assert_eq!(report.status(), PositionStatus::Simulated);
    assert!(report.confirmation_digest().is_some());
    assert_eq!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::DescribePrices)
            .count(),
        1
    );
    assert!(
        !outcome
            .task_order
            .iter()
            .any(|kind| *kind == TaskKind::DecodeScopePrices),
        "Pyth-only position must not call the Scope decode task"
    );
    let methods = rpc.methods();
    assert!(
        !methods
            .iter()
            .any(|method| method == "getSlot" || method == "getBlockTime")
    );
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "getMultipleAccounts")
            .count(),
        1
    );
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "simulateTransaction")
            .count(),
        1
    );
    rpc.assert_single_endpoint(ENDPOINT);
}

fn program_accounts_body(accounts: &[ChainAccount], slot: u64) -> String {
    let value: Vec<Value> = accounts
        .iter()
        .map(|account| {
            json!({
                "pubkey": account.address.as_str(),
                "account": {
                    "lamports": 1_000_000u64,
                    "owner": account.owner.as_str(),
                    "data": [
                        base64::engine::general_purpose::STANDARD.encode(&account.data),
                        "base64",
                    ],
                    "executable": account.address.as_str() == token_program(),
                    "rentEpoch": 0u64,
                },
            })
        })
        .collect();
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": {"context": {"slot": slot}, "value": value},
    })
    .to_string()
}

#[test]
fn t_greater_than_b_and_blockhash_floor_are_applied_to_compile_fee_and_simulation() {
    let scan_slot = FIXED_SLOT - 5;
    let review_slot = FIXED_SLOT + 3;
    let blockhash_slot = review_slot + 10;
    let request = scope_request(PositionMode::Simulate, None);
    let (lookup, program_accounts) = pyth_lookup(10_000_000_000);
    let lamports = BTreeMap::new();
    let bundle = compute_bundle(&lookup, &program_accounts, &request, &lamports);
    assert_eq!(bundle.planned.usage(), PositionPlanUsage::ExecuteAllowed);

    let root = TempRoot::new("t35-t-floor-newer");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    rpc.set_account_lookup(lookup.clone(), program_accounts.clone());
    rpc.push_http_body(
        "getProgramAccounts",
        200,
        program_accounts_body(&program_accounts, scan_slot),
    );
    rpc.push_http_body(
        "getProgramAccounts",
        200,
        program_accounts_body(&program_accounts, review_slot),
    );
    push_simulate_script(
        &rpc,
        bundle.planned.plan(),
        &bundle.required,
        blockhash_slot,
        blockhash_slot,
    );
    let (outcome, io, _nonce) = run_host(&root, &rpc, request.clone(), None);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("T>B report");
    assert_eq!(
        report.status(),
        PositionStatus::Simulated,
        "{:?}",
        report.error()
    );
    assert!(report.confirmation_digest().is_some());
    let trace = rpc.trace();
    let scans: Vec<&RpcTraceEntry> = trace
        .iter()
        .filter(|entry| entry.method == "getProgramAccounts")
        .collect();
    assert_eq!(scans.len(), 2, "initial scan S and automatic review scan T");
    let blockhash = trace
        .iter()
        .find(|entry| entry.method == "getLatestBlockhash")
        .unwrap();
    assert_eq!(blockhash.params[0]["minContextSlot"], review_slot);
    let fee = trace
        .iter()
        .find(|entry| entry.method == "getFeeForMessage")
        .unwrap();
    assert_eq!(fee.params[1]["minContextSlot"], blockhash_slot);
    let sim = trace
        .iter()
        .find(|entry| entry.method == "simulateTransaction")
        .unwrap();
    assert_eq!(sim.params[1]["minContextSlot"], blockhash_slot);
    assert_eq!(
        trace
            .iter()
            .filter(|entry| entry.method == "getMultipleAccounts")
            .count(),
        1
    );
    assert!(
        !trace
            .iter()
            .any(|entry| entry.method == "getSlot" || entry.method == "getBlockTime")
    );
    rpc.assert_single_endpoint(ENDPOINT);

    // Older blockhash response than T is rejected at the compile floor, with
    // zero simulation, signer, send, status or preview effects.
    let older_root = TempRoot::new("t35-t-floor-older");
    let older_rpc = ScriptedRpc::empty(ENDPOINT);
    older_rpc.set_account_lookup(lookup, program_accounts.clone());
    older_rpc.push_http_body(
        "getProgramAccounts",
        200,
        program_accounts_body(&program_accounts, scan_slot),
    );
    older_rpc.push_http_body(
        "getProgramAccounts",
        200,
        program_accounts_body(&program_accounts, review_slot),
    );
    push_simulate_script(
        &older_rpc,
        bundle.planned.plan(),
        &bundle.required,
        review_slot - 1,
        review_slot - 1,
    );
    let (outcome, io, nonce) = run_host(&older_root, &older_rpc, request, None);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("older blockhash report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.simulation().is_none());
    assert_eq!(nonce.calls, 0);
    let methods = older_rpc.methods();
    assert!(!methods.iter().any(|method| matches!(
        method.as_str(),
        "simulateTransaction" | "sendTransaction" | "getSignatureStatuses"
    )));
    let blockhash = older_rpc
        .trace()
        .into_iter()
        .find(|entry| entry.method == "getLatestBlockhash")
        .unwrap();
    assert_eq!(blockhash.params[0]["minContextSlot"], review_slot);
    assert!(older_root.snapshot_files().is_empty());
    older_rpc.assert_single_endpoint(ENDPOINT);
}

fn assert_contract_failure<T: std::fmt::Debug>(result: PositionTaskResult<T>, label: &str) {
    match result {
        PositionTaskResult::Failed(failure) => assert_eq!(
            failure.error(),
            PositionError::Write {
                code: WriteErrorCode::ContractViolation
            },
            "{label}"
        ),
        other => panic!("{label}: expected contract violation, got {other:?}"),
    }
}

#[test]
fn each_formal_adapter_boundary_checks_its_exact_task_descriptor() {
    let request = scope_request(PositionMode::Simulate, Some(OBLIGATION));
    let (exploration, batch_lookup, program_accounts) =
        scope_lookup_pair(10_000_000_000, 10_000_000_000);
    let lamports = BTreeMap::new();
    let bundle = compute_bundle(&batch_lookup, &program_accounts, &request, &lamports);
    let wrong = PreviewStoreTask::descriptor();
    let mut adapter = KlendPlannerAdapter;
    let mut source =
        FixtureKlendSource::new(batch_lookup.clone(), program_accounts.clone(), FIXED_SLOT);
    let mut batch_source = InMemoryBatchSource {
        lookup: batch_lookup.clone(),
        lamports: BTreeMap::new(),
        slot: FIXED_SLOT,
    };
    let read_input = PositionReadInput::new(request.clone(), None).unwrap();
    assert_contract_failure(
        adapter.plan_position_input(wrong, bundle.planning.clone()),
        "plan descriptor",
    );
    assert_contract_failure(
        adapter.describe_prices(wrong, &bundle.request, &bundle.snapshot),
        "describe descriptor",
    );
    assert_contract_failure(
        adapter.decode_scope_prices(wrong, bundle.decode_input.clone().unwrap()),
        "decode descriptor",
    );
    assert_contract_failure(
        adapter.read_position_snapshot(
            wrong,
            &mut source,
            &mut |batch_input| batch_source.read_batch(batch_input),
            read_input.clone(),
            AccountId::new(FIXED_GENESIS_HASH),
            Timestamp::from_millis(FIXED_NOW_MILLIS),
        ),
        "read descriptor",
    );
    match adapter.read_position_snapshot(
        ReadPositionSnapshotTask::descriptor(),
        &mut source,
        &mut |batch_input| batch_source.read_batch(batch_input),
        read_input.clone(),
        AccountId::new(FIXED_GENESIS_HASH),
        Timestamp::from_millis(FIXED_NOW_MILLIS),
    ) {
        PositionTaskResult::Completed(snapshot) => {
            assert_eq!(snapshot.batch().slot(), Slot(FIXED_SLOT));
        }
        PositionTaskResult::Failed(failure) => panic!("read descriptor failed: {failure:?}"),
    }
    assert_contract_failure(
        adapter.describe_post_accounts(
            TaskKind::PreviewStore,
            bundle.planned.plan(),
            &bundle.snapshot,
            bundle.snapshot.selection_review_slot(),
            Slot(FIXED_SLOT),
        ),
        "simulation post descriptor",
    );

    // Correct descriptors succeed through the same formal adapter boundary.
    let work = match adapter.describe_prices(
        DescribeContract::descriptor(),
        &bundle.request,
        &bundle.snapshot,
    ) {
        PositionTaskResult::Completed(work) => work,
        PositionTaskResult::Failed(failure) => panic!("describe failed: {failure:?}"),
    };
    let decode_input = match work {
        PriceDemand::DecodeScopePrices(input) => input,
        PriceDemand::NoExternalDecode => panic!("expected Scope work"),
    };
    let answer = match adapter.decode_scope_prices(DecodeScopeContract::descriptor(), decode_input)
    {
        PositionTaskResult::Completed(answer) => answer,
        PositionTaskResult::Failed(failure) => panic!("decode failed: {failure:?}"),
    };
    assert!(matches!(answer, OracleDecodeAnswer::Decoded(_)));
    let planned = match adapter
        .plan_position_input(PositionPlannerTask::descriptor(), bundle.planning.clone())
    {
        PositionTaskResult::Completed(planned) => planned,
        PositionTaskResult::Failed(failure) => panic!("plan failed: {failure:?}"),
    };
    assert_eq!(planned.usage(), PositionPlanUsage::SimulationOnly);
    match adapter.describe_post_accounts(
        TaskKind::SimulatePositionTransaction,
        bundle.planned.plan(),
        &bundle.snapshot,
        bundle.snapshot.selection_review_slot(),
        Slot(FIXED_SLOT),
    ) {
        PositionTaskResult::Completed((minimum, accounts)) => {
            assert_eq!(minimum, bundle.evidence.minimum_slot());
            assert!(minimum.get() >= FIXED_SLOT);
            assert_eq!(accounts.len(), bundle.required.len());
        }
        PositionTaskResult::Failed(failure) => panic!("post accounts failed: {failure:?}"),
    }

    // Validate descriptor: obtain one real receipt through the Host, then the
    // wrong descriptor is rejected before any evidence comparison.
    let rpc = ScriptedRpc::empty(ENDPOINT);
    rpc.set_account_lookup(exploration, program_accounts);
    rpc.set_batch_lookup(batch_lookup);
    push_simulate_script(
        &rpc,
        bundle.planned.plan(),
        &bundle.required,
        FIXED_SLOT,
        FIXED_SLOT,
    );
    let root = TempRoot::new("t35-descriptor-receipt");
    let (outcome, _io, _nonce) = run_host(&root, &rpc, request, None);
    let receipt = outcome
        .report
        .as_ref()
        .and_then(|report| report.simulation().cloned())
        .expect("simulation receipt");
    assert_contract_failure(
        adapter.validate_simulation(
            TaskKind::PreviewStore,
            bundle.planned.plan(),
            &bundle.snapshot,
            bundle.snapshot.selection_review_slot(),
            Slot(FIXED_SLOT),
            &receipt,
        ),
        "validate descriptor",
    );
}

#[test]
fn scope_decode_failure_converges_to_one_refused_report_with_zero_effects() {
    let request = scope_request(PositionMode::Simulate, Some(OBLIGATION));
    let (exploration, mut batch_lookup, program_accounts) =
        scope_lookup_pair(10_000_000_000, 10_000_000_000);
    // Corrupt the feed discriminator; the batch account is present and the
    // read completes, but the Scope decode task must fail.
    if let Some(Some(feed)) = batch_lookup.get_mut(SCOPE_FEED) {
        feed.data[..8].fill(0);
    }
    let rpc = ScriptedRpc::empty(ENDPOINT);
    rpc.set_account_lookup(exploration, program_accounts);
    rpc.set_batch_lookup(batch_lookup);
    rpc.push_http_json("getGenesisHash", 200, json!(FIXED_GENESIS_HASH));
    let root = TempRoot::new("t35-decode-fail");
    let (outcome, io, nonce) = run_host(&root, &rpc, request, None);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(io.outputs.len(), 1);
    let report = outcome.report.as_ref().expect("decode failure report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert!(report.error().is_some());
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.simulation().is_none());
    assert_eq!(nonce.calls, 0);
    assert!(root.snapshot_files().is_empty());
    assert_eq!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::DecodeScopePrices)
            .count(),
        1
    );
    assert_eq!(
        outcome
            .task_order
            .iter()
            .filter(|kind| **kind == TaskKind::PlanPosition)
            .count(),
        1
    );
    let methods = rpc.methods();
    assert!(!methods.iter().any(|method| matches!(
        method.as_str(),
        "simulateTransaction" | "sendTransaction" | "getSignatureStatuses"
    )));
    rpc.assert_single_endpoint(ENDPOINT);
}

#[test]
fn old_valid_confirmation_replanned_with_scope_is_refused_with_zero_effects() {
    let root = TempRoot::new("t35-scope-old-confirm");
    let key = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), key, SignerMode::Normal);
    let simulate_request = scope_request(PositionMode::Simulate, Some(OBLIGATION));
    let (pyth_lookup, program_accounts) = pyth_lookup(10_000_000_000);
    let lamports = BTreeMap::new();
    let pyth_bundle = compute_bundle(
        &pyth_lookup,
        &program_accounts,
        &simulate_request,
        &lamports,
    );
    let preview_rpc = ScriptedRpc::empty(ENDPOINT);
    preview_rpc.set_account_lookup(pyth_lookup, program_accounts.clone());
    push_simulate_script(
        &preview_rpc,
        pyth_bundle.planned.plan(),
        &pyth_bundle.required,
        FIXED_SLOT,
        FIXED_SLOT,
    );
    let (preview_outcome, _io, _nonce) = run_host(&root, &preview_rpc, simulate_request, None);
    assert_eq!(
        preview_outcome.status,
        HostStatus::Reported,
        "{:?}",
        preview_outcome.errors
    );
    let report = preview_outcome.report.as_ref().expect("preview report");
    assert_eq!(report.status(), PositionStatus::Simulated);
    let digest: ConfirmationDigest = report.confirmation_digest().expect("preview digest");
    let files_before = root.snapshot_files();
    assert!(!files_before.is_empty());

    let (exploration, batch_lookup, program_accounts) =
        scope_lookup_pair(10_000_000_000, 10_000_000_000);
    let execute_rpc = ScriptedRpc::empty(ENDPOINT);
    execute_rpc.set_account_lookup(exploration, program_accounts);
    execute_rpc.set_batch_lookup(batch_lookup);
    execute_rpc.push_http_json("getGenesisHash", 200, json!(FIXED_GENESIS_HASH));
    let execute_request = scope_request(PositionMode::Execute(digest), Some(OBLIGATION));
    let socket = signer.socket_path();
    let (execute_outcome, io, nonce) =
        run_host(&root, &execute_rpc, execute_request, Some(&socket));
    assert_eq!(
        execute_outcome.status,
        HostStatus::Reported,
        "{:?}",
        execute_outcome.errors
    );
    assert_eq!(io.outputs.len(), 1);
    let report = execute_outcome.report.as_ref().expect("execute report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.error(), Some(PositionError::ExecutionDisabled));
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    assert!(report.simulation().is_none());
    assert_eq!(nonce.calls, 0);
    assert_eq!(root.snapshot_files().len(), files_before.len());
    signer.assert_zero_contact();
    assert!(signer.requests().is_empty());
    let methods = execute_rpc.methods();
    assert!(!methods.iter().any(|method| matches!(
        method.as_str(),
        "simulateTransaction" | "sendTransaction" | "getSignatureStatuses" | "getLatestBlockhash"
    )));
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "getMultipleAccounts")
            .count(),
        1
    );
    execute_rpc.assert_single_endpoint(ENDPOINT);
}

#[test]
fn batch_transient_failures_retry_same_endpoint_but_refusals_do_not() {
    let request = scope_request(PositionMode::Simulate, Some(OBLIGATION));
    let (lookup, program_accounts) = pyth_lookup(10_000_000_000);
    let lamports = BTreeMap::new();
    let bundle = compute_bundle(&lookup, &program_accounts, &request, &lamports);
    let root = TempRoot::new("t35-batch-retry");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    rpc.set_account_lookup(lookup.clone(), program_accounts.clone());
    rpc.push_http_body("getMultipleAccounts", 429, "{}");
    push_simulate_script(
        &rpc,
        bundle.planned.plan(),
        &bundle.required,
        FIXED_SLOT,
        FIXED_SLOT,
    );
    let (outcome, _io, _nonce) = run_host(&root, &rpc, request.clone(), None);
    assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
    assert_eq!(
        outcome.report.as_ref().map(|report| report.status()),
        Some(PositionStatus::Simulated)
    );
    let methods = rpc.methods();
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "getMultipleAccounts")
            .count(),
        2
    );
    rpc.assert_single_endpoint(ENDPOINT);

    let refused_root = TempRoot::new("t35-batch-refused");
    let refused_rpc = ScriptedRpc::empty(ENDPOINT);
    refused_rpc.set_account_lookup(lookup, program_accounts);
    refused_rpc.push_http_body("getMultipleAccounts", 400, "{}");
    refused_rpc.push_http_json("getGenesisHash", 200, json!(FIXED_GENESIS_HASH));
    let (outcome, _io, nonce) = run_host(&refused_root, &refused_rpc, request, None);
    assert_eq!(outcome.status, HostStatus::Reported);
    let report = outcome.report.as_ref().expect("refused batch report");
    assert_eq!(report.status(), PositionStatus::Refused);
    assert_eq!(report.submitted(), Some(false));
    assert!(report.simulation().is_none());
    assert_eq!(nonce.calls, 0);
    let methods = refused_rpc.methods();
    assert_eq!(
        methods
            .iter()
            .filter(|method| method.as_str() == "getMultipleAccounts")
            .count(),
        1
    );
    assert!(!methods.iter().any(|method| matches!(
        method.as_str(),
        "simulateTransaction" | "sendTransaction" | "getSignatureStatuses"
    )));
    assert!(refused_root.snapshot_files().is_empty());
    refused_rpc.assert_single_endpoint(ENDPOINT);
}

#[test]
fn production_cli_entry_scope_default_and_simulate_only_exit_zero_without_preview() {
    let (exploration, batch_lookup, program_accounts) =
        scope_lookup_pair(10_000_000_000, 10_000_000_000);
    let request = scope_request(PositionMode::Simulate, Some(OBLIGATION));
    let lamports = BTreeMap::new();
    let bundle = compute_bundle(&batch_lookup, &program_accounts, &request, &lamports);
    for simulate_only in [false, true] {
        let root = TempRoot::new(if simulate_only {
            "t35-cli-scope-simonly"
        } else {
            "t35-cli-scope-default"
        });
        let rpc = ScriptedRpc::empty(ENDPOINT);
        rpc.set_account_lookup(exploration.clone(), program_accounts.clone());
        rpc.set_batch_lookup(batch_lookup.clone());
        push_simulate_script(
            &rpc,
            bundle.planned.plan(),
            &bundle.required,
            FIXED_SLOT,
            FIXED_SLOT,
        );
        let mut argv = vec![
            "deposit-collateral".to_string(),
            "--market".to_string(),
            MARKET.to_string(),
            "--reserve".to_string(),
            TARGET_RESERVE.to_string(),
            "--obligation".to_string(),
            OBLIGATION.to_string(),
            "--wallet".to_string(),
            WALLET.to_string(),
            "--liquidity-base-units".to_string(),
            "1000".to_string(),
            "--rpc-url".to_string(),
            ENDPOINT.to_string(),
            "--json".to_string(),
        ];
        if simulate_only {
            argv.push("--simulate-only".to_string());
        }
        let clock = TestClock::standard();
        let mut io = ScriptedHostIo::new();
        let terminal = run_production_with(
            &argv,
            None,
            None,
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
        assert_eq!(outcome.status, HostStatus::Reported, "{:?}", outcome.errors);
        assert_eq!(hosted_exit_code(&outcome), 0);
        assert_eq!(io.outputs.len(), 1);
        io.assert_no_prompts();
        let report = outcome.report.as_ref().expect("scope cli report");
        assert_eq!(report.status(), PositionStatus::Simulated);
        assert_eq!(report.submitted(), Some(false));
        assert!(report.signature().is_none());
        assert!(report.confirmation_digest().is_none());
        assert!(report.expires_at().is_none());
        assert!(report.warnings().iter().any(|w| w == "SimulationOnly"));
        assert!(root.snapshot_files().is_empty());
        let methods = rpc.methods();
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
        assert!(
            !methods.iter().any(|method| matches!(
                method.as_str(),
                "sendTransaction" | "getSignatureStatuses"
            ))
        );
        rpc.assert_single_endpoint(ENDPOINT);
    }
}

#[test]
fn t46_no_external_decode_and_bare_plan_reject_extension_without_usage_drop() {
    let material = T40Material::load();
    let (request, snapshot) = t40_snapshot(&material, PositionAction::deposit(100).unwrap());
    let work = match KlendDescribePricesTask.describe_prices(&request, &snapshot) {
        PositionTaskResult::Completed(work) => work,
        PositionTaskResult::Failed(failure) => panic!("T46 describe failed: {failure:?}"),
    };
    let decode_input = match work {
        PriceDemand::DecodeScopePrices(input) => input,
        PriceDemand::NoExternalDecode => panic!("extension snapshot must decode Scope prices"),
    };
    let answer = ScopeDecodePricesTask.run(&decode_input);
    let planning = PositionPlanningInput::new(
        request.clone(),
        snapshot.clone(),
        OraclePlanEvidence::DecodeScopePrices(answer),
    )
    .unwrap();
    let mut adapter = KlendPlannerAdapter;
    let planned = match adapter.plan_position_input(PositionPlannerTask::descriptor(), planning) {
        PositionTaskResult::Completed(planned) => planned,
        PositionTaskResult::Failed(failure) => panic!("T46 checked plan failed: {failure:?}"),
    };
    assert_eq!(planned.usage(), PositionPlanUsage::SimulationOnly);

    // NoExternalDecode may keep the old Pyth path executable, but it cannot
    // bypass a stale/Farm extension capability or downgrade the ceiling.
    let no_external = PositionPlanningInput::new(
        request.clone(),
        snapshot.clone(),
        OraclePlanEvidence::NoExternalDecode,
    )
    .unwrap();
    match adapter.plan_position_input(PositionPlannerTask::descriptor(), no_external) {
        PositionTaskResult::Failed(failure) => {
            assert_eq!(failure.error(), PositionError::UnsupportedConfiguration)
        }
        other => panic!("NoExternalDecode bypassed extension capability: {other:?}"),
    }

    // The old bare plan entry drops usage and must explicitly reject restricted
    // input rather than return an executable plan without a ceiling.
    match KlendPlannerTask.plan(&request, &snapshot) {
        Err(error) => assert_eq!(error, PositionError::UnsupportedConfiguration),
        Ok(_) => panic!("bare plan entry accepted restricted extension input"),
    }

    // Fresh non-Scope Pyth input still uses the original executable flow.
    let (pyth_accounts, pyth_programs) = pyth_lookup(10_000_000_000);
    let pyth_request = scope_request(PositionMode::Simulate, Some(OBLIGATION));
    let pyth_bundle = compute_bundle(
        &pyth_accounts,
        &pyth_programs,
        &pyth_request,
        &BTreeMap::new(),
    );
    assert_eq!(
        pyth_bundle.planned.usage(),
        PositionPlanUsage::ExecuteAllowed
    );
}
