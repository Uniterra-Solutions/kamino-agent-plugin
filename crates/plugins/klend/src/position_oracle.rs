//! Private KLend Scope oracle demand, fact validation and quote conversion.
//!
//! K retains its own private `(reserve, spot/twap) -> (feed, index)` mapping,
//! constructs one complete Scope decode demand from the same batch B, verifies
//! every returned fact against B's raw account bytes and maps each reserve to
//! its spot and TWAP observations. Missing, forged, cross-batch, duplicate or
//! extra facts are rejected before any price is consumed.

use std::collections::{BTreeMap, BTreeSet};

use uniclaviger_data::oracle::{
    OracleDecodeAnswer, OracleDecodeFailureReason, OracleDecodeInput, OracleFacts, OracleFeedView,
    OraclePlanEvidence, OraclePriceFact, OraclePriceIndex, PriceDemand, SCOPE_ORACLE_OWNER,
    SCOPE_PRICE_ENTRY_BYTES, SCOPE_PRICES_ACCOUNT_BYTES, SCOPE_PRICES_DISCRIMINATOR,
    SCOPE_PRICES_HEADER_BYTES,
};
use uniclaviger_data::position::{
    PositionAction, PositionError, PositionPlanUsage, PositionRequest, PositionSnapshot,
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
    let mut feeds: BTreeMap<String, BTreeSet<u16>> = BTreeMap::new();
    for role in &scope_roles {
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
    let input = OracleDecodeInput::new(snapshot.chain().network(), snapshot.batch().slot(), views)
        .map_err(|_| PositionError::UnsupportedConfiguration)?;
    Ok(PriceDemand::DecodeScopePrices(input))
}

fn read_u64_le(data: &[u8], offset: usize) -> Option<u64> {
    let raw: [u8; 8] = data.get(offset..offset + 8)?.try_into().ok()?;
    Some(u64::from_le_bytes(raw))
}

fn verify_fact_against_batch(
    snapshot: &PositionSnapshot,
    fact: &OraclePriceFact,
) -> Result<(), PositionError> {
    if fact.value() == 0
        || fact.unix_timestamp() == 0
        || fact.last_updated_slot().get() > snapshot.batch().slot().get()
        || fact.batch_slot() != snapshot.batch().slot()
        || fact.usage() != PositionPlanUsage::SimulationOnly
    {
        return Err(price_invalid());
    }
    let feed_address = fact.feed().clone();
    let entry = snapshot
        .batch()
        .entry(&feed_address)
        .ok_or_else(price_invalid)?;
    let account = entry.account().ok_or_else(price_invalid)?;
    if account.address() != &feed_address
        || account.owner().as_str() != SCOPE_ORACLE_OWNER
        || account.executable()
        || account.data().len() != SCOPE_PRICES_ACCOUNT_BYTES
        || account.data()[..8] != SCOPE_PRICES_DISCRIMINATOR
    {
        return Err(price_invalid());
    }
    let offset =
        SCOPE_PRICES_HEADER_BYTES + SCOPE_PRICE_ENTRY_BYTES * usize::from(fact.index().get());
    let data = account.data();
    let value = read_u64_le(data, offset).ok_or_else(price_invalid)?;
    let exponent = read_u64_le(data, offset + 8).ok_or_else(price_invalid)?;
    let last_updated_slot = read_u64_le(data, offset + 16).ok_or_else(price_invalid)?;
    let unix_timestamp = read_u64_le(data, offset + 24).ok_or_else(price_invalid)?;
    if value != fact.value()
        || exponent != fact.exponent()
        || last_updated_slot != fact.last_updated_slot().get()
        || unix_timestamp != fact.unix_timestamp()
    {
        return Err(price_invalid());
    }
    Ok(())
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
    let mut actual = BTreeSet::new();
    let mut quotes = BTreeMap::new();
    for fact in facts.facts() {
        let key = (fact.feed().as_str().to_string(), fact.index().get());
        if !expected.contains(&key) || !actual.insert(key.clone()) {
            return Err(price_invalid());
        }
        verify_fact_against_batch(snapshot, fact)?;
        let quote = scope_quote(fact.value(), fact.exponent(), fact.unix_timestamp())
            .map_err(|_| price_invalid())?;
        quotes.insert(key, quote);
    }
    if actual != expected {
        return Err(price_invalid());
    }
    Ok(quotes)
}

/// Extension capability ceiling derived from the checked selection: any stale
/// obligation/reserve or Farm configuration admitted by the restricted path is
/// `SimulationOnly`, except the stale-only refresh of the single reviewed
/// market/reserve allowlist with no Farm configuration.
pub(crate) fn extension_usage_requirement(
    snapshot: &PositionSnapshot,
    selection: &ObservedSelection,
) -> PositionPlanUsage {
    match selection {
        ObservedSelection::Existing(observed) if observed.farm.extension_active => {
            if crate::position_scope_policy::verified_scope_execution_allowed(snapshot, selection) {
                PositionPlanUsage::ExecuteAllowed
            } else {
                PositionPlanUsage::SimulationOnly
            }
        }
        _ => PositionPlanUsage::ExecuteAllowed,
    }
}

/// Strictest (most restrictive) of two usage ceilings. Usage can only be
/// narrowed to `SimulationOnly`, never widened back to `ExecuteAllowed`.
pub(crate) fn strictest_usage(
    first: PositionPlanUsage,
    second: PositionPlanUsage,
) -> PositionPlanUsage {
    if matches!(first, PositionPlanUsage::SimulationOnly)
        || matches!(second, PositionPlanUsage::SimulationOnly)
    {
        PositionPlanUsage::SimulationOnly
    } else {
        PositionPlanUsage::ExecuteAllowed
    }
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
    let verified_execution =
        crate::position_scope_policy::verified_scope_execution_allowed(snapshot, selection);
    let extension_usage = extension_usage_requirement(snapshot, selection);
    let extension_required = matches!(extension_usage, PositionPlanUsage::SimulationOnly);
    if extension_required && !has_scope {
        return Err(PositionError::UnsupportedConfiguration);
    }
    let mut observations = selection_observations(selection);
    match evidence {
        OraclePlanEvidence::NoExternalDecode => {
            if has_scope || extension_required {
                return Err(PositionError::UnsupportedConfiguration);
            }
            Ok((
                observations,
                strictest_usage(PositionPlanUsage::ExecuteAllowed, extension_usage),
            ))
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
            let evidence_usage = if verified_execution {
                PositionPlanUsage::ExecuteAllowed
            } else {
                PositionPlanUsage::SimulationOnly
            };
            Ok((
                observations,
                strictest_usage(evidence_usage, extension_usage),
            ))
        }
    }
}
