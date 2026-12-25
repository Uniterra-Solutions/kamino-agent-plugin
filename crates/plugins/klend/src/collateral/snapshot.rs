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

use kamino_agent_data::shapes::{AccountId, ChainAccount, Slot, WalletAddress};
use kamino_agent_data::write::{AccountMetaPlan, WriteErrorCode};
use solana_pubkey::Pubkey;

use super::super::layout::{
    DecodeError, MARKET_DISCRIMINATOR, RESERVE_DISCRIMINATOR, decode_market, decode_obligation,
    decode_reserve,
};
use super::super::rpc::KlendAccountSource;
use super::position_risk::{ChainClock, PositionReserve};
use super::{
    Lookup, account_of, derive_referrer_token_state, lookup_account, meta, parse_pubkey,
    parse_pubkey_text, validate_reserve_pdas, validated_token_program, wallet_pubkey,
};

/// Anchor discriminator for `account:ReferrerTokenState` (`sha256("account:ReferrerTokenState")[..8]`).
pub(crate) const REFERRER_TOKEN_STATE_DISCRIMINATOR: [u8; 8] = [39, 15, 208, 77, 32, 195, 105, 56];
/// On-chain `ReferrerTokenState` account bytes: 8-byte discriminator + 352-byte zero-copy struct.
pub(crate) const REFERRER_TOKEN_STATE_DATA_LEN: usize = 360;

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
    mut load: F,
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
    if obligation.stale {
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
        if decoded.stale {
            return Err(WriteErrorCode::ReserveStale);
        }
        if decoded.market_price_sf == 0 {
            return Err(WriteErrorCode::SimulationFailed);
        }
        if decoded.farm_collateral.is_some() {
            return Err(WriteErrorCode::CollateralStakedInFarm);
        }
        if decoded.farm_debt.is_some() {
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
