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
#[allow(clippy::duplicate_mod)]
#[path = "../src/observed.rs"]
mod observed;
#[path = "../src/position.rs"]
mod position;
#[path = "../src/position_borrow.rs"]
mod position_borrow;
#[path = "../src/position_deposit.rs"]
mod position_deposit;
#[path = "../src/position_oracle.rs"]
mod position_oracle;
#[path = "../src/position_repay.rs"]
mod position_repay;
#[path = "../src/position_scope_policy.rs"]
mod position_scope_policy;
#[path = "../src/position_withdraw.rs"]
mod position_withdraw;
#[path = "../src/rpc.rs"]
mod rpc;

mod position_support;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::str::FromStr;

use base64::Engine as _;
use position_support::{
    Json, common_fixture, fixture_accounts_by_role, load_json, write_pubkey_text, write_u64,
};
use rpc::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};
use solana_pubkey::Pubkey;
use uniclaviger_data::contracts::StopReason;
use uniclaviger_data::oracle::{
    OracleDecodeAnswer, OracleDecodeFailure, OracleDecodeFailureReason, OracleDecodeInput,
    OracleFacts, OracleFeedView, OraclePlanEvidence, OraclePriceFact, OraclePriceIndex,
    PriceDemand,
};
use uniclaviger_data::position::{
    AccountDemand, ObservedAccountEntry, ObservedBatch, PlannedPosition, PositionAccountSnapshot,
    PositionAction, PositionBatchInput, PositionChainContext, PositionError, PositionFailure,
    PositionMode, PositionPlanUsage, PositionPlanningInput, PositionReadInput, PositionRequest,
    PositionSnapshot, PositionTaskResult, ScanEvidence,
};
use uniclaviger_data::shapes::{
    AccountId, ChainAccount, Network, Scope, Slot, Timestamp, WalletAddress,
};

use collateral::snapshot::{
    ObservedSelection, ObservedSelectionRequest, ObservedSnapshotReadRequest, SnapshotReadSession,
    SnapshotReadStep, snapshot_read_request, verify_observed_selection,
    verify_observed_selection_with_side,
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

fn mint_data(_mint: &str, decimals: u8, supply: u64) -> Vec<u8> {
    // Real standard SPL Mint base layout: COption mint_authority tag 0 at
    // 0..4, authority bytes 4..36, supply 36..44, decimals 44,
    // is_initialized 45, COption freeze_authority tag 0 at 46..50, authority
    // bytes 50..82. The mint identity is the account address, not its bytes.
    let mut data = vec![0u8; 82];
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
    executable: BTreeSet<String>,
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
            executable: BTreeSet::new(),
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
            PositionAccountSnapshot::with_executable(
                account.address.clone(),
                account.owner.clone(),
                0,
                spec.executable.contains(account.address.as_str()),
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
fn t39_real_spl_mint_layout_accepts_t29_bytes_and_rejects_malformed_mints() {
    const T29_USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
    const T29_CBBTC_MINT: &str = "cbbtcf3aa214zXHbiAZQwf4122FBYbraNdFqgw4iMij";

    let common = common_fixture();
    let slot = fixture_slot(&common);
    let token_program = token_program_id();
    let token_owner = token_program_text();
    let usdc_key = Pubkey::from_str(T29_USDC_MINT).unwrap();
    let cbbtc_key = Pubkey::from_str(T29_CBBTC_MINT).unwrap();
    let usdc_bytes =
        position_support::t29_capture_account_data(T29_USDC_MINT).expect("T29 capture USDC mint");
    let cbbtc_bytes =
        position_support::t29_capture_account_data(T29_CBBTC_MINT).expect("T29 capture cbBTC mint");
    assert_eq!(usdc_bytes.len(), 82);
    assert_eq!(cbbtc_bytes.len(), 82);
    let mint_account = |address: &str, data: Vec<u8>| ChainAccount {
        address: AccountId::new(address),
        owner: AccountId::new(token_owner.clone()),
        data,
        slot: Some(slot),
    };
    let usdc_account = mint_account(T29_USDC_MINT, usdc_bytes.clone());
    let cbbtc_account = mint_account(T29_CBBTC_MINT, cbbtc_bytes.clone());

    // Positive: exact real T29 USDC (decimals 6) and cbBTC (decimals 8)
    // standard SPL Mint base-layout bytes pass structural mint validation.
    assert_eq!(
        collateral::snapshot::validate_mint_account(&usdc_account, &token_program, 6, &usdc_key),
        Ok(())
    );
    assert_eq!(
        collateral::snapshot::validate_mint_account(&cbbtc_account, &token_program, 8, &cbbtc_key),
        Ok(())
    );

    // Positive: COption mint/freeze authority tags may be 0 or 1; identity is
    // the account address, not the data bytes.
    let mut some_tags = usdc_bytes.clone();
    some_tags[0..4].copy_from_slice(&1u32.to_le_bytes());
    some_tags[4..36].copy_from_slice(&[0x11; 32]);
    some_tags[46..50].copy_from_slice(&1u32.to_le_bytes());
    some_tags[50..82].copy_from_slice(&[0x22; 32]);
    assert_eq!(
        collateral::snapshot::validate_mint_account(
            &mint_account(T29_USDC_MINT, some_tags),
            &token_program,
            6,
            &usdc_key
        ),
        Ok(())
    );

    // Positive integration: replacing the fixture USDC mint with the exact
    // T29 bytes keeps the observed batch plan valid.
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
    accounts
        .get_mut(T29_USDC_MINT)
        .expect("base fixture USDC mint")
        .data = usdc_bytes.clone();
    assert!(
        position::PositionPlannerTask
            .plan(&req, &build_snapshot(&common, &accounts, &spec, &target))
            .is_ok(),
        "observed plan must accept T29 real USDC mint bytes"
    );

    // Counterexamples: wrong owner / wrong length (including Token-2022
    // extension length) remain UnsupportedConfiguration.
    let mut wrong_owner = usdc_account.clone();
    wrong_owner.owner = AccountId::new(Pubkey::new_from_array([0x55; 32]).to_string());
    assert_eq!(
        collateral::snapshot::validate_mint_account(&wrong_owner, &token_program, 6, &usdc_key),
        Err(PositionError::UnsupportedConfiguration)
    );
    for len in [81usize, 83, 165] {
        let mut data = usdc_bytes.clone();
        data.resize(len, 0);
        assert_eq!(
            collateral::snapshot::validate_mint_account(
                &mint_account(T29_USDC_MINT, data),
                &token_program,
                6,
                &usdc_key
            ),
            Err(PositionError::UnsupportedConfiguration),
            "wrong mint data length {len}"
        );
    }

    // Wrong decimals, uninitialized, invalid COption tags (both ranges), and
    // the old fake layout (mint address in bytes 0..32) are SnapshotIncomplete.
    let mut wrong_decimals = usdc_bytes.clone();
    wrong_decimals[44] = 5;
    assert_eq!(
        collateral::snapshot::validate_mint_account(
            &mint_account(T29_USDC_MINT, wrong_decimals),
            &token_program,
            6,
            &usdc_key
        ),
        Err(PositionError::SnapshotIncomplete)
    );
    let mut uninitialized = usdc_bytes.clone();
    uninitialized[45] = 0;
    assert_eq!(
        collateral::snapshot::validate_mint_account(
            &mint_account(T29_USDC_MINT, uninitialized),
            &token_program,
            6,
            &usdc_key
        ),
        Err(PositionError::SnapshotIncomplete)
    );
    for (label, offset) in [("mint_authority", 0usize), ("freeze_authority", 46usize)] {
        for tag in [2u32, 3, 4, u32::MAX] {
            let mut bad_tag = usdc_bytes.clone();
            bad_tag[offset..offset + 4].copy_from_slice(&tag.to_le_bytes());
            assert_eq!(
                collateral::snapshot::validate_mint_account(
                    &mint_account(T29_USDC_MINT, bad_tag),
                    &token_program,
                    6,
                    &usdc_key
                ),
                Err(PositionError::SnapshotIncomplete),
                "{label} invalid COption tag {tag}"
            );
        }
    }
    let mut old_fake = vec![0u8; 82];
    old_fake[..32].copy_from_slice(usdc_key.as_ref());
    write_u64(&mut old_fake, 36, 1_000_000_000_000);
    old_fake[44] = 6;
    old_fake[45] = 1;
    assert_eq!(
        collateral::snapshot::validate_mint_account(
            &mint_account(T29_USDC_MINT, old_fake),
            &token_program,
            6,
            &usdc_key
        ),
        Err(PositionError::SnapshotIncomplete)
    );
    // Wrong account address identity is also rejected even with valid bytes.
    assert_eq!(
        collateral::snapshot::validate_mint_account(
            &mint_account(T29_CBBTC_MINT, usdc_bytes),
            &token_program,
            6,
            &usdc_key
        ),
        Err(PositionError::SnapshotIncomplete)
    );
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
        uniclaviger_data::position::PositionQuote::Deposit(quote) => quote,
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

fn run_snapshot_request(
    source: &mut dyn KlendAccountSource,
    request: &ObservedSnapshotReadRequest,
    action_side: Option<layout::farm_layout::FarmSide>,
    mut batch_handler: impl FnMut(PositionBatchInput) -> PositionTaskResult<ObservedBatch>,
) -> PositionTaskResult<PositionSnapshot> {
    let mut session = SnapshotReadSession::new(request.clone(), action_side);
    let mut step = session.start(source);
    loop {
        match step {
            SnapshotReadStep::Batch(batch_input) => {
                let answer = batch_handler(batch_input);
                step = session.accept_batch(source, answer);
            }
            SnapshotReadStep::Done(result) => return result,
        }
    }
}

fn run_snapshot_input(
    source: &mut dyn KlendAccountSource,
    input: &PositionReadInput,
    genesis_hash: AccountId,
    observed_at: Timestamp,
    mut batch_handler: impl FnMut(PositionBatchInput) -> PositionTaskResult<ObservedBatch>,
) -> PositionTaskResult<PositionSnapshot> {
    let request = match snapshot_read_request(input, genesis_hash, observed_at) {
        Ok(request) => request,
        Err(failure) => return PositionTaskResult::Failed(failure),
    };
    let action_side = Some(layout::farm_layout::FarmSide::for_action(
        input.request().action(),
    ));
    run_snapshot_request(source, &request, action_side, |batch_input| {
        batch_handler(batch_input)
    })
}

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
        observed_at: Timestamp::from_millis(((timestamp + 10) * 1000) as i64),
    }
}

fn prepare_t23_accounts(accounts: &mut BTreeMap<String, ChainAccount>, common: &Json) {
    let slot = fixture_slot(common);
    let timestamp = fixture_timestamp(common) as i64;
    let clock_address = "SysvarC1ock11111111111111111111111111111111";
    let mut clock_data = vec![0u8; 40];
    clock_data[..8].copy_from_slice(&slot.0.to_le_bytes());
    clock_data[32..40].copy_from_slice(&timestamp.to_le_bytes());
    accounts.insert(
        clock_address.to_string(),
        chain_account(
            clock_address,
            "Sysvar1111111111111111111111111111111111111",
            clock_data,
            slot,
        ),
    );
    let token = token_program_text();
    accounts.entry(token.clone()).or_insert_with(|| {
        chain_account(
            &token,
            "BPFLoaderUpgradeab1e11111111111111111111111",
            Vec::new(),
            slot,
        )
    });
}

fn run_t23(
    source: &mut ScriptedObservedSource,
    request: &ObservedSnapshotReadRequest,
    batch_slot: Slot,
) -> Result<PositionSnapshot, PositionFailure> {
    let executable = BTreeSet::from([token_program_text()]);
    let snapshots = snapshot_accounts_from_chain(&source.accounts, &executable);
    match run_snapshot_request(source, request, None, |batch_input| {
        batch_from_snapshot_accounts(&snapshots, batch_slot, &batch_input)
    }) {
        PositionTaskResult::Completed(snapshot) => Ok(snapshot),
        PositionTaskResult::Failed(failure) => Err(failure),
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
    prepare_t23_accounts(&mut accounts, &common);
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
    let snapshot = run_t23(&mut source, &request, b).unwrap();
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
    prepare_t23_accounts(&mut accounts, &common);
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
    let snapshot = run_t23(&mut source, &request, b).unwrap();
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
    let error = run_t23(&mut persistent, &request, b).unwrap_err();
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
    let error = run_t23(&mut out_of_window, &request, b).unwrap_err();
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
    prepare_t23_accounts(&mut accounts, &common);
    let b = fixture_slot(&common);
    let s = Slot(b.0 - 2);
    let t = Slot(b.0 + 2);
    let mut source = ScriptedObservedSource::new(
        accounts,
        [scan_page(s, Vec::new()), scan_page(t, Vec::new())],
        b,
    );
    let request = source_read_request(&common, &target, true);
    let snapshot = run_t23(&mut source, &request, b).unwrap();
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
        uniclaviger_data::position::PositionError::SnapshotIncomplete,
    ));
    let failure = failed.failure().unwrap();
    assert_eq!(failure.code(), "SnapshotIncomplete");
}

// ------------------------- T33 Scope closure and oracle -------------------------

fn scope_vectors() -> Json {
    load_json("../../../fixtures/klend/position/scope/oracle/t33_scope_vectors.json")
}

fn vector_token_program(vectors: &Json) -> String {
    let bytes: Vec<u8> = vectors
        .get("tokenProgramBytes")
        .as_arr()
        .iter()
        .map(|value| value.as_u64() as u8)
        .collect();
    let array: [u8; 32] = bytes.try_into().expect("32-byte token program id");
    assert_eq!(array, TOKEN_PROGRAM_BYTES);
    Pubkey::new_from_array(array).to_string()
}

fn decode_hex_bytes(text: &str) -> Vec<u8> {
    text.as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let byte = |value: u8| match value {
                b'0'..=b'9' => value - b'0',
                b'a'..=b'f' => value - b'a' + 10,
                b'A'..=b'F' => value - b'A' + 10,
                _ => panic!("bad hex"),
            };
            (byte(pair[0]) << 4) | byte(pair[1])
        })
        .collect()
}

fn write_u16_at(data: &mut [u8], offset: usize, value: u16) {
    data[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn write_scope_chain(data: &mut [u8], offset: usize, index: u16) {
    write_u16_at(data, offset, index);
    for slot in 1..4 {
        write_u16_at(data, offset + slot * 2, u16::MAX);
    }
}

fn configure_scope_reserve(
    account: &mut ChainAccount,
    vectors: &Json,
    feed: &str,
    spot_index: u16,
    twap_index: u16,
    divergence_bps: u64,
    age_price: u64,
    age_twap: u64,
) {
    let data = &mut account.data;
    for key in [
        "switchboardPriceOffset",
        "switchboardTwapOffset",
        "pythOffset",
    ] {
        let offset = vectors.get(key).as_u64() as usize;
        data[offset..offset + 32].fill(0);
    }
    write_pubkey_text(data, vectors.get("scopeFeedOffset").as_u64() as usize, feed);
    write_scope_chain(
        data,
        vectors.get("scopePriceChainOffset").as_u64() as usize,
        spot_index,
    );
    write_scope_chain(
        data,
        vectors.get("scopeTwapChainOffset").as_u64() as usize,
        twap_index,
    );
    write_u64(
        data,
        vectors.get("maxTwapDivergenceBpsOffset").as_u64() as usize,
        divergence_bps,
    );
    write_u64(
        data,
        vectors.get("maxAgePriceSecondsOffset").as_u64() as usize,
        age_price,
    );
    write_u64(
        data,
        vectors.get("maxAgeTwapSecondsOffset").as_u64() as usize,
        age_twap,
    );
    write_u64(
        data,
        vectors.get("heuristicLowerOffset").as_u64() as usize,
        0,
    );
    write_u64(
        data,
        vectors.get("heuristicUpperOffset").as_u64() as usize,
        0,
    );
    write_u64(data, vectors.get("heuristicExpOffset").as_u64() as usize, 0);
    data[vectors.get("blockPriceUsageOffset").as_u64() as usize] = 0;
}

/// (index, value, exp, lastUpdatedSlot, unixTimestamp)
type ScopeEntry = (u16, u64, u64, u64, u64);

fn scope_feed_bytes(vectors: &Json, entries: &[ScopeEntry]) -> Vec<u8> {
    let mut data = vec![0u8; vectors.get("feedAccountBytes").as_u64() as usize];
    let discriminator = decode_hex_bytes(vectors.get("discriminatorHex").as_str());
    data[..8].copy_from_slice(&discriminator);
    let header = vectors.get("entryHeaderOffset").as_u64() as usize;
    let stride = vectors.get("entryStride").as_u64() as usize;
    for (index, value, exp, slot, timestamp) in entries {
        let base = header + stride * usize::from(*index);
        write_u64(&mut data, base, *value);
        write_u64(&mut data, base + 8, *exp);
        write_u64(&mut data, base + 16, *slot);
        write_u64(&mut data, base + 24, *timestamp);
        write_u16_at(&mut data, base + 54, 0);
    }
    data
}

fn scope_facts(feed: &str, batch_slot: Slot, entries: &[ScopeEntry]) -> OracleFacts {
    let vectors = scope_vectors();
    let feed_address = AccountId::new(feed.to_string());
    let data = scope_feed_bytes(&vectors, entries);
    let indices: Vec<OraclePriceIndex> = entries
        .iter()
        .map(|(index, ..)| OraclePriceIndex::new(*index).unwrap())
        .collect();
    let view = OracleFeedView::new(
        feed_address.clone(),
        feed_address,
        AccountId::new(vectors.get("scopeOwner").as_str().to_string()),
        false,
        data,
        indices,
    )
    .unwrap();
    let decode_input =
        OracleDecodeInput::new(Network::MainnetBeta, batch_slot, vec![view]).unwrap();
    let facts: Vec<OraclePriceFact> = entries
        .iter()
        .map(|(index, value, exp, slot, timestamp)| {
            OraclePriceFact::new(
                AccountId::new(feed.to_string()),
                OraclePriceIndex::new(*index).unwrap(),
                *value,
                *exp,
                Slot(*slot),
                *timestamp,
                batch_slot,
                PositionPlanUsage::SimulationOnly,
            )
            .unwrap()
        })
        .collect();
    OracleFacts::new(
        Network::MainnetBeta,
        batch_slot,
        facts,
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap()
    .with_decoder_evidence(&decode_input)
}

fn add_feed_account(
    accounts: &mut BTreeMap<String, ChainAccount>,
    vectors: &Json,
    feed: &str,
    data: Vec<u8>,
    slot: Slot,
) {
    accounts.insert(
        feed.to_string(),
        chain_account(feed, vectors.get("scopeOwner").as_str(), data, slot),
    );
}

fn add_strict_accounts(
    accounts: &mut BTreeMap<String, ChainAccount>,
    common: &Json,
    vectors: &Json,
    clock_slot: Slot,
    clock_time: u64,
) -> BTreeSet<String> {
    let slot = fixture_slot(common);
    let mut token_programs = BTreeSet::new();
    for account in accounts.values() {
        if let Ok(reserve) = layout::decode_reserve(&account.data) {
            let token = reserve
                .token_program
                .clone()
                .unwrap_or_else(|| vector_token_program(vectors));
            token_programs.insert(token);
        }
    }
    for token in &token_programs {
        accounts.entry(token.clone()).or_insert_with(|| {
            chain_account(
                token,
                vectors.get("tokenProgramOwner").as_str(),
                vec![0u8; 36],
                slot,
            )
        });
    }
    let mut clock_data = vec![0u8; vectors.get("clockDataBytes").as_u64() as usize];
    clock_data[0..8].copy_from_slice(&clock_slot.0.to_le_bytes());
    let unix_offset = vectors.get("clockUnixOffset").as_u64() as usize;
    clock_data[unix_offset..unix_offset + 8].copy_from_slice(&(clock_time as i64).to_le_bytes());
    let clock_address = vectors.get("clockAddress").as_str().to_string();
    accounts.insert(
        clock_address.clone(),
        chain_account(
            &clock_address,
            vectors.get("clockOwner").as_str(),
            clock_data,
            slot,
        ),
    );
    token_programs
}

fn snapshot_accounts_from_chain(
    accounts: &BTreeMap<String, ChainAccount>,
    executable: &BTreeSet<String>,
) -> BTreeMap<String, PositionAccountSnapshot> {
    accounts
        .iter()
        .map(|(address, account)| {
            (
                address.clone(),
                PositionAccountSnapshot::with_executable(
                    account.address.clone(),
                    account.owner.clone(),
                    42,
                    executable.contains(address),
                    account.data.clone(),
                )
                .unwrap(),
            )
        })
        .collect()
}

fn batch_from_snapshot_accounts(
    accounts: &BTreeMap<String, PositionAccountSnapshot>,
    batch_slot: Slot,
    input: &PositionBatchInput,
) -> PositionTaskResult<ObservedBatch> {
    let mut entries = Vec::with_capacity(input.demand().addresses().len());
    for address in input.demand().addresses() {
        if let Some(account) = accounts.get(address.as_str()) {
            entries.push(ObservedAccountEntry::present(account.clone()).unwrap());
        } else {
            entries.push(ObservedAccountEntry::absent(address.clone()).unwrap());
        }
    }
    PositionTaskResult::from_result(
        ObservedBatch::new(
            input.demand().clone(),
            input.scan().scan_slot(),
            input.exploration_high_slot(),
            batch_slot,
            input.min_context_slot(),
            entries,
        )
        .map_err(|_| PositionError::SnapshotIncomplete),
    )
}

struct ScriptedBatchSource<F>
where
    F: FnMut(&PositionBatchInput, usize) -> PositionTaskResult<ObservedBatch>,
{
    calls: Vec<PositionBatchInput>,
    handler: F,
}

impl<F> ScriptedBatchSource<F>
where
    F: FnMut(&PositionBatchInput, usize) -> PositionTaskResult<ObservedBatch>,
{
    fn new(handler: F) -> Self {
        Self {
            calls: Vec::new(),
            handler,
        }
    }

    fn read_batch(&mut self, input: PositionBatchInput) -> PositionTaskResult<ObservedBatch> {
        let index = self.calls.len();
        self.calls.push(input.clone());
        (self.handler)(&input, index)
    }
}

fn scope_request(
    common: &Json,
    obligation: Option<&str>,
    target: &str,
    action: PositionAction,
) -> PositionRequest {
    request(common, obligation, target, action)
}

fn configure_existing_scope_target(
    common: &Json,
    accounts: &mut BTreeMap<String, ChainAccount>,
    vectors: &Json,
    entries: &[ScopeEntry],
) -> (String, Slot) {
    let target = role_addr(common, "target_reserve");
    let feed = vectors.get("feedAddress").as_str().to_string();
    let slot = fixture_slot(common);
    configure_scope_reserve(
        accounts.get_mut(&target).unwrap(),
        vectors,
        &feed,
        13,
        456,
        300,
        180,
        240,
    );
    let data = scope_feed_bytes(vectors, entries);
    add_feed_account(accounts, vectors, &feed, data, slot);
    (feed, slot)
}

fn fixture_clock_unix(common: &Json) -> u64 {
    fixture_timestamp(common)
}

fn scope_entries_for(common: &Json) -> Vec<ScopeEntry> {
    let slot = fixture_slot(common).0;
    let timestamp = fixture_clock_unix(common);
    vec![
        (
            13,
            99_986_626_000_000_000,
            17,
            slot.saturating_sub(20),
            timestamp.saturating_sub(5),
        ),
        (
            456,
            99_979_454,
            8,
            slot.saturating_sub(21),
            timestamp.saturating_sub(8),
        ),
    ]
}

fn build_scope_direct_snapshot(
    accounts: &BTreeMap<String, ChainAccount>,
    executable: &BTreeSet<String>,
    spec: &SnapshotSpec,
    target: &str,
) -> PositionSnapshot {
    let mut spec = SnapshotSpec {
        scan_slot: spec.scan_slot,
        floor_slot: spec.floor_slot,
        batch_slot: spec.batch_slot,
        scan_members: spec.scan_members.clone(),
        snapshot_obligation: spec.snapshot_obligation.clone(),
        absent: spec.absent.clone(),
        block_time: spec.block_time,
        observed_at: spec.observed_at,
        executable: executable.clone(),
    };
    if spec.block_time == Some(Timestamp::from_millis(0)) {
        spec.block_time = None;
    }
    let common = common_fixture();
    build_snapshot(&common, accounts, &spec, target)
}

fn require_planned(result: PositionTaskResult<PlannedPosition>, context: &str) -> PlannedPosition {
    match result {
        PositionTaskResult::Completed(planned) => planned,
        PositionTaskResult::Failed(failure) => panic!(
            "{context}: expected planned position, got {} ({:?})",
            failure.code(),
            failure.error()
        ),
    }
}

fn require_failure(result: PositionTaskResult<PlannedPosition>, context: &str) -> PositionFailure {
    match result {
        PositionTaskResult::Failed(failure) => failure,
        PositionTaskResult::Completed(_) => panic!("{context}: expected rejection"),
    }
}

fn require_snapshot_failure(
    result: PositionTaskResult<PositionSnapshot>,
    context: &str,
) -> PositionFailure {
    match result {
        PositionTaskResult::Failed(failure) => failure,
        PositionTaskResult::Completed(_) => panic!("{context}: expected rejection"),
    }
}

fn plan_scope_case(
    _common: &Json,
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
    evidence: OraclePlanEvidence,
) -> PositionTaskResult<PlannedPosition> {
    let input = match PositionPlanningInput::new(request.clone(), snapshot.clone(), evidence) {
        Ok(input) => input,
        Err(_) => {
            return PositionTaskResult::Failed(PositionFailure::new(
                PositionError::SnapshotIncomplete,
            ));
        }
    };
    match position::plan_with_input(input) {
        Ok(planned) => PositionTaskResult::Completed(planned),
        Err(error) => PositionTaskResult::Failed(PositionFailure::new(error)),
    }
}

#[test]
fn t33_explicit_read_describe_and_plan_scope_round_is_simulation_only() {
    let common = common_fixture();
    let vectors = scope_vectors();
    let target = role_addr(&common, "target_reserve");
    let obligation = role_addr(&common, "obligation");
    let entries = scope_entries_for(&common);
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);
    let (feed, slot) = configure_existing_scope_target(&common, &mut accounts, &vectors, &entries);
    let executable = add_strict_accounts(
        &mut accounts,
        &common,
        &vectors,
        slot,
        fixture_clock_unix(&common),
    );
    let req = scope_request(
        &common,
        Some(&obligation),
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    let input = PositionReadInput::new(req.clone(), None).unwrap();
    let s = Slot(slot.0 - 2);
    let mut source = ScriptedObservedSource::new(
        accounts.clone(),
        [scan_page(s, vec![account_by_role(&common, "obligation")])],
        slot,
    );
    let snapshots = snapshot_accounts_from_chain(&accounts, &executable);
    let mut batch_source = ScriptedBatchSource::new(move |batch_input, _| {
        batch_from_snapshot_accounts(&snapshots, slot, batch_input)
    });
    let observed = run_snapshot_input(
        &mut source,
        &input,
        genesis_id(),
        Timestamp::from_millis((fixture_clock_unix(&common) + 10) as i64 * 1000),
        |batch_input| batch_source.read_batch(batch_input),
    );
    let snapshot = match observed {
        PositionTaskResult::Completed(snapshot) => snapshot,
        PositionTaskResult::Failed(failure) => {
            panic!(
                "explicit read failed: {} ({:?})",
                failure.code(),
                failure.error()
            )
        }
    };
    assert_eq!(batch_source.calls.len(), 1);
    assert_eq!(source.scan_calls, 1, "explicit selection does not rescan T");
    assert_eq!(snapshot.selection_review_slot(), None);
    assert_eq!(snapshot.chain().slot(), slot);
    assert_eq!(snapshot.batch().slot(), slot);
    assert_eq!(snapshot.batch().scan_slot(), s);
    let expected_floor = Slot(
        s.0.max(slot.0)
            .max(input.caller_floor().map_or(0, Slot::get)),
    );
    assert_eq!(snapshot.batch().min_context_slot(), expected_floor);
    let batch_input = &batch_source.calls[0];
    assert_eq!(batch_input.scan().scan_slot(), s);
    assert_eq!(batch_input.caller_floor(), None);
    assert!(
        batch_input
            .demand()
            .addresses()
            .iter()
            .any(|address| { address.as_str() == vectors.get("clockAddress").as_str() })
    );
    assert!(
        batch_input
            .demand()
            .addresses()
            .iter()
            .any(|address| { address.as_str() == vector_token_program(&vectors).as_str() })
    );
    assert!(
        batch_input
            .demand()
            .addresses()
            .iter()
            .any(|address| { address.as_str() == feed.as_str() })
    );

    let work = position_oracle::describe_prices(&req, &snapshot).unwrap();
    let decode_input = match work {
        PriceDemand::DecodeScopePrices(input) => input,
        PriceDemand::NoExternalDecode => panic!("scope reserve must request decode"),
    };
    assert_eq!(decode_input.network(), Network::MainnetBeta);
    assert_eq!(decode_input.batch_slot(), slot);
    assert_eq!(decode_input.feeds().len(), 1);
    let feed_view = &decode_input.feeds()[0];
    assert_eq!(feed_view.expected_address().as_str(), feed.as_str());
    assert_eq!(feed_view.actual_address().as_str(), feed.as_str());
    assert_eq!(
        feed_view.owner().as_str(),
        vectors.get("scopeOwner").as_str()
    );
    assert!(!feed_view.executable());
    assert_eq!(
        feed_view
            .indices()
            .iter()
            .map(|index| index.get())
            .collect::<Vec<_>>(),
        vec![13, 456]
    );

    let facts = scope_facts(&feed, slot, &entries);
    let planned = require_planned(
        plan_scope_case(
            &common,
            &req,
            &snapshot,
            OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(facts.clone())),
        ),
        "scope deposit",
    );
    assert_eq!(planned.usage(), PositionPlanUsage::SimulationOnly);
    assert_eq!(
        planned.plan().action(),
        PositionAction::deposit(1_000).unwrap()
    );
    assert!(!planned.plan().instructions().is_empty());

    // The compatibility NoExternalDecode entry cannot bypass Scope limits.
    let no_external = require_failure(
        plan_scope_case(
            &common,
            &req,
            &snapshot,
            OraclePlanEvidence::NoExternalDecode,
        ),
        "scope without facts",
    );
    assert_eq!(no_external.code(), "UnsupportedConfiguration");
    assert!(position::PositionPlannerTask.plan(&req, &snapshot).is_err());
}

#[test]
fn t33_auto_selection_t_equals_or_greater_than_b_and_scope_plan() {
    let common = common_fixture();
    let vectors = scope_vectors();
    let target = role_addr(&common, "target_reserve");
    let obligation = role_addr(&common, "obligation");
    let entries = scope_entries_for(&common);
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);
    let (feed, slot) = configure_existing_scope_target(&common, &mut accounts, &vectors, &entries);
    let executable = add_strict_accounts(
        &mut accounts,
        &common,
        &vectors,
        slot,
        fixture_clock_unix(&common),
    );
    let req = scope_request(
        &common,
        None,
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    let input = PositionReadInput::new(req.clone(), None).unwrap();
    for t in [slot, Slot(slot.0 + 4)] {
        let s = Slot(slot.0 - 2);
        let mut source = ScriptedObservedSource::new(
            accounts.clone(),
            [
                scan_page(s, vec![account_by_role(&common, "obligation")]),
                scan_page(t, vec![account_by_role(&common, "obligation")]),
            ],
            slot,
        );
        let snapshots = snapshot_accounts_from_chain(&accounts, &executable);
        let mut batch_source = ScriptedBatchSource::new(move |batch_input, _| {
            batch_from_snapshot_accounts(&snapshots, slot, batch_input)
        });
        let snapshot = match run_snapshot_input(
            &mut source,
            &input,
            genesis_id(),
            Timestamp::from_millis((fixture_clock_unix(&common) + 10) as i64 * 1000),
            |batch_input| batch_source.read_batch(batch_input),
        ) {
            PositionTaskResult::Completed(snapshot) => snapshot,
            PositionTaskResult::Failed(failure) => {
                panic!("auto read t={:?} failed: {:?}", t, failure.error())
            }
        };
        assert_eq!(source.scan_calls, 2);
        assert_eq!(batch_source.calls.len(), 1);
        assert_eq!(snapshot.selection_review_slot(), Some(t));
        assert_eq!(
            snapshot.obligation().expect("selected obligation").as_str(),
            obligation.as_str()
        );
        let facts = scope_facts(&feed, slot, &entries);
        let planned = require_planned(
            plan_scope_case(
                &common,
                &req,
                &snapshot,
                OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(facts)),
            ),
            "auto scope plan",
        );
        assert_eq!(planned.usage(), PositionPlanUsage::SimulationOnly);
    }
}

#[test]
fn t33_create_new_scope_batch_rescan_plan_is_simulation_only() {
    let common = common_fixture();
    let vectors = scope_vectors();
    let target = role_addr(&common, "target_reserve");
    let entries = scope_entries_for(&common);
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);
    accounts.remove(&role_addr(&common, "obligation"));
    let (feed, slot) = configure_existing_scope_target(&common, &mut accounts, &vectors, &entries);
    let executable = add_strict_accounts(
        &mut accounts,
        &common,
        &vectors,
        slot,
        fixture_clock_unix(&common),
    );
    let req = scope_request(
        &common,
        None,
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    let input = PositionReadInput::new(req.clone(), Some(Slot(slot.0 - 3))).unwrap();
    let s = Slot(slot.0 - 2);
    let t = Slot(slot.0 + 2);
    let mut source = ScriptedObservedSource::new(
        accounts.clone(),
        [scan_page(s, Vec::new()), scan_page(t, Vec::new())],
        slot,
    );
    let snapshots = snapshot_accounts_from_chain(&accounts, &executable);
    let mut batch_source = ScriptedBatchSource::new(move |batch_input, _| {
        batch_from_snapshot_accounts(&snapshots, slot, batch_input)
    });
    let snapshot = match run_snapshot_input(
        &mut source,
        &input,
        genesis_id(),
        Timestamp::from_millis((fixture_clock_unix(&common) + 10) as i64 * 1000),
        |batch_input| batch_source.read_batch(batch_input),
    ) {
        PositionTaskResult::Completed(snapshot) => snapshot,
        PositionTaskResult::Failed(failure) => {
            panic!(
                "create read failed: {} ({:?})",
                failure.code(),
                failure.error()
            )
        }
    };
    assert_eq!(source.scan_calls, 2);
    assert_eq!(batch_source.calls.len(), 1);
    assert!(snapshot.obligation().is_none());
    assert_eq!(snapshot.selection_review_slot(), Some(t));
    assert_eq!(snapshot.batch().min_context_slot(), slot);

    let work = position_oracle::describe_prices(&req, &snapshot).unwrap();
    let decode_input = match work {
        PriceDemand::DecodeScopePrices(input) => input,
        PriceDemand::NoExternalDecode => panic!("create Scope target must request decode"),
    };
    assert_eq!(decode_input.feeds().len(), 1);
    assert_eq!(
        decode_input.feeds()[0].expected_address().as_str(),
        feed.as_str()
    );
    assert_eq!(
        decode_input.feeds()[0]
            .indices()
            .iter()
            .map(|index| index.get())
            .collect::<Vec<_>>(),
        vec![13, 456]
    );

    // With complete Scope facts the create-new round passes the oracle
    // closure and stops only at the existing uninjected rent estimate.
    let facts = scope_facts(&feed, slot, &entries);
    let planned = require_failure(
        plan_scope_case(
            &common,
            &req,
            &snapshot,
            OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(facts)),
        ),
        "create-new Scope deposit",
    );
    assert_eq!(planned.code(), "RentEstimateUnavailable");
    // Missing Scope facts are rejected before any plan can be authorized.
    for answer in [
        OracleDecodeAnswer::Failed(
            OracleDecodeFailure::new(OracleDecodeFailureReason::Incomplete, None, None).unwrap(),
        ),
        OracleDecodeAnswer::Failed(
            OracleDecodeFailure::new(OracleDecodeFailureReason::MissingPrice, None, None).unwrap(),
        ),
    ] {
        let failure = require_failure(
            plan_scope_case(
                &common,
                &req,
                &snapshot,
                OraclePlanEvidence::DecodeScopePrices(answer),
            ),
            "create-new missing Scope answer",
        );
        assert!(matches!(
            failure.code(),
            "SnapshotIncomplete" | "PriceInvalid"
        ));
    }
}

#[test]
fn t33_retry_once_uses_fresh_round_values_and_window_boundaries() {
    let common = common_fixture();
    let vectors = scope_vectors();
    let target = role_addr(&common, "target_reserve");
    let entries = scope_entries_for(&common);
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);
    let (feed, slot) = configure_existing_scope_target(&common, &mut accounts, &vectors, &entries);
    let executable = add_strict_accounts(
        &mut accounts,
        &common,
        &vectors,
        slot,
        fixture_clock_unix(&common),
    );
    let req = scope_request(
        &common,
        None,
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    let input = PositionReadInput::new(req.clone(), None).unwrap();
    let obligation_account = account_by_role(&common, "obligation");
    let second_address = Pubkey::new_from_array([0x77; 32]).to_string();
    let second_account = chain_account(
        &second_address,
        &program_text(),
        obligation_account.data.clone(),
        slot,
    );
    let mut accounts_with_second = accounts.clone();
    accounts_with_second.insert(second_address.clone(), second_account.clone());

    // Round 1 selection drifts (second obligation appears at T); round 2 is
    // stable and returns fresh batch values at a later slot B = b + 5.
    let fresh_slot = Slot(slot.0 + 5);
    let s = Slot(slot.0 - 2);
    let snapshots_old = snapshot_accounts_from_chain(&accounts, &executable);
    // Build fresh map with distinguishable lamports using direct constructor.
    let fresh_map: BTreeMap<String, PositionAccountSnapshot> = accounts
        .iter()
        .map(|(address, account)| {
            (
                address.clone(),
                PositionAccountSnapshot::with_executable(
                    account.address.clone(),
                    account.owner.clone(),
                    777,
                    executable.contains(address),
                    account.data.clone(),
                )
                .unwrap(),
            )
        })
        .collect();
    let mut fresh_snapshots = fresh_map;
    // Clock must carry the fresh batch slot B = b + 5.
    let clock_address = vectors.get("clockAddress").as_str().to_string();
    let clock_account = accounts.get(&clock_address).unwrap();
    let mut clock_data = clock_account.data.clone();
    clock_data[0..8].copy_from_slice(&fresh_slot.0.to_le_bytes());
    fresh_snapshots.insert(
        clock_address.clone(),
        PositionAccountSnapshot::with_executable(
            AccountId::new(clock_address),
            clock_account.owner.clone(),
            777,
            false,
            clock_data,
        )
        .unwrap(),
    );
    let mut source = ScriptedObservedSource::new(
        accounts_with_second.clone(),
        [
            scan_page(s, vec![obligation_account.clone()]),
            scan_page(
                slot,
                vec![obligation_account.clone(), second_account.clone()],
            ),
            scan_page(s, vec![obligation_account.clone()]),
            scan_page(fresh_slot, vec![obligation_account.clone()]),
        ],
        slot,
    );
    let fresh_for_handler = fresh_snapshots.clone();
    let old_snapshots = snapshots_old.clone();
    let mut batch_source = ScriptedBatchSource::new(move |batch_input, index| {
        if index == 0 {
            batch_from_snapshot_accounts(&old_snapshots, slot, batch_input)
        } else {
            batch_from_snapshot_accounts(&fresh_for_handler, fresh_slot, batch_input)
        }
    });
    let snapshot = match run_snapshot_input(
        &mut source,
        &input,
        genesis_id(),
        Timestamp::from_millis((fixture_clock_unix(&common) + 10) as i64 * 1000),
        |batch_input| batch_source.read_batch(batch_input),
    ) {
        PositionTaskResult::Completed(snapshot) => snapshot,
        PositionTaskResult::Failed(failure) => {
            panic!(
                "retry round failed: {} ({:?})",
                failure.code(),
                failure.error()
            )
        }
    };
    assert_eq!(batch_source.calls.len(), 2);
    assert_eq!(source.scan_calls, 4);
    assert_eq!(snapshot.chain().slot(), fresh_slot);
    assert_eq!(snapshot.batch().slot(), fresh_slot);
    assert_eq!(snapshot.selection_review_slot(), Some(fresh_slot));
    assert!(
        snapshot
            .accounts()
            .iter()
            .all(|account| account.lamports() == 777),
        "final snapshot must use only the fresh round values"
    );
    let facts = scope_facts(&feed, fresh_slot, &entries);
    let planned = require_planned(
        plan_scope_case(
            &common,
            &req,
            &snapshot,
            OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(facts)),
        ),
        "retry final plan",
    );
    assert_eq!(planned.usage(), PositionPlanUsage::SimulationOnly);

    // Persistent selection drift stops after exactly one retry with no batch
    // split and no adopted new selection.
    let mut persistent = ScriptedObservedSource::new(
        accounts_with_second,
        [
            scan_page(s, vec![obligation_account.clone()]),
            scan_page(
                slot,
                vec![obligation_account.clone(), second_account.clone()],
            ),
            scan_page(s, vec![obligation_account.clone()]),
            scan_page(slot, vec![obligation_account, second_account]),
        ],
        slot,
    );
    let persistent_snapshots = snapshot_accounts_from_chain(&accounts, &executable);
    let mut persistent_batch = ScriptedBatchSource::new(move |batch_input, _| {
        batch_from_snapshot_accounts(&persistent_snapshots, slot, batch_input)
    });
    let failed = run_snapshot_input(
        &mut persistent,
        &input,
        genesis_id(),
        Timestamp::from_millis((fixture_clock_unix(&common) + 10) as i64 * 1000),
        |batch_input| persistent_batch.read_batch(batch_input),
    );
    assert!(matches!(failed, PositionTaskResult::Failed(_)));
    assert_eq!(persistent_batch.calls.len(), 2);
    assert_eq!(persistent.scan_calls, 4);

    // Window boundaries: T - S == 32 succeeds; 33 retries once then fails.
    for (delta, expect_ok) in [(32u64, true), (33u64, false)] {
        let s_window = slot;
        let t_window = Slot(slot.0 + delta);
        let mut source_window = ScriptedObservedSource::new(
            accounts.clone(),
            [
                scan_page(s_window, vec![account_by_role(&common, "obligation")]),
                scan_page(t_window, vec![account_by_role(&common, "obligation")]),
                scan_page(s_window, vec![account_by_role(&common, "obligation")]),
                scan_page(t_window, vec![account_by_role(&common, "obligation")]),
            ],
            slot,
        );
        let snapshots = snapshot_accounts_from_chain(&accounts, &executable);
        let mut batch_window = ScriptedBatchSource::new(move |batch_input, _| {
            batch_from_snapshot_accounts(&snapshots, slot, batch_input)
        });
        let outcome = run_snapshot_input(
            &mut source_window,
            &input,
            genesis_id(),
            Timestamp::from_millis((fixture_clock_unix(&common) + 10) as i64 * 1000),
            |batch_input| batch_window.read_batch(batch_input),
        );
        if expect_ok {
            let snapshot = match outcome {
                PositionTaskResult::Completed(snapshot) => snapshot,
                PositionTaskResult::Failed(failure) => {
                    panic!("T-S=32 should pass: {:?}", failure.error())
                }
            };
            assert_eq!(snapshot.selection_review_slot(), Some(t_window));
            assert_eq!(batch_window.calls.len(), 1);
        } else {
            assert!(matches!(outcome, PositionTaskResult::Failed(_)));
            assert_eq!(batch_window.calls.len(), 2);
            assert_eq!(source_window.scan_calls, 4);
        }
    }
}

#[test]
fn t33_wrong_clock_and_executable_role_flags_are_rejected() {
    let common = common_fixture();
    let vectors = scope_vectors();
    let target = role_addr(&common, "target_reserve");
    let obligation = role_addr(&common, "obligation");
    let entries = scope_entries_for(&common);
    let mut base_accounts_map = base_accounts(&common);
    target_reserve_for(&common, &target, &mut base_accounts_map);
    let (feed, slot) =
        configure_existing_scope_target(&common, &mut base_accounts_map, &vectors, &entries);
    let executable = add_strict_accounts(
        &mut base_accounts_map,
        &common,
        &vectors,
        slot,
        fixture_clock_unix(&common),
    );
    let req = scope_request(
        &common,
        Some(&obligation),
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    let facts = scope_facts(&feed, slot, &entries);
    let spec = SnapshotSpec::full(&common);

    let plan_case = |accounts: &BTreeMap<String, ChainAccount>,
                     executable: &BTreeSet<String>|
     -> PositionTaskResult<PlannedPosition> {
        let snapshot = build_scope_direct_snapshot(accounts, executable, &spec, &target);
        plan_scope_case(
            &common,
            &req,
            &snapshot,
            OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(facts.clone())),
        )
    };

    // Baseline passes.
    require_planned(plan_case(&base_accounts_map, &executable), "clock baseline");

    let clock_address = vectors.get("clockAddress").as_str().to_string();
    let feed_address = feed.clone();
    let token_address = vector_token_program(&vectors);

    // Negative Clock cases: wrong slot, wrong owner, absent, short, zero/negative
    // time and executable Clock; block_time must never substitute.
    for (label, mutation) in [
        ("slot", 0usize),
        ("owner", 1),
        ("absent", 2),
        ("short", 3),
        ("zero_time", 4),
        ("negative_time", 5),
        ("executable", 6),
    ] {
        let mut accounts = base_accounts_map.clone();
        let mut executable = executable.clone();
        match mutation {
            0 => {
                let data = &mut accounts.get_mut(&clock_address).unwrap().data;
                data[0..8].copy_from_slice(&(slot.0 - 1).to_le_bytes());
            }
            1 => {
                accounts.get_mut(&clock_address).unwrap().owner = AccountId::new(program_text());
            }
            2 => {
                accounts.remove(&clock_address);
            }
            3 => {
                accounts.get_mut(&clock_address).unwrap().data.truncate(39);
            }
            4 => {
                let data = &mut accounts.get_mut(&clock_address).unwrap().data;
                data[32..40].copy_from_slice(&0i64.to_le_bytes());
            }
            5 => {
                let data = &mut accounts.get_mut(&clock_address).unwrap().data;
                data[32..40].copy_from_slice(&(-1i64).to_le_bytes());
            }
            6 => {
                executable.insert(clock_address.clone());
            }
            _ => unreachable!(),
        }
        let failure = require_failure(plan_case(&accounts, &executable), label);
        assert_eq!(failure.code(), "SnapshotIncomplete", "{label}");
    }

    // Executable role flag checks: token program must be executable; feed must
    // not be executable.
    let mut token_not_executable = executable.clone();
    token_not_executable.remove(&token_address);
    let failure = require_failure(
        plan_case(&base_accounts_map, &token_not_executable),
        "token program not executable",
    );
    assert_eq!(failure.code(), "SnapshotIncomplete");
    let mut feed_executable = executable.clone();
    feed_executable.insert(feed_address);
    let failure = require_failure(
        plan_case(&base_accounts_map, &feed_executable),
        "feed executable",
    );
    assert_eq!(failure.code(), "SnapshotIncomplete");
}

#[test]
fn t33_scope_price_time_age_divergence_heuristic_and_usage_boundaries() {
    let common = common_fixture();
    let vectors = scope_vectors();
    let target = role_addr(&common, "target_reserve");
    let obligation = role_addr(&common, "obligation");
    let slot = fixture_slot(&common);
    let clock_time = fixture_clock_unix(&common);
    let feed = vectors.get("feedAddress").as_str().to_string();
    let req = scope_request(
        &common,
        Some(&obligation),
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    let spec = SnapshotSpec::full(&common);

    let build_and_plan = |entries: &[ScopeEntry],
                          divergence: u64,
                          heuristic: Option<(u64, u64, u64)>,
                          block_usage: bool|
     -> PositionTaskResult<PlannedPosition> {
        let mut accounts = base_accounts(&common);
        target_reserve_for(&common, &target, &mut accounts);
        let feed_data = scope_feed_bytes(&vectors, entries);
        configure_existing_scope_target(&common, &mut accounts, &vectors, entries);
        if block_usage {
            accounts.get_mut(&target).unwrap().data
                [vectors.get("blockPriceUsageOffset").as_u64() as usize] = 1;
        }
        if let Some((lower, upper, exp)) = heuristic {
            let target_data = &mut accounts.get_mut(&target).unwrap().data;
            write_u64(
                target_data,
                vectors.get("heuristicLowerOffset").as_u64() as usize,
                lower,
            );
            write_u64(
                target_data,
                vectors.get("heuristicUpperOffset").as_u64() as usize,
                upper,
            );
            write_u64(
                target_data,
                vectors.get("heuristicExpOffset").as_u64() as usize,
                exp,
            );
        }
        let target_data = &mut accounts.get_mut(&target).unwrap().data;
        write_u64(
            target_data,
            vectors.get("maxTwapDivergenceBpsOffset").as_u64() as usize,
            divergence,
        );
        add_feed_account(&mut accounts, &vectors, &feed, feed_data, slot);
        let executable = add_strict_accounts(&mut accounts, &common, &vectors, slot, clock_time);
        let snapshot = build_scope_direct_snapshot(&accounts, &executable, &spec, &target);
        let facts = scope_facts(&feed, slot, entries);
        plan_scope_case(
            &common,
            &req,
            &snapshot,
            OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(facts)),
        )
    };

    // Baseline valid Scope facts.
    let valid = scope_entries_for(&common);
    require_planned(build_and_plan(&valid, 300, None, false), "price baseline");

    // Future spot and future TWAP timestamps are rejected.
    let future_spot = vec![
        (13, 99_986_626_000_000_000, 17, slot.0 - 20, clock_time + 1),
        (456, 99_979_454, 8, slot.0 - 21, clock_time - 8),
    ];
    assert_eq!(
        require_failure(
            build_and_plan(&future_spot, 300, None, false),
            "future spot"
        )
        .code(),
        "PriceInvalid"
    );
    let future_twap = vec![
        (13, 99_986_626_000_000_000, 17, slot.0 - 20, clock_time - 5),
        (456, 99_979_454, 8, slot.0 - 21, clock_time + 1),
    ];
    assert_eq!(
        require_failure(
            build_and_plan(&future_twap, 300, None, false),
            "future twap"
        )
        .code(),
        "PriceInvalid"
    );

    // Age upper limits: spot 180/181, TWAP 240/241.
    for (spot_age, twap_age, expect_ok) in
        [(180u64, 240u64, true), (181, 240, false), (180, 241, false)]
    {
        let entries = vec![
            (
                13,
                99_986_626_000_000_000,
                17,
                slot.0 - 20,
                clock_time - spot_age,
            ),
            (456, 99_979_454, 8, slot.0 - 21, clock_time - twap_age),
        ];
        let outcome = build_and_plan(&entries, 300, None, false);
        if expect_ok {
            require_planned(outcome, "age boundary equal");
        } else {
            assert_eq!(
                require_failure(outcome, "age boundary plus one").code(),
                "PriceInvalid"
            );
        }
    }

    // TWAP divergence equality fails (strict <); just inside passes.
    let equal_entries = vec![
        (13, 1_000_000, 6, slot.0 - 1, clock_time - 1),
        (456, 750_000, 6, slot.0 - 1, clock_time - 1),
    ];
    assert_eq!(
        require_failure(
            build_and_plan(&equal_entries, 2500, None, false),
            "divergence equality"
        )
        .code(),
        "PriceInvalid"
    );
    let just_inside = vec![
        (13, 1_000_000, 6, slot.0 - 1, clock_time - 1),
        (456, 750_001, 6, slot.0 - 1, clock_time - 1),
    ];
    require_planned(
        build_and_plan(&just_inside, 2500, None, false),
        "divergence inside",
    );

    // Heuristic bounds include equality; one unit outside fails.
    let unit = vec![
        (13, 1_000_000, 6, slot.0 - 1, clock_time - 1),
        (456, 1_000_000, 6, slot.0 - 1, clock_time - 1),
    ];
    require_planned(
        build_and_plan(&unit, 300, Some((1_000_000, 1_000_000, 6)), false),
        "heuristic equality",
    );
    assert_eq!(
        require_failure(
            build_and_plan(&unit, 300, Some((1_000_000, 999_999, 6)), false),
            "heuristic outside"
        )
        .code(),
        "PriceInvalid"
    );

    // block_price_usage=true withholds PRICE_USAGE_ALLOWED and fails.
    assert_eq!(
        require_failure(build_and_plan(&valid, 300, None, true), "block price usage").code(),
        "PriceInvalid"
    );

    // Exponent 37 and scaled-to-zero values fail with PriceInvalid.
    let exp37 = vec![(13, 1_000_000, 37, slot.0 - 1, clock_time - 1)];
    // Config expects both indices 13/456; use two facts with exponent 37.
    let exp37_pair = vec![
        (13, 1_000_000, 37, slot.0 - 1, clock_time - 1),
        (456, 1_000_000, 37, slot.0 - 1, clock_time - 1),
    ];
    assert_eq!(
        require_failure(build_and_plan(&exp37_pair, 300, None, false), "exp37").code(),
        "PriceInvalid"
    );
    let _ = exp37;
    let zero_scale = vec![
        (13, 1, 36, slot.0 - 1, clock_time - 1),
        (456, 1, 36, slot.0 - 1, clock_time - 1),
    ];
    assert_eq!(
        require_failure(build_and_plan(&zero_scale, 300, None, false), "scale zero").code(),
        "PriceInvalid"
    );
}

#[test]
fn t33_scope_config_rejects_all_zero_all_max_holes_multi_mix_and_switchboard() {
    let common = common_fixture();
    let vectors = scope_vectors();
    let target = role_addr(&common, "target_reserve");
    let obligation = role_addr(&common, "obligation");
    let entries = scope_entries_for(&common);
    let slot = fixture_slot(&common);
    let clock_time = fixture_clock_unix(&common);
    let req = scope_request(
        &common,
        Some(&obligation),
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    let spec = SnapshotSpec::full(&common);

    let check_error =
        |label: &str, accounts: &BTreeMap<String, ChainAccount>, executable: &BTreeSet<String>| {
            let snapshot = build_scope_direct_snapshot(accounts, executable, &spec, &target);
            let result = position_oracle::describe_prices(&req, &snapshot);
            match result {
                Err(error) => assert_eq!(error.code(), "UnsupportedConfiguration", "{label}"),
                Ok(_) => panic!("{label}: expected UnsupportedConfiguration"),
            }
        };

    // Baseline valid config describes a Scope decode.
    let mut base = base_accounts(&common);
    target_reserve_for(&common, &target, &mut base);
    configure_existing_scope_target(&common, &mut base, &vectors, &entries);
    let executable = add_strict_accounts(&mut base, &common, &vectors, slot, clock_time);
    let snapshot = build_scope_direct_snapshot(&base, &executable, &spec, &target);
    assert!(matches!(
        position_oracle::describe_prices(&req, &snapshot),
        Ok(PriceDemand::DecodeScopePrices(_))
    ));

    let chain_offset = vectors.get("scopePriceChainOffset").as_u64() as usize;
    let twap_offset = vectors.get("scopeTwapChainOffset").as_u64() as usize;
    let feed_offset = vectors.get("scopeFeedOffset").as_u64() as usize;
    let pyth_offset = vectors.get("pythOffset").as_u64() as usize;
    let switchboard_offset = vectors.get("switchboardPriceOffset").as_u64() as usize;
    let oracle_role = role_addr(&common, "oracle");

    let cases: Vec<(&str, Box<dyn Fn(&mut ChainAccount)>)> = vec![
        (
            "spot_all_zero",
            Box::new(move |account| {
                for i in 0..4 {
                    write_u16_at(&mut account.data, chain_offset + i * 2, 0);
                }
            }),
        ),
        (
            "spot_all_max",
            Box::new(move |account| {
                for i in 0..4 {
                    write_u16_at(&mut account.data, chain_offset + i * 2, u16::MAX);
                }
            }),
        ),
        (
            "spot_hole",
            Box::new(move |account| {
                for i in 0..4 {
                    write_u16_at(&mut account.data, chain_offset + i * 2, 0);
                }
                write_u16_at(&mut account.data, chain_offset, 13);
                write_u16_at(&mut account.data, chain_offset + 2, u16::MAX);
                write_u16_at(&mut account.data, chain_offset + 4, u16::MAX);
                write_u16_at(&mut account.data, chain_offset + 6, 0);
            }),
        ),
        (
            "spot_multi_segment",
            Box::new(move |account| {
                write_scope_chain(&mut account.data, chain_offset, 13);
                write_u16_at(&mut account.data, chain_offset + 2, 14);
            }),
        ),
        (
            "spot_index_out_of_table",
            Box::new(move |account| {
                write_scope_chain(&mut account.data, chain_offset, 512);
            }),
        ),
        (
            "twap_all_zero",
            Box::new(move |account| {
                for i in 0..4 {
                    write_u16_at(&mut account.data, twap_offset + i * 2, 0);
                }
            }),
        ),
        (
            "mixed_pyth",
            Box::new(move |_account| {
                let _ = pyth_offset;
            }),
        ),
        (
            "switchboard_present",
            Box::new(move |_account| {
                let _ = switchboard_offset;
            }),
        ),
        (
            "scope_feed_absent",
            Box::new(move |account| {
                account.data[feed_offset..feed_offset + 32].fill(0);
            }),
        ),
    ];
    for (label, mutate) in cases {
        if label == "mixed_pyth" || label == "switchboard_present" {
            continue;
        }
        let mut accounts = base.clone();
        mutate(accounts.get_mut(&target).unwrap());
        let executable = add_strict_accounts(&mut accounts, &common, &vectors, slot, clock_time);
        check_error(label, &accounts, &executable);
    }

    // Mixed Pyth+Scope and Scope+Switchboard configurations are rejected.
    for (label, offset) in [
        ("mixed_pyth", pyth_offset),
        ("switchboard_present", switchboard_offset),
    ] {
        let mut accounts = base.clone();
        write_pubkey_text(
            accounts.get_mut(&target).unwrap().data.as_mut_slice(),
            offset,
            &oracle_role,
        );
        let executable = add_strict_accounts(&mut accounts, &common, &vectors, slot, clock_time);
        check_error(label, &accounts, &executable);
    }
}

#[test]
fn t33_fact_failures_mismatches_and_cross_batch_are_rejected() {
    let common = common_fixture();
    let vectors = scope_vectors();
    let target = role_addr(&common, "target_reserve");
    let obligation = role_addr(&common, "obligation");
    let entries = scope_entries_for(&common);
    let slot = fixture_slot(&common);
    let clock_time = fixture_clock_unix(&common);
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);
    let (feed, _) = configure_existing_scope_target(&common, &mut accounts, &vectors, &entries);
    let executable = add_strict_accounts(&mut accounts, &common, &vectors, slot, clock_time);
    let req = scope_request(
        &common,
        Some(&obligation),
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    let spec = SnapshotSpec::full(&common);
    let snapshot = build_scope_direct_snapshot(&accounts, &executable, &spec, &target);

    // Failed answer reason translation per architecture §11.3.
    for (reason, expected_code) in [
        (
            OracleDecodeFailureReason::InvalidRequest,
            "ContractViolation",
        ),
        (OracleDecodeFailureReason::Incomplete, "SnapshotIncomplete"),
        (OracleDecodeFailureReason::WrongFeed, "PriceInvalid"),
        (OracleDecodeFailureReason::MissingPrice, "PriceInvalid"),
        (OracleDecodeFailureReason::InvalidData, "PriceInvalid"),
        (
            OracleDecodeFailureReason::UnsupportedFormat,
            "UnsupportedConfiguration",
        ),
    ] {
        let answer = OracleDecodeAnswer::Failed(
            OracleDecodeFailure::new(reason, Some(AccountId::new(feed.clone())), None).unwrap(),
        );
        let failure = require_failure(
            plan_scope_case(
                &common,
                &req,
                &snapshot,
                OraclePlanEvidence::DecodeScopePrices(answer),
            ),
            "failed oracle answer",
        );
        assert_eq!(failure.code(), expected_code, "{reason:?}");
    }

    // Forged/swapped/missing facts are rejected against B raw bytes.
    let facts = scope_facts(&feed, slot, &entries);
    let mut swapped_values: Vec<OraclePriceFact> = Vec::new();
    for (index, fact) in facts.facts().iter().enumerate() {
        let other = &facts.facts()[1 - index];
        swapped_values.push(
            OraclePriceFact::new(
                fact.feed().clone(),
                fact.index(),
                other.value(),
                other.exponent(),
                other.last_updated_slot(),
                other.unix_timestamp(),
                slot,
                PositionPlanUsage::SimulationOnly,
            )
            .unwrap(),
        );
    }
    let swapped = OracleFacts::new(
        Network::MainnetBeta,
        slot,
        swapped_values,
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap();
    assert_eq!(
        require_failure(
            plan_scope_case(
                &common,
                &req,
                &snapshot,
                OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(swapped)),
            ),
            "swapped fact values"
        )
        .code(),
        "PriceInvalid"
    );

    let single = OracleFacts::new(
        Network::MainnetBeta,
        slot,
        vec![facts.facts()[0].clone()],
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap();
    assert_eq!(
        require_failure(
            plan_scope_case(
                &common,
                &req,
                &snapshot,
                OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(single)),
            ),
            "missing fact"
        )
        .code(),
        "PriceInvalid"
    );

    let mut forged_facts = facts.facts().to_vec();
    let original = forged_facts[0].clone();
    forged_facts[0] = OraclePriceFact::new(
        original.feed().clone(),
        original.index(),
        original.value() + 1,
        original.exponent(),
        original.last_updated_slot(),
        original.unix_timestamp(),
        slot,
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap();
    let forged = OracleFacts::new(
        Network::MainnetBeta,
        slot,
        forged_facts,
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap();
    assert_eq!(
        require_failure(
            plan_scope_case(
                &common,
                &req,
                &snapshot,
                OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(forged)),
            ),
            "forged fact value"
        )
        .code(),
        "PriceInvalid"
    );

    // Facts from another batch cannot be substituted into this snapshot.
    let wrong_batch_facts = scope_facts(&feed, Slot(slot.0 + 1), &entries);
    let failure = require_failure(
        plan_scope_case(
            &common,
            &req,
            &snapshot,
            OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(wrong_batch_facts)),
        ),
        "cross batch facts",
    );
    assert_eq!(failure.code(), "SnapshotIncomplete");
}

#[test]
fn t33_shared_feed_non_target_failure_and_target_outside_obligation() {
    let common = common_fixture();
    let vectors = scope_vectors();
    let target = role_addr(&common, "target_reserve");
    let obligation = role_addr(&common, "obligation");
    let deposit_reserves = common.get("roles").get("deposit_reserves").as_arr();
    let other_reserve = deposit_reserves[0].as_str().to_string();
    assert_ne!(other_reserve, target);
    let slot = fixture_slot(&common);
    let clock_time = fixture_clock_unix(&common);
    let req = scope_request(
        &common,
        Some(&obligation),
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    let spec = SnapshotSpec::full(&common);
    let feed = vectors.get("feedAddress").as_str().to_string();
    let entries = vec![
        (13, 99_986_626_000_000_000, 17, slot.0 - 20, clock_time - 5),
        (456, 99_979_454, 8, slot.0 - 21, clock_time - 8),
        (175, 99_986_626_000_000_000, 17, slot.0 - 20, clock_time - 5),
        (462, 99_979_454, 8, slot.0 - 21, clock_time - 8),
    ];

    // Two reserves share one feed: describe emits one feed view with all four
    // unique indices; planning consumes the shared facts once and narrows to
    // SimulationOnly.
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);
    configure_scope_reserve(
        accounts.get_mut(&target).unwrap(),
        &vectors,
        &feed,
        13,
        456,
        300,
        180,
        240,
    );
    configure_scope_reserve(
        accounts.get_mut(&other_reserve).unwrap(),
        &vectors,
        &feed,
        175,
        462,
        300,
        180,
        240,
    );
    add_feed_account(
        &mut accounts,
        &vectors,
        &feed,
        scope_feed_bytes(&vectors, &entries),
        slot,
    );
    let executable = add_strict_accounts(&mut accounts, &common, &vectors, slot, clock_time);
    let snapshot = build_scope_direct_snapshot(&accounts, &executable, &spec, &target);
    let decode_input = match position_oracle::describe_prices(&req, &snapshot).unwrap() {
        PriceDemand::DecodeScopePrices(input) => input,
        PriceDemand::NoExternalDecode => panic!("shared Scope feed must request decode"),
    };
    assert_eq!(decode_input.feeds().len(), 1);
    assert_eq!(
        decode_input.feeds()[0]
            .indices()
            .iter()
            .map(|index| index.get())
            .collect::<Vec<_>>(),
        vec![13, 175, 456, 462]
    );
    let facts = scope_facts(&feed, slot, &entries);
    let planned = require_planned(
        plan_scope_case(
            &common,
            &req,
            &snapshot,
            OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(facts)),
        ),
        "shared feed plan",
    );
    assert_eq!(planned.usage(), PositionPlanUsage::SimulationOnly);

    // Non-target reserve stale price still rejects the whole position.
    let stale_feed = Pubkey::new_from_array([0x88; 32]).to_string();
    let mut accounts = accounts.clone();
    configure_scope_reserve(
        accounts.get_mut(&other_reserve).unwrap(),
        &vectors,
        &stale_feed,
        175,
        462,
        300,
        120,
        120,
    );
    accounts.remove(&feed);
    let other_entries = vec![
        (13, 99_986_626_000_000_000, 17, slot.0 - 20, clock_time - 5),
        (456, 99_979_454, 8, slot.0 - 21, clock_time - 8),
        (175, 99_986_626_000_000_000, 17, slot.0 - 20, clock_time - 5),
        (462, 99_979_454, 8, slot.0 - 21, clock_time - 200),
    ];
    let target_feed_entries = &other_entries[..2];
    let main_feed = vectors.get("feedAddress").as_str().to_string();
    let stale_feed_entries = &other_entries[2..];
    add_feed_account(
        &mut accounts,
        &vectors,
        &main_feed,
        scope_feed_bytes(&vectors, target_feed_entries),
        slot,
    );
    add_feed_account(
        &mut accounts,
        &vectors,
        &stale_feed,
        scope_feed_bytes(&vectors, stale_feed_entries),
        slot,
    );
    let executable = add_strict_accounts(&mut accounts, &common, &vectors, slot, clock_time);
    let snapshot = build_scope_direct_snapshot(&accounts, &executable, &spec, &target);
    let combined_entries = vec![
        target_feed_entries[0],
        target_feed_entries[1],
        stale_feed_entries[0],
        stale_feed_entries[1],
    ];
    // Build per-feed facts explicitly.
    let mut all_facts = Vec::new();
    for feed_address in [&main_feed, &stale_feed] {
        let feed_entries: Vec<ScopeEntry> = if feed_address == &main_feed {
            target_feed_entries.to_vec()
        } else {
            stale_feed_entries.to_vec()
        };
        let facts = scope_facts(feed_address, slot, &feed_entries);
        all_facts.extend(facts.facts().to_vec());
    }
    let combined = OracleFacts::new(
        Network::MainnetBeta,
        slot,
        all_facts,
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap();
    let failure = require_failure(
        plan_scope_case(
            &common,
            &req,
            &snapshot,
            OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(combined)),
        ),
        "non-target stale price",
    );
    assert_eq!(failure.code(), "PriceInvalid");
    let _ = combined_entries;
    let _ = stale_feed_entries[0];
}

#[test]
fn t33_pyth_only_snapshot_keeps_no_external_decode_and_execute_allowed() {
    let common = common_fixture();
    let target = role_addr(&common, "target_reserve");
    let obligation = role_addr(&common, "obligation");
    let mut accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut accounts);
    let spec = SnapshotSpec::full(&common);
    let snapshot = build_snapshot(&common, &accounts, &spec, &target);
    let req = scope_request(
        &common,
        Some(&obligation),
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    assert_eq!(
        position_oracle::describe_prices(&req, &snapshot).unwrap(),
        PriceDemand::NoExternalDecode
    );
    let planned = require_planned(
        plan_scope_case(
            &common,
            &req,
            &snapshot,
            OraclePlanEvidence::NoExternalDecode,
        ),
        "pyth compatibility plan",
    );
    assert_eq!(planned.usage(), PositionPlanUsage::ExecuteAllowed);
    // Supplying decoded Scope facts where no Scope role exists is rejected.
    let fake_facts = OracleFacts::new(
        Network::MainnetBeta,
        snapshot.batch().slot(),
        vec![
            OraclePriceFact::new(
                AccountId::new("3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH"),
                OraclePriceIndex::new(13).unwrap(),
                99_986_626_000_000_000,
                17,
                Slot(spec.batch_slot.0 - 1),
                fixture_clock_unix(&common),
                spec.batch_slot,
                PositionPlanUsage::SimulationOnly,
            )
            .unwrap(),
        ],
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap();
    let failure = require_failure(
        plan_scope_case(
            &common,
            &req,
            &snapshot,
            OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(fake_facts)),
        ),
        "unexpected scope facts on pyth snapshot",
    );
    assert_eq!(failure.code(), "PriceInvalid");
}

// ------------------------- T42 stale/Farm account validation -------------------------

#[derive(Clone)]
struct T40Material {
    addresses: Vec<String>,
    owners: BTreeMap<String, String>,
    lamports: BTreeMap<String, u64>,
    data: BTreeMap<String, Vec<u8>>,
    executable: BTreeSet<String>,
}

impl T40Material {
    fn load() -> Self {
        let raw =
            load_json("../../../fixtures/rpc/position-farm-mainnet/raw/farm-batch-capture.json");
        let exchanges = raw.get("exchanges").as_arr();
        let gma = exchanges
            .iter()
            .find(|exchange| exchange.get("method").as_str() == "getMultipleAccounts")
            .expect("T40 final getMultipleAccounts exchange");
        let params = gma.get("params").as_arr();
        let addresses: Vec<String> = params[0]
            .as_arr()
            .iter()
            .map(|value| value.as_str().to_string())
            .collect();
        let values = gma.get("response").get("result").get("value").as_arr();
        assert_eq!(addresses.len(), values.len());
        let mut owners = BTreeMap::new();
        let mut lamports = BTreeMap::new();
        let mut data = BTreeMap::new();
        let mut executable = BTreeSet::new();
        for (address, value) in addresses.iter().zip(values) {
            let owner = value.get("owner").as_str().to_string();
            let lamport = value.get("lamports").as_u64();
            let encoded = value.get("data").as_arr()[0].as_str();
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .expect("T40 account base64");
            if value.get("executable").as_bool() {
                executable.insert(address.clone());
            }
            owners.insert(address.clone(), owner);
            lamports.insert(address.clone(), lamport);
            data.insert(address.clone(), bytes);
        }
        Self {
            addresses,
            owners,
            lamports,
            data,
            executable,
        }
    }

    fn snapshot(&self, address: &str) -> PositionAccountSnapshot {
        PositionAccountSnapshot::with_executable(
            AccountId::new(address.to_string()),
            AccountId::new(self.owners.get(address).expect("owner").clone()),
            *self.lamports.get(address).expect("lamports"),
            self.executable.contains(address),
            self.data.get(address).expect("data").clone(),
        )
        .expect("T40 snapshot account")
    }

    fn snapshots(&self) -> BTreeMap<String, PositionAccountSnapshot> {
        self.addresses
            .iter()
            .map(|address| (address.clone(), self.snapshot(address)))
            .collect()
    }

    fn chain_accounts(&self, slot: Slot) -> BTreeMap<String, ChainAccount> {
        self.addresses
            .iter()
            .map(|address| {
                (
                    address.clone(),
                    ChainAccount {
                        address: AccountId::new(address.clone()),
                        owner: AccountId::new(self.owners.get(address).expect("owner").clone()),
                        data: self.data.get(address).expect("data").clone(),
                        slot: Some(slot),
                    },
                )
            })
            .collect()
    }

    fn set_owner(&mut self, address: &str, owner: &str) {
        self.owners.insert(address.to_string(), owner.to_string());
    }

    fn set_data(&mut self, address: &str, data: Vec<u8>) {
        self.data.insert(address.to_string(), data);
    }

    fn token_account_data_mut(&mut self, address: &str) -> &mut Vec<u8> {
        self.data.get_mut(address).expect("T40 account data")
    }

    fn remove_account(&mut self, address: &str) {
        self.addresses.retain(|entry| entry != address);
        self.owners.remove(address);
        self.lamports.remove(address);
        self.data.remove(address);
        self.executable.remove(address);
    }

    fn swap_data(&mut self, first: &str, second: &str) {
        let first_data = self.data.get(first).expect("first data").clone();
        let second_data = self.data.get(second).expect("second data").clone();
        self.data.insert(first.to_string(), second_data);
        self.data.insert(second.to_string(), first_data);
    }

    fn set_executable(&mut self, address: &str, executable: bool) {
        if executable {
            self.executable.insert(address.to_string());
        } else {
            self.executable.remove(address);
        }
    }
}

fn t40_manifest() -> Json {
    load_json("../../../fixtures/rpc/position-farm-mainnet/manifest.json")
}

fn t40_expected() -> Json {
    load_json("../../../fixtures/rpc/position-farm-mainnet/expected-corrected.json")
}

fn t40_role(manifest: &Json, role: &str) -> String {
    manifest.get("roles").get(role).as_str().to_string()
}

fn t40_slot(manifest: &Json, key: &str) -> Slot {
    Slot(manifest.get("slots").get(key).as_u64())
}

fn t40_request(manifest: &Json, action: PositionAction) -> PositionRequest {
    PositionRequest::new(
        Scope::new("t42-farm", Network::MainnetBeta),
        Some(WalletAddress::parse(t40_role(manifest, "payerWallet").as_str()).unwrap()),
        AccountId::new(t40_role(manifest, "market")),
        Some(AccountId::new(t40_role(manifest, "obligation"))),
        AccountId::new(t40_role(manifest, "usdcReserve")),
        action,
        PositionMode::Simulate,
    )
    .unwrap()
}

fn t40_run_read(
    manifest: &Json,
    material: &T40Material,
    action: PositionAction,
    scan_slot: Slot,
    exploration_slot: Slot,
    batch_slot: Slot,
) -> (
    PositionTaskResult<PositionSnapshot>,
    Vec<PositionBatchInput>,
) {
    t40_run_read_split(
        manifest,
        material,
        material,
        action,
        scan_slot,
        exploration_slot,
        batch_slot,
    )
}

fn t40_run_read_split(
    manifest: &Json,
    exploration_material: &T40Material,
    batch_material: &T40Material,
    action: PositionAction,
    scan_slot: Slot,
    exploration_slot: Slot,
    batch_slot: Slot,
) -> (
    PositionTaskResult<PositionSnapshot>,
    Vec<PositionBatchInput>,
) {
    let request = t40_request(manifest, action);
    let input = PositionReadInput::new(request, None).unwrap();
    let obligation = t40_role(manifest, "obligation");
    let source_accounts = exploration_material.chain_accounts(exploration_slot);
    let obligation_account = source_accounts
        .get(&obligation)
        .cloned()
        .expect("T40 obligation");
    let mut source = ScriptedObservedSource::new(
        source_accounts,
        [
            scan_page(scan_slot, vec![obligation_account.clone()]),
            scan_page(scan_slot, vec![obligation_account]),
        ],
        exploration_slot,
    );
    let snapshots = batch_material.snapshots();
    let mut batch_source = ScriptedBatchSource::new(move |batch_input, _| {
        batch_from_snapshot_accounts(&snapshots, batch_slot, batch_input)
    });
    let outcome = run_snapshot_input(
        &mut source,
        &input,
        genesis_id(),
        Timestamp::from_millis((t40_slot(manifest, "B").0 as i64) * 1000),
        |batch_input| batch_source.read_batch(batch_input),
    );
    let calls = batch_source.calls.clone();
    (outcome, calls)
}

fn t40_verify_direct(
    manifest: &Json,
    snapshot: &PositionSnapshot,
    action: PositionAction,
    side: layout::farm_layout::FarmSide,
) -> Result<ObservedSelection, PositionError> {
    let request = t40_request(manifest, action);
    verify_observed_selection_with_side(
        &ObservedSelectionRequest {
            snapshot,
            wallet: request.wallet().expect("wallet"),
            market: request.market(),
            requested_obligation: request.obligation(),
            target_reserve: request.reserve(),
            target_requires_referrer_state: matches!(action, PositionAction::Borrow(_)),
            allow_create_new: matches!(action, PositionAction::Deposit(_)),
        },
        Some(side),
    )
}

fn write_u128_at(data: &mut [u8], offset: usize, value: u128) {
    data[offset..offset + 16].copy_from_slice(&value.to_le_bytes());
}

fn t40_assert_rejected(
    manifest: &Json,
    material: &T40Material,
    action: PositionAction,
    expected_code: &str,
    label: &str,
) -> Vec<PositionBatchInput> {
    let (outcome, calls) = t40_run_read(
        manifest,
        material,
        action,
        t40_slot(manifest, "S"),
        t40_slot(manifest, "F"),
        t40_slot(manifest, "B"),
    );
    let failure = require_snapshot_failure(outcome, label);
    assert_eq!(failure.code(), expected_code, "{label}");
    calls
}

#[test]
fn t42_stale_farm_account_contract_and_t40_vector() {
    let manifest = t40_manifest();
    let expected = t40_expected();
    let roles = T40Material::load();
    let payer = t40_role(&manifest, "payerWallet");
    let market = t40_role(&manifest, "market");
    let obligation = t40_role(&manifest, "obligation");
    let target_reserve = t40_role(&manifest, "usdcReserve");
    let non_target_reserve = t40_role(&manifest, "debtReserve");
    let farms_program = t40_role(&manifest, "farmsProgram");
    let target_farm = t40_role(&manifest, "usdcFarmState");
    let non_target_farm = t40_role(&manifest, "cbbtcCollateralFarmState");
    let user_state = t40_role(&manifest, "usdcUserState");
    let clock = t40_role(&manifest, "clock");
    let scope_feed = t40_role(&manifest, "scopeFeed");
    let token_program = token_program_text();
    let s = t40_slot(&manifest, "S");
    let f = t40_slot(&manifest, "F");
    let b = t40_slot(&manifest, "B");
    let deposit = PositionAction::deposit(100).unwrap();
    let repay = PositionAction::repay(100).unwrap();
    let borrow = PositionAction::borrow(100).unwrap();
    let side_collateral = layout::farm_layout::FarmSide::for_action(deposit);
    let side_debt = layout::farm_layout::FarmSide::for_action(repay);

    // ------------------------------ counterexamples ------------------------------

    // Wrong side / target debt Farm configuration is rejected even with T40
    // stale 111 on the Scope path.
    let mut debt_target = roles.clone();
    write_pubkey_text(
        debt_target.token_account_data_mut(&target_reserve),
        96,
        &non_target_farm,
    );
    t40_assert_rejected(
        &manifest,
        &debt_target,
        deposit,
        "UnsupportedConfiguration",
        "target debt farm configured on deposit",
    );
    t40_assert_rejected(
        &manifest,
        &debt_target,
        repay,
        "UnsupportedConfiguration",
        "target debt farm configured on repay",
    );
    t40_assert_rejected(
        &manifest,
        &debt_target,
        borrow,
        "UnsupportedConfiguration",
        "target debt farm configured on borrow",
    );

    // Non-target configured FarmState is a validated role (no UserState/roles),
    // so its bump/owner/length/totals/delegated state reject too.
    let mut bad = roles.clone();
    write_u64(
        bad.token_account_data_mut(&non_target_farm),
        layout::farm_layout::FARM_VAULTS_AUTHORITY_BUMP_OFFSET,
        253,
    );
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "non-target farm authority bump",
    );

    // Target FarmState counterexamples: owner, executable, length,
    // discriminator, authority PDA/bump, primary/secondary delegate, delegated,
    // frozen, invalid flags/time unit/reward count, totals.
    let mut bad = roles.clone();
    bad.set_owner(&target_farm, &program_text());
    t40_assert_rejected(&manifest, &bad, deposit, "SnapshotIncomplete", "farm owner");

    let mut bad = roles.clone();
    bad.set_executable(&target_farm, true);
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "farm executable",
    );

    for (label, length) in [("farm short", 8_335usize), ("farm long", 8_337usize)] {
        let mut bad = roles.clone();
        bad.token_account_data_mut(&target_farm).resize(length, 0);
        t40_assert_rejected(&manifest, &bad, deposit, "SnapshotIncomplete", label);
    }

    let mut bad = roles.clone();
    bad.token_account_data_mut(&target_farm)[0] ^= 0xff;
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "farm discriminator",
    );

    let mut bad = roles.clone();
    write_u64(
        bad.token_account_data_mut(&target_farm),
        layout::farm_layout::FARM_VAULTS_AUTHORITY_BUMP_OFFSET,
        253,
    );
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "farm authority bump",
    );

    let mut bad = roles.clone();
    write_pubkey_text(
        bad.token_account_data_mut(&target_farm),
        layout::farm_layout::FARM_VAULTS_AUTHORITY_OFFSET,
        &non_target_farm,
    );
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "farm authority pda",
    );

    let mut bad = roles.clone();
    write_pubkey_text(
        bad.token_account_data_mut(&target_farm),
        layout::farm_layout::FARM_DELEGATE_AUTHORITY_OFFSET,
        &payer,
    );
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "farm primary delegate authority",
    );

    let mut bad = roles.clone();
    write_pubkey_text(
        bad.token_account_data_mut(&target_farm),
        layout::farm_layout::FARM_SECOND_DELEGATED_AUTHORITY_OFFSET,
        &payer,
    );
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "farm secondary delegate authority",
    );

    let mut bad = roles.clone();
    bad.token_account_data_mut(&target_farm)[layout::farm_layout::FARM_DELEGATED_OFFSET] = 0;
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "farm not delegated",
    );

    let mut bad = roles.clone();
    bad.token_account_data_mut(&target_farm)[layout::farm_layout::FARM_DELEGATED_OFFSET] = 2;
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "farm delegated invalid flag",
    );

    let mut bad = roles.clone();
    bad.token_account_data_mut(&target_farm)[layout::farm_layout::FARM_FROZEN_OFFSET] = 1;
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "farm frozen",
    );

    let mut bad = roles.clone();
    bad.token_account_data_mut(&target_farm)[layout::farm_layout::FARM_TIME_UNIT_OFFSET] = 2;
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "farm time unit",
    );

    let mut bad = roles.clone();
    write_u64(
        bad.token_account_data_mut(&target_farm),
        layout::farm_layout::FARM_NUM_REWARD_TOKENS_OFFSET,
        11,
    );
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "farm reward token count",
    );

    let mut bad = roles.clone();
    let old_total = {
        let data = bad.token_account_data_mut(&target_farm);
        let offset = layout::farm_layout::FARM_TOTAL_STAKED_AMOUNT_OFFSET;
        let value = u64::from_le_bytes(data[offset..offset + 8].try_into().unwrap());
        write_u64(data, offset, value + 1);
        value
    };
    assert!(old_total > 0);
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "farm totals mismatch",
    );

    let mut bad = roles.clone();
    write_u128_at(
        bad.token_account_data_mut(&target_farm),
        layout::farm_layout::FARM_TOTAL_ACTIVE_STAKE_SCALED_OFFSET,
        u128::from(u64::MAX) + 1,
    );
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "farm active total overflow",
    );

    // UserState counterexamples: owner, executable, length, discriminator,
    // PDA bump/farm identity/owner/delegated/delegatee/active stake overflow.
    let mut bad = roles.clone();
    bad.set_owner(&user_state, &program_text());
    t40_assert_rejected(&manifest, &bad, deposit, "SnapshotIncomplete", "user owner");

    let mut bad = roles.clone();
    bad.set_executable(&user_state, true);
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "user executable",
    );

    for (label, length) in [("user short", 919usize), ("user long", 921usize)] {
        let mut bad = roles.clone();
        bad.token_account_data_mut(&user_state).resize(length, 0);
        t40_assert_rejected(&manifest, &bad, deposit, "SnapshotIncomplete", label);
    }

    let mut bad = roles.clone();
    bad.token_account_data_mut(&user_state)[0] ^= 0xff;
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "user discriminator",
    );

    let mut bad = roles.clone();
    write_u64(
        bad.token_account_data_mut(&user_state),
        layout::farm_layout::USER_BUMP_OFFSET,
        253,
    );
    t40_assert_rejected(&manifest, &bad, deposit, "SnapshotIncomplete", "user bump");

    let mut bad = roles.clone();
    write_pubkey_text(
        bad.token_account_data_mut(&user_state),
        layout::farm_layout::USER_FARM_STATE_OFFSET,
        &non_target_farm,
    );
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "user farm_state",
    );

    let mut bad = roles.clone();
    write_pubkey_text(
        bad.token_account_data_mut(&user_state),
        layout::farm_layout::USER_OWNER_OFFSET,
        &market,
    );
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "user owner pubkey",
    );

    let mut bad = roles.clone();
    bad.token_account_data_mut(&user_state)[layout::farm_layout::USER_DELEGATED_OFFSET] = 0;
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "user not delegated",
    );

    let mut bad = roles.clone();
    write_pubkey_text(
        bad.token_account_data_mut(&user_state),
        layout::farm_layout::USER_DELEGATEE_OFFSET,
        &payer,
    );
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "user delegatee",
    );

    let mut bad = roles.clone();
    write_u128_at(
        bad.token_account_data_mut(&user_state),
        layout::farm_layout::USER_ACTIVE_STAKE_SCALED_OFFSET,
        u128::from(u64::MAX) + 1,
    );
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "user active overflow",
    );

    // Same-address side swap: swap the two FarmState payloads at their
    // existing addresses; stored authority bump/data no longer matches address.
    let mut bad = roles.clone();
    bad.swap_data(&target_farm, &non_target_farm);
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "same address side swap",
    );

    // Duplicate alias: point non-target config at the target FarmState address.
    let mut bad = roles.clone();
    write_pubkey_text(
        bad.token_account_data_mut(&non_target_reserve),
        64,
        &target_farm,
    );
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "UnsupportedConfiguration",
        "duplicate farm alias",
    );

    // Farms program and payer account validation.
    let mut bad = roles.clone();
    bad.set_owner(&farms_program, &program_text());
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "farms program owner",
    );
    let mut bad = roles.clone();
    bad.set_executable(&farms_program, false);
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "farms program not executable",
    );
    for (label, length) in [("program short", 35usize), ("program long", 37usize)] {
        let mut bad = roles.clone();
        bad.token_account_data_mut(&farms_program).resize(length, 0);
        t40_assert_rejected(&manifest, &bad, deposit, "SnapshotIncomplete", label);
    }
    let mut bad = roles.clone();
    bad.remove_account(&farms_program);
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "farms program null",
    );
    let mut bad = roles.clone();
    bad.remove_account(&payer);
    t40_assert_rejected(&manifest, &bad, deposit, "SnapshotIncomplete", "payer null");
    let mut bad = roles.clone();
    bad.set_executable(&payer, true);
    t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "payer executable",
    );

    // Explicit null FarmState/UserState is rejected, but exploration still
    // demands the derived address; the batch null is the only absence marker.
    let mut bad = roles.clone();
    bad.remove_account(&target_farm);
    let calls = t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "target farm null",
    );
    assert!(
        calls
            .first()
            .unwrap()
            .demand()
            .addresses()
            .iter()
            .any(|address| address.as_str() == target_farm.as_str())
    );
    let mut bad = roles.clone();
    bad.remove_account(&user_state);
    let calls = t40_assert_rejected(
        &manifest,
        &bad,
        deposit,
        "SnapshotIncomplete",
        "user state null",
    );
    assert!(
        calls
            .first()
            .unwrap()
            .demand()
            .addresses()
            .iter()
            .any(|address| address.as_str() == user_state.as_str()),
        "derived UserState PDA must be demanded even when B returns null"
    );

    // Batch read failure must not be treated as an explicit null FarmState;
    // it fails as incomplete evidence before any verification success.
    let request = t40_request(&manifest, deposit);
    let input = PositionReadInput::new(request, None).unwrap();
    let source_accounts = roles.chain_accounts(f);
    let obligation_account = source_accounts.get(&obligation).cloned().unwrap();
    let mut source =
        ScriptedObservedSource::new(source_accounts, [scan_page(s, vec![obligation_account])], f);
    let mut failed_batch = ScriptedBatchSource::new(move |_input, _| {
        PositionTaskResult::Failed(PositionFailure::new(PositionError::SnapshotIncomplete))
    });
    let outcome = run_snapshot_input(
        &mut source,
        &input,
        genesis_id(),
        Timestamp::from_millis((b.0 as i64) * 1000),
        |batch_input| failed_batch.read_batch(batch_input),
    );
    assert_eq!(
        require_snapshot_failure(outcome, "batch read failure").code(),
        "SnapshotIncomplete"
    );
    assert_eq!(failed_batch.calls.len(), 1);
    assert!(
        failed_batch.calls[0]
            .demand()
            .addresses()
            .iter()
            .any(|address| address.as_str() == user_state.as_str())
    );

    // B values, not exploration values, are authoritative (cross-batch):
    // mutated exploration FarmState still succeeds when B is correct.
    let mut mutated_exploration = roles.clone();
    write_u64(
        mutated_exploration.token_account_data_mut(&target_farm),
        layout::farm_layout::FARM_VAULTS_AUTHORITY_BUMP_OFFSET,
        1,
    );
    let (outcome, _) =
        t40_run_read_split(&manifest, &mutated_exploration, &roles, deposit, s, f, b);
    assert!(matches!(outcome, PositionTaskResult::Completed(_)));

    let make_non_scope = |material: &mut T40Material| {
        for reserve in [&target_reserve, &non_target_reserve] {
            let data = material.token_account_data_mut(reserve);
            data[5112..5144].fill(0);
            data[5160..5224].fill(0);
            write_pubkey_text(data, 5224, &market);
        }
    };
    let mut non_scope = roles.clone();
    make_non_scope(&mut non_scope);
    t40_assert_rejected(
        &manifest,
        &non_scope,
        deposit,
        "ObligationStale",
        "non-Scope stale obligation",
    );
    non_scope.token_account_data_mut(&obligation)[24] = 0;
    t40_assert_rejected(
        &manifest,
        &non_scope,
        deposit,
        "ReserveStale",
        "non-Scope stale reserve",
    );
    for reserve in [&target_reserve, &non_target_reserve] {
        non_scope.token_account_data_mut(reserve)[24] = 0;
    }
    t40_assert_rejected(
        &manifest,
        &non_scope,
        deposit,
        "CollateralStakedInFarm",
        "non-Scope farm config keeps old rejection",
    );

    let mut mixed_stale = roles.clone();
    mixed_stale.token_account_data_mut(&obligation)[24] = 0;
    mixed_stale.token_account_data_mut(&non_target_reserve)[24] = 0;
    {
        let data = mixed_stale.token_account_data_mut(&target_reserve);
        data[5112..5144].fill(0);
        data[5160..5224].fill(0);
        write_pubkey_text(data, 5224, &market);
        data[24] = 1;
    }
    t40_assert_rejected(
        &manifest,
        &mixed_stale,
        deposit,
        "ReserveStale",
        "stale Pyth cannot ride Scope",
    );

    let mut missing_clock = roles.clone();
    missing_clock.remove_account(&clock);
    t40_assert_rejected(
        &manifest,
        &missing_clock,
        deposit,
        "SnapshotIncomplete",
        "missing clock batch",
    );

    let window32 = Slot(b.0 - 32);
    let (outcome, calls) = t40_run_read(&manifest, &roles, deposit, window32, window32, b);
    assert!(
        matches!(outcome, PositionTaskResult::Completed(_)),
        "B-S=32 should succeed"
    );
    assert_eq!(calls.len(), 1);
    let window33 = Slot(b.0 - 33);
    let (outcome, calls) = t40_run_read(&manifest, &roles, deposit, window33, window33, b);
    assert_eq!(
        require_snapshot_failure(outcome, "B-S=33").code(),
        "SnapshotIncomplete"
    );
    assert_eq!(calls.len(), 2);

    // ------------------------------ positive evidence ------------------------------

    for action in [
        PositionAction::deposit(100).unwrap(),
        PositionAction::withdraw_collateral(100).unwrap(),
        PositionAction::repay(100).unwrap(),
        PositionAction::borrow(100).unwrap(),
    ] {
        let side = layout::farm_layout::FarmSide::for_action(action);
        let (outcome, calls) = t40_run_read(&manifest, &roles, action, s, f, b);
        let snapshot = match outcome {
            PositionTaskResult::Completed(snapshot) => snapshot,
            PositionTaskResult::Failed(failure) => panic!(
                "T40 vector should succeed for {action:?}: {} ({:?})",
                failure.code(),
                failure.error()
            ),
        };
        assert_eq!(calls.len(), 1);
        let demand = &snapshot.batch().demand().addresses();
        let demanded: BTreeSet<&str> = demand.iter().map(AccountId::as_str).collect();
        assert!(
            demand.len() <= 100,
            "extension demand stays within RPC batch cap"
        );
        assert!(demanded.contains(farms_program.as_str()));
        assert!(demanded.contains(payer.as_str()));
        assert!(demanded.contains(clock.as_str()));
        assert!(demanded.contains(scope_feed.as_str()));
        assert!(demanded.contains(token_program.as_str()));
        match side {
            layout::farm_layout::FarmSide::Collateral => {
                assert_eq!(demand.len(), 23);
                assert!(demanded.contains(target_farm.as_str()));
                assert!(demanded.contains(user_state.as_str()));
                assert!(demanded.contains(non_target_farm.as_str()));
            }
            layout::farm_layout::FarmSide::Debt => {
                assert_eq!(demand.len(), 20);
                assert!(!demanded.contains(target_farm.as_str()));
                assert!(!demanded.contains(user_state.as_str()));
                assert!(!demanded.contains(non_target_farm.as_str()));
            }
        }
        let selection = t40_verify_direct(&manifest, &snapshot, action, side)
            .expect("verified T40 farm snapshot");
        match selection {
            ObservedSelection::Existing(observed) => {
                assert!(observed.farm.extension_active);
                assert_eq!(
                    observed.farm.farms_program.expect("farms program"),
                    layout::farm_layout::farms_program_key()
                );
                assert_eq!(
                    observed.farm.payer_wallet.expect("payer"),
                    Pubkey::from_str(&payer).unwrap()
                );
                match side {
                    layout::farm_layout::FarmSide::Collateral => {
                        let farm_state = observed.farm.target_farm_state.expect("target farm");
                        let expected_farm = expected.get("farm").get("usdcFarmState");
                        assert_eq!(
                            farm_state.address.to_string(),
                            expected_farm.get("address").as_str()
                        );
                        assert_eq!(
                            farm_state.farm_vaults_authority.to_string(),
                            expected_farm.get("authorityPda").as_str()
                        );
                        assert_eq!(
                            u64::from(farm_state.farm_vaults_authority_bump),
                            expected_farm.get("authorityPdaBump").as_u64()
                        );
                        assert_eq!(
                            farm_state.delegate_authority.to_string(),
                            expected_farm.get("delegateAuthority").as_str()
                        );
                        assert_eq!(
                            farm_state.total_staked_amount.to_string(),
                            expected_farm.get("totalStakedAmount").as_str()
                        );
                        assert_eq!(
                            farm_state.total_active_stake_scaled.to_string(),
                            expected_farm.get("totalActiveStakeScaled").as_str()
                        );
                        assert_eq!(observed.farm.non_target_farm_states.len(), 1);
                        let non_target_state = &observed.farm.non_target_farm_states[0];
                        let expected_btc = expected.get("farm").get("cbBtcFarmState");
                        assert_eq!(
                            non_target_state.address.to_string(),
                            expected_btc.get("address").as_str()
                        );
                        assert_eq!(
                            non_target_state.total_staked_amount.to_string(),
                            expected_btc.get("totalStakedAmount").as_str()
                        );
                        assert_eq!(
                            non_target_state.farm_vaults_authority.to_string(),
                            expected_btc.get("authorityPda").as_str()
                        );
                        let user = observed.farm.target_user_state.expect("target user");
                        let expected_user = expected.get("farm").get("usdcUserState");
                        assert_eq!(
                            user.address.to_string(),
                            expected_user.get("address").as_str()
                        );
                        assert_eq!(user.address.to_string(), user_state);
                        assert_eq!(user.farm_state.to_string(), target_farm);
                        assert_eq!(user.owner.to_string(), payer);
                        assert_eq!(user.delegatee.to_string(), obligation);
                        assert_eq!(u64::from(user.bump), expected_user.get("bump").as_u64());
                        assert_eq!(
                            user.active_stake_scaled.to_string(),
                            expected_user.get("activeStake").as_str()
                        );
                    }
                    layout::farm_layout::FarmSide::Debt => {
                        assert!(observed.farm.target_farm_state.is_none());
                        assert!(observed.farm.non_target_farm_states.is_empty());
                        assert!(observed.farm.target_user_state.is_none());
                    }
                }
            }
            ObservedSelection::CreateNew(_) => {
                panic!("existing T40 obligation must select existing")
            }
        }
    }

    let mut old_flags = roles.clone();
    let old_price_target = old_flags.token_account_data_mut(&target_reserve);
    old_price_target[24] = 1;
    old_price_target[25] = 0;
    write_u64(old_price_target, 248, 0);
    let old_obligation = old_flags.token_account_data_mut(&obligation);
    old_obligation[25] = 0;
    let (outcome, _) = t40_run_read(&manifest, &old_flags, deposit, s, f, b);
    assert!(
        matches!(outcome, PositionTaskResult::Completed(_)),
        "old price/flags must not block extension B validation"
    );

    assert_eq!(side_collateral, layout::farm_layout::FarmSide::Collateral);
    assert_eq!(side_debt, layout::farm_layout::FarmSide::Debt);
}

// ------------------- Verified-market Scope execution allowlist -------------------

fn btu_fixture_accounts() -> (
    BTreeMap<String, ChainAccount>,
    BTreeSet<String>,
    u64,
    u64,
    u64,
) {
    let root = load_json("../../../fixtures/rpc/position-btu-mainnet/withdraw-100.json");
    let gma = root
        .get("exchanges")
        .as_arr()
        .iter()
        .find(|exchange| exchange.get("method").as_str() == "getMultipleAccounts")
        .expect("BTU getMultipleAccounts");
    let addresses = gma.get("params").as_arr()[0].as_arr();
    let values = gma.get("result").get("value").as_arr();
    let batch_slot = gma.get("result").get("context").get("slot").as_u64();
    let slots = root.get("slots");
    let scan_slot = slots.get("scanSlot").as_u64();
    let floor_slot = slots.get("F").as_u64();
    let mut accounts = BTreeMap::new();
    let mut executable = BTreeSet::new();
    for (address, value) in addresses.iter().zip(values) {
        let address = address.as_str().to_string();
        let owner = value.get("owner").as_str().to_string();
        let encoded = value.get("data").as_arr()[0].as_str();
        let data = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .expect("BTU data base64");
        if value.get("executable").as_bool() {
            executable.insert(address.clone());
        }
        accounts.insert(
            address.clone(),
            chain_account(&address, &owner, data, Slot(batch_slot)),
        );
    }
    (accounts, executable, scan_slot, floor_slot, batch_slot)
}

fn build_btu_snapshot(
    accounts: &BTreeMap<String, ChainAccount>,
    executable: &BTreeSet<String>,
    scan_slot: u64,
    floor_slot: u64,
    batch_slot: u64,
) -> PositionSnapshot {
    const MARKET: &str = "Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk";
    const OBLIGATION: &str = "2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw";
    const RESERVE: &str = "5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR";
    const WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
    let mut present: Vec<PositionAccountSnapshot> = accounts
        .values()
        .map(|account| {
            PositionAccountSnapshot::with_executable(
                account.address.clone(),
                account.owner.clone(),
                1_000_000,
                executable.contains(account.address.as_str()),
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
    let scan = ScanEvidence::new(
        AccountId::new(program_text()),
        Slot(scan_slot),
        vec![Slot(scan_slot)],
        vec![AccountId::new(OBLIGATION)],
        Vec::new(),
        true,
        true,
    )
    .unwrap();
    let demand = AccountDemand::new(Some(Slot(floor_slot)), addresses).unwrap();
    let batch = ObservedBatch::new(
        demand,
        Slot(scan_slot),
        None,
        Slot(batch_slot),
        Slot(floor_slot),
        entries,
    )
    .unwrap();
    let chain = PositionChainContext::new(
        Network::MainnetBeta,
        genesis_id(),
        Slot(batch_slot),
        None,
        Some(Timestamp::from_millis((batch_slot as i64) * 1000)),
        Timestamp::from_millis((batch_slot as i64) * 1000),
    )
    .unwrap();
    PositionSnapshot::with_observed(
        Scope::new("btu-verified", Network::MainnetBeta),
        chain,
        scan,
        batch,
        WalletAddress::parse(WALLET).unwrap(),
        AccountId::new(MARKET),
        Some(AccountId::new(OBLIGATION)),
        AccountId::new(RESERVE),
    )
    .unwrap()
}

fn btu_spot_facts(accounts: &BTreeMap<String, ChainAccount>, batch_slot: Slot) -> OracleFacts {
    const FEED: &str = "3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH";
    let feed_account = accounts.get(FEED).expect("BTU Scope feed");
    let offset = 40 + 56 * 13usize;
    let read = |field: usize| -> u64 {
        u64::from_le_bytes(
            feed_account.data[offset + field..offset + field + 8]
                .try_into()
                .unwrap(),
        )
    };
    let fact = OraclePriceFact::new(
        AccountId::new(FEED),
        OraclePriceIndex::new(13).unwrap(),
        read(0),
        read(8),
        Slot(read(16)),
        read(24),
        batch_slot,
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap();
    let feed_address = AccountId::new(FEED);
    let view = OracleFeedView::new(
        feed_address.clone(),
        feed_account.address.clone(),
        feed_account.owner.clone(),
        false,
        feed_account.data.clone(),
        vec![OraclePriceIndex::new(13).unwrap()],
    )
    .unwrap();
    let decode_input =
        OracleDecodeInput::new(Network::MainnetBeta, batch_slot, vec![view]).unwrap();
    OracleFacts::new(
        Network::MainnetBeta,
        batch_slot,
        vec![fact],
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap()
    .with_decoder_evidence(&decode_input)
}

#[test]
fn verified_btu_market_scope_plan_is_execute_allowed_but_unverified_market_stays_simulation_only() {
    const MARKET: &str = "Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk";
    const OBLIGATION: &str = "2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw";
    const RESERVE: &str = "5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR";
    const WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";

    let common = common_fixture();
    let (accounts, executable, scan_slot, floor_slot, batch_slot) = btu_fixture_accounts();
    let snapshot = build_btu_snapshot(&accounts, &executable, scan_slot, floor_slot, batch_slot);
    let request = PositionRequest::new(
        snapshot.scope().clone(),
        Some(WalletAddress::parse(WALLET).unwrap()),
        AccountId::new(MARKET),
        Some(AccountId::new(OBLIGATION)),
        AccountId::new(RESERVE),
        PositionAction::withdraw_collateral(100).unwrap(),
        PositionMode::Simulate,
    )
    .unwrap();
    let facts = btu_spot_facts(&accounts, Slot(batch_slot));
    let evidence =
        OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(facts.clone()));
    let planned = require_planned(
        plan_scope_case(&common, &request, &snapshot, evidence),
        "verified BTU Scope withdraw",
    );
    assert_eq!(planned.usage(), PositionPlanUsage::ExecuteAllowed);
    assert!(
        planned
            .plan()
            .instructions()
            .iter()
            .any(|instruction| instruction.kind()
                == uniclaviger_data::write::InstructionKind::RefreshObligation),
        "stale obligation refresh is part of the executable plan"
    );

    // The same reviewed market/reserve remains executable once the obligation
    // is no longer stale (the ordinary non-stale path).
    let mut fresh_accounts = accounts.clone();
    fresh_accounts
        .get_mut(OBLIGATION)
        .expect("BTU obligation account")
        .data[24] = 0;
    fresh_accounts.remove("FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr");
    let mut fresh_executable = executable.clone();
    fresh_executable.remove("FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr");
    let fresh_snapshot = build_btu_snapshot(
        &fresh_accounts,
        &fresh_executable,
        scan_slot,
        floor_slot,
        batch_slot,
    );
    let fresh_facts = btu_spot_facts(&fresh_accounts, Slot(batch_slot));
    let fresh_planned = require_planned(
        plan_scope_case(
            &common,
            &request,
            &fresh_snapshot,
            OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(fresh_facts)),
        ),
        "fresh verified BTU Scope withdraw",
    );
    assert_eq!(fresh_planned.usage(), PositionPlanUsage::ExecuteAllowed);

    // Selection-level policy boundaries: the reviewed pair is accepted, while
    // Farm configuration, TWAP re-enablement, feed substitution, and Scope
    // shape changes are never unlocked.
    let selection = verify_observed_selection_with_side(
        &ObservedSelectionRequest {
            snapshot: &snapshot,
            wallet: request.wallet().unwrap(),
            market: request.market(),
            requested_obligation: request.obligation(),
            target_reserve: request.reserve(),
            target_requires_referrer_state: false,
            allow_create_new: false,
        },
        Some(layout::farm_layout::FarmSide::Collateral),
    )
    .unwrap();
    assert!(position_scope_policy::verified_scope_execution_allowed(
        &snapshot, &selection
    ));
    let ObservedSelection::Existing(observed) = selection.clone() else {
        panic!("expected existing selection");
    };
    let mut farm_configured = observed.clone();
    farm_configured.position.reserves[0].reserve.farm_collateral =
        Some("JAvnB9AKtgPsTEoKmn24Bq64UMoYcrtWtq42HHBdsPkh".to_string());
    assert!(!position_scope_policy::verified_scope_execution_allowed(
        &snapshot,
        &ObservedSelection::Existing(farm_configured)
    ));
    let mut twap_enabled = observed.clone();
    twap_enabled.position.reserves[0]
        .reserve
        .max_twap_divergence_bps = 300;
    assert!(!position_scope_policy::verified_scope_execution_allowed(
        &snapshot,
        &ObservedSelection::Existing(twap_enabled)
    ));
    let mut other_feed = observed.clone();
    other_feed.scope_roles[0].feed = "9xQeWvG816bUx9EPjHmaT23yvVM2ZWbrrpZb9PusVFin".to_string();
    assert!(!position_scope_policy::verified_scope_execution_allowed(
        &snapshot,
        &ObservedSelection::Existing(other_feed)
    ));

    // Corrupting the same-batch Scope feed account traits also refuses the
    // executable policy even with the exact reviewed addresses.
    let feed_address = AccountId::new("3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH");
    let mut bad_feed_accounts = accounts.clone();
    bad_feed_accounts
        .get_mut(feed_address.as_str())
        .unwrap()
        .data[..8]
        .fill(0);
    let bad_feed_snapshot = build_btu_snapshot(
        &bad_feed_accounts,
        &executable,
        scan_slot,
        floor_slot,
        batch_slot,
    );
    assert!(!position_scope_policy::verified_scope_execution_allowed(
        &bad_feed_snapshot,
        &ObservedSelection::Existing(observed.clone())
    ));

    // Same feed owner/length/discriminator and TWAP-disabled single-segment
    // spot shape on an unverified market/reserve stays SimulationOnly.
    let vectors = scope_vectors();
    let target = role_addr(&common, "target_reserve");
    let obligation = role_addr(&common, "obligation");
    let slot = fixture_slot(&common);
    let feed = vectors.get("feedAddress").as_str().to_string();
    let entries = vec![(
        13u16,
        99_986_626_000_000_000u64,
        17u64,
        slot.0.saturating_sub(20),
        fixture_clock_unix(&common).saturating_sub(5),
    )];
    let mut unverified_accounts = base_accounts(&common);
    target_reserve_for(&common, &target, &mut unverified_accounts);
    configure_scope_reserve(
        unverified_accounts.get_mut(&target).unwrap(),
        &vectors,
        &feed,
        13,
        456,
        0,
        180,
        240,
    );
    add_feed_account(
        &mut unverified_accounts,
        &vectors,
        &feed,
        scope_feed_bytes(&vectors, &entries),
        slot,
    );
    let executable_set = add_strict_accounts(
        &mut unverified_accounts,
        &common,
        &vectors,
        slot,
        fixture_clock_unix(&common),
    );
    let unverified_req = scope_request(
        &common,
        Some(&obligation),
        &target,
        PositionAction::deposit(1_000).unwrap(),
    );
    let unverified_snapshot = build_scope_direct_snapshot(
        &unverified_accounts,
        &executable_set,
        &SnapshotSpec::full(&common),
        &target,
    );
    let unverified_facts = scope_facts(&feed, slot, &entries);
    let unverified_planned = require_planned(
        plan_scope_case(
            &common,
            &unverified_req,
            &unverified_snapshot,
            OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(unverified_facts)),
        ),
        "unverified TWAP-disabled Scope deposit",
    );
    assert_eq!(
        unverified_planned.usage(),
        PositionPlanUsage::SimulationOnly
    );
}
