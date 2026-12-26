#![allow(dead_code)]

//! T16 net-liquidity borrow planning over a verified KLend position.
//!
//! This private module consumes the T11 confirmed position verifier,
//! shared refresh prefix and health primitives. It re-plans a borrow for an
//! exact wallet net receipt: the borrow instruction carries `N`, the reserve
//! origination fee is assessed exclusively and split into protocol/referral
//! parts exactly like vendored KLend, and the full-position risk view is
//! computed before and after the debt increase. No signer, transaction
//! signature, RPC transport or submission path exists here.

use std::collections::BTreeMap;

use kamino_agent_data::position::{
    NetLiquidityN, PositionAction, PositionBorrowQuote, PositionFeeBreakdown, PositionPlan,
    PositionPolicy, PositionQuote, PositionRisk, PositionRiskValues, PositionTargetView,
    RiskRatioReason,
};
use kamino_agent_data::shapes::{AccountId, ExactDecimal, MintId, Scope, WalletAddress};
use kamino_agent_data::write::{
    AccountMetaPlan, InstructionKind, InstructionPlan, MAX_TRANSACTION_BYTES, ObligationResolution,
    QuoteBounds, RentEstimate, WriteErrorCode,
};
use solana_pubkey::Pubkey;

use crate::collateral::position_risk::{
    HealthMetrics, OracleObservation, PositionRefresh, RatioUndefined, RiskError, borrow_factor_sf,
    check_below_obligation_allowed_borrow_value, check_below_reserve_utilization_limit,
    check_borrow_possible, check_post_borrow_invariants, freely_available_liquidity_amount,
    health_metrics, liquidity_fraction_to_market_value_sf, remaining_borrow_capacity_sf,
    remaining_borrow_value_sf, remaining_withdrawal_caps_amount,
};
use crate::collateral::refresh::{build_single_v2_instructions_refreshed, refresh_position};
use crate::collateral::snapshot::VerifiedPosition;
use crate::collateral::{ReservePdaScheme, derive_lending_market_authority, derive_reserve_pdas};
use crate::layout::{DecodedObligation, DecodedReserve};
use crate::rpc::{AccountResponse, KlendAccountSource};

const KLEND_PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const COMPUTE_UNIT_LIMIT: u32 = 1_000_000;
const ATA_ACCOUNT_BYTES: u32 = 165;
const BORROW_SLOTS: usize = 5;
const BORROW_PERMISSION_BIT: u64 = 1 << 1;

const ASSOCIATED_TOKEN_PROGRAM_ID: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const SYSTEM_PROGRAM_ID: &str = "11111111111111111111111111111111";
const SYSVAR_INSTRUCTIONS_ID: &str = "Sysvar1nstructions1111111111111111111111111";
const FARMS_PROGRAM_ID: &str = "FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr";

const TOKEN_PROGRAM_BYTES: [u8; 32] = [
    6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237,
    95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
];

/// Anchor discriminator for `global:borrow_obligation_liquidity_v2`
/// (`sha256("global:borrow_obligation_liquidity_v2")[..8]`).
pub(crate) const BORROW_V2_DISCRIMINATOR: [u8; 8] =
    [0xa1, 0x80, 0x8f, 0xf5, 0xab, 0xc7, 0xc2, 0x06];

const SCALE_EXPONENT: u32 = 60;
const SCALE_SF: u128 = 1u128 << SCALE_EXPONENT;
const MAX_POSITION_AMOUNT: u64 = 18_446_744_073_709_551_614;

fn contract() -> WriteErrorCode {
    WriteErrorCode::ContractViolation
}

fn map_safe(_error: kamino_agent_data::shapes::SafeError) -> PositionError {
    PositionError::from_write(WriteErrorCode::ContractViolation)
}

use kamino_agent_data::position::PositionError;

/// Host-supplied planning context for a borrow. Rent is only required when
/// the wallet destination ATA does not exist and must be created atomically.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BorrowPlanContext {
    pub(crate) wallet_sol_balance: Option<u64>,
    pub(crate) ata_rent: Option<RentEstimate>,
}

/// Inputs for planning one net-liquidity borrow over a verified position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BorrowPlanRequest {
    pub(crate) scope: Scope,
    pub(crate) reserve: AccountId,
    pub(crate) policy: PositionPolicy,
    pub(crate) quote_bounds: QuoteBounds,
    pub(crate) observations: BTreeMap<String, Vec<OracleObservation>>,
    pub(crate) context: BorrowPlanContext,
}

fn map_risk(error: RiskError) -> PositionError {
    use PositionError as PE;
    use WriteErrorCode as WE;
    match error {
        RiskError::BorrowingDisabled
        | RiskError::BorrowingDisabledOutsideElevationGroup
        | RiskError::ElevationGroupNewLoansDisabled
        | RiskError::ObligationMarkedForDeleveraging => PE::BorrowDisabled,
        RiskError::BorrowTooLarge
        | RiskError::BorrowLimitExceeded
        | RiskError::ElevationGroupBorrowLimitExceeded
        | RiskError::BorrowingAboveUtilizationRateDisabled => PE::BorrowLimitExceeded,
        RiskError::InsufficientLiquidity => PE::from_write(WE::InsufficientLiquidity),
        RiskError::WithdrawalCapReached => PE::from_write(WE::WithdrawalCapReached),
        RiskError::PriceNotValid
        | RiskError::InvalidPriceExponent(_)
        | RiskError::InvalidOracleConfig
        | RiskError::InvalidTwapConfig => PE::PriceInvalid,
        RiskError::ReserveStale => PE::from_write(WE::ReserveStale),
        RiskError::ObligationStale => PE::from_write(WE::ObligationStale),
        RiskError::ObligationDepositsEmpty | RiskError::ObligationDepositsZero => {
            PE::from_write(WE::ObligationCollateralEmpty)
        }
        RiskError::ObligationInObsoleteReserve => PE::from_write(WE::ObligationInObsoleteReserve),
        RiskError::InconsistentElevationGroup
        | RiskError::ElevationGroupDebtReserveAsCollateral => {
            PE::from_write(WE::InconsistentElevationGroup)
        }
        RiskError::ElevationGroupHasAnotherDebtReserve => {
            PE::from_write(WE::SameElevationGroupMismatch)
        }
        RiskError::ObligationCollateralExceedsElevationGroupLimit => {
            PE::from_write(WE::MaxReservesAsCollateral)
        }
        RiskError::ReserveDebtMaturityReached => PE::UnsupportedConfiguration,
        RiskError::NetValueRemainingTooSmall => PE::from_write(WE::NetValueRemainingTooSmall),
        RiskError::LiabilitiesBiggerThanAssets => PE::from_write(WE::LiabilitiesBiggerThanAssets),
        RiskError::WorseLtvThanUnhealthyLtv => PE::from_write(WE::WorseLtvThanUnhealthyLtv),
        RiskError::WorseLtvBlocked => PE::from_write(WE::WorseLtvBlocked),
        RiskError::InvalidInterestRateBasis(_)
        | RiskError::InvalidReserveStatus(_)
        | RiskError::InvalidBorrowRateCurve(_)
        | RiskError::DivisionByZero
        | RiskError::NonZeroWithoutSupply
        | RiskError::Underflow
        | RiskError::Overflow
        | RiskError::ZeroFactor
        | RiskError::FactorRegression
        | RiskError::FactorScaleMismatch
        | RiskError::SlotRegression
        | RiskError::TimestampOutOfRange
        | RiskError::InvalidElevationGroup
        | RiskError::InvalidAccountInput => PE::from_write(WE::ContractViolation),
    }
}

fn parse_pubkey_text(text: &str) -> Result<Pubkey, PositionError> {
    text.parse::<Pubkey>().map_err(|_| map_safe_safe())
}

fn map_safe_safe() -> PositionError {
    PositionError::from_write(contract())
}

fn account_of(pubkey: &Pubkey) -> AccountId {
    AccountId::new(pubkey.to_string())
}

fn meta(
    address: &Pubkey,
    is_signer: bool,
    is_writable: bool,
) -> Result<AccountMetaPlan, PositionError> {
    AccountMetaPlan::new(account_of(address), is_signer, is_writable).map_err(map_safe)
}

fn instruction(
    kind: InstructionKind,
    program_id: &Pubkey,
    accounts: Vec<AccountMetaPlan>,
    data: Vec<u8>,
) -> Result<InstructionPlan, PositionError> {
    InstructionPlan::new(kind, account_of(program_id), accounts, data).map_err(map_safe)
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

fn token_2022_program_pubkey() -> Pubkey {
    // SPL Token-2022 program id bytes (TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb).
    "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        .parse()
        .expect("token-2022 program id")
}

/// Compute the exclusive origination fee split for an exact net borrow.
/// Returns `(gross_liquidity, total_fee_rounded, protocol_fee, referral_fee)`.
fn compute_borrow_fees(
    net: u64,
    origination_fee_sf: u64,
    referral_fee_bps: u16,
    has_referrer: bool,
) -> Result<(u64, u64, u64, u64), PositionError> {
    let amount_sf = u128::from(net)
        .checked_shl(SCALE_EXPONENT)
        .ok_or_else(|| PositionError::from_write(WriteErrorCode::AmountOutOfBounds))?;
    let rate_sf = u128::from(origination_fee_sf);
    if rate_sf == 0 || net == 0 {
        let gross = net
            .checked_add(0)
            .ok_or_else(|| PositionError::from_write(WriteErrorCode::AmountOutOfBounds))?;
        return Ok((gross, 0, 0, 0));
    }
    // Exclusive fee: floor(N * rate) in U68F60 bits, minimum 1 whole unit.
    let fee_product = u128::from(net)
        .checked_mul(rate_sf)
        .ok_or_else(|| PositionError::from_write(WriteErrorCode::AmountOutOfBounds))?;
    let fee_bits = fee_product.max(SCALE_SF);
    if fee_bits >= amount_sf {
        return Err(PositionError::BorrowTooSmall);
    }
    let total_fee = sf_to_round_u64(fee_bits)?;
    let referral_fee = if has_referrer && referral_fee_bps > 0 {
        if referral_fee_bps == 10_000 {
            total_fee
        } else {
            let bps_sf = u128::from(referral_fee_bps)
                .checked_mul(SCALE_SF)
                .ok_or_else(|| PositionError::from_write(WriteErrorCode::AmountOutOfBounds))?
                / 10_000;
            let referral_bits = mul_sf_floor(fee_bits, bps_sf)?;
            u64::try_from(referral_bits >> SCALE_EXPONENT)
                .map_err(|_| PositionError::from_write(WriteErrorCode::AmountOutOfBounds))?
        }
    } else {
        0
    };
    if referral_fee > total_fee {
        return Err(PositionError::from_write(contract()));
    }
    let protocol_fee = total_fee - referral_fee;
    let gross = net
        .checked_add(total_fee)
        .ok_or_else(|| PositionError::from_write(WriteErrorCode::AmountOutOfBounds))?;
    if gross > MAX_POSITION_AMOUNT {
        return Err(PositionError::from_write(WriteErrorCode::AmountOutOfBounds));
    }
    Ok((gross, total_fee, protocol_fee, referral_fee))
}

fn mul_sf_floor(a: u128, b: u128) -> Result<u128, PositionError> {
    use crate::fixed::sf_mul;
    sf_mul(a, b).map_err(|_| PositionError::from_write(WriteErrorCode::AmountOutOfBounds))
}

fn sf_to_round_u64(bits: u128) -> Result<u64, PositionError> {
    use crate::fixed::sf_to_round_u64;
    sf_to_round_u64(bits).map_err(|_| PositionError::from_write(WriteErrorCode::AmountOutOfBounds))
}

fn exact_decimal_sf(sf: u128) -> Result<ExactDecimal, PositionError> {
    // Exact decimal expansion of sf / 2^60. The binary denominator 2^60 has a
    // terminating decimal expansion of at most 60 fractional digits.
    const DENOMINATOR: u128 = 1u128 << 60;
    let mut integer = String::new();
    let mut remainder: u128 = 0;
    for ch in sf.to_string().bytes() {
        let digit = u128::from(ch - b'0');
        let current = remainder * 10 + digit;
        let q = current / DENOMINATOR;
        remainder = current % DENOMINATOR;
        if !integer.is_empty() || q != 0 {
            integer.push(char::from(b'0' + u8::try_from(q).unwrap_or(0)));
        }
    }
    if integer.is_empty() {
        integer.push('0');
    }
    let mut fraction = String::new();
    let mut rem = remainder;
    while rem != 0 && fraction.len() < 60 {
        rem *= 10;
        let digit = u8::try_from(rem / DENOMINATOR).unwrap_or(0);
        fraction.push(char::from(b'0' + digit));
        rem %= DENOMINATOR;
    }
    while fraction.ends_with('0') {
        fraction.pop();
    }
    let text = if fraction.is_empty() {
        integer
    } else {
        format!("{integer}.{fraction}")
    };
    ExactDecimal::parse(text).map_err(map_safe)
}

fn render_atoms(atoms: u128, decimals: u8) -> Result<ExactDecimal, PositionError> {
    use crate::fixed::render_atoms;
    Ok(render_atoms(atoms, decimals))
}

fn risk_values(health: &HealthMetrics) -> Result<PositionRiskValues, PositionError> {
    let reason = |undefined: Option<RatioUndefined>| {
        undefined.map(|value| match value {
            RatioUndefined::NoDebt => RiskRatioReason::NoDebt,
            RatioUndefined::EmptyCollateral => RiskRatioReason::EmptyCollateral,
        })
    };
    PositionRiskValues::new(
        exact_decimal_sf(health.deposited_value_sf)?,
        exact_decimal_sf(health.borrowed_assets_market_value_sf)?,
        exact_decimal_sf(health.borrow_factor_adjusted_debt_value_sf)?,
        exact_decimal_sf(health.allowed_borrow_value_sf)?,
        exact_decimal_sf(health.unhealthy_borrow_value_sf)?,
        exact_decimal_sf(health.borrowable_value_sf)?,
        health
            .ltv
            .map(|ratio| exact_decimal_sf(ratio.bits))
            .transpose()?,
        reason(health.ltv_undefined),
        health
            .raw_ltv
            .map(|ratio| exact_decimal_sf(ratio.bits))
            .transpose()?,
        health
            .health
            .map(|ratio| exact_decimal_sf(ratio.bits))
            .transpose()?,
        reason(health.health_undefined),
    )
    .map_err(map_safe)
}

fn create_ata_instruction(
    wallet: &Pubkey,
    ata: &Pubkey,
    mint: &Pubkey,
    token_program: &Pubkey,
) -> Result<InstructionPlan, PositionError> {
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

fn derive_ata(
    owner: &Pubkey,
    token_program: &Pubkey,
    mint: &Pubkey,
) -> Result<Pubkey, PositionError> {
    let ata_program = parse_pubkey_text(ASSOCIATED_TOKEN_PROGRAM_ID)?;
    Ok(Pubkey::find_program_address(
        &[owner.as_ref(), token_program.as_ref(), mint.as_ref()],
        &ata_program,
    )
    .0)
}

fn borrow_v2_instruction(
    program_id: &Pubkey,
    wallet: &Pubkey,
    obligation: &Pubkey,
    market: &Pubkey,
    market_authority: &Pubkey,
    reserve_key: &Pubkey,
    reserve: &DecodedReserve,
    liquidity_mint: &Pubkey,
    token_program: &Pubkey,
    destination: &Pubkey,
    referrer_meta: Option<AccountMetaPlan>,
    obligation_decoded: &DecodedObligation,
    liquidity_amount: u64,
) -> Result<InstructionPlan, PositionError> {
    let supply_vault = parse_pubkey_text(&reserve.supply_vault)?;
    let fee_vault = parse_pubkey_text(&reserve.fee_vault)?;
    let sysvar_instructions = parse_pubkey_text(SYSVAR_INSTRUCTIONS_ID)?;
    let farms_program = parse_pubkey_text(FARMS_PROGRAM_ID)?;
    let program_placeholder = meta(program_id, false, false)?;
    let mut accounts = vec![
        meta(wallet, true, false)?,
        meta(obligation, false, true)?,
        meta(market, false, false)?,
        meta(market_authority, false, false)?,
        meta(reserve_key, false, true)?,
        meta(liquidity_mint, false, false)?,
        meta(&supply_vault, false, true)?,
        meta(&fee_vault, false, true)?,
        meta(destination, false, true)?,
        referrer_meta.unwrap_or_else(|| program_placeholder.clone()),
        meta(token_program, false, false)?,
        meta(&sysvar_instructions, false, false)?,
        program_placeholder.clone(),
        program_placeholder,
        meta(&farms_program, false, false)?,
    ];
    for deposit in &obligation_decoded.deposits {
        let key = parse_pubkey_text(&deposit.reserve)?;
        accounts.push(meta(&key, false, true)?);
    }
    let mut data = BORROW_V2_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&liquidity_amount.to_le_bytes());
    instruction(InstructionKind::BorrowV2, program_id, accounts, data)
}

fn validate_reserve_for_borrow(
    reserve: &DecodedReserve,
    program_id: &Pubkey,
    market: &AccountId,
    target_address: &AccountId,
) -> Result<(Pubkey, Pubkey, Pubkey), PositionError> {
    if reserve.version != 1 {
        return Err(PositionError::from_write(
            WriteErrorCode::ReserveVersionMismatch,
        ));
    }
    if reserve.status == 1 {
        return Err(PositionError::from_write(WriteErrorCode::ReserveObsolete));
    }
    if reserve.status > 2 {
        return Err(PositionError::from_write(contract()));
    }
    if reserve.emergency_mode {
        return Err(PositionError::from_write(
            WriteErrorCode::ReserveEmergencyMode,
        ));
    }
    if reserve.stale {
        return Err(PositionError::from_write(WriteErrorCode::ReserveStale));
    }
    if reserve.lending_market != market.as_str() {
        return Err(PositionError::from_write(
            WriteErrorCode::ReserveMarketMismatch,
        ));
    }
    if reserve.market_price_sf == 0 {
        return Err(PositionError::PriceInvalid);
    }
    if reserve.farm_collateral.is_some() {
        return Err(PositionError::from_write(
            WriteErrorCode::CollateralStakedInFarm,
        ));
    }
    if reserve.farm_debt.is_some() {
        return Err(PositionError::UnsupportedConfiguration);
    }
    let target_key = parse_pubkey_text(target_address.as_str())?;
    let market_key = parse_pubkey_text(market.as_str())?;
    let mint_key = parse_pubkey_text(&reserve.mint)?;
    // Re-validate the stored PDA scheme even though the snapshot verifier
    // already did: the borrow builder uses these exact vault/mint addresses.
    let pdas = [
        derive_reserve_pdas(
            program_id,
            &market_key,
            &mint_key,
            &target_key,
            ReservePdaScheme::Current,
        ),
        derive_reserve_pdas(
            program_id,
            &market_key,
            &mint_key,
            &target_key,
            ReservePdaScheme::Legacy,
        ),
    ];
    let matches = |pdas: &crate::collateral::ReservePdas| {
        reserve.supply_vault == pdas.liquidity_supply.to_string()
            && reserve.fee_vault == pdas.fee_receiver.to_string()
            && reserve.collateral_mint.as_deref() == Some(pdas.collateral_mint.to_string().as_str())
            && reserve.collateral_supply_vault.as_deref()
                == Some(pdas.collateral_supply.to_string().as_str())
    };
    if !pdas.iter().any(matches) {
        return Err(PositionError::from_write(contract()));
    }
    let token_program = parse_pubkey_text(
        reserve
            .token_program
            .as_deref()
            .ok_or_else(|| map_safe_safe())?,
    )?;
    let legacy = Pubkey::new_from_array(TOKEN_PROGRAM_BYTES);
    if token_program == token_2022_program_pubkey() {
        // Token-2022 liquidity extensions need mint/account extension parsing
        // that the T11 snapshot does not carry. Fail closed as unsupported.
        return Err(PositionError::UnsupportedConfiguration);
    }
    if token_program != legacy {
        return Err(PositionError::from_write(contract()));
    }
    if program_id.to_string() != KLEND_PROGRAM_ID {
        return Err(PositionError::from_write(contract()));
    }
    Ok((mint_key, token_program, target_key))
}

fn check_orders_supported_after_borrow(
    obligation: &DecodedObligation,
    active_borrows_after: usize,
) -> Result<(), PositionError> {
    for order in &obligation.obligation_orders {
        if order.condition_type == 0 && order.opportunity_type == 0 {
            continue;
        }
        if order.condition_type == 0 || order.condition_type > 6 {
            return Err(PositionError::UnsupportedConfiguration);
        }
        if order.opportunity_type != 0 {
            return Err(PositionError::UnsupportedConfiguration);
        }
        if matches!(order.condition_type, 3 | 4)
            && !(obligation.deposits.len() == 1 && active_borrows_after == 1)
        {
            return Err(PositionError::UnsupportedConfiguration);
        }
    }
    Ok(())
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
    instructions: &[InstructionPlan],
    signer_count: usize,
) -> Result<(), PositionError> {
    let mut accounts: BTreeMap<String, (bool, bool)> = BTreeMap::new();
    let mut signers = 0usize;
    let mut seen_signers = std::collections::BTreeSet::new();
    for instruction in instructions {
        let program = instruction.program_id().as_str().to_string();
        accounts
            .entry(program)
            .and_modify(|flags| flags.1 = false)
            .or_insert((false, false));
        for account in instruction.accounts() {
            let key = account.address().as_str().to_string();
            if account.is_signer() {
                seen_signers.insert(key.clone());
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
    signers = signers.max(seen_signers.len()).max(signer_count);
    let static_keys = accounts.len();
    if static_keys > 256 {
        return Err(PositionError::from_write(
            WriteErrorCode::TransactionTooLarge,
        ));
    }
    let mut size = 3usize;
    size += shortvec_len(static_keys) + static_keys * 32;
    size += 32;
    size += shortvec_len(instructions.len());
    for instruction in instructions {
        size += 1;
        let meta_len = instruction.accounts().len();
        size += shortvec_len(meta_len) + meta_len;
        let data_len = instruction.data().len();
        size += shortvec_len(data_len) + data_len;
    }
    let signature_count = signers.max(1);
    size += shortvec_len(signature_count) + signature_count * 64;
    if size > MAX_TRANSACTION_BYTES {
        return Err(PositionError::from_write(
            WriteErrorCode::TransactionTooLarge,
        ));
    }
    Ok(())
}

/// Plan one exact-net borrow over a verified, collateralized position.
pub(crate) fn plan_borrow(
    source: &mut dyn KlendAccountSource,
    verified: &VerifiedPosition,
    net_liquidity: NetLiquidityN,
    request: &BorrowPlanRequest,
) -> Result<PositionPlan, PositionError> {
    let refreshed = refresh_position(verified, &request.observations).map_err(map_risk)?;
    plan_borrow_refreshed(source, verified, &refreshed, net_liquidity, request)
}

pub(crate) fn plan_borrow_refreshed(
    source: &mut dyn KlendAccountSource,
    verified: &VerifiedPosition,
    refreshed: &PositionRefresh,
    net_liquidity: NetLiquidityN,
    request: &BorrowPlanRequest,
) -> Result<PositionPlan, PositionError> {
    use WriteErrorCode as WE;
    if request.reserve != verified.target_reserve {
        return Err(PositionError::from_write(WE::ReserveNotFound));
    }
    if verified.program_id.to_string() != KLEND_PROGRAM_ID {
        return Err(PositionError::from_write(contract()));
    }
    let market_key = parse_pubkey_text(verified.market_address.as_str())?;
    let obligation_key = parse_pubkey_text(verified.obligation_address.as_str())?;
    let wallet = WalletAddress::parse(&verified.obligation.owner)
        .map_err(|_| PositionError::from_write(contract()))?;
    let wallet_key = Pubkey::new_from_array(wallet.bytes());
    let net = net_liquidity.get();
    if net == 0 || net > MAX_POSITION_AMOUNT {
        return Err(PositionError::from_write(WE::InvalidAmount));
    }

    let target_entry = refreshed
        .reserves
        .iter()
        .find(|entry| entry.address == verified.target_reserve.as_str())
        .ok_or_else(|| PositionError::from_write(WE::ReserveNotFound))?;
    let reserve = &target_entry.reserve;
    let (liquidity_mint, token_program, target_key) = validate_reserve_for_borrow(
        reserve,
        &verified.program_id,
        &verified.market_address,
        &verified.target_reserve,
    )?;

    // Vendor `check_borrow_possible` over the refreshed obligation/reserve.
    check_borrow_possible(
        &verified.market,
        reserve,
        &refreshed.obligation,
        &verified.clock,
    )
    .map_err(map_risk)?;

    // Permissioned borrows need extra permission accounts not part of this
    // supported subset; reject instead of silently omitting them.
    let market_permissioned = verified.market.permissioning_authority.is_some();
    if market_permissioned
        && ((verified.market.permissioned_ops & BORROW_PERMISSION_BIT) != 0
            || (reserve.permissioned_ops & BORROW_PERMISSION_BIT) != 0)
    {
        return Err(PositionError::UnsupportedConfiguration);
    }

    let existing_borrow = refreshed
        .obligation
        .borrows
        .iter()
        .find(|borrow| borrow.reserve == verified.target_reserve.as_str());
    let creating_slot = existing_borrow.is_none();
    if creating_slot && refreshed.obligation.borrows.len() >= BORROW_SLOTS {
        return Err(PositionError::BorrowLimitExceeded);
    }
    let active_borrows_after = refreshed.obligation.borrows.len() + usize::from(creating_slot);
    check_orders_supported_after_borrow(&refreshed.obligation, active_borrows_after)?;

    // Vendor `get_secs_since_reserve_debt_term_end` for an existing borrow.
    if let Some(borrow) = existing_borrow
        && reserve.debt_term_seconds != 0
        && borrow.last_borrowed_at_timestamp != 0
    {
        let end = borrow
            .last_borrowed_at_timestamp
            .checked_add(reserve.debt_term_seconds)
            .ok_or_else(|| PositionError::from_write(contract()))?;
        if verified.clock.unix_timestamp >= end {
            return Err(PositionError::UnsupportedConfiguration);
        }
    }

    // Referrer state presence/content is verified by T11; with an obligation
    // referrer the target state must exist and is placed writable.
    let referrer_meta = verified
        .borrow_referrer_meta(verified.target_reserve.as_str())
        .map_err(|_| PositionError::from_write(contract()))?;
    let has_referrer = referrer_meta.is_some();

    let (gross, total_fee, protocol_fee, referral_fee) = compute_borrow_fees(
        net,
        reserve.origination_fee_sf,
        verified.market.referral_fee_bps,
        has_referrer,
    )?;

    let borrow_amount_sf = u128::from(gross)
        .checked_shl(SCALE_EXPONENT)
        .ok_or_else(|| PositionError::from_write(WE::AmountOutOfBounds))?;

    // Vendor remaining borrow value and reserve limits.
    if remaining_borrow_value_sf(&refreshed.obligation) == 0 {
        return Err(PositionError::BorrowLimitExceeded);
    }
    check_below_obligation_allowed_borrow_value(&refreshed.obligation, reserve, borrow_amount_sf)
        .map_err(map_risk)?;
    let remaining_capacity = remaining_borrow_capacity_sf(reserve).map_err(map_risk)?;
    if remaining_capacity == 0 || borrow_amount_sf > remaining_capacity {
        return Err(PositionError::BorrowLimitExceeded);
    }
    let freely_available = freely_available_liquidity_amount(reserve).map_err(map_risk)?;
    if gross > freely_available {
        return Err(PositionError::from_write(WE::InsufficientLiquidity));
    }
    check_below_reserve_utilization_limit(reserve, borrow_amount_sf).map_err(map_risk)?;

    let timestamp = verified.clock.unix_timestamp;
    if reserve.debt_withdrawal_cap.config_interval_length_seconds != 0 {
        if reserve.debt_withdrawal_cap.last_interval_start_timestamp > timestamp {
            return Err(PositionError::from_write(contract()));
        }
        let remaining_cap =
            remaining_withdrawal_caps_amount(&reserve.debt_withdrawal_cap, timestamp);
        if gross > remaining_cap {
            return Err(PositionError::from_write(WE::WithdrawalCapReached));
        }
    }

    // Vendor elevation-group / outside-group debt trackers.
    if let Some(group) = &refreshed.elevation_group {
        if group.debt_reserve.as_deref() != Some(verified.target_reserve.as_str()) {
            return Err(PositionError::from_write(WE::SameElevationGroupMismatch));
        }
        let group_index = usize::from(group.id.saturating_sub(1));
        if group.id == 0 || group_index >= 32 {
            return Err(PositionError::from_write(contract()));
        }
        for deposit in &refreshed.obligation.deposits {
            let deposit_reserve = refreshed
                .reserves
                .iter()
                .find(|entry| entry.address == deposit.reserve)
                .ok_or_else(|| PositionError::from_write(WE::ReserveNotFound))?;
            let prev = deposit_reserve
                .reserve
                .borrowed_amounts_against_this_reserve_in_elevation_groups[group_index];
            let next = prev
                .checked_add(gross)
                .ok_or(PositionError::BorrowLimitExceeded)?;
            let limit = deposit_reserve
                .reserve
                .borrow_limit_against_this_collateral_in_elevation_group[group_index];
            if next > limit {
                return Err(PositionError::BorrowLimitExceeded);
            }
        }
    } else {
        let next = reserve
            .borrowed_amount_outside_elevation_group
            .checked_add(gross)
            .ok_or(PositionError::BorrowLimitExceeded)?;
        if next > reserve.borrow_limit_outside_elevation_group {
            return Err(PositionError::BorrowLimitExceeded);
        }
    }

    // Vendor `post_borrow_obligation_invariants`.
    let asset_mv = liquidity_fraction_to_market_value_sf(
        borrow_amount_sf,
        reserve.market_price_sf,
        reserve.mint_decimals,
    )
    .map_err(map_risk)?;
    let borrow_factor =
        borrow_factor_sf(reserve, refreshed.obligation.elevation_group != 0).map_err(map_risk)?;
    let adjusted_asset_mv = mul_sf_floor(asset_mv, borrow_factor)?;
    let new_total_bf_debt = refreshed
        .obligation
        .borrow_factor_adjusted_debt_value_sf
        .checked_add(adjusted_asset_mv)
        .ok_or_else(|| PositionError::from_write(WE::AmountOutOfBounds))?;
    let new_total_no_bf_debt = refreshed
        .obligation
        .borrowed_assets_market_value_sf
        .checked_add(asset_mv)
        .ok_or_else(|| PositionError::from_write(WE::AmountOutOfBounds))?;
    let new_target_borrow_sf = match existing_borrow {
        Some(borrow) => borrow
            .borrowed_amount_sf
            .checked_add(borrow_amount_sf)
            .ok_or_else(|| PositionError::from_write(WE::AmountOutOfBounds))?,
        None => borrow_amount_sf,
    };
    let new_liquidity_asset_mv = liquidity_fraction_to_market_value_sf(
        new_target_borrow_sf,
        reserve.market_price_sf,
        reserve.mint_decimals,
    )
    .map_err(map_risk)?;
    check_post_borrow_invariants(
        new_total_bf_debt,
        new_total_no_bf_debt,
        refreshed.obligation.deposited_value_sf,
        refreshed.obligation.unhealthy_borrow_value_sf,
        new_liquidity_asset_mv,
        verified.market.min_net_value_in_obligation_sf,
    )
    .map_err(map_risk)?;
    let after_health = health_metrics(
        refreshed.obligation.deposited_value_sf,
        new_total_no_bf_debt,
        new_total_bf_debt,
        refreshed.obligation.allowed_borrow_value_sf,
        refreshed.obligation.unhealthy_borrow_value_sf,
    )
    .map_err(map_risk)?;

    // The borrow destination is always the wallet's canonical ATA. Missing
    // accounts are created atomically with an explicit rent estimate.
    let destination_ata = derive_ata(&wallet_key, &token_program, &liquidity_mint)?;
    let supply_vault = parse_pubkey_text(&reserve.supply_vault)?;
    if destination_ata == supply_vault {
        return Err(PositionError::from_write(contract()));
    }
    let destination_address = account_of(&destination_ata);
    let (requires_ata_creation, wallet_before, rent) = match source
        .get_account(&destination_address)
    {
        AccountResponse::Found(account) => {
            if account.address != destination_address
                || account.owner.as_str() != token_program.to_string()
            {
                return Err(PositionError::from_write(
                    WE::DestinationTokenAccountUnavailable,
                ));
            }
            let (mint, owner, amount) = token_account_fields(&account.data)
                .ok_or_else(|| PositionError::from_write(WE::DestinationTokenAccountUnavailable))?;
            if mint != liquidity_mint || owner != wallet_key {
                return Err(PositionError::from_write(
                    WE::DestinationTokenAccountUnavailable,
                ));
            }
            (false, Some(amount), Vec::new())
        }
        AccountResponse::NotFound { .. } => {
            let estimate = request
                .context
                .ata_rent
                .clone()
                .ok_or_else(|| PositionError::from_write(WE::RentEstimateUnavailable))?;
            if estimate.bytes() != ATA_ACCOUNT_BYTES {
                return Err(PositionError::from_write(WE::RentEstimateUnavailable));
            }
            let total_rent = estimate.lamports();
            if total_rent > request.policy.rent_bound().max_lamports() {
                return Err(PositionError::from_write(WE::BoundsExceeded));
            }
            if let Some(balance) = request.context.wallet_sol_balance
                && total_rent > balance
            {
                return Err(PositionError::from_write(WE::InsufficientRentBalance));
            }
            (true, None, vec![estimate])
        }
        AccountResponse::Failed { .. } => {
            return Err(PositionError::from_write(
                WE::DestinationTokenAccountUnavailable,
            ));
        }
    };

    if gross < request.quote_bounds.min_liquidity() || gross > request.quote_bounds.max_liquidity()
    {
        return Err(PositionError::from_write(WE::BoundsExceeded));
    }

    let market_authority = derive_lending_market_authority(&verified.program_id, &market_key)
        .map_err(PositionError::from_write)?;
    let mut instructions = Vec::new();
    if requires_ata_creation {
        instructions.push(create_ata_instruction(
            &wallet_key,
            &destination_ata,
            &liquidity_mint,
            &token_program,
        )?);
    }
    let borrow_ix = borrow_v2_instruction(
        &verified.program_id,
        &wallet_key,
        &obligation_key,
        &market_key,
        &market_authority,
        &target_key,
        reserve,
        &liquidity_mint,
        &token_program,
        &destination_ata,
        referrer_meta,
        &refreshed.obligation,
        net,
    )?;
    let instructions =
        build_single_v2_instructions_refreshed(verified, refreshed, instructions, borrow_ix)
            .map_err(|code| PositionError::from_write(code))?;
    ensure_plan_size(&instructions, 1)?;

    // Quote and risk views.
    let total_rent = rent.iter().try_fold(0u64, |acc, item| {
        acc.checked_add(item.lamports())
            .ok_or_else(|| PositionError::from_write(WE::AmountOutOfBounds))
    })?;
    if total_rent > request.policy.rent_bound().max_lamports() {
        return Err(PositionError::from_write(WE::BoundsExceeded));
    }
    let fees =
        PositionFeeBreakdown::new(None, total_rent, total_fee, protocol_fee, referral_fee, 0)
            .map_err(map_safe)?;
    let collateral_before = refreshed
        .obligation
        .deposits
        .iter()
        .find(|deposit| deposit.reserve == verified.target_reserve.as_str())
        .map_or(0, |deposit| deposit.deposited_certificate_atoms);
    let debt_before_sf = existing_borrow.map_or(0, |borrow| borrow.borrowed_amount_sf);
    let debt_before_atoms = (debt_before_sf >> SCALE_EXPONENT) as u128;
    let debt_after_atoms = (new_target_borrow_sf >> SCALE_EXPONENT) as u128;
    let debt_before = render_atoms(debt_before_atoms, reserve.mint_decimals)?;
    let debt_after = render_atoms(debt_after_atoms, reserve.mint_decimals)?;
    let wallet_after = Some(
        wallet_before
            .unwrap_or(0)
            .checked_add(net)
            .ok_or_else(|| PositionError::from_write(WE::AmountOutOfBounds))?,
    );
    let before_view =
        PositionTargetView::new(collateral_before, debt_before, wallet_before).map_err(map_safe)?;
    let after_view =
        PositionTargetView::new(collateral_before, debt_after, wallet_after).map_err(map_safe)?;
    let risk_before = risk_values(&refreshed.health_after)?;
    let risk_after = risk_values(&after_health)?;
    let risk = PositionRisk::new(risk_before, risk_after);
    let quote = PositionBorrowQuote::new(
        net,
        gross,
        request.quote_bounds,
        before_view,
        after_view,
        fees,
    )
    .map_err(map_safe)?;
    let quote = PositionQuote::Borrow(quote);
    let scope = request.scope.clone();
    let policy = request.policy;
    let reservation = ObligationResolution::use_existing(verified.obligation_address.clone())
        .map_err(map_safe)?;
    PositionPlan::new(
        scope,
        wallet.clone(),
        wallet.clone(),
        wallet,
        verified.market_address.clone(),
        Some(verified.obligation_address.clone()),
        verified.target_reserve.clone(),
        MintId(liquidity_mint.to_string()),
        PositionAction::Borrow(net_liquidity),
        reservation,
        instructions,
        COMPUTE_UNIT_LIMIT,
        rent,
        requires_ata_creation,
        quote,
        risk,
        policy,
    )
    .map_err(map_safe)
}
