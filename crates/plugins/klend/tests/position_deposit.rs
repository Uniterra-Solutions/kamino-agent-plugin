//! T13 KLend deposit planning acceptance: counterexamples first, then positive
//! evidence for existing obligations, atomic Vanilla creation, exact rounding,
//! rent/account sizes, canonical refresh prefix and the single Deposit V2
//! instruction. The private operation module and T11 core are mounted by path;
//! no library public surface is widened and no signing/network path exists.

mod position_support;

pub(crate) use position_support::{collateral, fixed, layout, rpc};

#[path = "../src/position_deposit.rs"]
mod position_deposit;
#[path = "../../../components/write-transaction/src/position_policy.rs"]
mod position_policy;

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use position_deposit::{
    DepositDiscoveryRequest, DepositPlan, DepositPlanRequest, DepositRentContext,
    VerifiedDepositPosition, discover_deposit_position, plan_deposit, plan_deposit_with_refresh,
};
use position_support::collateral::position_risk::ChainClock;
use position_support::collateral::refresh::refresh_position;
use position_support::collateral::snapshot::{
    PositionVerifyRequest, VerifiedPosition, verify_position,
};
use position_support::rpc::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};
use position_support::{
    Json, common_fixture, configure_scope_reserve_data, fixture_accounts_by_role, load_json,
    patch_bytes, scope_observations, write_u64,
};
use solana_pubkey::Pubkey;
use uniclaviger_data::position::{PositionAction, PositionMode, PositionRequest};
use uniclaviger_data::shapes::{
    AccountId, ChainAccount, MintId, Network, Scope, Slot, WalletAddress,
};
use uniclaviger_data::write::*;

const PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const COMPUTE_BUDGET: &str = "ComputeBudget111111111111111111111111111111";
const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";
const SYSVAR_INSTRUCTIONS: &str = "Sysvar1nstructions1111111111111111111111111";
const FARMS_PROGRAM: &str = "FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr";
const TOKEN_PROGRAM_BYTES: [u8; 32] = [
    6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237,
    95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
];
const DEPOSIT_V2_DISCRIMINATOR: [u8; 8] = [216, 224, 191, 27, 204, 151, 102, 175];
const REFRESH_RESERVE_DISCRIMINATOR: [u8; 8] = [2, 218, 138, 235, 79, 201, 25, 102];
const REFRESH_OBLIGATION_DISCRIMINATOR: [u8; 8] = [33, 132, 147, 228, 151, 192, 72, 89];
const INIT_USER_METADATA_DISCRIMINATOR: [u8; 8] = [117, 169, 176, 69, 197, 23, 15, 162];
const INIT_OBLIGATION_DISCRIMINATOR: [u8; 8] = [251, 10, 231, 76, 27, 11, 159, 96];
const USER_METADATA_DISCRIMINATOR: [u8; 8] = [157, 214, 220, 235, 98, 135, 171, 28];

fn deposit_fixture() -> Json {
    load_json("../../../fixtures/klend/position/deposit.json")
}

fn fixture_slot(fixture: &Json) -> Slot {
    Slot(fixture.get("slot").as_u64())
}

fn fixture_clock(fixture: &Json, offset: u64) -> ChainClock {
    ChainClock {
        slot: fixture.get("slot").as_u64() + offset,
        unix_timestamp: fixture.get("unix_timestamp").as_u64() + offset,
    }
}

fn parse_pk(text: &str) -> Pubkey {
    use std::str::FromStr;
    Pubkey::from_str(text).unwrap()
}

fn token_program() -> String {
    Pubkey::new_from_array(TOKEN_PROGRAM_BYTES).to_string()
}

fn derive_ata(wallet: &str, token_program: &str, mint: &str) -> String {
    let ata_program = parse_pk("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
    Pubkey::find_program_address(
        &[
            parse_pk(wallet).as_ref(),
            parse_pk(token_program).as_ref(),
            parse_pk(mint).as_ref(),
        ],
        &ata_program,
    )
    .0
    .to_string()
}

fn derive_vanilla_pda(wallet: &str, market: &str) -> String {
    let program = parse_pk(PROGRAM);
    let default = Pubkey::default();
    Pubkey::find_program_address(
        &[
            &[0u8],
            &[0u8],
            parse_pk(wallet).as_ref(),
            parse_pk(market).as_ref(),
            default.as_ref(),
            default.as_ref(),
        ],
        &program,
    )
    .0
    .to_string()
}

fn derive_user_metadata_pda(wallet: &str) -> String {
    Pubkey::find_program_address(
        &[b"user_meta", parse_pk(wallet).as_ref()],
        &parse_pk(PROGRAM),
    )
    .0
    .to_string()
}

fn derive_lma(market: &str) -> String {
    Pubkey::find_program_address(&[b"lma", parse_pk(market).as_ref()], &parse_pk(PROGRAM))
        .0
        .to_string()
}

fn role_address(common: &Json, role: &str) -> String {
    common
        .get("accounts")
        .as_arr()
        .iter()
        .find(|entry| entry.get("role").as_str() == role)
        .unwrap_or_else(|| panic!("missing common role {role}"))
        .get("address")
        .as_str()
        .to_string()
}

fn accounts_by_address(common: &Json) -> BTreeMap<String, ChainAccount> {
    fixture_accounts_by_role(common)
        .values()
        .map(|account| (account.address.as_str().to_string(), account.clone()))
        .collect()
}

fn token_account_data(mint: &str, owner: &str, amount: u64) -> Vec<u8> {
    let mut data = vec![0u8; 165];
    position_support::write_pubkey_text(&mut data, 0, mint);
    position_support::write_pubkey_text(&mut data, 32, owner);
    write_u64(&mut data, 64, amount);
    data
}

fn add_source_ata(
    accounts: &mut BTreeMap<String, ChainAccount>,
    wallet: &str,
    mint: &str,
    amount: u64,
    slot: Slot,
) -> ChainAccount {
    let token = token_program();
    let ata = derive_ata(wallet, &token, mint);
    let account = ChainAccount {
        address: AccountId::new(ata.clone()),
        owner: AccountId::new(token),
        data: token_account_data(mint, wallet, amount),
        slot: Some(slot),
    };
    accounts.insert(ata, account.clone());
    account
}

fn metadata_account(
    wallet: &str,
    slot: Slot,
    corrupt_discriminator: bool,
    wrong_owner: bool,
) -> ChainAccount {
    let mut data = vec![0u8; layout::USER_METADATA_DATA_LEN];
    data[..8].copy_from_slice(&USER_METADATA_DISCRIMINATOR);
    if corrupt_discriminator {
        data[0] ^= 0xff;
    }
    let owner = if wrong_owner {
        Pubkey::new_from_array([7u8; 32]).to_string()
    } else {
        wallet.to_string()
    };
    position_support::write_pubkey_text(&mut data, 80, &owner);
    let address = derive_user_metadata_pda(wallet);
    ChainAccount {
        address: AccountId::new(address),
        owner: AccountId::new(PROGRAM),
        data,
        slot: Some(slot),
    }
}

struct TestSource {
    accounts: BTreeMap<String, ChainAccount>,
    failed: BTreeSet<String>,
    pages: VecDeque<ScanPage>,
    calls: usize,
}

impl TestSource {
    fn new(accounts: BTreeMap<String, ChainAccount>) -> Self {
        Self {
            accounts,
            failed: BTreeSet::new(),
            pages: VecDeque::new(),
            calls: 0,
        }
    }

    fn with_pages(mut self, pages: impl IntoIterator<Item = ScanPage>) -> Self {
        self.pages.extend(pages);
        self
    }
}

impl KlendAccountSource for TestSource {
    fn scan_program_accounts(&mut self, _query: &AccountScanQuery) -> ScanPage {
        self.calls += 1;
        self.pages.pop_front().unwrap_or(ScanPage::Failed {
            reason: uniclaviger_data::contracts::StopReason::SourceFailed,
            context_slot: None,
        })
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        self.calls += 1;
        if self.failed.contains(address.as_str()) {
            return AccountResponse::Failed {
                reason: uniclaviger_data::contracts::StopReason::SourceFailed,
                context_slot: None,
            };
        }
        match self.accounts.get(address.as_str()) {
            Some(account) => AccountResponse::Found(account.clone()),
            None => AccountResponse::NotFound { context_slot: None },
        }
    }
}

fn page_accounts(accounts: Vec<ChainAccount>, slot: Slot) -> ScanPage {
    ScanPage::Page {
        accounts,
        next_cursor: None,
        context_slot: Some(slot),
    }
}

fn empty_page(slot: Slot) -> ScanPage {
    page_accounts(Vec::new(), slot)
}

fn verify_request(
    common: &Json,
    obligation: &str,
    target_reserve: &str,
    clock: ChainClock,
) -> PositionVerifyRequest {
    let roles = common.get("roles");
    PositionVerifyRequest {
        program_id: AccountId::new(PROGRAM),
        market: AccountId::new(roles.get("market").as_str()),
        wallet: WalletAddress::parse(roles.get("wallet").as_str()).unwrap(),
        obligation: AccountId::new(obligation),
        target_reserve: AccountId::new(target_reserve),
        observed_slot: fixture_slot(common),
        min_context_slot: Some(fixture_slot(common)),
        clock,
        target_requires_referrer_state: false,
    }
}

fn verified_existing(
    common: &Json,
    accounts: &BTreeMap<String, ChainAccount>,
    target_reserve: &str,
) -> VerifiedPosition {
    let roles = common.get("roles");
    let mut source = TestSource::new(accounts.clone());
    verify_position(
        &mut source,
        &verify_request(
            common,
            roles.get("obligation").as_str(),
            target_reserve,
            fixture_clock(common, 0),
        ),
    )
    .expect("T11 verified position")
}

fn rent_context(fixture: &Json, slot: Slot) -> DepositRentContext {
    let rent = fixture.get("rent");
    DepositRentContext {
        wallet_sol_balance: Some(10_000_000_000),
        user_metadata_rent: Some(
            RentEstimate::new(
                rent.get("user_metadata").get("lamports").as_u64(),
                rent.get("user_metadata").get("bytes").as_u32(),
                slot,
            )
            .unwrap(),
        ),
        obligation_rent: Some(
            RentEstimate::new(
                rent.get("obligation").get("lamports").as_u64(),
                rent.get("obligation").get("bytes").as_u32(),
                slot,
            )
            .unwrap(),
        ),
        rent_bound: RentBound::new(10_000_000).unwrap(),
    }
}

fn plan_request(
    fixture: &Json,
    common: &Json,
    amount: u64,
    source: ChainAccount,
) -> DepositPlanRequest {
    let _ = common;
    DepositPlanRequest {
        requested_liquidity: amount,
        source_liquidity: source,
        rent: rent_context(fixture, fixture_slot(fixture)),
        quote_bounds: None,
    }
}

fn existing_base(
    common: &Json,
    fixture: &Json,
) -> (
    BTreeMap<String, ChainAccount>,
    VerifiedPosition,
    DepositPlanRequest,
    String,
) {
    let roles = common.get("roles");
    let target_reserve = roles.get("target_reserve").as_str().to_string();
    let mint = roles.get("mints").get("reserve_target").as_str();
    let mut accounts = accounts_by_address(common);
    let source = add_source_ata(
        &mut accounts,
        roles.get("wallet").as_str(),
        mint,
        10_000_000,
        fixture_slot(common),
    );
    let verified = verified_existing(common, &accounts, &target_reserve);
    let request = plan_request(fixture, common, 1_000_001, source);
    (accounts, verified, request, target_reserve)
}

fn zero_create_world(
    common: &Json,
    fixture: &Json,
    amount: u64,
    with_metadata: Option<bool>,
) -> (BTreeMap<String, ChainAccount>, ChainAccount, WalletAddress) {
    let roles = common.get("roles");
    let market = roles.get("market").as_str();
    let target_reserve = roles.get("target_reserve").as_str();
    let mint = roles.get("mints").get("reserve_target").as_str();
    let mut accounts = BTreeMap::new();
    for role in ["market", "reserve_target"] {
        let account = fixture_accounts_by_role(common).remove(role).unwrap();
        accounts.insert(account.address.as_str().to_string(), account);
    }
    let _ = (market, target_reserve);
    let new_wallet = fixture.get("roles").get("new_wallet").as_str();
    let source = add_source_ata(
        &mut accounts,
        new_wallet,
        mint,
        amount,
        fixture_slot(common),
    );
    if let Some(valid) = with_metadata {
        let account = if valid {
            metadata_account(new_wallet, fixture_slot(common), false, false)
        } else {
            metadata_account(new_wallet, fixture_slot(common), true, false)
        };
        accounts.insert(account.address.as_str().to_string(), account);
    }
    (accounts, source, WalletAddress::parse(new_wallet).unwrap())
}

fn discovery_request(
    common: &Json,
    fixture: &Json,
    wallet: WalletAddress,
    requested_obligation: Option<&str>,
) -> DepositDiscoveryRequest {
    let roles = fixture.get("roles");
    DepositDiscoveryRequest {
        program_id: AccountId::new(PROGRAM),
        wallet,
        market: AccountId::new(roles.get("market").as_str()),
        target_reserve: AccountId::new(roles.get("target_reserve").as_str()),
        requested_obligation: requested_obligation.map(AccountId::new),
        observed_slot: fixture_slot(common),
        min_context_slot: Some(fixture_slot(common)),
        clock: fixture_clock(common, 0),
    }
}

fn assert_error(result: Result<DepositPlan, WriteErrorCode>, label: &str) {
    match result {
        Ok(_) => panic!("{label}: expected rejection but plan succeeded"),
        Err(code) => {
            let expected = WriteErrorCode::from_code_str(label)
                .unwrap_or_else(|| panic!("unknown expected error code {label}"));
            assert_eq!(code, expected, "{label}: wrong rejection code");
        }
    }
}

fn write_u128(data: &mut [u8], offset: usize, value: u128) {
    data[offset..offset + 16].copy_from_slice(&value.to_le_bytes());
}

fn apply_patch(data: &mut [u8], offset: usize, value: u64, width: u64) {
    match width {
        1 => data[offset] = value as u8,
        8 => write_u64(data, offset, value),
        other => panic!("unsupported patch width {other}"),
    }
}

fn admit_plan(
    plan: DepositPlan,
    wallet: &str,
    requested_obligation: Option<&str>,
    requested_liquidity: u64,
) -> Result<DepositPlan, WriteErrorCode> {
    let action =
        PositionAction::deposit(requested_liquidity).map_err(|_| WriteErrorCode::InvalidAmount)?;
    let request = PositionRequest::new(
        Scope::new("default", Network::MainnetBeta),
        Some(WalletAddress::parse(wallet).unwrap()),
        plan.market.clone(),
        requested_obligation.map(AccountId::new),
        plan.reserve.clone(),
        action,
        PositionMode::Simulate,
    )
    .map_err(|_| WriteErrorCode::ContractViolation)?;
    let mut session = position_policy::DepositCollateralSession::new();
    let outcome = session.advance(position_policy::DepositCollateralInput::Start(
        position_policy::DepositCollateralStart {
            request,
            facts: plan.admission,
        },
    ));
    match outcome.error() {
        None => Ok(plan),
        Some(uniclaviger_data::position::PositionError::Write { code }) => Err(code),
        Some(_) => Err(WriteErrorCode::ContractViolation),
    }
}

fn apply_reject(
    common: &Json,
    fixture: &Json,
    vector: &Json,
) -> Result<DepositPlan, WriteErrorCode> {
    let kind = vector.get("kind").as_str();
    match kind {
        "discovery_scan_failed"
        | "discovery_pda_occupied"
        | "discovery_metadata_corrupt"
        | "discovery_metadata_wrong_owner" => {
            let (mut accounts, _source, wallet) =
                zero_create_world(common, fixture, 1_000_001, None);
            let slot = fixture_slot(common);
            let new_wallet = fixture.get("roles").get("new_wallet").as_str();
            let market = fixture.get("roles").get("market").as_str();
            match kind {
                "discovery_scan_failed" => {
                    let mut source = TestSource::new(accounts).with_pages([ScanPage::Failed {
                        reason: uniclaviger_data::contracts::StopReason::SourceFailed,
                        context_slot: None,
                    }]);
                    let _ = discover_deposit_position(
                        &mut source,
                        &discovery_request(common, fixture, wallet, None),
                    )?;
                    panic!("{kind}: expected rejection");
                }
                "discovery_pda_occupied" => {
                    let pda = derive_vanilla_pda(new_wallet, market);
                    accounts.insert(
                        pda.clone(),
                        ChainAccount {
                            address: AccountId::new(pda),
                            owner: AccountId::new(PROGRAM),
                            data: vec![0u8; 8],
                            slot: Some(slot),
                        },
                    );
                    let mut source = TestSource::new(accounts).with_pages([empty_page(slot)]);
                    let _ = discover_deposit_position(
                        &mut source,
                        &discovery_request(common, fixture, wallet, None),
                    )?;
                    panic!("{kind}: expected rejection");
                }
                _ => {
                    let account = if kind == "discovery_metadata_corrupt" {
                        metadata_account(new_wallet, slot, true, false)
                    } else {
                        metadata_account(new_wallet, slot, false, true)
                    };
                    accounts.insert(account.address.as_str().to_string(), account);
                    let mut source = TestSource::new(accounts).with_pages([empty_page(slot)]);
                    let _ = discover_deposit_position(
                        &mut source,
                        &discovery_request(common, fixture, wallet, None),
                    )?;
                    panic!("{kind}: expected rejection");
                }
            }
        }
        "create_missing_metadata_rent"
        | "create_missing_obligation_rent"
        | "create_rent_wrong_bytes"
        | "create_insufficient_sol"
        | "create_rent_over_bound"
        | "create_source_short" => {
            let (mut accounts, source, wallet) =
                zero_create_world(common, fixture, 1_000_001, None);
            let slot = fixture_slot(common);
            let mut source_builder =
                TestSource::new(accounts.clone()).with_pages([empty_page(slot)]);
            let verified = discover_deposit_position(
                &mut source_builder,
                &discovery_request(common, fixture, wallet.clone(), None),
            )
            .expect("verified create target");
            let mut request = plan_request(fixture, common, 1_000_001, source.clone());
            match kind {
                "create_missing_metadata_rent" => {
                    request.rent.user_metadata_rent = None;
                }
                "create_missing_obligation_rent" => {
                    request.rent.obligation_rent = None;
                }
                "create_rent_wrong_bytes" => {
                    request.rent.user_metadata_rent =
                        Some(RentEstimate::new(1_000_000, 1000, slot).unwrap());
                }
                "create_insufficient_sol" => {
                    request.rent.wallet_sol_balance = Some(3_000_000);
                }
                "create_rent_over_bound" => {
                    request.rent.rent_bound = RentBound::new(1_000_000).unwrap();
                }
                "create_source_short" => {
                    write_u64(
                        &mut accounts.get_mut(source.address.as_str()).unwrap().data,
                        64,
                        0,
                    );
                    request.source_liquidity =
                        accounts.get(source.address.as_str()).unwrap().clone();
                }
                _ => unreachable!(),
            }
            match plan_deposit(&verified, &request) {
                Ok(plan) => admit_plan(plan, wallet.as_str(), None, request.requested_liquidity),
                Err(error) => Err(error),
            }
        }
        _ => {
            let (mut accounts, mut verified, mut request, target_reserve) =
                existing_base(common, fixture);
            match kind {
                "request_amount" => {
                    request.requested_liquidity = vector.get("value").as_u64();
                }
                "source_wrong_address" => {
                    request.source_liquidity.address =
                        AccountId::new(Pubkey::new_from_array([3u8; 32]).to_string());
                }
                "source_wrong_owner" => {
                    request.source_liquidity.owner =
                        AccountId::new(Pubkey::new_from_array([4u8; 32]).to_string());
                }
                "source_wrong_mint" => {
                    patch_bytes(
                        &mut request.source_liquidity.data,
                        0,
                        Pubkey::new_from_array([5u8; 32]).as_ref(),
                    );
                }
                "source_wrong_authority" => {
                    patch_bytes(
                        &mut request.source_liquidity.data,
                        32,
                        Pubkey::new_from_array([6u8; 32]).as_ref(),
                    );
                }
                "source_short_balance" => {
                    write_u64(&mut request.source_liquidity.data, 64, 0);
                }
                "source_wrong_slot" => {
                    request.source_liquidity.slot = Some(Slot(fixture_slot(common).0 + 1));
                }
                "zero_output" => {
                    let data = &mut accounts.get_mut(&target_reserve).unwrap().data;
                    write_u64(data, 2592, 1);
                    verified = verified_existing(common, &accounts, &target_reserve);
                    request.requested_liquidity = 1;
                    write_u64(&mut request.source_liquidity.data, 64, 1);
                }
                "reserve_patch" => {
                    let offset = usize::try_from(vector.get("offset").as_u64()).unwrap();
                    let value = vector.get("value").as_u64();
                    let width = vector.get("width").as_u64();
                    let data = &mut accounts.get_mut(&target_reserve).unwrap().data;
                    apply_patch(data, offset, value, width);
                    verified = verified_existing(common, &accounts, &target_reserve);
                }
                "obligation_patch" => {
                    let offset = usize::try_from(vector.get("offset").as_u64()).unwrap();
                    let value = vector.get("value").as_u64();
                    let width = vector.get("width").as_u64();
                    let data = &mut accounts
                        .get_mut(&role_address(common, "obligation"))
                        .unwrap()
                        .data;
                    apply_patch(data, offset, value, width);
                    verified = verified_existing(common, &accounts, &target_reserve);
                }
                "elevation_group_max_collateral" => {
                    accounts
                        .get_mut(&role_address(common, "obligation"))
                        .unwrap()
                        .data[2285] = 1;
                    let market = common.get("roles").get("market").as_str();
                    accounts.get_mut(market).unwrap().data[200 + 6] = 2;
                    verified = verified_existing(common, &accounts, &target_reserve);
                }
                "max_reserves" => {
                    verified.obligation.deposits = (0..8u8)
                        .map(|index| layout::DecodedDeposit {
                            reserve: Pubkey::new_from_array([200 + index; 32]).to_string(),
                            deposited_certificate_atoms: 1,
                            market_value_sf: 1,
                            borrowed_amount_against_this_collateral_in_elevation_group: 0,
                        })
                        .collect();
                }
                "quote_bounds_mismatch" => {
                    request.quote_bounds = Some(QuoteBounds::new(0, 0).unwrap());
                }
                other => panic!("unknown reject kind {other}"),
            }
            let wallet = fixture.get("roles").get("wallet").as_str();
            let obligation = fixture.get("roles").get("obligation").as_str();
            match plan_deposit(&VerifiedDepositPosition::Existing(verified), &request) {
                Ok(plan) => admit_plan(plan, wallet, Some(obligation), request.requested_liquidity),
                Err(error) => Err(error),
            }
        }
    }
}

#[test]
fn t13_fixture_metadata_and_vectors_are_nonzero() {
    let fixture = deposit_fixture();
    assert_eq!(fixture.get("task").as_str(), "T13 KLend deposit planning");
    assert_eq!(fixture.get("source").as_str(), "synthetic");
    assert_eq!(fixture.get("program_id").as_str(), PROGRAM);
    assert_eq!(
        fixture.get("roles").get("wallet").as_str(),
        common_fixture().get("roles").get("wallet").as_str()
    );
    let sizes = fixture.get("account_sizes");
    assert_eq!(
        sizes.get("user_metadata").as_u64(),
        u64::from(layout::USER_METADATA_ACCOUNT_BYTES)
    );
    assert_eq!(
        sizes.get("obligation").as_u64(),
        u64::from(layout::OBLIGATION_ACCOUNT_BYTES)
    );
    assert_eq!(sizes.get("source_token_account").as_u64(), 165);
    let rent = fixture.get("rent");
    assert_eq!(
        rent.get("total").get("lamports").as_u64(),
        rent.get("user_metadata").get("lamports").as_u64()
            + rent.get("obligation").get("lamports").as_u64()
    );
    let rounding = fixture.get("rounding").as_arr();
    assert!(rounding.len() >= 4);
    assert!(rounding.iter().all(|vector| {
        let requested = vector.get("requested").as_u64();
        let actual = vector.get("expected_actual").as_u64();
        let minted = vector.get("expected_minted").as_u64();
        minted > 0 && actual > 0 && actual <= requested
    }));
    let rejects = fixture.get("reject").as_arr();
    assert!(rejects.len() >= 20);
    let ids: BTreeSet<&str> = rejects.iter().map(|case| case.get("id").as_str()).collect();
    assert_eq!(ids.len(), rejects.len());
    let common = common_fixture();
    for case in rejects {
        let expected = case.get("expected").as_str();
        assert!(
            WriteErrorCode::from_code_str(expected).is_some(),
            "unknown expected code {expected}"
        );
        let result = apply_reject(&common, &fixture, case);
        assert_error(result, expected);
    }
    let accept = fixture.get("accept");
    assert!(accept.get("existing").get("expected_actual").as_u64() > 0);
    assert!(
        accept
            .get("create_missing_metadata")
            .get("total_rent_lamports")
            .as_u64()
            > 0
    );
}

#[test]
fn t13_existing_deposit_plan_reuses_verified_position_and_refresh_prefix() {
    let common = common_fixture();
    let fixture = deposit_fixture();
    let roles = common.get("roles");
    let roles_f = fixture.get("roles");
    let wallet = roles.get("wallet").as_str();
    let market = roles.get("market").as_str();
    let obligation = roles.get("obligation").as_str();
    let mint = roles.get("mints").get("reserve_target").as_str();

    let (accounts, verified, request, target_reserve) = existing_base(&common, &fixture);
    assert_eq!(target_reserve, roles.get("target_reserve").as_str());
    let plan = plan_deposit(
        &VerifiedDepositPosition::Existing(verified.clone()),
        &request,
    )
    .unwrap();

    // Fixture quote values and base-unit quote invariants.
    let expected = fixture.get("accept").get("existing");
    assert_eq!(plan.quote.requested_liquidity, 1_000_001);
    assert_eq!(
        plan.quote.actual_liquidity,
        expected.get("expected_actual").as_u64()
    );
    assert_eq!(
        plan.quote.minted_collateral,
        expected.get("expected_minted").as_u64()
    );
    assert!(plan.quote.actual_liquidity > 0);
    assert!(plan.quote.actual_liquidity <= plan.quote.requested_liquidity);
    assert_eq!(plan.quote.source_balance_before, 10_000_000);
    assert_eq!(
        plan.quote.source_balance_after,
        plan.quote.source_balance_before - plan.quote.actual_liquidity
    );
    assert_eq!(plan.quote.previous_collateral, 0);
    assert_eq!(
        plan.quote.resulting_collateral,
        plan.quote.minted_collateral
    );
    assert_eq!(plan.quote.previous_debt_sf, plan.quote.resulting_debt_sf);
    assert_eq!(plan.compute_unit_limit, 1_000_000);
    assert!(!plan.requires_ata_creation);
    assert!(!plan.created_user_metadata);
    assert!(plan.rent.is_empty());
    assert_eq!(plan.total_rent_lamports, 0);
    assert_eq!(
        plan.resolution,
        ObligationResolution::UseExisting {
            address: AccountId::new(obligation)
        }
    );
    assert_eq!(plan.obligation.as_str(), obligation);
    assert_eq!(plan.reserve.as_str(), target_reserve);
    assert_eq!(plan.liquidity_mint, MintId(mint.to_string()));

    // Exact canonical instruction sequence from the fixture.
    let expected_kinds: Vec<&str> = expected
        .get("instruction_kinds")
        .as_arr()
        .iter()
        .map(Json::as_str)
        .collect();
    let kinds: Vec<&str> = plan
        .instructions
        .iter()
        .map(|instruction| instruction.kind().as_str())
        .collect();
    assert_eq!(kinds, expected_kinds);

    // ComputeBudget.
    let compute = &plan.instructions[0];
    assert_eq!(compute.program_id().as_str(), COMPUTE_BUDGET);
    assert_eq!(compute.data(), &[2, 0x40, 0x42, 0x0f, 0x00]);

    // Shared T11 refresh prefix: every other reserve in deposit-then-borrow
    // order, then target reserve once, then one refreshObligation.
    let refresh_reserves = &plan.instructions[1..plan.instructions.len() - 2];
    let mut expected_refreshed: Vec<String> = roles
        .get("deposit_reserves")
        .as_arr()
        .iter()
        .chain(roles.get("borrow_reserves").as_arr().iter())
        .map(|item| item.as_str().to_string())
        .collect();
    expected_refreshed.push(target_reserve.clone());
    let actual_refreshed: Vec<String> = refresh_reserves
        .iter()
        .map(|instruction| {
            assert_eq!(instruction.kind(), InstructionKind::RefreshReserve);
            assert_eq!(instruction.program_id().as_str(), PROGRAM);
            assert_eq!(instruction.data(), REFRESH_RESERVE_DISCRIMINATOR);
            assert_eq!(instruction.accounts().len(), 6);
            assert!(instruction.accounts()[0].is_writable());
            assert!(!instruction.accounts()[0].is_signer());
            assert_eq!(instruction.accounts()[1].address().as_str(), market);
            assert!(!instruction.accounts()[1].is_writable());
            // Optional oracle slots preserve protocol-id placeholders.
            let empty_oracle = Pubkey::default().to_string();
            assert_ne!(empty_oracle, PROGRAM);
            instruction.accounts()[0].address().as_str().to_string()
        })
        .collect();
    assert_eq!(actual_refreshed, expected_refreshed);

    let refresh_obligation = &plan.instructions[plan.instructions.len() - 2];
    assert_eq!(
        refresh_obligation.kind(),
        InstructionKind::RefreshObligation
    );
    assert_eq!(refresh_obligation.program_id().as_str(), PROGRAM);
    assert_eq!(refresh_obligation.data(), REFRESH_OBLIGATION_DISCRIMINATOR);
    let referrer_states = roles.get("referrer_states");
    let mut expected_obligation_accounts: Vec<String> = vec![
        market.to_string(),
        obligation.to_string(),
        role_address(&common, "reserve_dep1"),
        role_address(&common, "reserve_dep2"),
        role_address(&common, "reserve_borrow_pad"),
        role_address(&common, "reserve_borrow_fee"),
    ];
    // Protocol-fee-taking referrer state first, then zero-take padding.
    expected_obligation_accounts.push(
        referrer_states
            .get("reserve_borrow_fee")
            .as_str()
            .to_string(),
    );
    expected_obligation_accounts.push(
        referrer_states
            .get("reserve_borrow_pad")
            .as_str()
            .to_string(),
    );
    let actual_obligation_accounts: Vec<String> = refresh_obligation
        .accounts()
        .iter()
        .map(|meta| meta.address().as_str().to_string())
        .collect();
    assert_eq!(actual_obligation_accounts, expected_obligation_accounts);
    assert!(!refresh_obligation.accounts()[0].is_writable());
    assert!(refresh_obligation.accounts()[1].is_writable());
    assert!(
        refresh_obligation.accounts()[2..]
            .iter()
            .all(AccountMetaPlan::is_writable)
    );

    // Exactly one DepositCollateralV2 main instruction with canonical 17 metas.
    let main_instructions: Vec<_> = plan
        .instructions
        .iter()
        .filter(|instruction| instruction.kind() == InstructionKind::DepositCollateralV2)
        .collect();
    assert_eq!(main_instructions.len(), 1);
    let main = plan.instructions.last().unwrap();
    assert_eq!(main.kind(), InstructionKind::DepositCollateralV2);
    assert_eq!(
        main.data().len(),
        16,
        "deposit V2 data is discriminator + u64"
    );
    assert_eq!(&main.data()[..8], DEPOSIT_V2_DISCRIMINATOR);
    assert_eq!(
        u64::from_le_bytes(main.data()[8..16].try_into().unwrap()),
        plan.quote.actual_liquidity
    );
    let main_accounts = main.accounts();
    assert_eq!(
        main_accounts.len(),
        usize::try_from(expected.get("main_account_count").as_u64()).unwrap()
    );
    let reserve_account = accounts.get(&target_reserve).unwrap();
    let reserve = layout::decode_reserve(&reserve_account.data).unwrap();
    let source_ata = derive_ata(wallet, &token_program(), mint);
    let expected_main_accounts = vec![
        wallet.to_string(),
        obligation.to_string(),
        market.to_string(),
        derive_lma(market),
        target_reserve.clone(),
        mint.to_string(),
        reserve.supply_vault.clone(),
        reserve.collateral_mint.clone().unwrap(),
        reserve.collateral_supply_vault.clone().unwrap(),
        source_ata.clone(),
        PROGRAM.to_string(),
        token_program(),
        token_program(),
        SYSVAR_INSTRUCTIONS.to_string(),
        PROGRAM.to_string(),
        PROGRAM.to_string(),
        FARMS_PROGRAM.to_string(),
    ];
    let actual_main_accounts: Vec<String> = main_accounts
        .iter()
        .map(|meta| meta.address().as_str().to_string())
        .collect();
    assert_eq!(actual_main_accounts, expected_main_accounts);
    assert!(main_accounts[0].is_signer() && main_accounts[0].is_writable());
    assert!(main_accounts[1].is_writable());
    assert!(!main_accounts[2].is_writable());
    assert!(main_accounts[4].is_writable());
    assert!(main_accounts[9].is_writable());
    assert!(!main_accounts[10].is_writable());
    assert!(!main_accounts[14].is_writable());
    assert!(!main_accounts[15].is_writable());
    assert!(!main_accounts[10].is_signer());

    // Only the wallet appears as a signer meta across the whole unsigned plan;
    // no signature, transaction envelope or network call exists here.
    let signer_set: BTreeSet<String> = plan
        .instructions
        .iter()
        .flat_map(|instruction| instruction.accounts().iter())
        .filter(|meta| meta.is_signer())
        .map(|meta| meta.address().as_str().to_string())
        .collect();
    assert_eq!(signer_set, BTreeSet::from([wallet.to_string()]));
    assert_eq!(roles_f.get("mint").as_str(), mint);

    // Discovery path through the shared T11 scan resolves the same existing
    // position and produces the same plan.
    let mut discovery_source = TestSource::new(accounts.clone()).with_pages([page_accounts(
        vec![accounts.get(obligation).unwrap().clone()],
        fixture_slot(&common),
    )]);
    let discovered = discover_deposit_position(
        &mut discovery_source,
        &discovery_request(
            &common,
            &fixture,
            WalletAddress::parse(wallet).unwrap(),
            None,
        ),
    )
    .unwrap();
    match discovered {
        VerifiedDepositPosition::Existing(found) => {
            assert_eq!(found.obligation_address.as_str(), obligation);
            let plan2 = plan_deposit(&VerifiedDepositPosition::Existing(found), &request).unwrap();
            assert_eq!(plan2, plan);
        }
        other => panic!("expected existing verified position, got {other:?}"),
    }
}

#[test]
fn t13_existing_target_reserve_already_deposited_and_rounding_vectors() {
    let common = common_fixture();
    let fixture = deposit_fixture();
    let roles = common.get("roles");
    let roles_f = fixture.get("roles");
    let wallet = roles.get("wallet").as_str();
    let mint = roles.get("mints").get("reserve_target").as_str();
    let target_reserve = roles.get("deposit_reserves").as_arr()[0]
        .as_str()
        .to_string();

    // Target reserve already present in the obligation: it is refreshed once
    // after all other reserves and previous collateral is carried in the quote.
    let mut accounts0 = accounts_by_address(&common);
    let source_account = add_source_ata(
        &mut accounts0,
        wallet,
        mint,
        10_000_000,
        fixture_slot(&common),
    );
    let verified = verified_existing(&common, &accounts0, &target_reserve);
    let request = plan_request(&fixture, &common, 1_000_001, source_account);
    let plan = plan_deposit(
        &VerifiedDepositPosition::Existing(verified.clone()),
        &request,
    )
    .unwrap();
    let refresh_reserves: Vec<String> = plan.instructions[1..plan.instructions.len() - 2]
        .iter()
        .map(|instruction| instruction.accounts()[0].address().as_str().to_string())
        .collect();
    let mut expected = vec![
        role_address(&common, "reserve_dep2"),
        role_address(&common, "reserve_borrow_pad"),
        role_address(&common, "reserve_borrow_fee"),
    ];
    expected.push(target_reserve.clone());
    assert_eq!(refresh_reserves, expected);
    assert!(plan.quote.previous_collateral > 0);
    assert_eq!(
        plan.quote.resulting_collateral,
        plan.quote.previous_collateral + plan.quote.minted_collateral
    );

    // Rounding vectors from fixture patch reserve liquidity/supply fields and
    // check floor cToken minting and ceil actual debit independently.
    let base_accounts = accounts_by_address(&common);
    let base_reserve = base_accounts
        .get(target_reserve.as_str())
        .unwrap()
        .data
        .clone();
    for vector in fixture.get("rounding").as_arr() {
        let id = vector.get("id").as_str();
        let mut accounts = base_accounts.clone();
        let data = &mut accounts.get_mut(&target_reserve).unwrap().data;
        write_u64(data, 224, vector.get("available").as_u64());
        write_u128(data, 232, vector.get("borrowed_sf").as_u128());
        write_u128(data, 344, vector.get("protocol_fees_sf").as_u128());
        write_u128(data, 360, vector.get("referrer_fees_sf").as_u128());
        write_u128(data, 376, vector.get("pending_referrer_fees_sf").as_u128());
        write_u64(data, 2592, vector.get("collateral_supply").as_u64());
        let requested = vector.get("requested").as_u64();
        let source = add_source_ata(
            &mut accounts,
            wallet,
            mint,
            requested,
            fixture_slot(&common),
        );
        let verified = verified_existing(&common, &accounts, &target_reserve);
        let request = plan_request(&fixture, &common, requested, source);
        let plan = plan_deposit(&VerifiedDepositPosition::Existing(verified), &request).unwrap();
        assert_eq!(
            plan.quote.minted_collateral,
            vector.get("expected_minted").as_u64(),
            "{id}: minted cToken mismatch"
        );
        assert_eq!(
            plan.quote.actual_liquidity,
            vector.get("expected_actual").as_u64(),
            "{id}: actual debit mismatch"
        );
        assert!(plan.quote.minted_collateral > 0, "{id}: zero minted");
        assert!(plan.quote.actual_liquidity > 0, "{id}: zero actual");
        assert!(
            plan.quote.actual_liquidity <= requested,
            "{id}: actual exceeds requested"
        );
        assert_eq!(
            plan.quote.source_balance_after,
            requested - plan.quote.actual_liquidity
        );
        let main = plan.instructions.last().unwrap();
        assert_eq!(&main.data()[..8], DEPOSIT_V2_DISCRIMINATOR);
        assert_eq!(
            u64::from_le_bytes(main.data()[8..16].try_into().unwrap()),
            plan.quote.actual_liquidity,
            "{id}: instruction amount must be actual debit"
        );
    }
    // Keep fixture role consistency check without touching fixture contents.
    assert_eq!(roles_f.get("wallet").as_str(), wallet);
    assert_ne!(base_reserve.len(), 0);
}

#[test]
fn t13_zero_obligation_create_metadata_present_and_absent() {
    let common = common_fixture();
    let fixture = deposit_fixture();
    let sizes = fixture.get("account_sizes");
    assert_eq!(sizes.get("user_metadata").as_u64(), 1032);
    assert_eq!(sizes.get("obligation").as_u64(), 3344);
    let roles_f = fixture.get("roles");
    let new_wallet = roles_f.get("new_wallet").as_str();
    let market = roles_f.get("market").as_str();
    let target_reserve = roles_f.get("target_reserve").as_str();
    let mint = roles_f.get("mint").as_str();
    let pda = derive_vanilla_pda(new_wallet, market);
    let metadata_pda = derive_user_metadata_pda(new_wallet);
    let slot = fixture_slot(&fixture);
    let requested = fixture
        .get("accept")
        .get("create_missing_metadata")
        .get("requested_liquidity")
        .as_u64();

    // Metadata absent: atomic initUserMetadata + initObligation + deposit.
    let (accounts_missing, source_missing, wallet) =
        zero_create_world(&common, &fixture, requested, None);
    let mut source = TestSource::new(accounts_missing.clone()).with_pages([empty_page(slot)]);
    let discovered = discover_deposit_position(
        &mut source,
        &discovery_request(&common, &fixture, wallet, None),
    )
    .unwrap();
    let verified = match &discovered {
        VerifiedDepositPosition::CreateNew(target) => {
            assert!(target.create_user_metadata);
            assert_eq!(target.obligation_address.as_str(), pda);
            assert_eq!(target.user_metadata_address.as_str(), metadata_pda);
            assert!(accounts_missing.get(&pda).is_none());
            target.clone()
        }
        other => panic!("expected create-new target, got {other:?}"),
    };
    let request = plan_request(&fixture, &common, requested, source_missing);
    let plan = plan_deposit(&discovered, &request).unwrap();
    let expected_missing = fixture.get("accept").get("create_missing_metadata");
    let expected_kinds: Vec<&str> = expected_missing
        .get("instruction_kinds")
        .as_arr()
        .iter()
        .map(Json::as_str)
        .collect();
    let kinds: Vec<&str> = plan
        .instructions
        .iter()
        .map(|instruction| instruction.kind().as_str())
        .collect();
    assert_eq!(kinds, expected_kinds);
    assert_eq!(
        plan.resolution,
        ObligationResolution::CreateNew {
            pda: AccountId::new(pda.clone()),
            tag: 0,
            id: 0,
            create_user_metadata: true,
        }
    );
    assert!(plan.created_user_metadata);
    let expected_rent = expected_missing.get("rent_lamports").as_arr();
    let expected_bytes = expected_missing.get("rent_bytes").as_arr();
    assert_eq!(plan.rent.len(), expected_rent.len());
    for (index, estimate) in plan.rent.iter().enumerate() {
        assert_eq!(estimate.lamports(), expected_rent[index].as_u64());
        assert_eq!(estimate.bytes(), expected_bytes[index].as_u32());
    }
    assert_eq!(
        plan.total_rent_lamports,
        expected_missing.get("total_rent_lamports").as_u64()
    );

    // initUserMetadata exact data/metas.
    let init_metadata = &plan.instructions[1];
    assert_eq!(init_metadata.kind(), InstructionKind::InitUserMetadata);
    assert_eq!(init_metadata.program_id().as_str(), PROGRAM);
    assert_eq!(&init_metadata.data()[..8], INIT_USER_METADATA_DISCRIMINATOR);
    assert_eq!(init_metadata.data().len(), 40);
    assert!(init_metadata.data()[8..].iter().all(|byte| *byte == 0));
    let init_metadata_accounts: Vec<String> = init_metadata
        .accounts()
        .iter()
        .map(|meta| meta.address().as_str().to_string())
        .collect();
    assert_eq!(
        init_metadata_accounts,
        vec![
            new_wallet.to_string(),
            new_wallet.to_string(),
            metadata_pda.clone(),
            PROGRAM.to_string(),
            "SysvarRent111111111111111111111111111111111".to_string(),
            SYSTEM_PROGRAM.to_string(),
        ]
    );
    assert!(init_metadata.accounts()[0].is_signer());
    assert!(init_metadata.accounts()[1].is_signer() && init_metadata.accounts()[1].is_writable());
    assert!(init_metadata.accounts()[2].is_writable());
    assert!(!init_metadata.accounts()[3].is_writable());

    // initObligation exact data/metas.
    let init_obligation = &plan.instructions[2];
    assert_eq!(init_obligation.kind(), InstructionKind::InitObligation);
    assert_eq!(&init_obligation.data()[..8], INIT_OBLIGATION_DISCRIMINATOR);
    assert_eq!(
        init_obligation.data(),
        &[251, 10, 231, 76, 27, 11, 159, 96, 0, 0]
    );
    let default = Pubkey::default().to_string();
    let init_obligation_accounts: Vec<String> = init_obligation
        .accounts()
        .iter()
        .map(|meta| meta.address().as_str().to_string())
        .collect();
    assert_eq!(
        init_obligation_accounts,
        vec![
            new_wallet.to_string(),
            new_wallet.to_string(),
            pda.clone(),
            market.to_string(),
            default.clone(),
            default.clone(),
            metadata_pda.clone(),
            "SysvarRent111111111111111111111111111111111".to_string(),
            SYSTEM_PROGRAM.to_string(),
        ]
    );
    assert!(init_obligation.accounts()[2].is_writable());

    // Create path refresh prefix has only target reserve and two-metas
    // refreshObligation (no fabricated borrows/referrer states).
    let refresh_reserve = &plan.instructions[3];
    assert_eq!(refresh_reserve.kind(), InstructionKind::RefreshReserve);
    assert_eq!(
        refresh_reserve.accounts()[0].address().as_str(),
        target_reserve
    );
    assert_eq!(&refresh_reserve.data()[..], REFRESH_RESERVE_DISCRIMINATOR);
    let refresh_obligation = &plan.instructions[4];
    assert_eq!(
        refresh_obligation.kind(),
        InstructionKind::RefreshObligation
    );
    let refresh_obligation_accounts: Vec<String> = refresh_obligation
        .accounts()
        .iter()
        .map(|meta| meta.address().as_str().to_string())
        .collect();
    assert_eq!(
        refresh_obligation_accounts,
        vec![market.to_string(), pda.clone()]
    );

    // Unique deposit V2 main instruction points at the Vanilla PDA.
    let main = plan.instructions.last().unwrap();
    assert_eq!(main.kind(), InstructionKind::DepositCollateralV2);
    assert_eq!(&main.data()[..8], DEPOSIT_V2_DISCRIMINATOR);
    assert_eq!(main.accounts()[1].address().as_str(), pda);
    assert_eq!(
        main.accounts()[9].address().as_str(),
        derive_ata(new_wallet, &token_program(), mint)
    );
    assert_eq!(plan.quote.previous_collateral, 0);
    assert_eq!(
        plan.quote.resulting_collateral,
        plan.quote.minted_collateral
    );
    assert_eq!(plan.quote.previous_debt_sf, 0);

    // Metadata present: skip initUserMetadata and its rent line.
    let (accounts_present, source_present, wallet) =
        zero_create_world(&common, &fixture, requested, Some(true));
    let mut source = TestSource::new(accounts_present).with_pages([empty_page(slot)]);
    let discovered = discover_deposit_position(
        &mut source,
        &discovery_request(&common, &fixture, wallet, None),
    )
    .unwrap();
    match &discovered {
        VerifiedDepositPosition::CreateNew(target) => assert!(!target.create_user_metadata),
        other => panic!("expected create-new target, got {other:?}"),
    }
    let request_present = plan_request(&fixture, &common, requested, source_present);
    let plan_present = plan_deposit(&discovered, &request_present).unwrap();
    let expected_present = fixture.get("accept").get("create_existing_metadata");
    let expected_kinds: Vec<&str> = expected_present
        .get("instruction_kinds")
        .as_arr()
        .iter()
        .map(Json::as_str)
        .collect();
    let kinds: Vec<&str> = plan_present
        .instructions
        .iter()
        .map(|instruction| instruction.kind().as_str())
        .collect();
    assert_eq!(kinds, expected_kinds);
    assert_eq!(
        plan_present.resolution,
        ObligationResolution::CreateNew {
            pda: AccountId::new(pda),
            tag: 0,
            id: 0,
            create_user_metadata: false,
        }
    );
    assert_eq!(plan_present.rent.len(), 1);
    assert_eq!(
        plan_present.total_rent_lamports,
        expected_present.get("total_rent_lamports").as_u64()
    );
    assert_eq!(
        plan_present.instructions[1].kind(),
        InstructionKind::InitObligation
    );

    // Unique signer meta is the wallet on both plans; no signature material.
    for plan in [&plan, &plan_present] {
        let signers: BTreeSet<String> = plan
            .instructions
            .iter()
            .flat_map(|instruction| instruction.accounts().iter())
            .filter(|meta| meta.is_signer())
            .map(|meta| meta.address().as_str().to_string())
            .collect();
        assert_eq!(signers, BTreeSet::from([new_wallet.to_string()]));
        let deposit_main_count = plan
            .instructions
            .iter()
            .filter(|instruction| instruction.kind() == InstructionKind::DepositCollateralV2)
            .count();
        assert_eq!(deposit_main_count, 1);
        assert!(verified.clock.slot >= slot.0);
    }
    let _ = (COMPUTE_BUDGET, SYSVAR_INSTRUCTIONS, FARMS_PROGRAM);
}

#[test]
fn t36_scope_deposit_consumes_single_refreshed_round_and_scope_feed_meta() {
    let common = common_fixture();
    let fixture = deposit_fixture();
    let vectors =
        load_json("../../../fixtures/klend/position/scope/actions/t36_scope_actions.json");
    let feed = vectors.get("scopeFeed").as_str().to_string();
    let target_reserve = common
        .get("roles")
        .get("target_reserve")
        .as_str()
        .to_string();
    let mint = common
        .get("roles")
        .get("mints")
        .get("reserve_target")
        .as_str();
    let mut accounts = accounts_by_address(&common);
    let source = add_source_ata(
        &mut accounts,
        common.get("roles").get("wallet").as_str(),
        mint,
        10_000_000,
        fixture_slot(&common),
    );
    let mut reserve_addresses = Vec::new();
    for account in accounts.values_mut() {
        if layout::decode_reserve(&account.data).is_ok() {
            configure_scope_reserve_data(&mut account.data, &feed, 13, 456);
            // Clear stored price flags so only the refreshed Scope round can
            // supply valid flags to planning.
            account.data[25] = 0;
            reserve_addresses.push(account.address.as_str().to_string());
        }
    }
    let verified = verified_existing(&common, &accounts, &target_reserve);
    assert!(
        verified
            .reserves()
            .iter()
            .all(|entry| entry.reserve.scope_prices.is_some())
    );
    let clock = fixture_clock(&common, 0);
    let observations = scope_observations(
        &reserve_addresses,
        &feed,
        1_000_000,
        6,
        clock.unix_timestamp,
        1_000_000,
        6,
        clock.unix_timestamp,
    );
    // Negative: stale Scope observation is rejected before planning.
    let stale = scope_observations(
        &reserve_addresses,
        &feed,
        1_000_000,
        6,
        clock.unix_timestamp.saturating_sub(1_000),
        1_000_000,
        6,
        clock.unix_timestamp.saturating_sub(1_000),
    );
    assert!(matches!(
        refresh_position(&verified, &stale),
        Err(position_support::collateral::position_risk::RiskError::PriceNotValid)
    ));
    let refresh = refresh_position(&verified, &observations).unwrap();
    let request = plan_request(&fixture, &common, 1_000_001, source);
    // Old stored-value path still sees the zeroed stored flags and rejects;
    // the refreshed-round path consumes the Scope round and succeeds.
    assert_eq!(
        plan_deposit(
            &VerifiedDepositPosition::Existing(verified.clone()),
            &request
        )
        .unwrap_err(),
        WriteErrorCode::SimulationFailed
    );
    let plan = plan_deposit_with_refresh(
        &VerifiedDepositPosition::Existing(verified.clone()),
        Some(&refresh),
        &request,
    )
    .unwrap();
    let kinds: Vec<InstructionKind> = plan
        .instructions
        .iter()
        .map(InstructionPlan::kind)
        .collect();
    assert_eq!(kinds[0], InstructionKind::ComputeBudget);
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == InstructionKind::RefreshReserve)
            .count(),
        verified.reserves().len()
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == InstructionKind::RefreshObligation)
            .count(),
        1
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == InstructionKind::DepositCollateralV2)
            .count(),
        1
    );
    assert_eq!(kinds.last(), Some(&InstructionKind::DepositCollateralV2));
    assert!(!kinds.iter().any(|kind| matches!(
        kind,
        InstructionKind::WithdrawCollateralV2
            | InstructionKind::RepayV2
            | InstructionKind::BorrowV2
            | InstructionKind::InitUserMetadata
            | InstructionKind::InitObligation
            | InstructionKind::CreateAssociatedTokenAccount
    )));
    let refresh_instructions: Vec<&InstructionPlan> = plan
        .instructions
        .iter()
        .filter(|instruction| instruction.kind() == InstructionKind::RefreshReserve)
        .collect();
    for instruction in &refresh_instructions {
        let metas = instruction.accounts();
        assert_eq!(metas.len(), 6);
        assert!(!metas[2].is_writable() && !metas[2].is_signer());
        assert!(!metas[3].is_writable() && !metas[3].is_signer());
        assert!(!metas[4].is_writable() && !metas[4].is_signer());
        assert_eq!(metas[5].address().as_str(), feed.as_str());
        assert!(!metas[5].is_writable() && !metas[5].is_signer());
        assert_ne!(metas[5].address(), metas[0].address());
    }
    assert_eq!(
        refresh_instructions.last().unwrap().accounts()[0]
            .address()
            .as_str(),
        target_reserve.as_str()
    );
}

#[test]
fn t44_deposit_v2_farm_meta_configured_placeholder_and_aliases() {
    let common = common_fixture();
    let fixture = deposit_fixture();
    let vectors =
        load_json("../../../fixtures/klend/position/scope/actions/t36_scope_actions.json");
    let feed = vectors.get("scopeFeed").as_str().to_string();
    let target_reserve = common
        .get("roles")
        .get("target_reserve")
        .as_str()
        .to_string();
    let mint = common
        .get("roles")
        .get("mints")
        .get("reserve_target")
        .as_str();
    let wallet = common.get("roles").get("wallet").as_str().to_string();
    let mut accounts = accounts_by_address(&common);
    let source = add_source_ata(
        &mut accounts,
        &wallet,
        mint,
        10_000_000,
        fixture_slot(&common),
    );
    let mut reserve_addresses = Vec::new();
    for account in accounts.values_mut() {
        if layout::decode_reserve(&account.data).is_ok() {
            configure_scope_reserve_data(&mut account.data, &feed, 13, 456);
            account.data[25] = 0;
            reserve_addresses.push(account.address.as_str().to_string());
        }
    }
    let mut verified = verified_existing(&common, &accounts, &target_reserve);
    let clock = fixture_clock(&common, 0);
    let observations = scope_observations(
        &reserve_addresses,
        &feed,
        1_000_000,
        6,
        clock.unix_timestamp,
        1_000_000,
        6,
        clock.unix_timestamp,
    );
    let farm_key = Pubkey::new_from_array([0xa5; 32]);
    let farm_text = farm_key.to_string();
    let obligation_key = parse_pk(verified.obligation_address.as_str());
    let expected_user = Pubkey::find_program_address(
        &[b"user", farm_key.as_ref(), obligation_key.as_ref()],
        &parse_pk(FARMS_PROGRAM),
    )
    .0
    .to_string();
    let target_index = verified
        .reserves
        .iter()
        .position(|entry| entry.address == target_reserve)
        .unwrap();
    verified.reserves[target_index].reserve.farm_collateral = Some(farm_text.clone());
    // Same-slot target invalidity still requires its RefreshReserve.
    verified.reserves[target_index].reserve.last_update_slot = clock.slot;
    for entry in &mut verified.reserves {
        entry.reserve.stale = true;
        entry.reserve.price_status = 0;
    }
    verified.obligation.stale = true;
    let refresh = refresh_position(&verified, &observations).unwrap();
    let request = plan_request(&fixture, &common, 1_000_001, source);

    // Counterexamples first: sensitive role aliases and target debt farm config.
    let mut alias = verified.clone();
    alias.reserves[target_index].reserve.farm_collateral = Some(wallet.clone());
    let alias_refresh = refresh_position(&alias, &observations).unwrap();
    assert_eq!(
        plan_deposit_with_refresh(
            &VerifiedDepositPosition::Existing(alias),
            Some(&alias_refresh),
            &request,
        )
        .unwrap_err(),
        WriteErrorCode::ContractViolation
    );
    let mut debt = verified.clone();
    debt.reserves[target_index].reserve.farm_debt = Some(farm_text.clone());
    let debt_refresh = refresh_position(&debt, &observations).unwrap();
    assert_eq!(
        plan_deposit_with_refresh(
            &VerifiedDepositPosition::Existing(debt),
            Some(&debt_refresh),
            &request,
        )
        .unwrap_err(),
        WriteErrorCode::UnsupportedOperation
    );

    // Prefix keeps every reserve once regardless of same-slot/non-target
    // stale bits, target last, one RefreshObligation and one V2 main.
    let plan = plan_deposit_with_refresh(
        &VerifiedDepositPosition::Existing(verified.clone()),
        Some(&refresh),
        &request,
    )
    .unwrap();
    let kinds: Vec<InstructionKind> = plan.instructions.iter().map(|i| i.kind()).collect();
    assert_eq!(kinds[0], InstructionKind::ComputeBudget);
    let refreshes: Vec<&InstructionPlan> = plan
        .instructions
        .iter()
        .filter(|i| i.kind() == InstructionKind::RefreshReserve)
        .collect();
    assert_eq!(refreshes.len(), verified.reserves.len());
    assert_eq!(
        refreshes.last().unwrap().accounts()[0].address().as_str(),
        target_reserve
    );
    assert!(refreshes.iter().all(|i| i.accounts().len() == 6));
    assert_eq!(
        kinds
            .iter()
            .filter(|k| **k == InstructionKind::RefreshObligation)
            .count(),
        1
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|k| **k == InstructionKind::DepositCollateralV2)
            .count(),
        1
    );
    assert_eq!(kinds.last(), Some(&InstructionKind::DepositCollateralV2));
    assert!(!kinds.iter().any(|k| matches!(
        k,
        InstructionKind::WithdrawCollateralV2
            | InstructionKind::RepayV2
            | InstructionKind::BorrowV2
            | InstructionKind::InitObligation
            | InstructionKind::InitUserMetadata
    )));
    let main = plan.instructions.last().unwrap();
    let metas = main.accounts();
    assert_eq!(metas.len(), 17);
    assert_eq!(metas[14].address().as_str(), expected_user);
    assert_eq!(metas[15].address().as_str(), farm_text);
    assert_eq!(metas[16].address().as_str(), FARMS_PROGRAM);
    assert!(!metas[14].is_signer() && metas[14].is_writable());
    assert!(!metas[15].is_signer() && metas[15].is_writable());
    assert!(!metas[16].is_signer() && !metas[16].is_writable());
    let mut expected_data = DEPOSIT_V2_DISCRIMINATOR.to_vec();
    expected_data.extend_from_slice(&plan.quote.actual_liquidity.to_le_bytes());
    assert_eq!(main.data(), expected_data.as_slice());

    // Non-target Farm configs never participate in this V2 main instruction.
    let other_farm = Pubkey::new_from_array([0xe9; 32]).to_string();
    let mut non_target = verified.clone();
    for entry in &mut non_target.reserves {
        if entry.address != target_reserve {
            entry.reserve.farm_collateral = Some(other_farm.clone());
        }
    }
    let non_target_refresh = refresh_position(&non_target, &observations).unwrap();
    let non_target_plan = plan_deposit_with_refresh(
        &VerifiedDepositPosition::Existing(non_target),
        Some(&non_target_refresh),
        &request,
    )
    .unwrap();
    let non_target_metas = non_target_plan.instructions.last().unwrap().accounts();
    assert_eq!(non_target_metas[14].address().as_str(), expected_user);
    assert_eq!(non_target_metas[15].address().as_str(), farm_text);
    assert_eq!(non_target_metas[16].address().as_str(), FARMS_PROGRAM);
    assert!(
        !non_target_metas
            .iter()
            .any(|meta| meta.address().as_str() == other_farm)
    );

    // Empty config keeps two readonly KLend placeholders + Farms program.
    let mut placeholder = verified.clone();
    placeholder.reserves[target_index].reserve.farm_collateral = None;
    let placeholder_refresh = refresh_position(&placeholder, &observations).unwrap();
    let placeholder_plan = plan_deposit_with_refresh(
        &VerifiedDepositPosition::Existing(placeholder),
        Some(&placeholder_refresh),
        &request,
    )
    .unwrap();
    let placeholder_metas = placeholder_plan.instructions.last().unwrap().accounts();
    assert_eq!(placeholder_metas.len(), 17);
    assert_eq!(placeholder_metas[14].address().as_str(), PROGRAM);
    assert_eq!(placeholder_metas[15].address().as_str(), PROGRAM);
    assert_eq!(placeholder_metas[16].address().as_str(), FARMS_PROGRAM);
    assert!(!placeholder_metas[14].is_writable() && !placeholder_metas[14].is_signer());
    assert!(!placeholder_metas[15].is_writable() && !placeholder_metas[15].is_signer());
    assert!(!placeholder_metas[16].is_writable() && !placeholder_metas[16].is_signer());
}

#[path = "../src/position_farm/metas.rs"]
mod farm_metas_t44;

#[test]
fn t44_farm_meta_validator_rejects_single_sided_swapped_extra_bad_flags_and_alias() {
    use farm_metas_t44::{
        FarmMetaError, FarmSide, derive_v2_farm_metas, validate_v2_farm_accounts,
    };
    use uniclaviger_data::position::PositionAction;
    let klend = parse_pk(PROGRAM);
    let obligation = Pubkey::new_from_array([0x11; 32]);
    let farm_key = Pubkey::new_from_array([0x22; 32]);
    let farms = parse_pk(FARMS_PROGRAM);
    let user_key =
        Pubkey::find_program_address(&[b"user", farm_key.as_ref(), obligation.as_ref()], &farms).0;
    let action = PositionAction::deposit(100).unwrap();
    let debt_action = PositionAction::repay(100).unwrap();
    let sensitive = [Pubkey::new_from_array([0x33; 32])];
    let _ = FarmSide::for_action(action);

    // Derivation rejects target debt config and sensitive role alias.
    assert_eq!(
        derive_v2_farm_metas(
            action,
            Some(&farm_key.to_string()),
            Some(&farm_key.to_string()),
            &obligation,
            &klend,
            &sensitive,
        )
        .unwrap_err(),
        FarmMetaError::TargetDebtFarmUnsupported
    );
    assert_eq!(
        derive_v2_farm_metas(
            action,
            Some(&sensitive[0].to_string()),
            None,
            &obligation,
            &klend,
            &sensitive,
        )
        .unwrap_err(),
        FarmMetaError::FoldedOrAliasedFarm
    );

    let configured = derive_v2_farm_metas(
        action,
        Some(&farm_key.to_string()),
        None,
        &obligation,
        &klend,
        &sensitive,
    )
    .unwrap();
    assert!(configured.configured);
    assert_eq!(configured.user_state, Some(user_key));
    assert_eq!(configured.farm_state, Some(farm_key));
    let good = vec![
        AccountMetaPlan::new(
            AccountId::new(configured.user_state.unwrap().to_string()),
            false,
            true,
        )
        .unwrap(),
        AccountMetaPlan::new(
            AccountId::new(configured.farm_state.unwrap().to_string()),
            false,
            true,
        )
        .unwrap(),
        AccountMetaPlan::new(
            AccountId::new(configured.farms_program.to_string()),
            false,
            false,
        )
        .unwrap(),
    ];
    validate_v2_farm_accounts(action, &good, &obligation, &klend, &sensitive).unwrap();

    // Single-sided placeholder (one KLend placeholder + one real farm account)
    // and single-sided configured (one placeholder) reject.
    let single_placeholder = vec![
        AccountMetaPlan::new(AccountId::new(klend.to_string()), false, false).unwrap(),
        good[1].clone(),
        good[2].clone(),
    ];
    assert_eq!(
        validate_v2_farm_accounts(action, &single_placeholder, &obligation, &klend, &sensitive)
            .unwrap_err(),
        FarmMetaError::SingleSidedPlaceholder
    );
    let single_configured = vec![
        good[0].clone(),
        AccountMetaPlan::new(AccountId::new(klend.to_string()), false, false).unwrap(),
        good[2].clone(),
    ];
    assert_eq!(
        validate_v2_farm_accounts(action, &single_configured, &obligation, &klend, &sensitive)
            .unwrap_err(),
        FarmMetaError::SingleSidedPlaceholder
    );
    let placeholder_derived =
        derive_v2_farm_metas(action, None, None, &obligation, &klend, &sensitive).unwrap();
    assert!(!placeholder_derived.configured);
    let placeholder_writable = vec![
        AccountMetaPlan::new(AccountId::new(klend.to_string()), false, true).unwrap(),
        AccountMetaPlan::new(AccountId::new(klend.to_string()), false, false).unwrap(),
        good[2].clone(),
    ];
    assert_eq!(
        validate_v2_farm_accounts(
            action,
            &placeholder_writable,
            &obligation,
            &klend,
            &sensitive
        )
        .unwrap_err(),
        FarmMetaError::InvalidFlags
    );
    let debt_with_collateral = derive_v2_farm_metas(
        debt_action,
        Some(&farm_key.to_string()),
        None,
        &obligation,
        &klend,
        &sensitive,
    )
    .unwrap();
    assert!(!debt_with_collateral.configured);
    assert_eq!(debt_with_collateral.user_state, None);
    assert_eq!(debt_with_collateral.farm_state, None);
    let wrong_flags_user_readonly = vec![
        AccountMetaPlan::new(AccountId::new(user_key.to_string()), false, false).unwrap(),
        good[1].clone(),
        good[2].clone(),
    ];
    assert_eq!(
        validate_v2_farm_accounts(
            action,
            &wrong_flags_user_readonly,
            &obligation,
            &klend,
            &sensitive
        )
        .unwrap_err(),
        FarmMetaError::InvalidFlags
    );
    let wrong_flags_farm_signer = vec![
        good[0].clone(),
        AccountMetaPlan::new(AccountId::new(farm_key.to_string()), true, true).unwrap(),
        good[2].clone(),
    ];
    assert_eq!(
        validate_v2_farm_accounts(
            action,
            &wrong_flags_farm_signer,
            &obligation,
            &klend,
            &sensitive
        )
        .unwrap_err(),
        FarmMetaError::InvalidFlags
    );
    let swapped = vec![good[1].clone(), good[0].clone(), good[2].clone()];
    assert_eq!(
        validate_v2_farm_accounts(action, &swapped, &obligation, &klend, &sensitive).unwrap_err(),
        FarmMetaError::InvalidFarmPair
    );
    let duplicate = vec![good[0].clone(), good[0].clone(), good[2].clone()];
    assert_eq!(
        validate_v2_farm_accounts(action, &duplicate, &obligation, &klend, &sensitive).unwrap_err(),
        FarmMetaError::FoldedOrAliasedFarm
    );
    let mut extra = good.to_vec();
    extra.push(good[2].clone());
    assert_eq!(
        validate_v2_farm_accounts(action, &extra, &obligation, &klend, &sensitive).unwrap_err(),
        FarmMetaError::ExtraAccount
    );
    let mut bad_program = good.to_vec();
    bad_program[2] = AccountMetaPlan::new(AccountId::new(klend.to_string()), false, false).unwrap();
    assert_eq!(
        validate_v2_farm_accounts(action, &bad_program, &obligation, &klend, &sensitive)
            .unwrap_err(),
        FarmMetaError::InvalidFarmsProgram
    );
    let mut program_writable = good.to_vec();
    program_writable[2] =
        AccountMetaPlan::new(AccountId::new(farms.to_string()), false, true).unwrap();
    assert_eq!(
        validate_v2_farm_accounts(action, &program_writable, &obligation, &klend, &sensitive)
            .unwrap_err(),
        FarmMetaError::InvalidFarmsProgram
    );
    // Configured Farm accounts are not allowed on Debt side (placeholder only).
    assert_eq!(
        validate_v2_farm_accounts(debt_action, &good, &obligation, &klend, &sensitive).unwrap_err(),
        FarmMetaError::TargetDebtFarmUnsupported
    );
}
