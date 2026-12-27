//! Verified-market Scope execution allowlist.
//!
//! All Scope-derived pricing defaults to the `SimulationOnly` usage ceiling.
//! One explicitly reviewed Kamino market/reserve pair may instead reach the
//! existing confirmation-digest, TTL and signer flow when every binding trait
//! matches the reviewed public evidence:
//!
//! - the bound market and reserve are the single allowlisted pair;
//! - the position is an existing position containing only that reserve;
//! - the reserve is bound to the market and uses only the reviewed
//!   TWAP-disabled single-segment Scope spot shape (`max_twap_divergence_bps ==
//!   0`, spot chain `[13, 65535, 65535, 65535]`);
//! - no Pyth, Switchboard or Farm configuration is present;
//! - the final batch B carries the exact reviewed Scope feed account
//!   (owner, non-executable, 28,712 bytes, discriminator).
//!
//! Any other Scope market, reserve, feed, shape, mixed source, Farm state or
//! new-position path remains `SimulationOnly` or is rejected by the existing
//! task machines. This module is private domain policy owned by the KLend
//! plugin; it does not replace planning, risk, simulation or execution gates.

use kamino_agent_data::oracle::{
    SCOPE_ORACLE_OWNER, SCOPE_PRICES_ACCOUNT_BYTES, SCOPE_PRICES_DISCRIMINATOR,
};
use kamino_agent_data::position::PositionSnapshot;
use kamino_agent_data::shapes::AccountId;

use crate::collateral::snapshot::ObservedSelection;

/// The single reviewed KLend market and USDC reserve whose existing-position
/// Scope plans may carry `ExecuteAllowed`. Do not widen this table without new
/// reviewed public evidence and tests.
pub(crate) const VERIFIED_EXECUTION_MARKET: &str = "Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk";
pub(crate) const VERIFIED_EXECUTION_RESERVE: &str = "5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR";
pub(crate) const VERIFIED_EXECUTION_SCOPE_FEED: &str =
    "3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH";
pub(crate) const VERIFIED_EXECUTION_SPOT_INDEX: u16 = 13;

const VERIFIED_EXECUTION_SPOT_CHAIN: [u16; 4] =
    [VERIFIED_EXECUTION_SPOT_INDEX, u16::MAX, u16::MAX, u16::MAX];

/// True only when this selection and final batch B prove the reviewed
/// market/reserve/Scope-feed execution traits. Farm configuration is never
/// included; stale refresh of the reviewed obligation/reserve is allowed
/// because every stale-plan instruction and current-round price is still
/// re-validated by the existing planner, simulator and confirmation flow.
pub(crate) fn verified_scope_execution_allowed(
    snapshot: &PositionSnapshot,
    selection: &ObservedSelection,
) -> bool {
    let ObservedSelection::Existing(observed) = selection else {
        return false;
    };
    if observed.position.market_address.as_str() != VERIFIED_EXECUTION_MARKET
        || observed.position.target_reserve.as_str() != VERIFIED_EXECUTION_RESERVE
    {
        return false;
    }
    // The reviewed public vector has one existing reserve and one Scope role.
    // Keeping the single-reserve boundary prevents non-target Scope or Farm
    // reserves from riding on the allowlist.
    if observed.position.reserves.len() != 1 || observed.scope_roles.len() != 1 {
        return false;
    }
    let role = &observed.scope_roles[0];
    if role.reserve_address != VERIFIED_EXECUTION_RESERVE
        || role.feed != VERIFIED_EXECUTION_SCOPE_FEED
        || role.spot_index != VERIFIED_EXECUTION_SPOT_INDEX
        || role.twap_index.is_some()
    {
        return false;
    }
    let entry = &observed.position.reserves[0];
    if entry.address != VERIFIED_EXECUTION_RESERVE {
        return false;
    }
    let reserve = &entry.reserve;
    if reserve.lending_market != VERIFIED_EXECUTION_MARKET
        || reserve.scope_prices.as_deref() != Some(VERIFIED_EXECUTION_SCOPE_FEED)
        || reserve.scope_price_chain != VERIFIED_EXECUTION_SPOT_CHAIN
        || reserve.max_twap_divergence_bps != 0
        || reserve.pyth_oracle.is_some()
        || reserve.switchboard_price_oracle.is_some()
        || reserve.switchboard_twap_oracle.is_some()
    {
        return false;
    }
    // No Farm configuration or verified Farm account may be present. If the
    // restricted stale/Farm extension is active, it is therefore only the
    // reviewed obligation/reserve stale refresh path.
    if reserve.farm_collateral.is_some()
        || reserve.farm_debt.is_some()
        || observed.farm.target_farm_state.is_some()
        || observed.farm.target_user_state.is_some()
        || !observed.farm.non_target_farm_states.is_empty()
    {
        return false;
    }
    // Re-check the exact feed account traits from the same final batch B.
    let feed_address = AccountId::new(VERIFIED_EXECUTION_SCOPE_FEED);
    let Some(entry) = snapshot.batch().entry(&feed_address) else {
        return false;
    };
    let Some(account) = entry.account() else {
        return false;
    };
    account.address() == &feed_address
        && account.owner().as_str() == SCOPE_ORACLE_OWNER
        && !account.executable()
        && account.data().len() == SCOPE_PRICES_ACCOUNT_BYTES
        && account.data().get(..8) == Some(SCOPE_PRICES_DISCRIMINATOR.as_slice())
}
