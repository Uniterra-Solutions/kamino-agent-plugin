//! Host-private I/O helpers for the v2 position session.
//!
//! Wallet resolution reads the single local binding task, and the snapshot
//! adapter turns one complete, single-endpoint position read outcome into a
//! structurally valid raw [`PositionSnapshot`]. All protocol validation stays
//! with the injected planner; this module never decodes KLend data, reads
//! secrets, or opens a second endpoint.

use std::collections::BTreeSet;

use kamino_agent_data::contracts::ProcessResult;
use kamino_agent_data::position::{
    PositionAccountSnapshot, PositionChainContext, PositionCompletenessEvidence, PositionError,
    PositionRequest, PositionSnapshot,
};
use kamino_agent_data::shapes::{AccountId, Network, Timestamp, WalletAddress};
use kamino_agent_plugin_rpc::PositionReadResultClass;
use kamino_agent_plugin_store::StoreReadTask;

use super::KLEND_PROGRAM_ID;
use super::rpc::HostPositionTransports;

const MAINNET_GENESIS_HASH: &str = "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d";

/// Resolve the request wallet without writing the binding: an explicit wallet
/// wins, otherwise the current scope binding is read once. The returned flag
/// tells the Host whether the binding read task was used.
pub(super) fn resolve_wallet(
    store: &kamino_agent_plugin_store::LocalStore,
    request: &PositionRequest,
) -> Result<(WalletAddress, bool), PositionError> {
    if let Some(wallet) = PositionRequest::wallet(request) {
        return Ok((wallet.clone(), false));
    }
    let scope = request.scope().clone();
    match StoreReadTask::new(store).run(&scope).result {
        ProcessResult::Completed(binding) => {
            let wallet = kamino_agent_data::shapes::Binding::wallet(&binding)
                .cloned()
                .ok_or(PositionError::UnsupportedConfiguration)?;
            Ok((wallet, true))
        }
        ProcessResult::Refused(_) | ProcessResult::Unavailable(_) | ProcessResult::Failed(_) => {
            Err(PositionError::UnsupportedConfiguration)
        }
    }
}

/// Rebuild the request with a concrete wallet after resolution. The Host only
/// changes the wallet field; every other bound request value is preserved.
pub(super) fn with_wallet(
    request: &PositionRequest,
    wallet: WalletAddress,
) -> Result<PositionRequest, PositionError> {
    PositionRequest::new(
        request.scope().clone(),
        Some(wallet),
        request.market().clone(),
        request.obligation().cloned(),
        request.reserve().clone(),
        request.action(),
        request.mode(),
    )
    .map_err(|_| PositionError::UnsupportedConfiguration)
}

/// Run the complete position read through the one injected read transport and
/// build a raw snapshot. Any failure or missing requested account rejects the
/// snapshot; nothing is defaulted or partially accepted.
pub(super) fn read_snapshot(
    transports: &HostPositionTransports,
    request: &PositionRequest,
    wallet: &WalletAddress,
    observed_at: Timestamp,
) -> Result<PositionSnapshot, PositionError> {
    let mut batch_addresses: Vec<AccountId> = Vec::new();
    for address in [
        request.market(),
        request.reserve(),
        request.obligation().unwrap_or(request.market()),
    ] {
        if !batch_addresses.iter().any(|seen| seen == address) {
            batch_addresses.push(address.clone());
        }
    }
    let reader = transports.reader();
    let read_request = reader
        .request(
            wallet.clone(),
            request.market().clone(),
            batch_addresses,
            None,
        )
        .map_err(|_| PositionError::SnapshotIncomplete)?;
    let outcome = reader.read(&read_request);
    if outcome.result_class != PositionReadResultClass::Complete || outcome.error.is_some() {
        return Err(map_read_error(&outcome));
    }
    let slot = outcome
        .context_slot
        .ok_or(PositionError::SnapshotIncomplete)?;
    let genesis = outcome
        .genesis_hash
        .clone()
        .ok_or(PositionError::SnapshotIncomplete)?;
    if genesis.as_str() != MAINNET_GENESIS_HASH {
        return Err(PositionError::UnsupportedConfiguration);
    }

    let mut accounts: Vec<PositionAccountSnapshot> = Vec::new();
    let mut seen: BTreeSet<AccountId> = BTreeSet::new();
    for account in &outcome.scanned_accounts {
        push_account(&mut accounts, &mut seen, account)?;
    }
    for entry in &outcome.batch_accounts {
        let account = entry
            .account
            .as_ref()
            .ok_or(PositionError::SnapshotIncomplete)?;
        if account.address != entry.address {
            return Err(PositionError::SnapshotIncomplete);
        }
        push_account(&mut accounts, &mut seen, account)?;
    }
    if !seen.contains(request.reserve()) {
        return Err(PositionError::SnapshotIncomplete);
    }
    if let Some(obligation) = request.obligation() {
        if !seen.contains(obligation) {
            return Err(PositionError::SnapshotIncomplete);
        }
    }
    if outcome.scan_pages == 0 || accounts.is_empty() {
        return Err(PositionError::SnapshotIncomplete);
    }
    let accounts_read =
        u32::try_from(accounts.len()).map_err(|_| PositionError::SnapshotIncomplete)?;
    let chain =
        PositionChainContext::new(Network::MainnetBeta, genesis, slot, None, None, observed_at)
            .map_err(|_| PositionError::SnapshotIncomplete)?;
    let evidence = PositionCompletenessEvidence::new(
        AccountId::new(KLEND_PROGRAM_ID),
        slot,
        1,
        accounts_read,
        true,
        true,
    )
    .map_err(|_| PositionError::SnapshotIncomplete)?;
    PositionSnapshot::new(
        request.scope().clone(),
        chain,
        evidence,
        wallet.clone(),
        request.market().clone(),
        request.obligation().cloned(),
        request.reserve().clone(),
        accounts,
    )
    .map_err(|_| PositionError::SnapshotIncomplete)
}

fn push_account(
    accounts: &mut Vec<PositionAccountSnapshot>,
    seen: &mut BTreeSet<AccountId>,
    account: &kamino_agent_plugin_rpc::PositionReadAccount,
) -> Result<(), PositionError> {
    let snapshot = PositionAccountSnapshot::new(
        account.address.clone(),
        account.owner.clone(),
        account.lamports,
        account.data.clone(),
    )
    .map_err(|_| PositionError::SnapshotIncomplete)?;
    if seen.insert(account.address.clone()) {
        accounts.push(snapshot);
        return Ok(());
    }
    let existing = accounts
        .iter()
        .find(|entry| entry.address() == &account.address)
        .ok_or(PositionError::SnapshotIncomplete)?;
    if existing.owner() != snapshot.owner()
        || existing.lamports() != snapshot.lamports()
        || existing.data() != snapshot.data()
    {
        return Err(PositionError::SnapshotIncomplete);
    }
    Ok(())
}

fn map_read_error(outcome: &kamino_agent_plugin_rpc::PositionReadOutcome) -> PositionError {
    use kamino_agent_plugin_rpc::PositionReadError;
    match outcome.error {
        Some(PositionReadError::InvalidRpcUrl) => PositionError::InvalidRpcUrl,
        Some(
            PositionReadError::UnsupportedNetwork
            | PositionReadError::NetworkMismatch
            | PositionReadError::UnsupportedMethod,
        ) => PositionError::UnsupportedConfiguration,
        Some(PositionReadError::AccountMismatch | PositionReadError::DuplicateAccount) => {
            PositionError::SnapshotIncomplete
        }
        _ => PositionError::SnapshotIncomplete,
    }
}

/// Confirms both transports share the same immutable endpoint.
pub(super) fn transports_match(transports: &HostPositionTransports, expected: &str) -> bool {
    transports.endpoint() == expected
}
