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
    PositionRepayQuote, PositionRequest, PositionRisk, PositionRiskValues, PositionSnapshot,
    PositionTargetView, RiskRatioReason,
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
    ChainClock, HealthMetrics, OracleConfidence, OracleKind, OracleObservation, OracleQuote,
    PositionRefresh, PriceStatusFlags, RatioUndefined, RatioUndefined as ReasonUndefined,
    health_metrics,
};
use crate::collateral::refresh::refresh_position;
use crate::collateral::snapshot::{
    ObservedCreatePosition, ObservedSelection, ObservedSelectionRequest, ObservedVerifiedPosition,
    PositionVerifyRequest, VerifiedPosition, verify_observed_selection,
    verify_observed_selection_with_side, verify_position,
};
use crate::rpc::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};
use crate::{position_borrow, position_deposit, position_repay, position_withdraw};

const KLEND_PROGRAM_BYTES: [u8; 32] = [
    4, 178, 172, 177, 18, 88, 204, 227, 104, 44, 65, 139, 168, 114, 255, 61, 249, 17, 2, 113, 47,
    21, 175, 18, 182, 190, 105, 179, 67, 91, 0, 8,
];
const ATA_PROGRAM_BYTES: [u8; 32] = [
    140, 151, 37, 143, 78, 36, 137, 241, 187, 61, 16, 41, 20, 142, 13, 131, 11, 90, 19, 153, 218,
    255, 16, 132, 4, 142, 123, 216, 219, 233, 248, 89,
];
const ATA_ACCOUNT_BYTES: u32 = 165;
const ATA_RENT_LAMPORTS: u64 = 2_039_280;
const SCALE_EXPONENT: u32 = 60;
const SCALE_SF: u128 = 1u128 << SCALE_EXPONENT;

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

fn snapshot_has_scope_config(snapshot: &PositionSnapshot) -> bool {
    snapshot.accounts().iter().any(|account| {
        crate::layout::decode_reserve(account.data())
            .map(|reserve| reserve.scope_prices.is_some())
            .unwrap_or(false)
    })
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
    if legacy_compat_snapshot(snapshot) && !snapshot_has_scope_config(snapshot) {
        let mut source = SnapshotSource::from_snapshot(snapshot)?;
        let clock = chain_clock(snapshot)?;
        let policy = default_policy()?;
        let plan = match operation {
            RegisteredOperation::Deposit => {
                plan_deposit(&mut source, request, snapshot, clock, policy)
            }
            RegisteredOperation::Withdraw => {
                plan_withdraw(&mut source, request, snapshot, clock, policy)
            }
            RegisteredOperation::Repay => plan_repay(&mut source, request, snapshot, clock, policy),
            RegisteredOperation::Borrow => {
                plan_borrow(&mut source, request, snapshot, clock, policy)
            }
        }?;
        return normalize_instruction_signers(plan);
    }
    execute_observed(operation, request, snapshot)
}

/// The T21 compatibility constructor (`PositionSnapshot::new`) produces a
/// synthetic scan/batch envelope with S=F=B, both only the obligation member,
/// and every demanded account present. Keep that staged compatibility path so
/// older callers/tests are not silently reinterpreted; all observed snapshots
/// (with real S/F/B or explicit absence) take the strict closure path below.
fn legacy_compat_snapshot(snapshot: &PositionSnapshot) -> bool {
    let scan = snapshot.scan();
    let batch = snapshot.batch();
    if snapshot.chain().block_time().is_some()
        || scan.scan_slot() != batch.scan_slot()
        || batch.min_context_slot() != batch.scan_slot()
        || batch.slot() != batch.scan_slot()
        || batch.exploration_high_slot().is_some()
        || batch.demand().caller_floor() != Some(batch.min_context_slot())
        || !scan.absent().is_empty()
    {
        return false;
    }
    let present = snapshot
        .batch()
        .entries()
        .iter()
        .filter_map(|entry| entry.account().map(|_| entry.address()))
        .count();
    if present != snapshot.accounts().len()
        || present != snapshot.batch().entries().len()
        || snapshot.accounts().len() != batch.demand().addresses().len()
    {
        return false;
    }
    match snapshot.obligation() {
        Some(obligation) => scan.members().len() == 1 && scan.members()[0] == *obligation,
        None => scan.members().is_empty(),
    }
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

fn chain_clock(snapshot: &PositionSnapshot) -> Result<ChainClock, PositionError> {
    let slot = snapshot.chain().slot().0;
    let unix_timestamp = snapshot
        .chain()
        .block_time()
        .map(|time| time.as_millis() / 1000)
        .unwrap_or_else(|| snapshot.chain().observed_at().as_millis() / 1000);
    if unix_timestamp < 0 {
        return Err(write_error(WriteErrorCode::ContractViolation));
    }
    Ok(ChainClock {
        slot,
        unix_timestamp: unix_timestamp as u64,
    })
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

fn resolved_obligation(
    source: &mut SnapshotSource,
    request: &PositionRequest,
    wallet: &WalletAddress,
    clock: ChainClock,
    target_requires_referrer_state: bool,
) -> Result<AccountId, PositionError> {
    if let Some(obligation) = request.obligation() {
        return Ok(obligation.clone());
    }
    let mut matches = Vec::new();
    for account in source.accounts.values() {
        if account.owner.as_str() != klend_program_text().as_str() {
            continue;
        }
        let Ok(decoded) = crate::layout::decode_obligation(&account.data) else {
            continue;
        };
        if decoded.owner == wallet.as_str() && decoded.lending_market == request.market().as_str() {
            matches.push(account.address.clone());
        }
    }
    let _ = (clock, target_requires_referrer_state);
    match matches.len() {
        0 => Err(write_error(WriteErrorCode::ObligationNotFound)),
        1 => Ok(matches.remove(0)),
        _ => Err(write_error(WriteErrorCode::MultipleObligationsInMarket)),
    }
}

fn verify_existing(
    source: &mut SnapshotSource,
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
    clock: ChainClock,
    obligation: AccountId,
    target_requires_referrer_state: bool,
) -> Result<VerifiedPosition, PositionError> {
    let wallet = wallet_of(request)?;
    let verify_request = PositionVerifyRequest {
        program_id: program_account(),
        market: request.market().clone(),
        wallet,
        obligation,
        target_reserve: request.reserve().clone(),
        observed_slot: snapshot.chain().slot(),
        min_context_slot: Some(snapshot.chain().slot()),
        clock,
        target_requires_referrer_state,
    };
    verify_position(source, &verify_request).map_err(write_error)
}

fn observations_for(
    verified: &VerifiedPosition,
    clock: ChainClock,
) -> Result<BTreeMap<String, Vec<OracleObservation>>, PositionError> {
    let mut map = BTreeMap::new();
    for entry in verified.reserves() {
        let mut observations = Vec::new();
        if let Some(address) = &entry.reserve.pyth_oracle {
            observations.push(OracleObservation {
                kind: OracleKind::Pyth,
                address: address.clone(),
                twap_address: None,
                price: quote_for_price(entry.reserve.market_price_sf, clock.unix_timestamp)?,
                twap: None,
                full_verification: true,
            });
        }
        if entry.reserve.switchboard_price_oracle.is_some() || entry.reserve.scope_prices.is_some()
        {
            return Err(PositionError::UnsupportedConfiguration);
        }
        if observations.is_empty() {
            return Err(PositionError::PriceInvalid);
        }
        map.insert(entry.address.clone(), observations);
    }
    Ok(map)
}

fn quote_for_price(market_price_sf: u128, timestamp: u64) -> Result<OracleQuote, PositionError> {
    if market_price_sf == 0 {
        return Err(PositionError::PriceInvalid);
    }
    for exponent in 0u32..=18 {
        let pow10 = 10u128
            .checked_pow(exponent)
            .ok_or_else(|| PositionError::PriceInvalid)?;
        let numerator = market_price_sf
            .checked_mul(pow10)
            .ok_or_else(|| PositionError::PriceInvalid)?;
        if numerator % SCALE_SF == 0 {
            let value = numerator / SCALE_SF;
            if value > 0 && value <= u128::from(u64::MAX) {
                return Ok(OracleQuote {
                    value,
                    exponent,
                    timestamp,
                    confidence: Some(OracleConfidence { value: 0, exponent }),
                    available: true,
                });
            }
        }
    }
    // Fall back to a conservative exact integer rendering of the stored price.
    let value = (market_price_sf / SCALE_SF).max(1);
    Ok(OracleQuote {
        value,
        exponent: 0,
        timestamp,
        confidence: Some(OracleConfidence {
            value: 0,
            exponent: 0,
        }),
        available: true,
    })
}

fn derive_ata(
    owner: &WalletAddress,
    token_program: &Pubkey,
    mint: &Pubkey,
) -> Result<Pubkey, PositionError> {
    let ata_program = Pubkey::new_from_array(ATA_PROGRAM_BYTES);
    let owner = Pubkey::new_from_array(owner.bytes());
    Ok(Pubkey::find_program_address(
        &[owner.as_ref(), token_program.as_ref(), mint.as_ref()],
        &ata_program,
    )
    .0)
}

fn parse_pubkey_text(text: &str) -> Result<Pubkey, PositionError> {
    Pubkey::from_str(text).map_err(|_| contract())
}

fn validated_token_program(
    reserve: &crate::layout::DecodedReserve,
) -> Result<Pubkey, PositionError> {
    const TOKEN_LEGACY: [u8; 32] = [
        6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133,
        237, 95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
    ];
    const TOKEN_2022: [u8; 32] = [
        6, 221, 246, 225, 238, 117, 143, 222, 24, 66, 93, 188, 228, 108, 205, 218, 182, 26, 252,
        77, 131, 185, 13, 39, 254, 189, 249, 40, 216, 161, 139, 252,
    ];
    let text = reserve.token_program.as_deref().ok_or_else(contract)?;
    let key = parse_pubkey_text(text)?;
    if key == Pubkey::new_from_array(TOKEN_LEGACY) || key == Pubkey::new_from_array(TOKEN_2022) {
        Ok(key)
    } else {
        Err(contract())
    }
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

fn sf_decimal(sf: u128) -> Result<ExactDecimal, PositionError> {
    crate::fixed::ratio_decimal(sf, SCALE_SF)
        .ok_or_else(|| write_error(WriteErrorCode::AmountOutOfBounds))
}

fn ratio_decimal_exact(
    ratio: crate::collateral::position_risk::FixedRatio,
) -> Result<ExactDecimal, PositionError> {
    crate::fixed::ratio_decimal(ratio.numerator, ratio.denominator)
        .ok_or_else(|| write_error(WriteErrorCode::AmountOutOfBounds))
}

fn risk_values(metrics: &HealthMetrics) -> Result<PositionRiskValues, PositionError> {
    let ltv = metrics.ltv.map(ratio_decimal_exact).transpose()?;
    let raw_ltv = metrics.raw_ltv.map(ratio_decimal_exact).transpose()?;
    let health = metrics.health.map(ratio_decimal_exact).transpose()?;
    let ltv_reason = if ltv.is_some() {
        None
    } else {
        Some(match metrics.ltv_undefined {
            Some(ReasonUndefined::NoDebt) => RiskRatioReason::NoDebt,
            _ => RiskRatioReason::EmptyCollateral,
        })
    };
    let health_reason = if health.is_some() {
        None
    } else {
        Some(match metrics.health_undefined {
            Some(ReasonUndefined::EmptyCollateral) => RiskRatioReason::EmptyCollateral,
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
    obligation: &crate::layout::DecodedObligation,
    reserve_address: &str,
    liquidity_decimals: u8,
) -> Result<ExactDecimal, PositionError> {
    if let Some(borrow) = obligation
        .borrows
        .iter()
        .find(|borrow| borrow.reserve == reserve_address)
    {
        crate::fixed::scaled_fraction_to_token_amount(borrow.borrowed_amount_sf, liquidity_decimals)
            .map_err(|_| write_error(WriteErrorCode::AmountOutOfBounds))
    } else {
        ExactDecimal::parse("0").map_err(|_| contract())
    }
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
    let before_values = risk_values(&before)?;
    let after_values = risk_values(&after)?;
    Ok(PositionRisk::new(before_values, after_values))
}

fn plan_deposit(
    source: &mut SnapshotSource,
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
    clock: ChainClock,
    policy: PositionPolicy,
) -> Result<PositionPlan, PositionError> {
    let wallet = wallet_of(request)?;
    let requested = match request.action() {
        PositionAction::Deposit(amount) => amount.get(),
        _ => return Err(contract()),
    };
    let discovery_request = position_deposit::DepositDiscoveryRequest {
        program_id: program_account(),
        wallet: wallet.clone(),
        market: request.market().clone(),
        target_reserve: request.reserve().clone(),
        requested_obligation: request.obligation().cloned(),
        observed_slot: snapshot.chain().slot(),
        min_context_slot: Some(snapshot.chain().slot()),
        clock,
    };
    let verified = position_deposit::discover_deposit_position(source, &discovery_request)
        .map_err(write_error)?;
    let (market_address, reserve_address, market, reserve, _obligation_address, verified_existing) =
        match &verified {
            position_deposit::VerifiedDepositPosition::Existing(position) => {
                let target = position
                    .reserve(request.reserve().as_str())
                    .ok_or_else(|| write_error(WriteErrorCode::ReserveNotFound))?;
                (
                    position.market_address.clone(),
                    position.target_reserve.clone(),
                    position.market.clone(),
                    target.reserve.clone(),
                    position.obligation_address.clone(),
                    Some(position.clone()),
                )
            }
            position_deposit::VerifiedDepositPosition::CreateNew(target) => (
                target.market_address.clone(),
                target.target_reserve_address.clone(),
                target.market.clone(),
                target.target_reserve.clone(),
                target.obligation_address.clone(),
                None,
            ),
        };
    if market_address != *request.market() || request.reserve() != &reserve_address {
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
    let observations = match &verified_existing {
        Some(position) => Some(observations_for(position, clock)?),
        None => None,
    };
    let refresh = match &verified_existing {
        Some(position) => Some(
            refresh_position(position, observations.as_ref().expect("observations"))
                .map_err(map_risk)?,
        ),
        None => None,
    };
    let deposit_plan = if refresh.is_some() {
        position_deposit::plan_deposit_with_refresh(&verified, refresh.as_ref(), &plan_request)
            .map_err(write_error)?
    } else {
        position_deposit::plan_deposit(&verified, &plan_request).map_err(write_error)?
    };
    finish_deposit_plan_with_refresh(
        request,
        policy,
        wallet,
        requested,
        deposit_plan,
        refresh.as_ref(),
        &market,
        &reserve,
    )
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
            let target_debt = target_debt_decimal(
                &refresh.obligation,
                reserve_address.as_str(),
                liquidity_decimals(reserve),
            )?;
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

fn plan_withdraw(
    source: &mut SnapshotSource,
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
    clock: ChainClock,
    policy: PositionPolicy,
) -> Result<PositionPlan, PositionError> {
    let wallet = wallet_of(request)?;
    let action = match request.action() {
        PositionAction::Withdraw(action) => action,
        _ => return Err(contract()),
    };
    let obligation = resolved_obligation(source, request, &wallet, clock, false)?;
    let verified = verify_existing(source, request, snapshot, clock, obligation, false)?;
    let observations = observations_for(&verified, clock)?;
    let target = verified
        .reserve(request.reserve().as_str())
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
    position_withdraw::plan_withdraw(&verified, &withdraw_request).map_err(write_error)
}

fn plan_repay(
    source: &mut SnapshotSource,
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
    clock: ChainClock,
    policy: PositionPolicy,
) -> Result<PositionPlan, PositionError> {
    let wallet = wallet_of(request)?;
    let cap = match request.action() {
        PositionAction::Repay(cap) => cap.get(),
        _ => return Err(contract()),
    };
    let obligation = resolved_obligation(source, request, &wallet, clock, false)?;
    let verified = verify_existing(source, request, snapshot, clock, obligation, false)?;
    let observations = observations_for(&verified, clock)?;
    let plan = position_repay::plan_repay(source, &verified, cap, &observations)?;
    let target = verified
        .reserve(request.reserve().as_str())
        .ok_or_else(|| write_error(WriteErrorCode::ReserveNotFound))?;
    let decimals = target.reserve.mint_decimals;
    let collateral = verified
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
        risk_values(&plan.health_before)?,
        risk_values(&plan.health_after)?,
    );
    let resolution = ObligationResolution::use_existing(verified.obligation_address.clone())
        .map_err(|_| contract())?;
    PositionPlan::new(
        request.scope().clone(),
        wallet.clone(),
        wallet.clone(),
        wallet,
        verified.market_address.clone(),
        Some(verified.obligation_address.clone()),
        verified.target_reserve.clone(),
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

fn plan_borrow(
    source: &mut SnapshotSource,
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
    clock: ChainClock,
    policy: PositionPolicy,
) -> Result<PositionPlan, PositionError> {
    let wallet = wallet_of(request)?;
    let net = match request.action() {
        PositionAction::Borrow(net) => net,
        _ => return Err(contract()),
    };
    let obligation = resolved_obligation(source, request, &wallet, clock, true)?;
    let verified = verify_existing(source, request, snapshot, clock, obligation, true)?;
    let observations = observations_for(&verified, clock)?;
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
    position_borrow::plan_borrow(source, &verified, net, &borrow_request)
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

fn plan_deposit_observed(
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
        allow_create_new: true,
    })?;
    plan_deposit_with_selection(request, snapshot, selection, policy)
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

fn observed_existing(
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
    target_requires_referrer_state: bool,
) -> Result<ObservedVerifiedPosition, PositionError> {
    let wallet = wallet_of(request)?;
    let selection = verify_observed_selection(&ObservedSelectionRequest {
        snapshot,
        wallet: &wallet,
        market: request.market(),
        requested_obligation: request.obligation(),
        target_reserve: request.reserve(),
        target_requires_referrer_state,
        allow_create_new: false,
    })?;
    match selection {
        ObservedSelection::Existing(observed) => Ok(observed),
        ObservedSelection::CreateNew(_) => Err(write_error(WriteErrorCode::ObligationNotFound)),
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
        risk_values(&plan.health_before)?,
        risk_values(&plan.health_after)?,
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
