//! Checked fixed-point arithmetic for KLend token amounts.
//!
//! All scaled fractions use a 60-bit fractional scale (`S = 2^60`). Products
//! are computed with a checked wide unsigned integer; no floating point value
//! participates in any numeric path.

use std::cmp::Ordering;
use std::fmt;

use kamino_agent_data::shapes::ExactDecimal;

/// Fractional bits used by KLend scaled fractions.
pub(crate) const SCALE_EXPONENT: u8 = 60;
/// `1.0` in scaled-fraction representation (`2^60`).
pub(crate) const SCALE_SF: u128 = 1u128 << SCALE_EXPONENT;

/// Checked arithmetic failures surfaced as explicit gaps by the reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FixedPointError {
    /// A division by an invalid zero denominator or zero supply.
    DivisionByZero,
    /// Subtraction would go below zero.
    Underflow,
    /// The result does not fit in the target integer width.
    Overflow,
    /// A nonzero position referenced zero collateral supply.
    NonZeroWithoutSupply,
    /// The obligation's former cumulative borrow factor was zero.
    ZeroFactor,
    /// The reserve factor is smaller than the obligation's recorded factor.
    FactorRegression,
    /// The two factors do not share the same fixed-point scale.
    BasisMismatch,
}

impl fmt::Display for FixedPointError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            FixedPointError::DivisionByZero => "division by zero",
            FixedPointError::Underflow => "fixed-point subtraction underflow",
            FixedPointError::Overflow => "fixed-point arithmetic overflow",
            FixedPointError::NonZeroWithoutSupply => "nonzero position with zero collateral supply",
            FixedPointError::ZeroFactor => "obligation cumulative borrow factor is zero",
            FixedPointError::FactorRegression => "cumulative borrow factor regressed",
            FixedPointError::BasisMismatch => "cumulative factor scales differ",
        })
    }
}

impl std::error::Error for FixedPointError {}

/// Checked unsigned wide integer (512 bits, little-endian limbs).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) struct WideUint {
    limbs: [u64; 8],
}

impl fmt::Debug for WideUint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "WideUint(0x")?;
        for limb in self.limbs.iter().rev() {
            write!(f, "{limb:016x}")?;
        }
        write!(f, ")")
    }
}

impl PartialOrd for WideUint {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for WideUint {
    fn cmp(&self, other: &Self) -> Ordering {
        for i in (0..self.limbs.len()).rev() {
            match self.limbs[i].cmp(&other.limbs[i]) {
                Ordering::Equal => continue,
                ordering => return ordering,
            }
        }
        Ordering::Equal
    }
}

impl WideUint {
    pub(crate) const fn zero() -> Self {
        Self { limbs: [0; 8] }
    }

    pub(crate) fn from_u64(value: u64) -> Self {
        let mut limbs = [0u64; 8];
        limbs[0] = value;
        Self { limbs }
    }

    pub(crate) fn from_u128(value: u128) -> Self {
        let mut limbs = [0u64; 8];
        limbs[0] = value as u64;
        limbs[1] = (value >> 64) as u64;
        Self { limbs }
    }

    /// Build from the four little-endian limbs of an on-chain 256-bit value.
    pub(crate) fn from_limbs_256(limbs: [u64; 4]) -> Self {
        let mut wide = [0u64; 8];
        wide[..4].copy_from_slice(&limbs);
        Self { limbs: wide }
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.limbs.iter().all(|&limb| limb == 0)
    }

    pub(crate) fn to_u128(self) -> Option<u128> {
        if self.limbs[2..].iter().any(|&limb| limb != 0) {
            return None;
        }
        Some(u128::from(self.limbs[0]) | (u128::from(self.limbs[1]) << 64))
    }

    pub(crate) fn checked_add(self, rhs: Self) -> Result<Self, FixedPointError> {
        let mut limbs = [0u64; 8];
        let mut carry = 0u128;
        for i in 0..8 {
            let sum = u128::from(self.limbs[i]) + u128::from(rhs.limbs[i]) + carry;
            limbs[i] = sum as u64;
            carry = sum >> 64;
        }
        if carry != 0 {
            return Err(FixedPointError::Overflow);
        }
        Ok(Self { limbs })
    }

    pub(crate) fn checked_sub(self, rhs: Self) -> Result<Self, FixedPointError> {
        if self < rhs {
            return Err(FixedPointError::Underflow);
        }
        let mut limbs = [0u64; 8];
        let mut borrow = 0u64;
        for i in 0..8 {
            let (first, borrow_a) = self.limbs[i].overflowing_sub(rhs.limbs[i]);
            let (second, borrow_b) = first.overflowing_sub(borrow);
            limbs[i] = second;
            borrow = u64::from(borrow_a || borrow_b);
        }
        Ok(Self { limbs })
    }

    pub(crate) fn checked_mul(self, rhs: Self) -> Result<Self, FixedPointError> {
        let mut limbs = [0u64; 8];
        for i in 0..8 {
            if self.limbs[i] == 0 {
                continue;
            }
            let mut carry = 0u128;
            for j in 0..(8 - i) {
                let product = u128::from(self.limbs[i]) * u128::from(rhs.limbs[j])
                    + u128::from(limbs[i + j])
                    + carry;
                limbs[i + j] = product as u64;
                carry = product >> 64;
            }
            if carry != 0 || rhs.limbs[(8 - i)..].iter().any(|&limb| limb != 0) {
                return Err(FixedPointError::Overflow);
            }
        }
        Ok(Self { limbs })
    }

    pub(crate) fn div_rem(self, divisor: Self) -> Result<(Self, Self), FixedPointError> {
        if divisor.is_zero() {
            return Err(FixedPointError::DivisionByZero);
        }
        let mut quotient = Self::zero();
        let mut remainder = Self::zero();
        for bit_index in (0..512).rev() {
            remainder.shl1()?;
            if self.bit(bit_index) {
                remainder.limbs[0] |= 1;
            }
            if remainder >= divisor {
                remainder = remainder.checked_sub(divisor)?;
                quotient.set_bit(bit_index);
            }
        }
        Ok((quotient, remainder))
    }

    fn bit(&self, index: usize) -> bool {
        let limb = index / 64;
        let bit = index % 64;
        ((self.limbs[limb] >> bit) & 1) != 0
    }

    fn set_bit(&mut self, index: usize) {
        let limb = index / 64;
        let bit = index % 64;
        self.limbs[limb] |= 1u64 << bit;
    }

    fn shl1(&mut self) -> Result<(), FixedPointError> {
        let mut carry = 0u64;
        for limb in &mut self.limbs {
            let next_carry = *limb >> 63;
            *limb = (*limb << 1) | carry;
            carry = next_carry;
        }
        if carry != 0 {
            return Err(FixedPointError::Overflow);
        }
        Ok(())
    }
}

/// A scaled cumulative borrow factor carrying its explicit fractional scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScaledFactor {
    value: WideUint,
    scale_exponent: u8,
}

impl ScaledFactor {
    #[allow(dead_code)]
    pub(crate) const fn scale_exponent_default() -> u8 {
        SCALE_EXPONENT
    }

    #[cfg(test)]
    pub(crate) fn one() -> Self {
        Self::from_u128_sf(SCALE_SF)
    }

    #[cfg(test)]
    pub(crate) fn from_u128_sf(value: u128) -> Self {
        Self {
            value: WideUint::from_u128(value),
            scale_exponent: SCALE_EXPONENT,
        }
    }

    pub(crate) fn from_limbs(limbs: [u64; 4]) -> Self {
        Self {
            value: WideUint::from_limbs_256(limbs),
            scale_exponent: SCALE_EXPONENT,
        }
    }

    #[cfg(test)]
    pub(crate) fn from_parts(value: WideUint, scale_exponent: u8) -> Self {
        Self {
            value,
            scale_exponent,
        }
    }

    pub(crate) fn value(&self) -> WideUint {
        self.value
    }

    pub(crate) fn scale_exponent(&self) -> u8 {
        self.scale_exponent
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.value.is_zero()
    }
}

/// Total reserve liquidity in scaled-fraction representation:
/// `available_atoms*S + borrowed_sf - protocol_fee_sf - cumulative_referral_sf - pending_referral_sf`.
pub(crate) fn liquidity_sf(
    available_atoms: u64,
    borrowed_amount_sf: u128,
    accumulated_protocol_fees_sf: u128,
    accumulated_referrer_fees_sf: u128,
    pending_referrer_fees_sf: u128,
) -> Result<u128, FixedPointError> {
    let scale = WideUint::from_u128(SCALE_SF);
    let available = WideUint::from_u64(available_atoms)
        .checked_mul(scale)
        .map_err(|_| FixedPointError::Overflow)?;
    let mut total = available
        .checked_add(WideUint::from_u128(borrowed_amount_sf))
        .map_err(|_| FixedPointError::Overflow)?;
    for fee in [
        accumulated_protocol_fees_sf,
        accumulated_referrer_fees_sf,
        pending_referrer_fees_sf,
    ] {
        total = total
            .checked_sub(WideUint::from_u128(fee))
            .map_err(|_| FixedPointError::Underflow)?;
    }
    total.to_u128().ok_or(FixedPointError::Overflow)
}

/// Convert certificate atoms into underlying target-token atoms by the
/// protocol's floored fraction conversion:
/// `floor(certificate_atoms * liquidity_sf / supply_atoms) / S`.
pub(crate) fn collateral_to_liquidity_atoms(
    certificate_atoms: u64,
    liquidity_sf: u128,
    collateral_supply_atoms: u64,
) -> Result<u128, FixedPointError> {
    if collateral_supply_atoms == 0 {
        return Err(FixedPointError::NonZeroWithoutSupply);
    }
    let numerator =
        WideUint::from_u64(certificate_atoms).checked_mul(WideUint::from_u128(liquidity_sf))?;
    let (fractional, _) = numerator.div_rem(WideUint::from_u64(collateral_supply_atoms))?;
    let (atoms, _) = fractional.div_rem(WideUint::from_u128(SCALE_SF))?;
    atoms.to_u128().ok_or(FixedPointError::Overflow)
}

/// KLend `liquidity_to_collateral` floor:
/// `floor(collateral_supply * liquidity_amount * S / liquidity_sf)`.
pub(crate) fn liquidity_to_collateral_atoms(
    liquidity_amount: u64,
    liquidity_sf: u128,
    collateral_supply: u64,
) -> Result<u64, FixedPointError> {
    if liquidity_sf == 0 {
        return Err(FixedPointError::DivisionByZero);
    }
    if collateral_supply == 0 {
        return Err(FixedPointError::NonZeroWithoutSupply);
    }
    let numerator = WideUint::from_u64(collateral_supply)
        .checked_mul(WideUint::from_u64(liquidity_amount))?
        .checked_mul(WideUint::from_u128(SCALE_SF))?;
    let (quotient, _) = numerator.div_rem(WideUint::from_u128(liquidity_sf))?;
    let value = quotient.to_u128().ok_or(FixedPointError::Overflow)?;
    u64::try_from(value).map_err(|_| FixedPointError::Overflow)
}

/// KLend `collateral_to_liquidity_ceil`:
/// `ceil(collateral_amount * liquidity_sf / (collateral_supply * S))`.
pub(crate) fn collateral_to_liquidity_ceil_atoms(
    collateral_amount: u64,
    liquidity_sf: u128,
    collateral_supply: u64,
) -> Result<u64, FixedPointError> {
    if collateral_supply == 0 {
        return Err(FixedPointError::NonZeroWithoutSupply);
    }
    let denominator =
        WideUint::from_u64(collateral_supply).checked_mul(WideUint::from_u128(SCALE_SF))?;
    let numerator =
        WideUint::from_u64(collateral_amount).checked_mul(WideUint::from_u128(liquidity_sf))?;
    let (quotient, remainder) = numerator.div_rem(denominator)?;
    let mut value = quotient.to_u128().ok_or(FixedPointError::Overflow)?;
    if !remainder.is_zero() {
        value = value.checked_add(1).ok_or(FixedPointError::Overflow)?;
    }
    u64::try_from(value).map_err(|_| FixedPointError::Overflow)
}

/// Market value in KLend scaled-fraction (USD with 60 fractional bits):
/// `floor(liquidity_atoms * market_price_sf / 10^decimals)`.
pub(crate) fn market_value_sf(
    liquidity_atoms: u64,
    market_price_sf: u128,
    mint_decimals: u8,
) -> Result<u128, FixedPointError> {
    let decimals = usize::from(mint_decimals);
    if decimals > 38 {
        return Err(FixedPointError::Overflow);
    }
    let denominator = WideUint::from_u128(10u128.pow(mint_decimals as u32));
    let numerator =
        WideUint::from_u64(liquidity_atoms).checked_mul(WideUint::from_u128(market_price_sf))?;
    let (quotient, _) = numerator.div_rem(denominator)?;
    quotient.to_u128().ok_or(FixedPointError::Overflow)
}

/// Checked `floor(a * b / c)` with a 512-bit intermediate.
pub(crate) fn mul_div_u128(a: u128, b: u128, c: u128) -> Result<u128, FixedPointError> {
    if c == 0 {
        return Err(FixedPointError::DivisionByZero);
    }
    let numerator = WideUint::from_u128(a).checked_mul(WideUint::from_u128(b))?;
    let (quotient, _) = numerator.div_rem(WideUint::from_u128(c))?;
    quotient.to_u128().ok_or(FixedPointError::Overflow)
}

#[allow(dead_code)]
const FULL_BPS: u128 = 10_000;
#[allow(dead_code)]
const FULL_PERCENT: u128 = 100;
#[allow(dead_code)]
const FRACTION_MASK: u128 = SCALE_SF - 1;

/// Convert basis points into a U68F60 scaled fraction exactly as vendor
/// `Fraction::from_bps` does: `floor(bps * 2^60 / 10_000)`.
#[allow(dead_code)]
pub(crate) fn bps_to_sf(bps: u32) -> Result<u128, FixedPointError> {
    let scaled = WideUint::from_u64(u64::from(bps)).checked_mul(WideUint::from_u128(SCALE_SF))?;
    let (quotient, _) = scaled.div_rem(WideUint::from_u128(FULL_BPS))?;
    quotient.to_u128().ok_or(FixedPointError::Overflow)
}

/// Convert whole percent into a U68F60 scaled fraction exactly as vendor
/// `Fraction::from_percent` does: `floor(percent * 2^60 / 100)`.
#[allow(dead_code)]
pub(crate) fn percent_to_sf(percent: u32) -> Result<u128, FixedPointError> {
    let scaled =
        WideUint::from_u64(u64::from(percent)).checked_mul(WideUint::from_u128(SCALE_SF))?;
    let (quotient, _) = scaled.div_rem(WideUint::from_u128(FULL_PERCENT))?;
    quotient.to_u128().ok_or(FixedPointError::Overflow)
}

#[allow(dead_code)]
fn wide_to_u64(value: WideUint) -> Result<u64, FixedPointError> {
    let value = value.to_u128().ok_or(FixedPointError::Overflow)?;
    u64::try_from(value).map_err(|_| FixedPointError::Overflow)
}

#[allow(dead_code)]
fn round_scaled_bits_to_u64(bits: WideUint) -> Result<u64, FixedPointError> {
    let rounded = bits.checked_add(WideUint::from_u128(SCALE_SF / 2))?;
    let (quotient, _) = rounded.div_rem(WideUint::from_u128(SCALE_SF))?;
    wide_to_u64(quotient)
}

/// Vendor `Fraction::to_floor::<u64>()` for a raw U68F60 scaled value.
#[allow(dead_code)]
pub(crate) fn sf_to_floor_u64(sf: u128) -> Result<u64, FixedPointError> {
    u64::try_from(sf >> SCALE_EXPONENT).map_err(|_| FixedPointError::Overflow)
}

/// Vendor `Fraction::to_ceil::<u64>()` for a raw U68F60 scaled value.
#[allow(dead_code)]
pub(crate) fn sf_to_ceil_u64(sf: u128) -> Result<u64, FixedPointError> {
    let floor = sf >> SCALE_EXPONENT;
    let value = if sf & FRACTION_MASK == 0 {
        floor
    } else {
        floor.checked_add(1).ok_or(FixedPointError::Overflow)?
    };
    u64::try_from(value).map_err(|_| FixedPointError::Overflow)
}

/// Vendor `Fraction::to_round::<u64>()` for a raw U68F60 scaled value
/// (nearest integer, midpoint rounded up).
#[allow(dead_code)]
pub(crate) fn sf_to_round_u64(sf: u128) -> Result<u64, FixedPointError> {
    round_scaled_bits_to_u64(WideUint::from_u128(sf))
}

/// Vendor `Fraction::to_bps::<u64>()`: multiply by 10_000 then round.
#[allow(dead_code)]
pub(crate) fn sf_to_bps_rounded(sf: u128) -> Result<u64, FixedPointError> {
    let scaled = WideUint::from_u128(sf).checked_mul(WideUint::from_u128(FULL_BPS))?;
    round_scaled_bits_to_u64(scaled)
}

/// Vendor `Fraction::to_percent::<u64>()`: multiply by 100 then round.
#[allow(dead_code)]
pub(crate) fn sf_to_percent_rounded(sf: u128) -> Result<u64, FixedPointError> {
    let scaled = WideUint::from_u128(sf).checked_mul(WideUint::from_u128(FULL_PERCENT))?;
    round_scaled_bits_to_u64(scaled)
}

/// Vendor U68F60 multiplication: `floor(a * b / 2^60)`.
#[allow(dead_code)]
pub(crate) fn sf_mul(a_sf: u128, b_sf: u128) -> Result<u128, FixedPointError> {
    let numerator = WideUint::from_u128(a_sf).checked_mul(WideUint::from_u128(b_sf))?;
    let (quotient, _) = numerator.div_rem(WideUint::from_u128(SCALE_SF))?;
    quotient.to_u128().ok_or(FixedPointError::Overflow)
}

/// Vendor U68F60 division: `floor(a * 2^60 / b)`.
#[allow(dead_code)]
pub(crate) fn sf_div(a_sf: u128, b_sf: u128) -> Result<u128, FixedPointError> {
    if b_sf == 0 {
        return Err(FixedPointError::DivisionByZero);
    }
    mul_div_u128(a_sf, SCALE_SF, b_sf)
}

/// Vendor `Fraction::div_ceil`: `ceil(a * 2^60 / b)`.
#[allow(dead_code)]
pub(crate) fn sf_div_ceil(a_sf: u128, b_sf: u128) -> Result<u128, FixedPointError> {
    if b_sf == 0 {
        return Err(FixedPointError::DivisionByZero);
    }
    let numerator = WideUint::from_u128(a_sf)
        .checked_mul(WideUint::from_u128(SCALE_SF))?
        .checked_add(WideUint::from_u128(b_sf - 1))?;
    let (quotient, _) = numerator.div_rem(WideUint::from_u128(b_sf))?;
    quotient.to_u128().ok_or(FixedPointError::Overflow)
}

/// Vendor `Fraction * u128`: exact bit product with checked overflow.
#[allow(dead_code)]
pub(crate) fn sf_mul_int(a_sf: u128, factor: u128) -> Result<u128, FixedPointError> {
    let product = WideUint::from_u128(a_sf).checked_mul(WideUint::from_u128(factor))?;
    product.to_u128().ok_or(FixedPointError::Overflow)
}

/// Vendor `Fraction::mul_int_ratio`: `floor(a_sf * numerator / denominator)`.
#[allow(dead_code)]
pub(crate) fn sf_mul_int_ratio(
    a_sf: u128,
    numerator: u128,
    denominator: u128,
) -> Result<u128, FixedPointError> {
    if denominator == 0 {
        return Err(FixedPointError::DivisionByZero);
    }
    let product = WideUint::from_u128(a_sf).checked_mul(WideUint::from_u128(numerator))?;
    let (quotient, _) = product.div_rem(WideUint::from_u128(denominator))?;
    quotient.to_u128().ok_or(FixedPointError::Overflow)
}

/// Vendor `Fraction::full_mul_int_ratio_ceil`:
/// `ceil(a_sf * numerator / denominator)` with a 512-bit intermediate.
#[allow(dead_code)]
pub(crate) fn sf_mul_int_ratio_ceil(
    a_sf: u128,
    numerator: u128,
    denominator: u128,
) -> Result<u128, FixedPointError> {
    if denominator == 0 {
        return Err(FixedPointError::DivisionByZero);
    }
    let product = WideUint::from_u128(a_sf)
        .checked_mul(WideUint::from_u128(numerator))?
        .checked_add(WideUint::from_u128(denominator - 1))?;
    let (quotient, _) = product.div_rem(WideUint::from_u128(denominator))?;
    quotient.to_u128().ok_or(FixedPointError::Overflow)
}

/// Checked `ceil(a * b / c)` with a 512-bit intermediate.
#[allow(dead_code)]
pub(crate) fn mul_div_ceil_u128(a: u128, b: u128, c: u128) -> Result<u128, FixedPointError> {
    if c == 0 {
        return Err(FixedPointError::DivisionByZero);
    }
    let numerator = WideUint::from_u128(a)
        .checked_mul(WideUint::from_u128(b))?
        .checked_add(WideUint::from_u128(c - 1))?;
    let (quotient, _) = numerator.div_rem(WideUint::from_u128(c))?;
    quotient.to_u128().ok_or(FixedPointError::Overflow)
}

/// KLend `MIN_NET_VALUE_IN_OBLIGATION` (0.000001 in scaled-fraction bits).
pub(crate) const fn min_net_value_sf() -> u128 {
    SCALE_SF / 1_000_000
}

/// Render an exact scaled fraction (`sf / 2^60`) as an exact decimal with
/// up to 60 fractional digits, trimming trailing zeros.
pub(crate) fn exact_decimal_sf(sf: u128) -> ExactDecimal {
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
    ExactDecimal::parse(text).expect("exact_decimal_sf produces an exact decimal")
}

/// Render an exact non-negative ratio (numerator / denominator) as a decimal
/// with up to six fractional digits, floored. Returns `None` when undefined.
pub(crate) fn ratio_decimal(numerator: u128, denominator: u128) -> Option<ExactDecimal> {
    if denominator == 0 {
        return None;
    }
    if numerator == 0 {
        return Some(ExactDecimal::parse("0").expect("zero decimal is exact"));
    }
    let scale = 1_000_000u128;
    let numerator = WideUint::from_u128(numerator)
        .checked_mul(WideUint::from_u128(scale))
        .ok()?;
    let (quotient, _) = numerator.div_rem(WideUint::from_u128(denominator)).ok()?;
    let value = quotient.to_u128()?;
    let whole = value / scale;
    let fraction = value % scale;
    let text = if fraction == 0 {
        whole.to_string()
    } else {
        let digits = format!("{fraction:06}");
        let trimmed = digits.trim_end_matches('0');
        format!("{whole}.{trimmed}")
    };
    ExactDecimal::parse(text).ok()
}

/// Convert certificate atoms directly into an exact decimal target-token amount.
pub(crate) fn certificate_to_token_amount(
    certificate_atoms: u64,
    liquidity_sf: u128,
    collateral_supply_atoms: u64,
    token_decimals: u8,
) -> Result<ExactDecimal, FixedPointError> {
    let atoms =
        collateral_to_liquidity_atoms(certificate_atoms, liquidity_sf, collateral_supply_atoms)?;
    Ok(render_atoms(atoms, token_decimals))
}

/// Accrue a stored borrowed scaled fraction from the obligation's factor to
/// the reserve's cumulative factor:
/// `floor(stored_borrowed_sf * reserve_factor / account_factor)`.
pub(crate) fn accrue_borrow_sf(
    stored_borrowed_sf: u128,
    account_factor: ScaledFactor,
    reserve_factor: ScaledFactor,
) -> Result<u128, FixedPointError> {
    if account_factor.scale_exponent() != reserve_factor.scale_exponent() {
        return Err(FixedPointError::BasisMismatch);
    }
    if account_factor.is_zero() {
        return Err(FixedPointError::ZeroFactor);
    }
    match reserve_factor.value().cmp(&account_factor.value()) {
        Ordering::Less => return Err(FixedPointError::FactorRegression),
        Ordering::Equal => return Ok(stored_borrowed_sf),
        Ordering::Greater => {}
    }
    let numerator = WideUint::from_u128(stored_borrowed_sf).checked_mul(reserve_factor.value())?;
    let (quotient, _) = numerator.div_rem(account_factor.value())?;
    quotient.to_u128().ok_or(FixedPointError::Overflow)
}

/// Convert an already-scaled fraction amount into exact target-token decimals:
/// `floor(amount_sf / S) / 10^decimals`.
pub(crate) fn scaled_fraction_to_token_amount(
    amount_sf: u128,
    token_decimals: u8,
) -> Result<ExactDecimal, FixedPointError> {
    let atoms = amount_sf / SCALE_SF;
    Ok(render_atoms(atoms, token_decimals))
}

/// Accrue a stored borrow and render it as an exact decimal token amount.
pub(crate) fn accrue_borrow_to_token_amount(
    stored_borrowed_sf: u128,
    account_factor: ScaledFactor,
    reserve_factor: ScaledFactor,
    token_decimals: u8,
) -> Result<ExactDecimal, FixedPointError> {
    let accrued_sf = accrue_borrow_sf(stored_borrowed_sf, account_factor, reserve_factor)?;
    scaled_fraction_to_token_amount(accrued_sf, token_decimals)
}

/// Render an atomic integer amount as an exact decimal string with the given
/// token decimals, trimming only trailing fractional zeros.
pub(crate) fn render_atoms(atoms: u128, token_decimals: u8) -> ExactDecimal {
    let digits = atoms.to_string();
    let decimals = usize::from(token_decimals);
    let expanded = if decimals == 0 {
        digits
    } else if digits.len() <= decimals {
        let mut text = String::with_capacity(2 + decimals);
        text.push_str("0.");
        for _ in 0..(decimals - digits.len()) {
            text.push('0');
        }
        text.push_str(&digits);
        text
    } else {
        let split = digits.len() - decimals;
        format!("{}.{}", &digits[..split], &digits[split..])
    };
    let trimmed = if expanded.contains('.') {
        expanded.trim_end_matches('0').trim_end_matches('.')
    } else {
        &expanded
    };
    ExactDecimal::parse(trimmed.to_string()).expect("render_atoms produces an exact decimal")
}
