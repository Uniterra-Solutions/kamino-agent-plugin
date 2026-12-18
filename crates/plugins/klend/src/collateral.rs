//! KLend obligation discovery, collateral quote/planning and simulation error
//! classification.
//!
//! The task object owns the injected account source and exposes only the
//! planning entry points declared in the public surface. Protocol layouts,
//! instruction construction, PDA derivation and fixed-point rounding remain
//! private to this plugin.

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use kamino_agent_data::shapes::{AccountId, ChainAccount, MintId, Network, Slot, WalletAddress};
use kamino_agent_data::write::*;
use solana_pubkey::Pubkey;

use super::fixed::{
    SCALE_SF, collateral_to_liquidity_atoms, collateral_to_liquidity_ceil_atoms, liquidity_sf,
    liquidity_to_collateral_atoms, market_value_sf, min_net_value_sf, mul_div_u128, ratio_decimal,
};
use super::layout::{
    DecodedObligation, DecodedReserve, OBLIGATION_ACCOUNT_BYTES, RESERVE_DISCRIMINATOR,
    USER_METADATA_ACCOUNT_BYTES, decode_obligation, decode_reserve, decode_user_metadata,
};
use super::rpc::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};

const COMPUTE_BUDGET_PROGRAM_ID: &str = "ComputeBudget111111111111111111111111111111";
const TOKEN_PROGRAM_BYTES: [u8; 32] = [
    6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237,
    95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
];
const TOKEN_2022_PROGRAM_BYTES: [u8; 32] = [
    6, 221, 246, 225, 238, 117, 143, 222, 24, 66, 93, 188, 228, 108, 205, 218, 182, 26, 252, 77,
    131, 185, 13, 39, 254, 189, 249, 40, 216, 161, 139, 252,
];
const ASSOCIATED_TOKEN_PROGRAM_ID: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const SYSTEM_PROGRAM_ID: &str = "11111111111111111111111111111111";
const SYSVAR_RENT_ID: &str = "SysvarRent111111111111111111111111111111111";
const SYSVAR_INSTRUCTIONS_ID: &str = "Sysvar1nstructions1111111111111111111111111";
const FARMS_PROGRAM_ID: &str = "FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr";
const KLEND_PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";

const COMPUTE_UNIT_LIMIT: u32 = 1_000_000;
const MAX_SCAN_PAGES: usize = 256;
const ATA_ACCOUNT_BYTES: u32 = 165;
const COLLATERAL_MINT_DECIMALS: u8 = 6;

const INIT_USER_METADATA_DISCRIMINATOR: [u8; 8] = [117, 169, 176, 69, 197, 23, 15, 162];
const INIT_OBLIGATION_DISCRIMINATOR: [u8; 8] = [251, 10, 231, 76, 27, 11, 159, 96];
const REFRESH_RESERVE_DISCRIMINATOR: [u8; 8] = [2, 218, 138, 235, 79, 201, 25, 102];
const REFRESH_OBLIGATION_DISCRIMINATOR: [u8; 8] = [33, 132, 147, 228, 151, 192, 72, 89];
const DEPOSIT_V2_DISCRIMINATOR: [u8; 8] = [216, 224, 191, 27, 204, 151, 102, 175];
const WITHDRAW_V2_DISCRIMINATOR: [u8; 8] = [235, 52, 119, 152, 149, 197, 20, 7];

const PRICE_LOADED: u8 = 0b0000_0001;
const PRICE_AGE_CHECKED: u8 = 0b0000_0010;
const PRICE_USAGE_ALLOWED: u8 = 0b0010_0000;
const REQUIRED_PRICE_FLAGS: u8 = PRICE_LOADED | PRICE_AGE_CHECKED | PRICE_USAGE_ALLOWED;

fn code() -> WriteErrorCode {
    WriteErrorCode::ContractViolation
}

/// Account lookup outcome used by private discovery/planning helpers.
enum Lookup {
    Found(ChainAccount),
    NotFound,
    Failed,
}

fn lookup_account(source: &mut dyn KlendAccountSource, address: &AccountId) -> Lookup {
    match source.get_account(address) {
        AccountResponse::Found(account) => {
            if account.address != *address {
                return Lookup::Failed;
            }
            Lookup::Found(account)
        }
        AccountResponse::NotFound { .. } => Lookup::NotFound,
        AccountResponse::Failed { .. } => Lookup::Failed,
    }
}

fn parse_pubkey(account: &AccountId) -> Result<Pubkey, WriteErrorCode> {
    Pubkey::from_str(account.as_str()).map_err(|_| code())
}

fn parse_pubkey_text(text: &str) -> Result<Pubkey, WriteErrorCode> {
    Pubkey::from_str(text).map_err(|_| code())
}

fn expected_program(program_id: &AccountId) -> Result<Pubkey, WriteErrorCode> {
    if program_id.as_str() != KLEND_PROGRAM_ID {
        return Err(code());
    }
    parse_pubkey(program_id)
}

fn account_of(pubkey: &Pubkey) -> AccountId {
    AccountId::new(pubkey.to_string())
}

fn mint_pubkey(mint: &MintId) -> Result<Pubkey, WriteErrorCode> {
    Pubkey::from_str(&mint.0).map_err(|_| code())
}

fn wallet_pubkey(wallet: &WalletAddress) -> Pubkey {
    Pubkey::new_from_array(wallet.bytes())
}

fn ensure_market(
    source: &mut dyn KlendAccountSource,
    program_id: &Pubkey,
    market: &AccountId,
) -> Result<(), WriteErrorCode> {
    match lookup_account(source, market) {
        Lookup::Found(account) => {
            if account.owner.as_str() != program_id.to_string() {
                return Err(WriteErrorCode::ReserveMarketMismatch);
            }
            Ok(())
        }
        Lookup::NotFound | Lookup::Failed => Err(code()),
    }
}

fn load_obligation(
    source: &mut dyn KlendAccountSource,
    program_id: &Pubkey,
    address: &AccountId,
    wallet: &WalletAddress,
    market: &AccountId,
    failure_code: WriteErrorCode,
) -> Result<DecodedObligation, WriteErrorCode> {
    let account = match lookup_account(source, address) {
        Lookup::Found(account) => account,
        Lookup::NotFound => return Err(WriteErrorCode::ObligationNotFound),
        Lookup::Failed => return Err(failure_code),
    };
    if account.owner.as_str() != program_id.to_string() {
        return Err(WriteErrorCode::ObligationNotFound);
    }
    let obligation =
        decode_obligation(&account.data).map_err(|_| WriteErrorCode::ObligationNotFound)?;
    if obligation.owner != wallet.as_str() {
        return Err(WriteErrorCode::ObligationOwnerMismatch);
    }
    if obligation.lending_market != market.as_str() {
        return Err(WriteErrorCode::ObligationMarketMismatch);
    }
    Ok(obligation)
}

struct LoadedReserve {
    address: AccountId,
    decoded: DecodedReserve,
}

fn load_reserve(
    source: &mut dyn KlendAccountSource,
    program_id: &Pubkey,
    address: &AccountId,
) -> Result<LoadedReserve, WriteErrorCode> {
    let account = match lookup_account(source, address) {
        Lookup::Found(account) => account,
        Lookup::NotFound => return Err(WriteErrorCode::ReserveNotFound),
        Lookup::Failed => return Err(code()),
    };
    if account.owner.as_str() != program_id.to_string() {
        return Err(WriteErrorCode::ReserveNotFound);
    }
    if account.data.len() >= 16
        && account.data[..8] == RESERVE_DISCRIMINATOR
        && u64::from_le_bytes(account.data[8..16].try_into().expect("8 bytes")) != 1
    {
        return Err(WriteErrorCode::ReserveVersionMismatch);
    }
    let decoded = decode_reserve(&account.data).map_err(|_| WriteErrorCode::ReserveNotFound)?;
    Ok(LoadedReserve {
        address: address.clone(),
        decoded,
    })
}

fn token_program_pubkey() -> Pubkey {
    Pubkey::new_from_array(TOKEN_PROGRAM_BYTES)
}

fn token_2022_program_pubkey() -> Pubkey {
    Pubkey::new_from_array(TOKEN_2022_PROGRAM_BYTES)
}

fn validated_token_program(reserve: &DecodedReserve) -> Result<Pubkey, WriteErrorCode> {
    let token_program = parse_pubkey_text(reserve.token_program.as_deref().ok_or_else(code)?)?;
    if token_program != token_program_pubkey() && token_program != token_2022_program_pubkey() {
        return Err(code());
    }
    Ok(token_program)
}

fn validate_reserve_common(
    reserve: &LoadedReserve,
    program_id: &Pubkey,
    market: &AccountId,
    expected_mint: Option<&MintId>,
) -> Result<Pubkey, WriteErrorCode> {
    let decoded = &reserve.decoded;
    if decoded.version != 1 {
        return Err(WriteErrorCode::ReserveVersionMismatch);
    }
    if decoded.status == 1 {
        return Err(WriteErrorCode::ReserveObsolete);
    }
    if decoded.emergency_mode {
        return Err(WriteErrorCode::ReserveEmergencyMode);
    }
    if decoded.stale {
        return Err(WriteErrorCode::ReserveStale);
    }
    if decoded.lending_market != market.as_str() {
        return Err(WriteErrorCode::ReserveMarketMismatch);
    }
    if let Some(mint) = expected_mint
        && decoded.mint != mint.0
    {
        return Err(code());
    }
    if decoded.farm_collateral.is_some() {
        return Err(WriteErrorCode::CollateralStakedInFarm);
    }
    if decoded.market_price_sf == 0 {
        return Err(WriteErrorCode::SimulationFailed);
    }
    let reserve_key = parse_pubkey(&reserve.address)?;
    validate_reserve_pdas(decoded, program_id, market, &reserve_key)?;
    validated_token_program(decoded)
}

fn reserve_total_liquidity_sf(reserve: &DecodedReserve) -> Result<u128, WriteErrorCode> {
    liquidity_sf(
        reserve.total_available_amount,
        reserve.borrowed_amount_sf,
        reserve.accumulated_protocol_fees_sf,
        reserve.accumulated_referrer_fees_sf,
        reserve.pending_referrer_fees_sf,
    )
    .map_err(|_| code())
}

fn collateral_to_liquidity_checked(
    collateral: u64,
    reserve: &DecodedReserve,
) -> Result<u64, WriteErrorCode> {
    let liquidity = reserve_total_liquidity_sf(reserve)?;
    let atoms =
        collateral_to_liquidity_atoms(collateral, liquidity, reserve.collateral_mint_total_supply)
            .map_err(|_| code())?;
    u64::try_from(atoms).map_err(|_| WriteErrorCode::AmountOutOfBounds)
}

pub(crate) fn derive_lending_market_authority(
    program_id: &Pubkey,
    market: &Pubkey,
) -> Result<Pubkey, WriteErrorCode> {
    Pubkey::find_program_address(&[b"lma", market.as_ref()], program_id)
        .0
        .to_string()
        .parse()
        .map_err(|_| code())
}

/// Reserve vault/mint PDA generation.
///
/// KLend `release/v1.28.1` derives reserve accounts from the reserve key
/// (`[seed, reserve]`). Reserves created by earlier mainnet program versions
/// retain the legacy `[seed, market, mint]` addresses stored in the Reserve
/// account. Both schemes coexist on mainnet, so validation accepts either
/// complete, internally consistent scheme and the canonical plan always uses
/// the addresses stored in the verified Reserve account (the same addresses
/// the V2 handler checks with `address = reserve.load()?.liquidity...`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReservePdaScheme {
    Current,
    Legacy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReservePdas {
    pub(crate) liquidity_supply: Pubkey,
    pub(crate) fee_receiver: Pubkey,
    pub(crate) collateral_mint: Pubkey,
    pub(crate) collateral_supply: Pubkey,
}

pub(crate) fn derive_reserve_pdas(
    program_id: &Pubkey,
    market: &Pubkey,
    mint: &Pubkey,
    reserve: &Pubkey,
    scheme: ReservePdaScheme,
) -> ReservePdas {
    let pda = |seed: &[u8]| match scheme {
        ReservePdaScheme::Current => {
            Pubkey::find_program_address(&[seed, reserve.as_ref()], program_id).0
        }
        ReservePdaScheme::Legacy => {
            Pubkey::find_program_address(&[seed, market.as_ref(), mint.as_ref()], program_id).0
        }
    };
    ReservePdas {
        liquidity_supply: pda(b"reserve_liq_supply"),
        fee_receiver: pda(b"fee_receiver"),
        collateral_mint: pda(b"reserve_coll_mint"),
        collateral_supply: pda(b"reserve_coll_supply"),
    }
}

fn validate_reserve_pdas(
    decoded: &DecodedReserve,
    program_id: &Pubkey,
    market: &AccountId,
    reserve: &Pubkey,
) -> Result<(), WriteErrorCode> {
    let market_key = parse_pubkey(market)?;
    let mint_key = parse_pubkey_text(&decoded.mint)?;
    let schemes = [
        derive_reserve_pdas(
            program_id,
            &market_key,
            &mint_key,
            reserve,
            ReservePdaScheme::Current,
        ),
        derive_reserve_pdas(
            program_id,
            &market_key,
            &mint_key,
            reserve,
            ReservePdaScheme::Legacy,
        ),
    ];
    let matches = |pdas: &ReservePdas| {
        decoded.supply_vault == pdas.liquidity_supply.to_string()
            && decoded.fee_vault == pdas.fee_receiver.to_string()
            && decoded.collateral_mint.as_deref() == Some(pdas.collateral_mint.to_string().as_str())
            && decoded.collateral_supply_vault.as_deref()
                == Some(pdas.collateral_supply.to_string().as_str())
    };
    if schemes.iter().any(matches) {
        Ok(())
    } else {
        Err(code())
    }
}

pub(crate) fn derive_vanilla_obligation_pda(
    program_id: &Pubkey,
    owner: &Pubkey,
    market: &Pubkey,
) -> Result<Pubkey, WriteErrorCode> {
    let default = Pubkey::default();
    Ok(Pubkey::find_program_address(
        &[
            &[0u8],
            &[0u8],
            owner.as_ref(),
            market.as_ref(),
            default.as_ref(),
            default.as_ref(),
        ],
        program_id,
    )
    .0)
}

pub(crate) fn derive_user_metadata_pda(
    program_id: &Pubkey,
    owner: &Pubkey,
) -> Result<Pubkey, WriteErrorCode> {
    Ok(Pubkey::find_program_address(&[b"user_meta", owner.as_ref()], program_id).0)
}

pub(crate) fn derive_referrer_token_state(
    program_id: &Pubkey,
    referrer: &Pubkey,
    reserve: &Pubkey,
) -> Result<Pubkey, WriteErrorCode> {
    Ok(Pubkey::find_program_address(
        &[b"referrer_acc", referrer.as_ref(), reserve.as_ref()],
        program_id,
    )
    .0)
}

fn derive_ata(
    owner: &Pubkey,
    token_program: &Pubkey,
    mint: &Pubkey,
) -> Result<Pubkey, WriteErrorCode> {
    let ata_program = parse_pubkey_text(ASSOCIATED_TOKEN_PROGRAM_ID)?;
    Ok(Pubkey::find_program_address(
        &[owner.as_ref(), token_program.as_ref(), mint.as_ref()],
        &ata_program,
    )
    .0)
}

fn meta(
    address: &Pubkey,
    is_signer: bool,
    is_writable: bool,
) -> Result<AccountMetaPlan, WriteErrorCode> {
    AccountMetaPlan::new(account_of(address), is_signer, is_writable).map_err(|_| code())
}

fn placeholder(program_id: &Pubkey) -> Result<AccountMetaPlan, WriteErrorCode> {
    meta(program_id, false, false)
}

fn option_meta(
    program_id: &Pubkey,
    value: Option<&str>,
    writable: bool,
) -> Result<AccountMetaPlan, WriteErrorCode> {
    match value {
        Some(text) => {
            let key = parse_pubkey_text(text)?;
            meta(&key, false, writable)
        }
        None => placeholder(program_id),
    }
}

fn instruction(
    kind: InstructionKind,
    program_id: &Pubkey,
    accounts: Vec<AccountMetaPlan>,
    data: Vec<u8>,
) -> Result<InstructionPlan, WriteErrorCode> {
    InstructionPlan::new(kind, account_of(program_id), accounts, data).map_err(|_| code())
}

fn compute_budget_instruction() -> Result<InstructionPlan, WriteErrorCode> {
    let program = parse_pubkey_text(COMPUTE_BUDGET_PROGRAM_ID)?;
    let mut data = Vec::with_capacity(5);
    data.push(2);
    data.extend_from_slice(&COMPUTE_UNIT_LIMIT.to_le_bytes());
    instruction(InstructionKind::ComputeBudget, &program, Vec::new(), data)
}

fn init_user_metadata_instruction(
    program_id: &Pubkey,
    wallet: &Pubkey,
    user_metadata: &Pubkey,
) -> Result<InstructionPlan, WriteErrorCode> {
    let rent = parse_pubkey_text(SYSVAR_RENT_ID)?;
    let system = parse_pubkey_text(SYSTEM_PROGRAM_ID)?;
    let mut data = INIT_USER_METADATA_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&[0u8; 32]);
    instruction(
        InstructionKind::InitUserMetadata,
        program_id,
        vec![
            meta(wallet, true, false)?,
            meta(wallet, true, true)?,
            meta(user_metadata, false, true)?,
            placeholder(program_id)?,
            meta(&rent, false, false)?,
            meta(&system, false, false)?,
        ],
        data,
    )
}

fn init_obligation_instruction(
    program_id: &Pubkey,
    wallet: &Pubkey,
    obligation: &Pubkey,
    market: &Pubkey,
    user_metadata: &Pubkey,
) -> Result<InstructionPlan, WriteErrorCode> {
    let rent = parse_pubkey_text(SYSVAR_RENT_ID)?;
    let system = parse_pubkey_text(SYSTEM_PROGRAM_ID)?;
    let default = Pubkey::default();
    let mut data = INIT_OBLIGATION_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&[0u8, 0u8]);
    instruction(
        InstructionKind::InitObligation,
        program_id,
        vec![
            meta(wallet, true, false)?,
            meta(wallet, true, true)?,
            meta(obligation, false, true)?,
            meta(market, false, false)?,
            meta(&default, false, false)?,
            meta(&default, false, false)?,
            meta(user_metadata, false, false)?,
            meta(&rent, false, false)?,
            meta(&system, false, false)?,
        ],
        data,
    )
}

fn refresh_reserve_instruction(
    program_id: &Pubkey,
    reserve: &LoadedReserve,
    market: &Pubkey,
) -> Result<InstructionPlan, WriteErrorCode> {
    let reserve_key = parse_pubkey(&reserve.address)?;
    let decoded = &reserve.decoded;
    instruction(
        InstructionKind::RefreshReserve,
        program_id,
        vec![
            meta(&reserve_key, false, true)?,
            meta(market, false, false)?,
            option_meta(program_id, decoded.pyth_oracle.as_deref(), false)?,
            option_meta(
                program_id,
                decoded.switchboard_price_oracle.as_deref(),
                false,
            )?,
            option_meta(
                program_id,
                decoded.switchboard_twap_oracle.as_deref(),
                false,
            )?,
            option_meta(program_id, decoded.scope_prices.as_deref(), false)?,
        ],
        REFRESH_RESERVE_DISCRIMINATOR.to_vec(),
    )
}

fn refresh_obligation_instruction(
    program_id: &Pubkey,
    market: &Pubkey,
    obligation: &Pubkey,
    obligation_decoded: Option<&DecodedObligation>,
    reserves: &BTreeMap<String, LoadedReserve>,
) -> Result<InstructionPlan, WriteErrorCode> {
    let mut accounts = vec![meta(market, false, false)?, meta(obligation, false, true)?];
    if let Some(obligation) = obligation_decoded {
        let mut fee_states = Vec::new();
        let mut padding_states = Vec::new();
        for deposit in &obligation.deposits {
            let key = parse_pubkey_text(&deposit.reserve)?;
            accounts.push(meta(&key, false, true)?);
        }
        for borrow in &obligation.borrows {
            let key = parse_pubkey_text(&borrow.reserve)?;
            accounts.push(meta(&key, false, true)?);
        }
        if let Some(referrer) = obligation_referrer(obligation)? {
            for borrow in &obligation.borrows {
                let borrow_key = parse_pubkey_text(&borrow.reserve)?;
                let state = derive_referrer_token_state(program_id, &referrer, &borrow_key)?;
                let takes_fees = reserves
                    .get(&borrow.reserve)
                    .is_none_or(|reserve| reserve.decoded.protocol_take_rate_pct > 0);
                if takes_fees {
                    fee_states.push(meta(&state, false, true)?);
                } else {
                    padding_states.push(meta(&state, false, true)?);
                }
            }
        }
        accounts.extend(fee_states);
        accounts.extend(padding_states);
    }
    instruction(
        InstructionKind::RefreshObligation,
        program_id,
        accounts,
        REFRESH_OBLIGATION_DISCRIMINATOR.to_vec(),
    )
}

fn obligation_referrer(obligation: &DecodedObligation) -> Result<Option<Pubkey>, WriteErrorCode> {
    let key = parse_pubkey_text(&obligation.referrer)?;
    if key == Pubkey::default() {
        Ok(None)
    } else {
        Ok(Some(key))
    }
}

#[allow(clippy::too_many_arguments)]
fn deposit_v2_instruction(
    program_id: &Pubkey,
    wallet: &Pubkey,
    obligation: &Pubkey,
    market: &Pubkey,
    market_authority: &Pubkey,
    reserve_key: &Pubkey,
    reserve: &DecodedReserve,
    token_program: &Pubkey,
    source_liquidity: &Pubkey,
    liquidity_amount: u64,
) -> Result<InstructionPlan, WriteErrorCode> {
    let liquidity_mint = parse_pubkey_text(&reserve.mint)?;
    let liquidity_supply = parse_pubkey_text(&reserve.supply_vault)?;
    let collateral_mint = parse_pubkey_text(reserve.collateral_mint.as_deref().ok_or_else(code)?)?;
    let collateral_supply = parse_pubkey_text(
        reserve
            .collateral_supply_vault
            .as_deref()
            .ok_or_else(code)?,
    )?;
    let token_program_legacy = token_program_pubkey();
    let sysvar_instructions = parse_pubkey_text(SYSVAR_INSTRUCTIONS_ID)?;
    let farms_program = parse_pubkey_text(FARMS_PROGRAM_ID)?;
    let mut data = DEPOSIT_V2_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&liquidity_amount.to_le_bytes());
    instruction(
        InstructionKind::DepositCollateralV2,
        program_id,
        vec![
            meta(wallet, true, true)?,
            meta(obligation, false, true)?,
            meta(market, false, false)?,
            meta(market_authority, false, false)?,
            meta(reserve_key, false, true)?,
            meta(&liquidity_mint, false, false)?,
            meta(&liquidity_supply, false, true)?,
            meta(&collateral_mint, false, true)?,
            meta(&collateral_supply, false, true)?,
            meta(source_liquidity, false, true)?,
            placeholder(program_id)?,
            meta(&token_program_legacy, false, false)?,
            meta(token_program, false, false)?,
            meta(&sysvar_instructions, false, false)?,
            placeholder(program_id)?,
            placeholder(program_id)?,
            meta(&farms_program, false, false)?,
        ],
        data,
    )
}

#[allow(clippy::too_many_arguments)]
fn withdraw_v2_instruction(
    program_id: &Pubkey,
    wallet: &Pubkey,
    obligation: &Pubkey,
    market: &Pubkey,
    market_authority: &Pubkey,
    reserve_key: &Pubkey,
    reserve: &DecodedReserve,
    token_program: &Pubkey,
    destination_liquidity: &Pubkey,
    collateral_amount: u64,
) -> Result<InstructionPlan, WriteErrorCode> {
    let liquidity_mint = parse_pubkey_text(&reserve.mint)?;
    let collateral_supply = parse_pubkey_text(
        reserve
            .collateral_supply_vault
            .as_deref()
            .ok_or_else(code)?,
    )?;
    let collateral_mint = parse_pubkey_text(reserve.collateral_mint.as_deref().ok_or_else(code)?)?;
    let liquidity_supply = parse_pubkey_text(&reserve.supply_vault)?;
    let token_program_legacy = token_program_pubkey();
    let sysvar_instructions = parse_pubkey_text(SYSVAR_INSTRUCTIONS_ID)?;
    let farms_program = parse_pubkey_text(FARMS_PROGRAM_ID)?;
    let mut data = WITHDRAW_V2_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&collateral_amount.to_le_bytes());
    instruction(
        InstructionKind::WithdrawCollateralV2,
        program_id,
        vec![
            meta(wallet, true, true)?,
            meta(obligation, false, true)?,
            meta(market, false, false)?,
            meta(market_authority, false, false)?,
            meta(reserve_key, false, true)?,
            meta(&liquidity_mint, false, false)?,
            meta(&collateral_supply, false, true)?,
            meta(&collateral_mint, false, true)?,
            meta(&liquidity_supply, false, true)?,
            meta(destination_liquidity, false, true)?,
            placeholder(program_id)?,
            meta(&token_program_legacy, false, false)?,
            meta(token_program, false, false)?,
            meta(&sysvar_instructions, false, false)?,
            placeholder(program_id)?,
            placeholder(program_id)?,
            meta(&farms_program, false, false)?,
        ],
        data,
    )
}

fn create_ata_instruction(
    wallet: &Pubkey,
    ata: &Pubkey,
    mint: &Pubkey,
    token_program: &Pubkey,
) -> Result<InstructionPlan, WriteErrorCode> {
    let ata_program = parse_pubkey_text(ASSOCIATED_TOKEN_PROGRAM_ID)?;
    let system_program = parse_pubkey_text(SYSTEM_PROGRAM_ID)?;
    instruction(
        InstructionKind::CreateAssociatedTokenAccount,
        &ata_program,
        vec![
            meta(wallet, true, true)?,
            meta(ata, false, true)?,
            meta(wallet, false, false)?,
            meta(mint, false, false)?,
            meta(&system_program, false, false)?,
            meta(token_program, false, false)?,
        ],
        vec![1u8],
    )
}

fn token_account_fields(data: &[u8]) -> Option<(Pubkey, Pubkey, u64)> {
    if data.len() < 72 {
        return None;
    }
    let mint = Pubkey::try_from(&data[..32]).ok()?;
    let owner = Pubkey::try_from(&data[32..64]).ok()?;
    let amount = u64::from_le_bytes(data[64..72].try_into().ok()?);
    Some((mint, owner, amount))
}

fn obligation_reserve_addresses(obligation: &DecodedObligation) -> Vec<String> {
    let mut addresses = Vec::new();
    for deposit in &obligation.deposits {
        if !addresses.contains(&deposit.reserve) {
            addresses.push(deposit.reserve.clone());
        }
    }
    for borrow in &obligation.borrows {
        if !addresses.contains(&borrow.reserve) {
            addresses.push(borrow.reserve.clone());
        }
    }
    addresses
}

fn load_obligation_reserves(
    source: &mut dyn KlendAccountSource,
    program_id: &Pubkey,
    market: &AccountId,
    obligation: &DecodedObligation,
    target_reserve_address: &AccountId,
) -> Result<(BTreeMap<String, LoadedReserve>, LoadedReserve), WriteErrorCode> {
    let mut reserves = BTreeMap::new();
    for address in obligation_reserve_addresses(obligation) {
        let account_address = AccountId::new(address.clone());
        let loaded = load_reserve(source, program_id, &account_address)?;
        validate_reserve_common(&loaded, program_id, market, None)?;
        reserves.insert(address, loaded);
    }
    let target = if let Some(existing) = reserves.get(target_reserve_address.as_str()) {
        LoadedReserve {
            address: existing.address.clone(),
            decoded: existing.decoded.clone(),
        }
    } else {
        let loaded = load_reserve(source, program_id, target_reserve_address)?;
        validate_reserve_common(&loaded, program_id, market, None)?;
        reserves.insert(
            target_reserve_address.as_str().to_string(),
            LoadedReserve {
                address: loaded.address.clone(),
                decoded: loaded.decoded.clone(),
            },
        );
        loaded
    };
    Ok((reserves, target))
}

fn load_user_metadata_state(
    source: &mut dyn KlendAccountSource,
    program_id: &Pubkey,
    wallet: &WalletAddress,
) -> Result<(AccountId, bool), WriteErrorCode> {
    let owner = wallet_pubkey(wallet);
    let pda = derive_user_metadata_pda(program_id, &owner)?;
    let address = account_of(&pda);
    match lookup_account(source, &address) {
        Lookup::NotFound => Ok((address, true)),
        Lookup::Failed => Err(WriteErrorCode::UserMetadataInvalid),
        Lookup::Found(account) => {
            if account.owner.as_str() != program_id.to_string() {
                return Err(WriteErrorCode::UserMetadataInvalid);
            }
            let metadata = decode_user_metadata(&account.data)
                .map_err(|_| WriteErrorCode::UserMetadataInvalid)?;
            if metadata.owner != wallet.as_str() {
                return Err(WriteErrorCode::UserMetadataInvalid);
            }
            Ok((address, false))
        }
    }
}

fn ensure_pda_available(
    source: &mut dyn KlendAccountSource,
    address: &AccountId,
    failure_code: WriteErrorCode,
) -> Result<(), WriteErrorCode> {
    match lookup_account(source, address) {
        Lookup::NotFound => Ok(()),
        Lookup::Found(_) => Err(WriteErrorCode::ObligationPdaOccupied),
        Lookup::Failed => Err(failure_code),
    }
}

fn account_slot(account: &ChainAccount, last_update_slot: u64) -> Slot {
    account.slot.unwrap_or(Slot(last_update_slot))
}

/// Request for a complete wallet-owned obligation discovery scan in one market.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObligationDiscoveryRequest {
    pub program_id: AccountId,
    pub wallet: WalletAddress,
    pub market: AccountId,
    pub operation: WriteOperation,
    pub requested_obligation: Option<AccountId>,
}

/// Request for reading and verifying one existing obligation target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObligationTargetRequest {
    pub program_id: AccountId,
    pub wallet: WalletAddress,
    pub market: AccountId,
    pub obligation: AccountId,
}

/// Request for reading and verifying one reserve target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReserveTargetRequest {
    pub program_id: AccountId,
    pub market: AccountId,
    pub reserve: AccountId,
}

/// Inputs supplied by the Host for one collateral plan: rent estimates,
/// wallet SOL balance and optional verified lookup table entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollateralPlanContext {
    pub program_id: AccountId,
    pub wallet_sol_balance: Option<u64>,
    pub user_metadata_rent: Option<RentEstimate>,
    pub obligation_rent: Option<RentEstimate>,
    pub ata_rent: Option<RentEstimate>,
    pub lookup_table_addresses: Vec<AccountId>,
    pub lookup_table_accounts: Vec<AccountId>,
    pub current_timestamp: Option<u64>,
}

/// Request to plan a canonical deposit-collateral transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepositPlanRequest {
    pub intent: WriteIntent,
    pub context: CollateralPlanContext,
}

/// Request to plan a canonical withdraw-collateral transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WithdrawPlanRequest {
    pub intent: WriteIntent,
    pub context: CollateralPlanContext,
}

/// Simulation failure text and logs to classify into a fixed error code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimulationFailure {
    pub error: Option<String>,
    pub logs: Vec<String>,
}

/// KLend collateral task wrapper over an injected account source.
pub struct KlendCollateralTask<'a> {
    source: &'a mut dyn KlendAccountSource,
}

impl<'a> KlendCollateralTask<'a> {
    pub fn new(source: &'a mut dyn KlendAccountSource) -> Self {
        Self { source }
    }

    /// Resolve the obligation target for a deposit or withdraw intent.
    pub fn discover_obligations(
        &mut self,
        request: &ObligationDiscoveryRequest,
    ) -> Result<ObligationResolution, WriteErrorCode> {
        let program_id = expected_program(&request.program_id)?;
        let market_key = parse_pubkey(&request.market)?;
        ensure_market(self.source, &program_id, &request.market)?;
        if let Some(requested) = &request.requested_obligation {
            let decoded = load_obligation(
                self.source,
                &program_id,
                requested,
                &request.wallet,
                &request.market,
                WriteErrorCode::ObligationDiscoveryIncomplete,
            )?;
            let _ = decoded;
            return ObligationResolution::use_existing(requested.clone()).map_err(|_| code());
        }
        if request.operation == WriteOperation::WithdrawCollateral {
            // Discovery still scans so a scan failure is not misreported as
            // zero obligations, but a complete zero scan never creates one.
        }
        let wallet = request.wallet.clone();
        let owner_filter = super::layout::obligation_owner_filter(&wallet);
        let market_filter = super::layout::obligation_market_filter(&request.market);
        let mut matches = BTreeSet::new();
        let mut seen_accounts: BTreeMap<String, (String, Vec<u8>)> = BTreeMap::new();
        let mut cursor: Option<String> = None;
        let mut seen_cursors = BTreeSet::new();
        let mut pages = 0usize;
        loop {
            pages += 1;
            let query = AccountScanQuery {
                program_id: request.program_id.clone(),
                filters: vec![owner_filter.clone(), market_filter.clone()],
                cursor: cursor.clone(),
            };
            match self.source.scan_program_accounts(&query) {
                ScanPage::Page {
                    accounts,
                    next_cursor,
                    context_slot,
                } => {
                    if context_slot.is_none() {
                        return Err(WriteErrorCode::ObligationDiscoveryIncomplete);
                    }
                    for account in accounts {
                        let address = account.address.as_str().to_string();
                        if account.owner.as_str() != program_id.to_string() {
                            return Err(WriteErrorCode::ObligationDiscoveryIncomplete);
                        }
                        if let Some((owner, data)) = seen_accounts.get(&address) {
                            if owner != account.owner.as_str() || data != &account.data {
                                return Err(WriteErrorCode::ObligationDiscoveryIncomplete);
                            }
                            continue;
                        }
                        let decoded = decode_obligation(&account.data)
                            .map_err(|_| WriteErrorCode::ObligationDiscoveryIncomplete)?;
                        seen_accounts.insert(
                            address.clone(),
                            (account.owner.as_str().to_string(), account.data),
                        );
                        if decoded.owner == request.wallet.as_str()
                            && decoded.lending_market == request.market.as_str()
                        {
                            matches.insert(address);
                        }
                    }
                    match next_cursor {
                        None => break,
                        Some(next) => {
                            if !seen_cursors.insert(next.clone()) || pages >= MAX_SCAN_PAGES {
                                return Err(WriteErrorCode::ObligationDiscoveryIncomplete);
                            }
                            cursor = Some(next);
                        }
                    }
                }
                ScanPage::Interrupted { .. } | ScanPage::Failed { .. } => {
                    return Err(WriteErrorCode::ObligationDiscoveryIncomplete);
                }
            }
        }
        if matches.len() > 1 {
            return Err(WriteErrorCode::MultipleObligationsInMarket);
        }
        if matches.len() == 1 {
            let address = matches.into_iter().next().expect("one match");
            return ObligationResolution::use_existing(AccountId::new(address)).map_err(|_| code());
        }
        if request.operation == WriteOperation::WithdrawCollateral {
            return Err(WriteErrorCode::ObligationInitUnsupportedForWithdraw);
        }
        let owner = wallet_pubkey(&request.wallet);
        let pda = derive_vanilla_obligation_pda(&program_id, &owner, &market_key)?;
        let pda_address = account_of(&pda);
        ensure_pda_available(
            self.source,
            &pda_address,
            WriteErrorCode::ObligationDiscoveryIncomplete,
        )?;
        let (_, create_user_metadata) =
            load_user_metadata_state(self.source, &program_id, &request.wallet)?;
        ObligationResolution::create_new_vanilla(pda_address, create_user_metadata)
            .map_err(|_| code())
    }

    /// Read and verify one existing wallet-owned obligation in the market.
    pub fn read_obligation_target(
        &mut self,
        request: &ObligationTargetRequest,
    ) -> Result<ObligationSnapshot, WriteErrorCode> {
        let program_id = expected_program(&request.program_id)?;
        ensure_market(self.source, &program_id, &request.market)?;
        let decoded = load_obligation(
            self.source,
            &program_id,
            &request.obligation,
            &request.wallet,
            &request.market,
            WriteErrorCode::ObligationNotFound,
        )?;
        let account = match lookup_account(self.source, &request.obligation) {
            Lookup::Found(account) => account,
            _ => return Err(WriteErrorCode::ObligationNotFound),
        };
        let slot = account_slot(&account, decoded.last_update_slot);
        let deposits = decoded
            .deposits
            .iter()
            .map(|deposit| {
                ObligationDepositSnapshot::new(
                    AccountId::new(deposit.reserve.clone()),
                    deposit.deposited_certificate_atoms,
                )
            })
            .collect();
        let borrows = decoded
            .borrows
            .iter()
            .map(|borrow| {
                let atoms = u64::try_from(borrow.borrowed_amount_sf / SCALE_SF).unwrap_or(u64::MAX);
                ObligationBorrowSnapshot::new(AccountId::new(borrow.reserve.clone()), atoms)
            })
            .collect();
        let referrer = obligation_referrer(&decoded)?.map(|key| account_of(&key));
        Ok(ObligationSnapshot::new(
            request.obligation.clone(),
            request.market.clone(),
            request.wallet.clone(),
            slot,
            deposits,
            borrows,
            referrer,
            false,
        ))
    }

    /// Read and verify one reserve target in the market.
    pub fn read_reserve_target(
        &mut self,
        request: &ReserveTargetRequest,
    ) -> Result<ReserveSnapshot, WriteErrorCode> {
        let program_id = expected_program(&request.program_id)?;
        ensure_market(self.source, &program_id, &request.market)?;
        let loaded = load_reserve(self.source, &program_id, &request.reserve)?;
        let token_program = validate_reserve_common(&loaded, &program_id, &request.market, None)?;
        let _ = token_program;
        let decoded = &loaded.decoded;
        let slot = match lookup_account(self.source, &request.reserve) {
            Lookup::Found(account) => account_slot(&account, decoded.last_update_slot),
            _ => Slot(decoded.last_update_slot),
        };
        let liquidity_total_sf = reserve_total_liquidity_sf(decoded)?;
        let total_liquidity = u64::try_from(liquidity_total_sf / SCALE_SF).unwrap_or(u64::MAX);
        let queued = collateral_to_liquidity_atoms(
            decoded.queued_collateral_amount,
            liquidity_total_sf,
            decoded.collateral_mint_total_supply,
        )
        .map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
        let queued = u64::try_from(queued).map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
        let freely_available = decoded.total_available_amount.saturating_sub(queued);
        let collateral_mint = decoded.collateral_mint.as_deref().ok_or_else(code)?;
        Ok(ReserveSnapshot::new(
            request.reserve.clone(),
            request.market.clone(),
            MintId(decoded.mint.clone()),
            MintId(collateral_mint.to_string()),
            decoded.mint_decimals,
            COLLATERAL_MINT_DECIMALS,
            total_liquidity,
            decoded.collateral_mint_total_supply,
            freely_available,
            queued,
            Some(decoded.deposit_limit),
            decoded.farm_collateral.clone().map(AccountId::new),
            u8::try_from(decoded.version).unwrap_or(u8::MAX),
            decoded.status != 0,
            decoded.emergency_mode,
            decoded.stale,
            slot,
        ))
    }

    /// Plan a canonical deposit-collateral transaction (existing or Vanilla
    /// create-new path).
    pub fn plan_deposit(
        &mut self,
        request: &DepositPlanRequest,
    ) -> Result<TransactionPlan, WriteErrorCode> {
        plan_deposit_impl(self.source, request)
    }

    /// Plan a canonical withdraw-collateral transaction for an existing
    /// obligation.
    pub fn plan_withdraw(
        &mut self,
        request: &WithdrawPlanRequest,
    ) -> Result<TransactionPlan, WriteErrorCode> {
        plan_withdraw_impl(self.source, request)
    }
}

/// Classify KLend simulation failures into fixed error codes.
pub struct KlendSimulationClassifier;

impl KlendSimulationClassifier {
    pub fn classify(failure: &SimulationFailure) -> WriteErrorCode {
        classify_failure(failure)
    }
}

fn validate_intent_base(
    intent: &WriteIntent,
    expected: WriteOperation,
) -> Result<(), WriteErrorCode> {
    if intent.operation() != expected {
        return Err(WriteErrorCode::UnsupportedOperation);
    }
    if intent.network() != Network::MainnetBeta {
        return Err(WriteErrorCode::UnsupportedNetwork);
    }
    Ok(())
}

fn validate_amount_deposit(intent: &WriteIntent) -> Result<u64, WriteErrorCode> {
    match intent.amount() {
        AmountSpec::LiquidityBaseUnits(value) => {
            if value == 0 || value == u64::MAX {
                Err(WriteErrorCode::InvalidAmount)
            } else {
                Ok(value)
            }
        }
        _ => Err(WriteErrorCode::InvalidAmount),
    }
}

fn validate_amount_withdraw(intent: &WriteIntent) -> Result<Option<u64>, WriteErrorCode> {
    match intent.amount() {
        AmountSpec::CollateralBaseUnits(value) => {
            if value == 0 || value == u64::MAX {
                Err(WriteErrorCode::InvalidAmount)
            } else {
                Ok(Some(value))
            }
        }
        AmountSpec::AllCollateral => Ok(None),
        AmountSpec::LiquidityBaseUnits(_) => Err(WriteErrorCode::InvalidAmount),
    }
}

fn validate_resolution_matches_intent(intent: &WriteIntent) -> Result<(), WriteErrorCode> {
    match intent.obligation_resolution() {
        ObligationResolution::UseExisting { address } => {
            if address != intent.obligation() {
                return Err(code());
            }
        }
        ObligationResolution::CreateNew { pda, tag, id, .. } => {
            if intent.operation() == WriteOperation::WithdrawCollateral {
                return Err(WriteErrorCode::ObligationInitUnsupportedForWithdraw);
            }
            if *tag != 0 || *id != 0 {
                return Err(WriteErrorCode::ObligationInitUnsupported);
            }
            if pda != intent.obligation() {
                return Err(code());
            }
        }
    }
    Ok(())
}

fn validate_quote_bounds(intent: &WriteIntent, value: u64) -> Result<(), WriteErrorCode> {
    let bounds = intent.quote_bounds();
    if value < bounds.min_liquidity() || value > bounds.max_liquidity() {
        return Err(WriteErrorCode::BoundsExceeded);
    }
    Ok(())
}

fn validate_rent(
    intent: &WriteIntent,
    context: &CollateralPlanContext,
    rent: Vec<RentEstimate>,
) -> Result<(), WriteErrorCode> {
    let total = rent.iter().try_fold(0u64, |acc, estimate| {
        acc.checked_add(estimate.lamports())
            .ok_or(WriteErrorCode::AmountOutOfBounds)
    })?;
    if total > intent.rent_bound().max_lamports() {
        return Err(WriteErrorCode::BoundsExceeded);
    }
    if let Some(balance) = context.wallet_sol_balance
        && total > balance
    {
        return Err(WriteErrorCode::InsufficientRentBalance);
    }
    Ok(())
}

fn require_rent(
    rent: Option<RentEstimate>,
    expected_bytes: u32,
) -> Result<RentEstimate, WriteErrorCode> {
    let estimate = rent.ok_or(WriteErrorCode::RentEstimateUnavailable)?;
    if estimate.bytes() != expected_bytes {
        return Err(WriteErrorCode::RentEstimateUnavailable);
    }
    Ok(estimate)
}

fn deposit_source_ata(
    source: &mut dyn KlendAccountSource,
    wallet: &Pubkey,
    token_program: &Pubkey,
    liquidity_mint: &Pubkey,
    requested: u64,
) -> Result<Pubkey, WriteErrorCode> {
    let ata = derive_ata(wallet, token_program, liquidity_mint)?;
    let address = account_of(&ata);
    match lookup_account(source, &address) {
        Lookup::NotFound | Lookup::Failed => return Err(WriteErrorCode::SourceTokenAccountMissing),
        Lookup::Found(account) => {
            if account.owner.as_str() != token_program.to_string() {
                return Err(WriteErrorCode::SourceTokenAccountMissing);
            }
            let (mint, owner, amount) = token_account_fields(&account.data)
                .ok_or(WriteErrorCode::SourceTokenAccountMissing)?;
            if mint != *liquidity_mint || owner != *wallet {
                return Err(WriteErrorCode::SourceTokenAccountMissing);
            }
            if amount < requested {
                return Err(WriteErrorCode::InsufficientAmount);
            }
        }
    }
    Ok(ata)
}

fn withdraw_destination_ata(
    source: &mut dyn KlendAccountSource,
    wallet: &Pubkey,
    token_program: &Pubkey,
    liquidity_mint: &Pubkey,
) -> Result<(Pubkey, bool), WriteErrorCode> {
    let ata = derive_ata(wallet, token_program, liquidity_mint)?;
    let address = account_of(&ata);
    match lookup_account(source, &address) {
        Lookup::NotFound => Ok((ata, true)),
        Lookup::Failed => Err(WriteErrorCode::DestinationTokenAccountUnavailable),
        Lookup::Found(account) => {
            if account.owner.as_str() != token_program.to_string() {
                return Err(WriteErrorCode::DestinationTokenAccountUnavailable);
            }
            let (mint, owner, _) = token_account_fields(&account.data)
                .ok_or(WriteErrorCode::DestinationTokenAccountUnavailable)?;
            if mint != *liquidity_mint || owner != *wallet {
                return Err(WriteErrorCode::DestinationTokenAccountUnavailable);
            }
            Ok((ata, false))
        }
    }
}

fn plan_deposit_impl(
    source: &mut dyn KlendAccountSource,
    request: &DepositPlanRequest,
) -> Result<TransactionPlan, WriteErrorCode> {
    let intent = &request.intent;
    validate_intent_base(intent, WriteOperation::DepositCollateral)?;
    let requested = validate_amount_deposit(intent)?;
    validate_resolution_matches_intent(intent)?;
    let program_id = expected_program(&request.context.program_id)?;
    let owner = wallet_pubkey(intent.wallet());
    let market_key = parse_pubkey(intent.market())?;
    let liquidity_mint = mint_pubkey(intent.liquidity_mint())?;
    ensure_market(source, &program_id, intent.market())?;

    let mut instructions = vec![compute_budget_instruction()?];
    let mut rent = Vec::new();
    let (market_authority, target, target_token_program, obligation_decoded, obligation_address) =
        match intent.obligation_resolution() {
            ObligationResolution::UseExisting { address } => {
                let obligation = load_obligation(
                    source,
                    &program_id,
                    address,
                    intent.wallet(),
                    intent.market(),
                    WriteErrorCode::ObligationDiscoveryIncomplete,
                )?;
                if obligation.stale {
                    return Err(WriteErrorCode::ObligationStale);
                }
                let (reserves, target) = load_obligation_reserves(
                    source,
                    &program_id,
                    intent.market(),
                    &obligation,
                    intent.reserve(),
                )?;
                let token_program = validate_reserve_common(
                    &target,
                    &program_id,
                    intent.market(),
                    Some(intent.liquidity_mint()),
                )?;
                let market_authority = derive_lending_market_authority(&program_id, &market_key)?;
                // Refresh all other obligation reserves first, then the target.
                let mut seen = BTreeSet::new();
                for deposit in &obligation.deposits {
                    if deposit.reserve == intent.reserve().as_str()
                        || !seen.insert(deposit.reserve.clone())
                    {
                        continue;
                    }
                    if let Some(reserve) = reserves.get(&deposit.reserve) {
                        instructions.push(refresh_reserve_instruction(
                            &program_id,
                            reserve,
                            &market_key,
                        )?);
                    }
                }
                for borrow in &obligation.borrows {
                    if borrow.reserve == intent.reserve().as_str()
                        || !seen.insert(borrow.reserve.clone())
                    {
                        continue;
                    }
                    if let Some(reserve) = reserves.get(&borrow.reserve) {
                        instructions.push(refresh_reserve_instruction(
                            &program_id,
                            reserve,
                            &market_key,
                        )?);
                    }
                }
                instructions.push(refresh_reserve_instruction(
                    &program_id,
                    &target,
                    &market_key,
                )?);
                let obligation_key = parse_pubkey(address)?;
                instructions.push(refresh_obligation_instruction(
                    &program_id,
                    &market_key,
                    &obligation_key,
                    Some(&obligation),
                    &reserves,
                )?);
                (
                    market_authority,
                    target,
                    token_program,
                    Some(obligation),
                    account_of(&obligation_key),
                )
            }
            ObligationResolution::CreateNew {
                pda,
                create_user_metadata,
                ..
            } => {
                let derived = derive_vanilla_obligation_pda(&program_id, &owner, &market_key)?;
                if account_of(&derived) != *pda {
                    return Err(code());
                }
                ensure_pda_available(source, pda, WriteErrorCode::ObligationDiscoveryIncomplete)?;
                let (user_metadata_pda, metadata_missing) =
                    load_user_metadata_state(source, &program_id, intent.wallet())?;
                if metadata_missing != *create_user_metadata {
                    return Err(WriteErrorCode::UserMetadataInvalid);
                }
                if metadata_missing {
                    let estimate = require_rent(
                        request.context.user_metadata_rent,
                        USER_METADATA_ACCOUNT_BYTES,
                    )?;
                    rent.push(estimate);
                    instructions.push(init_user_metadata_instruction(
                        &program_id,
                        &owner,
                        &parse_pubkey(&user_metadata_pda)?,
                    )?);
                }
                let obligation_rent =
                    require_rent(request.context.obligation_rent, OBLIGATION_ACCOUNT_BYTES)?;
                rent.push(obligation_rent);
                let pda_key = parse_pubkey(pda)?;
                instructions.push(init_obligation_instruction(
                    &program_id,
                    &owner,
                    &pda_key,
                    &market_key,
                    &parse_pubkey(&user_metadata_pda)?,
                )?);
                let target = load_reserve(source, &program_id, intent.reserve())?;
                if target.decoded.lending_market != intent.market().as_str() {
                    return Err(WriteErrorCode::ReserveMarketMismatch);
                }
                if target.decoded.farm_collateral.is_some() {
                    return Err(WriteErrorCode::CollateralStakedInFarm);
                }
                let token_program = validate_reserve_common(
                    &target,
                    &program_id,
                    intent.market(),
                    Some(intent.liquidity_mint()),
                )?;
                let market_authority = derive_lending_market_authority(&program_id, &market_key)?;
                instructions.push(refresh_reserve_instruction(
                    &program_id,
                    &target,
                    &market_key,
                )?);
                instructions.push(refresh_obligation_instruction(
                    &program_id,
                    &market_key,
                    &pda_key,
                    None,
                    &BTreeMap::new(),
                )?);
                (market_authority, target, token_program, None, pda.clone())
            }
        };
    // Reserve/obligation preconditions and exact quote.
    let reserve = &target.decoded;
    let liquidity_sf_value = reserve_total_liquidity_sf(reserve)?;
    let minted = liquidity_to_collateral_atoms(
        requested,
        liquidity_sf_value,
        reserve.collateral_mint_total_supply,
    )
    .map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
    if minted == 0 {
        return Err(WriteErrorCode::InsufficientAmount);
    }
    let actual = collateral_to_liquidity_ceil_atoms(
        minted,
        liquidity_sf_value,
        reserve.collateral_mint_total_supply,
    )
    .map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
    if actual > requested {
        return Err(WriteErrorCode::AmountOutOfBounds);
    }
    if actual == 0 {
        return Err(WriteErrorCode::InsufficientAmount);
    }
    let new_total_supply = liquidity_sf_value
        .checked_add(u128::from(actual) * SCALE_SF)
        .ok_or(WriteErrorCode::AmountOutOfBounds)?;
    let deposit_limit_sf = u128::from(reserve.deposit_limit) * SCALE_SF;
    if new_total_supply > deposit_limit_sf {
        return Err(WriteErrorCode::DepositLimitExceeded);
    }
    if let Some(obligation) = &obligation_decoded {
        if obligation.deposits.len() >= 8
            && !obligation
                .deposits
                .iter()
                .any(|deposit| deposit.reserve == intent.reserve().as_str())
        {
            return Err(WriteErrorCode::MaxReservesAsCollateral);
        }
        if reserve.disable_usage_as_coll_outside_emode
            && obligation.elevation_group == 0
            && obligation.borrow_factor_adjusted_debt_value_sf > 0
        {
            return Err(WriteErrorCode::DepositDisabledOutsideElevationGroup);
        }
        if obligation.elevation_group != 0
            && !reserve
                .elevation_groups
                .contains(&obligation.elevation_group)
        {
            return Err(WriteErrorCode::SameElevationGroupMismatch);
        }
        // Health/LTV preflight invariants for an existing obligation.
        let asset_mv = market_value_sf(actual, reserve.market_price_sf, reserve.mint_decimals)
            .map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
        let previous_collateral_mv = obligation
            .deposits
            .iter()
            .find(|deposit| deposit.reserve == intent.reserve().as_str())
            .map_or(0, |deposit| deposit.market_value_sf);
        let new_collateral_mv = previous_collateral_mv
            .checked_add(asset_mv)
            .ok_or(WriteErrorCode::AmountOutOfBounds)?;
        let new_total_deposited = obligation
            .deposited_value_sf
            .checked_add(asset_mv)
            .ok_or(WriteErrorCode::AmountOutOfBounds)?;
        if new_collateral_mv > 0 && new_collateral_mv < min_net_value_sf() {
            return Err(WriteErrorCode::NetValueRemainingTooSmall);
        }
        if obligation.deposited_value_sf != 0 && obligation.borrow_factor_adjusted_debt_value_sf > 0
        {
            // new_ltv = debt / (deposited + asset) is worse than old only when
            // the new asset value is negative (impossible), so this is a guard
            // against corrupted/zero-value accounting.
            if new_total_deposited == 0 {
                return Err(WriteErrorCode::WorseLtvBlocked);
            }
        }
        if obligation.borrow_factor_adjusted_debt_value_sf > 0
            && (reserve.price_status & REQUIRED_PRICE_FLAGS) != REQUIRED_PRICE_FLAGS
        {
            return Err(WriteErrorCode::SimulationFailed);
        }
    }

    let source_ata = deposit_source_ata(
        source,
        &owner,
        &target_token_program,
        &liquidity_mint,
        requested,
    )?;
    validate_quote_bounds(intent, actual)?;

    let obligation_key = parse_pubkey(&obligation_address)?;
    let reserve_key = parse_pubkey(&target.address)?;
    instructions.push(deposit_v2_instruction(
        &program_id,
        &owner,
        &obligation_key,
        &market_key,
        &market_authority,
        &reserve_key,
        reserve,
        &target_token_program,
        &source_ata,
        actual,
    )?);

    validate_rent(intent, &request.context, rent.clone())?;
    let quote = CollateralQuote::deposit(
        requested,
        actual,
        minted,
        reserve.mint_decimals,
        COLLATERAL_MINT_DECIMALS,
        intent.quote_bounds().min_liquidity(),
        intent.quote_bounds().max_liquidity(),
    )
    .map_err(|_| code())?;

    let lookup_tables = request
        .context
        .lookup_table_addresses
        .iter()
        .map(|address| {
            parse_pubkey(address)?;
            Ok(address.clone())
        })
        .collect::<Result<Vec<_>, WriteErrorCode>>()?;
    let plan = TransactionPlan::new(
        instructions.clone(),
        COMPUTE_UNIT_LIMIT,
        lookup_tables,
        quote,
        intent.obligation_resolution().clone(),
        intent.fee_bound(),
        rent,
        false,
    )
    .map_err(|_| code())?;
    ensure_plan_size(&plan, &request.context)?;
    Ok(plan)
}

fn plan_withdraw_impl(
    source: &mut dyn KlendAccountSource,
    request: &WithdrawPlanRequest,
) -> Result<TransactionPlan, WriteErrorCode> {
    let intent = &request.intent;
    validate_intent_base(intent, WriteOperation::WithdrawCollateral)?;
    let requested = validate_amount_withdraw(intent)?;
    validate_resolution_matches_intent(intent)?;
    if matches!(
        intent.obligation_resolution(),
        ObligationResolution::CreateNew { .. }
    ) {
        return Err(WriteErrorCode::ObligationInitUnsupportedForWithdraw);
    }
    let program_id = expected_program(&request.context.program_id)?;
    let owner = wallet_pubkey(intent.wallet());
    let market_key = parse_pubkey(intent.market())?;
    let reserve_key = parse_pubkey(intent.reserve())?;
    let liquidity_mint = mint_pubkey(intent.liquidity_mint())?;
    ensure_market(source, &program_id, intent.market())?;

    let obligation = load_obligation(
        source,
        &program_id,
        intent.obligation(),
        intent.wallet(),
        intent.market(),
        WriteErrorCode::ObligationDiscoveryIncomplete,
    )?;
    if obligation.stale {
        return Err(WriteErrorCode::ObligationStale);
    }
    let (reserves, target) = load_obligation_reserves(
        source,
        &program_id,
        intent.market(),
        &obligation,
        intent.reserve(),
    )?;
    let token_program = validate_reserve_common(
        &target,
        &program_id,
        intent.market(),
        Some(intent.liquidity_mint()),
    )?;
    let reserve = &target.decoded;
    if (obligation.num_obsolete_deposit_reserves > 0 || obligation.num_obsolete_borrow_reserves > 0)
        && reserve.status == 0
    {
        return Err(WriteErrorCode::ObligationInObsoleteReserve);
    }
    let deposit = obligation
        .deposits
        .iter()
        .find(|deposit| deposit.reserve == intent.reserve().as_str())
        .filter(|deposit| deposit.deposited_certificate_atoms > 0)
        .ok_or(WriteErrorCode::ObligationCollateralEmpty)?;
    let deposited = deposit.deposited_certificate_atoms;
    let collateral = match requested {
        Some(value) => {
            if value > deposited {
                return Err(WriteErrorCode::InsufficientAmount);
            }
            value
        }
        None => deposited,
    };
    if collateral == 0 {
        return Err(WriteErrorCode::ObligationCollateralEmpty);
    }
    let expected_liquidity = collateral_to_liquidity_checked(collateral, reserve)?;
    if expected_liquidity == 0 {
        return Err(WriteErrorCode::InsufficientAmount);
    }
    let liquidity_sf_value = reserve_total_liquidity_sf(reserve)?;
    let queued_liquidity = collateral_to_liquidity_atoms(
        reserve.queued_collateral_amount,
        liquidity_sf_value,
        reserve.collateral_mint_total_supply,
    )
    .map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
    let queued_liquidity =
        u64::try_from(queued_liquidity).map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
    let freely_available = reserve
        .total_available_amount
        .saturating_sub(queued_liquidity);
    if expected_liquidity > freely_available {
        if reserve.queued_collateral_amount > 0 {
            return Err(WriteErrorCode::WithdrawQueueRequired);
        }
        return Err(WriteErrorCode::InsufficientLiquidity);
    }
    let timestamp = request
        .context
        .current_timestamp
        .unwrap_or(u64::from(reserve.last_update_timestamp));
    let remaining_cap = remaining_withdrawal_cap(&reserve.deposit_withdrawal_cap, timestamp);
    if expected_liquidity > remaining_cap {
        return Err(WriteErrorCode::WithdrawalCapReached);
    }

    let mut projected_ltv = None;
    let mut projected_health = None;
    let has_borrows =
        !obligation.borrows.is_empty() || obligation.borrow_factor_adjusted_debt_value_sf > 0;
    if has_borrows {
        let (asset_mv, new_total_deposited, new_unhealthy_value) =
            withdraw_health_preflight(&obligation, deposit, reserve, collateral)?;
        let debt_value = obligation.borrow_factor_adjusted_debt_value_sf;
        if new_total_deposited != 0 {
            projected_ltv = ratio_decimal(debt_value, new_total_deposited);
            projected_health = if debt_value == 0 {
                None
            } else {
                ratio_decimal(new_unhealthy_value, debt_value)
            };
        }
        let _ = asset_mv;
    } else {
        let removed = mul_div_u128(
            deposit.market_value_sf,
            u128::from(collateral),
            u128::from(deposited),
        )
        .map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
        let remaining_collateral_mv = deposit.market_value_sf.saturating_sub(removed);
        if remaining_collateral_mv > 0 && remaining_collateral_mv < min_net_value_sf() {
            return Err(WriteErrorCode::NetValueRemainingTooSmall);
        }
        if obligation.deposited_value_sf > 0 {
            let remaining = obligation.deposited_value_sf.saturating_sub(removed);
            projected_ltv = ratio_decimal(0, remaining.max(1));
        }
    }
    validate_quote_bounds(intent, expected_liquidity)?;

    let destination_ata =
        withdraw_destination_ata(source, &owner, &token_program, &liquidity_mint)?;
    let (destination, requires_ata_creation) = destination_ata;
    let mut instructions = vec![compute_budget_instruction()?];
    let mut rent = Vec::new();
    if requires_ata_creation {
        let estimate = require_rent(request.context.ata_rent, ATA_ACCOUNT_BYTES)?;
        rent.push(estimate);
        instructions.push(create_ata_instruction(
            &owner,
            &destination,
            &liquidity_mint,
            &token_program,
        )?);
    }
    let mut seen = BTreeSet::new();
    for deposit_entry in &obligation.deposits {
        if deposit_entry.reserve == intent.reserve().as_str()
            || !seen.insert(deposit_entry.reserve.clone())
        {
            continue;
        }
        if let Some(other) = reserves.get(&deposit_entry.reserve) {
            instructions.push(refresh_reserve_instruction(
                &program_id,
                other,
                &market_key,
            )?);
        }
    }
    for borrow in &obligation.borrows {
        if borrow.reserve == intent.reserve().as_str() || !seen.insert(borrow.reserve.clone()) {
            continue;
        }
        if let Some(other) = reserves.get(&borrow.reserve) {
            instructions.push(refresh_reserve_instruction(
                &program_id,
                other,
                &market_key,
            )?);
        }
    }
    instructions.push(refresh_reserve_instruction(
        &program_id,
        &target,
        &market_key,
    )?);
    let obligation_key = parse_pubkey(intent.obligation())?;
    instructions.push(refresh_obligation_instruction(
        &program_id,
        &market_key,
        &obligation_key,
        Some(&obligation),
        &reserves,
    )?);
    let market_authority = derive_lending_market_authority(&program_id, &market_key)?;
    instructions.push(withdraw_v2_instruction(
        &program_id,
        &owner,
        &obligation_key,
        &market_key,
        &market_authority,
        &reserve_key,
        reserve,
        &token_program,
        &destination,
        collateral,
    )?);

    let closes_obligation =
        obligation.deposits.len() == 1 && obligation.borrows.is_empty() && collateral == deposited;
    validate_rent(intent, &request.context, rent.clone())?;
    let quote = CollateralQuote::withdraw(
        collateral,
        expected_liquidity,
        reserve.mint_decimals,
        COLLATERAL_MINT_DECIMALS,
        intent.quote_bounds().min_liquidity(),
        intent.quote_bounds().max_liquidity(),
        projected_ltv,
        projected_health,
        closes_obligation,
    )
    .map_err(|_| code())?;
    let lookup_tables = request
        .context
        .lookup_table_addresses
        .iter()
        .map(|address| {
            parse_pubkey(address)?;
            Ok(address.clone())
        })
        .collect::<Result<Vec<_>, WriteErrorCode>>()?;
    let plan = TransactionPlan::new(
        instructions,
        COMPUTE_UNIT_LIMIT,
        lookup_tables,
        quote,
        intent.obligation_resolution().clone(),
        intent.fee_bound(),
        rent,
        requires_ata_creation,
    )
    .map_err(|_| code())?;
    ensure_plan_size(&plan, &request.context)?;
    Ok(plan)
}

fn remaining_withdrawal_cap(caps: &super::layout::DecodedWithdrawalCaps, timestamp: u64) -> u64 {
    if caps.config_interval_length_seconds == 0 {
        return u64::MAX;
    }
    if caps.config_capacity < 0 {
        return 0;
    }
    let elapsed = timestamp.saturating_sub(caps.last_interval_start_timestamp)
        >= caps.config_interval_length_seconds;
    let current_total = if elapsed { 0 } else { caps.current_total };
    if current_total <= caps.config_capacity {
        (caps.config_capacity - current_total) as u64
    } else {
        0
    }
}

fn withdraw_health_preflight(
    obligation: &DecodedObligation,
    deposit: &super::layout::DecodedDeposit,
    reserve: &DecodedReserve,
    collateral: u64,
) -> Result<(u128, u128, u128), WriteErrorCode> {
    let debt = obligation.borrow_factor_adjusted_debt_value_sf;
    if debt == 0 {
        return Ok((0, obligation.deposited_value_sf, 0));
    }
    let deposited = deposit.deposited_certificate_atoms;
    if deposited == 0 {
        return Err(WriteErrorCode::ObligationCollateralEmpty);
    }
    let collateral_mv = deposit.market_value_sf;
    let allowed = obligation.allowed_borrow_value_sf;
    let max_withdraw_value_sf = if allowed <= debt {
        0
    } else if reserve.loan_to_value_pct == 0 {
        collateral_mv
    } else {
        (allowed - debt)
            .checked_mul(100)
            .and_then(|value| value.checked_div(u128::from(reserve.loan_to_value_pct)))
            .ok_or(WriteErrorCode::AmountOutOfBounds)?
    };
    if max_withdraw_value_sf == 0 {
        return Err(WriteErrorCode::WithdrawWouldViolateHealth);
    }
    let ratio_sf = u128::from(collateral)
        .checked_mul(SCALE_SF)
        .and_then(|value| value.checked_add(u128::from(deposited) - 1))
        .ok_or(WriteErrorCode::AmountOutOfBounds)?
        / u128::from(deposited);
    let withdraw_value_sf = mul_div_u128(collateral_mv, ratio_sf, SCALE_SF)
        .map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
    if withdraw_value_sf > max_withdraw_value_sf {
        return Err(WriteErrorCode::WithdrawWouldViolateHealth);
    }
    let asset_mv = mul_div_u128(collateral_mv, u128::from(collateral), u128::from(deposited))
        .map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
    if asset_mv > obligation.deposited_value_sf {
        return Err(WriteErrorCode::AmountOutOfBounds);
    }
    let new_total_deposited = obligation.deposited_value_sf - asset_mv;
    if new_total_deposited == 0 && debt > 0 {
        return Err(WriteErrorCode::LiabilitiesBiggerThanAssets);
    }
    let remaining_collateral_mv = collateral_mv.saturating_sub(asset_mv);
    if remaining_collateral_mv > 0 && remaining_collateral_mv < min_net_value_sf() {
        return Err(WriteErrorCode::NetValueRemainingTooSmall);
    }
    if new_total_deposited != 0 {
        if obligation.borrowed_assets_market_value_sf >= new_total_deposited {
            return Err(WriteErrorCode::LiabilitiesBiggerThanAssets);
        }
        let threshold_adjusted =
            mul_div_u128(asset_mv, u128::from(reserve.liquidation_threshold_pct), 100)
                .map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
        let new_unhealthy_value = obligation
            .unhealthy_borrow_value_sf
            .saturating_sub(threshold_adjusted);
        if debt >= new_unhealthy_value {
            return Err(WriteErrorCode::WorseLtvThanUnhealthyLtv);
        }
        Ok((asset_mv, new_total_deposited, new_unhealthy_value))
    } else {
        Ok((asset_mv, 0, 0))
    }
}

fn shortvec_len(value: usize) -> usize {
    let mut remaining = value;
    let mut length = 1usize;
    while remaining >= 0x80 {
        remaining >>= 7;
        length += 1;
    }
    length
}

fn ensure_plan_size(
    plan: &TransactionPlan,
    context: &CollateralPlanContext,
) -> Result<(), WriteErrorCode> {
    let mut accounts: BTreeMap<String, (bool, bool)> = BTreeMap::new();
    let mut signers: BTreeSet<String> = BTreeSet::new();
    for instruction in plan.instructions() {
        let program = instruction.program_id().as_str().to_string();
        accounts
            .entry(program)
            .and_modify(|flags| flags.1 = false)
            .or_insert((false, false));
        for account in instruction.accounts() {
            let key = account.address().as_str().to_string();
            if account.is_signer() {
                signers.insert(key.clone());
            }
            accounts
                .entry(key)
                .and_modify(|flags| {
                    flags.0 |= account.is_writable();
                    flags.1 |= account.is_signer();
                })
                .or_insert((account.is_writable(), account.is_signer()));
        }
    }
    let lookup_accounts: BTreeSet<String> = context
        .lookup_table_accounts
        .iter()
        .map(|account| account.as_str().to_string())
        .collect();
    let use_v0 = !plan.lookup_table_addresses().is_empty();
    let mut static_keys = 0usize;
    let mut writable_lookup = 0usize;
    let mut readonly_lookup = 0usize;
    for (key, (writable, signer)) in &accounts {
        let compressible = use_v0 && !signer && lookup_accounts.contains(key);
        if compressible {
            if *writable {
                writable_lookup += 1;
            } else {
                readonly_lookup += 1;
            }
        } else {
            static_keys += 1;
        }
    }
    let total_keys = static_keys + writable_lookup + readonly_lookup;
    if total_keys > 256 || writable_lookup > 255 || readonly_lookup > 255 {
        return Err(WriteErrorCode::TransactionTooLarge);
    }
    let mut size = if use_v0 { 1usize } else { 0usize };
    size += 3; // header
    size += shortvec_len(static_keys) + static_keys * 32;
    size += 32; // recent blockhash
    size += shortvec_len(plan.instructions().len());
    for instruction in plan.instructions() {
        size += 1; // program id index
        let meta_len = instruction.accounts().len();
        size += shortvec_len(meta_len) + meta_len;
        let data_len = instruction.data().len();
        size += shortvec_len(data_len) + data_len;
    }
    if use_v0 {
        size += shortvec_len(plan.lookup_table_addresses().len());
        for (index, _) in plan.lookup_table_addresses().iter().enumerate() {
            let writable = if index == 0 { writable_lookup } else { 0 };
            let readonly = if index == 0 { readonly_lookup } else { 0 };
            size += 32;
            size += shortvec_len(writable) + writable;
            size += shortvec_len(readonly) + readonly;
        }
    }
    let signature_count = signers.len().max(1);
    size += shortvec_len(signature_count) + signature_count * 64;
    if size > MAX_TRANSACTION_BYTES {
        return Err(WriteErrorCode::TransactionTooLarge);
    }
    Ok(())
}

fn custom_error_code(custom: u32) -> Option<WriteErrorCode> {
    let mapped = match custom {
        6003 => WriteErrorCode::InvalidAmount,
        6006 => WriteErrorCode::ContractViolation,
        6008 => WriteErrorCode::InsufficientLiquidity,
        6009 => WriteErrorCode::ReserveStale,
        6010 | 6011 | 6116 => WriteErrorCode::WithdrawWouldViolateHealth,
        6017 => WriteErrorCode::ObligationStale,
        6018 => WriteErrorCode::MaxReservesAsCollateral,
        6019 => WriteErrorCode::ObligationOwnerMismatch,
        6026 => WriteErrorCode::ObligationCollateralEmpty,
        6064 => WriteErrorCode::WithdrawalCapReached,
        6068 => WriteErrorCode::InconsistentElevationGroup,
        6073 => WriteErrorCode::ReserveVersionMismatch,
        6082 => WriteErrorCode::ReserveObsolete,
        6084 => WriteErrorCode::ObligationInObsoleteReserve,
        6090 => WriteErrorCode::DepositLimitExceeded,
        6092 => WriteErrorCode::NetValueRemainingTooSmall,
        6093 => WriteErrorCode::WorseLtvBlocked,
        6094 => WriteErrorCode::LiabilitiesBiggerThanAssets,
        6110 => WriteErrorCode::DepositDisabledOutsideElevationGroup,
        6114 => WriteErrorCode::ObligationMarketMismatch,
        6119 => WriteErrorCode::WorseLtvThanUnhealthyLtv,
        6120 => WriteErrorCode::CollateralStakedInFarm,
        6175 => WriteErrorCode::ReserveEmergencyMode,
        6189 => WriteErrorCode::ContractViolation,
        _ => WriteErrorCode::SimulationFailed,
    };
    Some(mapped)
}

fn parse_custom_code(text: &str) -> Option<u32> {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut search_from = 0usize;
    while let Some(relative) = lower[search_from..].find("custom") {
        let mut index = search_from + relative + "custom".len();
        while index < bytes.len() && !bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index >= bytes.len() {
            break;
        }
        let (value, next) =
            if bytes[index] == b'0' && index + 1 < bytes.len() && bytes[index + 1] == b'x' {
                let start = index + 2;
                let mut end = start;
                while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
                    end += 1;
                }
                let parsed = u32::from_str_radix(&lower[start..end], 16).ok();
                (parsed, end)
            } else {
                let start = index;
                let mut end = start;
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
                let parsed = lower[start..end].parse::<u32>().ok();
                (parsed, end)
            };
        if let Some(value) = value
            && (6_000..=6_200).contains(&value)
        {
            return Some(value);
        }
        search_from = next.max(search_from + 1);
    }
    None
}

fn classify_failure(failure: &SimulationFailure) -> WriteErrorCode {
    let combined = format!(
        "{}\n{}",
        failure.error.as_deref().unwrap_or(""),
        failure.logs.join("\n")
    );
    if let Some(custom) = parse_custom_code(&combined)
        && let Some(mapped) = custom_error_code(custom)
    {
        return mapped;
    }
    let text = combined.to_ascii_lowercase();
    let checks: &[(&str, WriteErrorCode)] = &[
        (
            "withdrawtoolarge",
            WriteErrorCode::WithdrawWouldViolateHealth,
        ),
        (
            "withdraw amount too large",
            WriteErrorCode::WithdrawWouldViolateHealth,
        ),
        (
            "withdrawtoosmall",
            WriteErrorCode::WithdrawWouldViolateHealth,
        ),
        (
            "withdraw amount too small",
            WriteErrorCode::WithdrawWouldViolateHealth,
        ),
        (
            "maximumwithdrawvaluezero",
            WriteErrorCode::WithdrawWouldViolateHealth,
        ),
        (
            "maximum withdrawable value",
            WriteErrorCode::WithdrawWouldViolateHealth,
        ),
        (
            "insufficientliquidity",
            WriteErrorCode::InsufficientLiquidity,
        ),
        (
            "insufficient liquidity",
            WriteErrorCode::InsufficientLiquidity,
        ),
        ("withdrawalcapreached", WriteErrorCode::WithdrawalCapReached),
        (
            "withdrawal cap is reached",
            WriteErrorCode::WithdrawalCapReached,
        ),
        (
            "farmaccountsmissing",
            WriteErrorCode::CollateralStakedInFarm,
        ),
        (
            "farm accounts to refresh are missing",
            WriteErrorCode::CollateralStakedInFarm,
        ),
        (
            "collateralstakedinfarm",
            WriteErrorCode::CollateralStakedInFarm,
        ),
        ("reservestale", WriteErrorCode::ReserveStale),
        (
            "reserve state needs to be refreshed",
            WriteErrorCode::ReserveStale,
        ),
        ("obligationstale", WriteErrorCode::ObligationStale),
        (
            "obligation state needs to be refreshed",
            WriteErrorCode::ObligationStale,
        ),
        ("reserveobsolete", WriteErrorCode::ReserveObsolete),
        (
            "reserve is marked as obsolete",
            WriteErrorCode::ReserveObsolete,
        ),
        ("reservedeprecated", WriteErrorCode::ReserveVersionMismatch),
        (
            "reserve was deprecated",
            WriteErrorCode::ReserveVersionMismatch,
        ),
        ("reserveemergencymode", WriteErrorCode::ReserveEmergencyMode),
        (
            "reserve emergency mode is enabled",
            WriteErrorCode::ReserveEmergencyMode,
        ),
        ("depositlimitexceeded", WriteErrorCode::DepositLimitExceeded),
        (
            "cannot deposit above deposit limit",
            WriteErrorCode::DepositLimitExceeded,
        ),
        ("worseltvblocked", WriteErrorCode::WorseLtvBlocked),
        (
            "cannot get the obligation in a worse position",
            WriteErrorCode::WorseLtvBlocked,
        ),
        (
            "netvalueremainingtoosmall",
            WriteErrorCode::NetValueRemainingTooSmall,
        ),
        (
            "net value remaining too small",
            WriteErrorCode::NetValueRemainingTooSmall,
        ),
        (
            "liabilitiesbiggerthanassets",
            WriteErrorCode::LiabilitiesBiggerThanAssets,
        ),
        (
            "liabilities than assets",
            WriteErrorCode::LiabilitiesBiggerThanAssets,
        ),
        (
            "worseltvthanunhealthyltv",
            WriteErrorCode::WorseLtvThanUnhealthyLtv,
        ),
        (
            "worse ltv than unhealthy ltv",
            WriteErrorCode::WorseLtvThanUnhealthyLtv,
        ),
        (
            "obligationcollateralempty",
            WriteErrorCode::ObligationCollateralEmpty,
        ),
        (
            "obligation collateral is empty",
            WriteErrorCode::ObligationCollateralEmpty,
        ),
        (
            "obligationinobsoletereserve",
            WriteErrorCode::ObligationInObsoleteReserve,
        ),
        (
            "obsolete reserve",
            WriteErrorCode::ObligationInObsoleteReserve,
        ),
        (
            "inconsistentelevationgroup",
            WriteErrorCode::InconsistentElevationGroup,
        ),
        (
            "elevation group and the reserve",
            WriteErrorCode::InconsistentElevationGroup,
        ),
        (
            "depositdisabledoutsideelevationgroup",
            WriteErrorCode::DepositDisabledOutsideElevationGroup,
        ),
        (
            "outside elevation group",
            WriteErrorCode::DepositDisabledOutsideElevationGroup,
        ),
        (
            "obligationreservelimit",
            WriteErrorCode::MaxReservesAsCollateral,
        ),
        (
            "obligation reserve limit exceeded",
            WriteErrorCode::MaxReservesAsCollateral,
        ),
        ("blockhashnotfound", WriteErrorCode::BlockhashExpired),
        ("blockhash expired", WriteErrorCode::BlockhashExpired),
        (
            "insufficientfundsforrent",
            WriteErrorCode::InsufficientRentBalance,
        ),
        (
            "accountalreadyinitialized",
            WriteErrorCode::ObligationPdaOccupied,
        ),
        ("already in use", WriteErrorCode::ObligationPdaOccupied),
    ];
    for (needle, mapped) in checks {
        if text.contains(needle) {
            return *mapped;
        }
    }
    WriteErrorCode::SimulationFailed
}
