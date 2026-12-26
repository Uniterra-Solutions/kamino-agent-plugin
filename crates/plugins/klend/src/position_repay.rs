//! T15 fixed-amount KLend obligation repayment planning.
//!
//! Given a verified position and an explicit liquidity cap `N`, this module
//! refreshes the full position once (shared T11 refresh core), locates the
//! existing positive debt for the requested reserve and derives the vendor
//! settlement math: `settle = min(N, d)`, `base = ceil(settle)`,
//! `penalty = ceil(settle * vendor_early_repay_rate)` and
//! `actual_debit = base + penalty`. It never adjusts `N`: an over-repayment
//! (`N > ceil(d)`), a debit above the cap, a below-minimum residual debt, an
//! LTV regression, an unsupported obligation order or an invalid elevation
//! group is rejected locally before any transaction exists.
//!
//! The produced plan is one canonical single-transaction skeleton:
//! ComputeBudget, refreshReserve for other obligation reserves in
//! deposit-then-borrow order (deduplicated), the target reserve once,
//! refreshObligation with all deposit/borrow reserves and validated referrer
//! padding, then the single RepayV2 main instruction. Source liquidity must
//! already be the wallet's own derived ATA for the reserve mint; no account
//! creation, obligation creation, borrow or extra transfer instruction is
//! ever added. This module performs no signing, simulation or submission.

use std::collections::BTreeMap;
use std::str::FromStr;

use kamino_agent_data::position::PositionError;
use kamino_agent_data::shapes::AccountId;
use kamino_agent_data::write::*;
use solana_pubkey::Pubkey;

use super::collateral::derive_lending_market_authority;
use super::collateral::position_risk::{
    AccrualDuration, HealthMetrics, OracleObservation, PositionRefresh, RiskError,
    approximate_compounded_interest, borrow_factor_sf, check_post_repay_invariants,
    current_borrow_rate_sf, health_metrics, liquidity_fraction_to_market_value_sf,
    multiply_cumulative_factor,
};
use super::collateral::refresh::{build_single_v2_instructions_refreshed, refresh_position};
use super::collateral::snapshot::VerifiedPosition;
use super::fixed::{
    SCALE_EXPONENT, SCALE_SF, WideUint, bps_to_sf, percent_to_sf, sf_mul, sf_to_ceil_u64,
};
use super::layout::{DecodedBorrow, DecodedObligation, DecodedObligationOrder, DecodedReserve};
use super::rpc::{AccountResponse, KlendAccountSource};

const KLEND_PROGRAM_BYTES: [u8; 32] = [
    4, 178, 172, 177, 18, 88, 204, 227, 104, 44, 65, 139, 168, 114, 255, 61, 249, 17, 2, 113, 47,
    21, 175, 18, 182, 190, 105, 179, 67, 91, 0, 8,
];
const FARMS_PROGRAM_BYTES: [u8; 32] = [
    216, 176, 16, 23, 99, 211, 229, 31, 18, 110, 97, 86, 222, 133, 222, 140, 97, 48, 89, 184, 68,
    104, 208, 218, 63, 232, 162, 162, 37, 28, 199, 1,
];
const SYSVAR_INSTRUCTIONS_BYTES: [u8; 32] = [
    6, 167, 213, 23, 24, 123, 209, 102, 53, 218, 212, 4, 85, 253, 194, 192, 193, 36, 198, 143, 33,
    86, 117, 165, 219, 186, 203, 95, 8, 0, 0, 0,
];
const ATA_PROGRAM_BYTES: [u8; 32] = [
    140, 151, 37, 143, 78, 36, 137, 241, 187, 61, 16, 41, 20, 142, 13, 131, 11, 90, 19, 153, 218,
    255, 16, 132, 4, 142, 123, 216, 219, 233, 248, 89,
];
const TOKEN_PROGRAM_BYTES: [u8; 32] = [
    6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237,
    95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
];
const TOKEN_2022_PROGRAM_BYTES: [u8; 32] = [
    6, 221, 246, 225, 238, 117, 143, 222, 24, 66, 93, 188, 228, 108, 205, 218, 182, 26, 252, 77,
    131, 185, 13, 39, 254, 189, 249, 40, 216, 161, 139, 252,
];
const TOKEN_ACCOUNT_BYTES: usize = 165;
const REPAY_V2_DISCRIMINATOR: [u8; 8] = [116, 174, 213, 76, 180, 53, 210, 144];

fn write_code(code: WriteErrorCode) -> PositionError {
    PositionError::from_write(code)
}

fn contract() -> PositionError {
    write_code(WriteErrorCode::ContractViolation)
}

fn parse_pubkey_text(text: &str) -> Result<Pubkey, PositionError> {
    Pubkey::from_str(text).map_err(|_| contract())
}

fn account_of(pubkey: &Pubkey) -> AccountId {
    AccountId::new(pubkey.to_string())
}

fn meta(
    address: &Pubkey,
    is_signer: bool,
    is_writable: bool,
) -> Result<AccountMetaPlan, PositionError> {
    AccountMetaPlan::new(account_of(address), is_signer, is_writable).map_err(|_| contract())
}

fn placeholder(program_id: &Pubkey) -> Result<AccountMetaPlan, PositionError> {
    meta(program_id, false, false)
}

fn instruction(
    kind: InstructionKind,
    program_id: &Pubkey,
    accounts: Vec<AccountMetaPlan>,
    data: Vec<u8>,
) -> Result<InstructionPlan, PositionError> {
    InstructionPlan::new(kind, account_of(program_id), accounts, data).map_err(|_| contract())
}

fn map_risk(error: RiskError) -> PositionError {
    match error {
        RiskError::PriceNotValid
        | RiskError::InvalidOracleConfig
        | RiskError::InvalidTwapConfig
        | RiskError::InvalidPriceExponent(_) => PositionError::PriceInvalid,
        RiskError::ReserveStale => write_code(WriteErrorCode::ReserveStale),
        RiskError::ObligationStale => write_code(WriteErrorCode::ObligationStale),
        RiskError::WithdrawalCapReached => write_code(WriteErrorCode::WithdrawalCapReached),
        RiskError::NetValueRemainingTooSmall => {
            write_code(WriteErrorCode::NetValueRemainingTooSmall)
        }
        RiskError::WorseLtvBlocked => write_code(WriteErrorCode::WorseLtvBlocked),
        RiskError::WorseLtvThanUnhealthyLtv => write_code(WriteErrorCode::WorseLtvThanUnhealthyLtv),
        RiskError::LiabilitiesBiggerThanAssets => {
            write_code(WriteErrorCode::LiabilitiesBiggerThanAssets)
        }
        RiskError::ObligationInObsoleteReserve => {
            write_code(WriteErrorCode::ObligationInObsoleteReserve)
        }
        RiskError::InvalidElevationGroup
        | RiskError::InconsistentElevationGroup
        | RiskError::ElevationGroupHasAnotherDebtReserve
        | RiskError::ElevationGroupDebtReserveAsCollateral
        | RiskError::ElevationGroupBorrowLimitExceeded
        | RiskError::ElevationGroupNewLoansDisabled
        | RiskError::ObligationCollateralExceedsElevationGroupLimit => {
            write_code(WriteErrorCode::InconsistentElevationGroup)
        }
        RiskError::InvalidInterestRateBasis(_) => PositionError::UnsupportedConfiguration,
        _ => contract(),
    }
}

/// Result quote for one fixed-cap repayment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RepayQuote {
    pub(crate) requested_cap: u64,
    pub(crate) debt_before_sf: u128,
    pub(crate) settled_debt_sf: u128,
    pub(crate) base_repay: u64,
    pub(crate) penalty: u64,
    pub(crate) actual_debit: u64,
    pub(crate) remaining_debt_sf: u128,
    pub(crate) closes_borrow: bool,
    pub(crate) liquidity_decimals: u8,
    pub(crate) wallet_liquidity_before: u64,
    pub(crate) wallet_liquidity_after: u64,
}

/// Canonical private repay plan returned to the position planner registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RepayPlan {
    pub(crate) instructions: Vec<InstructionPlan>,
    pub(crate) quote: RepayQuote,
    pub(crate) health_before: HealthMetrics,
    pub(crate) health_after: HealthMetrics,
}

fn checked_secs_to_slots(remaining_secs: u64) -> Result<u64, PositionError> {
    remaining_secs
        .checked_mul(2)
        .ok_or_else(|| write_code(WriteErrorCode::AmountOutOfBounds))
}

fn build_penalty_duration(
    interest_rate_basis: u8,
    remaining_secs: u64,
) -> Result<AccrualDuration, PositionError> {
    match interest_rate_basis {
        0 => Ok(AccrualDuration::slots(checked_secs_to_slots(
            remaining_secs,
        )?)),
        1 => Ok(AccrualDuration::seconds(remaining_secs)),
        _ => Err(PositionError::UnsupportedConfiguration),
    }
}

/// Vendor early-repay penalty for `settle_sf` under the refreshed reserve and
/// borrow. A fixed-term reserve whose borrow has no recorded borrow timestamp
/// cannot bound the extra debit and is rejected; an expired or absent term has
/// zero penalty exactly like the vendor rule.
pub(crate) fn calculate_early_repay_penalty(
    reserve: &DecodedReserve,
    borrow: &DecodedBorrow,
    settle_sf: u128,
    timestamp: u64,
) -> Result<u64, PositionError> {
    if reserve.debt_term_seconds == 0 {
        return Ok(0);
    }
    if reserve.early_repay_remaining_interest_pct > 100 {
        return Err(PositionError::UnsupportedConfiguration);
    }
    if borrow.last_borrowed_at_timestamp == 0 {
        if reserve.early_repay_remaining_interest_pct == 0 {
            return Ok(0);
        }
        return Err(PositionError::UnsupportedConfiguration);
    }
    if borrow.borrowed_amount_sf == 0 {
        return Ok(0);
    }
    let seconds_since_last_borrowed = timestamp.saturating_sub(borrow.last_borrowed_at_timestamp);
    if seconds_since_last_borrowed >= reserve.debt_term_seconds {
        return Ok(0);
    }
    let remaining_secs = reserve.debt_term_seconds - seconds_since_last_borrowed;
    let duration = build_penalty_duration(reserve.interest_rate_basis, remaining_secs)?;

    let borrow_rate = current_borrow_rate_sf(reserve).map_err(map_risk)?;
    let fixed_rate =
        bps_to_sf(u32::from(reserve.host_fixed_interest_rate_bps)).map_err(|_| contract())?;
    let combined_rate = borrow_rate.checked_add(fixed_rate).ok_or_else(contract)?;
    let compounded = approximate_compounded_interest(combined_rate, duration).map_err(map_risk)?;
    let future_factor = multiply_cumulative_factor(&reserve.cumulative_borrow_rate_sf, compounded)
        .map_err(map_risk)?;

    let former = borrow.cumulative_borrow_rate_sf;
    if former.scale_exponent() != SCALE_EXPONENT
        || future_factor.scale_exponent() != SCALE_EXPONENT
        || former.is_zero()
    {
        return Err(contract());
    }
    if future_factor.value() < former.value() {
        return Err(contract());
    }
    let numerator = WideUint::from_u128(SCALE_SF)
        .checked_mul(future_factor.value())
        .map_err(|_| contract())?;
    let (quotient, _) = numerator.div_rem(former.value()).map_err(|_| contract())?;
    let amount_with_interest_sf = quotient.to_u128().ok_or_else(contract)?;
    let remaining_interest_rate = amount_with_interest_sf
        .checked_sub(SCALE_SF)
        .ok_or_else(contract)?;
    let penalty_pct = percent_to_sf(u32::from(reserve.early_repay_remaining_interest_pct))
        .map_err(|_| contract())?;
    let penalty_rate = sf_mul(remaining_interest_rate, penalty_pct).map_err(|_| contract())?;
    let penalty_sf = sf_mul(settle_sf, penalty_rate).map_err(|_| contract())?;
    sf_to_ceil_u64(penalty_sf).map_err(|_| write_code(WriteErrorCode::AmountOutOfBounds))
}

fn token_account_fields(data: &[u8]) -> Option<(Pubkey, Pubkey, u64, u8)> {
    if data.len() < TOKEN_ACCOUNT_BYTES {
        return None;
    }
    let mint = Pubkey::try_from(&data[..32]).ok()?;
    let owner = Pubkey::try_from(&data[32..64]).ok()?;
    let amount = u64::from_le_bytes(data[64..72].try_into().ok()?);
    let state = data[108];
    Some((mint, owner, amount, state))
}

fn derive_ata(
    owner: &Pubkey,
    token_program: &Pubkey,
    mint: &Pubkey,
) -> Result<Pubkey, PositionError> {
    let ata_program = Pubkey::new_from_array(ATA_PROGRAM_BYTES);
    Ok(Pubkey::find_program_address(
        &[owner.as_ref(), token_program.as_ref(), mint.as_ref()],
        &ata_program,
    )
    .0)
}

fn validated_token_program(reserve: &DecodedReserve) -> Result<Pubkey, PositionError> {
    let text = reserve.token_program.as_deref().ok_or_else(contract)?;
    let key = parse_pubkey_text(text)?;
    if key == Pubkey::new_from_array(TOKEN_PROGRAM_BYTES)
        || key == Pubkey::new_from_array(TOKEN_2022_PROGRAM_BYTES)
    {
        Ok(key)
    } else {
        Err(contract())
    }
}

struct LoadedSource {
    address: Pubkey,
    balance: u64,
}

fn load_source_ata(
    source: &mut dyn KlendAccountSource,
    wallet: &Pubkey,
    token_program: &Pubkey,
    mint: &Pubkey,
    required_debit: u64,
) -> Result<LoadedSource, PositionError> {
    let ata = derive_ata(wallet, token_program, mint)?;
    let address = account_of(&ata);
    let account = match source.get_account(&address) {
        AccountResponse::Found(account) => account,
        AccountResponse::NotFound { .. } | AccountResponse::Failed { .. } => {
            return Err(write_code(WriteErrorCode::SourceTokenAccountMissing));
        }
    };
    if account.address != address || account.owner.as_str() != token_program.to_string() {
        return Err(write_code(WriteErrorCode::SourceTokenAccountMissing));
    }
    let (account_mint, account_owner, amount, state) = token_account_fields(&account.data)
        .ok_or_else(|| write_code(WriteErrorCode::SourceTokenAccountMissing))?;
    if account_mint != *mint || account_owner != *wallet || state > 1 {
        return Err(write_code(WriteErrorCode::SourceTokenAccountMissing));
    }
    if amount < required_debit {
        return Err(write_code(WriteErrorCode::InsufficientAmount));
    }
    Ok(LoadedSource {
        address: ata,
        balance: amount,
    })
}

fn check_debt_withdrawal_cap(
    reserve: &DecodedReserve,
    base_repay: u64,
    timestamp: u64,
) -> Result<(), PositionError> {
    let caps = reserve.debt_withdrawal_cap;
    if caps.config_interval_length_seconds == 0 {
        return Ok(());
    }
    if caps.last_interval_start_timestamp > timestamp {
        return Err(contract());
    }
    let elapsed = timestamp.saturating_sub(caps.last_interval_start_timestamp)
        >= caps.config_interval_length_seconds;
    let current_total = if elapsed { 0 } else { caps.current_total };
    let amount = i64::try_from(base_repay).map_err(|_| contract())?;
    current_total.checked_sub(amount).ok_or_else(contract)?;
    Ok(())
}

fn order_is_default(order: &DecodedObligationOrder) -> bool {
    order.condition_threshold_sf == 0
        && order.opportunity_parameter_sf == 0
        && order.min_execution_bonus_bps == 0
        && order.max_execution_bonus_bps == 0
        && order.condition_type == 0
        && order.opportunity_type == 0
        && order.max_borrow_rate_bps == 0
        && order.min_debt_term_seconds == 0
        && order.debt_mint_address.is_none()
        && order.collateral_mint_address.is_none()
}

fn validate_orders_after_repay(
    obligation: &DecodedObligation,
    remaining_borrow_slots: usize,
) -> Result<(), PositionError> {
    // `clear_obligation_orders_if_no_debt` removes every obligation order when
    // the post-repay obligation has no active borrows.
    if remaining_borrow_slots == 0 {
        return Ok(());
    }
    let single_debt_single_coll = obligation.deposits.len() == 1 && remaining_borrow_slots == 1;
    for order in &obligation.obligation_orders {
        if order_is_default(order) {
            continue;
        }
        if order.opportunity_type != 0 {
            return Err(PositionError::UnsupportedConfiguration);
        }
        match order.condition_type {
            0 | 1 | 2 | 5 | 6 => {}
            3 | 4 => {
                if !single_debt_single_coll {
                    return Err(PositionError::UnsupportedConfiguration);
                }
            }
            _ => return Err(PositionError::UnsupportedConfiguration),
        }
    }
    Ok(())
}

fn validate_group_shape(refreshed: &PositionRefresh) -> Result<(), PositionError> {
    let Some(group) = &refreshed.elevation_group else {
        return Ok(());
    };
    if refreshed.obligation.deposits.len() > usize::from(group.max_reserves_as_collateral) {
        return Err(write_code(WriteErrorCode::InconsistentElevationGroup));
    }
    if let Some(debt_reserve) = group.debt_reserve.as_deref()
        && !refreshed
            .obligation
            .borrows
            .iter()
            .all(|borrow| borrow.reserve == debt_reserve)
    {
        return Err(write_code(WriteErrorCode::InconsistentElevationGroup));
    }
    Ok(())
}

fn repay_v2_instruction(
    verified: &VerifiedPosition,
    obligation: &DecodedObligation,
    reserve: &DecodedReserve,
    owner: &Pubkey,
    source_liquidity: &Pubkey,
    cap: u64,
) -> Result<InstructionPlan, PositionError> {
    let program_id = verified.program_id;
    if program_id != Pubkey::new_from_array(KLEND_PROGRAM_BYTES) {
        return Err(contract());
    }
    let market_key = parse_pubkey_text(verified.market_address.as_str())?;
    let obligation_key = parse_pubkey_text(verified.obligation_address.as_str())?;
    let reserve_key = parse_pubkey_text(verified.target_reserve.as_str())?;
    let liquidity_mint = parse_pubkey_text(&reserve.mint)?;
    let supply_vault = parse_pubkey_text(&reserve.supply_vault)?;
    if supply_vault == *source_liquidity {
        return Err(contract());
    }
    let token_program = validated_token_program(reserve)?;
    let sysvar_instructions = Pubkey::new_from_array(SYSVAR_INSTRUCTIONS_BYTES);
    let farms_program = Pubkey::new_from_array(FARMS_PROGRAM_BYTES);
    let market_authority = derive_lending_market_authority(&program_id, &market_key)
        .map_err(PositionError::from_write)?;

    let mut accounts = vec![
        meta(owner, true, false)?,
        meta(&obligation_key, false, true)?,
        meta(&market_key, false, false)?,
        meta(&reserve_key, false, true)?,
        meta(&liquidity_mint, false, false)?,
        meta(&supply_vault, false, true)?,
        meta(source_liquidity, false, true)?,
        meta(&token_program, false, false)?,
        meta(&sysvar_instructions, false, false)?,
        placeholder(&program_id)?,
        placeholder(&program_id)?,
        meta(&market_authority, false, false)?,
        meta(&farms_program, false, false)?,
    ];
    for deposit in &obligation.deposits {
        let key = parse_pubkey_text(&deposit.reserve)?;
        accounts.push(meta(&key, false, true)?);
    }
    let mut data = Vec::with_capacity(16);
    data.extend_from_slice(&REPAY_V2_DISCRIMINATOR);
    data.extend_from_slice(&cap.to_le_bytes());
    instruction(InstructionKind::RepayV2, &program_id, accounts, data)
}

/// Plan one fixed-cap repay operation over an already verified position.
///
/// `cap` is the explicit liquidity base-unit cap `N`. The resulting plan is
/// always a single transaction skeleton with the shared refresh prefix and one
/// RepayV2 instruction whose data is the discriminator plus `N` little-endian.
pub(crate) fn plan_repay(
    source: &mut dyn KlendAccountSource,
    verified: &VerifiedPosition,
    cap: u64,
    observations: &BTreeMap<String, Vec<OracleObservation>>,
) -> Result<RepayPlan, PositionError> {
    let refreshed = refresh_position(verified, observations).map_err(map_risk)?;
    plan_repay_refreshed(source, verified, &refreshed, cap)
}

pub(crate) fn plan_repay_refreshed(
    source: &mut dyn KlendAccountSource,
    verified: &VerifiedPosition,
    refreshed: &PositionRefresh,
    cap: u64,
) -> Result<RepayPlan, PositionError> {
    if cap == 0 || cap == u64::MAX {
        return Err(write_code(WriteErrorCode::InvalidAmount));
    }
    if verified.program_id != Pubkey::new_from_array(KLEND_PROGRAM_BYTES) {
        return Err(contract());
    }

    validate_group_shape(refreshed)?;

    let target_address = verified.target_reserve.as_str();
    let target = refreshed
        .reserves
        .iter()
        .find(|entry| entry.address == target_address)
        .ok_or_else(|| write_code(WriteErrorCode::ReserveNotFound))?;
    let borrow_index = refreshed
        .obligation
        .borrows
        .iter()
        .position(|borrow| borrow.reserve == target_address)
        .ok_or(PositionError::NoDebt)?;
    let debt_before_sf = refreshed.obligation.borrows[borrow_index].borrowed_amount_sf;
    if debt_before_sf == 0 {
        return Err(PositionError::NoDebt);
    }
    let repayable = sf_to_ceil_u64(debt_before_sf)
        .map_err(|_| write_code(WriteErrorCode::AmountOutOfBounds))?;
    if cap > repayable {
        return Err(PositionError::RepayExceedsDebt);
    }
    let cap_sf = u128::from(cap)
        .checked_mul(SCALE_SF)
        .ok_or_else(|| write_code(WriteErrorCode::AmountOutOfBounds))?;
    let settled_debt_sf = cap_sf.min(debt_before_sf);
    let base_repay = sf_to_ceil_u64(settled_debt_sf)
        .map_err(|_| write_code(WriteErrorCode::AmountOutOfBounds))?;
    if base_repay == 0 {
        return Err(write_code(WriteErrorCode::InvalidAmount));
    }
    let remaining_debt_sf = debt_before_sf
        .checked_sub(settled_debt_sf)
        .ok_or_else(contract)?;
    let closes_borrow = remaining_debt_sf == 0;

    let borrow_before = &refreshed.obligation.borrows[borrow_index];
    let timestamp = refreshed.obligation.last_update_timestamp;
    let timestamp = u64::from(timestamp);
    let penalty =
        calculate_early_repay_penalty(&target.reserve, borrow_before, settled_debt_sf, timestamp)?;
    let actual_debit = base_repay
        .checked_add(penalty)
        .ok_or_else(|| write_code(WriteErrorCode::AmountOutOfBounds))?;
    if actual_debit > cap {
        return Err(PositionError::RepayCapExceeded);
    }

    check_debt_withdrawal_cap(&target.reserve, base_repay, timestamp)?;

    // Vendor post-repay health invariant over refreshed aggregate values.
    let is_in_elevation_group = refreshed.obligation.elevation_group != 0;
    let factor = borrow_factor_sf(&target.reserve, is_in_elevation_group).map_err(map_risk)?;
    let asset_mv = liquidity_fraction_to_market_value_sf(
        settled_debt_sf,
        target.reserve.market_price_sf,
        target.reserve.mint_decimals,
    )
    .map_err(map_risk)?;
    let asset_bf = sf_mul(asset_mv, factor).map_err(|_| contract())?;
    let previous_total_bf_debt_sf = refreshed.obligation.borrow_factor_adjusted_debt_value_sf;
    let new_total_bf_debt_sf = previous_total_bf_debt_sf
        .checked_sub(asset_bf)
        .ok_or_else(|| write_code(WriteErrorCode::WorseLtvBlocked))?;
    let new_liquidity_asset_mv_sf = if remaining_debt_sf > 0 {
        liquidity_fraction_to_market_value_sf(
            remaining_debt_sf,
            target.reserve.market_price_sf,
            target.reserve.mint_decimals,
        )
        .map_err(map_risk)?
    } else {
        0
    };
    check_post_repay_invariants(
        previous_total_bf_debt_sf,
        new_total_bf_debt_sf,
        refreshed.obligation.deposited_value_sf,
        remaining_debt_sf,
        new_liquidity_asset_mv_sf,
        verified.market.min_net_value_in_obligation_sf,
    )
    .map_err(map_risk)?;

    let remaining_borrow_slots = refreshed
        .obligation
        .borrows
        .len()
        .checked_sub(usize::from(closes_borrow))
        .ok_or_else(contract)?;
    validate_orders_after_repay(&refreshed.obligation, remaining_borrow_slots)?;

    let owner = parse_pubkey_text(&refreshed.obligation.owner)?;
    let liquidity_mint = parse_pubkey_text(&target.reserve.mint)?;
    let token_program = validated_token_program(&target.reserve)?;
    let loaded_source = load_source_ata(
        source,
        &owner,
        &token_program,
        &liquidity_mint,
        actual_debit,
    )?;

    let main = repay_v2_instruction(
        verified,
        &refreshed.obligation,
        &target.reserve,
        &owner,
        &loaded_source.address,
        cap,
    )?;
    let instructions =
        build_single_v2_instructions_refreshed(verified, refreshed, Vec::new(), main)
            .map_err(PositionError::from_write)?;

    let new_total_no_bf_debt_sf = refreshed
        .obligation
        .borrowed_assets_market_value_sf
        .checked_sub(asset_mv)
        .ok_or_else(|| write_code(WriteErrorCode::WorseLtvBlocked))?;
    let health_after = health_metrics(
        refreshed.obligation.deposited_value_sf,
        new_total_no_bf_debt_sf,
        new_total_bf_debt_sf,
        refreshed.obligation.allowed_borrow_value_sf,
        refreshed.obligation.unhealthy_borrow_value_sf,
    )
    .map_err(map_risk)?;

    let quote = RepayQuote {
        requested_cap: cap,
        debt_before_sf,
        settled_debt_sf,
        base_repay,
        penalty,
        actual_debit,
        remaining_debt_sf,
        closes_borrow,
        liquidity_decimals: target.reserve.mint_decimals,
        wallet_liquidity_before: loaded_source.balance,
        wallet_liquidity_after: loaded_source.balance - actual_debit,
    };
    Ok(RepayPlan {
        instructions,
        quote,
        health_before: refreshed.health_before,
        health_after,
    })
}
