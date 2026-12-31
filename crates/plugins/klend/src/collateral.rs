//! KLend obligation discovery, collateral quote/planning and simulation error
//! classification.
//!
//! The task object owns the injected account source and exposes only the
//! planning entry points declared in the public surface. Protocol layouts,
//! instruction construction, PDA derivation and fixed-point rounding remain
//! private to this plugin.

//! Shared private KLend wire helpers, PDA derivation, account lookup and
//! verification primitives used by the read, position and Farm modules.
//!
//! Every item here is crate-private; no public task, DTO or constructor is
//! exposed. Protocol layouts, instruction construction, PDA derivation and
//! fixed-point rounding remain private to this plugin.

use std::str::FromStr;

use solana_pubkey::Pubkey;
use uniclaviger_data::position::{PositionRiskValues, RiskRatioReason};
use uniclaviger_data::shapes::{AccountId, ChainAccount, ExactDecimal, WalletAddress};
use uniclaviger_data::write::*;

use super::fixed::SCALE_SF;
use super::layout::{DecodedObligation, DecodedReserve, decode_obligation, decode_user_metadata};
use super::rpc::{AccountResponse, KlendAccountSource};
#[allow(unused_imports)]
use super::{fixed, layout};

#[path = "position_farm.rs"]
pub(crate) mod position_farm;
#[path = "position_risk.rs"]
pub(crate) mod position_risk;
#[path = "collateral/refresh.rs"]
pub(crate) mod refresh;
#[path = "collateral/snapshot.rs"]
pub(crate) mod snapshot;

pub(crate) const COMPUTE_BUDGET_PROGRAM_ID: &str = "ComputeBudget111111111111111111111111111111";
pub(crate) const TOKEN_PROGRAM_BYTES: [u8; 32] = [
    6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237,
    95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
];
pub(crate) const TOKEN_2022_PROGRAM_BYTES: [u8; 32] = [
    6, 221, 246, 225, 238, 117, 143, 222, 24, 66, 93, 188, 228, 108, 205, 218, 182, 26, 252, 77,
    131, 185, 13, 39, 254, 189, 249, 40, 216, 161, 139, 252,
];
pub(crate) const ASSOCIATED_TOKEN_PROGRAM_ID: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
pub(crate) const SYSTEM_PROGRAM_ID: &str = "11111111111111111111111111111111";
pub(crate) const SYSVAR_RENT_ID: &str = "SysvarRent111111111111111111111111111111111";
pub(crate) const SYSVAR_INSTRUCTIONS_ID: &str = "Sysvar1nstructions1111111111111111111111111";
pub(crate) const FARMS_PROGRAM_ID: &str = "FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr";
pub(crate) const KLEND_PROGRAM_BYTES: [u8; 32] = [
    4, 178, 172, 177, 18, 88, 204, 227, 104, 44, 65, 139, 168, 114, 255, 61, 249, 17, 2, 113, 47,
    21, 175, 18, 182, 190, 105, 179, 67, 91, 0, 8,
];
pub(crate) const ATA_PROGRAM_BYTES: [u8; 32] = [
    140, 151, 37, 143, 78, 36, 137, 241, 187, 61, 16, 41, 20, 142, 13, 131, 11, 90, 19, 153, 218,
    255, 16, 132, 4, 142, 123, 216, 219, 233, 248, 89,
];
pub(crate) const SYSVAR_INSTRUCTIONS_BYTES: [u8; 32] = [
    6, 167, 213, 23, 24, 123, 209, 102, 53, 218, 212, 4, 85, 253, 194, 192, 193, 36, 198, 143, 33,
    86, 117, 165, 219, 186, 203, 95, 8, 0, 0, 0,
];
pub(crate) const KLEND_PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";

pub(crate) const COMPUTE_UNIT_LIMIT: u32 = 1_000_000;
#[allow(unused_imports)]
pub(crate) use super::observed::MAX_SCAN_PAGES;
pub(crate) const ATA_ACCOUNT_BYTES: u32 = 165;
pub(crate) const COLLATERAL_MINT_DECIMALS: u8 = 6;

pub(crate) const INIT_USER_METADATA_DISCRIMINATOR: [u8; 8] = [117, 169, 176, 69, 197, 23, 15, 162];
pub(crate) const INIT_OBLIGATION_DISCRIMINATOR: [u8; 8] = [251, 10, 231, 76, 27, 11, 159, 96];
pub(crate) const REFRESH_RESERVE_DISCRIMINATOR: [u8; 8] = [2, 218, 138, 235, 79, 201, 25, 102];
pub(crate) const REFRESH_OBLIGATION_DISCRIMINATOR: [u8; 8] = [33, 132, 147, 228, 151, 192, 72, 89];
pub(crate) const DEPOSIT_V2_DISCRIMINATOR: [u8; 8] = [216, 224, 191, 27, 204, 151, 102, 175];
pub(crate) const WITHDRAW_V2_DISCRIMINATOR: [u8; 8] = [235, 52, 119, 152, 149, 197, 20, 7];

pub(crate) const PRICE_LOADED: u8 = 0b0000_0001;
pub(crate) const PRICE_AGE_CHECKED: u8 = 0b0000_0010;
pub(crate) const PRICE_USAGE_ALLOWED: u8 = 0b0010_0000;
pub(crate) const REQUIRED_PRICE_FLAGS: u8 = PRICE_LOADED | PRICE_AGE_CHECKED | PRICE_USAGE_ALLOWED;

pub(crate) fn code() -> WriteErrorCode {
    WriteErrorCode::ContractViolation
}

/// Account lookup outcome used by private discovery/planning helpers.
pub(crate) enum Lookup {
    Found(ChainAccount),
    NotFound,
    Failed,
}

pub(crate) fn lookup_account(source: &mut dyn KlendAccountSource, address: &AccountId) -> Lookup {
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

pub(crate) fn parse_pubkey(account: &AccountId) -> Result<Pubkey, WriteErrorCode> {
    Pubkey::from_str(account.as_str()).map_err(|_| code())
}

pub(crate) fn parse_pubkey_text(text: &str) -> Result<Pubkey, WriteErrorCode> {
    Pubkey::from_str(text).map_err(|_| code())
}

pub(crate) fn expected_program(program_id: &AccountId) -> Result<Pubkey, WriteErrorCode> {
    if program_id.as_str() != KLEND_PROGRAM_ID {
        return Err(code());
    }
    parse_pubkey(program_id)
}

pub(crate) fn account_of(pubkey: &Pubkey) -> AccountId {
    AccountId::new(pubkey.to_string())
}
pub(crate) fn wallet_pubkey(wallet: &WalletAddress) -> Pubkey {
    Pubkey::new_from_array(wallet.bytes())
}

pub(crate) fn ensure_market(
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

pub(crate) fn load_obligation(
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

pub(crate) fn token_program_pubkey() -> Pubkey {
    Pubkey::new_from_array(TOKEN_PROGRAM_BYTES)
}

pub(crate) fn token_2022_program_pubkey() -> Pubkey {
    Pubkey::new_from_array(TOKEN_2022_PROGRAM_BYTES)
}

pub(crate) fn validated_token_program_text(
    reserve_token_program: Option<&str>,
) -> Result<Pubkey, WriteErrorCode> {
    let token_program = parse_pubkey_text(reserve_token_program.ok_or_else(code)?)?;
    if token_program != token_program_pubkey() && token_program != token_2022_program_pubkey() {
        return Err(code());
    }
    Ok(token_program)
}

pub(crate) fn validated_token_program(reserve: &DecodedReserve) -> Result<Pubkey, WriteErrorCode> {
    validated_token_program_text(reserve.token_program.as_deref())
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

pub(crate) fn validate_reserve_pdas(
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

pub(crate) fn derive_ata(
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

pub(crate) fn meta(
    address: &Pubkey,
    is_signer: bool,
    is_writable: bool,
) -> Result<AccountMetaPlan, WriteErrorCode> {
    AccountMetaPlan::new(account_of(address), is_signer, is_writable).map_err(|_| code())
}

pub(crate) fn placeholder(program_id: &Pubkey) -> Result<AccountMetaPlan, WriteErrorCode> {
    meta(program_id, false, false)
}

pub(crate) fn option_meta(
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

pub(crate) fn instruction(
    kind: InstructionKind,
    program_id: &Pubkey,
    accounts: Vec<AccountMetaPlan>,
    data: Vec<u8>,
) -> Result<InstructionPlan, WriteErrorCode> {
    InstructionPlan::new(kind, account_of(program_id), accounts, data).map_err(|_| code())
}

pub(crate) fn compute_budget_instruction() -> Result<InstructionPlan, WriteErrorCode> {
    let program = parse_pubkey_text(COMPUTE_BUDGET_PROGRAM_ID)?;
    let mut data = Vec::with_capacity(5);
    data.push(2);
    data.extend_from_slice(&COMPUTE_UNIT_LIMIT.to_le_bytes());
    instruction(InstructionKind::ComputeBudget, &program, Vec::new(), data)
}

pub(crate) fn init_user_metadata_instruction(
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

pub(crate) fn init_obligation_instruction(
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
pub(crate) fn obligation_referrer(
    obligation: &DecodedObligation,
) -> Result<Option<Pubkey>, WriteErrorCode> {
    let key = parse_pubkey_text(&obligation.referrer)?;
    if key == Pubkey::default() {
        Ok(None)
    } else {
        Ok(Some(key))
    }
}
pub(crate) fn create_ata_instruction(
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

pub(crate) fn token_account_fields(data: &[u8]) -> Option<(Pubkey, Pubkey, u64)> {
    if data.len() < 72 {
        return None;
    }
    let mint = Pubkey::try_from(&data[..32]).ok()?;
    let owner = Pubkey::try_from(&data[32..64]).ok()?;
    let amount = u64::from_le_bytes(data[64..72].try_into().ok()?);
    Some((mint, owner, amount))
}
pub(crate) fn load_user_metadata_state(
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

pub(crate) fn ensure_pda_available(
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

pub(crate) fn shortvec_len(value: usize) -> usize {
    let mut remaining = value;
    let mut length = 1usize;
    while remaining >= 0x80 {
        remaining >>= 7;
        length += 1;
    }
    length
}

pub(crate) fn sf_decimal(sf: u128) -> Result<ExactDecimal, WriteErrorCode> {
    super::fixed::ratio_decimal(sf, SCALE_SF).ok_or(WriteErrorCode::AmountOutOfBounds)
}

pub(crate) fn ratio_decimal_exact(
    ratio: super::collateral::position_risk::FixedRatio,
) -> Result<ExactDecimal, WriteErrorCode> {
    super::fixed::ratio_decimal(ratio.numerator, ratio.denominator)
        .ok_or(WriteErrorCode::AmountOutOfBounds)
}

pub(crate) fn risk_values(
    metrics: &super::collateral::position_risk::HealthMetrics,
) -> Result<PositionRiskValues, WriteErrorCode> {
    use super::collateral::position_risk::RatioUndefined;
    let ltv = metrics.ltv.map(ratio_decimal_exact).transpose()?;
    let raw_ltv = metrics.raw_ltv.map(ratio_decimal_exact).transpose()?;
    let health = metrics.health.map(ratio_decimal_exact).transpose()?;
    let ltv_reason = if ltv.is_some() {
        None
    } else {
        Some(match metrics.ltv_undefined {
            Some(RatioUndefined::NoDebt) => RiskRatioReason::NoDebt,
            _ => RiskRatioReason::EmptyCollateral,
        })
    };
    let health_reason = if health.is_some() {
        None
    } else {
        Some(match metrics.health_undefined {
            Some(RatioUndefined::EmptyCollateral) => RiskRatioReason::EmptyCollateral,
            _ => RiskRatioReason::NoDebt,
        })
    };
    PositionRiskValues::new(
        sf_decimal(metrics.deposited_value_sf)?,
        sf_decimal(metrics.borrowed_assets_market_value_sf)?,
        sf_decimal(metrics.borrow_factor_adjusted_debt_value_sf)?,
        sf_decimal(metrics.allowed_borrow_value_sf)?,
        sf_decimal(metrics.unhealthy_borrow_value_sf)?,
        sf_decimal(metrics.borrowable_value_sf)?,
        ltv,
        ltv_reason,
        raw_ltv,
        health,
        health_reason,
    )
    .map_err(|_| code())
}

pub(crate) fn target_debt_decimal(
    obligation: &DecodedObligation,
    reserve_address: &str,
    liquidity_decimals: u8,
) -> Result<ExactDecimal, WriteErrorCode> {
    if let Some(borrow) = obligation
        .borrows
        .iter()
        .find(|borrow| borrow.reserve == reserve_address)
    {
        super::fixed::scaled_fraction_to_token_amount(borrow.borrowed_amount_sf, liquidity_decimals)
            .map_err(|_| WriteErrorCode::AmountOutOfBounds)
    } else {
        ExactDecimal::parse("0").map_err(|_| code())
    }
}
