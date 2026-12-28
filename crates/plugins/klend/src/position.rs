//! Single private v2 position planner registry.
//!
//! The four operation planners compiled by T13–T16 stay private; this module
//! is the only registration point. Every action variant is matched
//! exhaustively, unregistered operations return `UnsupportedOperation`, and
//! all registered operations share the same snapshot-to-source adapter, the
//! T11 verified position core, the default policy and the T12 Host session
//! contract. No signing, submission or network access exists here.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::str::FromStr;

use kamino_agent_data::contracts::StopReason;
use kamino_agent_data::oracle::OraclePlanEvidence;
use kamino_agent_data::position::{
    MAX_POSITION_AMOUNT, PlannedPosition, PositionAction, PositionDepositQuote, PositionError,
    PositionFeeBreakdown, PositionPlan, PositionPlanUsage, PositionPolicy, PositionQuote,
    PositionRepayQuote, PositionRequest, PositionRisk, PositionSnapshot, PositionTargetView,
};
use kamino_agent_data::shapes::{
    AccountId, ChainAccount, ExactDecimal, MintId, Scope, Slot, WalletAddress,
};
use kamino_agent_data::write::{
    AccountMetaPlan, FeeBound, InstructionPlan, ObligationResolution, QuoteBounds, RentBound,
    RentEstimate, WriteErrorCode,
};
use solana_pubkey::Pubkey;

use crate::collateral::position_risk::{
    HealthMetrics, OracleObservation, PositionRefresh, PriceStatusFlags, RatioUndefined,
    health_metrics,
};
use crate::collateral::refresh::refresh_position;
use crate::collateral::snapshot::{
    ObservedCreatePosition, ObservedSelection, ObservedSelectionRequest, ObservedVerifiedPosition,
    VerifiedPosition, verify_observed_selection, verify_observed_selection_with_side,
};
use crate::collateral::{
    ATA_ACCOUNT_BYTES, KLEND_PROGRAM_BYTES, derive_ata as derive_ata_key,
    risk_values as shared_risk_values, target_debt_decimal as shared_target_debt_decimal,
    validated_token_program_text,
};
use crate::fixed::SCALE_SF;
use crate::rpc::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};
use crate::{position_borrow, position_deposit, position_repay, position_withdraw};

const ATA_RENT_LAMPORTS: u64 = 2_039_280;

/// The single public planner task handle exported by the KLend plugin.
///
/// The type carries no state and no capability; it deterministically maps a
/// bound `PositionRequest` plus the complete raw `PositionSnapshot` into one
/// canonical `PositionPlan` through the private operation registry.
pub struct PositionPlannerTask;

impl PositionPlannerTask {
    /// Plan one verified v2 position request using the private exhaustive
    /// registry. Unregistered operations return `UnsupportedOperation`.
    pub fn plan(
        &self,
        request: &PositionRequest,
        snapshot: &PositionSnapshot,
    ) -> Result<PositionPlan, PositionError> {
        match registered(request.action()) {
            None => Err(PositionError::from_write(
                WriteErrorCode::UnsupportedOperation,
            )),
            Some(operation) => execute(operation, request, snapshot),
        }
    }
}

/// Plan with explicit oracle evidence and return the plan with its round usage
/// ceiling. This is the single planning core used by `plan_position_input`.
pub(crate) fn plan_with_input(
    input: kamino_agent_data::position::PositionPlanningInput,
) -> Result<PlannedPosition, PositionError> {
    let operation = registered(input.request().action())
        .ok_or_else(|| PositionError::from_write(WriteErrorCode::UnsupportedOperation))?;
    let evidence = input.oracle().clone();
    plan_with_evidence(operation, input.request(), input.snapshot(), &evidence)
}

fn validate_request_snapshot_pair(
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
) -> Result<WalletAddress, PositionError> {
    let wallet = wallet_of(request)?;
    if request.scope() != snapshot.scope() || &wallet != snapshot.wallet() {
        return Err(PositionError::SnapshotIncomplete);
    }
    if request.market() != snapshot.market() || request.reserve() != snapshot.target_reserve() {
        return Err(PositionError::SnapshotIncomplete);
    }
    if let Some(obligation) = request.obligation()
        && snapshot.obligation() != Some(obligation)
    {
        return Err(PositionError::SnapshotIncomplete);
    }
    Ok(wallet)
}
fn replace_selection_observations(
    selection: &mut ObservedSelection,
    observations: BTreeMap<String, Vec<OracleObservation>>,
) {
    match selection {
        ObservedSelection::Existing(observed) => observed.observations = observations,
        ObservedSelection::CreateNew(created) => created.observations = observations,
    }
}

fn plan_with_evidence(
    operation: RegisteredOperation,
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
    evidence: &OraclePlanEvidence,
) -> Result<PlannedPosition, PositionError> {
    validate_request_snapshot_pair(request, snapshot)?;
    let policy = default_policy()?;
    let wallet = wallet_of(request)?;
    let target_requires_referrer_state = matches!(request.action(), PositionAction::Borrow(_));
    let allow_create_new = matches!(request.action(), PositionAction::Deposit(_));
    let mut selection = verify_observed_selection_with_side(
        &ObservedSelectionRequest {
            snapshot,
            wallet: &wallet,
            market: request.market(),
            requested_obligation: request.obligation(),
            target_reserve: request.reserve(),
            target_requires_referrer_state,
            allow_create_new,
        },
        crate::position_oracle::observed_action_side(request, snapshot),
    )?;
    let (observations, evidence_usage) =
        crate::position_oracle::resolve_oracle_evidence(snapshot, &selection, evidence)?;
    let usage = crate::position_oracle::strictest_usage(
        evidence_usage,
        crate::position_oracle::extension_usage_requirement(snapshot, &selection),
    );
    replace_selection_observations(&mut selection, observations);
    let plan = match operation {
        RegisteredOperation::Deposit => {
            plan_deposit_with_selection(request, snapshot, selection, policy)
        }
        RegisteredOperation::Withdraw => {
            plan_withdraw_with_selection(request, snapshot, selection, policy)
        }
        RegisteredOperation::Repay => {
            plan_repay_with_selection(request, snapshot, selection, policy)
        }
        RegisteredOperation::Borrow => {
            plan_borrow_with_selection(request, snapshot, selection, policy)
        }
    }?;
    let plan = normalize_instruction_signers(plan)?;
    Ok(PlannedPosition::new(plan, usage))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RegisteredOperation {
    Deposit,
    Withdraw,
    Repay,
    Borrow,
}

/// Private registry table. The match is exhaustive over `PositionAction`;
/// committing an operation flips exactly one arm in the staged C1–C4 series.
fn registered(action: PositionAction) -> Option<RegisteredOperation> {
    match action {
        PositionAction::Deposit(_) => Some(RegisteredOperation::Deposit),
        PositionAction::Withdraw(_) => Some(RegisteredOperation::Withdraw),
        PositionAction::Repay(_) => Some(RegisteredOperation::Repay),
        PositionAction::Borrow(_) => Some(RegisteredOperation::Borrow),
    }
}

fn execute(
    operation: RegisteredOperation,
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
) -> Result<PositionPlan, PositionError> {
    execute_observed(operation, request, snapshot)
}
fn execute_observed(
    operation: RegisteredOperation,
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
) -> Result<PositionPlan, PositionError> {
    let planned = plan_with_evidence(
        operation,
        request,
        snapshot,
        &OraclePlanEvidence::NoExternalDecode,
    )?;
    if planned.usage() != PositionPlanUsage::ExecuteAllowed {
        return Err(PositionError::UnsupportedConfiguration);
    }
    Ok(planned.plan().clone())
}

/// The vendor-compatible ATA creation helper repeats the wallet as both payer
/// and owner (signer and readonly). The T07 compile core rejects per-instruction
/// duplicate keys that disagree on the signer flag, while Solana's message
/// header has one global signer bit for a key. Normalize duplicate occurrences
/// within each instruction to the union of their signer flags so the canonical
/// plan compiles without changing instruction accounts or semantics.
fn normalize_instruction_signers(plan: PositionPlan) -> Result<PositionPlan, PositionError> {
    let mut rebuilt = Vec::with_capacity(plan.instructions().len());
    for instruction in plan.instructions() {
        let mut signers: BTreeMap<AccountId, bool> = BTreeMap::new();
        for meta in instruction.accounts() {
            let entry = signers.entry(meta.address().clone()).or_insert(false);
            *entry |= meta.is_signer();
        }
        let mut accounts = Vec::with_capacity(instruction.accounts().len());
        for meta in instruction.accounts() {
            let signer = *signers
                .get(meta.address())
                .ok_or_else(|| write_error(WriteErrorCode::ContractViolation))?;
            accounts.push(
                AccountMetaPlan::new(meta.address().clone(), signer, meta.is_writable())
                    .map_err(|_| write_error(WriteErrorCode::ContractViolation))?,
            );
        }
        rebuilt.push(
            InstructionPlan::new(
                instruction.kind(),
                instruction.program_id().clone(),
                accounts,
                instruction.data().to_vec(),
            )
            .map_err(|_| write_error(WriteErrorCode::ContractViolation))?,
        );
    }
    PositionPlan::new(
        plan.scope().clone(),
        plan.wallet().clone(),
        plan.payer().clone(),
        plan.signer().clone(),
        plan.market().clone(),
        plan.obligation().cloned(),
        plan.reserve().clone(),
        plan.liquidity_mint().clone(),
        plan.action(),
        plan.obligation_resolution().clone(),
        rebuilt,
        plan.compute_unit_limit(),
        plan.rent().to_vec(),
        plan.requires_ata_creation(),
        plan.quote().clone(),
        plan.risk().clone(),
        plan.policy(),
    )
    .map_err(|_| write_error(WriteErrorCode::ContractViolation))
}

fn refresh_position_checked(
    position: &VerifiedPosition,
    observations: &BTreeMap<String, Vec<OracleObservation>>,
) -> Result<PositionRefresh, PositionError> {
    let refreshed = refresh_position(position, observations).map_err(map_observed_risk)?;
    for entry in &refreshed.reserves {
        if !PriceStatusFlags::from_bits_truncate(entry.reserve.price_status)
            .contains(PriceStatusFlags::ALL_CHECKS)
        {
            return Err(PositionError::PriceInvalid);
        }
    }
    Ok(refreshed)
}

fn default_policy() -> Result<PositionPolicy, PositionError> {
    PositionPolicy::new(
        FeeBound::new(5_000).map_err(|_| contract())?,
        RentBound::new(10_000_000).map_err(|_| contract())?,
    )
    .map_err(|_| contract())
}

fn contract() -> PositionError {
    PositionError::from_write(WriteErrorCode::ContractViolation)
}

fn write_error(code: WriteErrorCode) -> PositionError {
    PositionError::from_write(code)
}
/// In-memory `KlendAccountSource` backed only by the confirmed raw accounts in
/// the Host snapshot. Missing accounts are explicit `NotFound`; nothing is
/// fetched from a second endpoint.
struct SnapshotSource {
    accounts: BTreeMap<String, ChainAccount>,
    slot: Slot,
}

impl SnapshotSource {
    fn from_snapshot(snapshot: &PositionSnapshot) -> Result<Self, PositionError> {
        let slot = snapshot.chain().slot();
        let mut accounts = BTreeMap::new();
        for account in snapshot.accounts() {
            let chain_account = ChainAccount {
                address: account.address().clone(),
                owner: account.owner().clone(),
                data: account.data().to_vec(),
                slot: Some(slot),
            };
            if let Some(existing) = accounts.insert(
                account.address().as_str().to_string(),
                chain_account.clone(),
            ) {
                if existing.owner != chain_account.owner
                    || existing.data != chain_account.data
                    || existing.slot != chain_account.slot
                {
                    return Err(PositionError::SnapshotIncomplete);
                }
            }
        }
        Ok(Self { accounts, slot })
    }
}

impl KlendAccountSource for SnapshotSource {
    fn scan_program_accounts(&mut self, _query: &AccountScanQuery) -> ScanPage {
        let mut accounts = Vec::new();
        for account in self.accounts.values() {
            if account.owner.as_str() != klend_program_text().as_str() {
                continue;
            }
            if crate::layout::decode_obligation(&account.data).is_ok() {
                accounts.push(account.clone());
            }
        }
        ScanPage::Page {
            accounts,
            next_cursor: None,
            context_slot: Some(self.slot),
        }
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        match self.accounts.get(address.as_str()) {
            Some(account) => AccountResponse::Found(account.clone()),
            None => AccountResponse::NotFound {
                context_slot: Some(self.slot),
            },
        }
    }
}

fn wallet_of(request: &PositionRequest) -> Result<WalletAddress, PositionError> {
    request
        .wallet()
        .cloned()
        .ok_or(PositionError::UnsupportedConfiguration)
}

fn klend_program_text() -> String {
    Pubkey::new_from_array(KLEND_PROGRAM_BYTES).to_string()
}

fn program_account() -> AccountId {
    AccountId::new(klend_program_text())
}
fn derive_ata(
    owner: &WalletAddress,
    token_program: &Pubkey,
    mint: &Pubkey,
) -> Result<Pubkey, PositionError> {
    let owner = Pubkey::new_from_array(owner.bytes());
    derive_ata_key(&owner, token_program, mint).map_err(|_| contract())
}

fn parse_pubkey_text(text: &str) -> Result<Pubkey, PositionError> {
    Pubkey::from_str(text).map_err(|_| contract())
}

fn validated_token_program(
    reserve: &crate::layout::DecodedReserve,
) -> Result<Pubkey, PositionError> {
    validated_token_program_text(reserve.token_program.as_deref()).map_err(|_| contract())
}

fn map_risk_code(error: crate::collateral::position_risk::RiskError) -> WriteErrorCode {
    use crate::collateral::position_risk::RiskError as R;
    use WriteErrorCode as W;
    match error {
        R::PriceNotValid | R::InvalidOracleConfig | R::InvalidTwapConfig => W::SimulationFailed,
        R::InvalidPriceExponent(_) => W::SimulationFailed,
        R::ReserveStale => W::ReserveStale,
        R::ObligationStale => W::ObligationStale,
        R::WithdrawalCapReached => W::WithdrawalCapReached,
        R::NetValueRemainingTooSmall => W::NetValueRemainingTooSmall,
        R::WorseLtvBlocked => W::WorseLtvBlocked,
        R::WorseLtvThanUnhealthyLtv => W::WorseLtvThanUnhealthyLtv,
        R::LiabilitiesBiggerThanAssets => W::LiabilitiesBiggerThanAssets,
        R::ObligationInObsoleteReserve => W::ObligationInObsoleteReserve,
        R::InsufficientLiquidity => W::InsufficientLiquidity,
        _ => W::SimulationFailed,
    }
}

fn map_risk(error: crate::collateral::position_risk::RiskError) -> PositionError {
    write_error(map_risk_code(error))
}
fn zero_decimal() -> Result<ExactDecimal, PositionError> {
    ExactDecimal::parse("0").map_err(|_| contract())
}

fn liquidity_decimals(reserve: &crate::layout::DecodedReserve) -> u8 {
    reserve.mint_decimals
}

fn apply_deposit_risk(
    before: HealthMetrics,
    market: &crate::layout::DecodedMarket,
    reserve: &crate::layout::DecodedReserve,
    elevation_group: Option<&crate::layout::DecodedElevationGroup>,
    actual_liquidity: u64,
) -> Result<PositionRisk, PositionError> {
    let asset_mv = crate::fixed::market_value_sf(
        actual_liquidity,
        reserve.market_price_sf,
        reserve.mint_decimals,
    )
    .map_err(|_| write_error(WriteErrorCode::AmountOutOfBounds))?;
    let (ltv_pct, liquidation_threshold_pct) = match elevation_group {
        Some(group) => (group.ltv_pct, group.liquidation_threshold_pct),
        None => (reserve.loan_to_value_pct, reserve.liquidation_threshold_pct),
    };
    let ltv_sf = crate::fixed::percent_to_sf(u32::from(ltv_pct))
        .map_err(|_| write_error(WriteErrorCode::AmountOutOfBounds))?;
    let liquidation_sf = crate::fixed::percent_to_sf(u32::from(liquidation_threshold_pct))
        .map_err(|_| write_error(WriteErrorCode::AmountOutOfBounds))?;
    let global_allowed = u128::from(market.global_allowed_borrow_value)
        .checked_mul(SCALE_SF)
        .ok_or_else(|| write_error(WriteErrorCode::AmountOutOfBounds))?;
    let allowed_increment = crate::fixed::sf_mul(asset_mv, ltv_sf)
        .map_err(|_| write_error(WriteErrorCode::AmountOutOfBounds))?;
    let allowed_after = if before.allowed_borrow_value_sf >= global_allowed {
        global_allowed
    } else {
        before
            .allowed_borrow_value_sf
            .checked_add(allowed_increment)
            .ok_or_else(|| write_error(WriteErrorCode::AmountOutOfBounds))?
            .min(global_allowed)
    };
    let unhealthy_increment = crate::fixed::sf_mul(asset_mv, liquidation_sf)
        .map_err(|_| write_error(WriteErrorCode::AmountOutOfBounds))?;
    let unhealthy_after = before
        .unhealthy_borrow_value_sf
        .checked_add(unhealthy_increment)
        .ok_or_else(|| write_error(WriteErrorCode::AmountOutOfBounds))?;
    let deposited_after = before
        .deposited_value_sf
        .checked_add(asset_mv)
        .ok_or_else(|| write_error(WriteErrorCode::AmountOutOfBounds))?;
    let after = health_metrics(
        deposited_after,
        before.borrowed_assets_market_value_sf,
        before.borrow_factor_adjusted_debt_value_sf,
        allowed_after,
        unhealthy_after,
    )
    .map_err(map_risk)?;
    let before_values = shared_risk_values(&before).map_err(write_error)?;
    let after_values = shared_risk_values(&after).map_err(write_error)?;
    Ok(PositionRisk::new(before_values, after_values))
}
#[allow(clippy::too_many_arguments)]
fn finish_deposit_plan_with_refresh(
    request: &PositionRequest,
    policy: PositionPolicy,
    wallet: WalletAddress,
    requested: u64,
    deposit_plan: position_deposit::DepositPlan,
    refresh: Option<&PositionRefresh>,
    market: &crate::layout::DecodedMarket,
    reserve: &crate::layout::DecodedReserve,
) -> Result<PositionPlan, PositionError> {
    let reserve_address = deposit_plan.reserve.clone();
    let (collateral_before, debt_before, risk) = match refresh {
        Some(refresh) => {
            let target_debt = shared_target_debt_decimal(
                &refresh.obligation,
                reserve_address.as_str(),
                liquidity_decimals(reserve),
            )
            .map_err(write_error)?;
            let collateral_before = refresh
                .obligation
                .deposits
                .iter()
                .find(|deposit| deposit.reserve == reserve_address.as_str())
                .map_or(0, |deposit| deposit.deposited_certificate_atoms);
            let risk = apply_deposit_risk(
                refresh.health_after,
                market,
                reserve,
                refresh.elevation_group.as_ref(),
                deposit_plan.quote.actual_liquidity,
            )?;
            (collateral_before, target_debt, risk)
        }
        None => {
            let empty = health_metrics(0, 0, 0, 0, 0).map_err(map_risk)?;
            let risk = apply_deposit_risk(
                empty,
                market,
                reserve,
                None,
                deposit_plan.quote.actual_liquidity,
            )?;
            (0, zero_decimal()?, risk)
        }
    };
    let before_view = PositionTargetView::new(
        collateral_before,
        debt_before.clone(),
        Some(deposit_plan.quote.source_balance_before),
    )
    .map_err(|_| contract())?;
    let after_view = PositionTargetView::new(
        deposit_plan.quote.resulting_collateral,
        debt_before,
        Some(deposit_plan.quote.source_balance_after),
    )
    .map_err(|_| contract())?;
    let actual = deposit_plan.quote.actual_liquidity;
    let bounds = deposit_plan
        .quote
        .bounds
        .unwrap_or_else(|| QuoteBounds::new(actual, actual).expect("non-zero actual liquidity"));
    let fees = PositionFeeBreakdown::new(None, deposit_plan.total_rent_lamports, 0, 0, 0, 0)
        .map_err(|_| contract())?;
    let quote = PositionDepositQuote::new(
        deposit_plan.quote.requested_liquidity,
        deposit_plan.quote.actual_liquidity,
        deposit_plan.quote.minted_collateral,
        deposit_plan.quote.liquidity_decimals,
        deposit_plan.quote.collateral_decimals,
        bounds,
        before_view,
        after_view,
        fees,
    )
    .map_err(|_| contract())?;
    PositionPlan::new(
        request.scope().clone(),
        wallet.clone(),
        wallet.clone(),
        wallet,
        deposit_plan.market.clone(),
        Some(deposit_plan.obligation.clone()),
        deposit_plan.reserve.clone(),
        deposit_plan.liquidity_mint.clone(),
        PositionAction::Deposit(
            kamino_agent_data::position::LiquidityN::new(requested).map_err(|_| contract())?,
        ),
        deposit_plan.resolution.clone(),
        deposit_plan.instructions.clone(),
        deposit_plan.compute_unit_limit,
        deposit_plan.rent.clone(),
        deposit_plan.requires_ata_creation,
        PositionQuote::Deposit(quote),
        risk,
        policy,
    )
    .map_err(|_| contract())
}
fn map_observed_risk(error: crate::collateral::position_risk::RiskError) -> PositionError {
    use crate::collateral::position_risk::RiskError as R;
    match error {
        R::PriceNotValid | R::InvalidOracleConfig | R::InvalidTwapConfig => {
            PositionError::PriceInvalid
        }
        R::InvalidPriceExponent(_) => PositionError::PriceInvalid,
        other => map_risk(other),
    }
}
fn plan_deposit_with_selection(
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
    selection: ObservedSelection,
    policy: PositionPolicy,
) -> Result<PositionPlan, PositionError> {
    let wallet = wallet_of(request)?;
    let requested = match request.action() {
        PositionAction::Deposit(amount) => amount.get(),
        _ => return Err(contract()),
    };
    let mut source = SnapshotSource::from_snapshot(snapshot)?;
    let (verified, reserve, market, refresh_for_finish) = match selection {
        ObservedSelection::Existing(ObservedVerifiedPosition {
            position,
            observations,
            ..
        }) => {
            let refresh = refresh_position_checked(&position, &observations)?;
            let target = refresh
                .reserves
                .iter()
                .find(|entry| entry.address == request.reserve().as_str())
                .ok_or_else(|| write_error(WriteErrorCode::ReserveNotFound))?;
            let reserve = target.reserve.clone();
            let market = position.market.clone();
            (
                position_deposit::VerifiedDepositPosition::Existing(position),
                reserve,
                market,
                Some(refresh),
            )
        }
        ObservedSelection::CreateNew(ObservedCreatePosition {
            market_address,
            market,
            wallet: selected_wallet,
            target_reserve_address,
            target_reserve,
            obligation_address,
            user_metadata_address,
            create_user_metadata,
            clock,
            observed_slot,
            observations,
            ..
        }) => {
            let program_id = parse_pubkey_text(klend_program_text().as_str())?;
            let target_address = target_reserve_address.as_str().to_string();
            let target_observations = observations
                .get(&target_address)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let refreshed_target = crate::collateral::refresh::refresh_create_reserve(
                &target_address,
                &target_reserve,
                &market,
                &clock,
                target_observations,
            )
            .map_err(map_observed_risk)?
            .reserve;
            let verified_create = position_deposit::VerifiedCreateDeposit {
                program_id,
                market_address,
                market: market.clone(),
                wallet: selected_wallet,
                target_reserve_address,
                target_reserve: refreshed_target.clone(),
                obligation_address,
                user_metadata_address,
                create_user_metadata,
                clock,
                observed_slot,
            };
            (
                position_deposit::VerifiedDepositPosition::CreateNew(verified_create),
                refreshed_target,
                market,
                None,
            )
        }
    };
    if verified_market(&verified) != *request.market()
        || request.reserve() != &verified_reserve_address(&verified)
    {
        return Err(write_error(WriteErrorCode::ReserveMarketMismatch));
    }
    let token_program = validated_token_program(&reserve)?;
    let liquidity_mint = parse_pubkey_text(&reserve.mint)?;
    let source_ata = derive_ata(&wallet, &token_program, &liquidity_mint)?;
    let source_address = AccountId::new(source_ata.to_string());
    let source_liquidity = match source.get_account(&source_address) {
        AccountResponse::Found(account) => account,
        AccountResponse::NotFound { .. } | AccountResponse::Failed { .. } => {
            return Err(write_error(WriteErrorCode::SourceTokenAccountMissing));
        }
    };
    let rent = position_deposit::DepositRentContext {
        wallet_sol_balance: None,
        user_metadata_rent: None,
        obligation_rent: None,
        rent_bound: policy.rent_bound(),
    };
    let plan_request = position_deposit::DepositPlanRequest {
        requested_liquidity: requested,
        source_liquidity,
        rent,
        quote_bounds: None,
    };
    let deposit_plan = position_deposit::plan_deposit_with_refresh(
        &verified,
        refresh_for_finish.as_ref(),
        &plan_request,
    )
    .map_err(write_error)?;
    finish_deposit_plan_with_refresh(
        request,
        policy,
        wallet,
        requested,
        deposit_plan,
        refresh_for_finish.as_ref(),
        &market,
        &reserve,
    )
}

fn verified_market(verified: &position_deposit::VerifiedDepositPosition) -> AccountId {
    match verified {
        position_deposit::VerifiedDepositPosition::Existing(position) => {
            position.market_address.clone()
        }
        position_deposit::VerifiedDepositPosition::CreateNew(target) => {
            target.market_address.clone()
        }
    }
}

fn verified_reserve_address(verified: &position_deposit::VerifiedDepositPosition) -> AccountId {
    match verified {
        position_deposit::VerifiedDepositPosition::Existing(position) => {
            position.target_reserve.clone()
        }
        position_deposit::VerifiedDepositPosition::CreateNew(target) => {
            target.target_reserve_address.clone()
        }
    }
}
fn plan_withdraw_observed(
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
    policy: PositionPolicy,
) -> Result<PositionPlan, PositionError> {
    let wallet = wallet_of(request)?;
    let selection = verify_observed_selection(&ObservedSelectionRequest {
        snapshot,
        wallet: &wallet,
        market: request.market(),
        requested_obligation: request.obligation(),
        target_reserve: request.reserve(),
        target_requires_referrer_state: false,
        allow_create_new: false,
    })?;
    plan_withdraw_with_selection(request, snapshot, selection, policy)
}

fn plan_withdraw_with_selection(
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
    selection: ObservedSelection,
    policy: PositionPolicy,
) -> Result<PositionPlan, PositionError> {
    let wallet = wallet_of(request)?;
    let action = match request.action() {
        PositionAction::Withdraw(action) => action,
        _ => return Err(contract()),
    };
    let observed = match selection {
        ObservedSelection::Existing(observed) => observed,
        ObservedSelection::CreateNew(_) => {
            return Err(write_error(WriteErrorCode::ObligationNotFound));
        }
    };
    let position = observed.position;
    let observations = observed.observations;
    let refresh = refresh_position_checked(&position, &observations)?;
    let mut source = SnapshotSource::from_snapshot(snapshot)?;
    let target = refresh
        .reserves
        .iter()
        .find(|entry| entry.address == request.reserve().as_str())
        .ok_or_else(|| write_error(WriteErrorCode::ReserveNotFound))?;
    let token_program = validated_token_program(&target.reserve)?;
    let mint = parse_pubkey_text(&target.reserve.mint)?;
    let destination_ata = derive_ata(&wallet, &token_program, &mint)?;
    let destination_address = AccountId::new(destination_ata.to_string());
    let destination_account = match source.get_account(&destination_address) {
        AccountResponse::Found(account) => Some(account),
        AccountResponse::NotFound { .. } => None,
        AccountResponse::Failed { .. } => {
            return Err(write_error(
                WriteErrorCode::DestinationTokenAccountUnavailable,
            ));
        }
    };
    let rent = position_withdraw::WithdrawRentContext {
        ata_rent: Some(
            RentEstimate::new(
                ATA_RENT_LAMPORTS,
                ATA_ACCOUNT_BYTES,
                snapshot.chain().slot(),
            )
            .map_err(|_| contract())?,
        ),
        wallet_sol_balance: None,
    };
    let withdraw_request = position_withdraw::WithdrawPlanRequest {
        scope: request.scope().clone(),
        wallet,
        market: request.market().clone(),
        reserve: request.reserve().clone(),
        action,
        policy,
        observations,
        destination_account,
        rent,
    };
    position_withdraw::plan_withdraw_with_refresh(&position, &refresh, &withdraw_request)
        .map_err(write_error)
}

fn plan_repay_observed(
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
    policy: PositionPolicy,
) -> Result<PositionPlan, PositionError> {
    let wallet = wallet_of(request)?;
    let selection = verify_observed_selection(&ObservedSelectionRequest {
        snapshot,
        wallet: &wallet,
        market: request.market(),
        requested_obligation: request.obligation(),
        target_reserve: request.reserve(),
        target_requires_referrer_state: false,
        allow_create_new: false,
    })?;
    plan_repay_with_selection(request, snapshot, selection, policy)
}

fn plan_repay_with_selection(
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
    selection: ObservedSelection,
    policy: PositionPolicy,
) -> Result<PositionPlan, PositionError> {
    let wallet = wallet_of(request)?;
    let cap = match request.action() {
        PositionAction::Repay(cap) => cap.get(),
        _ => return Err(contract()),
    };
    let observed = match selection {
        ObservedSelection::Existing(observed) => observed,
        ObservedSelection::CreateNew(_) => {
            return Err(write_error(WriteErrorCode::ObligationNotFound));
        }
    };
    let position = observed.position;
    let observations = observed.observations;
    let refresh = refresh_position_checked(&position, &observations)?;
    let mut source = SnapshotSource::from_snapshot(snapshot)?;
    let plan = position_repay::plan_repay_refreshed(&mut source, &position, &refresh, cap)?;
    let target = refresh
        .reserves
        .iter()
        .find(|entry| entry.address == request.reserve().as_str())
        .ok_or_else(|| write_error(WriteErrorCode::ReserveNotFound))?;
    let decimals = target.reserve.mint_decimals;
    let collateral = refresh
        .obligation
        .deposits
        .iter()
        .find(|deposit| deposit.reserve == request.reserve().as_str())
        .map_or(0, |deposit| deposit.deposited_certificate_atoms);
    let debt_before =
        crate::fixed::scaled_fraction_to_token_amount(plan.quote.debt_before_sf, decimals)
            .map_err(|_| write_error(WriteErrorCode::AmountOutOfBounds))?;
    let remaining_debt =
        crate::fixed::scaled_fraction_to_token_amount(plan.quote.remaining_debt_sf, decimals)
            .map_err(|_| write_error(WriteErrorCode::AmountOutOfBounds))?;
    let settled_debt =
        crate::fixed::scaled_fraction_to_token_amount(plan.quote.settled_debt_sf, decimals)
            .map_err(|_| write_error(WriteErrorCode::AmountOutOfBounds))?;
    let before_view = PositionTargetView::new(
        collateral,
        debt_before,
        Some(plan.quote.wallet_liquidity_before),
    )
    .map_err(|_| contract())?;
    let after_view = PositionTargetView::new(
        collateral,
        remaining_debt,
        Some(plan.quote.wallet_liquidity_after),
    )
    .map_err(|_| contract())?;
    let fees =
        PositionFeeBreakdown::new(None, 0, 0, 0, 0, plan.quote.penalty).map_err(|_| contract())?;
    let bounds = QuoteBounds::new(plan.quote.actual_debit, plan.quote.actual_debit)
        .map_err(|_| contract())?;
    let quote = PositionRepayQuote::new(
        plan.quote.requested_cap,
        settled_debt,
        plan.quote.actual_debit,
        plan.quote.penalty,
        bounds,
        before_view,
        after_view,
        fees,
    )
    .map_err(|_| contract())?;
    let risk = PositionRisk::new(
        shared_risk_values(&plan.health_before).map_err(write_error)?,
        shared_risk_values(&plan.health_after).map_err(write_error)?,
    );
    let resolution = ObligationResolution::use_existing(position.obligation_address.clone())
        .map_err(|_| contract())?;
    PositionPlan::new(
        request.scope().clone(),
        wallet.clone(),
        wallet.clone(),
        wallet,
        position.market_address.clone(),
        Some(position.obligation_address.clone()),
        position.target_reserve.clone(),
        MintId(target.reserve.mint.clone()),
        request.action(),
        resolution,
        plan.instructions,
        1_000_000,
        Vec::new(),
        false,
        PositionQuote::Repay(quote),
        risk,
        policy,
    )
    .map_err(|_| contract())
}

fn plan_borrow_observed(
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
    policy: PositionPolicy,
) -> Result<PositionPlan, PositionError> {
    let wallet = wallet_of(request)?;
    let selection = verify_observed_selection(&ObservedSelectionRequest {
        snapshot,
        wallet: &wallet,
        market: request.market(),
        requested_obligation: request.obligation(),
        target_reserve: request.reserve(),
        target_requires_referrer_state: true,
        allow_create_new: false,
    })?;
    plan_borrow_with_selection(request, snapshot, selection, policy)
}

fn plan_borrow_with_selection(
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
    selection: ObservedSelection,
    policy: PositionPolicy,
) -> Result<PositionPlan, PositionError> {
    let net = match request.action() {
        PositionAction::Borrow(net) => net,
        _ => return Err(contract()),
    };
    let observed = match selection {
        ObservedSelection::Existing(observed) => observed,
        ObservedSelection::CreateNew(_) => {
            return Err(write_error(WriteErrorCode::ObligationNotFound));
        }
    };
    let position = observed.position;
    let observations = observed.observations;
    let refresh = refresh_position_checked(&position, &observations)?;
    let mut source = SnapshotSource::from_snapshot(snapshot)?;
    let bounds = QuoteBounds::new(0, MAX_POSITION_AMOUNT).map_err(|_| contract())?;
    let context = position_borrow::BorrowPlanContext {
        wallet_sol_balance: None,
        ata_rent: Some(
            RentEstimate::new(
                ATA_RENT_LAMPORTS,
                ATA_ACCOUNT_BYTES,
                snapshot.chain().slot(),
            )
            .map_err(|_| contract())?,
        ),
    };
    let borrow_request = position_borrow::BorrowPlanRequest {
        scope: request.scope().clone(),
        reserve: request.reserve().clone(),
        policy,
        quote_bounds: bounds,
        observations,
        context,
    };
    position_borrow::plan_borrow_refreshed(&mut source, &position, &refresh, net, &borrow_request)
}

// Keep the unused aliases and refresh type intentionally referenced so the
// shared private module graph stays explicit without widening visibility.
#[allow(dead_code)]
fn _private_type_anchors(_: Option<PositionRefresh>, _: Option<RatioUndefined>) {}

#[allow(dead_code)]
fn _unused_instruction_anchor(_: &[InstructionPlan], _: &Scope) {}

#[allow(dead_code)]
fn _stop_reason_anchor(_: Option<StopReason>) {}
