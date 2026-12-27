//! Pure KLend position refresh, interest accrual, price validation and
//! risk/limit calculations over the private T11a decoded account fields.
//!
//! Every numeric step follows the vendored KLend release/v1.28.1 fixed-point
//! rules (U68F60 `Fraction` and U256 `BigFraction` with a 60-bit fractional
//! scale). No floating point values participate. Denominator zero, factor
//! regression, scale mismatch and overflow are explicit errors instead of
//! panics or silent truncation.

#![allow(dead_code)]

use std::cmp::Ordering;
use std::fmt;

use solana_pubkey::Pubkey;

use super::fixed::{
    FixedPointError, SCALE_EXPONENT, SCALE_SF, ScaledFactor, WideUint, bps_to_sf, percent_to_sf,
    sf_div, sf_mul, sf_mul_int, sf_to_bps_rounded, sf_to_ceil_u64, sf_to_percent_rounded,
};
use super::layout::{
    DecodedBorrowOrder, DecodedCurvePoint, DecodedElevationGroup, DecodedMarket, DecodedObligation,
    DecodedReserve, DecodedWithdrawalCaps,
};

/// Vendor `SLOTS_PER_YEAR` (2 slots per second).
pub(crate) const SLOTS_PER_YEAR: u64 = 2 * 60 * 60 * 24 * 365;
/// Vendor `SECONDS_PER_YEAR`.
pub(crate) const SECONDS_PER_YEAR: u64 = 60 * 60 * 24 * 365;
/// Vendor `STALE_AFTER_SLOTS_ELAPSED`.
pub(crate) const STALE_AFTER_SLOTS_ELAPSED: u64 = 1;
/// Vendor `MAX_NUM_ELEVATION_GROUPS`.
pub(crate) const MAX_NUM_ELEVATION_GROUPS: u8 = 32;
/// Vendor `ELEVATION_GROUP_NONE`.
pub(crate) const ELEVATION_GROUP_NONE: u8 = 0;
/// Vendor `MAX_TEN_POW_EXPONENT`.
pub(crate) const MAX_TEN_POW_EXPONENT: u32 = 36;
const FULL_BPS: u128 = 10_000;
const RESERVE_STATUS_ACTIVE: u8 = 0;
const RESERVE_STATUS_OBSOLETE: u8 = 1;
const RESERVE_STATUS_HIDDEN: u8 = 2;
const INTEREST_RATE_BASIS_LEGACY: u8 = 0;
const INTEREST_RATE_BASIS_TRUE_APR: u8 = 1;

/// On-chain clock facts injected by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ChainClock {
    pub(crate) slot: u64,
    pub(crate) unix_timestamp: u64,
}

/// Explicit fail-closed failures of position refresh and risk computation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RiskError {
    InvalidInterestRateBasis(u8),
    InvalidReserveStatus(u8),
    InvalidPriceExponent(u32),
    InvalidOracleConfig,
    InvalidTwapConfig,
    InvalidBorrowRateCurve(&'static str),
    DivisionByZero,
    NonZeroWithoutSupply,
    Underflow,
    Overflow,
    ZeroFactor,
    FactorRegression,
    FactorScaleMismatch,
    SlotRegression,
    TimestampOutOfRange,
    PriceNotValid,
    ReserveStale,
    ObligationStale,
    ObligationDepositsEmpty,
    ObligationDepositsZero,
    InvalidElevationGroup,
    InconsistentElevationGroup,
    ElevationGroupHasAnotherDebtReserve,
    ElevationGroupDebtReserveAsCollateral,
    ElevationGroupBorrowLimitExceeded,
    ElevationGroupNewLoansDisabled,
    ObligationCollateralExceedsElevationGroupLimit,
    BorrowingDisabled,
    BorrowingDisabledOutsideElevationGroup,
    BorrowingAboveUtilizationRateDisabled,
    BorrowLimitExceeded,
    InsufficientLiquidity,
    WithdrawalCapReached,
    ReserveDebtMaturityReached,
    ObligationMarkedForDeleveraging,
    ObligationInObsoleteReserve,
    BorrowTooLarge,
    NetValueRemainingTooSmall,
    LiabilitiesBiggerThanAssets,
    WorseLtvThanUnhealthyLtv,
    WorseLtvBlocked,
    InvalidAccountInput,
}

impl RiskError {
    /// Stable lower_snake_case code used by independent fixture vectors.
    pub(crate) fn code(&self) -> &'static str {
        match self {
            RiskError::InvalidInterestRateBasis(_) => "invalid_interest_rate_basis",
            RiskError::InvalidReserveStatus(_) => "invalid_reserve_status",
            RiskError::InvalidPriceExponent(_) => "invalid_price_exponent",
            RiskError::InvalidOracleConfig => "invalid_oracle_config",
            RiskError::InvalidTwapConfig => "invalid_twap_config",
            RiskError::InvalidBorrowRateCurve(_) => "invalid_borrow_rate_curve",
            RiskError::DivisionByZero => "division_by_zero",
            RiskError::NonZeroWithoutSupply => "non_zero_without_supply",
            RiskError::Underflow => "underflow",
            RiskError::Overflow => "overflow",
            RiskError::ZeroFactor => "zero_factor",
            RiskError::FactorRegression => "factor_regression",
            RiskError::FactorScaleMismatch => "factor_scale_mismatch",
            RiskError::SlotRegression => "slot_regression",
            RiskError::TimestampOutOfRange => "timestamp_out_of_range",
            RiskError::PriceNotValid => "price_not_valid",
            RiskError::ReserveStale => "reserve_stale",
            RiskError::ObligationStale => "obligation_stale",
            RiskError::ObligationDepositsEmpty => "obligation_deposits_empty",
            RiskError::ObligationDepositsZero => "obligation_deposits_zero",
            RiskError::InvalidElevationGroup => "invalid_elevation_group",
            RiskError::InconsistentElevationGroup => "inconsistent_elevation_group",
            RiskError::ElevationGroupHasAnotherDebtReserve => {
                "elevation_group_has_another_debt_reserve"
            }
            RiskError::ElevationGroupDebtReserveAsCollateral => {
                "elevation_group_debt_reserve_as_collateral"
            }
            RiskError::ElevationGroupBorrowLimitExceeded => "elevation_group_borrow_limit_exceeded",
            RiskError::ElevationGroupNewLoansDisabled => "elevation_group_new_loans_disabled",
            RiskError::ObligationCollateralExceedsElevationGroupLimit => {
                "obligation_collateral_exceeds_elevation_group_limit"
            }
            RiskError::BorrowingDisabled => "borrowing_disabled",
            RiskError::BorrowingDisabledOutsideElevationGroup => {
                "borrowing_disabled_outside_elevation_group"
            }
            RiskError::BorrowingAboveUtilizationRateDisabled => {
                "borrowing_above_utilization_rate_disabled"
            }
            RiskError::BorrowLimitExceeded => "borrow_limit_exceeded",
            RiskError::InsufficientLiquidity => "insufficient_liquidity",
            RiskError::WithdrawalCapReached => "withdrawal_cap_reached",
            RiskError::ReserveDebtMaturityReached => "reserve_debt_maturity_reached",
            RiskError::ObligationMarkedForDeleveraging => "obligation_marked_for_deleveraging",
            RiskError::ObligationInObsoleteReserve => "obligation_in_obsolete_reserve",
            RiskError::BorrowTooLarge => "borrow_too_large",
            RiskError::NetValueRemainingTooSmall => "net_value_remaining_too_small",
            RiskError::LiabilitiesBiggerThanAssets => "liabilities_bigger_than_assets",
            RiskError::WorseLtvThanUnhealthyLtv => "worse_ltv_than_unhealthy_ltv",
            RiskError::WorseLtvBlocked => "worse_ltv_blocked",
            RiskError::InvalidAccountInput => "invalid_account_input",
        }
    }
}

impl From<FixedPointError> for RiskError {
    fn from(error: FixedPointError) -> Self {
        match error {
            FixedPointError::DivisionByZero => RiskError::DivisionByZero,
            FixedPointError::Underflow => RiskError::Underflow,
            FixedPointError::Overflow => RiskError::Overflow,
            FixedPointError::NonZeroWithoutSupply => RiskError::NonZeroWithoutSupply,
            FixedPointError::ZeroFactor => RiskError::ZeroFactor,
            FixedPointError::FactorRegression => RiskError::FactorRegression,
            FixedPointError::BasisMismatch => RiskError::FactorScaleMismatch,
        }
    }
}

impl fmt::Display for RiskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.code())
    }
}

impl std::error::Error for RiskError {}

// ---------------------------- fixed helpers ----------------------------

fn checked_add_u128(a: u128, b: u128) -> Result<u128, RiskError> {
    a.checked_add(b).ok_or(RiskError::Overflow)
}

fn checked_sub_u128(a: u128, b: u128) -> Result<u128, RiskError> {
    a.checked_sub(b).ok_or(RiskError::Underflow)
}

fn frac_add(a_sf: u128, b_sf: u128) -> Result<u128, RiskError> {
    checked_add_u128(a_sf, b_sf)
}

fn frac_sub(a_sf: u128, b_sf: u128) -> Result<u128, RiskError> {
    checked_sub_u128(a_sf, b_sf)
}

/// Vendor `Fraction / u128`: raw fixed bits divided by an integer, floored.
fn frac_div_int(a_sf: u128, denominator: u128) -> Result<u128, RiskError> {
    if denominator == 0 {
        return Err(RiskError::DivisionByZero);
    }
    Ok(a_sf / denominator)
}

fn frac_mul_sf(a_sf: u128, b_sf: u128) -> Result<u128, RiskError> {
    Ok(sf_mul(a_sf, b_sf)?)
}

fn frac_div_sf(a_sf: u128, b_sf: u128) -> Result<u128, RiskError> {
    Ok(sf_div(a_sf, b_sf)?)
}

fn pow10_u128(exponent: u32) -> Result<u128, RiskError> {
    if exponent > MAX_TEN_POW_EXPONENT {
        return Err(RiskError::InvalidPriceExponent(exponent));
    }
    let mut value = 1u128;
    for _ in 0..exponent {
        value = value.checked_mul(10).ok_or(RiskError::Overflow)?;
    }
    Ok(value)
}

fn pow10_checked(exponent: u32) -> Result<u128, RiskError> {
    let mut value = 1u128;
    for _ in 0..exponent {
        value = value.checked_mul(10).ok_or(RiskError::Overflow)?;
    }
    Ok(value)
}

fn wide_scale() -> WideUint {
    WideUint::from_u128(SCALE_SF)
}

/// Extract the low four little-endian limbs of a 256-bit value. Values that
/// exceed 256 bits are rejected as overflow.
fn wide_to_u256_limbs(value: WideUint) -> Result<[u64; 4], RiskError> {
    let base = WideUint::from_u128(1u128 << 64);
    let mut current = value;
    let mut limbs = [0u64; 4];
    for limb in &mut limbs {
        let (quotient, remainder) = current.div_rem(base)?;
        let low = remainder.to_u128().ok_or(RiskError::Overflow)?;
        *limb = low as u64;
        current = quotient;
    }
    if !current.is_zero() {
        return Err(RiskError::Overflow);
    }
    Ok(limbs)
}

fn scaled_factor_limbs(factor: &ScaledFactor) -> Result<[u64; 4], RiskError> {
    if factor.scale_exponent() != SCALE_EXPONENT {
        return Err(RiskError::FactorScaleMismatch);
    }
    wide_to_u256_limbs(factor.value())
}

/// Vendor `BigFraction * BigFraction` for the reserve cumulative factor:
/// `floor(previous * compounded / 2^60)`, rejecting U256 product overflow.
pub(crate) fn multiply_cumulative_factor(
    previous: &ScaledFactor,
    compounded_sf: u128,
) -> Result<ScaledFactor, RiskError> {
    if previous.scale_exponent() != SCALE_EXPONENT {
        return Err(RiskError::FactorScaleMismatch);
    }
    let product = previous
        .value()
        .checked_mul(WideUint::from_u128(compounded_sf))?;
    // Validate the U256 product before the shift, matching the vendor
    // BigFraction multiplication domain.
    let _ = wide_to_u256_limbs(product)?;
    let (quotient, _) = product.div_rem(wide_scale())?;
    let limbs = wide_to_u256_limbs(quotient)?;
    Ok(ScaledFactor::from_limbs(limbs))
}

/// Accrue an obligation borrow from its recorded cumulative factor to the
/// reserve's refreshed cumulative factor:
/// `debt_sf = floor(old_sf * new_cumulative_bsf / old_cumulative_bsf)`.
pub(crate) fn accrue_borrow_debt_sf(
    stored_borrowed_sf: u128,
    obligation_factor: &ScaledFactor,
    reserve_factor: &ScaledFactor,
) -> Result<u128, RiskError> {
    if obligation_factor.scale_exponent() != SCALE_EXPONENT
        || reserve_factor.scale_exponent() != SCALE_EXPONENT
    {
        return Err(RiskError::FactorScaleMismatch);
    }
    if obligation_factor.is_zero() {
        return Err(RiskError::ZeroFactor);
    }
    match reserve_factor.value().cmp(&obligation_factor.value()) {
        Ordering::Less => Err(RiskError::FactorRegression),
        Ordering::Equal => Ok(stored_borrowed_sf),
        Ordering::Greater => {
            let numerator =
                WideUint::from_u128(stored_borrowed_sf).checked_mul(reserve_factor.value())?;
            let (quotient, _) = numerator.div_rem(obligation_factor.value())?;
            quotient.to_u128().ok_or(RiskError::Overflow)
        }
    }
}

/// Vendor `AccrualDuration::since`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AccrualDuration {
    pub(crate) elapsed_units: u64,
    pub(crate) units_per_year: u64,
}

impl AccrualDuration {
    pub(crate) fn slots(elapsed_slots: u64) -> Self {
        Self {
            elapsed_units: elapsed_slots,
            units_per_year: SLOTS_PER_YEAR,
        }
    }

    pub(crate) fn seconds(elapsed_seconds: u64) -> Self {
        Self {
            elapsed_units: elapsed_seconds,
            units_per_year: SECONDS_PER_YEAR,
        }
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.elapsed_units == 0
    }
}

fn accrual_duration(
    basis: u8,
    last_update_slot: u64,
    last_update_timestamp: u32,
    clock: &ChainClock,
) -> Result<AccrualDuration, RiskError> {
    match basis {
        INTEREST_RATE_BASIS_LEGACY => {
            let elapsed = clock
                .slot
                .checked_sub(last_update_slot)
                .ok_or(RiskError::SlotRegression)?;
            Ok(AccrualDuration::slots(elapsed))
        }
        INTEREST_RATE_BASIS_TRUE_APR => {
            let elapsed = if last_update_timestamp == 0 {
                0
            } else {
                clock
                    .unix_timestamp
                    .saturating_sub(u64::from(last_update_timestamp))
            };
            Ok(AccrualDuration::seconds(elapsed))
        }
        other => Err(RiskError::InvalidInterestRateBasis(other)),
    }
}

/// Vendor `approximate_compounded_interest`.
pub(crate) fn approximate_compounded_interest(
    rate_sf: u128,
    duration: AccrualDuration,
) -> Result<u128, RiskError> {
    let base = frac_div_int(rate_sf, u128::from(duration.units_per_year))?;
    let one_plus_base = frac_add(SCALE_SF, base)?;
    match duration.elapsed_units {
        0 => Ok(SCALE_SF),
        1 => Ok(one_plus_base),
        2 => frac_mul_sf(one_plus_base, one_plus_base),
        3 => {
            let square = frac_mul_sf(one_plus_base, one_plus_base)?;
            frac_mul_sf(square, one_plus_base)
        }
        4 => {
            let pow_two = frac_mul_sf(one_plus_base, one_plus_base)?;
            frac_mul_sf(pow_two, pow_two)
        }
        elapsed => {
            let exp = u128::from(elapsed);
            let exp_minus_one = exp - 1;
            let exp_minus_two = exp - 2;
            let first_term = sf_mul_int(base, exp)?;
            let t = frac_mul_sf(first_term, base)?;
            let t = sf_mul_int(t, exp_minus_one)?;
            let second_term = frac_div_int(t, 2)?;
            let t = frac_mul_sf(second_term, base)?;
            let t = sf_mul_int(t, exp_minus_two)?;
            let third_term = frac_div_int(t, 3)?;
            let sum = frac_add(SCALE_SF, first_term)?;
            let sum = frac_add(sum, second_term)?;
            frac_add(sum, third_term)
        }
    }
}

// ---------------------------- borrow rate curve ----------------------------

/// Validate the 11-point utilization curve exactly like vendor `validate`.
pub(crate) fn validate_borrow_rate_curve(curve: &[DecodedCurvePoint; 11]) -> Result<(), RiskError> {
    if curve[0].utilization_rate_bps != 0 {
        return Err(RiskError::InvalidBorrowRateCurve("first_point_not_zero"));
    }
    if curve[10].utilization_rate_bps != FULL_BPS as u32 {
        return Err(RiskError::InvalidBorrowRateCurve("last_point_not_full"));
    }
    let mut last = curve[0];
    for point in curve.iter().skip(1) {
        if last.utilization_rate_bps == FULL_BPS as u32 {
            if point.utilization_rate_bps != FULL_BPS as u32 {
                return Err(RiskError::InvalidBorrowRateCurve(
                    "point_after_full_utilization",
                ));
            }
        } else if point.utilization_rate_bps <= last.utilization_rate_bps {
            return Err(RiskError::InvalidBorrowRateCurve("unsorted_utilization"));
        }
        if point.borrow_rate_bps < last.borrow_rate_bps {
            return Err(RiskError::InvalidBorrowRateCurve("decreasing_borrow_rate"));
        }
        last = *point;
    }
    Ok(())
}

/// Vendor `BorrowRateCurve::get_borrow_rate` in U68F60 bits.
pub(crate) fn get_borrow_rate_sf(
    curve: &[DecodedCurvePoint; 11],
    utilization_rate_sf: u128,
) -> Result<u128, RiskError> {
    validate_borrow_rate_curve(curve)?;
    let utilization_rate = if utilization_rate_sf > SCALE_SF {
        SCALE_SF
    } else {
        utilization_rate_sf
    };
    let utilization_bps =
        u32::try_from(sf_to_bps_rounded(utilization_rate)?).map_err(|_| RiskError::Overflow)?;

    let pair = curve
        .windows(2)
        .find(|pair| {
            utilization_bps >= pair[0].utilization_rate_bps
                && utilization_bps <= pair[1].utilization_rate_bps
        })
        .ok_or(RiskError::InvalidBorrowRateCurve("no_curve_segment"))?;
    let start = pair[0];
    let end = pair[1];

    if utilization_bps == start.utilization_rate_bps {
        return Ok(bps_to_sf(start.borrow_rate_bps)?);
    }
    if utilization_bps == end.utilization_rate_bps {
        return Ok(bps_to_sf(end.borrow_rate_bps)?);
    }

    let slope_nom = end
        .borrow_rate_bps
        .checked_sub(start.borrow_rate_bps)
        .ok_or(RiskError::InvalidBorrowRateCurve("decreasing_borrow_rate"))?;
    if end.utilization_rate_bps <= start.utilization_rate_bps {
        return Err(RiskError::InvalidBorrowRateCurve("unsorted_utilization"));
    }
    let slope_denom = end.utilization_rate_bps - start.utilization_rate_bps;
    let start_utilization = bps_to_sf(start.utilization_rate_bps)?;
    let start_rate = bps_to_sf(start.borrow_rate_bps)?;
    let coef = frac_sub(utilization_rate, start_utilization)?;
    let nom = sf_mul_int(coef, u128::from(slope_nom))?;
    let base_rate = frac_div_int(nom, u128::from(slope_denom))?;
    let rate = frac_add(base_rate, start_rate)?;
    let end_rate = bps_to_sf(end.borrow_rate_bps)?;
    Ok(rate.min(end_rate))
}

// ---------------------------- reserve liquidity ----------------------------

/// Vendor `ReserveLiquidity::total_supply` in U68F60 bits.
pub(crate) fn total_supply_sf(reserve: &DecodedReserve) -> Result<u128, RiskError> {
    let available = WideUint::from_u64(reserve.total_available_amount)
        .checked_mul(wide_scale())?
        .to_u128()
        .ok_or(RiskError::Overflow)?;
    let total = frac_add(available, reserve.borrowed_amount_sf)?;
    let total = frac_sub(total, reserve.accumulated_protocol_fees_sf)?;
    let total = frac_sub(total, reserve.accumulated_referrer_fees_sf)?;
    frac_sub(total, reserve.pending_referrer_fees_sf)
}

/// Vendor `ReserveLiquidity::utilization_rate`.
pub(crate) fn utilization_rate_sf(reserve: &DecodedReserve) -> Result<u128, RiskError> {
    let total_supply = total_supply_sf(reserve)?;
    if total_supply == 0 {
        return Ok(0);
    }
    frac_div_sf(reserve.borrowed_amount_sf, total_supply)
}

/// Vendor `Reserve::current_borrow_rate`.
pub(crate) fn current_borrow_rate_sf(reserve: &DecodedReserve) -> Result<u128, RiskError> {
    let utilization = utilization_rate_sf(reserve)?;
    get_borrow_rate_sf(&reserve.borrow_rate_curve, utilization)
}

/// Vendor `ReserveLiquidity::collateral_to_liquidity` exchange rate facts.
fn exchange_rate_parts(reserve: &DecodedReserve) -> Result<(u128, u128), RiskError> {
    let total_liquidity = total_supply_sf(reserve)?;
    if reserve.collateral_mint_total_supply == 0 || total_liquidity == 0 {
        Ok((1, SCALE_SF))
    } else {
        Ok((
            u128::from(reserve.collateral_mint_total_supply),
            total_liquidity,
        ))
    }
}

/// Vendor `CollateralExchangeRate::fraction_collateral_to_liquidity` bits.
pub(crate) fn collateral_to_liquidity_fraction_sf(
    reserve: &DecodedReserve,
    certificate_atoms: u64,
) -> Result<u128, RiskError> {
    let (supply, liquidity) = exchange_rate_parts(reserve)?;
    let numerator =
        WideUint::from_u64(certificate_atoms).checked_mul(WideUint::from_u128(liquidity))?;
    let (quotient, _) = numerator.div_rem(WideUint::from_u128(supply))?;
    quotient.to_u128().ok_or(RiskError::Overflow)
}

/// Vendor `CollateralExchangeRate::collateral_to_liquidity` floored atoms.
pub(crate) fn collateral_to_liquidity_atoms(
    reserve: &DecodedReserve,
    certificate_atoms: u64,
) -> Result<u64, RiskError> {
    let fraction = collateral_to_liquidity_fraction_sf(reserve, certificate_atoms)?;
    u64::try_from(fraction >> SCALE_EXPONENT).map_err(|_| RiskError::Overflow)
}

/// Vendor `ReserveLiquidity::liquidity_amount_to_market_value` for a Fraction
/// liquidity amount: `floor(liquidity_sf * market_price_sf / (10^dec * 2^60))`.
pub(crate) fn liquidity_fraction_to_market_value_sf(
    liquidity_amount_sf: u128,
    market_price_sf: u128,
    mint_decimals: u8,
) -> Result<u128, RiskError> {
    if mint_decimals > 19 {
        return Err(RiskError::Overflow);
    }
    let mint_factor = pow10_u128(u32::from(mint_decimals))?;
    let denominator = WideUint::from_u128(mint_factor).checked_mul(wide_scale())?;
    let numerator = WideUint::from_u128(liquidity_amount_sf)
        .checked_mul(WideUint::from_u128(market_price_sf))?;
    let (quotient, _) = numerator.div_rem(denominator)?;
    quotient.to_u128().ok_or(RiskError::Overflow)
}

/// Vendor `ReserveLiquidity::market_value_to_liquidity_amount` for a Fraction
/// market value: `floor(market_value_sf * 10^dec * 2^60 / market_price_sf)`.
pub(crate) fn market_value_to_liquidity_fraction_sf(
    market_value_sf: u128,
    market_price_sf: u128,
    mint_decimals: u8,
) -> Result<u128, RiskError> {
    if mint_decimals > 19 {
        return Err(RiskError::Overflow);
    }
    if market_price_sf == 0 {
        return Err(RiskError::DivisionByZero);
    }
    let mint_factor = pow10_u128(u32::from(mint_decimals))?;
    let numerator = WideUint::from_u128(market_value_sf)
        .checked_mul(WideUint::from_u128(mint_factor))?
        .checked_mul(wide_scale())?;
    let (quotient, _) = numerator.div_rem(WideUint::from_u128(market_price_sf))?;
    quotient.to_u128().ok_or(RiskError::Overflow)
}

/// Vendor `Reserve::queued_liquidity_amount`.
pub(crate) fn queued_liquidity_amount(reserve: &DecodedReserve) -> Result<u64, RiskError> {
    collateral_to_liquidity_atoms(reserve, reserve.queued_collateral_amount)
}

/// Vendor `Reserve::freely_available_liquidity_amount`.
pub(crate) fn freely_available_liquidity_amount(
    reserve: &DecodedReserve,
) -> Result<u64, RiskError> {
    let queued = queued_liquidity_amount(reserve)?;
    Ok(reserve.total_available_amount.saturating_sub(queued))
}

/// Vendor `remaining_withdrawal_caps_amount`.
pub(crate) fn remaining_withdrawal_caps_amount(
    caps: &DecodedWithdrawalCaps,
    timestamp: u64,
) -> u64 {
    if caps.config_interval_length_seconds == 0 {
        return u64::MAX;
    }
    if caps.config_capacity < 0 {
        return 0;
    }
    let time_spent = timestamp.saturating_sub(caps.last_interval_start_timestamp);
    let interval_elapsed = time_spent >= caps.config_interval_length_seconds;
    let current_total = if interval_elapsed {
        0
    } else {
        caps.current_total
    };
    if current_total <= caps.config_capacity {
        let remaining = i128::from(caps.config_capacity) - i128::from(current_total);
        u64::try_from(remaining).expect("difference between i64s always fits u64")
    } else {
        0
    }
}

/// Vendor `Reserve::remaining_borrow_capacity` as U68F60 bits.
pub(crate) fn remaining_borrow_capacity_sf(reserve: &DecodedReserve) -> Result<u128, RiskError> {
    let limit_bits = checked_mul_u64_scale(reserve.borrow_limit)?;
    Ok(limit_bits.saturating_sub(reserve.borrowed_amount_sf))
}

fn checked_mul_u64_scale(value: u64) -> Result<u128, RiskError> {
    u128::from(value)
        .checked_mul(SCALE_SF)
        .ok_or(RiskError::Overflow)
}

/// Vendor `ReserveConfig::borrow_factor_f`.
pub(crate) fn borrow_factor_sf(
    reserve: &DecodedReserve,
    is_in_elevation_group: bool,
) -> Result<u128, RiskError> {
    if is_in_elevation_group {
        return Ok(SCALE_SF);
    }
    let pct = u32::try_from(reserve.borrow_factor_pct).map_err(|_| RiskError::Overflow)?;
    let factor = percent_to_sf(pct)?;
    Ok(factor.max(SCALE_SF))
}

/// Vendor `check_below_reserve_utilization_limit` (strict `>=` rejects).
pub(crate) fn check_below_reserve_utilization_limit(
    reserve: &DecodedReserve,
    borrow_amount_sf: u128,
) -> Result<(), RiskError> {
    let limit_pct = reserve.utilization_limit_block_borrowing_above_pct;
    if limit_pct == 0 {
        return Ok(());
    }
    let total_supply = total_supply_sf(reserve)?;
    let new_utilization = if total_supply == 0 {
        SCALE_SF
    } else {
        let new_borrow = frac_add(reserve.borrowed_amount_sf, borrow_amount_sf)?;
        frac_div_sf(new_borrow, total_supply)?
    };
    let limit = percent_to_sf(u32::from(limit_pct))?;
    if new_utilization >= limit {
        return Err(RiskError::BorrowingAboveUtilizationRateDisabled);
    }
    Ok(())
}

/// Vendor `check_below_reserve_borrow_limit` (strict `>` rejects).
pub(crate) fn check_below_reserve_borrow_limit(
    reserve: &DecodedReserve,
    borrow_amount_sf: u128,
) -> Result<(), RiskError> {
    let new_total = frac_add(reserve.borrowed_amount_sf, borrow_amount_sf)?;
    if new_total > checked_mul_u64_scale(reserve.borrow_limit)? {
        return Err(RiskError::BorrowLimitExceeded);
    }
    Ok(())
}

/// Vendor `check_borrow_limit_outside_elevation_group_not_exceeded`
/// (strict `>` rejects, equality passes).
pub(crate) fn check_outside_elevation_group_borrow_limit(
    reserve: &DecodedReserve,
) -> Result<(), RiskError> {
    if reserve.borrowed_amount_outside_elevation_group
        > reserve.borrow_limit_outside_elevation_group
    {
        return Err(RiskError::ElevationGroupBorrowLimitExceeded);
    }
    Ok(())
}

/// Vendor `borrowable_liquidity_amount_outside_elevation_group`.
pub(crate) fn borrowable_liquidity_amount_outside_elevation_group(
    reserve: &DecodedReserve,
    timestamp: u64,
) -> Result<u64, RiskError> {
    let freely_available = freely_available_liquidity_amount(reserve)?;
    if freely_available == 0 {
        return Err(RiskError::InsufficientLiquidity);
    }
    let capacity_sf = remaining_borrow_capacity_sf(reserve)?;
    let borrow_capacity_limit =
        u64::try_from(capacity_sf >> SCALE_EXPONENT).map_err(|_| RiskError::Overflow)?;
    if borrow_capacity_limit == 0 {
        return Err(RiskError::BorrowLimitExceeded);
    }
    let remaining_outside = reserve
        .borrow_limit_outside_elevation_group
        .saturating_sub(reserve.borrowed_amount_outside_elevation_group);
    if remaining_outside == 0 {
        return Err(RiskError::ElevationGroupBorrowLimitExceeded);
    }
    let utilization_limit = if reserve.utilization_limit_block_borrowing_above_pct == 0 {
        let total_supply = total_supply_sf(reserve)?;
        u64::try_from(total_supply >> SCALE_EXPONENT).map_err(|_| RiskError::Overflow)?
    } else {
        let max_utilization = percent_to_sf(u32::from(
            reserve.utilization_limit_block_borrowing_above_pct,
        ))?;
        let max_borrow = frac_mul_sf(total_supply_sf(reserve)?, max_utilization)?;
        let remaining = max_borrow
            .saturating_sub(reserve.borrowed_amount_sf)
            .saturating_sub(1);
        u64::try_from(remaining >> SCALE_EXPONENT).map_err(|_| RiskError::Overflow)?
    };
    if utilization_limit == 0 {
        return Err(RiskError::BorrowingAboveUtilizationRateDisabled);
    }
    let withdrawal_caps_limit =
        remaining_withdrawal_caps_amount(&reserve.debt_withdrawal_cap, timestamp);
    if withdrawal_caps_limit == 0 {
        return Err(RiskError::WithdrawalCapReached);
    }
    Ok([
        freely_available,
        borrow_capacity_limit,
        remaining_outside,
        utilization_limit,
        withdrawal_caps_limit,
    ]
    .into_iter()
    .min()
    .expect("statically non-empty array"))
}

// ---------------------------- price validation ----------------------------

/// Vendor `PriceStatusFlags` bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct PriceStatusFlags(u8);

impl PriceStatusFlags {
    pub(crate) const PRICE_LOADED: Self = Self(0b0000_0001);
    pub(crate) const PRICE_AGE_CHECKED: Self = Self(0b0000_0010);
    pub(crate) const TWAP_CHECKED: Self = Self(0b0000_0100);
    pub(crate) const TWAP_AGE_CHECKED: Self = Self(0b0000_1000);
    pub(crate) const HEURISTIC_CHECKED: Self = Self(0b0001_0000);
    pub(crate) const PRICE_USAGE_ALLOWED: Self = Self(0b0010_0000);
    pub(crate) const NONE: Self = Self(0);
    pub(crate) const ALL_CHECKS: Self = Self(0b0011_1111);
    pub(crate) const LIQUIDATION_CHECKS: Self = Self(0b0000_0001 | 0b0000_0010 | 0b0010_0000);

    pub(crate) fn empty() -> Self {
        Self::NONE
    }

    pub(crate) fn bits(self) -> u8 {
        self.0
    }

    pub(crate) fn from_bits_truncate(bits: u8) -> Self {
        Self(bits & Self::ALL_CHECKS.0)
    }

    pub(crate) fn contains(self, required: Self) -> bool {
        (self.0 & required.0) == required.0
    }

    pub(crate) fn insert(&mut self, flag: Self) {
        self.0 |= flag.0;
    }

    pub(crate) fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }
}

impl std::ops::BitAndAssign for PriceStatusFlags {
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OracleKind {
    Pyth,
    Switchboard,
    Scope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OracleConfidence {
    pub(crate) value: u128,
    pub(crate) exponent: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OracleQuote {
    pub(crate) value: u128,
    pub(crate) exponent: u32,
    pub(crate) timestamp: u64,
    pub(crate) confidence: Option<OracleConfidence>,
    pub(crate) available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OracleObservation {
    pub(crate) kind: OracleKind,
    pub(crate) address: String,
    pub(crate) twap_address: Option<String>,
    pub(crate) price: OracleQuote,
    pub(crate) twap: Option<OracleQuote>,
    pub(crate) full_verification: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ValidatedPrice {
    pub(crate) price_sf: u128,
    pub(crate) timestamp: u64,
    pub(crate) status: PriceStatusFlags,
}

/// Vendor `price_to_fraction` (floor to U68F60 bits) with overflow rejection.
pub(crate) fn price_to_fraction_sf(value: u128, exponent: u32) -> Result<u128, RiskError> {
    if exponent > MAX_TEN_POW_EXPONENT {
        return Err(RiskError::InvalidPriceExponent(exponent));
    }
    let decimal = pow10_u128(exponent)?;
    let numerator = WideUint::from_u128(value).checked_mul(wide_scale())?;
    let (quotient, _) = numerator.div_rem(WideUint::from_u128(decimal))?;
    quotient.to_u128().ok_or(RiskError::Overflow)
}

/// Validated single-segment Scope-only reserve price mapping. The spot chain
/// is exactly `[index, 65535, 65535, 65535]` with a valid array index
/// (0..=511), sharing the reserve's one Scope feed account. When the reserve
/// enables TWAP (`max_twap_divergence_bps > 0`), the TWAP chain must also be a
/// valid single segment; when TWAP is disabled at zero divergence, no TWAP
/// chain or TWAP age is required, matching the vendor reserve token-info rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScopeReserveConfig {
    pub(crate) feed: String,
    pub(crate) spot_index: u16,
    pub(crate) twap_index: Option<u16>,
}

/// One reserve's Scope role mapping retained privately by K.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScopeRole {
    pub(crate) reserve_address: String,
    pub(crate) feed: String,
    pub(crate) spot_index: u16,
    pub(crate) twap_index: Option<u16>,
}

fn parse_scope_chain(chain: [u16; 4]) -> Result<u16, RiskError> {
    if chain == [0, 0, 0, 0] || chain == [u16::MAX; 4] {
        return Err(RiskError::InvalidOracleConfig);
    }
    if chain[1] != u16::MAX || chain[2] != u16::MAX || chain[3] != u16::MAX {
        return Err(RiskError::InvalidOracleConfig);
    }
    let index = chain[0];
    if index == u16::MAX || usize::from(index) >= 512 {
        return Err(RiskError::InvalidOracleConfig);
    }
    Ok(index)
}

/// Classify one reserve's oracle configuration. Pyth-only reserves keep the
/// existing path (`Ok(None)`); Scope-only reserves must have one feed and a
/// valid single-segment spot chain. TWAP is enabled only when
/// `max_twap_divergence_bps > 0`; in that case a non-zero TWAP age and a
/// valid single-segment TWAP chain are required. A zero divergence disables
/// TWAP exactly as in the vendor token-info configuration. Mixed, Switchboard
/// and empty configurations are rejected.
pub(crate) fn reserve_scope_config(
    reserve: &DecodedReserve,
) -> Result<Option<ScopeReserveConfig>, RiskError> {
    let has_pyth = reserve.pyth_oracle.is_some();
    let has_switchboard =
        reserve.switchboard_price_oracle.is_some() || reserve.switchboard_twap_oracle.is_some();
    let has_scope = reserve.scope_prices.is_some();
    if has_pyth {
        if has_scope || has_switchboard {
            return Err(RiskError::InvalidOracleConfig);
        }
        return Ok(None);
    }
    if has_switchboard || !has_scope {
        return Err(RiskError::InvalidOracleConfig);
    }
    let feed = reserve
        .scope_prices
        .as_ref()
        .filter(|feed| !feed.is_empty())
        .cloned()
        .ok_or(RiskError::InvalidOracleConfig)?;
    let spot_index = parse_scope_chain(reserve.scope_price_chain)?;
    let twap_index = if reserve.max_twap_divergence_bps > 0 {
        if reserve.max_age_twap_seconds == 0 {
            return Err(RiskError::InvalidTwapConfig);
        }
        Some(parse_scope_chain(reserve.scope_twap_chain)?)
    } else {
        None
    };
    Ok(Some(ScopeReserveConfig {
        feed,
        spot_index,
        twap_index,
    }))
}

/// Convert one decoded Scope fact into a checked quote: exact integer value
/// and exponent, no fabricated confidence, exponent <= 36 and a non-zero
/// scaled U68F60 value.
pub(crate) fn scope_quote(
    value: u64,
    exponent: u64,
    timestamp: u64,
) -> Result<OracleQuote, RiskError> {
    if value == 0 || timestamp == 0 {
        return Err(RiskError::PriceNotValid);
    }
    let exponent =
        u32::try_from(exponent).map_err(|_| RiskError::InvalidPriceExponent(u32::MAX))?;
    if exponent > MAX_TEN_POW_EXPONENT {
        return Err(RiskError::InvalidPriceExponent(exponent));
    }
    let price_sf = price_to_fraction_sf(u128::from(value), exponent)?;
    if price_sf == 0 {
        return Err(RiskError::PriceNotValid);
    }
    Ok(OracleQuote {
        value: u128::from(value),
        exponent,
        timestamp,
        confidence: None,
        available: true,
    })
}

fn pyth_confidence_ok(quote: &OracleQuote) -> Result<bool, RiskError> {
    if quote.value == 0 {
        return Ok(true);
    }
    let Some(confidence) = quote.confidence else {
        return Ok(false);
    };
    if confidence.exponent != quote.exponent {
        return Err(RiskError::InvalidOracleConfig);
    }
    let scaled = confidence.value.checked_mul(2).ok_or(RiskError::Overflow)?;
    // Vendor Pyth check is strict `>`: equality passes.
    Ok(scaled <= quote.value)
}

fn switchboard_confidence_ok(quote: &OracleQuote) -> Result<bool, RiskError> {
    if quote.value == 0 {
        return Ok(true);
    }
    let Some(confidence) = quote.confidence else {
        return Ok(false);
    };
    let factor = confidence.value.checked_mul(2).ok_or(RiskError::Overflow)?;
    let scaled = if quote.exponent >= confidence.exponent {
        let diff = quote.exponent - confidence.exponent;
        let scale = pow10_checked(diff)?;
        factor.checked_mul(scale).ok_or(RiskError::Overflow)?
    } else {
        let diff = confidence.exponent - quote.exponent;
        let scale = pow10_checked(diff)?;
        factor / scale
    };
    // Vendor Switchboard check is `>=`: equality fails.
    Ok(scaled < quote.value)
}

#[derive(Debug, Clone)]
struct PriceFeed {
    kind: OracleKind,
    price: OracleQuote,
    twap: Option<OracleQuote>,
}

fn find_or_reject_observation<'a>(
    observations: &'a [OracleObservation],
    kind: OracleKind,
    enabled: bool,
) -> Result<Option<&'a OracleObservation>, RiskError> {
    let mut matching = observations.iter().filter(|obs| obs.kind == kind);
    let first = matching.next();
    if matching.next().is_some() {
        return Err(RiskError::InvalidOracleConfig);
    }
    match (enabled, first) {
        (true, Some(_)) => Ok(first),
        (true, None) => Err(RiskError::InvalidOracleConfig),
        (false, Some(_)) => Err(RiskError::InvalidOracleConfig),
        (false, None) => Ok(None),
    }
}

fn scope_chain_valid(chain: [u16; 4]) -> bool {
    chain != [0, 0, 0, 0] && chain != [u16::MAX; 4]
}

/// Vendor `TokenInfo::validate_token_info_config` plus key match checks over
/// normalized oracle observations, then feed selection and validation.
pub(crate) fn resolve_reserve_price(
    reserve: &DecodedReserve,
    clock: &ChainClock,
    observations: &[OracleObservation],
) -> Result<Option<ValidatedPrice>, RiskError> {
    let pyth_enabled = reserve.pyth_oracle.is_some();
    let switchboard_enabled = reserve.switchboard_price_oracle.is_some();
    let scope_enabled = reserve.scope_prices.is_some();
    if !pyth_enabled && !switchboard_enabled && !scope_enabled {
        return Err(RiskError::InvalidOracleConfig);
    }
    if scope_enabled && !scope_chain_valid(reserve.scope_price_chain) {
        return Err(RiskError::InvalidOracleConfig);
    }
    let twap_enabled = reserve.max_twap_divergence_bps > 0;
    if twap_enabled {
        if reserve.max_age_twap_seconds == 0 {
            return Err(RiskError::InvalidTwapConfig);
        }
        if scope_enabled && !scope_chain_valid(reserve.scope_twap_chain) {
            return Err(RiskError::InvalidTwapConfig);
        }
        if switchboard_enabled && reserve.switchboard_twap_oracle.is_none() {
            return Err(RiskError::InvalidTwapConfig);
        }
    }

    let pyth_obs = find_or_reject_observation(observations, OracleKind::Pyth, pyth_enabled)?;
    let switchboard_obs =
        find_or_reject_observation(observations, OracleKind::Switchboard, switchboard_enabled)?;
    let scope_obs = find_or_reject_observation(observations, OracleKind::Scope, scope_enabled)?;

    if let Some(obs) = pyth_obs {
        if reserve.pyth_oracle.as_deref() != Some(obs.address.as_str()) {
            return Err(RiskError::InvalidOracleConfig);
        }
    }
    if let Some(obs) = scope_obs {
        if reserve.scope_prices.as_deref() != Some(obs.address.as_str()) {
            return Err(RiskError::InvalidOracleConfig);
        }
    }
    if let Some(obs) = switchboard_obs {
        if reserve.switchboard_price_oracle.as_deref() != Some(obs.address.as_str()) {
            return Err(RiskError::InvalidOracleConfig);
        }
        if twap_enabled && reserve.switchboard_twap_oracle.as_deref() != obs.twap_address.as_deref()
        {
            return Err(RiskError::InvalidOracleConfig);
        }
    }

    let mut feeds: Vec<PriceFeed> = Vec::new();

    if let Some(obs) = pyth_obs {
        let mut available = obs.price.available && obs.full_verification;
        if available && !pyth_confidence_ok(&obs.price)? {
            available = false;
        }
        if available {
            if let Some(twap) = &obs.twap {
                if !twap.available || !pyth_confidence_ok(twap)? {
                    available = false;
                }
            }
        }
        if available {
            feeds.push(PriceFeed {
                kind: OracleKind::Pyth,
                price: obs.price.clone(),
                twap: obs.twap.clone(),
            });
        }
    }
    if let Some(obs) = switchboard_obs {
        if obs.price.available {
            feeds.push(PriceFeed {
                kind: OracleKind::Switchboard,
                price: obs.price.clone(),
                twap: obs.twap.clone(),
            });
        }
    }
    if let Some(obs) = scope_obs {
        if obs.price.available {
            feeds.push(PriceFeed {
                kind: OracleKind::Scope,
                price: obs.price.clone(),
                twap: obs.twap.clone(),
            });
        }
    }

    if feeds.is_empty() {
        return Err(RiskError::PriceNotValid);
    }

    let nonzero: Vec<PriceFeed> = feeds
        .into_iter()
        .filter(|feed| {
            feed.price.value != 0
                && !(twap_enabled && feed.twap.as_ref().map_or(false, |twap| twap.value == 0))
        })
        .collect();
    if nonzero.is_empty() {
        return Ok(None);
    }
    let selected = nonzero
        .into_iter()
        .reduce(|current, candidate| {
            if candidate.price.timestamp > current.price.timestamp {
                candidate
            } else {
                current
            }
        })
        .expect("nonzero feed");

    validate_selected_price(selected, reserve, clock)
}

fn validate_selected_price(
    feed: PriceFeed,
    reserve: &DecodedReserve,
    clock: &ChainClock,
) -> Result<Option<ValidatedPrice>, RiskError> {
    if feed.price.value == 0 {
        return Ok(None);
    }
    if feed.kind == OracleKind::Scope && feed.price.timestamp > clock.unix_timestamp {
        return Err(RiskError::PriceNotValid);
    }
    if feed.kind == OracleKind::Scope
        && let Some(twap) = &feed.twap
        && twap.timestamp > clock.unix_timestamp
    {
        return Err(RiskError::PriceNotValid);
    }
    if feed.kind == OracleKind::Switchboard && !switchboard_confidence_ok(&feed.price)? {
        return Ok(None);
    }
    let price_sf = price_to_fraction_sf(feed.price.value, feed.price.exponent)?;
    if price_sf == 0 {
        return Err(RiskError::PriceNotValid);
    }
    let twap_enabled = reserve.max_twap_divergence_bps > 0;
    let mut status = PriceStatusFlags::empty();
    status.insert(PriceStatusFlags::PRICE_LOADED);

    let age = clock.unix_timestamp.saturating_sub(feed.price.timestamp);
    if age <= reserve.max_age_price_seconds {
        status.insert(PriceStatusFlags::PRICE_AGE_CHECKED);
    }

    if twap_enabled {
        if let Some(twap) = &feed.twap {
            let twap_age = clock.unix_timestamp.saturating_sub(twap.timestamp);
            if twap_age <= reserve.max_age_twap_seconds {
                status.insert(PriceStatusFlags::TWAP_AGE_CHECKED);
            }
            if twap.value != 0 {
                let confidence_ok = if feed.kind == OracleKind::Switchboard {
                    switchboard_confidence_ok(twap)?
                } else {
                    true
                };
                if confidence_ok {
                    if let Ok(twap_sf) = price_to_fraction_sf(twap.value, twap.exponent) {
                        let abs_diff = price_sf.abs_diff(twap_sf);
                        let lhs = WideUint::from_u128(abs_diff)
                            .checked_mul(WideUint::from_u128(FULL_BPS))?;
                        let rhs = WideUint::from_u128(price_sf).checked_mul(
                            WideUint::from_u128(u128::from(reserve.max_twap_divergence_bps)),
                        )?;
                        // Vendor tolerance check is strict `<`: equality fails.
                        if lhs < rhs {
                            status.insert(PriceStatusFlags::TWAP_CHECKED);
                        }
                    }
                }
            }
        }
    } else {
        status.insert(PriceStatusFlags::TWAP_CHECKED);
        status.insert(PriceStatusFlags::TWAP_AGE_CHECKED);
    }

    let heuristic_ok = if reserve.price_heuristic_lower == 0 && reserve.price_heuristic_upper == 0 {
        true
    } else {
        let exponent = u32::try_from(reserve.price_heuristic_exp)
            .ok()
            .filter(|exp| *exp <= MAX_TEN_POW_EXPONENT);
        match exponent {
            Some(exp) => {
                let lower = if reserve.price_heuristic_lower > 0 {
                    Some(price_to_fraction_sf(
                        u128::from(reserve.price_heuristic_lower),
                        exp,
                    )?)
                } else {
                    None
                };
                let upper = if reserve.price_heuristic_upper > 0 {
                    Some(price_to_fraction_sf(
                        u128::from(reserve.price_heuristic_upper),
                        exp,
                    )?)
                } else {
                    None
                };
                let lower_ok = lower.map_or(true, |value| price_sf >= value);
                let upper_ok = upper.map_or(true, |value| price_sf <= value);
                lower_ok && upper_ok
            }
            None => false,
        }
    };
    if heuristic_ok {
        status.insert(PriceStatusFlags::HEURISTIC_CHECKED);
    }

    if !reserve.block_price_usage {
        status.insert(PriceStatusFlags::PRICE_USAGE_ALLOWED);
    }

    Ok(Some(ValidatedPrice {
        price_sf,
        timestamp: feed.price.timestamp,
        status,
    }))
}

// ---------------------------- reserve refresh ----------------------------

/// Reserve with its account address for obligation membership matching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PositionReserve {
    pub(crate) address: String,
    pub(crate) reserve: DecodedReserve,
}

fn validate_reserve_status(status: u8) -> Result<(), RiskError> {
    if status > RESERVE_STATUS_HIDDEN {
        return Err(RiskError::InvalidReserveStatus(status));
    }
    Ok(())
}

/// Vendor `ReserveLiquidity::compound_interest`.
fn compound_reserve_interest(
    reserve: &mut DecodedReserve,
    duration: AccrualDuration,
    market: &DecodedMarket,
) -> Result<(), RiskError> {
    let borrow_rate = current_borrow_rate_sf(reserve)?;
    let host_fixed_rate = bps_to_sf(u32::from(reserve.host_fixed_interest_rate_bps))?;
    let combined_rate = frac_add(borrow_rate, host_fixed_rate)?;
    let protocol_take_rate = percent_to_sf(u32::from(reserve.protocol_take_rate_pct))?;
    let referral_rate = bps_to_sf(u32::from(market.referral_fee_bps))?;

    let previous_cumulative = reserve.cumulative_borrow_rate_sf;
    let previous_debt = reserve.borrowed_amount_sf;
    let acc_protocol_fees = reserve.accumulated_protocol_fees_sf;

    let compounded_interest_rate = approximate_compounded_interest(combined_rate, duration)?;
    let compounded_fixed_rate = approximate_compounded_interest(host_fixed_rate, duration)?;

    let new_cumulative =
        multiply_cumulative_factor(&previous_cumulative, compounded_interest_rate)?;
    let new_debt = frac_mul_sf(previous_debt, compounded_interest_rate)?;

    let fixed_growth = frac_mul_sf(previous_debt, compounded_fixed_rate)?;
    let fixed_host_fee = frac_sub(fixed_growth, previous_debt)?;
    let after_borrow = frac_sub(new_debt, previous_debt)?;
    let net_new_variable_debt = frac_sub(after_borrow, fixed_host_fee)?;

    let variable_protocol_fee = frac_mul_sf(net_new_variable_debt, protocol_take_rate)?;
    let absolute_referral_rate = frac_mul_sf(protocol_take_rate, referral_rate)?;
    let max_referrers_fees = frac_mul_sf(net_new_variable_debt, absolute_referral_rate)?;

    let new_acc_protocol_fees = frac_add(acc_protocol_fees, fixed_host_fee)?;
    let new_acc_protocol_fees = frac_add(new_acc_protocol_fees, variable_protocol_fee)?;
    let new_acc_protocol_fees = frac_sub(new_acc_protocol_fees, max_referrers_fees)?;

    reserve.cumulative_borrow_rate_sf = new_cumulative;
    reserve.pending_referrer_fees_sf =
        checked_add_u128(reserve.pending_referrer_fees_sf, max_referrers_fees)?;
    reserve.accumulated_protocol_fees_sf = new_acc_protocol_fees;
    reserve.borrowed_amount_sf = new_debt;
    reserve.absolute_referral_rate_sf = absolute_referral_rate;
    Ok(())
}

/// Vendor `Reserve::distribute_rewards`.
fn distribute_rewards(
    reserve: &mut DecodedReserve,
    duration: AccrualDuration,
    max_apr_bps: u16,
) -> Result<u64, RiskError> {
    let elapsed_units = duration.elapsed_units;
    if elapsed_units == 0
        || max_apr_bps == 0
        || reserve.rewards_amount_per_accrual_unit == 0
        || reserve.rewards_amount_available == 0
        || reserve.collateral_mint_total_supply == 0
    {
        return Ok(0);
    }
    let raw_distribution = u128::from(reserve.rewards_amount_per_accrual_unit)
        .saturating_mul(u128::from(elapsed_units));
    let total_supply_u128 = total_supply_sf(reserve)? >> SCALE_EXPONENT;
    let apr_cap_numerator = total_supply_u128
        .saturating_mul(u128::from(max_apr_bps))
        .saturating_mul(u128::from(elapsed_units));
    let apr_cap_denominator = u128::from(FULL_BPS as u16) * u128::from(duration.units_per_year);
    let apr_cap = apr_cap_numerator / apr_cap_denominator;
    let to_distribute = raw_distribution
        .min(apr_cap)
        .min(u128::from(reserve.rewards_amount_available));
    let to_distribute = u64::try_from(to_distribute).map_err(|_| RiskError::Overflow)?;
    if to_distribute == 0 {
        return Ok(0);
    }
    reserve.rewards_amount_available = reserve
        .rewards_amount_available
        .checked_sub(to_distribute)
        .ok_or(RiskError::Overflow)?;
    reserve.total_available_amount = reserve
        .total_available_amount
        .checked_add(to_distribute)
        .ok_or(RiskError::Overflow)?;
    Ok(to_distribute)
}

fn update_limit_crossed_timestamps(
    reserve: &mut DecodedReserve,
    unix_timestamp: u64,
) -> Result<(), RiskError> {
    let total_supply = total_supply_sf(reserve)?;
    let deposit_limit = checked_mul_u64_scale(reserve.deposit_limit)?;
    if total_supply > deposit_limit {
        if reserve.deposit_limit_crossed_timestamp == 0 {
            reserve.deposit_limit_crossed_timestamp = unix_timestamp;
        }
    } else {
        reserve.deposit_limit_crossed_timestamp = 0;
    }
    let borrow_limit = checked_mul_u64_scale(reserve.borrow_limit)?;
    if reserve.borrowed_amount_sf > borrow_limit {
        if reserve.borrow_limit_crossed_timestamp == 0 {
            reserve.borrow_limit_crossed_timestamp = unix_timestamp;
        }
    } else {
        reserve.borrow_limit_crossed_timestamp = 0;
    }
    Ok(())
}

/// Vendor `refresh_reserve` after oracle price validation (or `None` when
/// no usable price exists or emergency mode is active).
pub(crate) fn refresh_reserve(
    address: &str,
    reserve: &DecodedReserve,
    market: &DecodedMarket,
    clock: &ChainClock,
    price: Option<&ValidatedPrice>,
) -> Result<PositionReserve, RiskError> {
    validate_reserve_status(reserve.status)?;
    if clock.slot < reserve.last_update_slot {
        return Err(RiskError::SlotRegression);
    }
    let timestamp_u32 =
        u32::try_from(clock.unix_timestamp).map_err(|_| RiskError::TimestampOutOfRange)?;
    let duration = accrual_duration(
        reserve.interest_rate_basis,
        reserve.last_update_slot,
        reserve.last_update_timestamp,
        clock,
    )?;
    let mut updated = reserve.clone();
    if !duration.is_zero() {
        compound_reserve_interest(&mut updated, duration, market)?;
    }
    distribute_rewards(&mut updated, duration, market.reserve_rewards_max_apr_bps)?;

    let new_price_status = if updated.emergency_mode {
        // Vendor resets freshness evidence and ignores incoming price while
        // keeping the last stored price value.
        updated.market_price_last_updated_ts = 0;
        Some(PriceStatusFlags::empty())
    } else if let Some(validated) = price {
        updated.market_price_sf = validated.price_sf;
        updated.market_price_last_updated_ts = validated.timestamp;
        Some(validated.status)
    } else if updated.last_update_slot == clock.slot {
        None
    } else {
        Some(PriceStatusFlags::empty())
    };

    updated.last_update_slot = clock.slot;
    updated.last_update_timestamp = timestamp_u32;
    updated.stale = false;
    if let Some(status) = new_price_status {
        updated.price_status = status.bits();
    }
    update_limit_crossed_timestamps(&mut updated, clock.unix_timestamp)?;
    Ok(PositionReserve {
        address: address.to_string(),
        reserve: updated,
    })
}

/// Resolve oracle observations, then refresh the reserve exactly like the
/// `refreshReserve` handler (emergency mode skips oracle validation).
pub(crate) fn refresh_reserve_with_oracles(
    address: &str,
    reserve: &DecodedReserve,
    market: &DecodedMarket,
    clock: &ChainClock,
    observations: &[OracleObservation],
) -> Result<PositionReserve, RiskError> {
    let price = if reserve.emergency_mode {
        None
    } else {
        resolve_reserve_price(reserve, clock, observations)?
    };
    refresh_reserve(address, reserve, market, clock, price.as_ref())
}

/// Validate the refreshed cumulative borrow factor against the pre-refresh
/// factor: scale must stay U68F60, factor must stay non-zero and must never
/// regress. Overflow is rejected by the underlying factor multiplication.
pub(crate) fn validate_refreshed_cumulative_factor(
    before: &ScaledFactor,
    after: &ScaledFactor,
) -> Result<(), RiskError> {
    if before.scale_exponent() != SCALE_EXPONENT || after.scale_exponent() != SCALE_EXPONENT {
        return Err(RiskError::FactorScaleMismatch);
    }
    if after.is_zero() {
        return Err(RiskError::ZeroFactor);
    }
    if after.value() < before.value() {
        return Err(RiskError::FactorRegression);
    }
    Ok(())
}

/// Resolve exactly one explicit current-round price for the strict refresh
/// entry. A missing/zero/emergency price is never allowed to fall back to old
/// reserve price fields or old full status flags; future timestamps and any
/// missing ALL_CHECKS bit are rejected before interest/refresh runs.
pub(crate) fn resolve_explicit_price(
    reserve: &DecodedReserve,
    clock: &ChainClock,
    observations: &[OracleObservation],
) -> Result<ValidatedPrice, RiskError> {
    if reserve.emergency_mode {
        return Err(RiskError::PriceNotValid);
    }
    let Some(validated) = resolve_reserve_price(reserve, clock, observations)? else {
        return Err(RiskError::PriceNotValid);
    };
    if validated.price_sf == 0 || validated.timestamp > clock.unix_timestamp {
        return Err(RiskError::PriceNotValid);
    }
    if !validated.status.contains(PriceStatusFlags::ALL_CHECKS) {
        return Err(RiskError::PriceNotValid);
    }
    Ok(validated)
}

/// Strict explicit-price reserve refresh: reuses `refresh_reserve` with one
/// already-resolved `ValidatedPrice` and verifies every postcondition before
/// the caller may refresh the obligation.
pub(crate) fn refresh_reserve_with_explicit_price(
    address: &str,
    reserve: &DecodedReserve,
    market: &DecodedMarket,
    clock: &ChainClock,
    price: &ValidatedPrice,
) -> Result<PositionReserve, RiskError> {
    if reserve.emergency_mode {
        return Err(RiskError::PriceNotValid);
    }
    if price.price_sf == 0
        || price.timestamp > clock.unix_timestamp
        || !price.status.contains(PriceStatusFlags::ALL_CHECKS)
    {
        return Err(RiskError::PriceNotValid);
    }
    let refreshed = refresh_reserve(address, reserve, market, clock, Some(price))?;
    let timestamp =
        u32::try_from(clock.unix_timestamp).map_err(|_| RiskError::TimestampOutOfRange)?;
    if refreshed.reserve.last_update_slot != clock.slot
        || refreshed.reserve.last_update_timestamp != timestamp
        || refreshed.reserve.stale
        || refreshed.reserve.market_price_sf != price.price_sf
        || refreshed.reserve.market_price_last_updated_ts != price.timestamp
        || PriceStatusFlags::from_bits_truncate(refreshed.reserve.price_status).bits()
            != PriceStatusFlags::ALL_CHECKS.bits()
    {
        return Err(RiskError::PriceNotValid);
    }
    validate_refreshed_cumulative_factor(
        &reserve.cumulative_borrow_rate_sf,
        &refreshed.reserve.cumulative_borrow_rate_sf,
    )?;
    Ok(refreshed)
}

/// Single private strict reserve entry: resolve one explicit current-round
/// price, pass that exact price into the existing refresh algorithm, and
/// return only after all postconditions are verified.
pub(crate) fn refresh_reserve_strict(
    address: &str,
    reserve: &DecodedReserve,
    market: &DecodedMarket,
    clock: &ChainClock,
    observations: &[OracleObservation],
) -> Result<PositionReserve, RiskError> {
    let price = resolve_explicit_price(reserve, clock, observations)?;
    refresh_reserve_with_explicit_price(address, reserve, market, clock, &price)
}

/// Verify refreshed obligation postconditions: B slot/timestamp, stale
/// cleared and every ALL_CHECKS price bit present.
pub(crate) fn validate_refreshed_obligation(
    obligation: &DecodedObligation,
    clock: &ChainClock,
) -> Result<(), RiskError> {
    let timestamp =
        u32::try_from(clock.unix_timestamp).map_err(|_| RiskError::TimestampOutOfRange)?;
    if obligation.stale {
        return Err(RiskError::ObligationStale);
    }
    if obligation.last_update_slot > clock.slot {
        return Err(RiskError::SlotRegression);
    }
    if obligation.last_update_slot != clock.slot
        || obligation.last_update_timestamp != timestamp
        || (obligation.price_status & PriceStatusFlags::ALL_CHECKS.bits())
            != PriceStatusFlags::ALL_CHECKS.bits()
    {
        return Err(RiskError::PriceNotValid);
    }
    Ok(())
}

// ---------------------------- obligation refresh / health ----------------------------

fn resolve_elevation_group(
    elevation_group_id: u8,
    market: &DecodedMarket,
) -> Result<Option<DecodedElevationGroup>, RiskError> {
    if elevation_group_id == ELEVATION_GROUP_NONE {
        return Ok(None);
    }
    if elevation_group_id > MAX_NUM_ELEVATION_GROUPS {
        return Err(RiskError::InvalidElevationGroup);
    }
    let group = market.elevation_groups[usize::from(elevation_group_id - 1)].clone();
    if group.id != elevation_group_id || group.liquidation_threshold_pct == 0 || group.ltv_pct == 0
    {
        return Err(RiskError::InvalidElevationGroup);
    }
    Ok(Some(group))
}

fn is_stale_reserve(
    reserve: &DecodedReserve,
    slot: u64,
    required: PriceStatusFlags,
) -> Result<bool, RiskError> {
    let elapsed = slot
        .checked_sub(reserve.last_update_slot)
        .ok_or(RiskError::SlotRegression)?;
    let status = PriceStatusFlags::from_bits_truncate(reserve.price_status);
    Ok(reserve.stale || elapsed >= STALE_AFTER_SLOTS_ELAPSED || !status.contains(required))
}

fn is_stale_obligation(
    obligation: &DecodedObligation,
    slot: u64,
    required: PriceStatusFlags,
) -> Result<bool, RiskError> {
    let elapsed = slot
        .checked_sub(obligation.last_update_slot)
        .ok_or(RiskError::SlotRegression)?;
    let status = PriceStatusFlags::from_bits_truncate(obligation.price_status);
    Ok(obligation.stale || elapsed >= STALE_AFTER_SLOTS_ELAPSED || !status.contains(required))
}

/// Vendor `Obligation::loan_to_value` style U68F60 division.
pub(crate) fn fixed_ratio_sf(numerator_sf: u128, denominator_sf: u128) -> Result<u128, RiskError> {
    if denominator_sf == 0 {
        return Err(RiskError::DivisionByZero);
    }
    frac_div_sf(numerator_sf, denominator_sf)
}

/// Exact vendor fixed ratio plus its raw numerator/denominator fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FixedRatio {
    pub(crate) numerator: u128,
    pub(crate) denominator: u128,
    pub(crate) bits: u128,
}

impl FixedRatio {
    pub(crate) fn as_fraction_string(&self) -> String {
        format!("{}/{}", self.numerator, self.denominator)
    }
}

/// Why a ratio is undefined instead of zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RatioUndefined {
    EmptyCollateral,
    NoDebt,
}

impl RatioUndefined {
    pub(crate) fn code(self) -> &'static str {
        match self {
            RatioUndefined::EmptyCollateral => "empty",
            RatioUndefined::NoDebt => "no_debt",
        }
    }
}

/// Full-position risk values: V, D0, D, A, U, LTV, raw LTV, health and
/// borrowable market value, all in vendor U68F60 raw bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HealthMetrics {
    pub(crate) deposited_value_sf: u128,
    pub(crate) borrowed_assets_market_value_sf: u128,
    pub(crate) borrow_factor_adjusted_debt_value_sf: u128,
    pub(crate) allowed_borrow_value_sf: u128,
    pub(crate) unhealthy_borrow_value_sf: u128,
    pub(crate) ltv: Option<FixedRatio>,
    pub(crate) ltv_undefined: Option<RatioUndefined>,
    pub(crate) raw_ltv: Option<FixedRatio>,
    pub(crate) raw_ltv_undefined: Option<RatioUndefined>,
    pub(crate) health: Option<FixedRatio>,
    pub(crate) health_undefined: Option<RatioUndefined>,
    pub(crate) borrowable_value_sf: u128,
}

/// Compute health metrics from already-refreshed raw values. Zero
/// denominators produce `None` with an explicit reason, never a fake zero.
pub(crate) fn health_metrics(
    deposited_value_sf: u128,
    borrowed_assets_market_value_sf: u128,
    borrow_factor_adjusted_debt_value_sf: u128,
    allowed_borrow_value_sf: u128,
    unhealthy_borrow_value_sf: u128,
) -> Result<HealthMetrics, RiskError> {
    let (ltv, ltv_undefined) = if deposited_value_sf == 0 {
        (None, Some(RatioUndefined::EmptyCollateral))
    } else {
        let bits = fixed_ratio_sf(borrow_factor_adjusted_debt_value_sf, deposited_value_sf)?;
        (
            Some(FixedRatio {
                numerator: borrow_factor_adjusted_debt_value_sf,
                denominator: deposited_value_sf,
                bits,
            }),
            None,
        )
    };
    let (raw_ltv, raw_ltv_undefined) = if deposited_value_sf == 0 {
        (None, Some(RatioUndefined::EmptyCollateral))
    } else {
        let bits = fixed_ratio_sf(borrowed_assets_market_value_sf, deposited_value_sf)?;
        (
            Some(FixedRatio {
                numerator: borrowed_assets_market_value_sf,
                denominator: deposited_value_sf,
                bits,
            }),
            None,
        )
    };
    let (health, health_undefined) = if borrow_factor_adjusted_debt_value_sf == 0 {
        (None, Some(RatioUndefined::NoDebt))
    } else {
        let bits = fixed_ratio_sf(
            unhealthy_borrow_value_sf,
            borrow_factor_adjusted_debt_value_sf,
        )?;
        (
            Some(FixedRatio {
                numerator: unhealthy_borrow_value_sf,
                denominator: borrow_factor_adjusted_debt_value_sf,
                bits,
            }),
            None,
        )
    };
    Ok(HealthMetrics {
        deposited_value_sf,
        borrowed_assets_market_value_sf,
        borrow_factor_adjusted_debt_value_sf,
        allowed_borrow_value_sf,
        unhealthy_borrow_value_sf,
        ltv,
        ltv_undefined,
        raw_ltv,
        raw_ltv_undefined,
        health,
        health_undefined,
        borrowable_value_sf: allowed_borrow_value_sf
            .saturating_sub(borrow_factor_adjusted_debt_value_sf),
    })
}

/// Health metrics from stored obligation fields (the "before" view).
pub(crate) fn health_for_obligation(
    obligation: &DecodedObligation,
) -> Result<HealthMetrics, RiskError> {
    health_metrics(
        obligation.deposited_value_sf,
        obligation.borrowed_assets_market_value_sf,
        obligation.borrow_factor_adjusted_debt_value_sf,
        obligation.allowed_borrow_value_sf,
        obligation.unhealthy_borrow_value_sf,
    )
}

fn find_reserve_index(reserves: &[PositionReserve], address: &str) -> Option<usize> {
    reserves.iter().position(|entry| entry.address == address)
}

fn borrow_factor_for_obligation(
    reserve: &DecodedReserve,
    obligation: &DecodedObligation,
) -> Result<u128, RiskError> {
    borrow_factor_sf(reserve, obligation.elevation_group != ELEVATION_GROUP_NONE)
}

fn accrue_referrer_fees_for_borrow(
    reserve: &mut DecodedReserve,
    market: &DecodedMarket,
    obligation: &DecodedObligation,
    clock: &ChainClock,
    duration: AccrualDuration,
    borrowed_amount_sf: u128,
    previous_borrowed_amount_sf: u128,
) -> Result<(), RiskError> {
    let absolute_referral_rate = reserve.absolute_referral_rate_sf;
    if absolute_referral_rate == 0 {
        return Ok(());
    }
    let fixed_rate = approximate_compounded_interest(
        bps_to_sf(u32::from(reserve.host_fixed_interest_rate_bps))?,
        duration,
    )?;
    let net_new_debt = frac_sub(borrowed_amount_sf, previous_borrowed_amount_sf)?;
    let fixed_growth = frac_mul_sf(previous_borrowed_amount_sf, fixed_rate)?;
    let net_new_fixed_debt = frac_sub(fixed_growth, previous_borrowed_amount_sf)?;
    let net_new_variable_debt = net_new_debt.saturating_sub(net_new_fixed_debt);
    let referrer_fee = frac_mul_sf(net_new_variable_debt, absolute_referral_rate)?;
    let capped = referrer_fee.min(reserve.pending_referrer_fees_sf);
    reserve.pending_referrer_fees_sf = frac_sub(reserve.pending_referrer_fees_sf, capped)?;
    if obligation.referrer != Pubkey::default().to_string() && market.referral_fee_bps > 0 {
        reserve.accumulated_referrer_fees_sf =
            checked_add_u128(reserve.accumulated_referrer_fees_sf, capped)?;
    } else {
        reserve.accumulated_protocol_fees_sf =
            checked_add_u128(reserve.accumulated_protocol_fees_sf, capped)?;
    }
    let _ = clock;
    Ok(())
}

fn default_borrow_order() -> DecodedBorrowOrder {
    DecodedBorrowOrder {
        debt_liquidity_mint: None,
        remaining_debt_amount: 0,
        filled_debt_destination: None,
        min_debt_term_seconds: 0,
        fillable_until_timestamp: 0,
        placed_at_timestamp: 0,
        last_updated_at_timestamp: 0,
        requested_debt_amount: 0,
        max_borrow_rate_bps: 0,
        active: false,
        enable_auto_rollover_on_filled_borrows: false,
    }
}

fn is_default_borrow_order(order: &DecodedBorrowOrder) -> bool {
    *order == default_borrow_order()
}

fn clear_expired_borrow_orders(obligation: &mut DecodedObligation, timestamp: u64) {
    for order in std::iter::once(&mut obligation.head_borrow_order)
        .chain(obligation.tail_borrow_orders.iter_mut())
    {
        if !is_default_borrow_order(order) && order.fillable_until_timestamp < timestamp {
            *order = default_borrow_order();
        }
    }
}

/// Result of refreshing a full position, carrying refreshed fields, limits
/// evidence and both before/after health views.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PositionRefresh {
    pub(crate) obligation: DecodedObligation,
    pub(crate) reserves: Vec<PositionReserve>,
    pub(crate) elevation_group: Option<DecodedElevationGroup>,
    pub(crate) health_before: HealthMetrics,
    pub(crate) health_after: HealthMetrics,
}

struct BorrowRefreshAccumulator {
    borrowed_assets_market_value_sf: u128,
    borrow_factor_adjusted_debt_value_sf: u128,
    prices_state: PriceStatusFlags,
    highest_borrow_factor_sf: u128,
    num_obsolete_borrow_reserves: u8,
    borrowed_amount_in_elevation_group: u64,
    num_borrow_reserves: u32,
}

struct DepositRefreshAccumulator {
    deposited_value_sf: u128,
    allowed_borrow_value_sf: u128,
    unhealthy_borrow_value_sf: u128,
    prices_state: PriceStatusFlags,
    lowest_deposit_liquidation_ltv: u8,
    lowest_deposit_max_ltv_pct: u8,
    num_obsolete_deposit_reserves: u8,
    borrowing_disabled: bool,
}

/// Vendor `refresh_obligation` over T11a decoded private fields.
pub(crate) fn refresh_obligation(
    original: &DecodedObligation,
    market: &DecodedMarket,
    clock: &ChainClock,
    reserves: &[PositionReserve],
) -> Result<PositionRefresh, RiskError> {
    let health_before = health_for_obligation(original)?;
    let elevation_group = resolve_elevation_group(original.elevation_group, market)?;
    let mut obligation = original.clone();
    let mut refreshed_reserves = reserves.to_vec();

    // Duplicate active entries would double-subtract vendor trackers.
    for (index, deposit) in obligation.deposits.iter().enumerate() {
        if obligation.deposits[..index]
            .iter()
            .any(|earlier| earlier.reserve == deposit.reserve)
        {
            return Err(RiskError::InvalidAccountInput);
        }
    }
    for (index, borrow) in obligation.borrows.iter().enumerate() {
        if obligation.borrows[..index]
            .iter()
            .any(|earlier| earlier.reserve == borrow.reserve)
        {
            return Err(RiskError::InvalidAccountInput);
        }
    }

    let mut borrow_acc = BorrowRefreshAccumulator {
        borrowed_assets_market_value_sf: 0,
        borrow_factor_adjusted_debt_value_sf: 0,
        prices_state: PriceStatusFlags::ALL_CHECKS,
        highest_borrow_factor_sf: SCALE_SF,
        num_obsolete_borrow_reserves: 0,
        borrowed_amount_in_elevation_group: 0,
        num_borrow_reserves: 0,
    };

    let timestamp = u64::try_from(clock.unix_timestamp).map_err(|_| RiskError::Overflow)?;
    let obligation_last_slot = obligation.last_update_slot;
    let obligation_last_timestamp = obligation.last_update_timestamp;

    for index in 0..obligation.borrows.len() {
        let borrow = obligation.borrows[index].clone();
        let reserve_index = find_reserve_index(&refreshed_reserves, &borrow.reserve)
            .ok_or(RiskError::InvalidAccountInput)?;
        {
            let reserve = &refreshed_reserves[reserve_index].reserve;
            if reserve.last_update_slot > clock.slot {
                return Err(RiskError::SlotRegression);
            }
            if is_stale_reserve(reserve, clock.slot, PriceStatusFlags::NONE)? {
                return Err(RiskError::ReserveStale);
            }
            validate_reserve_status(reserve.status)?;
        }

        let duration = accrual_duration(
            refreshed_reserves[reserve_index]
                .reserve
                .interest_rate_basis,
            obligation_last_slot,
            obligation_last_timestamp,
            clock,
        )?;

        let previous_borrowed_sf = borrow.borrowed_amount_sf;
        let old_factor = borrow.cumulative_borrow_rate_sf;
        let new_factor = refreshed_reserves[reserve_index]
            .reserve
            .cumulative_borrow_rate_sf;
        let accrued_borrowed_sf =
            accrue_borrow_debt_sf(previous_borrowed_sf, &old_factor, &new_factor)?;
        let updated_factor = match new_factor.value().cmp(&old_factor.value()) {
            Ordering::Greater => new_factor,
            _ => old_factor,
        };
        let borrowed_amount_u64 = sf_to_ceil_u64(accrued_borrowed_sf)?;

        borrow_acc.num_borrow_reserves = borrow_acc
            .num_borrow_reserves
            .checked_add(1)
            .ok_or(RiskError::Overflow)?;
        borrow_acc.borrowed_amount_in_elevation_group = borrow_acc
            .borrowed_amount_in_elevation_group
            .checked_add(borrowed_amount_u64)
            .ok_or(RiskError::Overflow)?;

        if let Some(group) = &elevation_group {
            let reserve = &refreshed_reserves[reserve_index].reserve;
            if !reserve.elevation_groups.contains(&group.id) {
                return Err(RiskError::InconsistentElevationGroup);
            }
            if group.debt_reserve.as_deref() != Some(borrow.reserve.as_str()) {
                return Err(RiskError::ElevationGroupHasAnotherDebtReserve);
            }
        } else {
            let reserve = &mut refreshed_reserves[reserve_index].reserve;
            let updated_outside = reserve
                .borrowed_amount_outside_elevation_group
                .saturating_sub(borrow.borrowed_amount_outside_elevation_groups);
            let updated_outside = updated_outside
                .checked_add(borrowed_amount_u64)
                .ok_or(RiskError::Overflow)?;
            reserve.borrowed_amount_outside_elevation_group = updated_outside;
        }

        {
            let reserve = &mut refreshed_reserves[reserve_index].reserve;
            if reserve.status == RESERVE_STATUS_OBSOLETE {
                borrow_acc.num_obsolete_borrow_reserves = borrow_acc
                    .num_obsolete_borrow_reserves
                    .checked_add(1)
                    .ok_or(RiskError::Overflow)?;
            }
            accrue_referrer_fees_for_borrow(
                reserve,
                market,
                original,
                clock,
                duration,
                accrued_borrowed_sf,
                previous_borrowed_sf,
            )?;
        }

        let updated_borrow = &mut obligation.borrows[index];
        updated_borrow.borrowed_amount_sf = accrued_borrowed_sf;
        updated_borrow.cumulative_borrow_rate_sf = updated_factor;
        if elevation_group.is_none() {
            updated_borrow.borrowed_amount_outside_elevation_groups = borrowed_amount_u64;
        }

        let (market_value_sf, borrow_factor_sf_value, adjusted_value_sf, adjusted_market_value_sf) = {
            let reserve = &refreshed_reserves[reserve_index].reserve;
            let market_value = liquidity_fraction_to_market_value_sf(
                accrued_borrowed_sf,
                reserve.market_price_sf,
                reserve.mint_decimals,
            )?;
            let factor = borrow_factor_sf(reserve, elevation_group.is_some())?;
            let adjusted = frac_mul_sf(market_value, factor)?;
            (market_value, factor, adjusted, market_value)
        };
        {
            let borrow = &mut obligation.borrows[index];
            borrow.market_value_sf = adjusted_market_value_sf;
            borrow.borrow_factor_adjusted_market_value_sf = adjusted_value_sf;
        }
        borrow_acc.borrowed_assets_market_value_sf =
            frac_add(borrow_acc.borrowed_assets_market_value_sf, market_value_sf)?;
        let min_skip_bf = checked_mul_u64_scale(market.min_value_skip_liquidation_bf_checks)?;
        if market_value_sf > min_skip_bf {
            borrow_acc.highest_borrow_factor_sf = borrow_acc
                .highest_borrow_factor_sf
                .max(borrow_factor_sf_value);
        }
        borrow_acc.borrow_factor_adjusted_debt_value_sf = frac_add(
            borrow_acc.borrow_factor_adjusted_debt_value_sf,
            adjusted_value_sf,
        )?;

        let reserve = &refreshed_reserves[reserve_index].reserve;
        if obligation.borrows[index].borrowed_amount_at_expiration == 0
            && reserve.debt_maturity_timestamp != 0
            && timestamp >= reserve.debt_maturity_timestamp
        {
            obligation.borrows[index].borrowed_amount_at_expiration =
                sf_to_ceil_u64(accrued_borrowed_sf)?;
        }
        obligation.has_debt = 1;
        borrow_acc.prices_state &= PriceStatusFlags::from_bits_truncate(reserve.price_status);
    }

    if elevation_group.is_some() && borrow_acc.num_borrow_reserves > 1 {
        return Err(RiskError::InconsistentElevationGroup);
    }
    let borrowed_amount_in_elevation_group = if elevation_group.is_some() {
        Some(borrow_acc.borrowed_amount_in_elevation_group)
    } else {
        None
    };

    let mut deposit_acc = DepositRefreshAccumulator {
        deposited_value_sf: 0,
        allowed_borrow_value_sf: 0,
        unhealthy_borrow_value_sf: 0,
        prices_state: PriceStatusFlags::ALL_CHECKS,
        lowest_deposit_liquidation_ltv: u8::MAX,
        lowest_deposit_max_ltv_pct: u8::MAX,
        num_obsolete_deposit_reserves: 0,
        borrowing_disabled: false,
    };

    for index in 0..obligation.deposits.len() {
        let deposit = obligation.deposits[index].clone();
        let reserve_index = find_reserve_index(&refreshed_reserves, &deposit.reserve)
            .ok_or(RiskError::InvalidAccountInput)?;
        {
            let reserve = &refreshed_reserves[reserve_index].reserve;
            if reserve.last_update_slot > clock.slot {
                return Err(RiskError::SlotRegression);
            }
            if is_stale_reserve(reserve, clock.slot, PriceStatusFlags::NONE)? {
                return Err(RiskError::ReserveStale);
            }
            validate_reserve_status(reserve.status)?;
        }

        if elevation_group.is_none()
            && refreshed_reserves[reserve_index]
                .reserve
                .disable_usage_as_coll_outside_emode
        {
            deposit_acc.borrowing_disabled = true;
        }
        if refreshed_reserves[reserve_index].reserve.status == RESERVE_STATUS_OBSOLETE {
            deposit_acc.num_obsolete_deposit_reserves = deposit_acc
                .num_obsolete_deposit_reserves
                .checked_add(1)
                .ok_or(RiskError::Overflow)?;
        }

        if let (Some(group), Some(debt_amount)) =
            (&elevation_group, borrowed_amount_in_elevation_group)
        {
            let group_index = usize::from(group.id - 1);
            let reserve = &mut refreshed_reserves[reserve_index].reserve;
            if !reserve.elevation_groups.contains(&group.id) {
                return Err(RiskError::InconsistentElevationGroup);
            }
            if group.debt_reserve.as_deref() == Some(deposit.reserve.as_str()) {
                return Err(RiskError::ElevationGroupDebtReserveAsCollateral);
            }
            let tracker = reserve.borrowed_amounts_against_this_reserve_in_elevation_groups
                [group_index]
                .saturating_sub(deposit.borrowed_amount_against_this_collateral_in_elevation_group);
            let tracker = tracker
                .checked_add(debt_amount)
                .ok_or(RiskError::Overflow)?;
            reserve.borrowed_amounts_against_this_reserve_in_elevation_groups[group_index] =
                tracker;
        }

        let (market_value_sf, ltv_pct, liquidation_threshold_pct) = {
            let reserve = &refreshed_reserves[reserve_index].reserve;
            let liquidity_sf =
                collateral_to_liquidity_fraction_sf(reserve, deposit.deposited_certificate_atoms)?;
            let market_value = liquidity_fraction_to_market_value_sf(
                liquidity_sf,
                reserve.market_price_sf,
                reserve.mint_decimals,
            )?;
            let (ltv_pct, liquidation_threshold_pct) = if let Some(group) = &elevation_group {
                (group.ltv_pct, group.liquidation_threshold_pct)
            } else {
                (reserve.loan_to_value_pct, reserve.liquidation_threshold_pct)
            };
            (market_value, ltv_pct, liquidation_threshold_pct)
        };
        obligation.deposits[index].market_value_sf = market_value_sf;
        if let (Some(group), Some(debt_amount)) =
            (&elevation_group, borrowed_amount_in_elevation_group)
        {
            let _ = group;
            obligation.deposits[index].borrowed_amount_against_this_collateral_in_elevation_group =
                debt_amount;
        }
        let min_skip_ltv = checked_mul_u64_scale(market.min_value_skip_liquidation_ltv_checks)?;
        if market_value_sf > min_skip_ltv && liquidation_threshold_pct > 0 {
            deposit_acc.lowest_deposit_liquidation_ltv = deposit_acc
                .lowest_deposit_liquidation_ltv
                .min(liquidation_threshold_pct);
        }
        deposit_acc.lowest_deposit_max_ltv_pct =
            deposit_acc.lowest_deposit_max_ltv_pct.min(ltv_pct);
        deposit_acc.deposited_value_sf = frac_add(deposit_acc.deposited_value_sf, market_value_sf)?;
        let allowed = frac_mul_sf(market_value_sf, percent_to_sf(u32::from(ltv_pct))?)?;
        deposit_acc.allowed_borrow_value_sf =
            frac_add(deposit_acc.allowed_borrow_value_sf, allowed)?;
        let unhealthy = frac_mul_sf(
            market_value_sf,
            percent_to_sf(u32::from(liquidation_threshold_pct))?,
        )?;
        deposit_acc.unhealthy_borrow_value_sf =
            frac_add(deposit_acc.unhealthy_borrow_value_sf, unhealthy)?;
        deposit_acc.prices_state &= PriceStatusFlags::from_bits_truncate(
            refreshed_reserves[reserve_index].reserve.price_status,
        );
    }

    let global_allowed = checked_mul_u64_scale(market.global_allowed_borrow_value)?;
    obligation.borrowed_assets_market_value_sf = borrow_acc.borrowed_assets_market_value_sf;
    obligation.deposited_value_sf = deposit_acc.deposited_value_sf;
    obligation.borrow_factor_adjusted_debt_value_sf =
        borrow_acc.borrow_factor_adjusted_debt_value_sf;
    obligation.allowed_borrow_value_sf = deposit_acc.allowed_borrow_value_sf.min(global_allowed);
    obligation.unhealthy_borrow_value_sf = deposit_acc.unhealthy_borrow_value_sf;
    obligation.lowest_reserve_deposit_liquidation_ltv =
        u64::from(deposit_acc.lowest_deposit_liquidation_ltv);
    obligation.lowest_reserve_deposit_max_ltv_pct = deposit_acc.lowest_deposit_max_ltv_pct;
    obligation.num_obsolete_borrow_reserves = borrow_acc.num_obsolete_borrow_reserves;
    obligation.num_obsolete_deposit_reserves = deposit_acc.num_obsolete_deposit_reserves;
    obligation.borrowing_disabled = deposit_acc.borrowing_disabled;
    obligation.highest_borrow_factor_pct =
        sf_to_percent_rounded(borrow_acc.highest_borrow_factor_sf)?;

    clear_expired_borrow_orders(&mut obligation, timestamp);
    let prices_state = deposit_acc
        .prices_state
        .intersection(borrow_acc.prices_state);
    obligation.last_update_slot = clock.slot;
    obligation.last_update_timestamp =
        u32::try_from(clock.unix_timestamp).map_err(|_| RiskError::TimestampOutOfRange)?;
    obligation.stale = false;
    obligation.price_status = prices_state.bits();

    let health_after = health_for_obligation(&obligation)?;
    Ok(PositionRefresh {
        obligation,
        reserves: refreshed_reserves,
        elevation_group,
        health_before,
        health_after,
    })
}

/// Vendor `check_elevation_group_borrow_limit_constraints` plus the max
/// collateral reserve count enforcement.
pub(crate) fn check_elevation_group_limits(
    obligation: &DecodedObligation,
    market: &DecodedMarket,
    reserves: &[PositionReserve],
) -> Result<(), RiskError> {
    let elevation_group = resolve_elevation_group(obligation.elevation_group, market)?;
    for borrow in &obligation.borrows {
        let reserve_index =
            find_reserve_index(reserves, &borrow.reserve).ok_or(RiskError::InvalidAccountInput)?;
        let reserve = &reserves[reserve_index].reserve;
        if let Some(group) = &elevation_group {
            if !reserve.elevation_groups.contains(&group.id) {
                return Err(RiskError::InconsistentElevationGroup);
            }
            if group.debt_reserve.as_deref() != Some(borrow.reserve.as_str()) {
                return Err(RiskError::ElevationGroupHasAnotherDebtReserve);
            }
        } else if reserve.borrowed_amount_outside_elevation_group
            > reserve.borrow_limit_outside_elevation_group
        {
            return Err(RiskError::ElevationGroupBorrowLimitExceeded);
        }
    }
    for deposit in &obligation.deposits {
        let reserve_index =
            find_reserve_index(reserves, &deposit.reserve).ok_or(RiskError::InvalidAccountInput)?;
        let reserve = &reserves[reserve_index].reserve;
        if let Some(group) = &elevation_group {
            let group_index = usize::from(group.id - 1);
            if !reserve.elevation_groups.contains(&group.id) {
                return Err(RiskError::InconsistentElevationGroup);
            }
            if group.debt_reserve.as_deref() == Some(deposit.reserve.as_str()) {
                return Err(RiskError::ElevationGroupDebtReserveAsCollateral);
            }
            if reserve.borrow_limit_against_this_collateral_in_elevation_group[group_index]
                < reserve.borrowed_amounts_against_this_reserve_in_elevation_groups[group_index]
            {
                return Err(RiskError::ElevationGroupBorrowLimitExceeded);
            }
        }
    }
    if !obligation.borrows.is_empty() {
        check_non_elevation_group_borrowing_enabled(obligation)?;
    }
    if let Some(group) = &elevation_group {
        if usize::from(group.max_reserves_as_collateral) < obligation.deposits.len() {
            return Err(RiskError::ObligationCollateralExceedsElevationGroupLimit);
        }
    }
    Ok(())
}

/// Vendor `check_non_elevation_group_borrowing_enabled`.
pub(crate) fn check_non_elevation_group_borrowing_enabled(
    obligation: &DecodedObligation,
) -> Result<(), RiskError> {
    if obligation.elevation_group == ELEVATION_GROUP_NONE && obligation.borrowing_disabled {
        return Err(RiskError::BorrowingDisabledOutsideElevationGroup);
    }
    Ok(())
}

/// Vendor `check_obligation_fully_refreshed_and_not_null`.
pub(crate) fn check_obligation_fully_refreshed_and_not_null(
    obligation: &DecodedObligation,
    slot: u64,
) -> Result<(), RiskError> {
    if is_stale_obligation(obligation, slot, PriceStatusFlags::ALL_CHECKS)? {
        return Err(RiskError::ObligationStale);
    }
    if obligation.deposits.is_empty() {
        return Err(RiskError::ObligationDepositsEmpty);
    }
    if obligation.deposited_value_sf == 0 {
        return Err(RiskError::ObligationDepositsZero);
    }
    Ok(())
}

/// Vendor `check_borrow_possible`.
pub(crate) fn check_borrow_possible(
    market: &DecodedMarket,
    reserve: &DecodedReserve,
    obligation: &DecodedObligation,
    clock: &ChainClock,
) -> Result<(), RiskError> {
    if market.borrow_disabled {
        return Err(RiskError::BorrowingDisabled);
    }
    if is_stale_reserve(reserve, clock.slot, PriceStatusFlags::ALL_CHECKS)? {
        return Err(RiskError::ReserveStale);
    }
    if reserve.debt_maturity_timestamp != 0
        && clock.unix_timestamp >= reserve.debt_maturity_timestamp
    {
        return Err(RiskError::ReserveDebtMaturityReached);
    }
    if obligation.autodeleverage_margin_call_started_timestamp != 0 {
        return Err(RiskError::ObligationMarkedForDeleveraging);
    }
    if obligation.num_obsolete_borrow_reserves > 0 || obligation.num_obsolete_deposit_reserves > 0 {
        return Err(RiskError::ObligationInObsoleteReserve);
    }
    check_obligation_fully_refreshed_and_not_null(obligation, clock.slot)?;
    if obligation.elevation_group != ELEVATION_GROUP_NONE
        && !reserve
            .elevation_groups
            .contains(&obligation.elevation_group)
    {
        return Err(RiskError::InconsistentElevationGroup);
    }
    if let Some(group) = resolve_elevation_group(obligation.elevation_group, market)? {
        if !group.allow_new_loans {
            return Err(RiskError::ElevationGroupNewLoansDisabled);
        }
    }
    check_non_elevation_group_borrowing_enabled(obligation)?;
    Ok(())
}

/// Vendor `remaining_borrow_value`.
pub(crate) fn remaining_borrow_value_sf(obligation: &DecodedObligation) -> u128 {
    obligation
        .allowed_borrow_value_sf
        .saturating_sub(obligation.borrow_factor_adjusted_debt_value_sf)
}

/// Vendor `check_below_obligation_allowed_borrow_value`: equality passes.
pub(crate) fn check_below_obligation_allowed_borrow_value(
    obligation: &DecodedObligation,
    reserve: &DecodedReserve,
    borrowed_increase_fraction_sf: u128,
) -> Result<(), RiskError> {
    let borrowed_value_sf = liquidity_fraction_to_market_value_sf(
        borrowed_increase_fraction_sf,
        reserve.market_price_sf,
        reserve.mint_decimals,
    )?;
    let factor = borrow_factor_for_obligation(reserve, obligation)?;
    let bf_adjusted = frac_mul_sf(borrowed_value_sf, factor)?;
    if remaining_borrow_value_sf(obligation) < bf_adjusted {
        return Err(RiskError::BorrowTooLarge);
    }
    Ok(())
}

/// Reserve limits/caps view for a refreshed reserve at an explicit timestamp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReserveLimits {
    pub(crate) total_supply_sf: u128,
    pub(crate) total_borrow_sf: u128,
    pub(crate) utilization_rate_sf: u128,
    pub(crate) current_borrow_rate_sf: u128,
    pub(crate) remaining_borrow_capacity_sf: u128,
    pub(crate) freely_available_liquidity_atoms: u64,
    pub(crate) queued_liquidity_atoms: u64,
    pub(crate) deposit_limit_crossed: bool,
    pub(crate) borrow_limit_crossed: bool,
    pub(crate) deposit_withdrawal_cap_remaining_atoms: u64,
    pub(crate) debt_withdrawal_cap_remaining_atoms: u64,
    pub(crate) borrowable_outside_group_atoms: Result<u64, RiskError>,
}

pub(crate) fn reserve_limits(
    reserve: &DecodedReserve,
    timestamp: u64,
) -> Result<ReserveLimits, RiskError> {
    validate_reserve_status(reserve.status)?;
    let total_supply = total_supply_sf(reserve)?;
    let utilization = utilization_rate_sf(reserve)?;
    let borrow_rate = get_borrow_rate_sf(&reserve.borrow_rate_curve, utilization)?;
    let deposit_limit = checked_mul_u64_scale(reserve.deposit_limit)?;
    let borrow_limit = checked_mul_u64_scale(reserve.borrow_limit)?;
    Ok(ReserveLimits {
        total_supply_sf: total_supply,
        total_borrow_sf: reserve.borrowed_amount_sf,
        utilization_rate_sf: utilization,
        current_borrow_rate_sf: borrow_rate,
        remaining_borrow_capacity_sf: remaining_borrow_capacity_sf(reserve)?,
        freely_available_liquidity_atoms: freely_available_liquidity_amount(reserve)?,
        queued_liquidity_atoms: queued_liquidity_amount(reserve)?,
        deposit_limit_crossed: total_supply > deposit_limit,
        borrow_limit_crossed: reserve.borrowed_amount_sf > borrow_limit,
        deposit_withdrawal_cap_remaining_atoms: remaining_withdrawal_caps_amount(
            &reserve.deposit_withdrawal_cap,
            timestamp,
        ),
        debt_withdrawal_cap_remaining_atoms: remaining_withdrawal_caps_amount(
            &reserve.debt_withdrawal_cap,
            timestamp,
        ),
        borrowable_outside_group_atoms: borrowable_liquidity_amount_outside_elevation_group(
            reserve, timestamp,
        ),
    })
}

// ---------------------------- post-operation health rules ----------------------------

fn fixed_ratio(numerator_sf: u128, denominator_sf: u128) -> Result<FixedRatio, RiskError> {
    let bits = fixed_ratio_sf(numerator_sf, denominator_sf)?;
    Ok(FixedRatio {
        numerator: numerator_sf,
        denominator: denominator_sf,
        bits,
    })
}

/// Vendor `post_borrow_obligation_invariants` health comparisons using raw
/// fixed-point values: `new_ltv > unhealthy` rejects (equality passes),
/// `no_bf_debt >= deposited` rejects (equality fails).
pub(crate) fn check_post_borrow_invariants(
    new_total_bf_debt_sf: u128,
    new_total_no_bf_debt_sf: u128,
    deposited_value_sf: u128,
    unhealthy_borrow_value_sf: u128,
    new_liquidity_asset_mv_sf: u128,
    min_net_value_sf: u128,
) -> Result<(), RiskError> {
    if new_liquidity_asset_mv_sf == 0 || new_liquidity_asset_mv_sf < min_net_value_sf {
        return Err(RiskError::NetValueRemainingTooSmall);
    }
    if deposited_value_sf == 0 {
        return Err(RiskError::ObligationDepositsZero);
    }
    let new_ltv = fixed_ratio(new_total_bf_debt_sf, deposited_value_sf)?;
    let unhealthy_ltv = fixed_ratio(unhealthy_borrow_value_sf, deposited_value_sf)?;
    if new_ltv.bits > unhealthy_ltv.bits {
        return Err(RiskError::WorseLtvThanUnhealthyLtv);
    }
    if new_total_no_bf_debt_sf >= deposited_value_sf {
        return Err(RiskError::LiabilitiesBiggerThanAssets);
    }
    Ok(())
}

/// Vendor `post_withdraw_obligation_invariants`: `new_ltv >= unhealthy`
/// rejects when new LTV is nonzero, and liabilities `>=` assets rejects.
pub(crate) fn check_post_withdraw_invariants(
    new_total_deposited_sf: u128,
    new_unhealthy_borrow_value_sf: u128,
    new_total_no_bf_debt_sf: u128,
    new_total_bf_debt_sf: u128,
) -> Result<(), RiskError> {
    if new_total_deposited_sf == 0 && new_total_bf_debt_sf > 0 {
        return Err(RiskError::LiabilitiesBiggerThanAssets);
    }
    if new_total_deposited_sf != 0 {
        if new_total_no_bf_debt_sf >= new_total_deposited_sf {
            return Err(RiskError::LiabilitiesBiggerThanAssets);
        }
        let new_ltv = fixed_ratio(new_total_bf_debt_sf, new_total_deposited_sf)?;
        let new_unhealthy_ltv = fixed_ratio(new_unhealthy_borrow_value_sf, new_total_deposited_sf)?;
        if new_ltv.bits >= new_unhealthy_ltv.bits && new_ltv.bits != 0 {
            return Err(RiskError::WorseLtvThanUnhealthyLtv);
        }
    }
    Ok(())
}

/// Vendor `post_repay_obligation_invariants`: `new_ltv > previous_ltv`
/// rejects (equality passes).
pub(crate) fn check_post_repay_invariants(
    previous_total_bf_debt_sf: u128,
    new_total_bf_debt_sf: u128,
    total_deposited_sf: u128,
    remaining_borrow_borrowed_amount_sf: u128,
    new_liquidity_asset_mv_sf: u128,
    min_net_value_sf: u128,
) -> Result<(), RiskError> {
    if remaining_borrow_borrowed_amount_sf > 0
        && (new_liquidity_asset_mv_sf == 0 || new_liquidity_asset_mv_sf < min_net_value_sf)
    {
        return Err(RiskError::NetValueRemainingTooSmall);
    }
    if total_deposited_sf > 0 {
        let new_ltv = fixed_ratio(new_total_bf_debt_sf, total_deposited_sf)?;
        let old_ltv = fixed_ratio(previous_total_bf_debt_sf, total_deposited_sf)?;
        if new_ltv.bits > old_ltv.bits {
            return Err(RiskError::WorseLtvBlocked);
        }
    }
    Ok(())
}

/// Vendor `post_deposit_obligation_invariants`: `new_ltv > old_ltv` rejects
/// (equality passes) when the obligation previously had deposits.
pub(crate) fn check_post_deposit_invariants(
    old_total_bf_debt_sf: u128,
    old_deposited_value_sf: u128,
    new_total_deposited_sf: u128,
    new_collateral_asset_mv_sf: u128,
    min_net_value_sf: u128,
) -> Result<(), RiskError> {
    if new_collateral_asset_mv_sf > 0 && new_collateral_asset_mv_sf < min_net_value_sf {
        return Err(RiskError::NetValueRemainingTooSmall);
    }
    if old_deposited_value_sf != 0 {
        let new_ltv = fixed_ratio(old_total_bf_debt_sf, new_total_deposited_sf)?;
        let old_ltv = fixed_ratio(old_total_bf_debt_sf, old_deposited_value_sf)?;
        if new_ltv.bits > old_ltv.bits {
            return Err(RiskError::WorseLtvBlocked);
        }
    }
    Ok(())
}
