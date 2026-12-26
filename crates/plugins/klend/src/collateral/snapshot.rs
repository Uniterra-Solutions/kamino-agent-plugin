#![allow(dead_code)]

//! Confirmed KLend position verification: raw confirmed accounts at one slot
//! become a private [`VerifiedPosition`] holding decoded market, obligation,
//! reserve, referrer token state and chain clock facts.
//!
//! Every account relation is checked before any planning or health
//! calculation: owner program, discriminator/version, PDA seeds and stored
//! addresses, market/owner membership, slot consistency, freshness flags and
//! referrer token state contents. Missing or unsupported inputs are explicit
//! failures; nothing is defaulted, initialized or silently truncated.

use std::collections::{BTreeMap, BTreeSet};

use kamino_agent_data::position::{
    AccountDemand, ObservedAccountEntry, ObservedBatch, PositionAccountSnapshot, PositionAction,
    PositionBatchInput, PositionChainContext, PositionError, PositionFailure, PositionReadInput,
    PositionSnapshot, PositionTaskResult, ScanEvidence,
};
use kamino_agent_data::shapes::{
    AccountId, ChainAccount, Network, Scope, Slot, Timestamp, WalletAddress,
};
use kamino_agent_data::write::{AccountMetaPlan, WriteErrorCode};
use solana_pubkey::Pubkey;

use super::super::layout::{
    DecodeError, DecodedMarket, DecodedReserve, MARKET_DISCRIMINATOR, RESERVE_DISCRIMINATOR,
    decode_market, decode_obligation, decode_pyth_price_update, decode_reserve,
    decode_user_metadata,
    farm_layout::{
        FARMS_PROGRAM_DATA_LEN, FarmEvidence, FarmSide, VerifiedFarmState, VerifiedUserState,
        decode_farm_state, decode_user_state, derive_market_authority, derive_user_state,
        farms_program_key, farms_program_owner_key, validate_farm_state_relations,
        validate_user_state_relations,
    },
};
use super::super::rpc::{
    AccountResponse, AccountScanQuery, KlendAccountSource, KlendBatchSource, ScanPage,
};
use super::position_risk::{
    ChainClock, OracleConfidence, OracleKind, OracleObservation, OracleQuote, PositionReserve,
    RiskError, ScopeRole, reserve_scope_config,
};
use super::{
    KLEND_PROGRAM_ID, Lookup, account_of, derive_referrer_token_state, derive_user_metadata_pda,
    derive_vanilla_obligation_pda, lookup_account, meta, parse_pubkey, parse_pubkey_text,
    validate_reserve_pdas, validated_token_program, wallet_pubkey,
};

/// Anchor discriminator for `account:ReferrerTokenState` (`sha256("account:ReferrerTokenState")[..8]`).
pub(crate) const REFERRER_TOKEN_STATE_DISCRIMINATOR: [u8; 8] = [39, 15, 208, 77, 32, 195, 105, 56];
/// On-chain `ReferrerTokenState` account bytes: 8-byte discriminator + 352-byte zero-copy struct.
pub(crate) const REFERRER_TOKEN_STATE_DATA_LEN: usize = 360;

const SYSVAR_CLOCK_ADDRESS: &str = "SysvarC1ock11111111111111111111111111111111";
const SYSVAR_CLOCK_OWNER: &str = "Sysvar1111111111111111111111111111111111111";
const SYSVAR_CLOCK_DATA_LEN: usize = 40;

fn contract() -> WriteErrorCode {
    WriteErrorCode::ContractViolation
}

/// Validated on-chain referrer token state for `(referrer, reserve)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VerifiedReferrerTokenState {
    pub(crate) address: Pubkey,
    pub(crate) referrer: Pubkey,
    pub(crate) mint: Pubkey,
    pub(crate) amount_unclaimed_sf: u128,
    pub(crate) amount_cumulative_sf: u128,
    pub(crate) bump: u8,
}

impl VerifiedReferrerTokenState {
    pub(crate) fn address(&self) -> &Pubkey {
        &self.address
    }
}

/// Decoded content of one raw referrer token state account payload.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DecodedReferrerTokenState {
    referrer: Pubkey,
    mint: Pubkey,
    amount_unclaimed_sf: u128,
    amount_cumulative_sf: u128,
    bump: u8,
}

fn decode_referrer_token_state(data: &[u8]) -> Result<DecodedReferrerTokenState, WriteErrorCode> {
    if data.len() != REFERRER_TOKEN_STATE_DATA_LEN {
        return Err(contract());
    }
    if data[..8] != REFERRER_TOKEN_STATE_DISCRIMINATOR {
        return Err(contract());
    }
    let referrer = Pubkey::try_from(&data[8..40]).map_err(|_| contract())?;
    let mint = Pubkey::try_from(&data[40..72]).map_err(|_| contract())?;
    if referrer == Pubkey::default() || mint == Pubkey::default() {
        return Err(contract());
    }
    let amount_unclaimed_sf = u128::from_le_bytes(data[72..88].try_into().map_err(|_| contract())?);
    let amount_cumulative_sf =
        u128::from_le_bytes(data[88..104].try_into().map_err(|_| contract())?);
    let bump_raw = u64::from_le_bytes(data[104..112].try_into().map_err(|_| contract())?);
    let bump = u8::try_from(bump_raw).map_err(|_| contract())?;
    Ok(DecodedReferrerTokenState {
        referrer,
        mint,
        amount_unclaimed_sf,
        amount_cumulative_sf,
        bump,
    })
}

fn check_account_slot(account: &ChainAccount, observed_slot: Slot) -> Result<(), WriteErrorCode> {
    match account.slot {
        Some(slot) if slot == observed_slot => Ok(()),
        Some(_) => Err(contract()),
        None => Ok(()),
    }
}

fn check_account_header(
    account: &ChainAccount,
    expected_address: &AccountId,
    observed_slot: Slot,
) -> Result<(), WriteErrorCode> {
    if account.address != *expected_address {
        return Err(contract());
    }
    check_account_slot(account, observed_slot)
}

fn decode_market_error(error: DecodeError) -> WriteErrorCode {
    match error {
        DecodeError::UnsupportedLayout { .. } => WriteErrorCode::ReserveVersionMismatch,
        _ => contract(),
    }
}

fn decode_obligation_error(_error: DecodeError) -> WriteErrorCode {
    contract()
}

fn decode_reserve_error(error: DecodeError) -> WriteErrorCode {
    match error {
        DecodeError::UnsupportedLayout { .. } => WriteErrorCode::ReserveVersionMismatch,
        _ => contract(),
    }
}

/// Verified private position facts. Every account is bound to one confirmed
/// observation slot and to the selected program, market, wallet and target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VerifiedPosition {
    pub(crate) program_id: Pubkey,
    pub(crate) market_address: AccountId,
    pub(crate) market: super::super::layout::DecodedMarket,
    pub(crate) obligation_address: AccountId,
    pub(crate) obligation: super::super::layout::DecodedObligation,
    pub(crate) reserves: Vec<PositionReserve>,
    pub(crate) referrer_states: BTreeMap<String, VerifiedReferrerTokenState>,
    pub(crate) target_reserve: AccountId,
    pub(crate) clock: ChainClock,
    pub(crate) observed_slot: Slot,
}

impl VerifiedPosition {
    pub(crate) fn reserves(&self) -> &[PositionReserve] {
        &self.reserves
    }

    pub(crate) fn reserve(&self, address: &str) -> Option<&PositionReserve> {
        self.reserves.iter().find(|entry| entry.address == address)
    }

    pub(crate) fn referrer_state(
        &self,
        reserve_address: &str,
    ) -> Option<&VerifiedReferrerTokenState> {
        self.referrer_states.get(reserve_address)
    }

    /// Optional writable referrer token state meta for a borrow instruction's
    /// target reserve. An obligation with a referrer must have a validated
    /// state for the target reserve; a missing state is rejected instead of
    /// being initialized or replaced by a placeholder.
    pub(crate) fn borrow_referrer_meta(
        &self,
        reserve_address: &str,
    ) -> Result<Option<AccountMetaPlan>, WriteErrorCode> {
        if super::obligation_referrer(&self.obligation)?.is_none() {
            return Ok(None);
        }
        let state = self
            .referrer_states
            .get(reserve_address)
            .ok_or_else(contract)?;
        Ok(Some(meta(&state.address, false, true)?))
    }
}

/// Inputs for verifying one existing position and target reserve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PositionVerifyRequest {
    pub(crate) program_id: AccountId,
    pub(crate) market: AccountId,
    pub(crate) wallet: WalletAddress,
    pub(crate) obligation: AccountId,
    pub(crate) target_reserve: AccountId,
    pub(crate) observed_slot: Slot,
    pub(crate) min_context_slot: Option<Slot>,
    pub(crate) clock: ChainClock,
    pub(crate) target_requires_referrer_state: bool,
}

/// Confirmed raw account observation at one context slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ConfirmedObservation {
    pub(crate) context_slot: Slot,
    pub(crate) accounts: BTreeMap<String, ChainAccount>,
}

impl ConfirmedObservation {
    pub(crate) fn from_accounts(
        context_slot: Slot,
        accounts: impl IntoIterator<Item = ChainAccount>,
    ) -> Result<Self, WriteErrorCode> {
        let mut map = BTreeMap::new();
        for account in accounts {
            let key = account.address.as_str().to_string();
            if let Some(existing) = map.insert(key, account.clone()) {
                if existing != account {
                    return Err(contract());
                }
            }
        }
        Ok(Self {
            context_slot,
            accounts: map,
        })
    }
}

enum LoadedAccount {
    Found(ChainAccount),
    Missing,
    Failed,
}

fn load_from_source(source: &mut dyn KlendAccountSource, address: &AccountId) -> LoadedAccount {
    match lookup_account(source, address) {
        Lookup::Found(account) => LoadedAccount::Found(account),
        Lookup::NotFound => LoadedAccount::Missing,
        Lookup::Failed => LoadedAccount::Failed,
    }
}

fn verify_with_loader<F>(
    request: &PositionVerifyRequest,
    load: F,
) -> Result<VerifiedPosition, WriteErrorCode>
where
    F: FnMut(&AccountId) -> LoadedAccount,
{
    verify_with_loader_mode(request, load, false)
}

fn verify_with_loader_mode<F>(
    request: &PositionVerifyRequest,
    mut load: F,
    allow_observed_extension: bool,
) -> Result<VerifiedPosition, WriteErrorCode>
where
    F: FnMut(&AccountId) -> LoadedAccount,
{
    let program_id = super::expected_program(&request.program_id)?;
    if let Some(min_slot) = request.min_context_slot
        && request.observed_slot.0 < min_slot.0
    {
        return Err(contract());
    }
    if request.clock.slot < request.observed_slot.0 {
        return Err(contract());
    }
    let _wallet = wallet_pubkey(&request.wallet);

    // Market account.
    let market_account = match load(&request.market) {
        LoadedAccount::Found(account) => account,
        LoadedAccount::Missing | LoadedAccount::Failed => return Err(contract()),
    };
    check_account_header(&market_account, &request.market, request.observed_slot)?;
    if market_account.owner.as_str() != program_id.to_string() {
        return Err(WriteErrorCode::ReserveMarketMismatch);
    }
    if market_account.data.len() < 8 || market_account.data[..8] != MARKET_DISCRIMINATOR {
        return Err(contract());
    }
    let market = decode_market(&market_account.data).map_err(decode_market_error)?;
    if market.emergency_mode {
        return Err(WriteErrorCode::ReserveEmergencyMode);
    }

    // Obligation account.
    let obligation_account = match load(&request.obligation) {
        LoadedAccount::Found(account) => account,
        LoadedAccount::Missing => return Err(WriteErrorCode::ObligationNotFound),
        LoadedAccount::Failed => return Err(contract()),
    };
    check_account_header(
        &obligation_account,
        &request.obligation,
        request.observed_slot,
    )?;
    if obligation_account.owner.as_str() != program_id.to_string() {
        return Err(WriteErrorCode::ObligationNotFound);
    }
    let obligation =
        decode_obligation(&obligation_account.data).map_err(decode_obligation_error)?;
    if obligation.owner != request.wallet.as_str() {
        return Err(WriteErrorCode::ObligationOwnerMismatch);
    }
    if obligation.lending_market != request.market.as_str() {
        return Err(WriteErrorCode::ObligationMarketMismatch);
    }
    if obligation.stale && !allow_observed_extension {
        return Err(WriteErrorCode::ObligationStale);
    }
    if obligation.pending_owner != Pubkey::default().to_string()
        || obligation.ownership_transfer_state != 0
    {
        return Err(contract());
    }
    if request.clock.slot < obligation.last_update_slot {
        return Err(contract());
    }

    // Duplicate active entries inside one side would double-count trackers.
    let mut deposit_seen = BTreeSet::new();
    for deposit in &obligation.deposits {
        if !deposit_seen.insert(deposit.reserve.clone()) {
            return Err(contract());
        }
    }
    let mut borrow_seen = BTreeSet::new();
    for borrow in &obligation.borrows {
        if !borrow_seen.insert(borrow.reserve.clone()) {
            return Err(contract());
        }
    }

    // Reserve address order: obligation deposits, obligation borrows, target.
    let mut reserve_addresses: Vec<String> = Vec::new();
    for deposit in &obligation.deposits {
        if !reserve_addresses.contains(&deposit.reserve) {
            reserve_addresses.push(deposit.reserve.clone());
        }
    }
    for borrow in &obligation.borrows {
        if !reserve_addresses.contains(&borrow.reserve) {
            reserve_addresses.push(borrow.reserve.clone());
        }
    }
    if !reserve_addresses.contains(&request.target_reserve.as_str().to_string()) {
        reserve_addresses.push(request.target_reserve.as_str().to_string());
    }

    let mut reserves: Vec<PositionReserve> = Vec::with_capacity(reserve_addresses.len());
    for address in &reserve_addresses {
        let account_address = AccountId::new(address.clone());
        let account = match load(&account_address) {
            LoadedAccount::Found(account) => account,
            LoadedAccount::Missing => return Err(WriteErrorCode::ReserveNotFound),
            LoadedAccount::Failed => return Err(contract()),
        };
        check_account_header(&account, &account_address, request.observed_slot)?;
        if account.owner.as_str() != program_id.to_string() {
            return Err(WriteErrorCode::ReserveNotFound);
        }
        if account.data.len() < 16 || account.data[..8] != RESERVE_DISCRIMINATOR {
            return Err(contract());
        }
        if u64::from_le_bytes(account.data[8..16].try_into().map_err(|_| contract())?) != 1 {
            return Err(WriteErrorCode::ReserveVersionMismatch);
        }
        let decoded = decode_reserve(&account.data).map_err(decode_reserve_error)?;
        if decoded.version != 1 {
            return Err(WriteErrorCode::ReserveVersionMismatch);
        }
        if decoded.lending_market != request.market.as_str() {
            return Err(WriteErrorCode::ReserveMarketMismatch);
        }
        if decoded.status == 1 {
            return Err(WriteErrorCode::ReserveObsolete);
        }
        if decoded.status > 2 {
            return Err(contract());
        }
        if decoded.emergency_mode {
            return Err(WriteErrorCode::ReserveEmergencyMode);
        }
        if decoded.stale && !allow_observed_extension {
            return Err(WriteErrorCode::ReserveStale);
        }
        if decoded.market_price_sf == 0 && !allow_observed_extension {
            return Err(WriteErrorCode::SimulationFailed);
        }
        if decoded.farm_collateral.is_some() && !allow_observed_extension {
            return Err(WriteErrorCode::CollateralStakedInFarm);
        }
        if decoded.farm_debt.is_some() && !allow_observed_extension {
            return Err(WriteErrorCode::UnsupportedOperation);
        }
        let reserve_key = parse_pubkey(&account_address)?;
        validate_reserve_pdas(&decoded, &program_id, &request.market, &reserve_key)?;
        validated_token_program(&decoded)?;
        reserves.push(PositionReserve {
            address: address.clone(),
            reserve: decoded,
        });
    }

    // Referrer token states are mandatory for every borrow accrual account,
    // every padding entry and a borrow target whenever the obligation has a
    // referrer. They are never initialized here.
    let mut referrer_states = BTreeMap::new();
    if let Some(referrer) = super::obligation_referrer(&obligation)? {
        let mut required_reserves: Vec<String> = Vec::new();
        for borrow in &obligation.borrows {
            if !required_reserves.contains(&borrow.reserve) {
                required_reserves.push(borrow.reserve.clone());
            }
        }
        if request.target_requires_referrer_state
            && !required_reserves.contains(&request.target_reserve.as_str().to_string())
        {
            required_reserves.push(request.target_reserve.as_str().to_string());
        }
        for reserve_address in required_reserves {
            let reserve = reserves
                .iter()
                .find(|entry| entry.address == reserve_address)
                .ok_or_else(contract)?;
            let reserve_key = parse_pubkey_text(&reserve_address)?;
            let state_key = derive_referrer_token_state(&program_id, &referrer, &reserve_key)?;
            let state_address = account_of(&state_key);
            let account = match load(&state_address) {
                LoadedAccount::Found(account) => account,
                LoadedAccount::Missing | LoadedAccount::Failed => return Err(contract()),
            };
            check_account_header(&account, &state_address, request.observed_slot)?;
            if account.owner.as_str() != program_id.to_string() {
                return Err(contract());
            }
            let decoded = decode_referrer_token_state(&account.data)?;
            if decoded.referrer != referrer {
                return Err(contract());
            }
            let reserve_mint = parse_pubkey_text(&reserve.reserve.mint)?;
            if decoded.mint != reserve_mint {
                return Err(contract());
            }
            let (canonical_pda, canonical_bump) = Pubkey::find_program_address(
                &[
                    b"referrer_acc",
                    decoded.referrer.as_ref(),
                    reserve_key.as_ref(),
                ],
                &program_id,
            );
            if canonical_pda != state_key || decoded.bump != canonical_bump {
                return Err(contract());
            }
            let recreated = Pubkey::create_program_address(
                &[
                    b"referrer_acc",
                    decoded.referrer.as_ref(),
                    reserve_key.as_ref(),
                    &[decoded.bump],
                ],
                &program_id,
            )
            .map_err(|_| contract())?;
            if recreated != state_key {
                return Err(contract());
            }
            referrer_states.insert(
                reserve_address,
                VerifiedReferrerTokenState {
                    address: state_key,
                    referrer: decoded.referrer,
                    mint: decoded.mint,
                    amount_unclaimed_sf: decoded.amount_unclaimed_sf,
                    amount_cumulative_sf: decoded.amount_cumulative_sf,
                    bump: decoded.bump,
                },
            );
        }
    }

    Ok(VerifiedPosition {
        program_id,
        market_address: request.market.clone(),
        market,
        obligation_address: request.obligation.clone(),
        obligation,
        reserves,
        referrer_states,
        target_reserve: request.target_reserve.clone(),
        clock: request.clock,
        observed_slot: request.observed_slot,
    })
}

/// Verify one existing position by reading confirmed accounts from a source.
pub(crate) fn verify_position(
    source: &mut dyn KlendAccountSource,
    request: &PositionVerifyRequest,
) -> Result<VerifiedPosition, WriteErrorCode> {
    verify_with_loader(request, |address| load_from_source(source, address))
}

/// Verify one existing position from an already fetched confirmed observation.
pub(crate) fn verify_confirmed_position(
    observation: &ConfirmedObservation,
    request: &PositionVerifyRequest,
) -> Result<VerifiedPosition, WriteErrorCode> {
    if observation.context_slot != request.observed_slot {
        return Err(contract());
    }
    verify_with_loader(request, |address| {
        match observation.accounts.get(address.as_str()) {
            Some(account) => LoadedAccount::Found(account.clone()),
            None => LoadedAccount::Missing,
        }
    })
}

fn verify_confirmed_position_observed_extension(
    observation: &ConfirmedObservation,
    request: &PositionVerifyRequest,
) -> Result<VerifiedPosition, WriteErrorCode> {
    if observation.context_slot != request.observed_slot {
        return Err(contract());
    }
    verify_with_loader_mode(
        request,
        |address| match observation.accounts.get(address.as_str()) {
            Some(account) => LoadedAccount::Found(account.clone()),
            None => LoadedAccount::Missing,
        },
        true,
    )
}

// ---------------------- observed-batch closure (T23) ----------------------

/// Maximum slot span allowed between the complete scan slot S, the exploration
/// floor F and the final single getMultipleAccounts batch slot B. A larger gap
/// is treated as an incomplete observation and rejected.
pub(crate) const MAX_OBSERVATION_SPAN_SLOTS: u64 = 32;
const TOKEN_ACCOUNT_BASE_LEN: usize = 165;
const MINT_BASE_LEN: usize = 82;

/// Verified existing position together with chain-time oracle observations
/// derived from the same final batch B.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ObservedVerifiedPosition {
    pub(crate) position: VerifiedPosition,
    pub(crate) observations: BTreeMap<String, Vec<OracleObservation>>,
    pub(crate) scope_roles: Vec<ScopeRole>,
    pub(crate) farm: FarmEvidence,
    pub(crate) scan_slot: Slot,
    pub(crate) floor_slot: Slot,
    pub(crate) batch_slot: Slot,
}

/// Verified zero-obligation create target from the final batch B.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ObservedCreatePosition {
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
    pub(crate) scan_slot: Slot,
    pub(crate) floor_slot: Slot,
    pub(crate) observations: BTreeMap<String, Vec<OracleObservation>>,
    pub(crate) scope_roles: Vec<ScopeRole>,
}

/// Selection result produced only from the complete scan evidence and the
/// final single observed batch at slot B.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ObservedSelection {
    Existing(ObservedVerifiedPosition),
    CreateNew(ObservedCreatePosition),
}

/// Inputs for verifying one observed snapshot selection.
pub(crate) struct ObservedSelectionRequest<'a> {
    pub(crate) snapshot: &'a PositionSnapshot,
    pub(crate) wallet: &'a WalletAddress,
    pub(crate) market: &'a AccountId,
    pub(crate) requested_obligation: Option<&'a AccountId>,
    pub(crate) target_reserve: &'a AccountId,
    pub(crate) target_requires_referrer_state: bool,
    pub(crate) allow_create_new: bool,
}

fn snapshot_incomplete() -> PositionError {
    PositionError::SnapshotIncomplete
}

fn observed_verify_error(code: WriteErrorCode) -> PositionError {
    match code {
        WriteErrorCode::UnsupportedOperation => PositionError::UnsupportedConfiguration,
        other => PositionError::Write { code: other },
    }
}

fn observed_port_error(error: PositionError) -> PositionError {
    error
}

/// Rebuild one batch account as a `ChainAccount` pinned to batch slot B.
fn batch_account(
    snapshot: &PositionSnapshot,
    address: &AccountId,
    batch_slot: Slot,
) -> Result<Option<ChainAccount>, PositionError> {
    let Some(entry) = snapshot.batch().entry(address) else {
        return Err(snapshot_incomplete());
    };
    let Some(account) = entry.account() else {
        return Ok(None);
    };
    if account.address() != address {
        return Err(snapshot_incomplete());
    }
    Ok(Some(ChainAccount {
        address: account.address().clone(),
        owner: account.owner().clone(),
        data: account.data().to_vec(),
        slot: Some(batch_slot),
    }))
}

fn require_batch_account(
    snapshot: &PositionSnapshot,
    address: &AccountId,
    batch_slot: Slot,
) -> Result<ChainAccount, PositionError> {
    batch_account(snapshot, address, batch_slot)?.ok_or_else(snapshot_incomplete)
}

fn require_batch_entry(
    snapshot: &PositionSnapshot,
    address: &AccountId,
) -> Result<(), PositionError> {
    if snapshot.batch().entry(address).is_none() {
        return Err(snapshot_incomplete());
    }
    Ok(())
}

fn batch_executable(snapshot: &PositionSnapshot, address: &AccountId) -> Option<bool> {
    snapshot
        .batch()
        .entry(address)
        .and_then(|entry| entry.account().map(PositionAccountSnapshot::executable))
}

fn snapshot_has_scope_reserve(snapshot: &PositionSnapshot) -> bool {
    snapshot.accounts().iter().any(|account| {
        account.owner().as_str() == KLEND_PROGRAM_ID
            && decode_reserve(account.data())
                .map(|reserve| reserve.scope_prices.is_some())
                .unwrap_or(false)
    })
}

fn snapshot_has_strict_clock(snapshot: &PositionSnapshot) -> bool {
    snapshot
        .batch()
        .entry(&AccountId::new(SYSVAR_CLOCK_ADDRESS))
        .is_some()
}

fn map_scope_config_error(error: RiskError) -> PositionError {
    match error {
        RiskError::InvalidOracleConfig | RiskError::InvalidTwapConfig => {
            PositionError::UnsupportedConfiguration
        }
        _ => PositionError::PriceInvalid,
    }
}

/// Decode the on-chain Clock account from the same batch B when it is demanded.
/// Missing/null/invalid Clock is SnapshotIncomplete; local observation time,
/// block time or reserve timestamps are never substituted.
fn clock_from_batch(snapshot: &PositionSnapshot) -> Result<Option<ChainClock>, PositionError> {
    let address = AccountId::new(SYSVAR_CLOCK_ADDRESS);
    let Some(entry) = snapshot.batch().entry(&address) else {
        return Ok(None);
    };
    let Some(account) = entry.account() else {
        return Err(snapshot_incomplete());
    };
    if account.address() != &address
        || account.owner().as_str() != SYSVAR_CLOCK_OWNER
        || account.executable()
        || account.data().len() != SYSVAR_CLOCK_DATA_LEN
    {
        return Err(snapshot_incomplete());
    }
    let data = account.data();
    let slot = u64::from_le_bytes(data[0..8].try_into().map_err(|_| snapshot_incomplete())?);
    if Slot(slot) != snapshot.batch().slot() {
        return Err(snapshot_incomplete());
    }
    let unix_timestamp =
        i64::from_le_bytes(data[32..40].try_into().map_err(|_| snapshot_incomplete())?);
    if unix_timestamp <= 0 {
        return Err(snapshot_incomplete());
    }
    Ok(Some(ChainClock {
        slot,
        unix_timestamp: unix_timestamp as u64,
    }))
}

/// Validate the T21 scan/batch envelope, preserving real S, F and B and
/// rejecting missing chain time or an out-of-bounds observation span.
pub(crate) fn validate_observed_snapshot(
    snapshot: &PositionSnapshot,
) -> Result<ChainClock, PositionError> {
    if snapshot.chain().network() != Network::MainnetBeta {
        return Err(PositionError::UnsupportedConfiguration);
    }
    if snapshot.scan().scanned_program().as_str() != KLEND_PROGRAM_ID {
        return Err(snapshot_incomplete());
    }
    let scan = snapshot.scan();
    let batch = snapshot.batch();
    let chain = snapshot.chain();
    let evidence = snapshot.evidence();
    if !scan.complete() || !scan.consistent() {
        return Err(snapshot_incomplete());
    }
    let scan_slot = scan.scan_slot();
    let floor_slot = batch.min_context_slot();
    let batch_slot = batch.slot();
    if batch_slot != chain.slot() {
        return Err(snapshot_incomplete());
    }
    if batch.scan_slot() != scan_slot {
        return Err(snapshot_incomplete());
    }
    if evidence.scan_slot() != scan_slot
        || evidence.min_context_slot() != floor_slot
        || evidence.scanned_program().as_str() != KLEND_PROGRAM_ID
        || evidence.scan_pages() != scan.scan_pages()
    {
        return Err(snapshot_incomplete());
    }
    if floor_slot.0 < scan_slot.0 || batch_slot.0 < floor_slot.0 {
        return Err(snapshot_incomplete());
    }
    if batch_slot.0.saturating_sub(scan_slot.0) > MAX_OBSERVATION_SPAN_SLOTS {
        return Err(snapshot_incomplete());
    }
    let present_entries: Vec<&AccountId> = batch
        .entries()
        .iter()
        .filter_map(|entry| entry.account().map(|_| entry.address()))
        .collect();
    if present_entries.len() != snapshot.accounts().len()
        || evidence.accounts_read() as usize != snapshot.accounts().len()
    {
        return Err(snapshot_incomplete());
    }
    for account in snapshot.accounts() {
        let Some(entry) = batch.entry(account.address()) else {
            return Err(snapshot_incomplete());
        };
        let Some(observed) = entry.account() else {
            return Err(snapshot_incomplete());
        };
        if observed != account {
            return Err(snapshot_incomplete());
        }
    }
    if let Some(clock) = clock_from_batch(snapshot)? {
        return Ok(clock);
    }
    // Compatibility Pyth snapshots without a Clock demand may still use the
    // recorded B-time, but Scope or Clock-demanding snapshots cannot bypass it.
    if snapshot_has_scope_reserve(snapshot) || snapshot_has_strict_clock(snapshot) {
        return Err(snapshot_incomplete());
    }
    let block_time = chain.block_time().ok_or_else(snapshot_incomplete)?;
    if block_time.as_millis() < 0 {
        return Err(snapshot_incomplete());
    }
    let unix_timestamp =
        u64::try_from(block_time.as_millis() / 1000).map_err(|_| snapshot_incomplete())?;
    Ok(ChainClock {
        slot: batch_slot.0,
        unix_timestamp,
    })
}

pub(crate) fn validate_mint_account(
    account: &ChainAccount,
    token_program: &Pubkey,
    expected_decimals: u8,
    expected_address: &Pubkey,
) -> Result<(), PositionError> {
    if account.owner.as_str() != token_program.to_string() {
        return Err(PositionError::UnsupportedConfiguration);
    }
    if account.data.len() != MINT_BASE_LEN {
        // Standard SPL Mint base layout is exactly 82 bytes; Token-2022
        // extensions (transfer fee, permanent delegate, hooks, ...) are not
        // supported and must not be guessed at.
        return Err(PositionError::UnsupportedConfiguration);
    }
    // Mint identity is the account address, already matched by the caller's
    // observed batch entry; standard SPL Mint bytes do not contain the mint
    // address. Bytes 0..36 hold COption<Pubkey> mint_authority, 36..44 supply,
    // 44 decimals, 45 is_initialized, 46..82 COption<Pubkey> freeze_authority.
    if account.address.as_str() != expected_address.to_string() {
        return Err(snapshot_incomplete());
    }
    let mint_authority_tag = u32::from_le_bytes([
        account.data[0],
        account.data[1],
        account.data[2],
        account.data[3],
    ]);
    let freeze_authority_tag = u32::from_le_bytes([
        account.data[46],
        account.data[47],
        account.data[48],
        account.data[49],
    ]);
    if !matches!(mint_authority_tag, 0 | 1) || !matches!(freeze_authority_tag, 0 | 1) {
        return Err(snapshot_incomplete());
    }
    if account.data[44] != expected_decimals || account.data[45] != 1 {
        return Err(snapshot_incomplete());
    }
    Ok(())
}

fn validate_token_account(
    account: &ChainAccount,
    token_program: &Pubkey,
    expected_mint: &Pubkey,
    expected_owner: Option<&Pubkey>,
) -> Result<(), PositionError> {
    if account.owner.as_str() != token_program.to_string() {
        return Err(snapshot_incomplete());
    }
    if account.data.len() != TOKEN_ACCOUNT_BASE_LEN {
        return Err(PositionError::UnsupportedConfiguration);
    }
    let mint = Pubkey::try_from(&account.data[..32]).map_err(|_| snapshot_incomplete())?;
    let owner = Pubkey::try_from(&account.data[32..64]).map_err(|_| snapshot_incomplete())?;
    if mint != *expected_mint {
        return Err(snapshot_incomplete());
    }
    if let Some(expected_owner) = expected_owner
        && owner != *expected_owner
    {
        return Err(snapshot_incomplete());
    }
    if account.data[108] != 1 {
        return Err(snapshot_incomplete());
    }
    Ok(())
}

fn derive_user_ata(
    wallet: &WalletAddress,
    token_program: &Pubkey,
    mint: &Pubkey,
) -> Result<Pubkey, PositionError> {
    const ATA_PROGRAM_BYTES: [u8; 32] = [
        140, 151, 37, 143, 78, 36, 137, 241, 187, 61, 16, 41, 20, 142, 13, 131, 11, 90, 19, 153,
        218, 255, 16, 132, 4, 142, 123, 216, 219, 233, 248, 89,
    ];
    let owner = Pubkey::new_from_array(wallet.bytes());
    let ata_program = Pubkey::new_from_array(ATA_PROGRAM_BYTES);
    Ok(Pubkey::find_program_address(
        &[owner.as_ref(), token_program.as_ref(), mint.as_ref()],
        &ata_program,
    )
    .0)
}

fn pyth_quote(
    value: i64,
    confidence: u64,
    exponent: i32,
    timestamp: i64,
) -> Result<OracleQuote, PositionError> {
    if value < 0 || timestamp < 0 {
        return Err(PositionError::PriceInvalid);
    }
    let exponent = u32::try_from(exponent.checked_abs().ok_or(PositionError::PriceInvalid)?)
        .map_err(|_| PositionError::PriceInvalid)?;
    Ok(OracleQuote {
        value: u128::try_from(value).map_err(|_| PositionError::PriceInvalid)?,
        exponent,
        timestamp: u64::try_from(timestamp).map_err(|_| PositionError::PriceInvalid)?,
        confidence: Some(OracleConfidence {
            value: u128::from(confidence),
            exponent,
        }),
        available: true,
    })
}

fn observations_from_batch(
    snapshot: &PositionSnapshot,
    reserves: &[PositionReserve],
    batch_slot: Slot,
) -> Result<BTreeMap<String, Vec<OracleObservation>>, PositionError> {
    let mut map = BTreeMap::new();
    for entry in reserves {
        let reserve = &entry.reserve;
        if reserve.switchboard_price_oracle.is_some()
            || reserve.switchboard_twap_oracle.is_some()
            || reserve.scope_prices.is_some()
        {
            return Err(PositionError::UnsupportedConfiguration);
        }
        let Some(oracle_address) = reserve.pyth_oracle.as_deref() else {
            return Err(PositionError::PriceInvalid);
        };
        let oracle_key = parse_pubkey_text(oracle_address).map_err(observed_verify_error)?;
        let oracle_account = require_batch_account(
            snapshot,
            &AccountId::new(oracle_address.to_string()),
            batch_slot,
        )?;
        let decoded = decode_pyth_price_update(&oracle_account.data)
            .map_err(|_| PositionError::PriceInvalid)?;
        if !decoded.full_verification {
            return Err(PositionError::PriceInvalid);
        }
        let price = pyth_quote(
            decoded.price,
            decoded.confidence,
            decoded.exponent,
            decoded.publish_time,
        )?;
        let twap = pyth_quote(
            decoded.ema_price,
            decoded.ema_confidence,
            decoded.exponent,
            decoded.publish_time,
        )?;
        let observation = OracleObservation {
            kind: OracleKind::Pyth,
            address: oracle_key.to_string(),
            twap_address: None,
            price,
            twap: Some(twap),
            full_verification: decoded.full_verification,
        };
        map.insert(entry.address.clone(), vec![observation]);
    }
    Ok(map)
}

/// Re-derive every account reference from the final observed batch B and
/// validate mint, token program, vault, user ATA and oracle/TWAP relations.
/// Pyth reserves produce their observations; Scope reserves validate the
/// single-segment config and record private role mappings without consuming
/// prices before an OracleDecodeAnswer is supplied.
#[allow(clippy::too_many_arguments)]
fn validate_reserve_references(
    snapshot: &PositionSnapshot,
    program_id: &Pubkey,
    market: &AccountId,
    wallet: &WalletAddress,
    obligation_address: &AccountId,
    obligation_stale: bool,
    target_reserve: &AccountId,
    reserves: &[PositionReserve],
    batch_slot: Slot,
    existing: bool,
    action_side: Option<FarmSide>,
) -> Result<ReserveReferences, PositionError> {
    let strict = snapshot_has_strict_clock(snapshot) || snapshot_has_scope_reserve(snapshot);
    let mut observations: BTreeMap<String, Vec<OracleObservation>> = BTreeMap::new();
    let mut scope_roles: Vec<ScopeRole> = Vec::new();
    let mut token_programs: BTreeSet<AccountId> = BTreeSet::new();
    let market_key = parse_pubkey(market).map_err(observed_verify_error)?;
    let extension = plan_extension(
        obligation_stale,
        obligation_address,
        target_reserve,
        reserves,
        existing,
        action_side,
    )?;
    let mut farm = FarmEvidence {
        extension_active: extension.active,
        ..FarmEvidence::default()
    };
    if extension.active {
        ensure_distinct_farm_addresses(
            &extension,
            reserves,
            target_reserve,
            market,
            obligation_address,
            wallet,
        )?;
        let farms_program = farms_program_key();
        farm.farms_program = Some(validate_farms_program_account(snapshot)?);
        let wallet_key = Pubkey::new_from_array(wallet.bytes());
        farm.payer_wallet = Some(validate_payer_wallet_account(snapshot, wallet)?);
        let obligation_key = parse_pubkey(obligation_address).map_err(observed_verify_error)?;
        let market_authority = derive_market_authority(program_id, &market_key).0;
        if let Some(farm_state_text) = &extension.target_farm_state {
            let verified_farm_state = validate_farm_state_account(
                snapshot,
                farm_state_text,
                &market_authority,
                &farms_program,
            )?;
            let user_state_text = extension
                .target_user_state
                .as_deref()
                .ok_or_else(snapshot_incomplete)?;
            let verified_user_state = validate_user_state_account(
                snapshot,
                user_state_text,
                &verified_farm_state.address,
                &wallet_key,
                &obligation_key,
                &farms_program,
            )?;
            farm.target_farm_state = Some(verified_farm_state);
            farm.target_user_state = Some(verified_user_state);
        } else if extension.target_user_state.is_some() {
            return Err(snapshot_incomplete());
        }
        for farm_state_text in &extension.non_target_farm_states {
            let verified_farm_state = validate_farm_state_account(
                snapshot,
                farm_state_text,
                &market_authority,
                &farms_program,
            )?;
            farm.non_target_farm_states.push(verified_farm_state);
        }
    }
    for entry in reserves {
        let reserve_key = parse_pubkey_text(&entry.address).map_err(observed_verify_error)?;
        let reserve = &entry.reserve;
        validate_reserve_pdas(reserve, program_id, market, &reserve_key)
            .map_err(observed_verify_error)?;
        let token_program = validated_token_program(reserve).map_err(observed_verify_error)?;
        let token_address = AccountId::new(token_program.to_string());
        token_programs.insert(token_address.clone());
        if strict {
            require_batch_account(snapshot, &token_address, batch_slot)?;
        }
        let mint_key = parse_pubkey_text(&reserve.mint).map_err(observed_verify_error)?;
        let mint_address = AccountId::new(reserve.mint.clone());
        let mint_account = require_batch_account(snapshot, &mint_address, batch_slot)?;
        validate_mint_account(
            &mint_account,
            &token_program,
            reserve.mint_decimals,
            &mint_key,
        )?;

        let supply_vault_key =
            parse_pubkey_text(&reserve.supply_vault).map_err(observed_verify_error)?;
        let supply_vault = require_batch_account(
            snapshot,
            &AccountId::new(reserve.supply_vault.clone()),
            batch_slot,
        )?;
        validate_token_account(&supply_vault, &token_program, &mint_key, None)?;

        let fee_vault_key = parse_pubkey_text(&reserve.fee_vault).map_err(observed_verify_error)?;
        let fee_vault = require_batch_account(
            snapshot,
            &AccountId::new(reserve.fee_vault.clone()),
            batch_slot,
        )?;
        validate_token_account(&fee_vault, &token_program, &mint_key, None)?;

        if let Some(collateral_mint_text) = reserve.collateral_mint.as_deref() {
            let collateral_mint_key =
                parse_pubkey_text(collateral_mint_text).map_err(observed_verify_error)?;
            let collateral_mint = require_batch_account(
                snapshot,
                &AccountId::new(collateral_mint_text.to_string()),
                batch_slot,
            )?;
            validate_mint_account(
                &collateral_mint,
                &token_program,
                super::COLLATERAL_MINT_DECIMALS,
                &collateral_mint_key,
            )?;
            if let Some(collateral_supply_text) = reserve.collateral_supply_vault.as_deref() {
                let collateral_supply = require_batch_account(
                    snapshot,
                    &AccountId::new(collateral_supply_text.to_string()),
                    batch_slot,
                )?;
                validate_token_account(
                    &collateral_supply,
                    &token_program,
                    &collateral_mint_key,
                    None,
                )?;
            } else {
                return Err(snapshot_incomplete());
            }
        } else {
            return Err(snapshot_incomplete());
        }

        // The wallet ATA for the target reserve must be explicitly present or
        // explicitly proven absent; an unread address is incomplete.
        if entry.address == target_reserve.as_str() {
            let user_ata = derive_user_ata(wallet, &token_program, &mint_key)?;
            let user_ata_address = AccountId::new(user_ata.to_string());
            require_batch_entry(snapshot, &user_ata_address)?;
            if let Some(user_account) = batch_account(snapshot, &user_ata_address, batch_slot)? {
                let wallet_key = Pubkey::new_from_array(wallet.bytes());
                validate_token_account(
                    &user_account,
                    &token_program,
                    &mint_key,
                    Some(&wallet_key),
                )?;
            }
        }

        match reserve_scope_config(reserve).map_err(map_scope_config_error)? {
            None => {
                let oracle_address = reserve
                    .pyth_oracle
                    .as_deref()
                    .ok_or(PositionError::PriceInvalid)?;
                let oracle_key =
                    parse_pubkey_text(oracle_address).map_err(observed_verify_error)?;
                let oracle_account = require_batch_account(
                    snapshot,
                    &AccountId::new(oracle_address.to_string()),
                    batch_slot,
                )?;
                let decoded = decode_pyth_price_update(&oracle_account.data)
                    .map_err(|_| PositionError::PriceInvalid)?;
                if !decoded.full_verification {
                    return Err(PositionError::PriceInvalid);
                }
                let price = pyth_quote(
                    decoded.price,
                    decoded.confidence,
                    decoded.exponent,
                    decoded.publish_time,
                )?;
                let twap = pyth_quote(
                    decoded.ema_price,
                    decoded.ema_confidence,
                    decoded.exponent,
                    decoded.publish_time,
                )?;
                observations.insert(
                    entry.address.clone(),
                    vec![OracleObservation {
                        kind: OracleKind::Pyth,
                        address: oracle_key.to_string(),
                        twap_address: None,
                        price,
                        twap: Some(twap),
                        full_verification: decoded.full_verification,
                    }],
                );
            }
            Some(config) => {
                let feed_key = parse_pubkey_text(&config.feed).map_err(observed_verify_error)?;
                let feed_address = AccountId::new(config.feed.clone());
                require_batch_account(snapshot, &feed_address, batch_slot)?;
                let _ = feed_key;
                scope_roles.push(ScopeRole {
                    reserve_address: entry.address.clone(),
                    feed: config.feed,
                    spot_index: config.spot_index,
                    twap_index: config.twap_index,
                });
            }
        }
        let _ = (supply_vault_key, fee_vault_key);
    }

    if strict {
        for token in &token_programs {
            require_batch_account(snapshot, token, batch_slot)?;
        }
        let farms_program_address = farm
            .farms_program
            .map(|program| AccountId::new(program.to_string()));
        for account in snapshot.accounts() {
            let required_program = token_programs.contains(account.address())
                || farms_program_address.as_ref() == Some(account.address());
            if account.executable() != required_program {
                return Err(snapshot_incomplete());
            }
        }
        if let Some(program) = &farms_program_address {
            require_batch_account(snapshot, program, batch_slot)?;
        }
    }
    Ok(ReserveReferences {
        observations,
        scope_roles,
        farm,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReserveReferences {
    observations: BTreeMap<String, Vec<OracleObservation>>,
    scope_roles: Vec<ScopeRole>,
    farm: FarmEvidence,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct ExtensionPlan {
    active: bool,
    target_farm_state: Option<String>,
    target_user_state: Option<String>,
    non_target_farm_states: Vec<String>,
}

impl ExtensionPlan {
    fn inactive() -> Self {
        Self::default()
    }

    fn dependency_addresses(
        &self,
        wallet: &WalletAddress,
    ) -> Result<Vec<AccountId>, PositionError> {
        if !self.active {
            return Ok(Vec::new());
        }
        let mut addresses = Vec::new();
        addresses.push(AccountId::new(farms_program_key().to_string()));
        addresses.push(AccountId::new(
            Pubkey::new_from_array(wallet.bytes()).to_string(),
        ));
        if let Some(farm_state) = &self.target_farm_state {
            addresses.push(AccountId::new(farm_state.clone()));
        }
        if let Some(user_state) = &self.target_user_state {
            addresses.push(AccountId::new(user_state.clone()));
        }
        for farm_state in &self.non_target_farm_states {
            addresses.push(AccountId::new(farm_state.clone()));
        }
        Ok(addresses)
    }
}

/// Single private stale/Farm admission contract shared by exploration demand
/// and final B validation (architecture §15.1–§15.2 / T41 rules).
fn plan_extension(
    obligation_stale: bool,
    obligation_address: &AccountId,
    target_reserve: &AccountId,
    reserves: &[PositionReserve],
    existing: bool,
    action_side: Option<FarmSide>,
) -> Result<ExtensionPlan, PositionError> {
    let target = reserves
        .iter()
        .find(|entry| entry.address == target_reserve.as_str())
        .ok_or_else(snapshot_incomplete)?;
    let mut scope_by_address: BTreeMap<String, bool> = BTreeMap::new();
    for entry in reserves {
        let single_segment = reserve_scope_config(&entry.reserve)
            .ok()
            .flatten()
            .is_some();
        scope_by_address.insert(entry.address.clone(), single_segment);
    }
    let has_scope = scope_by_address.values().any(|single| *single);
    let base_eligible = existing && action_side.is_some() && has_scope;

    // Preserve the old stale rejection codes outside the restricted branch.
    if obligation_stale && !base_eligible {
        return Err(observed_verify_error(WriteErrorCode::ObligationStale));
    }
    for entry in reserves {
        if !entry.reserve.stale {
            continue;
        }
        let single_segment = scope_by_address
            .get(&entry.address)
            .copied()
            .unwrap_or(false);
        if !base_eligible || !single_segment {
            return Err(observed_verify_error(WriteErrorCode::ReserveStale));
        }
    }

    let target_collateral = target.reserve.farm_collateral.as_deref();
    let target_debt = target.reserve.farm_debt.as_deref();
    let non_target_any_farm = reserves.iter().any(|entry| {
        entry.address != target_reserve.as_str()
            && (entry.reserve.farm_collateral.is_some() || entry.reserve.farm_debt.is_some())
    });

    if !base_eligible {
        if target_debt.is_some() {
            return Err(PositionError::UnsupportedConfiguration);
        }
        if target_collateral.is_some() {
            return Err(observed_verify_error(
                WriteErrorCode::CollateralStakedInFarm,
            ));
        }
        for entry in reserves
            .iter()
            .filter(|entry| entry.address != target_reserve.as_str())
        {
            if entry.reserve.farm_collateral.is_some() {
                return Err(observed_verify_error(
                    WriteErrorCode::CollateralStakedInFarm,
                ));
            }
            if entry.reserve.farm_debt.is_some() {
                return Err(PositionError::UnsupportedConfiguration);
            }
        }
        return Ok(ExtensionPlan::inactive());
    }

    // Target debt Farm configuration is rejected for every action.
    if target_debt.is_some() {
        return Err(PositionError::UnsupportedConfiguration);
    }

    let active = obligation_stale
        || reserves.iter().any(|entry| entry.reserve.stale)
        || target_collateral.is_some()
        || target_debt.is_some()
        || non_target_any_farm;
    if !active {
        return Ok(ExtensionPlan::inactive());
    }

    let side = action_side.expect("base eligibility requires an action side");
    let target_farm_state = match side {
        FarmSide::Collateral => target_collateral.map(ToString::to_string),
        FarmSide::Debt => None,
    };
    let target_user_state = match &target_farm_state {
        Some(farm_state_text) => {
            let farm_state_key =
                parse_pubkey_text(farm_state_text).map_err(observed_verify_error)?;
            let obligation_key = parse_pubkey(obligation_address).map_err(observed_verify_error)?;
            let (user_state, _) =
                derive_user_state(&farms_program_key(), &farm_state_key, &obligation_key);
            Some(user_state.to_string())
        }
        None => None,
    };
    let mut non_target_farm_states = Vec::new();
    for entry in reserves
        .iter()
        .filter(|entry| entry.address != target_reserve.as_str())
    {
        let configured = match side {
            FarmSide::Collateral => entry.reserve.farm_collateral.as_deref(),
            FarmSide::Debt => entry.reserve.farm_debt.as_deref(),
        };
        if let Some(farm_state) = configured {
            non_target_farm_states.push(farm_state.to_string());
        }
    }
    Ok(ExtensionPlan {
        active: true,
        target_farm_state,
        target_user_state,
        non_target_farm_states,
    })
}

fn batch_present_account<'a>(
    snapshot: &'a PositionSnapshot,
    address: &AccountId,
) -> Result<&'a PositionAccountSnapshot, PositionError> {
    // Explicit null (`ObservedAccount::Absent`) and an unread/missing entry are
    // both rejected as incomplete evidence; a failed read never becomes null.
    let entry = snapshot
        .batch()
        .entry(address)
        .ok_or_else(snapshot_incomplete)?;
    let account = entry.account().ok_or_else(snapshot_incomplete)?;
    if account.address() != address {
        return Err(snapshot_incomplete());
    }
    Ok(account)
}

fn validate_farms_program_account(snapshot: &PositionSnapshot) -> Result<Pubkey, PositionError> {
    let key = farms_program_key();
    let address = AccountId::new(key.to_string());
    let account = batch_present_account(snapshot, &address)?;
    if account.owner().as_str() != farms_program_owner_key().to_string()
        || !account.executable()
        || account.data().len() != FARMS_PROGRAM_DATA_LEN
    {
        return Err(snapshot_incomplete());
    }
    Ok(key)
}

fn validate_payer_wallet_account(
    snapshot: &PositionSnapshot,
    wallet: &WalletAddress,
) -> Result<Pubkey, PositionError> {
    let key = Pubkey::new_from_array(wallet.bytes());
    let address = AccountId::new(key.to_string());
    let account = batch_present_account(snapshot, &address)?;
    if account.executable() {
        return Err(snapshot_incomplete());
    }
    Ok(key)
}

fn validate_farm_state_account(
    snapshot: &PositionSnapshot,
    address_text: &str,
    market_authority: &Pubkey,
    farms_program: &Pubkey,
) -> Result<VerifiedFarmState, PositionError> {
    let address = AccountId::new(address_text.to_string());
    let account = batch_present_account(snapshot, &address)?;
    if account.owner().as_str() != farms_program.to_string() || account.executable() {
        return Err(snapshot_incomplete());
    }
    let key = parse_pubkey(&address).map_err(observed_verify_error)?;
    let facts = decode_farm_state(account.data()).map_err(|_| snapshot_incomplete())?;
    validate_farm_state_relations(&facts, &key, market_authority, farms_program)
        .map_err(|_| snapshot_incomplete())
}

fn validate_user_state_account(
    snapshot: &PositionSnapshot,
    address_text: &str,
    expected_farm_state: &Pubkey,
    expected_owner: &Pubkey,
    obligation: &Pubkey,
    farms_program: &Pubkey,
) -> Result<VerifiedUserState, PositionError> {
    let address = AccountId::new(address_text.to_string());
    let account = batch_present_account(snapshot, &address)?;
    if account.owner().as_str() != farms_program.to_string() || account.executable() {
        return Err(snapshot_incomplete());
    }
    let key = parse_pubkey(&address).map_err(observed_verify_error)?;
    let facts = decode_user_state(account.data()).map_err(|_| snapshot_incomplete())?;
    validate_user_state_relations(
        &facts,
        &key,
        expected_farm_state,
        expected_owner,
        obligation,
        farms_program,
    )
    .map_err(|_| snapshot_incomplete())
}

fn ensure_distinct_farm_addresses(
    plan: &ExtensionPlan,
    reserves: &[PositionReserve],
    target_reserve: &AccountId,
    market: &AccountId,
    obligation: &AccountId,
    wallet: &WalletAddress,
) -> Result<(), PositionError> {
    let mut sensitive: BTreeSet<String> = BTreeSet::new();
    sensitive.insert(farms_program_key().to_string());
    sensitive.insert(target_reserve.as_str().to_string());
    sensitive.insert(market.as_str().to_string());
    sensitive.insert(obligation.as_str().to_string());
    sensitive.insert(Pubkey::new_from_array(wallet.bytes()).to_string());
    for entry in reserves {
        sensitive.insert(entry.address.clone());
    }
    let mut farm_addresses = BTreeSet::new();
    let mut all = Vec::new();
    if let Some(farm_state) = &plan.target_farm_state {
        all.push(farm_state.clone());
    }
    if let Some(user_state) = &plan.target_user_state {
        all.push(user_state.clone());
    }
    all.extend(plan.non_target_farm_states.iter().cloned());
    for address in all {
        if sensitive.contains(&address) || !farm_addresses.insert(address) {
            return Err(PositionError::UnsupportedConfiguration);
        }
    }
    Ok(())
}

fn precheck_existing_closure(
    snapshot: &PositionSnapshot,
    obligation_account: &ChainAccount,
    target_reserve: &AccountId,
    target_requires_referrer_state: bool,
    batch_slot: Slot,
) -> Result<(), PositionError> {
    let obligation = decode_obligation(&obligation_account.data).map_err(|error| match error {
        DecodeError::UnsupportedLayout { .. } => {
            observed_verify_error(WriteErrorCode::ContractViolation)
        }
        _ => snapshot_incomplete(),
    })?;
    let mut reserve_addresses: Vec<String> = Vec::new();
    for deposit in &obligation.deposits {
        if !reserve_addresses.contains(&deposit.reserve) {
            reserve_addresses.push(deposit.reserve.clone());
        }
    }
    for borrow in &obligation.borrows {
        if !reserve_addresses.contains(&borrow.reserve) {
            reserve_addresses.push(borrow.reserve.clone());
        }
    }
    let target_text = target_reserve.as_str().to_string();
    if !reserve_addresses.contains(&target_text) {
        reserve_addresses.push(target_text.clone());
    }
    for address in &reserve_addresses {
        require_batch_account(snapshot, &AccountId::new(address.clone()), batch_slot)?;
    }
    if let Some(referrer) =
        super::obligation_referrer(&obligation).map_err(observed_verify_error)?
    {
        let program_id = parse_pubkey_text(KLEND_PROGRAM_ID).map_err(observed_verify_error)?;
        let mut required = Vec::new();
        for borrow in &obligation.borrows {
            if !required.contains(&borrow.reserve) {
                required.push(borrow.reserve.clone());
            }
        }
        if target_requires_referrer_state && !required.contains(&target_text) {
            required.push(target_text);
        }
        for reserved in required {
            let reserve_key = parse_pubkey_text(&reserved).map_err(observed_verify_error)?;
            let derived = derive_referrer_token_state(&program_id, &referrer, &reserve_key)
                .map_err(observed_verify_error)?;
            let state_address = account_of(&derived);
            require_batch_account(snapshot, &state_address, batch_slot)?;
        }
    }
    Ok(())
}

fn verify_observed_existing(
    request: &ObservedSelectionRequest<'_>,
    snapshot: &PositionSnapshot,
    obligation: &AccountId,
    clock: ChainClock,
    action_side: Option<FarmSide>,
) -> Result<ObservedVerifiedPosition, PositionError> {
    let batch_slot = snapshot.batch().slot();
    let obligation_account = require_batch_account(snapshot, obligation, batch_slot)?;
    precheck_existing_closure(
        snapshot,
        &obligation_account,
        request.target_reserve,
        request.target_requires_referrer_state,
        batch_slot,
    )?;
    // Ensure the market and every derived reference exist in the same batch
    // before decoding/verifying them.
    require_batch_account(snapshot, request.market, batch_slot)?;

    let mut accounts = BTreeMap::new();
    for entry in snapshot.batch().entries() {
        if let Some(account) = entry.account() {
            let chain_account = ChainAccount {
                address: account.address().clone(),
                owner: account.owner().clone(),
                data: account.data().to_vec(),
                slot: Some(batch_slot),
            };
            accounts.insert(account.address().as_str().to_string(), chain_account);
        }
    }
    let observation = ConfirmedObservation {
        context_slot: batch_slot,
        accounts,
    };
    let verify_request = PositionVerifyRequest {
        program_id: AccountId::new(KLEND_PROGRAM_ID),
        market: request.market.clone(),
        wallet: request.wallet.clone(),
        obligation: obligation.clone(),
        target_reserve: request.target_reserve.clone(),
        observed_slot: batch_slot,
        min_context_slot: Some(snapshot.batch().min_context_slot()),
        clock,
        target_requires_referrer_state: request.target_requires_referrer_state,
    };
    let verified = if action_side.is_some() {
        verify_confirmed_position_observed_extension(&observation, &verify_request)
    } else {
        verify_confirmed_position(&observation, &verify_request)
    }
    .map_err(observed_verify_error)?;
    let program_id = parse_pubkey_text(KLEND_PROGRAM_ID).map_err(observed_verify_error)?;
    let references = validate_reserve_references(
        snapshot,
        &program_id,
        request.market,
        request.wallet,
        &verified.obligation_address,
        verified.obligation.stale,
        request.target_reserve,
        &verified.reserves,
        batch_slot,
        true,
        action_side,
    )?;
    Ok(ObservedVerifiedPosition {
        position: verified,
        observations: references.observations,
        scope_roles: references.scope_roles,
        farm: references.farm,
        scan_slot: snapshot.scan().scan_slot(),
        floor_slot: snapshot.batch().min_context_slot(),
        batch_slot,
    })
}

fn verify_observed_create(
    request: &ObservedSelectionRequest<'_>,
    snapshot: &PositionSnapshot,
    clock: ChainClock,
    action_side: Option<FarmSide>,
) -> Result<ObservedCreatePosition, PositionError> {
    let batch_slot = snapshot.batch().slot();
    let program_id = parse_pubkey_text(KLEND_PROGRAM_ID).map_err(observed_verify_error)?;
    let market_account = require_batch_account(snapshot, request.market, batch_slot)?;
    if market_account.owner.as_str() != program_id.to_string() {
        return Err(observed_verify_error(WriteErrorCode::ReserveMarketMismatch));
    }
    if market_account.data.len() < 8 || market_account.data[..8] != MARKET_DISCRIMINATOR {
        return Err(snapshot_incomplete());
    }
    let market = decode_market(&market_account.data).map_err(|error| match error {
        DecodeError::UnsupportedLayout { .. } => {
            observed_verify_error(WriteErrorCode::ReserveVersionMismatch)
        }
        _ => snapshot_incomplete(),
    })?;
    if market.emergency_mode {
        return Err(observed_verify_error(WriteErrorCode::ReserveEmergencyMode));
    }

    let reserve_account = require_batch_account(snapshot, request.target_reserve, batch_slot)?;
    if reserve_account.owner.as_str() != program_id.to_string() {
        return Err(observed_verify_error(WriteErrorCode::ReserveNotFound));
    }
    let reserve = decode_reserve(&reserve_account.data).map_err(|error| match error {
        DecodeError::UnsupportedLayout { .. } => {
            observed_verify_error(WriteErrorCode::ReserveVersionMismatch)
        }
        _ => snapshot_incomplete(),
    })?;
    if reserve.lending_market != request.market.as_str() {
        return Err(observed_verify_error(WriteErrorCode::ReserveMarketMismatch));
    }
    if reserve.status == 1 {
        return Err(observed_verify_error(WriteErrorCode::ReserveObsolete));
    }
    if reserve.status > 2 {
        return Err(snapshot_incomplete());
    }
    if reserve.emergency_mode {
        return Err(observed_verify_error(WriteErrorCode::ReserveEmergencyMode));
    }
    if reserve.stale {
        return Err(observed_verify_error(WriteErrorCode::ReserveStale));
    }
    if reserve.farm_collateral.is_some() {
        return Err(observed_verify_error(
            WriteErrorCode::CollateralStakedInFarm,
        ));
    }
    if reserve.farm_debt.is_some() {
        return Err(PositionError::UnsupportedConfiguration);
    }
    let reserve_key = parse_pubkey(request.target_reserve).map_err(observed_verify_error)?;
    validate_reserve_pdas(&reserve, &program_id, request.market, &reserve_key)
        .map_err(observed_verify_error)?;
    validated_token_program(&reserve).map_err(observed_verify_error)?;

    let wallet_key = Pubkey::new_from_array(request.wallet.bytes());
    let market_key = parse_pubkey(request.market).map_err(observed_verify_error)?;
    let derived_pda = derive_vanilla_obligation_pda(&program_id, &wallet_key, &market_key)
        .map_err(observed_verify_error)?;
    let obligation_address = account_of(&derived_pda);
    require_batch_entry(snapshot, &obligation_address)?;
    match batch_account(snapshot, &obligation_address, batch_slot)? {
        Some(_) => {
            return Err(observed_verify_error(WriteErrorCode::ObligationPdaOccupied));
        }
        None => {}
    }

    let metadata_key =
        derive_user_metadata_pda(&program_id, &wallet_key).map_err(observed_verify_error)?;
    let user_metadata_address = account_of(&metadata_key);
    require_batch_entry(snapshot, &user_metadata_address)?;
    let create_user_metadata = match batch_account(snapshot, &user_metadata_address, batch_slot)? {
        None => true,
        Some(account) => {
            if account.owner.as_str() != program_id.to_string() {
                return Err(observed_verify_error(WriteErrorCode::UserMetadataInvalid));
            }
            let metadata = decode_user_metadata(&account.data)
                .map_err(|_| observed_verify_error(WriteErrorCode::UserMetadataInvalid))?;
            if metadata.owner != request.wallet.as_str() {
                return Err(observed_verify_error(WriteErrorCode::UserMetadataInvalid));
            }
            false
        }
    };

    let reserves = vec![PositionReserve {
        address: request.target_reserve.as_str().to_string(),
        reserve: reserve.clone(),
    }];
    let references = validate_reserve_references(
        snapshot,
        &program_id,
        request.market,
        request.wallet,
        &obligation_address,
        false,
        request.target_reserve,
        &reserves,
        batch_slot,
        false,
        action_side,
    )?;
    Ok(ObservedCreatePosition {
        market_address: request.market.clone(),
        market,
        wallet: request.wallet.clone(),
        target_reserve_address: request.target_reserve.clone(),
        target_reserve: reserve,
        obligation_address,
        user_metadata_address,
        create_user_metadata,
        clock,
        observed_slot: batch_slot,
        scan_slot: snapshot.scan().scan_slot(),
        floor_slot: snapshot.batch().min_context_slot(),
        observations: references.observations,
        scope_roles: references.scope_roles,
    })
}

/// Verify one selection and all derived references from the T21 `ObservedBatch`
/// at its final slot B. Values always come from the batch at B; scan evidence
/// at S only establishes membership/absence and selection.
pub(crate) fn verify_observed_selection(
    request: &ObservedSelectionRequest<'_>,
) -> Result<ObservedSelection, PositionError> {
    verify_observed_selection_with_side(request, None)
}

pub(crate) fn verify_observed_selection_with_side(
    request: &ObservedSelectionRequest<'_>,
    action_side: Option<FarmSide>,
) -> Result<ObservedSelection, PositionError> {
    let snapshot = request.snapshot;
    let clock = validate_observed_snapshot(snapshot)?;
    if snapshot.wallet() != request.wallet
        || snapshot.market() != request.market
        || snapshot.target_reserve() != request.target_reserve
    {
        return Err(snapshot_incomplete());
    }
    let batch_slot = snapshot.batch().slot();
    let members = snapshot.scan().members();
    let member_set: BTreeSet<String> = members
        .iter()
        .map(|member| member.as_str().to_string())
        .collect();

    if let Some(requested) = request.requested_obligation {
        if !member_set.contains(requested.as_str()) {
            return Err(snapshot_incomplete());
        }
        if let Some(selected) = snapshot.obligation()
            && selected != requested
        {
            return Err(snapshot_incomplete());
        }
        let existing = verify_observed_existing(request, snapshot, requested, clock, action_side)?;
        return Ok(ObservedSelection::Existing(existing));
    }

    if members.len() > 1 {
        return Err(observed_verify_error(
            WriteErrorCode::MultipleObligationsInMarket,
        ));
    }
    if snapshot.obligation().is_some() && members.is_empty() {
        // Zero at S but an obligation appeared by B: never adopt it silently.
        return Err(snapshot_incomplete());
    }
    if let Some(member) = members.first() {
        if let Some(selected) = snapshot.obligation()
            && selected != member
        {
            return Err(snapshot_incomplete());
        }
        let account = require_batch_account(snapshot, member, batch_slot)?;
        let decoded = decode_obligation(&account.data).map_err(|_| snapshot_incomplete())?;
        if decoded.owner != request.wallet.as_str()
            || decoded.lending_market != request.market.as_str()
        {
            return Err(snapshot_incomplete());
        }
        let existing = verify_observed_existing(request, snapshot, member, clock, action_side)?;
        return Ok(ObservedSelection::Existing(existing));
    }

    // Complete zero-member scan: only deposit may create a Vanilla obligation,
    // and any obligation present in the final batch is "zero -> present".
    if !request.allow_create_new {
        return Err(observed_verify_error(WriteErrorCode::ObligationNotFound));
    }
    if snapshot.obligation().is_some() {
        return Err(snapshot_incomplete());
    }
    let program_id = parse_pubkey_text(KLEND_PROGRAM_ID).map_err(observed_verify_error)?;
    for entry in snapshot.batch().entries() {
        let Some(account) = entry.account() else {
            continue;
        };
        if account.owner().as_str() != program_id.to_string() {
            continue;
        }
        if let Ok(decoded) = decode_obligation(account.data()) {
            if decoded.owner == request.wallet.as_str()
                && decoded.lending_market == request.market.as_str()
            {
                return Err(snapshot_incomplete());
            }
        }
    }
    let created = verify_observed_create(request, snapshot, clock, action_side)?;
    Ok(ObservedSelection::CreateNew(created))
}

// Keep the unused compatibility import anchored.
#[allow(dead_code)]
fn _observed_type_anchor(_: Option<&PositionChainContext>) {}

#[allow(dead_code)]
fn _observed_unused(_: fn(PositionError) -> PositionError) {
    let _ = observed_port_error;
}

// ------------------ source-backed observation and T>=B rescan (T23) ------------------

const MAX_SCAN_PAGES: usize = 256;

/// Caller inputs for one complete source-backed observation round. Only tests
/// and private K helpers use this; the Host injects the already confirmed
/// snapshot through `PositionPlannerTask`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ObservedSnapshotReadRequest {
    pub(crate) scope: Scope,
    pub(crate) genesis_hash: AccountId,
    pub(crate) wallet: WalletAddress,
    pub(crate) market: AccountId,
    pub(crate) requested_obligation: Option<AccountId>,
    pub(crate) target_reserve: AccountId,
    pub(crate) allow_create_new: bool,
    pub(crate) target_requires_referrer_state: bool,
    pub(crate) caller_floor: Option<Slot>,
    pub(crate) block_time: Option<Timestamp>,
    pub(crate) observed_at: Timestamp,
}

enum RoundAttempt {
    Done(PositionSnapshot),
    Retry(PositionError),
}

struct ObservedCollector<'a> {
    source: &'a mut dyn KlendAccountSource,
    accounts: BTreeMap<String, ChainAccount>,
    absent: BTreeSet<String>,
    required: BTreeSet<String>,
    demand: Vec<AccountId>,
    seen: BTreeSet<String>,
    high_slot: u64,
}

impl<'a> ObservedCollector<'a> {
    fn new(source: &'a mut dyn KlendAccountSource) -> Self {
        Self {
            source,
            accounts: BTreeMap::new(),
            absent: BTreeSet::new(),
            required: BTreeSet::new(),
            demand: Vec::new(),
            seen: BTreeSet::new(),
            high_slot: 0,
        }
    }

    fn add_demand(&mut self, address: &AccountId) {
        if self.seen.insert(address.as_str().to_string()) {
            self.demand.push(address.clone());
        }
    }

    fn require_demand(&mut self, address: &AccountId) {
        self.add_demand(address);
        self.required.insert(address.as_str().to_string());
    }

    fn fetch_required(
        &mut self,
        address: &AccountId,
        slot: &mut Slot,
    ) -> Result<ChainAccount, PositionError> {
        if let Some(account) = self.accounts.get(address.as_str()) {
            return Ok(account.clone());
        }
        self.add_demand(address);
        self.required.insert(address.as_str().to_string());
        match self.source.get_account(address) {
            AccountResponse::Found(account) => {
                if account.address != *address {
                    return Err(snapshot_incomplete());
                }
                let observed_slot = account.slot.ok_or_else(snapshot_incomplete)?;
                self.high_slot = self.high_slot.max(observed_slot.0);
                *slot = observed_slot;
                self.accounts
                    .insert(address.as_str().to_string(), account.clone());
                Ok(account)
            }
            AccountResponse::NotFound { context_slot } => {
                if let Some(observed) = context_slot {
                    self.high_slot = self.high_slot.max(observed.0);
                }
                Err(snapshot_incomplete())
            }
            AccountResponse::Failed { context_slot, .. } => {
                if let Some(observed) = context_slot {
                    self.high_slot = self.high_slot.max(observed.0);
                }
                Err(snapshot_incomplete())
            }
        }
    }

    fn fetch_optional(
        &mut self,
        address: &AccountId,
        slot: &mut Slot,
    ) -> Result<Option<ChainAccount>, PositionError> {
        if let Some(account) = self.accounts.get(address.as_str()) {
            return Ok(Some(account.clone()));
        }
        if self.absent.contains(address.as_str()) {
            return Ok(None);
        }
        self.add_demand(address);
        match self.source.get_account(address) {
            AccountResponse::Found(account) => {
                if account.address != *address {
                    return Err(snapshot_incomplete());
                }
                let observed_slot = account.slot.ok_or_else(snapshot_incomplete)?;
                self.high_slot = self.high_slot.max(observed_slot.0);
                *slot = observed_slot;
                self.accounts
                    .insert(address.as_str().to_string(), account.clone());
                Ok(Some(account))
            }
            AccountResponse::NotFound { context_slot } => {
                if let Some(observed) = context_slot {
                    self.high_slot = self.high_slot.max(observed.0);
                }
                self.absent.insert(address.as_str().to_string());
                Ok(None)
            }
            AccountResponse::Failed { context_slot, .. } => {
                if let Some(observed) = context_slot {
                    self.high_slot = self.high_slot.max(observed.0);
                }
                Err(snapshot_incomplete())
            }
        }
    }
}

fn scan_observed_obligations(
    source: &mut dyn KlendAccountSource,
    request: &ObservedSnapshotReadRequest,
) -> Result<(Slot, u32, Vec<ChainAccount>), PositionError> {
    let program_id = parse_pubkey_text(KLEND_PROGRAM_ID).map_err(observed_verify_error)?;
    let owner_filter = super::super::layout::obligation_owner_filter(&request.wallet);
    let market_filter = super::super::layout::obligation_market_filter(&request.market);
    let mut cursor: Option<String> = None;
    let mut seen_cursors = BTreeSet::new();
    let mut pages = 0u32;
    let mut scan_slot: Option<Slot> = None;
    let mut seen_accounts = BTreeSet::new();
    let mut accounts = Vec::new();
    loop {
        pages = pages.checked_add(1).ok_or_else(snapshot_incomplete)?;
        if pages as usize > MAX_SCAN_PAGES {
            return Err(snapshot_incomplete());
        }
        let query = AccountScanQuery {
            program_id: AccountId::new(KLEND_PROGRAM_ID),
            filters: vec![owner_filter.clone(), market_filter.clone()],
            cursor: cursor.clone(),
        };
        match source.scan_program_accounts(&query) {
            ScanPage::Page {
                accounts: page_accounts,
                next_cursor,
                context_slot,
            } => {
                let slot = context_slot.ok_or_else(snapshot_incomplete)?;
                if slot.0 == 0 {
                    return Err(snapshot_incomplete());
                }
                if let Some(existing) = scan_slot {
                    if existing != slot {
                        return Err(snapshot_incomplete());
                    }
                } else {
                    scan_slot = Some(slot);
                }
                for account in page_accounts {
                    if account.owner.as_str() != program_id.to_string() {
                        return Err(snapshot_incomplete());
                    }
                    let decoded =
                        decode_obligation(&account.data).map_err(|_| snapshot_incomplete())?;
                    if decoded.owner != request.wallet.as_str()
                        || decoded.lending_market != request.market.as_str()
                    {
                        return Err(snapshot_incomplete());
                    }
                    if !seen_accounts.insert(account.address.as_str().to_string()) {
                        return Err(snapshot_incomplete());
                    }
                    accounts.push(account);
                }
                match next_cursor {
                    None => break,
                    Some(next) => {
                        if next.is_empty() || !seen_cursors.insert(next.clone()) {
                            return Err(snapshot_incomplete());
                        }
                        cursor = Some(next);
                    }
                }
            }
            ScanPage::Interrupted { .. } | ScanPage::Failed { .. } => {
                return Err(snapshot_incomplete());
            }
        }
    }
    let scan_slot = scan_slot.ok_or_else(snapshot_incomplete)?;
    Ok((scan_slot, pages, accounts))
}

fn selected_address(
    request: &ObservedSnapshotReadRequest,
    scanned: &[ChainAccount],
) -> Result<Option<AccountId>, PositionError> {
    let matches: Vec<&ChainAccount> = scanned
        .iter()
        .filter(|account| {
            decode_obligation(&account.data)
                .map(|decoded| {
                    decoded.owner == request.wallet.as_str()
                        && decoded.lending_market == request.market.as_str()
                })
                .unwrap_or(false)
        })
        .collect();
    if let Some(requested) = &request.requested_obligation {
        if !matches.iter().any(|account| account.address == *requested) {
            return Err(snapshot_incomplete());
        }
        return Ok(Some(requested.clone()));
    }
    match matches.len() {
        0 => {
            if request.allow_create_new {
                Ok(None)
            } else {
                Err(observed_verify_error(WriteErrorCode::ObligationNotFound))
            }
        }
        1 => Ok(Some(matches[0].address.clone())),
        _ => Err(observed_verify_error(
            WriteErrorCode::MultipleObligationsInMarket,
        )),
    }
}

fn fetch_reserve_references(
    collector: &mut ObservedCollector<'_>,
    request: &ObservedSnapshotReadRequest,
    program_id: &Pubkey,
    wallet_key: &Pubkey,
    market_key: &Pubkey,
    reserve_address: &AccountId,
    reserve: &DecodedReserve,
    is_target: bool,
    slot: &mut Slot,
) -> Result<(), PositionError> {
    let token_program = validated_token_program(reserve).map_err(observed_verify_error)?;
    let mint_key = parse_pubkey_text(&reserve.mint).map_err(observed_verify_error)?;
    collector.fetch_required(&AccountId::new(reserve.mint.clone()), slot)?;
    collector.fetch_required(&AccountId::new(reserve.supply_vault.clone()), slot)?;
    collector.fetch_required(&AccountId::new(reserve.fee_vault.clone()), slot)?;
    if let Some(collateral_mint) = reserve.collateral_mint.as_deref() {
        collector.fetch_required(&AccountId::new(collateral_mint.to_string()), slot)?;
    }
    if let Some(collateral_supply) = reserve.collateral_supply_vault.as_deref() {
        collector.fetch_required(&AccountId::new(collateral_supply.to_string()), slot)?;
    }
    if reserve.switchboard_price_oracle.is_some()
        || reserve.switchboard_twap_oracle.is_some()
        || reserve.scope_prices.is_some()
    {
        return Err(PositionError::UnsupportedConfiguration);
    }
    let Some(oracle) = reserve.pyth_oracle.as_deref() else {
        return Err(PositionError::PriceInvalid);
    };
    collector.fetch_required(&AccountId::new(oracle.to_string()), slot)?;
    if is_target {
        let user_ata = derive_user_ata(&request.wallet, &token_program, &mint_key)?;
        collector.fetch_optional(&AccountId::new(user_ata.to_string()), slot)?;
    }
    let _ = (program_id, wallet_key, market_key, reserve_address);
    Ok(())
}

fn read_observed_round(
    source: &mut dyn KlendAccountSource,
    request: &ObservedSnapshotReadRequest,
) -> Result<RoundAttempt, PositionError> {
    let (scan_slot, scan_pages, scanned) = match scan_observed_obligations(source, request) {
        Ok(value) => value,
        Err(error) => return Ok(RoundAttempt::Retry(error)),
    };
    let selected = selected_address(request, &scanned)?;
    let program_id = parse_pubkey_text(KLEND_PROGRAM_ID).map_err(observed_verify_error)?;
    let wallet_key = Pubkey::new_from_array(request.wallet.bytes());
    let market_key = parse_pubkey(&request.market).map_err(observed_verify_error)?;
    let mut slot = scan_slot;
    let mut collector = ObservedCollector::new(source);
    let market_account = collector.fetch_required(&request.market, &mut slot)?;
    if market_account.owner.as_str() != program_id.to_string()
        || market_account.data.len() < 8
        || market_account.data[..8] != MARKET_DISCRIMINATOR
    {
        return Err(observed_verify_error(WriteErrorCode::ReserveMarketMismatch));
    }
    let market = decode_market(&market_account.data)
        .map_err(|_| observed_verify_error(WriteErrorCode::ReserveVersionMismatch))?;
    if market.emergency_mode {
        return Err(observed_verify_error(WriteErrorCode::ReserveEmergencyMode));
    }

    let target_account = collector.fetch_required(&request.target_reserve, &mut slot)?;
    if target_account.owner.as_str() != program_id.to_string() {
        return Err(observed_verify_error(WriteErrorCode::ReserveNotFound));
    }
    let target_decoded = decode_reserve(&target_account.data)
        .map_err(|_| observed_verify_error(WriteErrorCode::ReserveVersionMismatch))?;
    if target_decoded.lending_market != request.market.as_str() {
        return Err(observed_verify_error(WriteErrorCode::ReserveMarketMismatch));
    }

    let selection_slot = selected.clone();
    if let Some(obligation_address) = &selected {
        let obligation_account = collector.fetch_required(obligation_address, &mut slot)?;
        let obligation =
            decode_obligation(&obligation_account.data).map_err(|_| snapshot_incomplete())?;
        if obligation.owner != request.wallet.as_str()
            || obligation.lending_market != request.market.as_str()
        {
            return Err(snapshot_incomplete());
        }
        let mut reserve_addresses = Vec::new();
        for deposit in &obligation.deposits {
            if !reserve_addresses.contains(&deposit.reserve) {
                reserve_addresses.push(deposit.reserve.clone());
            }
        }
        for borrow in &obligation.borrows {
            if !reserve_addresses.contains(&borrow.reserve) {
                reserve_addresses.push(borrow.reserve.clone());
            }
        }
        let target_text = request.target_reserve.as_str().to_string();
        if !reserve_addresses.contains(&target_text) {
            reserve_addresses.push(target_text.clone());
        }
        for address_text in &reserve_addresses {
            let address = AccountId::new(address_text.clone());
            let account = collector.fetch_required(&address, &mut slot)?;
            let decoded = decode_reserve(&account.data)
                .map_err(|_| observed_verify_error(WriteErrorCode::ReserveVersionMismatch))?;
            fetch_reserve_references(
                &mut collector,
                request,
                &program_id,
                &wallet_key,
                &market_key,
                &address,
                &decoded,
                address_text == &target_text,
                &mut slot,
            )?;
        }
        if let Some(referrer) =
            super::obligation_referrer(&obligation).map_err(observed_verify_error)?
        {
            let mut required = Vec::new();
            for borrow in &obligation.borrows {
                if !required.contains(&borrow.reserve) {
                    required.push(borrow.reserve.clone());
                }
            }
            if request.target_requires_referrer_state && !required.contains(&target_text) {
                required.push(target_text);
            }
            for reserved in required {
                let reserve_key = parse_pubkey_text(&reserved).map_err(observed_verify_error)?;
                let derived = derive_referrer_token_state(&program_id, &referrer, &reserve_key)
                    .map_err(observed_verify_error)?;
                collector.fetch_required(&account_of(&derived), &mut slot)?;
            }
        }
    } else {
        let pda = derive_vanilla_obligation_pda(&program_id, &wallet_key, &market_key)
            .map_err(observed_verify_error)?;
        let pda_address = account_of(&pda);
        match collector.fetch_optional(&pda_address, &mut slot)? {
            Some(_) => {
                return Err(observed_verify_error(WriteErrorCode::ObligationPdaOccupied));
            }
            None => {}
        }
        let metadata_key =
            derive_user_metadata_pda(&program_id, &wallet_key).map_err(observed_verify_error)?;
        let metadata_address = account_of(&metadata_key);
        if let Some(metadata_account) = collector.fetch_optional(&metadata_address, &mut slot)? {
            if metadata_account.owner.as_str() != program_id.to_string() {
                return Err(observed_verify_error(WriteErrorCode::UserMetadataInvalid));
            }
            let metadata = decode_user_metadata(&metadata_account.data)
                .map_err(|_| observed_verify_error(WriteErrorCode::UserMetadataInvalid))?;
            if metadata.owner != request.wallet.as_str() {
                return Err(observed_verify_error(WriteErrorCode::UserMetadataInvalid));
            }
        }
        fetch_reserve_references(
            &mut collector,
            request,
            &program_id,
            &wallet_key,
            &market_key,
            &request.target_reserve,
            &target_decoded,
            true,
            &mut slot,
        )?;
    }

    let floor_slot = Slot(
        request
            .caller_floor
            .map_or(0, |floor| floor.0)
            .max(scan_slot.0)
            .max(collector.high_slot),
    );
    let exploration = if collector.high_slot > scan_slot.0 {
        Some(Slot(collector.high_slot))
    } else {
        None
    };
    let demand_addresses = collector.demand.clone();
    let mut final_entries = Vec::with_capacity(demand_addresses.len());
    let mut final_present: BTreeMap<String, PositionAccountSnapshot> = BTreeMap::new();
    let mut batch_slot: Option<Slot> = None;
    for address in &demand_addresses {
        let key = address.as_str().to_string();
        let response = collector.source.get_account(address);
        match response {
            AccountResponse::Found(account) => {
                if account.address != *address {
                    return Ok(RoundAttempt::Retry(snapshot_incomplete()));
                }
                let observed_slot = account.slot.ok_or_else(snapshot_incomplete)?;
                if let Some(existing) = batch_slot {
                    if existing != observed_slot {
                        return Ok(RoundAttempt::Retry(snapshot_incomplete()));
                    }
                } else {
                    batch_slot = Some(observed_slot);
                }
                if observed_slot.0 < floor_slot.0 {
                    return Ok(RoundAttempt::Retry(snapshot_incomplete()));
                }
                let snapshot_account = PositionAccountSnapshot::new(
                    account.address.clone(),
                    account.owner.clone(),
                    0,
                    account.data.clone(),
                )
                .map_err(|_| snapshot_incomplete())?;
                final_present.insert(key.clone(), snapshot_account.clone());
                final_entries.push(
                    ObservedAccountEntry::present(snapshot_account)
                        .map_err(|_| snapshot_incomplete())?,
                );
            }
            AccountResponse::NotFound { context_slot } => {
                if collector.required.contains(&key) {
                    return Ok(RoundAttempt::Retry(snapshot_incomplete()));
                }
                if !collector.absent.contains(&key) {
                    return Ok(RoundAttempt::Retry(snapshot_incomplete()));
                }
                if let Some(observed) = context_slot {
                    if let Some(existing) = batch_slot {
                        if existing != observed {
                            return Ok(RoundAttempt::Retry(snapshot_incomplete()));
                        }
                    } else {
                        batch_slot = Some(observed);
                    }
                    if observed.0 < floor_slot.0 {
                        return Ok(RoundAttempt::Retry(snapshot_incomplete()));
                    }
                }
                final_entries.push(
                    ObservedAccountEntry::absent(address.clone())
                        .map_err(|_| snapshot_incomplete())?,
                );
            }
            AccountResponse::Failed { .. } => {
                return Ok(RoundAttempt::Retry(snapshot_incomplete()));
            }
        }
    }
    let batch_slot = batch_slot.ok_or_else(snapshot_incomplete)?;
    // Optional entries that were absent during exploration must not have
    // appeared by B.
    for absent in &collector.absent {
        if final_present.contains_key(absent) {
            return Ok(RoundAttempt::Retry(snapshot_incomplete()));
        }
    }
    let demand = AccountDemand::new(request.caller_floor, demand_addresses)
        .map_err(|_| snapshot_incomplete())?;
    let batch = ObservedBatch::new(
        demand,
        scan_slot,
        exploration,
        batch_slot,
        floor_slot,
        final_entries,
    )
    .map_err(|_| snapshot_incomplete())?;
    let page_slots = vec![scan_slot; scan_pages as usize];
    let members = scanned
        .iter()
        .map(|account| account.address.clone())
        .collect();
    let scan = ScanEvidence::new(
        AccountId::new(KLEND_PROGRAM_ID),
        scan_slot,
        page_slots,
        members,
        Vec::new(),
        true,
        true,
    )
    .map_err(|_| snapshot_incomplete())?;
    let chain = PositionChainContext::new(
        Network::MainnetBeta,
        request.genesis_hash.clone(),
        batch_slot,
        None,
        request.block_time.clone(),
        request.observed_at.clone(),
    )
    .map_err(|_| snapshot_incomplete())?;
    let snapshot = PositionSnapshot::with_observed(
        request.scope.clone(),
        chain,
        scan,
        batch,
        request.wallet.clone(),
        request.market.clone(),
        selection_slot.clone(),
        request.target_reserve.clone(),
    )
    .map_err(|_| snapshot_incomplete())?;

    // Auto selection and create-new require an independent complete rescan at
    // T >= B. A changed selection or an out-of-window rescan requests exactly
    // one full refetch round from the caller.
    if request.requested_obligation.is_none() {
        let (rescan_slot, _, rescan_accounts) = match scan_observed_obligations(source, request) {
            Ok(value) => value,
            Err(error) => return Ok(RoundAttempt::Retry(error)),
        };
        if rescan_slot.0 < batch_slot.0
            || rescan_slot.0.saturating_sub(scan_slot.0) > MAX_OBSERVATION_SPAN_SLOTS
        {
            return Ok(RoundAttempt::Retry(snapshot_incomplete()));
        }
        let rescan_selected = match selected_address(request, &rescan_accounts) {
            Ok(value) => value,
            Err(error) => return Ok(RoundAttempt::Retry(error)),
        };
        if rescan_selected != selection_slot {
            return Ok(RoundAttempt::Retry(snapshot_incomplete()));
        }
    }

    match verify_observed_selection(&ObservedSelectionRequest {
        snapshot: &snapshot,
        wallet: &request.wallet,
        market: &request.market,
        requested_obligation: request.requested_obligation.as_ref(),
        target_reserve: &request.target_reserve,
        target_requires_referrer_state: request.target_requires_referrer_state,
        allow_create_new: request.allow_create_new,
    }) {
        Ok(_) => Ok(RoundAttempt::Done(snapshot)),
        Err(PositionError::SnapshotIncomplete) => Ok(RoundAttempt::Retry(snapshot_incomplete())),
        Err(error) => Err(error),
    }
}

/// Read one complete source-backed observation with at most one full round
/// refetch on dependency change or out-of-window slots. Persistent omissions,
/// slot mismatches or selection changes end as `SnapshotIncomplete`.
pub(crate) fn read_observed_snapshot(
    source: &mut dyn KlendAccountSource,
    request: &ObservedSnapshotReadRequest,
) -> Result<PositionSnapshot, PositionError> {
    let mut last = snapshot_incomplete();
    for _ in 0..2 {
        match read_observed_round(source, request)? {
            RoundAttempt::Done(snapshot) => return Ok(snapshot),
            RoundAttempt::Retry(error) => last = error,
        }
    }
    Err(last)
}

// -------------------- batched observation contract (T33) --------------------

fn decode_reserve_for_exploration(data: &[u8]) -> Result<DecodedReserve, PositionError> {
    decode_reserve(data).map_err(|_| observed_verify_error(WriteErrorCode::ReserveVersionMismatch))
}

fn explore_reserve_roles(
    collector: &mut ObservedCollector<'_>,
    request: &ObservedSnapshotReadRequest,
    reserve_address: &str,
    reserve: &DecodedReserve,
    is_target: bool,
    slot: &mut Slot,
) -> Result<(), PositionError> {
    let token_program = validated_token_program(reserve).map_err(observed_verify_error)?;
    collector.require_demand(&AccountId::new(token_program.to_string()));
    collector.fetch_required(&AccountId::new(reserve.mint.clone()), slot)?;
    collector.fetch_required(&AccountId::new(reserve.supply_vault.clone()), slot)?;
    collector.fetch_required(&AccountId::new(reserve.fee_vault.clone()), slot)?;
    if let Some(collateral_mint) = reserve.collateral_mint.as_deref() {
        collector.fetch_required(&AccountId::new(collateral_mint.to_string()), slot)?;
    }
    if let Some(collateral_supply) = reserve.collateral_supply_vault.as_deref() {
        collector.fetch_required(&AccountId::new(collateral_supply.to_string()), slot)?;
    }
    match reserve_scope_config(reserve).map_err(map_scope_config_error)? {
        None => {
            let oracle = reserve
                .pyth_oracle
                .as_deref()
                .ok_or(PositionError::PriceInvalid)?;
            parse_pubkey_text(oracle).map_err(observed_verify_error)?;
            collector.fetch_required(&AccountId::new(oracle.to_string()), slot)?;
        }
        Some(config) => {
            parse_pubkey_text(&config.feed).map_err(observed_verify_error)?;
            collector.require_demand(&AccountId::new(config.feed));
        }
    }
    if is_target {
        let token_program_key =
            parse_pubkey_text(&token_program.to_string()).map_err(observed_verify_error)?;
        let mint_key = parse_pubkey_text(&reserve.mint).map_err(observed_verify_error)?;
        let user_ata = derive_user_ata(&request.wallet, &token_program_key, &mint_key)?;
        collector.fetch_optional(&AccountId::new(user_ata.to_string()), slot)?;
    }
    let _ = reserve_address;
    Ok(())
}

fn explore_batch_input(
    source: &mut dyn KlendAccountSource,
    request: &ObservedSnapshotReadRequest,
    scan_slot: Slot,
    scan_pages: u32,
    scanned: &[ChainAccount],
    selected: Option<&AccountId>,
    action_side: Option<FarmSide>,
) -> Result<PositionBatchInput, PositionError> {
    let program_id = parse_pubkey_text(KLEND_PROGRAM_ID).map_err(observed_verify_error)?;
    let wallet_key = Pubkey::new_from_array(request.wallet.bytes());
    let market_key = parse_pubkey(&request.market).map_err(observed_verify_error)?;
    let mut slot = scan_slot;
    let mut collector = ObservedCollector::new(source);
    collector.require_demand(&AccountId::new(SYSVAR_CLOCK_ADDRESS));
    let market_account = collector.fetch_required(&request.market, &mut slot)?;
    if market_account.owner.as_str() != program_id.to_string()
        || market_account.data.len() < 8
        || market_account.data[..8] != MARKET_DISCRIMINATOR
    {
        return Err(observed_verify_error(WriteErrorCode::ReserveMarketMismatch));
    }
    let market = decode_market(&market_account.data)
        .map_err(|_| observed_verify_error(WriteErrorCode::ReserveVersionMismatch))?;
    if market.emergency_mode {
        return Err(observed_verify_error(WriteErrorCode::ReserveEmergencyMode));
    }

    let target_account = collector.fetch_required(&request.target_reserve, &mut slot)?;
    if target_account.owner.as_str() != program_id.to_string() {
        return Err(observed_verify_error(WriteErrorCode::ReserveNotFound));
    }
    let target_decoded = decode_reserve_for_exploration(&target_account.data)?;
    if target_decoded.lending_market != request.market.as_str() {
        return Err(observed_verify_error(WriteErrorCode::ReserveMarketMismatch));
    }

    let target_text = request.target_reserve.as_str().to_string();
    if let Some(obligation_address) = selected {
        let obligation_account = collector.fetch_required(obligation_address, &mut slot)?;
        if obligation_account.owner.as_str() != program_id.to_string() {
            return Err(snapshot_incomplete());
        }
        let obligation =
            decode_obligation(&obligation_account.data).map_err(|_| snapshot_incomplete())?;
        if obligation.owner != request.wallet.as_str()
            || obligation.lending_market != request.market.as_str()
        {
            return Err(snapshot_incomplete());
        }
        let mut reserve_addresses = Vec::new();
        for deposit in &obligation.deposits {
            if !reserve_addresses.contains(&deposit.reserve) {
                reserve_addresses.push(deposit.reserve.clone());
            }
        }
        for borrow in &obligation.borrows {
            if !reserve_addresses.contains(&borrow.reserve) {
                reserve_addresses.push(borrow.reserve.clone());
            }
        }
        if !reserve_addresses.contains(&target_text) {
            reserve_addresses.push(target_text.clone());
        }
        let mut decoded_reserves = Vec::with_capacity(reserve_addresses.len());
        for address_text in &reserve_addresses {
            let address = AccountId::new(address_text.clone());
            let account = collector.fetch_required(&address, &mut slot)?;
            let decoded = decode_reserve_for_exploration(&account.data)?;
            if decoded.lending_market != request.market.as_str() {
                return Err(observed_verify_error(WriteErrorCode::ReserveMarketMismatch));
            }
            decoded_reserves.push(PositionReserve {
                address: address_text.clone(),
                reserve: decoded.clone(),
            });
            explore_reserve_roles(
                &mut collector,
                request,
                address_text,
                &decoded,
                address_text == &target_text,
                &mut slot,
            )?;
        }
        if let Some(referrer) =
            super::obligation_referrer(&obligation).map_err(observed_verify_error)?
        {
            let mut required = Vec::new();
            for borrow in &obligation.borrows {
                if !required.contains(&borrow.reserve) {
                    required.push(borrow.reserve.clone());
                }
            }
            if request.target_requires_referrer_state && !required.contains(&target_text) {
                required.push(target_text.clone());
            }
            for reserved in required {
                let reserve_key = parse_pubkey_text(&reserved).map_err(observed_verify_error)?;
                let derived = derive_referrer_token_state(&program_id, &referrer, &reserve_key)
                    .map_err(observed_verify_error)?;
                collector.require_demand(&account_of(&derived));
            }
        }
        let extension = plan_extension(
            obligation.stale,
            obligation_address,
            &request.target_reserve,
            &decoded_reserves,
            true,
            action_side,
        )?;
        if extension.active {
            for address in extension.dependency_addresses(&request.wallet)? {
                collector.fetch_optional(&address, &mut slot)?;
            }
        }
    } else {
        let pda = derive_vanilla_obligation_pda(&program_id, &wallet_key, &market_key)
            .map_err(observed_verify_error)?;
        let pda_address = account_of(&pda);
        match collector.fetch_optional(&pda_address, &mut slot)? {
            Some(_) => {
                return Err(observed_verify_error(WriteErrorCode::ObligationPdaOccupied));
            }
            None => {}
        }
        let metadata_key =
            derive_user_metadata_pda(&program_id, &wallet_key).map_err(observed_verify_error)?;
        let metadata_address = account_of(&metadata_key);
        if let Some(metadata_account) = collector.fetch_optional(&metadata_address, &mut slot)? {
            if metadata_account.owner.as_str() != program_id.to_string() {
                return Err(observed_verify_error(WriteErrorCode::UserMetadataInvalid));
            }
            let metadata = decode_user_metadata(&metadata_account.data)
                .map_err(|_| observed_verify_error(WriteErrorCode::UserMetadataInvalid))?;
            if metadata.owner != request.wallet.as_str() {
                return Err(observed_verify_error(WriteErrorCode::UserMetadataInvalid));
            }
        }
        explore_reserve_roles(
            &mut collector,
            request,
            &target_text,
            &target_decoded,
            true,
            &mut slot,
        )?;
    }

    let page_slots = vec![scan_slot; scan_pages as usize];
    let members = scanned
        .iter()
        .map(|account| account.address.clone())
        .collect();
    let scan = ScanEvidence::new(
        AccountId::new(KLEND_PROGRAM_ID),
        scan_slot,
        page_slots,
        members,
        Vec::new(),
        true,
        true,
    )
    .map_err(|_| snapshot_incomplete())?;
    let exploration_high_slot = if collector.high_slot > 0 {
        Some(Slot(collector.high_slot))
    } else {
        None
    };
    let demand = AccountDemand::new(request.caller_floor, collector.demand)
        .map_err(|_| snapshot_incomplete())?;
    PositionBatchInput::new(scan, exploration_high_slot, request.caller_floor, demand)
        .map_err(|_| snapshot_incomplete())
}

fn add_reserve_dependency_addresses(
    derived: &mut BTreeSet<String>,
    reserve_address: &str,
    reserve: &DecodedReserve,
    wallet: &WalletAddress,
    is_target: bool,
) -> Result<(), PositionError> {
    derived.insert(reserve_address.to_string());
    let token_program = validated_token_program(reserve).map_err(observed_verify_error)?;
    derived.insert(token_program.to_string());
    derived.insert(reserve.mint.clone());
    derived.insert(reserve.supply_vault.clone());
    derived.insert(reserve.fee_vault.clone());
    if let Some(collateral_mint) = reserve.collateral_mint.as_deref() {
        derived.insert(collateral_mint.to_string());
    }
    if let Some(collateral_supply) = reserve.collateral_supply_vault.as_deref() {
        derived.insert(collateral_supply.to_string());
    }
    match reserve_scope_config(reserve).map_err(map_scope_config_error)? {
        None => {
            let pyth = reserve
                .pyth_oracle
                .as_deref()
                .ok_or(PositionError::PriceInvalid)?;
            derived.insert(pyth.to_string());
        }
        Some(config) => {
            derived.insert(config.feed);
        }
    }
    if is_target {
        let token_key =
            parse_pubkey_text(&token_program.to_string()).map_err(observed_verify_error)?;
        let mint_key = parse_pubkey_text(&reserve.mint).map_err(observed_verify_error)?;
        let user_ata = derive_user_ata(wallet, &token_key, &mint_key)?;
        derived.insert(user_ata.to_string());
    }
    Ok(())
}

fn selection_dependency_addresses(
    selection: &ObservedSelection,
    wallet: &WalletAddress,
    target_reserve: &AccountId,
    target_requires_referrer_state: bool,
    action_side: Option<FarmSide>,
) -> Result<BTreeSet<String>, PositionError> {
    let mut derived = BTreeSet::new();
    derived.insert(SYSVAR_CLOCK_ADDRESS.to_string());
    let program_id = parse_pubkey_text(KLEND_PROGRAM_ID).map_err(observed_verify_error)?;
    match selection {
        ObservedSelection::Existing(observed) => {
            let position = &observed.position;
            derived.insert(position.market_address.as_str().to_string());
            derived.insert(position.obligation_address.as_str().to_string());
            for entry in position.reserves() {
                add_reserve_dependency_addresses(
                    &mut derived,
                    &entry.address,
                    &entry.reserve,
                    wallet,
                    entry.address == target_reserve.as_str(),
                )?;
            }
            if let Some(referrer) =
                super::obligation_referrer(&position.obligation).map_err(observed_verify_error)?
            {
                let mut required = BTreeSet::new();
                for borrow in &position.obligation.borrows {
                    required.insert(borrow.reserve.clone());
                }
                if target_requires_referrer_state {
                    required.insert(target_reserve.as_str().to_string());
                }
                for reserved in required {
                    let reserve_key =
                        parse_pubkey_text(&reserved).map_err(observed_verify_error)?;
                    let state = derive_referrer_token_state(&program_id, &referrer, &reserve_key)
                        .map_err(observed_verify_error)?;
                    derived.insert(account_of(&state).as_str().to_string());
                }
            }
            let extension = plan_extension(
                position.obligation.stale,
                &position.obligation_address,
                target_reserve,
                position.reserves(),
                true,
                action_side,
            )?;
            for address in extension.dependency_addresses(wallet)? {
                derived.insert(address.as_str().to_string());
            }
        }
        ObservedSelection::CreateNew(created) => {
            derived.insert(created.market_address.as_str().to_string());
            derived.insert(created.obligation_address.as_str().to_string());
            derived.insert(created.user_metadata_address.as_str().to_string());
            add_reserve_dependency_addresses(
                &mut derived,
                created.target_reserve_address.as_str(),
                &created.target_reserve,
                wallet,
                true,
            )?;
        }
    }
    Ok(derived)
}

enum BatchRoundAttempt {
    Done(PositionSnapshot),
    Retry,
    Failed(PositionFailure),
}

fn read_batch_round(
    source: &mut dyn KlendAccountSource,
    batch_source: &mut dyn KlendBatchSource,
    request: &ObservedSnapshotReadRequest,
    action_side: Option<FarmSide>,
) -> BatchRoundAttempt {
    let (scan_slot, scan_pages, scanned) = match scan_observed_obligations(source, request) {
        Ok(value) => value,
        Err(_) => return BatchRoundAttempt::Retry,
    };
    let selected = match selected_address(request, &scanned) {
        Ok(value) => value,
        Err(error) => return BatchRoundAttempt::Failed(PositionFailure::new(error)),
    };
    let batch_input = match explore_batch_input(
        source,
        request,
        scan_slot,
        scan_pages,
        &scanned,
        selected.as_ref(),
        action_side,
    ) {
        Ok(input) => input,
        Err(error) => return BatchRoundAttempt::Failed(PositionFailure::new(error)),
    };
    let batch = match batch_source.read_batch(batch_input.clone()) {
        PositionTaskResult::Completed(batch) => batch,
        PositionTaskResult::Failed(failure) => return BatchRoundAttempt::Failed(failure),
    };
    if batch.demand() != batch_input.demand()
        || batch.scan_slot() != scan_slot
        || batch.exploration_high_slot() != batch_input.exploration_high_slot()
        || batch.min_context_slot() != batch_input.min_context_slot()
        || batch.slot() < batch_input.min_context_slot()
    {
        return BatchRoundAttempt::Retry;
    }
    let batch_slot = batch.slot();
    let chain = match PositionChainContext::new(
        Network::MainnetBeta,
        request.genesis_hash.clone(),
        batch_slot,
        None,
        None,
        request.observed_at.clone(),
    ) {
        Ok(chain) => chain,
        Err(_) => {
            return BatchRoundAttempt::Failed(PositionFailure::new(
                PositionError::SnapshotIncomplete,
            ));
        }
    };
    let snapshot = match PositionSnapshot::with_observed(
        request.scope.clone(),
        chain,
        batch_input.scan().clone(),
        batch,
        request.wallet.clone(),
        request.market.clone(),
        selected.clone(),
        request.target_reserve.clone(),
    ) {
        Ok(snapshot) => snapshot,
        Err(_) => return BatchRoundAttempt::Retry,
    };
    match clock_from_batch(&snapshot) {
        Ok(Some(_)) => {}
        Ok(None) | Err(_) => {
            return BatchRoundAttempt::Failed(PositionFailure::new(
                PositionError::SnapshotIncomplete,
            ));
        }
    }
    if validate_observed_snapshot(&snapshot).is_err() {
        return BatchRoundAttempt::Retry;
    }
    let selection = match verify_observed_selection_with_side(
        &ObservedSelectionRequest {
            snapshot: &snapshot,
            wallet: &request.wallet,
            market: &request.market,
            requested_obligation: request.requested_obligation.as_ref(),
            target_reserve: &request.target_reserve,
            target_requires_referrer_state: request.target_requires_referrer_state,
            allow_create_new: request.allow_create_new,
        },
        action_side,
    ) {
        Ok(selection) => selection,
        Err(PositionError::SnapshotIncomplete) => return BatchRoundAttempt::Retry,
        Err(error) => return BatchRoundAttempt::Failed(PositionFailure::new(error)),
    };
    let derived = match selection_dependency_addresses(
        &selection,
        &request.wallet,
        &request.target_reserve,
        request.target_requires_referrer_state,
        action_side,
    ) {
        Ok(derived) => derived,
        Err(error) => return BatchRoundAttempt::Failed(PositionFailure::new(error)),
    };
    let demanded: BTreeSet<String> = snapshot
        .batch()
        .demand()
        .addresses()
        .iter()
        .map(|address| address.as_str().to_string())
        .collect();
    if derived != demanded {
        return BatchRoundAttempt::Retry;
    }
    let review_slot = if request.requested_obligation.is_none() {
        let (t_slot, _, rescanned) = match scan_observed_obligations(source, request) {
            Ok(value) => value,
            Err(_) => return BatchRoundAttempt::Retry,
        };
        if t_slot.0 < batch_slot.0
            || t_slot.0.saturating_sub(scan_slot.0) > MAX_OBSERVATION_SPAN_SLOTS
        {
            return BatchRoundAttempt::Retry;
        }
        let rescan_selected = match selected_address(request, &rescanned) {
            Ok(value) => value,
            Err(_) => return BatchRoundAttempt::Retry,
        };
        if rescan_selected != selected {
            return BatchRoundAttempt::Retry;
        }
        Some(t_slot)
    } else {
        None
    };
    let final_snapshot = if let Some(t_slot) = review_slot {
        match PositionSnapshot::with_observed_review(
            snapshot.scope().clone(),
            snapshot.chain().clone(),
            snapshot.scan().clone(),
            snapshot.batch().clone(),
            snapshot.wallet().clone(),
            snapshot.market().clone(),
            snapshot.obligation().cloned(),
            snapshot.target_reserve().clone(),
            Some(t_slot),
        ) {
            Ok(snapshot) => snapshot,
            Err(_) => return BatchRoundAttempt::Retry,
        }
    } else {
        snapshot
    };
    BatchRoundAttempt::Done(final_snapshot)
}

/// Read one complete position snapshot through the injected exploration source
/// and the injected single final-batch port. Dependencies are derived from the
/// selected role closure; values always come only from the final batch B and
/// its same-batch Clock. Dependency drift, selection drift or an out-of-window
/// observation restarts the whole round once; no selection or creation change
/// is adopted from the retry.
pub(crate) fn read_observed_snapshot_batch(
    source: &mut dyn KlendAccountSource,
    batch_source: &mut dyn KlendBatchSource,
    input: &PositionReadInput,
    genesis_hash: AccountId,
    observed_at: Timestamp,
) -> PositionTaskResult<PositionSnapshot> {
    let request = input.request();
    let wallet = match request.wallet() {
        Some(wallet) => wallet.clone(),
        None => {
            return PositionTaskResult::Failed(PositionFailure::new(
                PositionError::UnsupportedConfiguration,
            ));
        }
    };
    let old_request = ObservedSnapshotReadRequest {
        scope: request.scope().clone(),
        genesis_hash,
        wallet,
        market: request.market().clone(),
        requested_obligation: request.obligation().cloned(),
        target_reserve: request.reserve().clone(),
        allow_create_new: matches!(request.action(), PositionAction::Deposit(_)),
        target_requires_referrer_state: matches!(request.action(), PositionAction::Borrow(_)),
        caller_floor: input.caller_floor(),
        block_time: None,
        observed_at,
    };
    let action_side = Some(FarmSide::for_action(request.action()));
    for _ in 0..2 {
        match read_batch_round(source, batch_source, &old_request, action_side) {
            BatchRoundAttempt::Done(snapshot) => {
                return PositionTaskResult::Completed(snapshot);
            }
            BatchRoundAttempt::Retry => {}
            BatchRoundAttempt::Failed(failure) => {
                return PositionTaskResult::Failed(failure);
            }
        }
    }
    PositionTaskResult::Failed(PositionFailure::new(PositionError::SnapshotIncomplete))
}
