//! T23 KLend observed-batch selection and asset-closure acceptance.
//!
//! Counterexamples come first: explicit non-members, multi-workspace
//! obligations, zero->present, occupied PDAs, vanished obligations, missing
//! non-target debts/oracles/mints/vaults/ATAs, unsupported oracle configs,
//! stale prices, missing chain time and out-of-window slots. Positive evidence
//! then proves B-value recomputation, real oracle/chain-time validation, all
//! four operations over one complete batch, and auto-selection/create-new
//! T>=B rescans with at most one same-endpoint full refetch.

#![allow(dead_code)]

#[path = "../src/collateral.rs"]
mod collateral;
#[path = "../src/fixed.rs"]
mod fixed;
#[path = "../src/layout.rs"]
mod layout;
#[path = "../src/position.rs"]
mod position;
#[path = "../src/position_borrow.rs"]
mod position_borrow;
#[path = "../src/position_deposit.rs"]
mod position_deposit;
#[path = "../src/position_repay.rs"]
mod position_repay;
#[path = "../src/position_withdraw.rs"]
mod position_withdraw;
#[path = "../src/rpc.rs"]
mod rpc;

mod position_support;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::str::FromStr;

use kamino_agent_data::contracts::StopReason;
use kamino_agent_data::position::{
    AccountDemand, ObservedAccountEntry, ObservedBatch, PositionAccountSnapshot, PositionAction,
    PositionChainContext, PositionMode, PositionRequest, PositionSnapshot, PositionTaskResult,
    ScanEvidence,
};
use kamino_agent_data::shapes::{
    AccountId, ChainAccount, Network, Scope, Slot, Timestamp, WalletAddress,
};
use position_support::{
    Json, common_fixture, fixture_accounts_by_role, write_pubkey_text, write_u64,
};
use rpc::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};
use solana_pubkey::Pubkey;

use collateral::snapshot::{
    ObservedSelection, ObservedSelectionRequest, ObservedSnapshotReadRequest,
    read_observed_snapshot, verify_observed_selection,
};

const PROGRAM_BYTES: [u8; 32] = [
    4, 178, 172, 177, 18, 88, 204, 227, 104, 44, 65, 139, 168, 114, 255, 61, 249, 17, 2, 113, 47,
    21, 175, 18, 182, 190, 105, 179, 67, 91, 0, 8,
];
const TOKEN_PROGRAM_BYTES: [u8; 32] = [
    6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237,
    95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
];
const ATA_PROGRAM_BYTES: [u8; 32] = [
    140, 151, 37, 143, 78, 36, 137, 241, 187, 61, 16, 41, 20, 142, 13, 131, 11, 90, 19, 153, 218,
    255, 16, 132, 4, 142, 123, 216, 219, 233, 248, 89,
];
const GENESIS_BYTES: [u8; 32] = [
    69, 41, 105, 152, 166, 248, 226, 167, 132, 219, 93, 159, 149, 225, 143, 194, 63, 112, 68, 26,
    16, 57, 68, 104, 1, 8, 152, 121, 176, 140, 126, 240,
];
const PYTH_OWNER_BYTES: [u8; 32] = [
    5, 227, 26, 217, 201, 29, 79, 50, 130, 214, 208, 77, 244, 31, 116, 206, 89, 67, 100, 150, 64,
    193, 133, 208, 121, 92, 255, 0, 0, 0, 0, 0,
];

fn program_text() -> String {
    Pubkey::new_from_array(PROGRAM_BYTES).to_string()
}

fn token_program_text() -> String {
    Pubkey::new_from_array(TOKEN_PROGRAM_BYTES).to_string()
}

fn genesis_id() -> AccountId {
    AccountId::new(Pubkey::new_from_array(GENESIS_BYTES).to_string())
}

fn pyth_owner_text() -> String {
    Pubkey::new_from_array(PYTH_OWNER_BYTES).to_string()
}

fn role_addr(common: &Json, role: &str) -> String {
    common.get("roles").get(role).as_str().to_string()
}

fn account_by_role(common: &Json, role: &str) -> ChainAccount {
    let role_map = fixture_accounts_by_role(common);
    role_map
        .get(role)
        .unwrap_or_else(|| panic!("missing common role account {role}"))
        .clone()
}

fn wallet(common: &Json) -> WalletAddress {
    WalletAddress::parse(role_addr(common, "wallet").as_str()).unwrap()
}

fn market_id(common: &Json) -> AccountId {
    AccountId::new(role_addr(common, "market"))
}

fn obligation_id(common: &Json) -> AccountId {
    AccountId::new(role_addr(common, "obligation"))
}

fn token_program_id() -> Pubkey {
    Pubkey::new_from_array(TOKEN_PROGRAM_BYTES)
}

fn program_id() -> Pubkey {
    Pubkey::new_from_array(PROGRAM_BYTES)
}

fn derive_ata(wallet_text: &str, token_program: &str, mint: &str) -> String {
    let wallet = Pubkey::from_str(wallet_text).unwrap();
    let token = Pubkey::from_str(token_program).unwrap();
    let mint = Pubkey::from_str(mint).unwrap();
    let ata_program = Pubkey::new_from_array(ATA_PROGRAM_BYTES);
    Pubkey::find_program_address(
        &[wallet.as_ref(), token.as_ref(), mint.as_ref()],
        &ata_program,
    )
    .0
    .to_string()
}

fn derive_market_authority(market: &str) -> String {
    Pubkey::find_program_address(
        &[b"lma", Pubkey::from_str(market).unwrap().as_ref()],
        &program_id(),
    )
    .0
    .to_string()
}

fn derive_vanilla_pda(wallet_text: &str, market: &str) -> String {
    let wallet = Pubkey::from_str(wallet_text).unwrap();
    let market = Pubkey::from_str(market).unwrap();
    let default = Pubkey::default();
    Pubkey::find_program_address(
        &[
            &[0u8],
            &[0u8],
            wallet.as_ref(),
            market.as_ref(),
            default.as_ref(),
            default.as_ref(),
        ],
        &program_id(),
    )
    .0
    .to_string()
}

fn derive_user_metadata_pda(wallet_text: &str) -> String {
    Pubkey::find_program_address(
        &[
            b"user_meta",
            Pubkey::from_str(wallet_text).unwrap().as_ref(),
        ],
        &program_id(),
    )
    .0
    .to_string()
}

fn mint_data(mint: &str, decimals: u8, supply: u64) -> Vec<u8> {
    let mut data = vec![0u8; 82];
    write_pubkey_text(&mut data, 0, mint);
    write_u64(&mut data, 36, supply);
    data[44] = decimals;
    data[45] = 1;
    data
}

fn token_data(mint: &str, owner: &str, amount: u64) -> Vec<u8> {
    let mut data = vec![0u8; 165];
    write_pubkey_text(&mut data, 0, mint);
    write_pubkey_text(&mut data, 32, owner);
    write_u64(&mut data, 64, amount);
    data[108] = 1;
    data
}

fn pyth_data(
    price: i64,
    conf: u64,
    exponent: i32,
    publish_time: i64,
    ema_price: i64,
    ema_conf: u64,
    verification: u8,
) -> Vec<u8> {
    let mut data = vec![0u8; 133];
    data[..8].copy_from_slice(&layout::PYTH_PRICE_UPDATE_V2_DISCRIMINATOR);
    data[40] = verification;
    for byte in &mut data[41..73] {
        *byte = 7;
    }
    data[73..81].copy_from_slice(&price.to_le_bytes());
    data[81..89].copy_from_slice(&conf.to_le_bytes());
    data[89..93].copy_from_slice(&exponent.to_le_bytes());
    data[93..101].copy_from_slice(&publish_time.to_le_bytes());
    data[101..109].copy_from_slice(&publish_time.to_le_bytes());
    data[109..117].copy_from_slice(&ema_price.to_le_bytes());
    data[117..125].copy_from_slice(&ema_conf.to_le_bytes());
    data
}

fn chain_account(address: &str, owner: &str, data: Vec<u8>, slot: Slot) -> ChainAccount {
    ChainAccount {
        address: AccountId::new(address.to_string()),
        owner: AccountId::new(owner.to_string()),
        data,
        slot: Some(slot),
    }
}

fn fixture_timestamp(common: &Json) -> u64 {
    common.get("unix_timestamp").as_u64()
}

fn fixture_slot(common: &Json) -> Slot {
    Slot(common.get("slot").as_u64())
}

/// Build the complete fixture account set plus every reference derived from the
/// reserves: liquidity/collateral mints, supply/fee/collateral vaults and the
/// real Pyth receiver oracle payload.
fn base_accounts(common: &Json) -> BTreeMap<String, ChainAccount> {
    let slot = fixture_slot(common);
    let timestamp = fixture_timestamp(common) as i64;
    let market_authority = derive_market_authority(&role_addr(common, "market"));
    let mut accounts: BTreeMap<String, ChainAccount> = fixture_accounts_by_role(common)
        .into_values()
        .map(|mut account| {
            account.slot = Some(slot);
            (account.address.as_str().to_string(), account)
        })
        .collect();
    let reserves: Vec<(String, layout::DecodedReserve)> = accounts
        .values()
        .filter_map(|account| {
            if account.owner.as_str() != program_text() {
                return None;
            }
            layout::decode_reserve(&account.data)
                .ok()
                .map(|reserve| (account.address.as_str().to_string(), reserve))
        })
        .collect();
    for (_address, reserve) in reserves {
        let token_program = reserve
            .token_program
            .clone()
            .unwrap_or_else(token_program_text);
        accounts.entry(reserve.mint.clone()).or_insert_with(|| {
            chain_account(
                &reserve.mint,
                &token_program,
                mint_data(&reserve.mint, reserve.mint_decimals, 1_000_000_000_000),
                slot,
            )
        });
        accounts
            .entry(reserve.supply_vault.clone())
            .or_insert_with(|| {
                chain_account(
                    &reserve.supply_vault,
                    &token_program,
                    token_data(&reserve.mint, &market_authority, 0),
                    slot,
                )
            });
        accounts
            .entry(reserve.fee_vault.clone())
            .or_insert_with(|| {
                chain_account(
                    &reserve.fee_vault,
                    &token_program,
                    token_data(&reserve.mint, &market_authority, 0),
                    slot,
                )
            });
        if let Some(collateral_mint) = reserve.collateral_mint.as_deref() {
            accounts
                .entry(collateral_mint.to_string())
                .or_insert_with(|| {
                    chain_account(
                        collateral_mint,
                        &token_program,
                        mint_data(
                            collateral_mint,
                            6,
                            reserve.collateral_mint_total_supply.max(1),
                        ),
                        slot,
                    )
                });
        }
        if let Some(collateral_supply) = reserve.collateral_supply_vault.as_deref() {
            accounts
                .entry(collateral_supply.to_string())
                .or_insert_with(|| {
                    chain_account(
                        collateral_supply,
                        &token_program,
                        token_data(
                            reserve.collateral_mint.as_deref().unwrap_or(""),
                            &market_authority,
                            0,
                        ),
                        slot,
                    )
                });
        }
        if let Some(oracle) = reserve.pyth_oracle.as_deref() {
            accounts.entry(oracle.to_string()).or_insert_with(|| {
                chain_account(
                    oracle,
                    &pyth_owner_text(),
                    pyth_data(1, 0, 0, timestamp, 1, 0, 1),
                    slot,
                )
            });
        }
    }
    accounts
}

fn add_wallet_ata(
    accounts: &mut BTreeMap<String, ChainAccount>,
    common: &Json,
    reserve_address: &str,
    amount: u64,
) -> String {
    let reserve_account = accounts
        .get(reserve_address)
        .unwrap_or_else(|| panic!("missing reserve {reserve_address}"));
    let reserve = layout::decode_reserve(&reserve_account.data).unwrap();
    let token_program = reserve
        .token_program
        .clone()
        .unwrap_or_else(token_program_text);
    let ata = derive_ata(&role_addr(common, "wallet"), &token_program, &reserve.mint);
    accounts.insert(
        ata.clone(),
        chain_account(
            &ata,
            &token_program,
            token_data(&reserve.mint, &role_addr(common, "wallet"), amount),
            fixture_slot(common),
        ),
    );
    ata
}

struct SnapshotSpec {
    scan_slot: Slot,
    floor_slot: Slot,
    batch_slot: Slot,
    scan_members: Vec<String>,
    snapshot_obligation: Option<String>,
    absent: Vec<String>,
    block_time: Option<Timestamp>,
    observed_at: Timestamp,
}

impl SnapshotSpec {
    fn full(common: &Json) -> Self {
        let b = fixture_slot(common);
        let timestamp = fixture_timestamp(common);
        Self {
            scan_slot: Slot(b.0 - 2),
            floor_slot: Slot(b.0 - 1),
            batch_slot: b,
            scan_members: vec![role_addr(common, "obligation")],
            snapshot_obligation: Some(role_addr(common, "obligation")),
            absent: Vec::new(),
            block_time: Some(Timestamp::from_millis((timestamp * 1000) as i64)),
            observed_at: Timestamp::from_millis(((timestamp + 999_999) * 1000) as i64),
        }
    }
}

fn build_snapshot(
    common: &Json,
    accounts: &BTreeMap<String, ChainAccount>,
    spec: &SnapshotSpec,
    target_reserve: &str,
) -> PositionSnapshot {
    let mut present: Vec<PositionAccountSnapshot> = accounts
        .values()
        .map(|account| {
            PositionAccountSnapshot::new(
                account.address.clone(),
                account.owner.clone(),
                0,
                account.data.clone(),
            )
            .unwrap()
        })
        .collect();
    present.sort_by(|a, b| a.address().as_str().cmp(b.address().as_str()));
    let mut entries = Vec::new();
    let mut addresses = Vec::new();
    for account in &present {
        addresses.push(account.address().clone());
        entries.push(ObservedAccountEntry::present(account.clone()).unwrap());
    }
    let mut absent = BTreeSet::new();
    for address in &spec.absent {
        if accounts.contains_key(address) {
            continue;
        }
        if absent.insert(address.clone()) {
            let id = AccountId::new(address.clone());
            addresses.push(id.clone());
            entries.push(ObservedAccountEntry::absent(id).unwrap());
        }
    }
    let scan_members: Vec<AccountId> = spec
        .scan_members
        .iter()
        .map(|address| AccountId::new(address.clone()))
        .collect();
    let scan = ScanEvidence::new(
        AccountId::new(program_text()),
        spec.scan_slot,
        vec![spec.scan_slot],
        scan_members,
        Vec::new(),
        true,
        true,
    )
    .unwrap();
    let demand = AccountDemand::new(Some(spec.floor_slot), addresses).unwrap();
    let batch = ObservedBatch::new(
        demand,
        spec.scan_slot,
        None,
        spec.batch_slot,
        spec.floor_slot,
        entries,
    )
    .unwrap();
    let chain = PositionChainContext::new(
        Network::MainnetBeta,
        genesis_id(),
        spec.batch_slot,
        None,
        spec.block_time,
        spec.observed_at,
    )
    .unwrap();
    let snapshot_obligation = spec
        .snapshot_obligation
        .as_ref()
        .map(|address| AccountId::new(address.clone()));
    PositionSnapshot::with_observed(
        Scope::new("t23-observed", Network::MainnetBeta),
        chain,
        scan,
        batch,
        wallet(common),
        market_id(common),
        snapshot_obligation,
        AccountId::new(target_reserve.to_string()),
    )
    .unwrap()
}

fn request(
    common: &Json,
    obligation: Option<&str>,
    reserve: &str,
    action: PositionAction,
) -> PositionRequest {
    PositionRequest::new(
        Scope::new("t23-observed", Network::MainnetBeta),
        Some(wallet(common)),
        market_id(common),
        obligation.map(|address| AccountId::new(address.to_string())),
        AccountId::new(reserve.to_string()),
        action,
        PositionMode::Simulate,
    )
    .unwrap()
}

fn plan_error(request: &PositionRequest, snapshot: &PositionSnapshot) -> String {
    position::PositionPlannerTask
        .plan(request, snapshot)
        .expect_err("expected rejection")
        .code()
        .to_string()
}

fn target_reserve_for(
    common: &Json,
    reserve: &str,
    accounts: &mut BTreeMap<String, ChainAccount>,
) -> String {
    add_wallet_ata(accounts, common, reserve, 10_000_000_000);
    reserve.to_string()
}

// ------------------------------ counterexamples ------------------------------

#[test]
fn t23_rejects_explicit_non_member_and_multiple_obligations_before_accepting() {
    let common = common_fixture();
    let target = role_addr(&common, "target_reserve");
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);

    // Explicit obligation not present in the complete scan member evidence.
    let mut non_member = SnapshotSpec::full(&common);
    non_member.scan_members = Vec::new();
    non_member.snapshot_obligation = None;
    let snapshot = build_snapshot(&common, &accounts, &non_member, &target);
    let req = request(
        &common,
        Some(&role_addr(&common, "obligation")),
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    assert_eq!(plan_error(&req, &snapshot), "SnapshotIncomplete");

    // Two scan members with no explicit selection must be refused, never
    // silently pick one.
    let second = Pubkey::new_from_array([0x42; 32]).to_string();
    let obligation = account_by_role(&common, "obligation");
    accounts.insert(
        second.clone(),
        chain_account(
            &second,
            &program_text(),
            obligation.data.clone(),
            fixture_slot(&common),
        ),
    );
    let mut multiple = SnapshotSpec::full(&common);
    multiple.scan_members = vec![role_addr(&common, "obligation"), second];
    let snapshot = build_snapshot(&common, &accounts, &multiple, &target);
    let req = request(
        &common,
        None,
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    assert_eq!(plan_error(&req, &snapshot), "MultipleObligationsInMarket");
}

#[test]
fn t23_rejects_zero_to_present_and_occupied_pda_on_create() {
    let common = common_fixture();
    let target = role_addr(&common, "target_reserve");
    let wallet_text = role_addr(&common, "wallet");
    let market_text = role_addr(&common, "market");
    let pda = derive_vanilla_pda(&wallet_text, &market_text);
    let metadata = derive_user_metadata_pda(&wallet_text);

    // Zero scan members, but an obligation with the wallet/market appears in
    // the final batch: never adopt it into a create plan.
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);
    let mut zero_to_present = SnapshotSpec::full(&common);
    zero_to_present.scan_members = Vec::new();
    zero_to_present.snapshot_obligation = None;
    zero_to_present.absent = vec![pda.clone(), metadata.clone()];
    let snapshot = build_snapshot(&common, &accounts, &zero_to_present, &target);
    let req = request(
        &common,
        None,
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    assert_eq!(plan_error(&req, &snapshot), "SnapshotIncomplete");

    // Occupied Vanilla obligation PDA must reject instead of creating.
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);
    accounts.remove(&role_addr(&common, "obligation"));
    accounts.insert(
        pda.clone(),
        chain_account(&pda, &program_text(), vec![0u8; 8], fixture_slot(&common)),
    );
    let mut occupied = SnapshotSpec::full(&common);
    occupied.scan_members = Vec::new();
    occupied.snapshot_obligation = None;
    occupied.absent = vec![metadata.clone()];
    let snapshot = build_snapshot(&common, &accounts, &occupied, &target);
    let req = request(
        &common,
        None,
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    assert_eq!(plan_error(&req, &snapshot), "ObligationPdaOccupied");
}

#[test]
fn t23_rejects_vanished_obligation_and_missing_non_target_debt() {
    let common = common_fixture();
    let target = role_addr(&common, "target_reserve");
    let obligation = role_addr(&common, "obligation");
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);

    // The scan selected this obligation, but the final batch proves it absent.
    let mut vanished_spec = SnapshotSpec::full(&common);
    vanished_spec.snapshot_obligation = None;
    let mut vanished_accounts = accounts.clone();
    vanished_accounts.remove(&obligation);
    let snapshot = build_snapshot(&common, &vanished_accounts, &vanished_spec, &target);
    let req = request(
        &common,
        None,
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    assert_eq!(plan_error(&req, &snapshot), "SnapshotIncomplete");
    let req = request(
        &common,
        Some(&obligation),
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    assert_eq!(plan_error(&req, &snapshot), "SnapshotIncomplete");

    // Remove a non-target borrow reserve referenced by the obligation: the
    // closure must see the missing debt reference and refuse.
    let borrow_reserves = common.get("roles").get("borrow_reserves").as_arr();
    let missing_reserve = borrow_reserves[0].as_str().to_string();
    let mut missing_accounts = accounts.clone();
    missing_accounts.remove(&missing_reserve);
    let spec = SnapshotSpec::full(&common);
    let snapshot = build_snapshot(&common, &missing_accounts, &spec, &target);
    let req = request(
        &common,
        Some(&obligation),
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    assert_eq!(plan_error(&req, &snapshot), "SnapshotIncomplete");
}

#[test]
fn t23_rejects_missing_oracle_mint_vault_unsupported_configuration_and_bad_ata() {
    let common = common_fixture();
    let target = role_addr(&common, "target_reserve");
    let obligation = role_addr(&common, "obligation");
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);
    let spec = SnapshotSpec::full(&common);
    let req = request(
        &common,
        Some(&obligation),
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );

    // Missing real oracle account.
    let oracle = role_addr(&common, "oracle");
    let mut missing_oracle = accounts.clone();
    missing_oracle.remove(&oracle);
    let snapshot = build_snapshot(&common, &missing_oracle, &spec, &target);
    assert_eq!(plan_error(&req, &snapshot), "SnapshotIncomplete");

    // Missing mint, supply vault and collateral mint references.
    let reserve_account = accounts.get(&target).unwrap().clone();
    let reserve = layout::decode_reserve(&reserve_account.data).unwrap();
    for missing in [
        reserve.mint.clone(),
        reserve.supply_vault.clone(),
        reserve.fee_vault.clone(),
        reserve.collateral_mint.clone().unwrap(),
        reserve.collateral_supply_vault.clone().unwrap(),
    ] {
        let mut missing_reference = accounts.clone();
        missing_reference.remove(&missing);
        let snapshot = build_snapshot(&common, &missing_reference, &spec, &target);
        assert_eq!(plan_error(&req, &snapshot), "SnapshotIncomplete");
    }

    // Unsupported switchboard oracle configuration.
    let mut switchboard = accounts.clone();
    write_pubkey_text(
        &mut switchboard.get_mut(&target).unwrap().data,
        5160,
        &oracle,
    );
    let snapshot = build_snapshot(&common, &switchboard, &spec, &target);
    assert_eq!(plan_error(&req, &snapshot), "UnsupportedConfiguration");

    // A wallet ATA at the derived address with the wrong mint is rejected.
    let wallet_text = role_addr(&common, "wallet");
    let token_program_text = token_program_text();
    let ata = derive_ata(
        &wallet_text,
        reserve
            .token_program
            .as_deref()
            .unwrap_or(token_program_text.as_str()),
        &reserve.mint,
    );
    let mut bad_ata = accounts.clone();
    bad_ata.insert(
        ata.clone(),
        chain_account(
            &ata,
            &token_program_text,
            token_data(&role_addr(&common, "market"), &wallet_text, 1_000),
            fixture_slot(&common),
        ),
    );
    let snapshot = build_snapshot(&common, &bad_ata, &spec, &target);
    assert!(position::PositionPlannerTask.plan(&req, &snapshot).is_err());
}

#[test]
fn t23_rejects_stale_price_missing_chain_time_and_out_of_window_slots() {
    let common = common_fixture();
    let target = role_addr(&common, "target_reserve");
    let obligation = role_addr(&common, "obligation");
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);
    let req = request(
        &common,
        Some(&obligation),
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    let timestamp = fixture_timestamp(&common) as i64;

    // Fresh local observed_at must never refresh an old on-chain oracle time.
    let oracle = role_addr(&common, "oracle");
    let mut stale = accounts.clone();
    stale.insert(
        oracle.clone(),
        chain_account(
            &oracle,
            &pyth_owner_text(),
            pyth_data(1, 0, 0, timestamp - 1_000, 1, 0, 1),
            fixture_slot(&common),
        ),
    );
    let mut spec = SnapshotSpec::full(&common);
    spec.observed_at = Timestamp::from_millis(((timestamp + 10_000_000) * 1000) as i64);
    let snapshot = build_snapshot(&common, &stale, &spec, &target);
    assert_eq!(plan_error(&req, &snapshot), "PriceInvalid");

    // Missing chain block time is incomplete even when observed_at is fresh.
    let mut no_time = SnapshotSpec::full(&common);
    no_time.block_time = None;
    no_time.observed_at = Timestamp::from_millis((timestamp * 1000) as i64);
    let snapshot = build_snapshot(&common, &accounts, &no_time, &target);
    assert_eq!(plan_error(&req, &snapshot), "SnapshotIncomplete");

    // Real S/F/B spread over more than 32 slots is incomplete.
    let mut over = SnapshotSpec::full(&common);
    over.scan_slot = Slot(100);
    over.floor_slot = Slot(101);
    over.batch_slot = Slot(200);
    let snapshot = build_snapshot(&common, &accounts, &over, &target);
    assert_eq!(plan_error(&req, &snapshot), "SnapshotIncomplete");
}

#[test]
fn t23_rejects_reserve_or_oracle_reference_swap_at_batch_b() {
    let common = common_fixture();
    let target = role_addr(&common, "target_reserve");
    let obligation = role_addr(&common, "obligation");
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);
    let spec = SnapshotSpec::full(&common);
    let req = request(
        &common,
        Some(&obligation),
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );

    // Obligation's deposit reserve pointer changes to an address not present in
    // the final batch.
    let swapped_reserve = Pubkey::new_from_array([0x77; 32]).to_string();
    let mut reserve_swap = accounts.clone();
    write_pubkey_text(
        &mut reserve_swap.get_mut(&obligation).unwrap().data,
        96,
        &swapped_reserve,
    );
    let snapshot = build_snapshot(&common, &reserve_swap, &spec, &target);
    assert_eq!(plan_error(&req, &snapshot), "SnapshotIncomplete");

    // Reserve's Pyth oracle pointer changes to an address not present in B.
    let swapped_oracle = Pubkey::new_from_array([0x78; 32]).to_string();
    let mut oracle_swap = accounts.clone();
    write_pubkey_text(
        &mut oracle_swap.get_mut(&target).unwrap().data,
        5224,
        &swapped_oracle,
    );
    let snapshot = build_snapshot(&common, &oracle_swap, &spec, &target);
    assert_eq!(plan_error(&req, &snapshot), "SnapshotIncomplete");
}

// ------------------------------ positive evidence ------------------------------

#[test]
fn t23_uses_batch_b_values_and_real_chain_oracle_price() {
    let common = common_fixture();
    let target = role_addr(&common, "target_reserve");
    let obligation = role_addr(&common, "obligation");
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);
    let spec = SnapshotSpec::full(&common);
    let req = request(
        &common,
        Some(&obligation),
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );

    // Same addresses and scan evidence; change only amounts inside B.
    let mut changed = accounts.clone();
    {
        let data = &mut changed.get_mut(&target).unwrap().data;
        write_u64(data, 224, 500_000_000_000);
    }
    let snapshot = build_snapshot(&common, &changed, &spec, &target);
    let plan = position::PositionPlannerTask.plan(&req, &snapshot).unwrap();
    let reserve = layout::decode_reserve(&changed.get(&target).unwrap().data).unwrap();
    let liquidity_sf = fixed::liquidity_sf(
        reserve.total_available_amount,
        reserve.borrowed_amount_sf,
        reserve.accumulated_protocol_fees_sf,
        reserve.accumulated_referrer_fees_sf,
        reserve.pending_referrer_fees_sf,
    )
    .unwrap();
    let expected_minted = fixed::liquidity_to_collateral_atoms(
        1_000,
        liquidity_sf,
        reserve.collateral_mint_total_supply,
    )
    .unwrap();
    let quote = match plan.quote() {
        kamino_agent_data::position::PositionQuote::Deposit(quote) => quote,
        other => panic!("unexpected quote {other:?}"),
    };
    assert_eq!(quote.minted_collateral(), expected_minted);
    assert_ne!(quote.minted_collateral(), 1_000);

    // The oracle account payload (price 2) wins over the reserve's stored
    // market price; risk values use the real refreshed oracle price.
    let oracle = role_addr(&common, "oracle");
    let mut repriced = accounts.clone();
    let oracle_account = repriced.get_mut(&oracle).unwrap();
    oracle_account.data = pyth_data(2, 0, 0, fixture_timestamp(&common) as i64, 2, 0, 1);
    let snapshot = build_snapshot(&common, &repriced, &spec, &target);
    let plan = position::PositionPlannerTask.plan(&req, &snapshot).unwrap();
    assert_eq!(plan.risk().before().total_deposit_value().as_str(), "12000");
}

#[test]
fn t23_plans_all_four_actions_from_one_complete_same_batch() {
    let common = common_fixture();
    let obligation = role_addr(&common, "obligation");
    let timestamp = fixture_timestamp(&common);
    let target_reserve = role_addr(&common, "target_reserve");
    let deposit_reserve = common.get("roles").get("deposit_reserves").as_arr()[0]
        .as_str()
        .to_string();
    let borrow_reserve = common.get("roles").get("borrow_reserves").as_arr()[1]
        .as_str()
        .to_string();
    let cases: Vec<(String, PositionAction)> = vec![
        (
            target_reserve.clone(),
            PositionAction::deposit(1_000).unwrap(),
        ),
        (
            deposit_reserve,
            PositionAction::withdraw_collateral(1_000_000_000).unwrap(),
        ),
        (borrow_reserve, PositionAction::repay(40).unwrap()),
        (target_reserve, PositionAction::borrow(100_000_000).unwrap()),
    ];
    let _ = timestamp;
    for (target, action) in cases {
        let mut accounts = base_accounts(&common);
        // withdraw and borrow exercise explicit destination-ATA creation.
        let target = target.as_str();
        let needs_source = matches!(
            action,
            PositionAction::Deposit(_) | PositionAction::Repay(_)
        );
        if needs_source {
            target_reserve_for(&common, target, &mut accounts);
        }
        if matches!(action, PositionAction::Borrow(_)) {
            write_u64(
                &mut accounts.get_mut(target).unwrap().data,
                5504,
                1_000_000_000_000,
            );
        }
        let mut spec = SnapshotSpec::full(&common);
        if !needs_source {
            let reserve_account = accounts.get(target).unwrap();
            let reserve = layout::decode_reserve(&reserve_account.data).unwrap();
            let token_program = reserve
                .token_program
                .clone()
                .unwrap_or_else(token_program_text);
            let ata = derive_ata(&role_addr(&common, "wallet"), &token_program, &reserve.mint);
            spec.absent.push(ata);
        }
        let snapshot = build_snapshot(&common, &accounts, &spec, target);
        let req = request(&common, Some(&obligation), target, action);
        let plan = position::PositionPlannerTask
            .plan(&req, &snapshot)
            .unwrap_or_else(|error| panic!("action {action:?} rejected: {error}"));
        assert!(
            plan.instructions().len() >= 3,
            "complete refresh prefix plus main instruction"
        );
    }
}

// --------------------------- source reader / rescan ---------------------------

struct ScriptedObservedSource {
    accounts: BTreeMap<String, ChainAccount>,
    scans: VecDeque<ScanPage>,
    default_slot: Slot,
    scan_calls: usize,
    get_calls: usize,
}

impl ScriptedObservedSource {
    fn new(
        accounts: BTreeMap<String, ChainAccount>,
        scans: impl IntoIterator<Item = ScanPage>,
        default_slot: Slot,
    ) -> Self {
        Self {
            accounts,
            scans: scans.into_iter().collect(),
            default_slot,
            scan_calls: 0,
            get_calls: 0,
        }
    }
}

impl KlendAccountSource for ScriptedObservedSource {
    fn scan_program_accounts(&mut self, _query: &AccountScanQuery) -> ScanPage {
        self.scan_calls += 1;
        self.scans.pop_front().unwrap_or(ScanPage::Failed {
            reason: StopReason::SourceFailed,
            context_slot: None,
        })
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        self.get_calls += 1;
        match self.accounts.get(address.as_str()) {
            Some(account) => AccountResponse::Found(account.clone()),
            None => AccountResponse::NotFound {
                context_slot: Some(self.default_slot),
            },
        }
    }
}

fn scan_page(slot: Slot, accounts: Vec<ChainAccount>) -> ScanPage {
    ScanPage::Page {
        accounts,
        next_cursor: None,
        context_slot: Some(slot),
    }
}

fn source_read_request(
    common: &Json,
    target: &str,
    allow_create: bool,
) -> ObservedSnapshotReadRequest {
    let timestamp = fixture_timestamp(common) as i64;
    ObservedSnapshotReadRequest {
        scope: Scope::new("t23-observed", Network::MainnetBeta),
        genesis_hash: genesis_id(),
        wallet: wallet(common),
        market: market_id(common),
        requested_obligation: None,
        target_reserve: AccountId::new(target.to_string()),
        allow_create_new: allow_create,
        target_requires_referrer_state: false,
        caller_floor: None,
        block_time: Some(Timestamp::from_millis((timestamp * 1000) as i64)),
        observed_at: Timestamp::from_millis(((timestamp + 10) * 1000) as i64),
    }
}

#[test]
fn t23_auto_selection_rescans_at_t_at_least_b_and_accepts_existing() {
    let common = common_fixture();
    let target = role_addr(&common, "target_reserve");
    let obligation = account_by_role(&common, "obligation");
    let obligation_addr = role_addr(&common, "obligation");
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);
    let b = fixture_slot(&common);
    let s = Slot(b.0 - 2);
    let t = Slot(b.0 + 1);
    let mut source = ScriptedObservedSource::new(
        accounts,
        [
            scan_page(s, vec![obligation.clone()]),
            scan_page(t, vec![obligation.clone()]),
        ],
        b,
    );
    let request = source_read_request(&common, &target, true);
    let snapshot = read_observed_snapshot(&mut source, &request).unwrap();
    assert_eq!(source.scan_calls, 2);
    let selection = verify_observed_selection(&ObservedSelectionRequest {
        snapshot: &snapshot,
        wallet: &wallet(&common),
        market: &market_id(&common),
        requested_obligation: None,
        target_reserve: &AccountId::new(target.clone()),
        target_requires_referrer_state: false,
        allow_create_new: true,
    })
    .unwrap();
    match selection {
        ObservedSelection::Existing(observed) => {
            assert_eq!(
                observed.position.obligation_address.as_str(),
                obligation_addr
            );
            assert_eq!(observed.batch_slot, b);
        }
        ObservedSelection::CreateNew(_) => panic!("expected existing selection"),
    }
}

#[test]
fn t23_selection_change_or_out_of_window_rescan_refetches_exactly_once() {
    let common = common_fixture();
    let target = role_addr(&common, "target_reserve");
    let obligation = account_by_role(&common, "obligation");
    let obligation_addr = role_addr(&common, "obligation");
    let second = Pubkey::new_from_array([0x55; 32]).to_string();
    let second_account = chain_account(
        &second,
        &program_text(),
        obligation.data.clone(),
        fixture_slot(&common),
    );
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);
    let b = fixture_slot(&common);
    let s = Slot(b.0 - 2);
    let t = Slot(b.0 + 1);

    // First rescan sees a second obligation (selection changed) -> one retry;
    // second round is stable and succeeds.
    let mut source = ScriptedObservedSource::new(
        accounts.clone(),
        [
            scan_page(s, vec![obligation.clone()]),
            scan_page(t, vec![obligation.clone(), second_account.clone()]),
            scan_page(s, vec![obligation.clone()]),
            scan_page(t, vec![obligation.clone()]),
        ],
        b,
    );
    let request = source_read_request(&common, &target, true);
    let snapshot = read_observed_snapshot(&mut source, &request).unwrap();
    assert_eq!(source.scan_calls, 4);
    let selection = verify_observed_selection(&ObservedSelectionRequest {
        snapshot: &snapshot,
        wallet: &wallet(&common),
        market: &market_id(&common),
        requested_obligation: None,
        target_reserve: &AccountId::new(target.clone()),
        target_requires_referrer_state: false,
        allow_create_new: true,
    })
    .unwrap();
    assert!(matches!(selection, ObservedSelection::Existing(_)));

    // Persistent change fails after exactly one full refetch (two rounds).
    let mut persistent = ScriptedObservedSource::new(
        accounts.clone(),
        [
            scan_page(s, vec![obligation.clone()]),
            scan_page(t, vec![obligation.clone(), second_account.clone()]),
            scan_page(s, vec![obligation.clone()]),
            scan_page(t, vec![obligation.clone(), second_account.clone()]),
        ],
        b,
    );
    let error = read_observed_snapshot(&mut persistent, &request).unwrap_err();
    assert_eq!(persistent.scan_calls, 4);
    assert_eq!(error.code(), "MultipleObligationsInMarket");
    let _ = obligation_addr;

    // Rescan beyond the 32-slot window retries once and then stays incomplete.
    let far = Slot(s.0 + 33);
    let mut out_of_window = ScriptedObservedSource::new(
        accounts,
        [
            scan_page(s, vec![obligation.clone()]),
            scan_page(far, vec![obligation.clone()]),
            scan_page(s, vec![obligation.clone()]),
            scan_page(far, vec![obligation.clone()]),
        ],
        b,
    );
    let error = read_observed_snapshot(&mut out_of_window, &request).unwrap_err();
    assert_eq!(out_of_window.scan_calls, 4);
    assert_eq!(error.code(), "SnapshotIncomplete");
}

#[test]
fn t23_create_new_is_rescanned_at_t_at_least_b() {
    let common = common_fixture();
    let target = role_addr(&common, "target_reserve");
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);
    accounts.remove(&role_addr(&common, "obligation"));
    let b = fixture_slot(&common);
    let s = Slot(b.0 - 2);
    let t = Slot(b.0 + 2);
    let mut source = ScriptedObservedSource::new(
        accounts,
        [scan_page(s, Vec::new()), scan_page(t, Vec::new())],
        b,
    );
    let request = source_read_request(&common, &target, true);
    let snapshot = read_observed_snapshot(&mut source, &request).unwrap();
    assert_eq!(source.scan_calls, 2);
    let selection = verify_observed_selection(&ObservedSelectionRequest {
        snapshot: &snapshot,
        wallet: &wallet(&common),
        market: &market_id(&common),
        requested_obligation: None,
        target_reserve: &AccountId::new(target.clone()),
        target_requires_referrer_state: false,
        allow_create_new: true,
    })
    .unwrap();
    match selection {
        ObservedSelection::CreateNew(created) => {
            assert!(created.create_user_metadata);
            assert_eq!(
                created.obligation_address.as_str(),
                derive_vanilla_pda(&role_addr(&common, "wallet"), &role_addr(&common, "market"))
            );
        }
        ObservedSelection::Existing(_) => panic!("expected create-new selection"),
    }
}

#[test]
fn t23_result_type_roundtrips_fixed_failure() {
    let failed: PositionTaskResult<u8> = PositionTaskResult::from_result(Err(
        kamino_agent_data::position::PositionError::SnapshotIncomplete,
    ));
    let failure = failed.failure().unwrap();
    assert_eq!(failure.code(), "SnapshotIncomplete");
}
