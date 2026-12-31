//! Private KLend Scope oracle demand, fact validation and quote conversion.
//!
//! K retains its own private `(reserve, spot/twap) -> (feed, index)` mapping,
//! constructs one complete Scope decode demand from the same batch B, compares
//! every returned typed fact against the decoded evidence binding for the same
//! observed feed views and maps each reserve to its spot and TWAP observations.
//! Missing, forged, cross-batch, duplicate or extra facts are rejected before
//! any price is consumed; raw Scope account layout decoding stays in Scope.

use std::collections::{BTreeMap, BTreeSet};

use uniclaviger_data::oracle::{
    OracleDecodeAnswer, OracleDecodeFailureReason, OracleDecodeInput, OracleFacts, OracleFeedView,
    OraclePlanEvidence, OraclePriceIndex, PriceDemand,
};
use uniclaviger_data::position::{
    PositionAction, PositionError, PositionPlanUsage, PositionPlanningInput, PositionRequest,
    PositionSnapshot,
};
use uniclaviger_data::shapes::{AccountId, Network, WalletAddress};
use uniclaviger_data::write::WriteErrorCode;

use crate::collateral::position_risk::{
    OracleKind, OracleObservation, OracleQuote, ScopeRole, scope_quote,
};
use crate::collateral::snapshot::{
    ObservedSelection, ObservedSelectionRequest, verify_observed_selection_with_side,
};
use crate::layout::farm_layout::FarmSide;

fn snapshot_incomplete() -> PositionError {
    PositionError::SnapshotIncomplete
}

fn price_invalid() -> PositionError {
    PositionError::PriceInvalid
}

fn map_failure_reason(reason: OracleDecodeFailureReason) -> PositionError {
    match reason {
        OracleDecodeFailureReason::InvalidRequest => {
            PositionError::from_write(WriteErrorCode::ContractViolation)
        }
        OracleDecodeFailureReason::Incomplete => PositionError::SnapshotIncomplete,
        OracleDecodeFailureReason::UnsupportedFormat => PositionError::UnsupportedConfiguration,
        OracleDecodeFailureReason::WrongFeed
        | OracleDecodeFailureReason::MissingPrice
        | OracleDecodeFailureReason::InvalidData => PositionError::PriceInvalid,
    }
}

fn validate_request_snapshot_identity(
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
) -> Result<WalletAddress, PositionError> {
    let wallet = request
        .wallet()
        .cloned()
        .ok_or(PositionError::UnsupportedConfiguration)?;
    if request.scope() != snapshot.scope() || &wallet != snapshot.wallet() {
        return Err(snapshot_incomplete());
    }
    if request.market() != snapshot.market() {
        return Err(snapshot_incomplete());
    }
    if request.reserve() != snapshot.target_reserve() {
        return Err(snapshot_incomplete());
    }
    if let Some(obligation) = request.obligation()
        && snapshot.obligation() != Some(obligation)
    {
        return Err(snapshot_incomplete());
    }
    Ok(wallet)
}

/// Farm side is only offered to the extension branch when the final batch
/// demand actually carries the Farms extension role set. Older T29/T37 batches
/// predate that role set and must keep their original stale/Farm rejection
/// instead of being reinterpreted as incomplete extension evidence.
pub(crate) fn observed_action_side(
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
) -> Option<FarmSide> {
    let farms_program = crate::layout::farm_layout::farms_program_key().to_string();
    if snapshot
        .batch()
        .demand()
        .addresses()
        .iter()
        .any(|address| address.as_str() == farms_program.as_str())
    {
        Some(FarmSide::for_action(request.action()))
    } else {
        None
    }
}

fn selection_scope_roles(selection: &ObservedSelection) -> Vec<ScopeRole> {
    match selection {
        ObservedSelection::Existing(observed) => observed.scope_roles.clone(),
        ObservedSelection::CreateNew(created) => created.scope_roles.clone(),
    }
}

fn selection_observations(
    selection: &ObservedSelection,
) -> BTreeMap<String, Vec<OracleObservation>> {
    match selection {
        ObservedSelection::Existing(observed) => observed.observations.clone(),
        ObservedSelection::CreateNew(created) => created.observations.clone(),
    }
}

/// Evidence flags for the two extension capabilities admitted by the
/// restricted existing-position path: admitted stale refresh and Farm
/// configuration/state. The write-transaction AssessPlan operation converts
/// these facts into the usage ceiling; this owner only reports the evidence.
fn extension_evidence(selection: &ObservedSelection) -> (bool, bool) {
    match selection {
        ObservedSelection::Existing(observed) => {
            let stale = observed.position.obligation.stale
                || observed
                    .position
                    .reserves
                    .iter()
                    .any(|entry| entry.reserve.stale);
            let farm = observed.position.reserves.iter().any(|entry| {
                entry.reserve.farm_collateral.is_some() || entry.reserve.farm_debt.is_some()
            }) || observed.farm.target_farm_state.is_some()
                || observed.farm.target_user_state.is_some()
                || !observed.farm.non_target_farm_states.is_empty();
            (stale, farm)
        }
        ObservedSelection::CreateNew(_) => (false, false),
    }
}

/// Evidence and configuration facts for the write-transaction AssessPlan
/// admission policy. This struct carries no policy answer; the component owner
/// decides the exact allowlist, usage ceiling and input rejection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanAdmissionEvidence {
    pub source_evidence_present: bool,
    pub scope_decode_present: bool,
    pub source_usage: PositionPlanUsage,
    pub selection_existing: bool,
    pub position_reserve_count: usize,
    pub scope_role_count: usize,
    pub scope_role_reserve: Option<AccountId>,
    pub scope_role_feed: Option<AccountId>,
    pub scope_role_spot_index: Option<u16>,
    pub scope_role_twap_index: Option<u16>,
    pub position_reserve_address: Option<AccountId>,
    pub reserve_lending_market: Option<AccountId>,
    pub reserve_scope_prices: Option<AccountId>,
    pub reserve_scope_price_chain: Option<[u16; 4]>,
    pub reserve_max_twap_divergence_bps: Option<u64>,
    pub reserve_has_pyth_oracle: bool,
    pub reserve_has_switchboard_price_oracle: bool,
    pub reserve_has_switchboard_twap_oracle: bool,
    pub reserve_has_farm_collateral: bool,
    pub reserve_has_farm_debt: bool,
    pub farm_target_farm_state: bool,
    pub farm_target_user_state: bool,
    pub farm_non_target_state_count: usize,
    pub stale_refresh_active: bool,
    pub farm_active: bool,
    pub feed_account_address: Option<AccountId>,
    pub feed_account_owner: Option<AccountId>,
    pub feed_account_executable: Option<bool>,
    pub feed_account_data_len: Option<usize>,
    pub feed_account_discriminator: Option<[u8; 8]>,
}

/// Extract the admission evidence facts for one bound planning input. The
/// selection and observed snapshot are verified here; the policy decision is
/// left to the write-transaction owner.
pub(crate) fn describe_admission(
    input: &PositionPlanningInput,
) -> Result<PlanAdmissionEvidence, PositionError> {
    let request = input.request();
    let snapshot = input.snapshot();
    let wallet = validate_request_snapshot_identity(request, snapshot)?;
    let target_requires_referrer_state = matches!(request.action(), PositionAction::Borrow(_));
    let allow_create_new = matches!(request.action(), PositionAction::Deposit(_));
    let selection = verify_observed_selection_with_side(
        &ObservedSelectionRequest {
            snapshot,
            wallet: &wallet,
            market: request.market(),
            requested_obligation: request.obligation(),
            target_reserve: request.reserve(),
            target_requires_referrer_state,
            allow_create_new,
        },
        observed_action_side(request, snapshot),
    )?;
    let scope_roles = selection_scope_roles(&selection);
    let role = scope_roles.first();
    let (selection_existing, position_reserve_count, position_reserve_address, reserve) =
        match &selection {
            ObservedSelection::Existing(observed) => {
                let entry = observed.position.reserves.first();
                (
                    true,
                    observed.position.reserves.len(),
                    entry.map(|entry| AccountId::new(entry.address.clone())),
                    entry.map(|entry| &entry.reserve),
                )
            }
            ObservedSelection::CreateNew(created) => (
                false,
                1,
                Some(created.target_reserve_address.clone()),
                Some(&created.target_reserve),
            ),
        };
    let feed_account = role
        .and_then(|role| AccountId::new(role.feed.clone()).into())
        .and_then(|address: AccountId| {
            snapshot
                .batch()
                .entry(&address)
                .cloned()
                .map(|entry| (address, entry))
        })
        .and_then(|(address, entry)| {
            entry.account().map(|account| {
                let mut discriminator = [0u8; 8];
                if let Some(prefix) = account.data().get(..8) {
                    discriminator.copy_from_slice(prefix);
                }
                (
                    Some(address),
                    Some(account.owner().clone()),
                    Some(account.executable()),
                    Some(account.data().len()),
                    Some(discriminator),
                )
            })
        });
    let (
        feed_account_address,
        feed_account_owner,
        feed_account_executable,
        feed_account_data_len,
        feed_account_discriminator,
    ) = match feed_account {
        Some((address, owner, executable, len, discriminator)) => {
            (address, owner, executable, len, discriminator)
        }
        None => (None, None, None, None, None),
    };
    let (stale_refresh_active, farm_active) = extension_evidence(&selection);
    let (farm_target_farm_state, farm_target_user_state, farm_non_target_state_count) =
        match &selection {
            ObservedSelection::Existing(observed) => (
                observed.farm.target_farm_state.is_some(),
                observed.farm.target_user_state.is_some(),
                observed.farm.non_target_farm_states.len(),
            ),
            ObservedSelection::CreateNew(_) => (false, false, 0),
        };
    let source_usage = match input.oracle() {
        OraclePlanEvidence::NoExternalDecode => PositionPlanUsage::ExecuteAllowed,
        OraclePlanEvidence::DecodeScopePrices(_) => PositionPlanUsage::SimulationOnly,
    };
    Ok(PlanAdmissionEvidence {
        source_evidence_present: true,
        scope_decode_present: !matches!(input.oracle(), OraclePlanEvidence::NoExternalDecode),
        source_usage,
        selection_existing,
        position_reserve_count,
        scope_role_count: scope_roles.len(),
        scope_role_reserve: role
            .and_then(|role| AccountId::new(role.reserve_address.clone()).into()),
        scope_role_feed: role.and_then(|role| AccountId::new(role.feed.clone()).into()),
        scope_role_spot_index: role.map(|role| role.spot_index),
        scope_role_twap_index: role.and_then(|role| role.twap_index),
        position_reserve_address,
        reserve_lending_market: reserve
            .and_then(|reserve| AccountId::new(reserve.lending_market.clone()).into()),
        reserve_scope_prices: reserve
            .and_then(|reserve| reserve.scope_prices.as_deref())
            .and_then(|text| AccountId::new(text.to_string()).into()),
        reserve_scope_price_chain: reserve.map(|reserve| reserve.scope_price_chain),
        reserve_max_twap_divergence_bps: reserve.map(|reserve| reserve.max_twap_divergence_bps),
        reserve_has_pyth_oracle: reserve.is_some_and(|reserve| reserve.pyth_oracle.is_some()),
        reserve_has_switchboard_price_oracle: reserve
            .is_some_and(|reserve| reserve.switchboard_price_oracle.is_some()),
        reserve_has_switchboard_twap_oracle: reserve
            .is_some_and(|reserve| reserve.switchboard_twap_oracle.is_some()),
        reserve_has_farm_collateral: reserve
            .is_some_and(|reserve| reserve.farm_collateral.is_some()),
        reserve_has_farm_debt: reserve.is_some_and(|reserve| reserve.farm_debt.is_some()),
        farm_target_farm_state,
        farm_target_user_state,
        farm_non_target_state_count,
        stale_refresh_active,
        farm_active,
        feed_account_address,
        feed_account_owner,
        feed_account_executable,
        feed_account_data_len,
        feed_account_discriminator,
    })
}

/// Describe the price demand for one bound request and B snapshot inside the
/// KLend DescribePrices operation. Pyth-only snapshots return
/// `NoExternalDecode`; any single-segment Scope role builds one complete
/// decode input for batch B over unique feed views and the union of requested
/// spot/TWAP indices.
pub(crate) fn describe_prices(
    request: &PositionRequest,
    snapshot: &PositionSnapshot,
) -> Result<PriceDemand, PositionError> {
    let wallet = validate_request_snapshot_identity(request, snapshot)?;
    let target_requires_referrer_state = matches!(request.action(), PositionAction::Borrow(_));
    let allow_create_new = matches!(request.action(), PositionAction::Deposit(_));
    let selection = verify_observed_selection_with_side(
        &ObservedSelectionRequest {
            snapshot,
            wallet: &wallet,
            market: request.market(),
            requested_obligation: request.obligation(),
            target_reserve: request.reserve(),
            target_requires_referrer_state,
            allow_create_new,
        },
        observed_action_side(request, snapshot),
    )?;
    let scope_roles = selection_scope_roles(&selection);
    if scope_roles.is_empty() {
        return Ok(PriceDemand::NoExternalDecode);
    }
    let input = scope_decode_input(snapshot, &scope_roles)?;
    Ok(PriceDemand::DecodeScopePrices(input))
}

/// Assemble the one checked Scope decode input for the selected reserve roles
/// from the same final batch B. This only packages observed feed views and
/// requested indices; all raw Scope layout interpretation stays in Scope.
fn scope_decode_input(
    snapshot: &PositionSnapshot,
    scope_roles: &[ScopeRole],
) -> Result<OracleDecodeInput, PositionError> {
    let mut feeds: BTreeMap<String, BTreeSet<u16>> = BTreeMap::new();
    for role in scope_roles {
        let indices = feeds.entry(role.feed.clone()).or_default();
        indices.insert(role.spot_index);
        if let Some(twap_index) = role.twap_index {
            indices.insert(twap_index);
        }
    }
    let mut views = Vec::with_capacity(feeds.len());
    for (feed, indices) in feeds {
        let feed_address = AccountId::new(feed);
        if WalletAddress::parse(feed_address.as_str()).is_err() {
            return Err(PositionError::UnsupportedConfiguration);
        }
        let entry = snapshot
            .batch()
            .entry(&feed_address)
            .ok_or_else(snapshot_incomplete)?;
        let account = entry.account().ok_or_else(snapshot_incomplete)?;
        if account.address() != &feed_address {
            return Err(snapshot_incomplete());
        }
        let mut price_indices = Vec::with_capacity(indices.len());
        for index in indices {
            price_indices.push(
                OraclePriceIndex::new(index)
                    .map_err(|_| PositionError::UnsupportedConfiguration)?,
            );
        }
        let view = OracleFeedView::new(
            feed_address.clone(),
            account.address().clone(),
            account.owner().clone(),
            account.executable(),
            account.data().to_vec(),
            price_indices,
        )
        .map_err(|_| snapshot_incomplete())?;
        views.push(view);
    }
    OracleDecodeInput::new(snapshot.chain().network(), snapshot.batch().slot(), views)
        .map_err(|_| PositionError::UnsupportedConfiguration)
}

fn validate_decoded_facts(
    snapshot: &PositionSnapshot,
    scope_roles: &[ScopeRole],
    facts: &OracleFacts,
) -> Result<BTreeMap<(String, u16), OracleQuote>, PositionError> {
    if facts.network() != Network::MainnetBeta
        || facts.batch_slot() != snapshot.batch().slot()
        || facts.usage() != PositionPlanUsage::SimulationOnly
    {
        return Err(price_invalid());
    }
    let mut expected = BTreeSet::new();
    let mut reserve_roles = BTreeSet::new();
    for role in scope_roles {
        if !reserve_roles.insert(role.reserve_address.clone()) {
            return Err(PositionError::UnsupportedConfiguration);
        }
        expected.insert((role.feed.clone(), role.spot_index));
        if let Some(twap_index) = role.twap_index {
            expected.insert((role.feed.clone(), twap_index));
        }
    }
    if facts.facts().len() != expected.len() {
        return Err(price_invalid());
    }
    let decode_input = scope_decode_input(snapshot, scope_roles).map_err(|_| price_invalid())?;
    if !facts.decoder_evidence_matches(&decode_input) {
        return Err(price_invalid());
    }
    let mut actual = BTreeSet::new();
    let mut quotes = BTreeMap::new();
    for fact in facts.facts() {
        let key = (fact.feed().as_str().to_string(), fact.index().get());
        if !expected.contains(&key) || !actual.insert(key.clone()) {
            return Err(price_invalid());
        }
        let quote = scope_quote(fact.value(), fact.exponent(), fact.unix_timestamp())
            .map_err(|_| price_invalid())?;
        quotes.insert(key, quote);
    }
    if actual != expected {
        return Err(price_invalid());
    }
    Ok(quotes)
}

/// Resolve the oracle evidence supplied to planning into the complete
/// per-reserve observation map and the strict per-round usage ceiling.
pub(crate) fn resolve_oracle_evidence(
    snapshot: &PositionSnapshot,
    selection: &ObservedSelection,
    evidence: &OraclePlanEvidence,
) -> Result<(BTreeMap<String, Vec<OracleObservation>>, PositionPlanUsage), PositionError> {
    let scope_roles = selection_scope_roles(selection);
    let has_scope = !scope_roles.is_empty();
    let (stale_refresh_active, farm_active) = extension_evidence(selection);
    let extension_active = stale_refresh_active || farm_active;
    let mut observations = selection_observations(selection);
    match evidence {
        OraclePlanEvidence::NoExternalDecode => {
            if has_scope || extension_active {
                return Err(PositionError::UnsupportedConfiguration);
            }
            Ok((observations, PositionPlanUsage::ExecuteAllowed))
        }
        OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Failed(failure)) => {
            if !has_scope {
                return Err(PositionError::UnsupportedConfiguration);
            }
            Err(map_failure_reason(failure.reason()))
        }
        OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(facts)) => {
            if !has_scope {
                return Err(price_invalid());
            }
            let quotes = validate_decoded_facts(snapshot, &scope_roles, facts)?;
            for role in &scope_roles {
                let spot = quotes
                    .get(&(role.feed.clone(), role.spot_index))
                    .cloned()
                    .ok_or_else(price_invalid)?;
                let twap = match role.twap_index {
                    Some(twap_index) => Some(
                        quotes
                            .get(&(role.feed.clone(), twap_index))
                            .cloned()
                            .ok_or_else(price_invalid)?,
                    ),
                    None => None,
                };
                if observations.contains_key(&role.reserve_address) {
                    return Err(price_invalid());
                }
                observations.insert(
                    role.reserve_address.clone(),
                    vec![OracleObservation {
                        kind: OracleKind::Scope,
                        address: role.feed.clone(),
                        twap_address: None,
                        price: spot,
                        twap,
                        full_verification: true,
                    }],
                );
            }
            Ok((observations, PositionPlanUsage::SimulationOnly))
        }
    }
}
