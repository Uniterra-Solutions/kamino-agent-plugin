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

use solana_pubkey::Pubkey;
use uniclaviger_data::position::{DepositCollateralFacts, PositionAction};
use uniclaviger_data::shapes::{AccountId, ChainAccount, MintId, Slot, WalletAddress};
use uniclaviger_data::write::*;

use super::collateral::position_risk::{ChainClock, PositionRefresh, PositionReserve};
use super::collateral::refresh::{
    build_refresh_prefix_parts, build_single_v2_instructions,
    build_single_v2_instructions_refreshed, validate_instruction_sequence,
};
use super::collateral::snapshot::{
    PositionVerifyRequest, VerifiedPosition, VerifiedReferrerTokenState, verify_position,
};
use super::collateral::{
    COMPUTE_UNIT_LIMIT, DEPOSIT_V2_DISCRIMINATOR, REQUIRED_PRICE_FLAGS, SYSVAR_INSTRUCTIONS_ID,
    account_of, code, derive_ata, derive_lending_market_authority, derive_user_metadata_pda,
    derive_vanilla_obligation_pda, ensure_market, ensure_pda_available, expected_program,
    init_obligation_instruction, init_user_metadata_instruction, instruction, load_obligation,
    load_user_metadata_state, meta, parse_pubkey, parse_pubkey_text, placeholder, shortvec_len,
    token_account_fields, token_program_pubkey, validate_reserve_pdas, validated_token_program,
    wallet_pubkey,
};
use super::fixed::{
    SCALE_SF, collateral_to_liquidity_ceil_atoms, liquidity_sf, liquidity_to_collateral_atoms,
    market_value_sf, min_net_value_sf,
};
use super::layout::{
    DecodeError, DecodedMarket, DecodedObligation, DecodedReserve, MARKET_DATA_LEN,
    MARKET_DISCRIMINATOR, OBLIGATION_ACCOUNT_BYTES, RESERVE_DATA_LEN, RESERVE_DISCRIMINATOR,
    USER_METADATA_ACCOUNT_BYTES, USER_METADATA_DATA_LEN, decode_market, decode_obligation,
    decode_reserve, decode_user_metadata, obligation_market_filter, obligation_owner_filter,
};
use super::rpc::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};

#[path = "position_farm/metas.rs"]
mod farm_metas;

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
    pub(crate) admission: DepositCollateralFacts,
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
    if super::collateral::position_farm::admit_stale_reserve(
        reserve.stale,
        super::collateral::position_farm::ReserveOracle::ScopeSingleSegment,
        false,
        super::collateral::position_farm::ReserveRelation::Target,
    )
    .is_err()
    {
        return Err(WriteErrorCode::ReserveStale);
    }
    if reserve.market_price_sf == 0 {
        return Err(WriteErrorCode::SimulationFailed);
    }
    let farm_config = super::collateral::position_farm::FarmConfig::from_presence(
        reserve.farm_collateral.is_some(),
        reserve.farm_debt.is_some(),
    );
    if let Err(failure) = super::collateral::position_farm::admit_target_farm_configuration(
        farm_config,
        super::collateral::position_farm::FarmConfigOrder::CollateralThenDebt,
    ) {
        return Err(match failure {
            super::collateral::position_farm::ContractFailure::TargetDebtFarmUnsupported => {
                WriteErrorCode::UnsupportedOperation
            }
            _ => WriteErrorCode::CollateralStakedInFarm,
        });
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

fn discover_deposit_obligation(
    source: &mut dyn KlendAccountSource,
    request: &DepositDiscoveryRequest,
) -> Result<ObligationResolution, WriteErrorCode> {
    let program_id = expected_program(&request.program_id)?;
    let market_key = parse_pubkey(&request.market)?;
    ensure_market(source, &program_id, &request.market)?;
    if let Some(requested) = &request.requested_obligation {
        let _ = load_obligation(
            source,
            &program_id,
            requested,
            &request.wallet,
            &request.market,
            WriteErrorCode::ObligationDiscoveryIncomplete,
        )?;
        return ObligationResolution::use_existing(requested.clone()).map_err(|_| code());
    }
    let owner_filter = obligation_owner_filter(&request.wallet);
    let market_filter = obligation_market_filter(&request.market);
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
        match source.scan_program_accounts(&query) {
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
                        if !seen_cursors.insert(next.clone())
                            || pages >= super::collateral::MAX_SCAN_PAGES
                        {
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
    let owner = wallet_pubkey(&request.wallet);
    let pda = derive_vanilla_obligation_pda(&program_id, &owner, &market_key)?;
    let pda_address = account_of(&pda);
    ensure_pda_available(
        source,
        &pda_address,
        WriteErrorCode::ObligationDiscoveryIncomplete,
    )?;
    let (_, create_user_metadata) = load_user_metadata_state(source, &program_id, &request.wallet)?;
    ObligationResolution::create_new_vanilla(pda_address, create_user_metadata).map_err(|_| code())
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
    let resolution = discover_deposit_obligation(source, request)?;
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
    source_balance_after: u64,
    previous_collateral: u64,
    resulting_collateral: u64,
    previous_debt_sf: u128,
    asset_market_value_sf: u128,
    has_existing_obligation: bool,
    new_collateral_market_value_sf: u128,
    min_net_value_sf: u128,
    old_total_bf_debt_sf: u128,
    old_deposited_value_sf: u128,
    new_total_deposited_sf: u128,
}

impl DepositTerms {
    fn admission_facts(
        &self,
        requested_liquidity: u64,
        creates_new_obligation: bool,
    ) -> Result<DepositCollateralFacts, WriteErrorCode> {
        DepositCollateralFacts::new(
            requested_liquidity,
            self.actual_liquidity,
            self.minted_collateral,
            self.source_balance_before,
            self.source_balance_after,
            self.previous_collateral,
            self.resulting_collateral,
            self.asset_market_value_sf,
            self.has_existing_obligation,
            creates_new_obligation,
            self.new_collateral_market_value_sf,
            self.min_net_value_sf,
            self.old_total_bf_debt_sf,
            self.old_deposited_value_sf,
            self.new_total_deposited_sf,
        )
        .map_err(|_| code())
    }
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

    let asset_mv = market_value_sf(actual, reserve.market_price_sf, reserve.mint_decimals)
        .map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
    let previous_collateral;
    let previous_debt_sf;
    let has_existing_obligation = obligation.is_some();
    let mut new_collateral_market_value_sf = 0u128;
    let mut min_net_value_sf_value = 0u128;
    let mut old_total_bf_debt_sf = 0u128;
    let mut old_deposited_value_sf = 0u128;
    let mut new_total_deposited_sf = 0u128;
    if let Some(obligation) = obligation {
        if super::collateral::position_farm::admit_stale_obligation(obligation.stale, false)
            .is_err()
        {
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
        let existing_deposit = obligation
            .deposits
            .iter()
            .find(|deposit| deposit.reserve == target_address);
        let previous_collateral_mv = existing_deposit.map_or(0, |deposit| deposit.market_value_sf);
        new_collateral_market_value_sf = previous_collateral_mv
            .checked_add(asset_mv)
            .ok_or(WriteErrorCode::AmountOutOfBounds)?;
        min_net_value_sf_value = if market.min_net_value_in_obligation_sf == 0 {
            min_net_value_sf()
        } else {
            market.min_net_value_in_obligation_sf
        };
        old_deposited_value_sf = obligation.deposited_value_sf;
        old_total_bf_debt_sf = obligation.borrow_factor_adjusted_debt_value_sf;
        new_total_deposited_sf = obligation
            .deposited_value_sf
            .checked_add(asset_mv)
            .ok_or(WriteErrorCode::AmountOutOfBounds)?;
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
    let _ = (program_id, market_address, obligation_address);
    Ok(DepositTerms {
        minted_collateral: minted,
        actual_liquidity: actual,
        source_ata,
        source_balance_before: source_balance,
        source_balance_after: source_balance.saturating_sub(actual),
        previous_collateral,
        resulting_collateral,
        previous_debt_sf,
        asset_market_value_sf: asset_mv,
        has_existing_obligation,
        new_collateral_market_value_sf,
        min_net_value_sf: min_net_value_sf_value,
        old_total_bf_debt_sf,
        old_deposited_value_sf,
        new_total_deposited_sf,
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
    let source_balance_after = terms.source_balance_after;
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
    let admission = terms.admission_facts(request.requested_liquidity, false)?;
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
        admission,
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
    let admission = terms.admission_facts(request.requested_liquidity, false)?;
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
        admission,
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
    let admission = terms.admission_facts(request.requested_liquidity, true)?;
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
        admission,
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
