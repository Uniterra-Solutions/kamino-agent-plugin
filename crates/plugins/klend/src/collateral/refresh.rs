#![allow(dead_code)]

//! Shared KLend refresh prefix, referrer token state padding and full-position
//! health/rate primitives.
//!
//! The refresh instruction prefix is built once here for every position
//! operation: ComputeBudget, optional initialization/ATA instructions, other
//! obligation reserves deduplicated in deposit-then-borrow order, the target
//! reserve exactly once, then one refreshObligation. Missing reserves and
//! unvalidated referrer token states are rejected instead of skipped.

use std::collections::{BTreeMap, BTreeSet};

use kamino_agent_data::write::{InstructionKind, InstructionPlan, WriteErrorCode};
use solana_pubkey::Pubkey;

use super::super::layout::{DecodedMarket, DecodedObligation, DecodedReserve};
use super::position_risk::{
    ChainClock, HealthMetrics, OracleObservation, PositionRefresh, PositionReserve,
    PriceStatusFlags, ReserveLimits, RiskError, refresh_obligation, refresh_reserve_strict,
    refresh_reserve_with_explicit_price, reserve_limits, resolve_explicit_price,
    validate_refreshed_obligation,
};
use super::snapshot::{VerifiedPosition, VerifiedReferrerTokenState};
use super::{
    REFRESH_OBLIGATION_DISCRIMINATOR, REFRESH_RESERVE_DISCRIMINATOR, compute_budget_instruction,
    derive_referrer_token_state, instruction, meta, obligation_referrer, option_meta, parse_pubkey,
    parse_pubkey_text,
};

fn contract() -> WriteErrorCode {
    WriteErrorCode::ContractViolation
}

/// Build one `refreshReserve` instruction with the optional oracle accounts
/// preserved as read-only placeholders at the fixed KLend program id.
pub(crate) fn refresh_reserve_instruction(
    program_id: &Pubkey,
    reserve_address: &str,
    decoded: &DecodedReserve,
    market: &Pubkey,
) -> Result<InstructionPlan, WriteErrorCode> {
    let reserve_key = parse_pubkey_text(reserve_address)?;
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

/// One referrer token state meta position in refreshObligation's trailing
/// group. `consumed` mirrors the vendor handler when the market referral fee
/// is enabled: only borrows whose reserve takes protocol fees consume one
/// state from the front; the rest pad the expected account count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReferrerRefreshAccount {
    pub(crate) reserve: String,
    pub(crate) address: Pubkey,
    pub(crate) protocol_takes_fees: bool,
    pub(crate) consumed: bool,
}

fn ordered_referrer_accounts(
    program_id: &Pubkey,
    obligation: &DecodedObligation,
    referral_fee_bps: u16,
    protocol_take_rate: &dyn Fn(&str) -> Option<u8>,
    validated_states: Option<&BTreeMap<String, VerifiedReferrerTokenState>>,
) -> Result<Vec<ReferrerRefreshAccount>, WriteErrorCode> {
    let Some(referrer) = obligation_referrer(obligation)? else {
        return Ok(Vec::new());
    };
    let mut consumed_or_fee = Vec::new();
    let mut padding = Vec::new();
    for borrow in &obligation.borrows {
        let reserve_key = parse_pubkey_text(&borrow.reserve)?;
        let protocol_take_rate_pct =
            protocol_take_rate(&borrow.reserve).ok_or(WriteErrorCode::ReserveNotFound)?;
        let derived = derive_referrer_token_state(program_id, &referrer, &reserve_key)?;
        let state_address = if let Some(states) = validated_states {
            let state = states.get(&borrow.reserve).ok_or_else(contract)?;
            if state.referrer != referrer || state.address != derived {
                return Err(contract());
            }
            state.address
        } else {
            derived
        };
        let protocol_takes_fees = protocol_take_rate_pct > 0;
        let account = ReferrerRefreshAccount {
            reserve: borrow.reserve.clone(),
            address: state_address,
            protocol_takes_fees,
            consumed: protocol_takes_fees && referral_fee_bps > 0,
        };
        if protocol_takes_fees {
            consumed_or_fee.push(account);
        } else {
            padding.push(account);
        }
    }
    consumed_or_fee.extend(padding);
    Ok(consumed_or_fee)
}

/// Build one `refreshObligation` instruction. The trailing accounts are the
/// deposit reserves in deposit order, the borrow reserves in borrow order
/// (never deduplicated), then one referrer token state per existing borrow
/// when the obligation has a referrer: protocol-fee-taking states first in
/// borrow order, remaining padding states after them.
pub(crate) fn refresh_obligation_instruction(
    program_id: &Pubkey,
    market: &Pubkey,
    obligation: &Pubkey,
    obligation_decoded: Option<&DecodedObligation>,
    protocol_take_rate: &dyn Fn(&str) -> Option<u8>,
    validated_states: Option<&BTreeMap<String, VerifiedReferrerTokenState>>,
) -> Result<InstructionPlan, WriteErrorCode> {
    let mut accounts = vec![meta(market, false, false)?, meta(obligation, false, true)?];
    if let Some(obligation) = obligation_decoded {
        for deposit in &obligation.deposits {
            if protocol_take_rate(&deposit.reserve).is_none() {
                return Err(WriteErrorCode::ReserveNotFound);
            }
            let key = parse_pubkey_text(&deposit.reserve)?;
            accounts.push(meta(&key, false, true)?);
        }
        for borrow in &obligation.borrows {
            if protocol_take_rate(&borrow.reserve).is_none() {
                return Err(WriteErrorCode::ReserveNotFound);
            }
            let key = parse_pubkey_text(&borrow.reserve)?;
            accounts.push(meta(&key, false, true)?);
        }
        let referrer_accounts = ordered_referrer_accounts(
            program_id,
            obligation,
            0,
            protocol_take_rate,
            validated_states,
        )?;
        for account in referrer_accounts {
            accounts.push(meta(&account.address, false, true)?);
        }
    }
    instruction(
        InstructionKind::RefreshObligation,
        program_id,
        accounts,
        REFRESH_OBLIGATION_DISCRIMINATOR.to_vec(),
    )
}

/// Referrer token state refresh trailing accounts for a verified position in
/// the exact order placed in `refreshObligation`. `consumed` marks entries the
/// vendor handler consumes when the market referral fee is enabled.
pub(crate) fn referrer_refresh_accounts(
    verified: &VerifiedPosition,
) -> Result<Vec<ReferrerRefreshAccount>, WriteErrorCode> {
    let protocol_lookup = |address: &str| {
        verified
            .reserve(address)
            .map(|entry| entry.reserve.protocol_take_rate_pct)
    };
    ordered_referrer_accounts(
        &verified.program_id,
        &verified.obligation,
        verified.market.referral_fee_bps,
        &protocol_lookup,
        Some(&verified.referrer_states),
    )
}

/// Build the shared refresh prefix for an existing or newly created
/// obligation plus the explicit pre-refresh instructions (initialization/ATA).
/// ComputeBudget always comes first; the target reserve is refreshed once
/// after every other unique obligation reserve.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_refresh_prefix_parts(
    program_id: &Pubkey,
    market: &Pubkey,
    obligation_address: &Pubkey,
    obligation: Option<&DecodedObligation>,
    reserves: &[PositionReserve],
    referrer_states: &BTreeMap<String, VerifiedReferrerTokenState>,
    target_reserve_address: &str,
    pre_refresh_instructions: Vec<InstructionPlan>,
) -> Result<Vec<InstructionPlan>, WriteErrorCode> {
    let protocol_take_rate = |address: &str| {
        reserves
            .iter()
            .find(|entry| entry.address == address)
            .map(|entry| entry.reserve.protocol_take_rate_pct)
    };
    let mut instructions = vec![compute_budget_instruction()?];
    instructions.extend(pre_refresh_instructions);
    let mut refreshed = BTreeSet::new();
    if let Some(obligation) = obligation {
        for deposit in &obligation.deposits {
            let entry = reserves
                .iter()
                .find(|entry| entry.address == deposit.reserve)
                .ok_or(WriteErrorCode::ReserveNotFound)?;
            if deposit.reserve == target_reserve_address {
                continue;
            }
            if refreshed.insert(deposit.reserve.clone()) {
                instructions.push(refresh_reserve_instruction(
                    program_id,
                    &entry.address,
                    &entry.reserve,
                    market,
                )?);
            }
        }
        for borrow in &obligation.borrows {
            let entry = reserves
                .iter()
                .find(|entry| entry.address == borrow.reserve)
                .ok_or(WriteErrorCode::ReserveNotFound)?;
            if borrow.reserve == target_reserve_address {
                continue;
            }
            if refreshed.insert(borrow.reserve.clone()) {
                instructions.push(refresh_reserve_instruction(
                    program_id,
                    &entry.address,
                    &entry.reserve,
                    market,
                )?);
            }
        }
    }
    let target = reserves
        .iter()
        .find(|entry| entry.address == target_reserve_address)
        .ok_or(WriteErrorCode::ReserveNotFound)?;
    instructions.push(refresh_reserve_instruction(
        program_id,
        &target.address,
        &target.reserve,
        market,
    )?);
    instructions.push(refresh_obligation_instruction(
        program_id,
        market,
        obligation_address,
        obligation,
        &protocol_take_rate,
        Some(referrer_states),
    )?);
    Ok(instructions)
}

/// Shared refresh prefix for a verified existing position.
pub(crate) fn build_position_prefix(
    verified: &VerifiedPosition,
    pre_refresh_instructions: Vec<InstructionPlan>,
) -> Result<Vec<InstructionPlan>, WriteErrorCode> {
    let market_key = parse_pubkey(&verified.market_address)?;
    let obligation_key = parse_pubkey(&verified.obligation_address)?;
    build_refresh_prefix_parts(
        &verified.program_id,
        &market_key,
        &obligation_key,
        Some(&verified.obligation),
        &verified.reserves,
        &verified.referrer_states,
        verified.target_reserve.as_str(),
        pre_refresh_instructions,
    )
}

/// Shared refresh prefix built from the one refreshed obligation and reserve
/// set consumed by the same planning round. The instruction shape (ComputeBudget,
/// optional init/ATA, every reserve once, RefreshObligation, one V2 main) is
/// identical to the stored-position builder.
pub(crate) fn build_position_prefix_refreshed(
    verified: &VerifiedPosition,
    refresh: &PositionRefresh,
    pre_refresh_instructions: Vec<InstructionPlan>,
) -> Result<Vec<InstructionPlan>, WriteErrorCode> {
    let market_key = parse_pubkey(&verified.market_address)?;
    let obligation_key = parse_pubkey(&verified.obligation_address)?;
    build_refresh_prefix_parts(
        &verified.program_id,
        &market_key,
        &obligation_key,
        Some(&refresh.obligation),
        &refresh.reserves,
        &verified.referrer_states,
        verified.target_reserve.as_str(),
        pre_refresh_instructions,
    )
}

/// Build the single-V2 sequence from the refreshed round values.
pub(crate) fn build_single_v2_instructions_refreshed(
    verified: &VerifiedPosition,
    refresh: &PositionRefresh,
    pre_refresh_instructions: Vec<InstructionPlan>,
    main_instruction: InstructionPlan,
) -> Result<Vec<InstructionPlan>, WriteErrorCode> {
    if !is_v2_main_kind(main_instruction.kind()) {
        return Err(contract());
    }
    let mut instructions =
        build_position_prefix_refreshed(verified, refresh, pre_refresh_instructions)?;
    instructions.push(main_instruction);
    validate_instruction_sequence(&instructions)?;
    Ok(instructions)
}

/// Build the prefix plus the single final V2 main instruction and enforce the
/// one-transaction allowed instruction sequence.
pub(crate) fn build_single_v2_instructions(
    verified: &VerifiedPosition,
    pre_refresh_instructions: Vec<InstructionPlan>,
    main_instruction: InstructionPlan,
) -> Result<Vec<InstructionPlan>, WriteErrorCode> {
    if !is_v2_main_kind(main_instruction.kind()) {
        return Err(contract());
    }
    let mut instructions = build_position_prefix(verified, pre_refresh_instructions)?;
    instructions.push(main_instruction);
    validate_instruction_sequence(&instructions)?;
    Ok(instructions)
}

fn is_v2_main_kind(kind: InstructionKind) -> bool {
    matches!(
        kind,
        InstructionKind::DepositCollateralV2
            | InstructionKind::WithdrawCollateralV2
            | InstructionKind::RepayV2
            | InstructionKind::BorrowV2
    )
}

/// Enforce the architecture's single-transaction instruction skeleton:
/// one leading ComputeBudget, optional init/ATA instructions, refreshReserve
/// sequence, one refreshObligation, then exactly one V2 main instruction.
pub(crate) fn validate_instruction_sequence(
    instructions: &[InstructionPlan],
) -> Result<(), WriteErrorCode> {
    let klend = super::KLEND_PROGRAM_ID;
    let Some(first) = instructions.first() else {
        return Err(contract());
    };
    if first.kind() != InstructionKind::ComputeBudget {
        return Err(contract());
    }
    let mut index = 1usize;
    while let Some(instruction) = instructions.get(index) {
        match instruction.kind() {
            InstructionKind::InitUserMetadata
            | InstructionKind::InitObligation
            | InstructionKind::CreateAssociatedTokenAccount => index += 1,
            _ => break,
        }
    }
    let mut refresh_reserves = 0usize;
    while let Some(instruction) = instructions.get(index) {
        if instruction.kind() != InstructionKind::RefreshReserve {
            break;
        }
        if instruction.program_id().as_str() != klend {
            return Err(contract());
        }
        refresh_reserves += 1;
        index += 1;
    }
    if refresh_reserves == 0 {
        return Err(contract());
    }
    let Some(refresh_obligation) = instructions.get(index) else {
        return Err(contract());
    };
    if refresh_obligation.kind() != InstructionKind::RefreshObligation
        || refresh_obligation.program_id().as_str() != klend
    {
        return Err(contract());
    }
    index += 1;
    if instructions.len() != index + 1 {
        return Err(contract());
    }
    let main = &instructions[index];
    if !is_v2_main_kind(main.kind()) || main.program_id().as_str() != klend {
        return Err(contract());
    }
    Ok(())
}

/// Refresh every verified reserve with oracle observations, then refresh the
/// obligation fields and compute before/after health. Emergency mode skips
/// oracle validation exactly like the vendor handler; missing observations or
/// invalid/stale prices surface as explicit [`RiskError`] values.
pub(crate) fn refresh_position(
    verified: &VerifiedPosition,
    observations: &BTreeMap<String, Vec<OracleObservation>>,
) -> Result<PositionRefresh, RiskError> {
    let mut refreshed_reserves = Vec::with_capacity(verified.reserves.len());
    for entry in &verified.reserves {
        let empty = Vec::new();
        let reserve_observations = observations.get(&entry.address).unwrap_or(&empty);
        let refreshed = refresh_reserve_strict(
            &entry.address,
            &entry.reserve,
            &verified.market,
            &verified.clock,
            reserve_observations,
        )?;
        if !PriceStatusFlags::from_bits_truncate(refreshed.reserve.price_status)
            .contains(PriceStatusFlags::ALL_CHECKS)
        {
            return Err(RiskError::PriceNotValid);
        }
        refreshed_reserves.push(refreshed);
    }
    let refreshed = refresh_obligation(
        &verified.obligation,
        &verified.market,
        &verified.clock,
        &refreshed_reserves,
    )?;
    validate_refreshed_obligation(&refreshed.obligation, &verified.clock)?;
    if (refreshed.obligation.price_status & PriceStatusFlags::ALL_CHECKS.bits())
        != PriceStatusFlags::ALL_CHECKS.bits()
    {
        return Err(RiskError::PriceNotValid);
    }
    for entry in &refreshed.reserves {
        if !PriceStatusFlags::from_bits_truncate(entry.reserve.price_status)
            .contains(PriceStatusFlags::ALL_CHECKS)
        {
            return Err(RiskError::PriceNotValid);
        }
    }
    Ok(refreshed)
}

/// Refresh one not-yet-existing target reserve (Vanilla create) using the same
/// oracle observation and complete price-flag checks as existing reserves.
pub(crate) fn refresh_create_reserve(
    address: &str,
    reserve: &DecodedReserve,
    market: &DecodedMarket,
    clock: &ChainClock,
    observations: &[OracleObservation],
) -> Result<PositionReserve, RiskError> {
    if reserve.emergency_mode {
        return Err(RiskError::InvalidOracleConfig);
    }
    let price = resolve_explicit_price(reserve, clock, observations)?;
    let refreshed = refresh_reserve_with_explicit_price(address, reserve, market, clock, &price)?;
    if !PriceStatusFlags::from_bits_truncate(refreshed.reserve.price_status)
        .contains(PriceStatusFlags::ALL_CHECKS)
    {
        return Err(RiskError::PriceNotValid);
    }
    Ok(refreshed)
}

/// Health metrics from the stored (before) obligation fields.
pub(crate) fn stored_health(verified: &VerifiedPosition) -> Result<HealthMetrics, RiskError> {
    super::position_risk::health_for_obligation(&verified.obligation)
}

/// Reserve limits/caps primitives for one verified reserve at the chain time.
pub(crate) fn verified_reserve_limits(
    verified: &VerifiedPosition,
    reserve_address: &str,
) -> Result<ReserveLimits, RiskError> {
    let entry = verified
        .reserve(reserve_address)
        .ok_or(RiskError::InvalidAccountInput)?;
    reserve_limits(&entry.reserve, verified.clock.unix_timestamp)
}

/// Referrer refresh account order for an arbitrary decoded obligation and
/// supply of protocol fee flags; used by the create-new and operation modules.
#[allow(clippy::too_many_arguments)]
pub(crate) fn referrer_refresh_accounts_for_parts(
    program_id: &Pubkey,
    obligation: &DecodedObligation,
    market: &DecodedMarket,
    protocol_take_rate: &dyn Fn(&str) -> Option<u8>,
    validated_states: Option<&BTreeMap<String, VerifiedReferrerTokenState>>,
) -> Result<Vec<ReferrerRefreshAccount>, WriteErrorCode> {
    ordered_referrer_accounts(
        program_id,
        obligation,
        market.referral_fee_bps,
        protocol_take_rate,
        validated_states,
    )
}
