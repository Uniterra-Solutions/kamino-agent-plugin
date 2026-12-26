#![allow(dead_code)]

//! T14 KLend collateral withdrawal planning.
//!
//! A verified position (T11) plus oracle observations and the destination
//! token account observation become a canonical v2 [`PositionPlan`]. The plan
//! always withdraws an explicit cToken quantity; `--all` resolves to the
//! position's full cToken balance at planning time and never uses the vendor
//! `u64::MAX` auto-shrink branch. With debt present the max-LTV and
//! post-withdraw health checks reject an unsafe full withdrawal instead of
//! silently reducing the amount.
//!
//! Reused T11 primitives: [`VerifiedPosition`], [`refresh_position`],
//! [`build_single_v2_instructions`] and vendor fixed-point conversion/health
//! checks. This module adds only the withdraw-specific main instruction,
//! destination ATA handling and quote/risk projection.

use std::collections::{BTreeMap, BTreeSet};

use kamino_agent_data::position::{
    PositionAction, PositionFeeBreakdown, PositionPlan, PositionPolicy, PositionQuote,
    PositionRisk, PositionRiskValues, PositionTargetView, PositionWithdrawQuote, RiskRatioReason,
    WithdrawAmount,
};
use kamino_agent_data::shapes::{
    AccountId, ChainAccount, ExactDecimal, MintId, Scope, WalletAddress,
};
use kamino_agent_data::write::{
    AccountMetaPlan, InstructionKind, InstructionPlan, ObligationResolution, QuoteBounds,
    RentEstimate, WriteErrorCode,
};
use solana_pubkey::Pubkey;

use super::collateral::position_risk::{
    FixedRatio, HealthMetrics, OracleObservation, PositionRefresh, RatioUndefined, RiskError,
    check_post_withdraw_invariants, collateral_to_liquidity_atoms,
    collateral_to_liquidity_fraction_sf, health_metrics, liquidity_fraction_to_market_value_sf,
    reserve_limits,
};
use super::collateral::refresh::{build_single_v2_instructions_refreshed, refresh_position};
use super::collateral::snapshot::VerifiedPosition;
use super::fixed::{
    SCALE_SF, mul_div_ceil_u128, mul_div_u128, percent_to_sf, ratio_decimal,
    scaled_fraction_to_token_amount, sf_mul,
};
use super::layout::DecodedObligation;

#[path = "position_farm/metas.rs"]
mod farm_metas;

const KLEND_PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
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
const SYSVAR_INSTRUCTIONS_ID: &str = "Sysvar1nstructions1111111111111111111111111";
const FARMS_PROGRAM_ID: &str = "FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr";

const COMPUTE_UNIT_LIMIT: u32 = 1_000_000;
const ATA_ACCOUNT_BYTES: u32 = 165;
const COLLATERAL_MINT_DECIMALS: u8 = 6;

const WITHDRAW_V2_DISCRIMINATOR: [u8; 8] = [235, 52, 119, 152, 149, 197, 20, 7];

fn contract() -> WriteErrorCode {
    WriteErrorCode::ContractViolation
}

fn parse_pubkey_text(text: &str) -> Result<Pubkey, WriteErrorCode> {
    text.parse::<Pubkey>().map_err(|_| contract())
}

fn parse_pubkey(account: &AccountId) -> Result<Pubkey, WriteErrorCode> {
    parse_pubkey_text(account.as_str())
}

fn account_of(pubkey: &Pubkey) -> AccountId {
    AccountId::new(pubkey.to_string())
}

fn meta(
    address: &Pubkey,
    is_signer: bool,
    is_writable: bool,
) -> Result<AccountMetaPlan, WriteErrorCode> {
    AccountMetaPlan::new(account_of(address), is_signer, is_writable).map_err(|_| contract())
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
    InstructionPlan::new(kind, account_of(program_id), accounts, data).map_err(|_| contract())
}

fn token_program_pubkey() -> Pubkey {
    Pubkey::new_from_array(TOKEN_PROGRAM_BYTES)
}

fn token_2022_program_pubkey() -> Pubkey {
    Pubkey::new_from_array(TOKEN_2022_PROGRAM_BYTES)
}

fn validated_liquidity_token_program(
    reserve_token_program: Option<&str>,
) -> Result<Pubkey, WriteErrorCode> {
    let key = parse_pubkey_text(reserve_token_program.ok_or_else(contract)?)?;
    if key != token_program_pubkey() && key != token_2022_program_pubkey() {
        return Err(contract());
    }
    Ok(key)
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

fn wallet_token_account_amount(
    data: &[u8],
    token_program: &Pubkey,
    mint: &Pubkey,
    wallet: &Pubkey,
) -> Result<u64, WriteErrorCode> {
    // Base SPL/Token-2022 token account layout: 165 bytes. Tokens with
    // unsupported extensions (longer accounts) are rejected instead of being
    // guessed at.
    if data.len() != ATA_ACCOUNT_BYTES as usize {
        return Err(WriteErrorCode::DestinationTokenAccountUnavailable);
    }
    let account_mint = Pubkey::try_from(&data[..32])
        .map_err(|_| WriteErrorCode::DestinationTokenAccountUnavailable)?;
    let account_owner = Pubkey::try_from(&data[32..64])
        .map_err(|_| WriteErrorCode::DestinationTokenAccountUnavailable)?;
    if account_mint != *mint || account_owner != *wallet {
        return Err(WriteErrorCode::DestinationTokenAccountUnavailable);
    }
    // state: 0 = uninitialized, 1 = initialized, 2 = frozen.
    if data[108] != 1 {
        return Err(WriteErrorCode::DestinationTokenAccountUnavailable);
    }
    let _ = token_program;
    Ok(u64::from_le_bytes(data[64..72].try_into().map_err(
        |_| WriteErrorCode::DestinationTokenAccountUnavailable,
    )?))
}

fn risk_code(error: RiskError) -> WriteErrorCode {
    match error {
        RiskError::ReserveStale => WriteErrorCode::ReserveStale,
        RiskError::ObligationStale => WriteErrorCode::ObligationStale,
        RiskError::InsufficientLiquidity => WriteErrorCode::InsufficientLiquidity,
        RiskError::WithdrawalCapReached => WriteErrorCode::WithdrawalCapReached,
        RiskError::NetValueRemainingTooSmall => WriteErrorCode::NetValueRemainingTooSmall,
        RiskError::LiabilitiesBiggerThanAssets => WriteErrorCode::LiabilitiesBiggerThanAssets,
        RiskError::WorseLtvThanUnhealthyLtv => WriteErrorCode::WorseLtvThanUnhealthyLtv,
        RiskError::WorseLtvBlocked => WriteErrorCode::WorseLtvBlocked,
        RiskError::ObligationInObsoleteReserve => WriteErrorCode::ObligationInObsoleteReserve,
        RiskError::InvalidElevationGroup
        | RiskError::InconsistentElevationGroup
        | RiskError::ElevationGroupHasAnotherDebtReserve
        | RiskError::ElevationGroupDebtReserveAsCollateral
        | RiskError::ElevationGroupBorrowLimitExceeded
        | RiskError::ElevationGroupNewLoansDisabled
        | RiskError::ObligationCollateralExceedsElevationGroupLimit => {
            WriteErrorCode::InconsistentElevationGroup
        }
        _ => WriteErrorCode::SimulationFailed,
    }
}

fn sf_decimal(sf: u128) -> Result<ExactDecimal, WriteErrorCode> {
    ratio_decimal(sf, SCALE_SF).ok_or(WriteErrorCode::AmountOutOfBounds)
}

fn ratio_decimal_exact(ratio: FixedRatio) -> Result<ExactDecimal, WriteErrorCode> {
    ratio_decimal(ratio.numerator, ratio.denominator).ok_or(WriteErrorCode::AmountOutOfBounds)
}

fn risk_values(metrics: &HealthMetrics) -> Result<PositionRiskValues, WriteErrorCode> {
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
    .map_err(|_| contract())
}

fn target_debt_decimal(
    obligation: &DecodedObligation,
    reserve_address: &str,
    liquidity_decimals: u8,
) -> Result<ExactDecimal, WriteErrorCode> {
    if let Some(borrow) = obligation
        .borrows
        .iter()
        .find(|borrow| borrow.reserve == reserve_address)
    {
        scaled_fraction_to_token_amount(borrow.borrowed_amount_sf, liquidity_decimals)
            .map_err(|_| WriteErrorCode::AmountOutOfBounds)
    } else {
        ExactDecimal::parse("0").map_err(|_| contract())
    }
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

#[allow(clippy::too_many_arguments)]
fn withdraw_v2_instruction(
    program_id: &Pubkey,
    wallet: &Pubkey,
    obligation: &Pubkey,
    market: &Pubkey,
    market_authority: &Pubkey,
    reserve_key: &Pubkey,
    reserve: &super::layout::DecodedReserve,
    token_program: &Pubkey,
    destination_liquidity: &Pubkey,
    collateral_amount: u64,
) -> Result<InstructionPlan, WriteErrorCode> {
    let liquidity_mint = parse_pubkey_text(&reserve.mint)?;
    let collateral_supply = parse_pubkey_text(
        reserve
            .collateral_supply_vault
            .as_deref()
            .ok_or_else(contract)?,
    )?;
    let collateral_mint =
        parse_pubkey_text(reserve.collateral_mint.as_deref().ok_or_else(contract)?)?;
    let liquidity_supply = parse_pubkey_text(&reserve.supply_vault)?;
    let token_program_legacy = token_program_pubkey();
    let sysvar_instructions = parse_pubkey_text(SYSVAR_INSTRUCTIONS_ID)?;
    let sensitive = [
        *wallet,
        *obligation,
        *market,
        *market_authority,
        *reserve_key,
        liquidity_mint,
        collateral_supply,
        collateral_mint,
        liquidity_supply,
        *destination_liquidity,
        token_program_legacy,
        *token_program,
        sysvar_instructions,
    ];
    let action =
        PositionAction::withdraw_collateral(collateral_amount.max(1)).map_err(|_| contract())?;
    let farm = farm_metas::derive_v2_farm_metas(
        action,
        reserve.farm_collateral.as_deref(),
        reserve.farm_debt.as_deref(),
        obligation,
        program_id,
        &sensitive,
    )
    .map_err(farm_metas::FarmMetaError::write_error)?;
    let farm_accounts = farm.account_metas(program_id).map_err(|_| contract())?;
    farm_metas::validate_v2_farm_accounts(
        action,
        &farm_accounts,
        obligation,
        program_id,
        &sensitive,
    )
    .map_err(farm_metas::FarmMetaError::write_error)?;
    let [farm_user, farm_farm, farm_program] = farm_accounts;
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
            farm_user,
            farm_farm,
            farm_program,
        ],
        data,
    )
}

/// Rent and wallet-balance facts supplied by the Host for one withdraw plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WithdrawRentContext {
    pub(crate) ata_rent: Option<RentEstimate>,
    pub(crate) wallet_sol_balance: Option<u64>,
}

/// Inputs for planning one withdrawal against an already verified position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WithdrawPlanRequest {
    pub(crate) scope: Scope,
    pub(crate) wallet: WalletAddress,
    pub(crate) market: AccountId,
    pub(crate) reserve: AccountId,
    pub(crate) action: WithdrawAmount,
    pub(crate) policy: PositionPolicy,
    pub(crate) observations: BTreeMap<String, Vec<OracleObservation>>,
    /// Confirmed destination token account when it already exists. `None`
    /// means the wallet's canonical ATA was confirmed missing and must be
    /// created in the same transaction with its rent disclosed.
    pub(crate) destination_account: Option<ChainAccount>,
    pub(crate) rent: WithdrawRentContext,
}

fn projected_allowed_borrow_value(
    verified: &VerifiedPosition,
    refresh: &PositionRefresh,
    target_address: &str,
    new_collateral_mv: u128,
) -> Result<u128, WriteErrorCode> {
    let mut sum = 0u128;
    for deposit in &refresh.obligation.deposits {
        let market_value = if deposit.reserve == target_address {
            new_collateral_mv
        } else {
            deposit.market_value_sf
        };
        let reserve = refresh
            .reserves
            .iter()
            .find(|entry| entry.address == deposit.reserve)
            .ok_or(WriteErrorCode::ReserveNotFound)?;
        let ltv_pct = match &refresh.elevation_group {
            Some(group) => group.ltv_pct,
            None => reserve.reserve.loan_to_value_pct,
        };
        let ltv_sf =
            percent_to_sf(u32::from(ltv_pct)).map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
        let contribution =
            sf_mul(market_value, ltv_sf).map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
        sum = sum
            .checked_add(contribution)
            .ok_or(WriteErrorCode::AmountOutOfBounds)?;
    }
    let global = u128::from(verified.market.global_allowed_borrow_value)
        .checked_mul(SCALE_SF)
        .ok_or(WriteErrorCode::AmountOutOfBounds)?;
    Ok(sum.min(global))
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

fn ensure_plan_bounds(
    plan: &PositionPlan,
    wallet: &AccountId,
    max_transaction_bytes: u32,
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
                if key != wallet.as_str() {
                    return Err(contract());
                }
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
    if signers.len() != 1 || !signers.contains(wallet.as_str()) {
        return Err(contract());
    }
    if accounts.len() > 256 || signers.len() > 255 {
        return Err(WriteErrorCode::TransactionTooLarge);
    }
    // Conservative versioned (v0) transaction size with zero lookup tables.
    let static_keys = accounts.len();
    let mut size = 1usize; // version prefix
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
    size += 1; // zero lookup tables
    let signature_count = signers.len();
    size += shortvec_len(signature_count) + signature_count * 64;
    if size > max_transaction_bytes as usize {
        return Err(WriteErrorCode::TransactionTooLarge);
    }
    Ok(())
}

/// Plan one canonical withdraw-collateral transaction from a verified
/// position. The returned plan carries the quote, full-position before/after
/// risk, rent and policy, and the exact refresh prefix plus one withdraw V2
/// instruction. No signing or submission happens here.
pub(crate) fn plan_withdraw(
    verified: &VerifiedPosition,
    request: &WithdrawPlanRequest,
) -> Result<PositionPlan, WriteErrorCode> {
    let refresh = refresh_position(verified, &request.observations).map_err(risk_code)?;
    plan_withdraw_with_refresh(verified, &refresh, request)
}

pub(crate) fn plan_withdraw_with_refresh(
    verified: &VerifiedPosition,
    refresh: &PositionRefresh,
    request: &WithdrawPlanRequest,
) -> Result<PositionPlan, WriteErrorCode> {
    if verified.obligation.owner != request.wallet.as_str() {
        return Err(WriteErrorCode::ObligationOwnerMismatch);
    }
    if verified.market_address != request.market {
        return Err(WriteErrorCode::ObligationMarketMismatch);
    }
    if verified.target_reserve != request.reserve {
        return Err(WriteErrorCode::ReserveNotFound);
    }
    let program_id = verified.program_id;
    if program_id.to_string() != KLEND_PROGRAM_ID {
        return Err(contract());
    }
    let wallet_key = Pubkey::new_from_array(request.wallet.bytes());
    let market_key = parse_pubkey(&verified.market_address)?;
    let obligation_key = parse_pubkey(&verified.obligation_address)?;
    let reserve_key = parse_pubkey(&verified.target_reserve)?;

    // Vendor rejects an active withdraw reserve when the stored obligation
    // tracks obsolete reserves, before any price/health calculation.
    let stored_target = verified
        .reserve(verified.target_reserve.as_str())
        .ok_or(WriteErrorCode::ReserveNotFound)?;
    if (verified.obligation.num_obsolete_deposit_reserves > 0
        || verified.obligation.num_obsolete_borrow_reserves > 0)
        && stored_target.reserve.status == 0
    {
        return Err(WriteErrorCode::ObligationInObsoleteReserve);
    }
    let target_reserve = refresh
        .reserves
        .iter()
        .find(|entry| entry.address == verified.target_reserve.as_str())
        .ok_or(WriteErrorCode::ReserveNotFound)?;
    let reserve = &target_reserve.reserve;
    if (refresh.obligation.num_obsolete_deposit_reserves > 0
        || refresh.obligation.num_obsolete_borrow_reserves > 0)
        && reserve.status == 0
    {
        return Err(WriteErrorCode::ObligationInObsoleteReserve);
    }
    let token_program = validated_liquidity_token_program(reserve.token_program.as_deref())?;
    let liquidity_mint = parse_pubkey_text(&reserve.mint)?;

    let deposit_index = refresh
        .obligation
        .deposits
        .iter()
        .position(|deposit| deposit.reserve == verified.target_reserve.as_str())
        .ok_or(WriteErrorCode::ObligationCollateralEmpty)?;
    let deposited = refresh.obligation.deposits[deposit_index].deposited_certificate_atoms;
    if deposited == 0 {
        return Err(WriteErrorCode::ObligationCollateralEmpty);
    }
    let actual_collateral = match request.action {
        WithdrawAmount::Collateral(value) => {
            let value = value.get();
            if value > deposited {
                return Err(WriteErrorCode::InsufficientAmount);
            }
            value
        }
        WithdrawAmount::All => deposited,
    };
    if actual_collateral == 0 {
        return Err(WriteErrorCode::ObligationCollateralEmpty);
    }

    let expected_liquidity =
        collateral_to_liquidity_atoms(reserve, actual_collateral).map_err(risk_code)?;
    if expected_liquidity == 0 {
        return Err(WriteErrorCode::InsufficientAmount);
    }

    let deposit_market_value = refresh.obligation.deposits[deposit_index].market_value_sf;
    let (max_ltv_pct, liquidation_threshold_pct) = match &refresh.elevation_group {
        Some(group) => (group.ltv_pct, group.liquidation_threshold_pct),
        None => (reserve.loan_to_value_pct, reserve.liquidation_threshold_pct),
    };
    let has_borrows = !refresh.obligation.borrows.is_empty();
    if has_borrows {
        if refresh.obligation.deposited_value_sf == 0 {
            // Vendor `ObligationDepositsZero`; surface as a plan-time failure.
            return Err(WriteErrorCode::SimulationFailed);
        }
        let allowed = refresh.obligation.allowed_borrow_value_sf;
        let debt = refresh.obligation.borrow_factor_adjusted_debt_value_sf;
        let max_withdraw_value = if allowed <= debt {
            0
        } else if max_ltv_pct == 0 {
            deposit_market_value
        } else {
            mul_div_u128(allowed - debt, 100, u128::from(max_ltv_pct))
                .map_err(|_| WriteErrorCode::AmountOutOfBounds)?
        };
        if max_withdraw_value == 0 {
            return Err(WriteErrorCode::WithdrawWouldViolateHealth);
        }
        // Vendor uses `Fraction::from(amount).div_ceil(deposited)` for explicit
        // amounts. `--all` is fixed to the exact full cToken balance here, so
        // its ratio is exactly one and never shrinks to a safe maximum.
        let withdraw_ratio_sf = if actual_collateral == deposited {
            SCALE_SF
        } else {
            mul_div_ceil_u128(
                u128::from(actual_collateral),
                SCALE_SF,
                u128::from(deposited),
            )
            .map_err(|_| WriteErrorCode::AmountOutOfBounds)?
        };
        let withdraw_value_sf = sf_mul(deposit_market_value, withdraw_ratio_sf)
            .map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
        // MaxLtv branch: strict greater-than; equality passes.
        if withdraw_value_sf > max_withdraw_value {
            return Err(WriteErrorCode::WithdrawWouldViolateHealth);
        }
    }

    // Post-withdraw invariants (vendor `post_withdraw_obligation_invariants`).
    let liquidity_fraction_sf =
        collateral_to_liquidity_fraction_sf(reserve, actual_collateral).map_err(risk_code)?;
    let asset_market_value = liquidity_fraction_to_market_value_sf(
        liquidity_fraction_sf,
        reserve.market_price_sf,
        reserve.mint_decimals,
    )
    .map_err(risk_code)?;
    let new_collateral_market_value = deposit_market_value
        .checked_sub(asset_market_value)
        .ok_or(WriteErrorCode::AmountOutOfBounds)?;
    let new_total_deposited = refresh
        .obligation
        .deposited_value_sf
        .checked_sub(asset_market_value)
        .ok_or(WriteErrorCode::AmountOutOfBounds)?;
    let min_net_value = verified.market.min_net_value_in_obligation_sf;
    if deposit_market_value != 0
        && new_collateral_market_value > 0
        && new_collateral_market_value < min_net_value
    {
        return Err(WriteErrorCode::NetValueRemainingTooSmall);
    }
    let liquidation_threshold_sf = percent_to_sf(u32::from(liquidation_threshold_pct))
        .map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
    let threshold_reduction = sf_mul(asset_market_value, liquidation_threshold_sf)
        .map_err(|_| WriteErrorCode::AmountOutOfBounds)?;
    let new_unhealthy = refresh
        .obligation
        .unhealthy_borrow_value_sf
        .saturating_sub(threshold_reduction);
    check_post_withdraw_invariants(
        new_total_deposited,
        new_unhealthy,
        refresh.obligation.borrowed_assets_market_value_sf,
        refresh.obligation.borrow_factor_adjusted_debt_value_sf,
    )
    .map_err(risk_code)?;

    // Liquidity, queue and deposit withdrawal cap checks after health checks,
    // matching the vendor handler's withdraw-then-redeem order.
    let limits = reserve_limits(reserve, verified.clock.unix_timestamp).map_err(risk_code)?;
    if expected_liquidity > limits.freely_available_liquidity_atoms {
        if reserve.queued_collateral_amount > 0 {
            return Err(WriteErrorCode::WithdrawQueueRequired);
        }
        return Err(WriteErrorCode::InsufficientLiquidity);
    }
    if expected_liquidity > limits.deposit_withdrawal_cap_remaining_atoms {
        return Err(WriteErrorCode::WithdrawalCapReached);
    }

    // Destination ATA: either validated existing account or create in this
    // transaction with the exact rent for the real account length.
    let destination_ata = derive_ata(&wallet_key, &token_program, &liquidity_mint)?;
    let (destination, requires_ata_creation, before_wallet_liquidity) =
        match &request.destination_account {
            Some(account) => {
                if account.address != account_of(&destination_ata) {
                    return Err(WriteErrorCode::DestinationTokenAccountUnavailable);
                }
                if let Some(slot) = account.slot
                    && slot != verified.observed_slot
                {
                    return Err(contract());
                }
                if account.owner.as_str() != token_program.to_string() {
                    return Err(WriteErrorCode::DestinationTokenAccountUnavailable);
                }
                let amount = wallet_token_account_amount(
                    &account.data,
                    &token_program,
                    &liquidity_mint,
                    &wallet_key,
                )?;
                (destination_ata, false, amount)
            }
            None => (destination_ata, true, 0),
        };
    let after_wallet_liquidity = before_wallet_liquidity
        .checked_add(expected_liquidity)
        .ok_or(WriteErrorCode::AmountOutOfBounds)?;

    let mut rent = Vec::new();
    let total_rent_lamports = if requires_ata_creation {
        let estimate = request
            .rent
            .ata_rent
            .ok_or(WriteErrorCode::RentEstimateUnavailable)?;
        if estimate.bytes() != ATA_ACCOUNT_BYTES {
            return Err(WriteErrorCode::RentEstimateUnavailable);
        }
        let lamports = estimate.lamports();
        if lamports > request.policy.rent_bound().max_lamports() {
            return Err(WriteErrorCode::BoundsExceeded);
        }
        if let Some(balance) = request.rent.wallet_sol_balance
            && lamports > balance
        {
            return Err(WriteErrorCode::InsufficientRentBalance);
        }
        rent.push(estimate);
        lamports
    } else {
        0
    };

    let market_authority =
        super::collateral::derive_lending_market_authority(&program_id, &market_key)?;
    let pre_refresh = if requires_ata_creation {
        vec![create_ata_instruction(
            &wallet_key,
            &destination,
            &liquidity_mint,
            &token_program,
        )?]
    } else {
        Vec::new()
    };
    let main_instruction = withdraw_v2_instruction(
        &program_id,
        &wallet_key,
        &obligation_key,
        &market_key,
        &market_authority,
        &reserve_key,
        reserve,
        &token_program,
        &destination,
        actual_collateral,
    )?;
    let instructions =
        build_single_v2_instructions_refreshed(verified, refresh, pre_refresh, main_instruction)?;

    // Project before/after full-position risk.
    let before_metrics = refresh.health_after;
    let allowed_after = projected_allowed_borrow_value(
        verified,
        &refresh,
        verified.target_reserve.as_str(),
        new_collateral_market_value,
    )?;
    let after_metrics = health_metrics(
        new_total_deposited,
        refresh.obligation.borrowed_assets_market_value_sf,
        refresh.obligation.borrow_factor_adjusted_debt_value_sf,
        allowed_after,
        new_unhealthy,
    )
    .map_err(risk_code)?;
    let before_values = risk_values(&before_metrics)?;
    let after_values = risk_values(&after_metrics)?;
    let risk = PositionRisk::new(before_values, after_values);

    let closes_obligation = refresh.obligation.borrows.is_empty()
        && refresh.obligation.deposits.iter().all(|deposit| {
            deposit.reserve == verified.target_reserve.as_str()
                || deposit.deposited_certificate_atoms == 0
        })
        && actual_collateral == deposited;

    let debt_decimal = target_debt_decimal(
        &refresh.obligation,
        verified.target_reserve.as_str(),
        reserve.mint_decimals,
    )?;
    let before_view = PositionTargetView::new(
        deposited,
        debt_decimal.clone(),
        Some(before_wallet_liquidity),
    )
    .map_err(|_| contract())?;
    let after_view = PositionTargetView::new(
        deposited - actual_collateral,
        debt_decimal,
        Some(after_wallet_liquidity),
    )
    .map_err(|_| contract())?;
    let fees =
        PositionFeeBreakdown::new(None, total_rent_lamports, 0, 0, 0, 0).map_err(|_| contract())?;
    let bounds =
        QuoteBounds::new(expected_liquidity, expected_liquidity).map_err(|_| contract())?;
    let quote = PositionWithdrawQuote::new(
        request.action,
        actual_collateral,
        expected_liquidity,
        reserve.mint_decimals,
        COLLATERAL_MINT_DECIMALS,
        bounds,
        before_view,
        after_view,
        fees,
        closes_obligation,
    )
    .map_err(|_| contract())?;
    let resolution = ObligationResolution::use_existing(verified.obligation_address.clone())
        .map_err(|_| contract())?;
    let plan = PositionPlan::new(
        request.scope.clone(),
        request.wallet.clone(),
        request.wallet.clone(),
        request.wallet.clone(),
        verified.market_address.clone(),
        Some(verified.obligation_address.clone()),
        verified.target_reserve.clone(),
        MintId(reserve.mint.clone()),
        PositionAction::Withdraw(request.action),
        resolution,
        instructions,
        COMPUTE_UNIT_LIMIT,
        rent,
        requires_ata_creation,
        PositionQuote::Withdraw(quote),
        risk,
        request.policy,
    )
    .map_err(|_| contract())?;
    ensure_plan_bounds(
        &plan,
        &account_of(&wallet_key),
        request.policy.max_transaction_bytes(),
    )?;
    Ok(plan)
}
