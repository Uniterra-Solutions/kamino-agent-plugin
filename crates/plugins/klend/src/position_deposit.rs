#![allow(dead_code)]

//! T13 KLend deposit planning on top of the T11 verified position snapshot
//! and shared refresh prefix builder.
//!
//! Existing positions enter through [`VerifiedPosition`] (already checked by
//! T11 for owner, market, layout, reserve PDAs, slot and referrer states).
//! Zero-obligation deposits reuse the T11 obligation discovery rules and
//! verify the market, target reserve, Vanilla PDA and optional UserMetadata
//! before planning one atomic creation transaction.
//!
//! This module never signs, submits, or opens a network connection. It only
//! turns already-confirmed account facts into an unsigned canonical plan:
//! ComputeBudget, optional init instructions, the shared T11 refresh prefix
//! (other reserves in deposit-then-borrow order, target reserve once,
//! refreshObligation) and exactly one DepositCollateralV2 instruction.

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use kamino_agent_data::position::PositionAction;
use kamino_agent_data::shapes::{AccountId, ChainAccount, MintId, Slot, WalletAddress};
use kamino_agent_data::write::*;
use solana_pubkey::Pubkey;

use super::collateral::position_risk::{ChainClock, PositionRefresh, PositionReserve};
use super::collateral::refresh::{
    build_refresh_prefix_parts, build_single_v2_instructions,
    build_single_v2_instructions_refreshed, validate_instruction_sequence,
};
use super::collateral::snapshot::{
    PositionVerifyRequest, VerifiedPosition, VerifiedReferrerTokenState, verify_position,
};
use super::collateral::{
    KlendCollateralTask, ObligationDiscoveryRequest, ReservePdaScheme,
    derive_lending_market_authority, derive_reserve_pdas, derive_user_metadata_pda,
    derive_vanilla_obligation_pda,
};
use super::fixed::{
    SCALE_SF, collateral_to_liquidity_ceil_atoms, liquidity_sf, liquidity_to_collateral_atoms,
    market_value_sf, min_net_value_sf,
};
use super::layout::{
    DecodeError, DecodedMarket, DecodedObligation, DecodedReserve, MARKET_DATA_LEN,
    MARKET_DISCRIMINATOR, OBLIGATION_ACCOUNT_BYTES, RESERVE_DATA_LEN, RESERVE_DISCRIMINATOR,
    USER_METADATA_ACCOUNT_BYTES, USER_METADATA_DATA_LEN, decode_market, decode_reserve,
    decode_user_metadata,
};
use super::rpc::{AccountResponse, KlendAccountSource};

#[path = "position_farm/metas.rs"]
mod farm_metas;

const KLEND_PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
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

const COMPUTE_UNIT_LIMIT: u32 = 1_000_000;
const INIT_USER_METADATA_DISCRIMINATOR: [u8; 8] = [117, 169, 176, 69, 197, 23, 15, 162];
const INIT_OBLIGATION_DISCRIMINATOR: [u8; 8] = [251, 10, 231, 76, 27, 11, 159, 96];
const DEPOSIT_V2_DISCRIMINATOR: [u8; 8] = [216, 224, 191, 27, 204, 151, 102, 175];
const PRICE_LOADED: u8 = 0b0000_0001;
const PRICE_AGE_CHECKED: u8 = 0b0000_0010;
const PRICE_USAGE_ALLOWED: u8 = 0b0010_0000;
const REQUIRED_PRICE_FLAGS: u8 = PRICE_LOADED | PRICE_AGE_CHECKED | PRICE_USAGE_ALLOWED;

fn code() -> WriteErrorCode {
    WriteErrorCode::ContractViolation
}

fn parse_pubkey_text(text: &str) -> Result<Pubkey, WriteErrorCode> {
    Pubkey::from_str(text).map_err(|_| code())
}

fn parse_pubkey(account: &AccountId) -> Result<Pubkey, WriteErrorCode> {
    parse_pubkey_text(account.as_str())
}

fn account_of(pubkey: &Pubkey) -> AccountId {
    AccountId::new(pubkey.to_string())
}

fn expected_program(program_id: &AccountId) -> Result<Pubkey, WriteErrorCode> {
    if program_id.as_str() != KLEND_PROGRAM_ID {
        return Err(code());
    }
    parse_pubkey(program_id)
}

fn wallet_pubkey(wallet: &WalletAddress) -> Pubkey {
    Pubkey::new_from_array(wallet.bytes())
}

fn token_program_pubkey() -> Pubkey {
    Pubkey::new_from_array(TOKEN_PROGRAM_BYTES)
}

fn token_2022_program_pubkey() -> Pubkey {
    Pubkey::new_from_array(TOKEN_2022_PROGRAM_BYTES)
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

fn instruction(
    kind: InstructionKind,
    program_id: &Pubkey,
    accounts: Vec<AccountMetaPlan>,
    data: Vec<u8>,
) -> Result<InstructionPlan, WriteErrorCode> {
    InstructionPlan::new(kind, account_of(program_id), accounts, data).map_err(|_| code())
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

fn check_account_slot(account: &ChainAccount, observed_slot: Slot) -> Result<(), WriteErrorCode> {
    match account.slot {
        Some(slot) if slot == observed_slot => Ok(()),
        Some(_) => Err(code()),
        None => Ok(()),
    }
}

/// Rent and SOL facts required only by the zero-obligation atomic create path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DepositRentContext {
    pub(crate) wallet_sol_balance: Option<u64>,
    pub(crate) user_metadata_rent: Option<RentEstimate>,
    pub(crate) obligation_rent: Option<RentEstimate>,
    pub(crate) rent_bound: RentBound,
}

/// Inputs for one deposit plan: explicit N, the confirmed source liquidity
/// account and creation rent context. Bounds are optional and, when present,
/// enforce the legacy quote-min/max contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DepositPlanRequest {
    pub(crate) requested_liquidity: u64,
    pub(crate) source_liquidity: ChainAccount,
    pub(crate) rent: DepositRentContext,
    pub(crate) quote_bounds: Option<QuoteBounds>,
}

/// Discovery request for one wallet/market/target reserve selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DepositDiscoveryRequest {
    pub(crate) program_id: AccountId,
    pub(crate) wallet: WalletAddress,
    pub(crate) market: AccountId,
    pub(crate) target_reserve: AccountId,
    pub(crate) requested_obligation: Option<AccountId>,
    pub(crate) observed_slot: Slot,
    pub(crate) min_context_slot: Option<Slot>,
    pub(crate) clock: ChainClock,
}

/// Verified zero-obligation create target. Built only after the market,
/// target reserve, Vanilla PDA availability and UserMetadata state are checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VerifiedCreateDeposit {
    pub(crate) program_id: Pubkey,
    pub(crate) market_address: AccountId,
    pub(crate) market: DecodedMarket,
    pub(crate) wallet: WalletAddress,
    pub(crate) target_reserve_address: AccountId,
    pub(crate) target_reserve: DecodedReserve,
    pub(crate) obligation_address: AccountId,
    pub(crate) user_metadata_address: AccountId,
    pub(crate) create_user_metadata: bool,
    pub(crate) clock: ChainClock,
    pub(crate) observed_slot: Slot,
}

/// Verified deposit position: either an existing T11 snapshot or a fully
/// verified zero-obligation create target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VerifiedDepositPosition {
    Existing(VerifiedPosition),
    CreateNew(VerifiedCreateDeposit),
}

/// Exact deposit quote in base units, including source balance movement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DepositQuote {
    pub(crate) requested_liquidity: u64,
    pub(crate) actual_liquidity: u64,
    pub(crate) minted_collateral: u64,
    pub(crate) liquidity_decimals: u8,
    pub(crate) collateral_decimals: u8,
    pub(crate) previous_collateral: u64,
    pub(crate) resulting_collateral: u64,
    pub(crate) previous_debt_sf: u128,
    pub(crate) resulting_debt_sf: u128,
    pub(crate) source_balance_before: u64,
    pub(crate) source_balance_after: u64,
    pub(crate) bounds: Option<QuoteBounds>,
}

/// Complete unsigned deposit plan: canonical instruction sequence, creation
/// rent, resolution and exact quote. No signing or submission capability is
/// represented here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DepositPlan {
    pub(crate) program_id: AccountId,
    pub(crate) market: AccountId,
    pub(crate) obligation: AccountId,
    pub(crate) reserve: AccountId,
    pub(crate) liquidity_mint: MintId,
    pub(crate) resolution: ObligationResolution,
    pub(crate) instructions: Vec<InstructionPlan>,
    pub(crate) compute_unit_limit: u32,
    pub(crate) rent: Vec<RentEstimate>,
    pub(crate) total_rent_lamports: u64,
    pub(crate) quote: DepositQuote,
    pub(crate) requires_ata_creation: bool,
    pub(crate) created_user_metadata: bool,
}

enum Loaded {
    Found(ChainAccount),
    Missing,
    Failed,
}

fn load_account(source: &mut dyn KlendAccountSource, address: &AccountId) -> Loaded {
    match source.get_account(address) {
        AccountResponse::Found(account) => Loaded::Found(account),
        AccountResponse::NotFound { .. } => Loaded::Missing,
        AccountResponse::Failed { .. } => Loaded::Failed,
    }
}

fn decode_market_error(error: DecodeError) -> WriteErrorCode {
    match error {
        DecodeError::UnsupportedLayout { .. } => WriteErrorCode::ReserveVersionMismatch,
        _ => code(),
    }
}

fn decode_reserve_error(error: DecodeError) -> WriteErrorCode {
    match error {
        DecodeError::UnsupportedLayout { .. } => WriteErrorCode::ReserveVersionMismatch,
        _ => code(),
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
    let matches = |pdas: &super::collateral::ReservePdas| {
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

fn validated_token_program(reserve: &DecodedReserve) -> Result<Pubkey, WriteErrorCode> {
    let token_program = parse_pubkey_text(reserve.token_program.as_deref().ok_or_else(code)?)?;
    if token_program != token_program_pubkey() && token_program != token_2022_program_pubkey() {
        return Err(code());
    }
    Ok(token_program)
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

fn token_account_fields(data: &[u8]) -> Option<(Pubkey, Pubkey, u64)> {
    if data.len() < 72 {
        return None;
    }
    let mint = Pubkey::try_from(&data[..32]).ok()?;
    let owner = Pubkey::try_from(&data[32..64]).ok()?;
    let amount = u64::from_le_bytes(data[64..72].try_into().ok()?);
    Some((mint, owner, amount))
}

fn verify_create_target(
    source: &mut dyn KlendAccountSource,
    request: &DepositDiscoveryRequest,
    pda: AccountId,
    create_user_metadata: bool,
) -> Result<VerifiedCreateDeposit, WriteErrorCode> {
    let program_id = expected_program(&request.program_id)?;
    if let Some(min_slot) = request.min_context_slot
        && request.observed_slot.0 < min_slot.0
    {
        return Err(code());
    }
    if request.clock.slot < request.observed_slot.0 {
        return Err(code());
    }
    let owner = wallet_pubkey(&request.wallet);
    let market_key = parse_pubkey(&request.market)?;

    let market_account = match load_account(source, &request.market) {
        Loaded::Found(account) => account,
        Loaded::Missing | Loaded::Failed => return Err(code()),
    };
    if market_account.address != request.market {
        return Err(code());
    }
    check_account_slot(&market_account, request.observed_slot)?;
    if market_account.owner.as_str() != program_id.to_string() {
        return Err(WriteErrorCode::ReserveMarketMismatch);
    }
    if market_account.data.len() < MARKET_DATA_LEN
        || market_account.data.len() < 8
        || market_account.data[..8] != MARKET_DISCRIMINATOR
    {
        return Err(code());
    }
    let market = decode_market(&market_account.data).map_err(decode_market_error)?;
    if market.version != 1 {
        return Err(WriteErrorCode::ReserveVersionMismatch);
    }
    if market.emergency_mode {
        return Err(WriteErrorCode::ReserveEmergencyMode);
    }
    let _ = market_key;

    let reserve_account = match load_account(source, &request.target_reserve) {
        Loaded::Found(account) => account,
        Loaded::Missing => return Err(WriteErrorCode::ReserveNotFound),
        Loaded::Failed => return Err(code()),
    };
    if reserve_account.address != request.target_reserve {
        return Err(code());
    }
    check_account_slot(&reserve_account, request.observed_slot)?;
    if reserve_account.owner.as_str() != program_id.to_string() {
        return Err(WriteErrorCode::ReserveNotFound);
    }
    if reserve_account.data.len() < RESERVE_DATA_LEN
        || reserve_account.data.len() < 16
        || reserve_account.data[..8] != RESERVE_DISCRIMINATOR
    {
        return Err(code());
    }
    if u64::from_le_bytes(reserve_account.data[8..16].try_into().map_err(|_| code())?) != 1 {
        return Err(WriteErrorCode::ReserveVersionMismatch);
    }
    let reserve = decode_reserve(&reserve_account.data).map_err(decode_reserve_error)?;
    if reserve.version != 1 {
        return Err(WriteErrorCode::ReserveVersionMismatch);
    }
    if reserve.lending_market != request.market.as_str() {
        return Err(WriteErrorCode::ReserveMarketMismatch);
    }
    if reserve.status == 1 {
        return Err(WriteErrorCode::ReserveObsolete);
    }
    if reserve.status > 2 {
        return Err(code());
    }
    if reserve.emergency_mode {
        return Err(WriteErrorCode::ReserveEmergencyMode);
    }
    if reserve.stale {
        return Err(WriteErrorCode::ReserveStale);
    }
    if reserve.market_price_sf == 0 {
        return Err(WriteErrorCode::SimulationFailed);
    }
    if reserve.farm_collateral.is_some() {
        return Err(WriteErrorCode::CollateralStakedInFarm);
    }
    if reserve.farm_debt.is_some() {
        return Err(WriteErrorCode::UnsupportedOperation);
    }
    let reserve_key = parse_pubkey(&request.target_reserve)?;
    validate_reserve_pdas(&reserve, &program_id, &request.market, &reserve_key)?;
    validated_token_program(&reserve)?;

    let derived_pda = derive_vanilla_obligation_pda(&program_id, &owner, &market_key)?;
    if account_of(&derived_pda) != pda {
        return Err(code());
    }
    match load_account(source, &pda) {
        Loaded::Missing => {}
        Loaded::Found(_) => return Err(WriteErrorCode::ObligationPdaOccupied),
        Loaded::Failed => return Err(WriteErrorCode::ObligationDiscoveryIncomplete),
    }

    let user_metadata_key = derive_user_metadata_pda(&program_id, &owner)?;
    let user_metadata_address = account_of(&user_metadata_key);
    let metadata_missing = match load_account(source, &user_metadata_address) {
        Loaded::Missing => true,
        Loaded::Failed => return Err(WriteErrorCode::UserMetadataInvalid),
        Loaded::Found(account) => {
            if account.address != user_metadata_address {
                return Err(WriteErrorCode::UserMetadataInvalid);
            }
            check_account_slot(&account, request.observed_slot)
                .map_err(|_| WriteErrorCode::UserMetadataInvalid)?;
            if account.owner.as_str() != program_id.to_string() {
                return Err(WriteErrorCode::UserMetadataInvalid);
            }
            if account.data.len() < USER_METADATA_DATA_LEN {
                return Err(WriteErrorCode::UserMetadataInvalid);
            }
            let metadata = decode_user_metadata(&account.data)
                .map_err(|_| WriteErrorCode::UserMetadataInvalid)?;
            if metadata.owner != request.wallet.as_str() {
                return Err(WriteErrorCode::UserMetadataInvalid);
            }
            false
        }
    };
    if metadata_missing != create_user_metadata {
        return Err(WriteErrorCode::UserMetadataInvalid);
    }

    Ok(VerifiedCreateDeposit {
        program_id,
        market_address: request.market.clone(),
        market,
        wallet: request.wallet.clone(),
        target_reserve_address: request.target_reserve.clone(),
        target_reserve: reserve,
        obligation_address: pda,
        user_metadata_address,
        create_user_metadata,
        clock: request.clock,
        observed_slot: request.observed_slot,
    })
}

/// Discover one deposit position using the shared T11 obligation discovery
/// rules and verify all accounts against the observed slot. Existing targets
/// become T11 [`VerifiedPosition`] values; zero-obligation targets become a
/// checked Vanilla create target. Scan failures, multiple matches, occupied
/// PDAs and corrupt metadata are explicit errors.
pub(crate) fn discover_deposit_position(
    source: &mut dyn KlendAccountSource,
    request: &DepositDiscoveryRequest,
) -> Result<VerifiedDepositPosition, WriteErrorCode> {
    let _ = expected_program(&request.program_id)?;
    let resolution =
        KlendCollateralTask::new(source).discover_obligations(&ObligationDiscoveryRequest {
            program_id: request.program_id.clone(),
            wallet: request.wallet.clone(),
            market: request.market.clone(),
            operation: WriteOperation::DepositCollateral,
            requested_obligation: request.requested_obligation.clone(),
        })?;
    match resolution {
        ObligationResolution::UseExisting { address } => {
            let verified = verify_position(
                source,
                &PositionVerifyRequest {
                    program_id: request.program_id.clone(),
                    market: request.market.clone(),
                    wallet: request.wallet.clone(),
                    obligation: address,
                    target_reserve: request.target_reserve.clone(),
                    observed_slot: request.observed_slot,
                    min_context_slot: request.min_context_slot,
                    clock: request.clock,
                    target_requires_referrer_state: false,
                },
            )?;
            Ok(VerifiedDepositPosition::Existing(verified))
        }
        ObligationResolution::CreateNew {
            pda,
            create_user_metadata,
            ..
        } => {
            let target = verify_create_target(source, request, pda, create_user_metadata)?;
            Ok(VerifiedDepositPosition::CreateNew(target))
        }
    }
}

struct DepositTerms {
    minted_collateral: u64,
    actual_liquidity: u64,
    source_ata: Pubkey,
    source_balance_before: u64,
    previous_collateral: u64,
    resulting_collateral: u64,
    previous_debt_sf: u128,
}

#[allow(clippy::too_many_arguments)]
fn compute_deposit_terms(
    request: &DepositPlanRequest,
    program_id: &Pubkey,
    market: &DecodedMarket,
    market_address: &AccountId,
    wallet_key: &Pubkey,
    obligation_address: &AccountId,
    obligation: Option<&DecodedObligation>,
    target_address: &str,
    reserve: &DecodedReserve,
    token_program: &Pubkey,
    liquidity_mint: &Pubkey,
    observed_slot: Slot,
) -> Result<DepositTerms, WriteErrorCode> {
    if request.requested_liquidity == 0 || request.requested_liquidity == u64::MAX {
        return Err(WriteErrorCode::InvalidAmount);
    }
    let liquidity_sf_value = liquidity_sf(
        reserve.total_available_amount,
        reserve.borrowed_amount_sf,
        reserve.accumulated_protocol_fees_sf,
        reserve.accumulated_referrer_fees_sf,
        reserve.pending_referrer_fees_sf,
    )
    .map_err(|_| code())?;
    let minted = liquidity_to_collateral_atoms(
        request.requested_liquidity,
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
    if actual == 0 {
        return Err(WriteErrorCode::InsufficientAmount);
    }
    if actual > request.requested_liquidity {
        return Err(WriteErrorCode::AmountOutOfBounds);
    }
    let new_total_supply = liquidity_sf_value
        .checked_add(u128::from(actual) * SCALE_SF)
        .ok_or(WriteErrorCode::AmountOutOfBounds)?;
    let deposit_limit_sf = u128::from(reserve.deposit_limit)
        .checked_mul(SCALE_SF)
        .ok_or(WriteErrorCode::AmountOutOfBounds)?;
    if new_total_supply > deposit_limit_sf {
        return Err(WriteErrorCode::DepositLimitExceeded);
    }
    if let Some(bounds) = request.quote_bounds
        && (actual < bounds.min_liquidity() || actual > bounds.max_liquidity())
    {
        return Err(WriteErrorCode::BoundsExceeded);
    }

    let previous_collateral;
    let previous_debt_sf;
    if let Some(obligation) = obligation {
        if obligation.stale {
            return Err(WriteErrorCode::ObligationStale);
        }
        let target_already_deposited = obligation
            .deposits
            .iter()
            .any(|deposit| deposit.reserve == target_address);
        if obligation.deposits.len() >= 8 && !target_already_deposited {
            return Err(WriteErrorCode::MaxReservesAsCollateral);
        }
        if reserve.disable_usage_as_coll_outside_emode
            && obligation.elevation_group == 0
            && obligation.borrow_factor_adjusted_debt_value_sf > 0
        {
            return Err(WriteErrorCode::DepositDisabledOutsideElevationGroup);
        }
        if obligation.elevation_group != 0 {
            if !reserve
                .elevation_groups
                .contains(&obligation.elevation_group)
            {
                return Err(WriteErrorCode::SameElevationGroupMismatch);
            }
            let group_index = usize::from(obligation.elevation_group)
                .checked_sub(1)
                .ok_or(WriteErrorCode::InconsistentElevationGroup)?;
            let elevation = market
                .elevation_groups
                .get(group_index)
                .ok_or(WriteErrorCode::InconsistentElevationGroup)?;
            if elevation.id != obligation.elevation_group
                || elevation.ltv_pct == 0
                || elevation.liquidation_threshold_pct == 0
            {
                return Err(WriteErrorCode::InconsistentElevationGroup);
            }
            if elevation.debt_reserve.as_deref() == Some(target_address) {
                return Err(WriteErrorCode::InconsistentElevationGroup);
            }
            if !target_already_deposited {
                let new_count = obligation
                    .deposits
                    .len()
                    .checked_add(1)
                    .ok_or(WriteErrorCode::AmountOutOfBounds)?;
                if elevation.max_reserves_as_collateral == 0
                    || usize::from(elevation.max_reserves_as_collateral) < new_count
                {
                    return Err(WriteErrorCode::InconsistentElevationGroup);
                }
            }
        }
        if obligation.borrow_factor_adjusted_debt_value_sf > 0
            && (reserve.price_status & REQUIRED_PRICE_FLAGS) != REQUIRED_PRICE_FLAGS
        {
            return Err(WriteErrorCode::SimulationFailed);
        }
        let asset_mv = market_value_sf(actual, reserve.market_price_sf, reserve.mint_decimals)
            .map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
        let existing_deposit = obligation
            .deposits
            .iter()
            .find(|deposit| deposit.reserve == target_address);
        let previous_collateral_mv = existing_deposit.map_or(0, |deposit| deposit.market_value_sf);
        let new_collateral_mv = previous_collateral_mv
            .checked_add(asset_mv)
            .ok_or(WriteErrorCode::AmountOutOfBounds)?;
        let accepted_min = if market.min_net_value_in_obligation_sf == 0 {
            min_net_value_sf()
        } else {
            market.min_net_value_in_obligation_sf
        };
        if new_collateral_mv > 0 && new_collateral_mv < accepted_min {
            return Err(WriteErrorCode::NetValueRemainingTooSmall);
        }
        let new_total_deposited = obligation
            .deposited_value_sf
            .checked_add(asset_mv)
            .ok_or(WriteErrorCode::AmountOutOfBounds)?;
        if obligation.deposited_value_sf != 0
            && obligation.borrow_factor_adjusted_debt_value_sf > 0
            && new_total_deposited == 0
        {
            return Err(WriteErrorCode::WorseLtvBlocked);
        }
        previous_collateral =
            existing_deposit.map_or(0, |deposit| deposit.deposited_certificate_atoms);
        previous_debt_sf = obligation
            .borrows
            .iter()
            .find(|borrow| borrow.reserve == target_address)
            .map_or(0, |borrow| borrow.borrowed_amount_sf);
    } else {
        previous_collateral = 0;
        previous_debt_sf = 0;
    }
    let resulting_collateral = previous_collateral
        .checked_add(minted)
        .ok_or(WriteErrorCode::AmountOutOfBounds)?;

    let source_ata = derive_ata(wallet_key, token_program, liquidity_mint)?;
    if request.source_liquidity.address != account_of(&source_ata) {
        return Err(WriteErrorCode::SourceTokenAccountMissing);
    }
    check_account_slot(&request.source_liquidity, observed_slot)?;
    if request.source_liquidity.owner.as_str() != token_program.to_string() {
        return Err(WriteErrorCode::SourceTokenAccountMissing);
    }
    let (source_mint, source_owner, source_balance) =
        token_account_fields(&request.source_liquidity.data)
            .ok_or(WriteErrorCode::SourceTokenAccountMissing)?;
    if source_mint != *liquidity_mint || source_owner != *wallet_key {
        return Err(WriteErrorCode::SourceTokenAccountMissing);
    }
    if source_balance < request.requested_liquidity {
        return Err(WriteErrorCode::InsufficientAmount);
    }
    let _ = (program_id, market_address, obligation_address);
    Ok(DepositTerms {
        minted_collateral: minted,
        actual_liquidity: actual,
        source_ata,
        source_balance_before: source_balance,
        previous_collateral,
        resulting_collateral,
        previous_debt_sf,
    })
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
    let sensitive = [
        *wallet,
        *obligation,
        *market,
        *market_authority,
        *reserve_key,
        liquidity_mint,
        liquidity_supply,
        collateral_mint,
        collateral_supply,
        *source_liquidity,
        token_program_legacy,
        *token_program,
        sysvar_instructions,
    ];
    let farm = farm_metas::derive_v2_farm_metas(
        PositionAction::deposit(liquidity_amount.max(1)).map_err(|_| code())?,
        reserve.farm_collateral.as_deref(),
        reserve.farm_debt.as_deref(),
        obligation,
        program_id,
        &sensitive,
    )
    .map_err(farm_metas::FarmMetaError::write_error)?;
    let farm_accounts = farm.account_metas(program_id).map_err(|_| code())?;
    farm_metas::validate_v2_farm_accounts(
        PositionAction::deposit(liquidity_amount.max(1)).map_err(|_| code())?,
        &farm_accounts,
        obligation,
        program_id,
        &sensitive,
    )
    .map_err(farm_metas::FarmMetaError::write_error)?;
    let [farm_user, farm_farm, farm_program] = farm_accounts;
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
            farm_user,
            farm_farm,
            farm_program,
        ],
        data,
    )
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

fn validate_rent(
    rent: &[RentEstimate],
    context: &DepositRentContext,
) -> Result<u64, WriteErrorCode> {
    let total = rent.iter().try_fold(0u64, |acc, estimate| {
        acc.checked_add(estimate.lamports())
            .ok_or(WriteErrorCode::AmountOutOfBounds)
    })?;
    if total > context.rent_bound.max_lamports() {
        return Err(WriteErrorCode::BoundsExceeded);
    }
    if let Some(balance) = context.wallet_sol_balance
        && total > balance
    {
        return Err(WriteErrorCode::InsufficientRentBalance);
    }
    Ok(total)
}

fn ensure_plan_size(
    instructions: &[InstructionPlan],
    expected_signer: &Pubkey,
) -> Result<(), WriteErrorCode> {
    let mut accounts: BTreeMap<String, (bool, bool)> = BTreeMap::new();
    let mut signers: BTreeSet<String> = BTreeSet::new();
    for instruction in instructions {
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
    if signers.len() != 1 || !signers.contains(expected_signer.to_string().as_str()) {
        return Err(code());
    }
    let static_keys = accounts.len();
    if static_keys > 256 {
        return Err(WriteErrorCode::TransactionTooLarge);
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
    let signature_count = signers.len().max(1);
    size += shortvec_len(signature_count) + signature_count * 64;
    if size > MAX_TRANSACTION_BYTES {
        return Err(WriteErrorCode::TransactionTooLarge);
    }
    Ok(())
}

fn quote_for(
    request: &DepositPlanRequest,
    terms: &DepositTerms,
    reserve: &DecodedReserve,
) -> Result<DepositQuote, WriteErrorCode> {
    let source_balance_after = terms
        .source_balance_before
        .checked_sub(terms.actual_liquidity)
        .ok_or(WriteErrorCode::InsufficientAmount)?;
    Ok(DepositQuote {
        requested_liquidity: request.requested_liquidity,
        actual_liquidity: terms.actual_liquidity,
        minted_collateral: terms.minted_collateral,
        liquidity_decimals: reserve.mint_decimals,
        collateral_decimals: 6,
        previous_collateral: terms.previous_collateral,
        resulting_collateral: terms.resulting_collateral,
        previous_debt_sf: terms.previous_debt_sf,
        resulting_debt_sf: terms.previous_debt_sf,
        source_balance_before: terms.source_balance_before,
        source_balance_after,
        bounds: request.quote_bounds,
    })
}

/// Plan a deposit for an existing verified position using the T11 refresh
/// prefix and single-V2 instruction validator.
pub(crate) fn plan_existing_deposit(
    verified: &VerifiedPosition,
    request: &DepositPlanRequest,
) -> Result<DepositPlan, WriteErrorCode> {
    let program_id = verified.program_id;
    let target_address = verified.target_reserve.as_str().to_string();
    let target = verified
        .reserve(&target_address)
        .ok_or(WriteErrorCode::ReserveNotFound)?;
    let reserve = &target.reserve;
    let liquidity_mint = parse_pubkey_text(&reserve.mint)?;
    let token_program = validated_token_program(reserve)?;
    let wallet = WalletAddress::parse(&verified.obligation.owner).map_err(|_| code())?;
    let wallet_key = wallet_pubkey(&wallet);
    let market_key = parse_pubkey(&verified.market_address)?;
    let obligation_key = parse_pubkey(&verified.obligation_address)?;
    let target_key = parse_pubkey(&verified.target_reserve)?;
    let terms = compute_deposit_terms(
        request,
        &program_id,
        &verified.market,
        &verified.market_address,
        &wallet_key,
        &verified.obligation_address,
        Some(&verified.obligation),
        &target_address,
        reserve,
        &token_program,
        &liquidity_mint,
        verified.observed_slot,
    )?;
    let market_authority = derive_lending_market_authority(&program_id, &market_key)?;
    let main = deposit_v2_instruction(
        &program_id,
        &wallet_key,
        &obligation_key,
        &market_key,
        &market_authority,
        &target_key,
        reserve,
        &token_program,
        &terms.source_ata,
        terms.actual_liquidity,
    )?;
    let instructions = build_single_v2_instructions(verified, Vec::new(), main)?;
    validate_instruction_sequence(&instructions)?;
    ensure_plan_size(&instructions, &wallet_key)?;
    let total_rent_lamports = validate_rent(&[], &request.rent)?;
    let quote = quote_for(request, &terms, reserve)?;
    Ok(DepositPlan {
        program_id: account_of(&program_id),
        market: verified.market_address.clone(),
        obligation: verified.obligation_address.clone(),
        reserve: verified.target_reserve.clone(),
        liquidity_mint: MintId(reserve.mint.clone()),
        resolution: ObligationResolution::use_existing(verified.obligation_address.clone())
            .map_err(|_| code())?,
        instructions,
        compute_unit_limit: COMPUTE_UNIT_LIMIT,
        rent: Vec::new(),
        total_rent_lamports,
        quote,
        requires_ata_creation: false,
        created_user_metadata: false,
    })
}

/// Plan an existing-position deposit from the single refreshed round values.
pub(crate) fn plan_existing_deposit_with_refresh(
    verified: &VerifiedPosition,
    refresh: &PositionRefresh,
    request: &DepositPlanRequest,
) -> Result<DepositPlan, WriteErrorCode> {
    let program_id = verified.program_id;
    let target_address = verified.target_reserve.as_str().to_string();
    let target = refresh
        .reserves
        .iter()
        .find(|entry| entry.address == target_address)
        .ok_or(WriteErrorCode::ReserveNotFound)?;
    let reserve = &target.reserve;
    let liquidity_mint = parse_pubkey_text(&reserve.mint)?;
    let token_program = validated_token_program(reserve)?;
    let wallet = WalletAddress::parse(&refresh.obligation.owner).map_err(|_| code())?;
    let wallet_key = wallet_pubkey(&wallet);
    let market_key = parse_pubkey(&verified.market_address)?;
    let obligation_key = parse_pubkey(&verified.obligation_address)?;
    let target_key = parse_pubkey(&verified.target_reserve)?;
    let terms = compute_deposit_terms(
        request,
        &program_id,
        &verified.market,
        &verified.market_address,
        &wallet_key,
        &verified.obligation_address,
        Some(&refresh.obligation),
        &target_address,
        reserve,
        &token_program,
        &liquidity_mint,
        verified.observed_slot,
    )?;
    let market_authority = derive_lending_market_authority(&program_id, &market_key)?;
    let main = deposit_v2_instruction(
        &program_id,
        &wallet_key,
        &obligation_key,
        &market_key,
        &market_authority,
        &target_key,
        reserve,
        &token_program,
        &terms.source_ata,
        terms.actual_liquidity,
    )?;
    let instructions = build_single_v2_instructions_refreshed(verified, refresh, Vec::new(), main)?;
    validate_instruction_sequence(&instructions)?;
    ensure_plan_size(&instructions, &wallet_key)?;
    let total_rent_lamports = validate_rent(&[], &request.rent)?;
    let quote = quote_for(request, &terms, reserve)?;
    Ok(DepositPlan {
        program_id: account_of(&program_id),
        market: verified.market_address.clone(),
        obligation: verified.obligation_address.clone(),
        reserve: verified.target_reserve.clone(),
        liquidity_mint: MintId(reserve.mint.clone()),
        resolution: ObligationResolution::use_existing(verified.obligation_address.clone())
            .map_err(|_| code())?,
        instructions,
        compute_unit_limit: COMPUTE_UNIT_LIMIT,
        rent: Vec::new(),
        total_rent_lamports,
        quote,
        requires_ata_creation: false,
        created_user_metadata: false,
    })
}

/// Plan an atomic zero-obligation Vanilla creation plus deposit.
pub(crate) fn plan_create_deposit(
    verified: &VerifiedCreateDeposit,
    request: &DepositPlanRequest,
) -> Result<DepositPlan, WriteErrorCode> {
    let program_id = verified.program_id;
    let market_key = parse_pubkey(&verified.market_address)?;
    let wallet_key = wallet_pubkey(&verified.wallet);
    let obligation_key = parse_pubkey(&verified.obligation_address)?;
    let metadata_key = parse_pubkey(&verified.user_metadata_address)?;
    let target_key = parse_pubkey(&verified.target_reserve_address)?;
    let reserve = &verified.target_reserve;
    let liquidity_mint = parse_pubkey_text(&reserve.mint)?;
    let token_program = validated_token_program(reserve)?;
    let target_address = verified.target_reserve_address.as_str().to_string();
    let terms = compute_deposit_terms(
        request,
        &program_id,
        &verified.market,
        &verified.market_address,
        &wallet_key,
        &verified.obligation_address,
        None,
        &target_address,
        reserve,
        &token_program,
        &liquidity_mint,
        verified.observed_slot,
    )?;

    let mut rent = Vec::new();
    let mut pre_refresh = Vec::new();
    if verified.create_user_metadata {
        let estimate = require_rent(request.rent.user_metadata_rent, USER_METADATA_ACCOUNT_BYTES)?;
        rent.push(estimate);
        pre_refresh.push(init_user_metadata_instruction(
            &program_id,
            &wallet_key,
            &metadata_key,
        )?);
    }
    let obligation_rent = require_rent(request.rent.obligation_rent, OBLIGATION_ACCOUNT_BYTES)?;
    rent.push(obligation_rent);
    pre_refresh.push(init_obligation_instruction(
        &program_id,
        &wallet_key,
        &obligation_key,
        &market_key,
        &metadata_key,
    )?);
    let total_rent_lamports = validate_rent(&rent, &request.rent)?;

    let reserves = vec![PositionReserve {
        address: target_address.clone(),
        reserve: reserve.clone(),
    }];
    let referrer_states: BTreeMap<String, VerifiedReferrerTokenState> = BTreeMap::new();
    let mut instructions = build_refresh_prefix_parts(
        &program_id,
        &market_key,
        &obligation_key,
        None,
        &reserves,
        &referrer_states,
        &target_address,
        pre_refresh,
    )?;
    let market_authority = derive_lending_market_authority(&program_id, &market_key)?;
    let main = deposit_v2_instruction(
        &program_id,
        &wallet_key,
        &obligation_key,
        &market_key,
        &market_authority,
        &target_key,
        reserve,
        &token_program,
        &terms.source_ata,
        terms.actual_liquidity,
    )?;
    instructions.push(main);
    validate_instruction_sequence(&instructions)?;
    ensure_plan_size(&instructions, &wallet_key)?;
    let quote = quote_for(request, &terms, reserve)?;
    Ok(DepositPlan {
        program_id: account_of(&program_id),
        market: verified.market_address.clone(),
        obligation: verified.obligation_address.clone(),
        reserve: verified.target_reserve_address.clone(),
        liquidity_mint: MintId(reserve.mint.clone()),
        resolution: ObligationResolution::create_new_vanilla(
            verified.obligation_address.clone(),
            verified.create_user_metadata,
        )
        .map_err(|_| code())?,
        instructions,
        compute_unit_limit: COMPUTE_UNIT_LIMIT,
        rent,
        total_rent_lamports,
        quote,
        requires_ata_creation: false,
        created_user_metadata: verified.create_user_metadata,
    })
}

/// Plan a deposit from one verified deposit position and explicit N.
pub(crate) fn plan_deposit(
    verified: &VerifiedDepositPosition,
    request: &DepositPlanRequest,
) -> Result<DepositPlan, WriteErrorCode> {
    match verified {
        VerifiedDepositPosition::Existing(position) => plan_existing_deposit(position, request),
        VerifiedDepositPosition::CreateNew(target) => plan_create_deposit(target, request),
    }
}

/// Plan a deposit from one verified deposit position using an already
/// computed refreshed round for existing positions. Create-new targets carry
/// their own refreshed target reserve from the same round.
pub(crate) fn plan_deposit_with_refresh(
    verified: &VerifiedDepositPosition,
    refresh: Option<&PositionRefresh>,
    request: &DepositPlanRequest,
) -> Result<DepositPlan, WriteErrorCode> {
    match verified {
        VerifiedDepositPosition::Existing(position) => {
            let refresh = refresh.ok_or_else(code)?;
            plan_existing_deposit_with_refresh(position, refresh, request)
        }
        VerifiedDepositPosition::CreateNew(target) => plan_create_deposit(target, request),
    }
}
