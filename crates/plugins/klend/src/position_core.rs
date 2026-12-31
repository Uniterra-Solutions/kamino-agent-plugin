#![allow(dead_code)]

//! T24 simulation evidence for the four v2 position operations.
//!
//! Given a canonical `PositionPlan` and the raw confirmed `PositionSnapshot`
//! it was planned from, this private module derives the exact post-simulation
//! accounts that must be requested and the expected change for each one,
//! including expected account creation and closure. It then validates the
//! same-call simulation readback against that evidence: missing accounts,
//! reverted metadata, wrong deltas and unexpected or missing lifecycle
//! transitions are all rejected even when the RPC `err` field is null.
//!
//! Every public-to-crate entry point returns the frozen T21
//! `PositionTaskResult<T>` shape. No library public helper or backdoor is
//! added.

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use sha2::{Digest, Sha256};
use solana_pubkey::Pubkey;
use uniclaviger_data::position::{
    PositionAccountSnapshot, PositionAction, PositionError, PositionFailure, PositionPlan,
    PositionQuote, PositionSnapshot, PositionTaskResult, SimulatedAccountDiff, SimulationReceipt,
};
use uniclaviger_data::shapes::{AccountId, ExactDecimal, Slot};
use uniclaviger_data::write::{InstructionKind, SimulationOutcome, WriteErrorCode};
use uniclaviger_kernel::machine;

use crate::collateral::position_farm::{FarmConfig, farm_sync_enabled};
use crate::collateral::{
    ATA_ACCOUNT_BYTES, ATA_PROGRAM_BYTES, KLEND_PROGRAM_BYTES, derive_ata as derive_ata_key,
    validated_token_program_text,
};
use crate::fixed::scaled_fraction_to_token_amount;
use crate::layout::{
    OBLIGATION_ACCOUNT_BYTES, USER_METADATA_ACCOUNT_BYTES, decode_obligation, decode_reserve,
    farm_layout::{
        FarmSide, decode_farm_state, decode_user_state, derive_market_authority, derive_user_state,
        farms_program_key, validate_farm_state_relations, validate_user_state_relations,
    },
};

fn klend_program_text() -> String {
    Pubkey::new_from_array(KLEND_PROGRAM_BYTES).to_string()
}

fn ata_program_text() -> String {
    Pubkey::new_from_array(ATA_PROGRAM_BYTES).to_string()
}

fn system_program_text() -> String {
    Pubkey::default().to_string()
}

fn contract_error() -> PositionError {
    PositionError::from_write(WriteErrorCode::ContractViolation)
}

fn simulation_error() -> PositionError {
    PositionError::from_write(WriteErrorCode::SimulationFailed)
}

fn incomplete_error() -> PositionError {
    PositionError::SnapshotIncomplete
}

fn result<T>(value: Result<T, PositionError>) -> PositionTaskResult<T> {
    PositionTaskResult::from_result(value)
}

fn parse_pubkey(text: &str) -> Result<Pubkey, PositionError> {
    Pubkey::from_str(text).map_err(|_| contract_error())
}

fn decode_hex_pubkey(bytes: &[u8]) -> Result<String, PositionError> {
    let key = Pubkey::try_from(bytes).map_err(|_| simulation_error())?;
    if key == Pubkey::default() {
        return Err(simulation_error());
    }
    Ok(key.to_string())
}

fn decode_hex_pubkey_allow_default(bytes: &[u8]) -> Result<String, PositionError> {
    Pubkey::try_from(bytes)
        .map(|key| key.to_string())
        .map_err(|_| simulation_error())
}

machine! {
    /// DescribePostAccounts operation: derive the exact post-simulation account
    /// demand (minimum context floor and required before snapshots) from one
    /// frozen plan and observed snapshot. Every undeclared cell is an explicit
    /// reject returning `None`.
    pub(crate) describe_post_accounts_flow {
        initial: Accepted;
        states { Accepted, Deriving, Finalizing }
        terminal { Demand, Refused }
        events { Accept, Derived, Reject, ReachDemand, ReachRefused }
        open {}
        transitions {
            Accepted {
                Accept => Deriving,
            }
            Deriving {
                Derived => Finalizing,
                Reject => Finalizing,
            }
            Finalizing {
                ReachDemand => Demand,
                ReachRefused => Refused,
            }
        }
        reject {
            Accepted {
                Derived, Reject, ReachDemand, ReachRefused
            }
            Deriving {
                Accept, ReachDemand, ReachRefused
            }
            Finalizing {
                Accept, Derived, Reject
            }
        }
    }
}

machine! {
    /// ValidateSimulation operation: validate one same-call simulation receipt
    /// against the derived T24 and Farm post-account expectations. Every
    /// undeclared cell is an explicit reject returning `None`.
    pub(crate) validate_simulation_flow {
        initial: Accepted;
        states { Accepted, Validating, Finalizing }
        terminal { VerifiedDiff, MissingPostAccount, ReceiptMismatch }
        events { Accept, Verified, Missing, Mismatched, ReachVerified, ReachMissing, ReachMismatch }
        open {}
        transitions {
            Accepted {
                Accept => Validating,
            }
            Validating {
                Verified => Finalizing,
                Missing => Finalizing,
                Mismatched => Finalizing,
            }
            Finalizing {
                ReachVerified => VerifiedDiff,
                ReachMissing => MissingPostAccount,
                ReachMismatch => ReceiptMismatch,
            }
        }
        reject {
            Accepted {
                Verified, Missing, Mismatched, ReachVerified, ReachMissing, ReachMismatch
            }
            Validating {
                Accept, ReachVerified, ReachMissing, ReachMismatch
            }
            Finalizing {
                Accept, Verified, Missing, Mismatched
            }
        }
    }
}

/// Lifecycle expected for one post-simulation account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AccountLifecycle {
    Existing,
    Created,
    Closed,
}

/// Expected post-simulation token-account movement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TokenExpectation {
    mint: String,
    token_owner: String,
    balance_before: Option<u64>,
    balance_after: Option<u64>,
}

/// Expected post-simulation obligation state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ObligationExpectation {
    market: String,
    wallet: String,
    target_reserve: String,
    expected_collateral: u64,
    expected_debt: Option<ExactDecimal>,
    liquidity_decimals: u8,
    closes_position: bool,
}

/// Expected post-simulation reserve metadata progression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReserveExpectation {
    target: bool,
    market: String,
}

/// Expected post-simulation FarmState facts and signed stake/total movement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FarmStateExpectation {
    farms_program: String,
    market_authority: String,
    user_state: String,
    stake_before: u64,
    stake_after: u64,
    total_after: u64,
}

/// Expected post-simulation UserState facts (existing account, stake after).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UserStateExpectation {
    farms_program: String,
    farm_state: String,
    wallet: String,
    obligation: String,
    stake_before: u64,
    stake_after: u64,
    closes_position: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PostRequirement {
    Token(TokenExpectation),
    Obligation(ObligationExpectation),
    Reserve(ReserveExpectation),
    FarmState(FarmStateExpectation),
    UserState(UserStateExpectation),
    CreatedMetadata,
}

/// One required post-simulation account and its expected change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SimulationAccountExpectation {
    address: AccountId,
    lifecycle: AccountLifecycle,
    /// Program owner of the account after simulation (before owner for close).
    owner: AccountId,
    /// Exact before state from the confirmed snapshot; absent for creation.
    before: Option<PositionAccountSnapshot>,
    min_lamports_after: Option<u64>,
    requirement: PostRequirement,
}

/// Complete T24 simulation evidence derived from a plan and its snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SimulationEvidence {
    minimum_slot: Slot,
    accounts: Vec<SimulationAccountExpectation>,
    obligation_address: AccountId,
    closes_position: bool,
}

impl SimulationAccountExpectation {
    pub(crate) fn address(&self) -> &AccountId {
        &self.address
    }

    pub(crate) fn lifecycle(&self) -> AccountLifecycle {
        self.lifecycle
    }

    pub(crate) fn owner(&self) -> &AccountId {
        &self.owner
    }

    pub(crate) fn before(&self) -> Option<&PositionAccountSnapshot> {
        self.before.as_ref()
    }

    pub(crate) fn min_lamports_after(&self) -> Option<u64> {
        self.min_lamports_after
    }

    pub(crate) fn token(&self) -> Option<&TokenExpectation> {
        match &self.requirement {
            PostRequirement::Token(token) => Some(token),
            _ => None,
        }
    }

    pub(crate) fn obligation(&self) -> Option<&ObligationExpectation> {
        match &self.requirement {
            PostRequirement::Obligation(obligation) => Some(obligation),
            _ => None,
        }
    }

    pub(crate) fn farm_state(&self) -> Option<&FarmStateExpectation> {
        match &self.requirement {
            PostRequirement::FarmState(farm) => Some(farm),
            _ => None,
        }
    }

    pub(crate) fn user_state(&self) -> Option<&UserStateExpectation> {
        match &self.requirement {
            PostRequirement::UserState(user) => Some(user),
            _ => None,
        }
    }

    pub(crate) fn is_metadata(&self) -> bool {
        matches!(self.requirement, PostRequirement::CreatedMetadata)
    }
}

impl TokenExpectation {
    pub(crate) fn mint(&self) -> &str {
        &self.mint
    }

    pub(crate) fn token_owner(&self) -> &str {
        &self.token_owner
    }

    pub(crate) fn balance_after(&self) -> Option<u64> {
        self.balance_after
    }
}

impl FarmStateExpectation {
    pub(crate) fn stakes(&self) -> (u64, u64, u64) {
        (self.stake_before, self.stake_after, self.total_after)
    }
}

impl UserStateExpectation {
    pub(crate) fn stake_after(&self) -> u64 {
        self.stake_after
    }
}

impl ObligationExpectation {
    pub(crate) fn market(&self) -> &str {
        &self.market
    }

    pub(crate) fn wallet(&self) -> &str {
        &self.wallet
    }

    pub(crate) fn target_reserve(&self) -> &str {
        &self.target_reserve
    }

    pub(crate) fn expected_collateral(&self) -> u64 {
        self.expected_collateral
    }

    pub(crate) fn expected_debt(&self) -> Option<&ExactDecimal> {
        self.expected_debt.as_ref()
    }

    pub(crate) fn liquidity_decimals(&self) -> u8 {
        self.liquidity_decimals
    }
}

impl SimulationEvidence {
    /// Newest context floor the simulation must not predate.
    pub(crate) fn minimum_slot(&self) -> Slot {
        self.minimum_slot
    }

    /// Required post-simulation account addresses in request order.
    pub(crate) fn addresses(&self) -> Vec<AccountId> {
        self.accounts
            .iter()
            .map(|account| account.address.clone())
            .collect()
    }

    /// Raw before snapshots to pass as the simulate `accounts` request. Created
    /// accounts use the explicit zero-lamport/empty-data placeholder accepted
    /// by the RPC task, with the expected program owner.
    pub(crate) fn required_post_accounts(
        &self,
    ) -> PositionTaskResult<Vec<PositionAccountSnapshot>> {
        result(
            self.accounts
                .iter()
                .map(|account| match &account.before {
                    Some(before) => Ok(before.clone()),
                    None => PositionAccountSnapshot::new(
                        account.address.clone(),
                        account.owner.clone(),
                        0,
                        Vec::new(),
                    )
                    .map_err(|_| contract_error()),
                })
                .collect(),
        )
    }

    pub(crate) fn account(&self, address: &AccountId) -> Option<&SimulationAccountExpectation> {
        self.accounts
            .iter()
            .find(|account| &account.address == address)
    }

    pub(crate) fn accounts(&self) -> &[SimulationAccountExpectation] {
        &self.accounts
    }

    pub(crate) fn obligation_address(&self) -> &AccountId {
        &self.obligation_address
    }

    pub(crate) fn closes_position(&self) -> bool {
        self.closes_position
    }

    /// Mark one existing required account as expected to close. Creation
    /// expectations cannot be closed.
    pub(crate) fn expect_account_closed(&mut self, address: &AccountId) -> PositionTaskResult<()> {
        result((|| {
            let account = self
                .accounts
                .iter_mut()
                .find(|account| &account.address == address)
                .ok_or_else(contract_error)?;
            if account.lifecycle == AccountLifecycle::Created
                || account.before.is_none()
                || matches!(
                    account.requirement,
                    PostRequirement::FarmState(_) | PostRequirement::UserState(_)
                )
            {
                return Err(contract_error());
            }
            account.lifecycle = AccountLifecycle::Closed;
            Ok(())
        })())
    }
}

fn derive_ata(
    wallet: &uniclaviger_data::shapes::WalletAddress,
    token_program: &Pubkey,
    mint: &Pubkey,
) -> Result<AccountId, PositionError> {
    let owner = Pubkey::new_from_array(wallet.bytes());
    let address = derive_ata_key(&owner, token_program, mint).map_err(|_| contract_error())?;
    Ok(AccountId::new(address.to_string()))
}

fn valid_token_program(text: &str) -> Result<Pubkey, PositionError> {
    validated_token_program_text(Some(text)).map_err(|_| contract_error())
}

fn rent_for(plan: &PositionPlan, bytes: u32) -> Option<u64> {
    plan.rent()
        .iter()
        .find(|estimate| estimate.bytes() == bytes)
        .map(|estimate| estimate.lamports())
}

fn token_account_facts(data: &[u8]) -> Result<(String, String, u64), PositionError> {
    if data.len() != ATA_ACCOUNT_BYTES as usize {
        return Err(simulation_error());
    }
    let mint = decode_hex_pubkey(&data[..32])?;
    let owner = decode_hex_pubkey(&data[32..64])?;
    if data[108] != 1 {
        return Err(simulation_error());
    }
    let amount = u64::from_le_bytes(data[64..72].try_into().map_err(|_| simulation_error())?);
    Ok((mint, owner, amount))
}

fn token_account_facts_from_snapshot(
    account: &PositionAccountSnapshot,
) -> Result<(String, String, u64), PositionError> {
    token_account_facts(account.data())
}

fn checked_vault_after(
    plan: &PositionPlan,
    before: u64,
    delta: i128,
) -> Result<u64, PositionError> {
    let _ = plan;
    if delta >= 0 {
        before
            .checked_add(u64::try_from(delta).map_err(|_| contract_error())?)
            .ok_or_else(simulation_error)
    } else {
        let subtraction = u64::try_from(-delta).map_err(|_| contract_error())?;
        before.checked_sub(subtraction).ok_or_else(simulation_error)
    }
}

struct BuildState {
    accounts: Vec<SimulationAccountExpectation>,
    seen: BTreeSet<String>,
}

impl BuildState {
    fn new() -> Self {
        Self {
            accounts: Vec::new(),
            seen: BTreeSet::new(),
        }
    }

    fn push(&mut self, expectation: SimulationAccountExpectation) -> Result<(), PositionError> {
        if !self.seen.insert(expectation.address.as_str().to_string()) {
            return Err(contract_error());
        }
        self.accounts.push(expectation);
        Ok(())
    }
}

/// Derive the required post-simulation accounts and expected changes from a
/// plan and its confirmed snapshot. `selection_review_slot` is the optional
/// re-review slot for automatic selection or creation; `blockhash_context_slot`
/// is the slot observed on the compiled blockhash.
#[allow(clippy::too_many_arguments)]
pub(crate) fn describe_post_accounts(
    plan: &PositionPlan,
    snapshot: &PositionSnapshot,
    selection_review_slot: Option<Slot>,
    blockhash_context_slot: Slot,
) -> PositionTaskResult<SimulationEvidence> {
    let mut state = describe_step(
        describe_post_accounts_flow::State::Accepted,
        describe_post_accounts_flow::Event::Accept,
    );
    match describe_post_accounts_inner(
        plan,
        snapshot,
        selection_review_slot,
        blockhash_context_slot,
    ) {
        Ok(evidence) => {
            state = describe_step(state, describe_post_accounts_flow::Event::Derived);
            state = describe_step(state, describe_post_accounts_flow::Event::ReachDemand);
            debug_assert_eq!(state, describe_post_accounts_flow::State::Demand);
            PositionTaskResult::Completed(evidence)
        }
        Err(error) => {
            state = describe_step(state, describe_post_accounts_flow::Event::Reject);
            state = describe_step(state, describe_post_accounts_flow::Event::ReachRefused);
            debug_assert_eq!(state, describe_post_accounts_flow::State::Refused);
            PositionTaskResult::Failed(PositionFailure::new(error))
        }
    }
}

fn describe_step(
    state: describe_post_accounts_flow::State,
    event: describe_post_accounts_flow::Event,
) -> describe_post_accounts_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!("describe_post_accounts_flow has no cell from {state:?} on {event:?}")
    })
}

pub(crate) fn simulation_floor(
    batch_slot: Slot,
    min_context_slot: Slot,
    selection_review_slot: Option<Slot>,
    blockhash_context_slot: Slot,
) -> Result<Slot, PositionError> {
    if batch_slot.get() == 0 || blockhash_context_slot.get() == 0 {
        return Err(contract_error());
    }
    if let Some(review) = selection_review_slot
        && review.get() == 0
    {
        return Err(contract_error());
    }
    Ok(Slot(
        batch_slot
            .get()
            .max(min_context_slot.get())
            .max(selection_review_slot.map_or(0, Slot::get))
            .max(blockhash_context_slot.get()),
    ))
}

fn describe_post_accounts_inner(
    plan: &PositionPlan,
    snapshot: &PositionSnapshot,
    selection_review_slot: Option<Slot>,
    blockhash_context_slot: Slot,
) -> Result<SimulationEvidence, PositionError> {
    if plan.scope() != snapshot.scope()
        || plan.wallet() != snapshot.wallet()
        || plan.market() != snapshot.market()
        || plan.reserve() != snapshot.target_reserve()
    {
        return Err(contract_error());
    }
    let minimum_slot = simulation_floor(
        snapshot.batch().slot(),
        snapshot.evidence().min_context_slot(),
        selection_review_slot,
        blockhash_context_slot,
    )?;

    let program = AccountId::new(klend_program_text());
    let mut by_address: BTreeMap<String, &PositionAccountSnapshot> = BTreeMap::new();
    for account in snapshot.accounts() {
        by_address.insert(account.address().as_str().to_string(), account);
    }

    let target_reserve_snapshot = by_address
        .get(plan.reserve().as_str())
        .copied()
        .ok_or_else(incomplete_error)?;
    if target_reserve_snapshot.owner() != &program {
        return Err(incomplete_error());
    }
    let target_reserve =
        decode_reserve(target_reserve_snapshot.data()).map_err(|_| incomplete_error())?;
    if target_reserve.mint != plan.liquidity_mint().0 {
        return Err(contract_error());
    }
    let token_program_text = target_reserve
        .token_program
        .as_deref()
        .ok_or_else(contract_error)?;
    let token_program = valid_token_program(token_program_text)?;
    let mint_key = parse_pubkey(&plan.liquidity_mint().0)?;
    let ata_address = derive_ata(plan.wallet(), &token_program, &mint_key)?;
    let wallet_account = AccountId::new(plan.wallet().as_str());

    let obligation_address = plan
        .obligation()
        .cloned()
        .or_else(|| match plan.obligation_resolution() {
            uniclaviger_data::write::ObligationResolution::CreateNew { pda, .. } => {
                Some(pda.clone())
            }
            uniclaviger_data::write::ObligationResolution::UseExisting { address } => {
                Some(address.clone())
            }
        })
        .ok_or_else(contract_error)?;
    if let Some(snapshot_obligation) = snapshot.obligation()
        && snapshot_obligation != &obligation_address
        && !matches!(
            plan.obligation_resolution(),
            uniclaviger_data::write::ObligationResolution::CreateNew { .. }
        )
    {
        return Err(contract_error());
    }

    let mut init_metadata = None;
    let mut init_obligation = None;
    let mut create_ata = None;
    let mut refreshed_reserves: Vec<AccountId> = Vec::new();
    let mut refresh_reserve_count = 0usize;
    let mut refresh_obligation_count = 0usize;
    let mut main_instruction: Option<&uniclaviger_data::write::InstructionPlan> = None;
    for instruction in plan.instructions() {
        match instruction.kind() {
            InstructionKind::InitUserMetadata => {
                let meta = instruction.accounts().get(2).ok_or_else(contract_error)?;
                init_metadata = Some(meta.address().clone());
            }
            InstructionKind::InitObligation => {
                let meta = instruction.accounts().get(2).ok_or_else(contract_error)?;
                init_obligation = Some(meta.address().clone());
            }
            InstructionKind::CreateAssociatedTokenAccount => {
                let meta = instruction.accounts().get(1).ok_or_else(contract_error)?;
                create_ata = Some(meta.address().clone());
            }
            InstructionKind::RefreshReserve => {
                refresh_reserve_count += 1;
                // Every RefreshReserve carries exactly six metas in KLend
                // order: reserve, market, Pyth/placeholder, Switchboard
                // price/placeholder, Switchboard TWAP/placeholder, Scope
                // feed/placeholder. Only the reserve is writable; no signer,
                // Clock, Farm or extra oracle update meta is allowed.
                if instruction.accounts().len() != 6 {
                    return Err(contract_error());
                }
                let metas = instruction.accounts();
                let meta = &metas[0];
                if !meta.is_writable() || meta.is_signer() {
                    return Err(contract_error());
                }
                if !refreshed_reserves
                    .iter()
                    .any(|address| address == meta.address())
                {
                    refreshed_reserves.push(meta.address().clone());
                }
                let reserve_account = by_address
                    .get(meta.address().as_str())
                    .copied()
                    .ok_or_else(incomplete_error)?;
                let reserve =
                    decode_reserve(reserve_account.data()).map_err(|_| incomplete_error())?;
                let expected: [AccountId; 5] = [
                    plan.market().clone(),
                    reserve
                        .pyth_oracle
                        .as_deref()
                        .map(AccountId::new)
                        .unwrap_or_else(|| program.clone()),
                    reserve
                        .switchboard_price_oracle
                        .as_deref()
                        .map(AccountId::new)
                        .unwrap_or_else(|| program.clone()),
                    reserve
                        .switchboard_twap_oracle
                        .as_deref()
                        .map(AccountId::new)
                        .unwrap_or_else(|| program.clone()),
                    reserve
                        .scope_prices
                        .as_deref()
                        .map(AccountId::new)
                        .unwrap_or_else(|| program.clone()),
                ];
                for (actual, wanted) in metas[1..].iter().zip(expected.iter()) {
                    if actual.address() != wanted || actual.is_signer() || actual.is_writable() {
                        return Err(contract_error());
                    }
                }
            }
            InstructionKind::RefreshObligation => {
                refresh_obligation_count += 1;
            }
            InstructionKind::ComputeBudget => {}
            InstructionKind::DepositCollateralV2
            | InstructionKind::WithdrawCollateralV2
            | InstructionKind::RepayV2
            | InstructionKind::BorrowV2 => {
                if main_instruction.replace(instruction).is_some() {
                    return Err(contract_error());
                }
            }
        }
    }
    // Canonical single-transaction order: optional ComputeBudget/init/ATA
    // prefix, each RefreshReserve once in order, one RefreshObligation, then
    // exactly one V2 main instruction last.
    let instructions = plan.instructions();
    let first_refresh = instructions
        .iter()
        .position(|instruction| instruction.kind() == InstructionKind::RefreshReserve)
        .ok_or_else(contract_error)?;
    for instruction in &instructions[..first_refresh] {
        if !matches!(
            instruction.kind(),
            InstructionKind::ComputeBudget
                | InstructionKind::InitUserMetadata
                | InstructionKind::InitObligation
                | InstructionKind::CreateAssociatedTokenAccount
        ) {
            return Err(contract_error());
        }
    }
    let refresh_end = first_refresh + refresh_reserve_count;
    if refresh_end >= instructions.len()
        || instructions[refresh_end].kind() != InstructionKind::RefreshObligation
        || refresh_obligation_count != 1
        || refresh_end + 2 != instructions.len()
        || main_instruction.is_none()
        || instructions[refresh_end + 1].kind()
            != main_instruction.ok_or_else(contract_error)?.kind()
    {
        return Err(contract_error());
    }
    if !refreshed_reserves
        .iter()
        .any(|address| address == plan.reserve())
    {
        return Err(contract_error());
    }
    // Every obligation deposit/borrow reserve (deduplicated in deposit then
    // borrow order) plus the target must appear in exactly one RefreshReserve
    // each, in that order.
    let mut expected_reserves: Vec<AccountId> = Vec::new();
    if let Some(obligation_address) = snapshot.obligation() {
        let account = by_address
            .get(obligation_address.as_str())
            .copied()
            .ok_or_else(incomplete_error)?;
        let obligation = decode_obligation(account.data()).map_err(|_| incomplete_error())?;
        for deposit in &obligation.deposits {
            let address = AccountId::new(deposit.reserve.clone());
            if &address == plan.reserve() || expected_reserves.contains(&address) {
                continue;
            }
            expected_reserves.push(address);
        }
        for borrow in &obligation.borrows {
            let address = AccountId::new(borrow.reserve.clone());
            if &address == plan.reserve() || expected_reserves.contains(&address) {
                continue;
            }
            expected_reserves.push(address);
        }
    }
    expected_reserves.push(plan.reserve().clone());
    if refreshed_reserves != expected_reserves || refresh_reserve_count != expected_reserves.len() {
        return Err(contract_error());
    }

    let (
        wallet_before,
        wallet_after,
        target_collateral,
        target_debt,
        closes_position,
        supply_delta,
        borrow_fee_vault,
    ) = match plan.quote() {
        PositionQuote::Deposit(quote) => (
            quote.before().wallet_liquidity(),
            quote.after().wallet_liquidity(),
            quote.after().collateral(),
            None,
            false,
            i128::from(quote.actual_liquidity()),
            false,
        ),
        PositionQuote::Withdraw(quote) => (
            quote.before().wallet_liquidity(),
            quote.after().wallet_liquidity(),
            quote.after().collateral(),
            None,
            quote.closes_obligation(),
            -i128::from(quote.expected_liquidity()),
            false,
        ),
        PositionQuote::Repay(quote) => (
            quote.before().wallet_liquidity(),
            quote.after().wallet_liquidity(),
            quote.after().collateral(),
            Some(quote.after().debt().clone()),
            false,
            i128::from(quote.actual_debit()),
            false,
        ),
        PositionQuote::Borrow(quote) => (
            quote.before().wallet_liquidity(),
            quote.after().wallet_liquidity(),
            quote.after().collateral(),
            Some(quote.after().debt().clone()),
            false,
            -i128::from(quote.gross_liquidity()),
            true,
        ),
    };
    let wallet_after = wallet_after.ok_or_else(contract_error)?;
    let old_target_collateral = match by_address.get(obligation_address.as_str()) {
        Some(account) => {
            let decoded = decode_obligation(account.data()).map_err(|_| incomplete_error())?;
            obligation_target_collateral(&decoded, plan.reserve().as_str())
        }
        None => 0,
    };

    let mut state = BuildState::new();

    // Obligation: existing or atomically created.
    let obligation_before = by_address
        .get(obligation_address.as_str())
        .copied()
        .cloned();
    let obligation_lifecycle = if let Some(before) = &obligation_before {
        if init_obligation.is_some() {
            return Err(contract_error());
        }
        if before.owner() != &program {
            return Err(incomplete_error());
        }
        decode_obligation(before.data()).map_err(|_| incomplete_error())?;
        AccountLifecycle::Existing
    } else {
        if init_obligation.as_ref() != Some(&obligation_address)
            && !matches!(
                plan.obligation_resolution(),
                uniclaviger_data::write::ObligationResolution::CreateNew { .. }
            )
        {
            return Err(incomplete_error());
        }
        AccountLifecycle::Created
    };
    let obligation_min_lamports = if obligation_lifecycle == AccountLifecycle::Created {
        Some(
            rent_for(plan, OBLIGATION_ACCOUNT_BYTES)
                .or_else(|| {
                    init_obligation
                        .as_ref()
                        .and_then(|_| rent_for(plan, OBLIGATION_ACCOUNT_BYTES))
                })
                .ok_or_else(contract_error)?,
        )
    } else {
        None
    };
    let obligation_expectation = ObligationExpectation {
        market: plan.market().as_str().to_string(),
        wallet: wallet_account.as_str().to_string(),
        target_reserve: plan.reserve().as_str().to_string(),
        expected_collateral: target_collateral,
        expected_debt: target_debt,
        liquidity_decimals: target_reserve.mint_decimals,
        closes_position,
    };
    state.push(SimulationAccountExpectation {
        address: obligation_address.clone(),
        lifecycle: obligation_lifecycle,
        owner: program.clone(),
        before: obligation_before,
        min_lamports_after: obligation_min_lamports,
        requirement: PostRequirement::Obligation(obligation_expectation),
    })?;

    // Every refreshed reserve must be read back and validated.
    for reserve_address in &refreshed_reserves {
        let account = by_address
            .get(reserve_address.as_str())
            .copied()
            .ok_or_else(incomplete_error)?;
        if account.owner() != &program {
            return Err(incomplete_error());
        }
        let decoded = decode_reserve(account.data()).map_err(|_| incomplete_error())?;
        if decoded.lending_market != plan.market().as_str() {
            return Err(contract_error());
        }
        state.push(SimulationAccountExpectation {
            address: reserve_address.clone(),
            lifecycle: AccountLifecycle::Existing,
            owner: program.clone(),
            before: Some(account.clone()),
            min_lamports_after: None,
            requirement: PostRequirement::Reserve(ReserveExpectation {
                target: reserve_address == plan.reserve(),
                market: plan.market().as_str().to_string(),
            }),
        })?;
    }

    // T45 FarmState/UserState post evidence: derived from the target reserve
    // action side + main instruction slots + confirmed B snapshot accounts.
    let program_key = parse_pubkey(&klend_program_text())?;
    let farms_program = farms_program_key();
    let farms_program_text = farms_program.to_string();
    let farms_program_account = AccountId::new(farms_program_text.clone());
    let main = main_instruction.ok_or_else(contract_error)?;
    let main_metas = main.accounts();
    let require_meta = |meta: &uniclaviger_data::write::AccountMetaPlan,
                        address: &AccountId,
                        writable: bool,
                        signer: bool|
     -> Result<(), PositionError> {
        if meta.address() != address || meta.is_writable() != writable || meta.is_signer() != signer
        {
            return Err(contract_error());
        }
        Ok(())
    };
    let farm_config = FarmConfig::from_presence(
        target_reserve.farm_collateral.is_some(),
        target_reserve.farm_debt.is_some(),
    );
    let farm_sync =
        farm_sync_enabled(plan.action(), true, farm_config).map_err(|_| contract_error())?;
    let farm_side = FarmSide::for_action(plan.action());
    let market_key = parse_pubkey(plan.market().as_str())?;
    let obligation_key = parse_pubkey(obligation_address.as_str())?;
    let wallet_key = parse_pubkey(plan.wallet().as_str())?;
    match farm_side {
        FarmSide::Collateral => {
            let expected_kind = match plan.action() {
                PositionAction::Deposit(_) => InstructionKind::DepositCollateralV2,
                PositionAction::Withdraw(_) => InstructionKind::WithdrawCollateralV2,
                _ => return Err(contract_error()),
            };
            if main.kind() != expected_kind || main_metas.len() != 17 {
                return Err(contract_error());
            }
            if farm_sync {
                let farm_text = target_reserve
                    .farm_collateral
                    .as_deref()
                    .ok_or_else(contract_error)?;
                let farm_key = parse_pubkey(farm_text)?;
                let (user_key, _) = derive_user_state(&farms_program, &farm_key, &obligation_key);
                let farm_address = AccountId::new(farm_key.to_string());
                let user_address = AccountId::new(user_key.to_string());
                require_meta(&main_metas[14], &user_address, true, false)?;
                require_meta(&main_metas[15], &farm_address, true, false)?;
                require_meta(&main_metas[16], &farms_program_account, false, false)?;
                let farm_before = by_address
                    .get(farm_address.as_str())
                    .copied()
                    .cloned()
                    .ok_or_else(incomplete_error)?;
                let user_before = by_address
                    .get(user_address.as_str())
                    .copied()
                    .cloned()
                    .ok_or_else(incomplete_error)?;
                for before in [&farm_before, &user_before] {
                    if before.owner() != &farms_program_account {
                        return Err(incomplete_error());
                    }
                    if before.executable() {
                        return Err(contract_error());
                    }
                    if before.lamports() == 0 {
                        return Err(incomplete_error());
                    }
                }
                let farm_facts =
                    decode_farm_state(farm_before.data()).map_err(|_| simulation_error())?;
                let market_authority = derive_market_authority(&program_key, &market_key).0;
                let before_farm = validate_farm_state_relations(
                    &farm_facts,
                    &farm_key,
                    &market_authority,
                    &farms_program,
                )
                .map_err(|_| simulation_error())?;
                let user_facts =
                    decode_user_state(user_before.data()).map_err(|_| simulation_error())?;
                let before_user = validate_user_state_relations(
                    &user_facts,
                    &user_key,
                    &farm_key,
                    &wallet_key,
                    &obligation_key,
                    &farms_program,
                )
                .map_err(|_| simulation_error())?;
                let stake_before = u64::try_from(before_user.active_stake_scaled)
                    .map_err(|_| simulation_error())?;
                if stake_before != old_target_collateral {
                    return Err(contract_error());
                }
                if closes_position && target_collateral != 0 {
                    return Err(contract_error());
                }
                let delta = i128::from(target_collateral) - i128::from(stake_before);
                let total_after = i128::from(before_farm.total_staked_amount) + delta;
                if total_after < 0 || total_after > i128::from(u64::MAX) {
                    return Err(contract_error());
                }
                let total_after = total_after as u64;
                state.push(SimulationAccountExpectation {
                    address: farm_address,
                    lifecycle: AccountLifecycle::Existing,
                    owner: farms_program_account.clone(),
                    before: Some(farm_before),
                    min_lamports_after: None,
                    requirement: PostRequirement::FarmState(FarmStateExpectation {
                        farms_program: farms_program_text.clone(),
                        market_authority: market_authority.to_string(),
                        user_state: user_key.to_string(),
                        stake_before,
                        stake_after: target_collateral,
                        total_after,
                    }),
                })?;
                state.push(SimulationAccountExpectation {
                    address: user_address,
                    lifecycle: AccountLifecycle::Existing,
                    owner: farms_program_account,
                    before: Some(user_before),
                    min_lamports_after: None,
                    requirement: PostRequirement::UserState(UserStateExpectation {
                        farms_program: farms_program_text,
                        farm_state: farm_key.to_string(),
                        wallet: plan.wallet().as_str().to_string(),
                        obligation: obligation_address.as_str().to_string(),
                        stake_before,
                        stake_after: target_collateral,
                        closes_position,
                    }),
                })?;
            } else {
                let program_account = AccountId::new(klend_program_text());
                require_meta(&main_metas[14], &program_account, false, false)?;
                require_meta(&main_metas[15], &program_account, false, false)?;
                require_meta(&main_metas[16], &farms_program_account, false, false)?;
            }
        }
        FarmSide::Debt => {
            let program_account = AccountId::new(klend_program_text());
            match main.kind() {
                InstructionKind::RepayV2 => {
                    if main_metas.len() < 13 {
                        return Err(contract_error());
                    }
                    require_meta(&main_metas[9], &program_account, false, false)?;
                    require_meta(&main_metas[10], &program_account, false, false)?;
                    require_meta(&main_metas[12], &farms_program_account, false, false)?;
                }
                InstructionKind::BorrowV2 => {
                    if main_metas.len() < 15 {
                        return Err(contract_error());
                    }
                    require_meta(&main_metas[12], &program_account, false, false)?;
                    require_meta(&main_metas[13], &program_account, false, false)?;
                    require_meta(&main_metas[14], &farms_program_account, false, false)?;
                }
                _ => return Err(contract_error()),
            }
        }
    }

    // Wallet liquidity ATA: existing or created in this transaction.
    let ata_before = by_address.get(ata_address.as_str()).copied().cloned();
    let (ata_lifecycle, ata_before_balance) = if let Some(before) = &ata_before {
        if create_ata.as_ref() == Some(&ata_address) {
            return Err(contract_error());
        }
        if before.owner().as_str() != token_program.to_string() {
            return Err(incomplete_error());
        }
        let (mint, token_owner, amount) = token_account_facts_from_snapshot(before)?;
        if mint != plan.liquidity_mint().0 || token_owner != wallet_account.as_str() {
            return Err(incomplete_error());
        }
        if let Some(expected) = wallet_before
            && amount != expected
        {
            return Err(contract_error());
        }
        (AccountLifecycle::Existing, Some(amount))
    } else {
        if create_ata.as_ref() != Some(&ata_address) {
            return Err(incomplete_error());
        }
        if let Some(before) = wallet_before
            && before != 0
        {
            return Err(contract_error());
        }
        (AccountLifecycle::Created, Some(0))
    };
    let ata_min_lamports = if ata_lifecycle == AccountLifecycle::Created {
        Some(
            plan.rent()
                .iter()
                .find(|estimate| estimate.bytes() == ATA_ACCOUNT_BYTES)
                .map(|estimate| estimate.lamports())
                .ok_or_else(contract_error)?,
        )
    } else {
        None
    };
    let ata_owner_program = AccountId::new(token_program.to_string());
    state.push(SimulationAccountExpectation {
        address: ata_address,
        lifecycle: ata_lifecycle,
        owner: ata_owner_program,
        before: ata_before,
        min_lamports_after: ata_min_lamports,
        requirement: PostRequirement::Token(TokenExpectation {
            mint: plan.liquidity_mint().0.clone(),
            token_owner: wallet_account.as_str().to_string(),
            balance_before: ata_before_balance,
            balance_after: Some(wallet_after),
        }),
    })?;

    // Liquidity supply vault: exact balance delta for the operation.
    let supply_vault_text = target_reserve.supply_vault.as_str();
    let supply_vault_address = AccountId::new(parse_pubkey(supply_vault_text)?.to_string());
    let supply_before = by_address
        .get(supply_vault_address.as_str())
        .copied()
        .cloned()
        .ok_or_else(incomplete_error)?;
    let (supply_mint, supply_owner, supply_balance) =
        token_account_facts_from_snapshot(&supply_before)?;
    if supply_mint != plan.liquidity_mint().0 {
        return Err(contract_error());
    }
    let supply_after = checked_vault_after(plan, supply_balance, supply_delta)?;
    state.push(SimulationAccountExpectation {
        address: supply_vault_address,
        lifecycle: AccountLifecycle::Existing,
        owner: supply_before.owner().clone(),
        before: Some(supply_before),
        min_lamports_after: None,
        requirement: PostRequirement::Token(TokenExpectation {
            mint: plan.liquidity_mint().0.clone(),
            token_owner: supply_owner,
            balance_before: Some(supply_balance),
            balance_after: Some(supply_after),
        }),
    })?;

    // Borrow fee receiver vault is also required post-simulation evidence.
    if borrow_fee_vault {
        let fee_vault_text = target_reserve.fee_vault.as_str();
        let fee_vault_address = AccountId::new(parse_pubkey(fee_vault_text)?.to_string());
        let fee_before = by_address
            .get(fee_vault_address.as_str())
            .copied()
            .cloned()
            .ok_or_else(incomplete_error)?;
        let (fee_mint, fee_owner, fee_balance) = token_account_facts_from_snapshot(&fee_before)?;
        if fee_mint != plan.liquidity_mint().0 {
            return Err(contract_error());
        }
        state.push(SimulationAccountExpectation {
            address: fee_vault_address,
            lifecycle: AccountLifecycle::Existing,
            owner: fee_before.owner().clone(),
            before: Some(fee_before),
            min_lamports_after: None,
            requirement: PostRequirement::Token(TokenExpectation {
                mint: plan.liquidity_mint().0.clone(),
                token_owner: fee_owner,
                balance_before: Some(fee_balance),
                balance_after: None,
            }),
        })?;
    }

    // User metadata is a required created account when the plan initializes it.
    if let Some(metadata_address) = init_metadata {
        if metadata_address == obligation_address {
            return Err(contract_error());
        }
        if by_address.contains_key(metadata_address.as_str()) {
            return Err(contract_error());
        }
        let min_lamports =
            rent_for(plan, USER_METADATA_ACCOUNT_BYTES).ok_or_else(contract_error)?;
        state.push(SimulationAccountExpectation {
            address: metadata_address,
            lifecycle: AccountLifecycle::Created,
            owner: program,
            before: None,
            min_lamports_after: Some(min_lamports),
            requirement: PostRequirement::CreatedMetadata,
        })?;
    }

    Ok(SimulationEvidence {
        minimum_slot,
        accounts: state.accounts,
        obligation_address,
        closes_position,
    })
}

enum SimulationValidationFailure {
    MissingPostAccount,
    Mismatch(PositionError),
}

impl From<PositionError> for SimulationValidationFailure {
    fn from(error: PositionError) -> Self {
        Self::Mismatch(error)
    }
}

fn mismatch() -> SimulationValidationFailure {
    SimulationValidationFailure::Mismatch(simulation_error())
}

fn validate_step(
    state: validate_simulation_flow::State,
    event: validate_simulation_flow::Event,
) -> validate_simulation_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!("validate_simulation_flow has no cell from {state:?} on {event:?}")
    })
}

/// Validate one same-call simulation readback against the derived evidence.
/// The receipt must have passed, bind the exact message digest, sit at or
/// above the newest context floor and return every required post account with
/// the expected lifecycle, before state and delta.
pub(crate) fn validate_simulation(
    evidence: &SimulationEvidence,
    receipt: &SimulationReceipt,
) -> PositionTaskResult<SimulationReceipt> {
    let mut state = validate_step(
        validate_simulation_flow::State::Accepted,
        validate_simulation_flow::Event::Accept,
    );
    match validate_simulation_inner(evidence, receipt) {
        Ok(receipt) => {
            state = validate_step(state, validate_simulation_flow::Event::Verified);
            state = validate_step(state, validate_simulation_flow::Event::ReachVerified);
            debug_assert_eq!(state, validate_simulation_flow::State::VerifiedDiff);
            PositionTaskResult::Completed(receipt)
        }
        Err(SimulationValidationFailure::MissingPostAccount) => {
            state = validate_step(state, validate_simulation_flow::Event::Missing);
            state = validate_step(state, validate_simulation_flow::Event::ReachMissing);
            debug_assert_eq!(state, validate_simulation_flow::State::MissingPostAccount);
            PositionTaskResult::Failed(PositionFailure::new(simulation_error()))
        }
        Err(SimulationValidationFailure::Mismatch(error)) => {
            state = validate_step(state, validate_simulation_flow::Event::Mismatched);
            state = validate_step(state, validate_simulation_flow::Event::ReachMismatch);
            debug_assert_eq!(state, validate_simulation_flow::State::ReceiptMismatch);
            PositionTaskResult::Failed(PositionFailure::new(error))
        }
    }
}

fn validate_simulation_inner(
    evidence: &SimulationEvidence,
    receipt: &SimulationReceipt,
) -> Result<SimulationReceipt, SimulationValidationFailure> {
    match receipt.outcome() {
        SimulationOutcome::Passed { .. } => {}
        SimulationOutcome::Failed { error, .. } => {
            return Err(SimulationValidationFailure::Mismatch(
                PositionError::from_write(*error),
            ));
        }
    }
    let digest = Sha256::digest(receipt.message().bytes());
    if digest.as_slice() != receipt.message_digest().bytes() {
        return Err(mismatch());
    }
    if receipt.slot().get() < evidence.minimum_slot.get() {
        return Err(mismatch());
    }

    let mut diffs: BTreeMap<String, &SimulatedAccountDiff> = BTreeMap::new();
    for diff in receipt.account_diffs() {
        if diffs
            .insert(diff.address().as_str().to_string(), diff)
            .is_some()
        {
            return Err(mismatch());
        }
    }
    if diffs.len() < evidence.accounts.len() {
        return Err(SimulationValidationFailure::MissingPostAccount);
    }
    if diffs.len() > evidence.accounts.len() {
        return Err(mismatch());
    }
    for expectation in &evidence.accounts {
        let diff = diffs
            .get(expectation.address.as_str())
            .copied()
            .ok_or(SimulationValidationFailure::MissingPostAccount)?;
        validate_account(evidence, expectation, diff, receipt.slot())?;
    }
    Ok(receipt.clone())
}

fn is_closed(diff: &SimulatedAccountDiff) -> bool {
    diff.lamports_after() == 0 && diff.data_after().is_empty()
}

fn validate_before(
    expectation: &SimulationAccountExpectation,
    diff: &SimulatedAccountDiff,
) -> Result<(), SimulationValidationFailure> {
    match expectation.lifecycle {
        AccountLifecycle::Created => {
            if expectation.before.is_some()
                || diff.lamports_before() != 0
                || !diff.data_before().is_empty()
            {
                return Err(mismatch());
            }
        }
        AccountLifecycle::Existing | AccountLifecycle::Closed => {
            let before = expectation.before.as_ref().ok_or_else(mismatch)?;
            if diff.lamports_before() != before.lamports() || diff.data_before() != before.data() {
                return Err(mismatch());
            }
        }
    }
    Ok(())
}

fn validate_progression(
    before_slot: u64,
    before_timestamp: u32,
    after_slot: u64,
    after_timestamp: u32,
    receipt_slot: Slot,
) -> Result<(), SimulationValidationFailure> {
    if after_slot < before_slot || after_timestamp < before_timestamp {
        return Err(mismatch());
    }
    if after_slot == 0 || after_slot > receipt_slot.get() {
        return Err(mismatch());
    }
    Ok(())
}

fn validate_account(
    evidence: &SimulationEvidence,
    expectation: &SimulationAccountExpectation,
    diff: &SimulatedAccountDiff,
    receipt_slot: Slot,
) -> Result<(), SimulationValidationFailure> {
    validate_before(expectation, diff)?;
    if diff.owner() != &expectation.owner
        && !(expectation.lifecycle == AccountLifecycle::Closed
            && diff.owner().as_str() == system_program_text())
    {
        return Err(mismatch());
    }

    match expectation.lifecycle {
        AccountLifecycle::Created => {
            if is_closed(diff) {
                return Err(mismatch());
            }
            if let Some(min_lamports) = expectation.min_lamports_after
                && diff.lamports_after() < min_lamports
            {
                return Err(mismatch());
            }
            if diff.lamports_after() == 0 {
                return Err(mismatch());
            }
        }
        AccountLifecycle::Closed => {
            if !is_closed(diff) {
                return Err(mismatch());
            }
            if matches!(expectation.requirement, PostRequirement::Obligation(_))
                && !evidence.closes_position
            {
                return Err(mismatch());
            }
            return Ok(());
        }
        AccountLifecycle::Existing => {
            if is_closed(diff) {
                return Err(mismatch());
            }
            if diff.lamports_after() == 0 {
                return Err(mismatch());
            }
            if let Some(min_lamports) = expectation.min_lamports_after
                && diff.lamports_after() < min_lamports
            {
                return Err(mismatch());
            }
        }
    }

    match &expectation.requirement {
        PostRequirement::Token(token) => validate_token(expectation, token, diff)?,
        PostRequirement::Obligation(obligation) => {
            validate_obligation(evidence, obligation, expectation, diff, receipt_slot)?
        }
        PostRequirement::Reserve(reserve) => {
            validate_reserve(reserve, expectation, diff, receipt_slot)?
        }
        PostRequirement::FarmState(farm) => validate_farm_state(farm, expectation, diff)?,
        PostRequirement::UserState(user) => validate_user_state(user, expectation, diff)?,
        PostRequirement::CreatedMetadata => {
            if diff.data_after().is_empty() {
                return Err(mismatch());
            }
        }
    }
    Ok(())
}

fn validate_token(
    expectation: &SimulationAccountExpectation,
    token: &TokenExpectation,
    diff: &SimulatedAccountDiff,
) -> Result<(), SimulationValidationFailure> {
    let (before_mint, before_owner, before_amount) =
        if expectation.lifecycle == AccountLifecycle::Created {
            (token.mint.clone(), token.token_owner.clone(), 0u64)
        } else {
            token_account_facts(diff.data_before())?
        };
    if before_mint != token.mint || before_owner != token.token_owner {
        return Err(mismatch());
    }
    if let Some(expected) = token.balance_before
        && before_amount != expected
    {
        return Err(mismatch());
    }
    let (after_mint, after_owner, after_amount) = token_account_facts(diff.data_after())?;
    if after_mint != token.mint || after_owner != token.token_owner {
        return Err(mismatch());
    }
    if let Some(expected) = token.balance_after
        && after_amount != expected
    {
        return Err(mismatch());
    }
    if expectation.lifecycle == AccountLifecycle::Existing
        && diff.lamports_after() != diff.lamports_before()
    {
        return Err(mismatch());
    }
    Ok(())
}

fn obligation_target_collateral(
    obligation: &crate::layout::DecodedObligation,
    reserve: &str,
) -> u64 {
    obligation
        .deposits
        .iter()
        .find(|deposit| deposit.reserve == reserve)
        .map_or(0, |deposit| deposit.deposited_certificate_atoms)
}

fn target_debt(
    obligation: &crate::layout::DecodedObligation,
    reserve: &str,
    liquidity_decimals: u8,
) -> Result<ExactDecimal, SimulationValidationFailure> {
    match obligation
        .borrows
        .iter()
        .find(|borrow| borrow.reserve == reserve)
    {
        Some(borrow) => {
            scaled_fraction_to_token_amount(borrow.borrowed_amount_sf, liquidity_decimals)
                .map_err(|_| mismatch())
        }
        None => ExactDecimal::parse("0").map_err(|_| mismatch()),
    }
}

fn position_closed(obligation: &crate::layout::DecodedObligation) -> bool {
    obligation
        .deposits
        .iter()
        .all(|deposit| deposit.deposited_certificate_atoms == 0)
        && obligation
            .borrows
            .iter()
            .all(|borrow| borrow.borrowed_amount_sf == 0)
}

fn validate_obligation(
    evidence: &SimulationEvidence,
    expected: &ObligationExpectation,
    expectation: &SimulationAccountExpectation,
    diff: &SimulatedAccountDiff,
    receipt_slot: Slot,
) -> Result<(), SimulationValidationFailure> {
    let after = decode_obligation(diff.data_after()).map_err(|_| mismatch())?;
    if after.lending_market != expected.market || after.owner != expected.wallet {
        return Err(mismatch());
    }
    if after.pending_owner != Pubkey::default().to_string() {
        return Err(mismatch());
    }
    match expectation.lifecycle {
        AccountLifecycle::Existing => {
            let before = expectation.before.as_ref().ok_or_else(mismatch)?;
            let before_decoded = decode_obligation(before.data()).map_err(|_| mismatch())?;
            if before_decoded.lending_market != expected.market
                || before_decoded.owner != expected.wallet
            {
                return Err(mismatch());
            }
            validate_progression(
                before_decoded.last_update_slot,
                before_decoded.last_update_timestamp,
                after.last_update_slot,
                after.last_update_timestamp,
                receipt_slot,
            )?;
            if after.last_update_slot != receipt_slot.get() {
                return Err(mismatch());
            }
            if diff.data_after() == diff.data_before() {
                return Err(mismatch());
            }
        }
        AccountLifecycle::Created => {
            if after.last_update_slot != receipt_slot.get() {
                return Err(mismatch());
            }
        }
        AccountLifecycle::Closed => {
            return Err(SimulationValidationFailure::Mismatch(contract_error()));
        }
    }
    if obligation_target_collateral(&after, &expected.target_reserve)
        != expected.expected_collateral
    {
        return Err(mismatch());
    }
    if let Some(debt) = &expected.expected_debt
        && &target_debt(
            &after,
            &expected.target_reserve,
            expected.liquidity_decimals,
        )? != debt
    {
        return Err(mismatch());
    }
    if expected.closes_position && !position_closed(&after) {
        return Err(mismatch());
    }
    if evidence.closes_position && !position_closed(&after) {
        return Err(mismatch());
    }
    Ok(())
}

fn validate_reserve(
    expected: &ReserveExpectation,
    expectation: &SimulationAccountExpectation,
    diff: &SimulatedAccountDiff,
    receipt_slot: Slot,
) -> Result<(), SimulationValidationFailure> {
    let before = expectation.before.as_ref().ok_or_else(mismatch)?;
    let before_decoded = decode_reserve(before.data()).map_err(|_| mismatch())?;
    let after = decode_reserve(diff.data_after()).map_err(|_| mismatch())?;
    if before_decoded.lending_market != expected.market || after.lending_market != expected.market {
        return Err(mismatch());
    }
    validate_progression(
        before_decoded.last_update_slot,
        before_decoded.last_update_timestamp,
        after.last_update_slot,
        after.last_update_timestamp,
        receipt_slot,
    )?;
    if after.last_update_slot != receipt_slot.get() {
        return Err(mismatch());
    }
    if !expected.target && after.stale {
        return Err(mismatch());
    }
    if expected.target && diff.data_after() == diff.data_before() {
        return Err(mismatch());
    }
    Ok(())
}

fn validate_farm_state(
    expected: &FarmStateExpectation,
    expectation: &SimulationAccountExpectation,
    diff: &SimulatedAccountDiff,
) -> Result<(), SimulationValidationFailure> {
    if diff.lamports_after() == 0 || diff.lamports_after() != diff.lamports_before() {
        return Err(mismatch());
    }
    if diff.owner().as_str() != expected.farms_program {
        return Err(mismatch());
    }
    let before = expectation.before.as_ref().ok_or_else(mismatch)?;
    let before_facts = decode_farm_state(before.data()).map_err(|_| mismatch())?;
    let after_facts = decode_farm_state(diff.data_after()).map_err(|_| mismatch())?;
    let farms_program = parse_pubkey(&expected.farms_program)?;
    let market_authority = parse_pubkey(&expected.market_authority)?;
    let farm_key = parse_pubkey(expectation.address.as_str())?;
    let before_verified =
        validate_farm_state_relations(&before_facts, &farm_key, &market_authority, &farms_program)
            .map_err(|_| mismatch())?;
    let after_verified =
        validate_farm_state_relations(&after_facts, &farm_key, &market_authority, &farms_program)
            .map_err(|_| mismatch())?;
    if before_facts.num_reward_tokens != after_facts.num_reward_tokens
        || before_facts.farm_vaults_authority != after_facts.farm_vaults_authority
        || before_facts.farm_vaults_authority_bump != after_facts.farm_vaults_authority_bump
        || before_facts.delegate_authority != after_facts.delegate_authority
        || before_facts.second_delegated_authority != after_facts.second_delegated_authority
        || before_facts.time_unit != after_facts.time_unit
        || before_facts.is_farm_frozen != after_facts.is_farm_frozen
        || before_facts.is_farm_delegated != after_facts.is_farm_delegated
        || before_facts.total_pending_stake_scaled != after_facts.total_pending_stake_scaled
    {
        return Err(mismatch());
    }
    let delta = i128::from(expected.stake_after) - i128::from(expected.stake_before);
    let signed_total = i128::from(before_verified.total_staked_amount) + delta;
    if signed_total < 0
        || u64::try_from(signed_total).map_err(|_| mismatch())?
            != after_verified.total_staked_amount
        || after_verified.total_staked_amount != expected.total_after
        || after_verified.total_active_stake_scaled
            != u128::from(after_verified.total_staked_amount)
    {
        return Err(mismatch());
    }
    if expected.user_state.is_empty() {
        return Err(mismatch());
    }
    Ok(())
}

fn validate_user_state(
    expected: &UserStateExpectation,
    expectation: &SimulationAccountExpectation,
    diff: &SimulatedAccountDiff,
) -> Result<(), SimulationValidationFailure> {
    if diff.lamports_after() == 0 || diff.lamports_after() != diff.lamports_before() {
        return Err(mismatch());
    }
    if diff.owner().as_str() != expected.farms_program {
        return Err(mismatch());
    }
    let before = expectation.before.as_ref().ok_or_else(mismatch)?;
    let before_facts = decode_user_state(before.data()).map_err(|_| mismatch())?;
    let after_facts = decode_user_state(diff.data_after()).map_err(|_| mismatch())?;
    let farms_program = parse_pubkey(&expected.farms_program)?;
    let farm_key = parse_pubkey(&expected.farm_state)?;
    let wallet_key = parse_pubkey(&expected.wallet)?;
    let obligation_key = parse_pubkey(&expected.obligation)?;
    let user_key = parse_pubkey(expectation.address.as_str())?;
    let before_verified = validate_user_state_relations(
        &before_facts,
        &user_key,
        &farm_key,
        &wallet_key,
        &obligation_key,
        &farms_program,
    )
    .map_err(|_| mismatch())?;
    let after_verified = validate_user_state_relations(
        &after_facts,
        &user_key,
        &farm_key,
        &wallet_key,
        &obligation_key,
        &farms_program,
    )
    .map_err(|_| mismatch())?;
    if before_facts.farm_state != after_facts.farm_state
        || before_facts.owner != after_facts.owner
        || before_facts.is_farm_delegated != after_facts.is_farm_delegated
        || before_facts.bump != after_facts.bump
        || before_facts.delegatee != after_facts.delegatee
    {
        return Err(mismatch());
    }
    if before_verified.active_stake_scaled != u128::from(expected.stake_before)
        || after_verified.active_stake_scaled != u128::from(expected.stake_after)
    {
        return Err(mismatch());
    }
    Ok(())
}
