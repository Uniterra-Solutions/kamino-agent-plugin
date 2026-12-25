//! Host-private I/O helpers for the v2 position session.
//!
//! Wallet resolution reads the single local binding task, and the observed
//! snapshot adapter delegates the real T23 read to the injected planner port
//! through the one immutable read transport. All protocol validation stays
//! with the KLend plugin; this module never decodes KLend data, reads secrets,
//! or opens a second endpoint.

use kamino_agent_component_task_contract::contracts::TaskDescriptor;
use kamino_agent_data::contracts::ProcessResult;
use kamino_agent_data::position::{
    ObservedAccountEntry, ObservedBatch, PositionAccountSnapshot, PositionError, PositionFailure,
    PositionRequest, PositionSnapshot, PositionTaskResult,
};
use kamino_agent_data::shapes::{Timestamp, WalletAddress};
use kamino_agent_plugin_store::StoreReadTask;

use super::position::PositionPlannerPort;
use super::rpc::HostPositionTransports;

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

/// Run one complete T23 observed position read through the single endpoint
/// and return the typed snapshot answer from the real KLend reader.
pub(super) fn read_observed(
    transports: &HostPositionTransports,
    planner: &mut dyn PositionPlannerPort,
    descriptor: TaskDescriptor,
    request: &PositionRequest,
    observed_at: Timestamp,
) -> PositionTaskResult<PositionSnapshot> {
    let genesis = match transports.reader().genesis_hash() {
        Ok(genesis) => genesis,
        Err(error) => return PositionTaskResult::Failed(PositionFailure::new(error)),
    };
    let block_time = match transports.reader().block_time() {
        Ok(block_time) => block_time,
        Err(error) => return PositionTaskResult::Failed(PositionFailure::new(error)),
    };
    let mut source = transports.account_source();
    let result = planner.read_observed(
        descriptor,
        &mut source,
        request.clone(),
        genesis,
        Some(block_time),
        observed_at,
        None,
    );
    match result {
        PositionTaskResult::Completed(snapshot) => {
            let wallet = match PositionRequest::wallet(request) {
                Some(wallet) => wallet.clone(),
                None => {
                    return PositionTaskResult::Failed(PositionFailure::new(
                        PositionError::UnsupportedConfiguration,
                    ));
                }
            };
            PositionTaskResult::from_result(with_lamports(snapshot, &source, wallet))
        }
        PositionTaskResult::Failed(failure) => PositionTaskResult::Failed(failure),
    }
}

fn with_lamports(
    snapshot: PositionSnapshot,
    source: &super::rpc::HostPositionAccountSource<'_>,
    wallet: WalletAddress,
) -> Result<PositionSnapshot, PositionError> {
    let mut entries = Vec::with_capacity(snapshot.batch().entries().len());
    for entry in snapshot.batch().entries() {
        match entry.account() {
            Some(account) => {
                let lamports = source
                    .lamports(account.address())
                    .unwrap_or_else(|| account.lamports());
                let rebuilt = PositionAccountSnapshot::new(
                    account.address().clone(),
                    account.owner().clone(),
                    lamports,
                    account.data().to_vec(),
                )
                .map_err(|_| PositionError::SnapshotIncomplete)?;
                entries.push(
                    ObservedAccountEntry::present(rebuilt)
                        .map_err(|_| PositionError::SnapshotIncomplete)?,
                );
            }
            None => entries.push(
                ObservedAccountEntry::absent(entry.address().clone())
                    .map_err(|_| PositionError::SnapshotIncomplete)?,
            ),
        }
    }
    let batch = ObservedBatch::new(
        snapshot.batch().demand().clone(),
        snapshot.batch().scan_slot(),
        snapshot.batch().exploration_high_slot(),
        snapshot.batch().slot(),
        snapshot.batch().min_context_slot(),
        entries,
    )
    .map_err(|_| PositionError::SnapshotIncomplete)?;
    PositionSnapshot::with_observed(
        snapshot.scope().clone(),
        snapshot.chain().clone(),
        snapshot.scan().clone(),
        batch,
        wallet,
        snapshot.market().clone(),
        snapshot.obligation().cloned(),
        snapshot.target_reserve().clone(),
    )
    .map_err(|_| PositionError::SnapshotIncomplete)
}

/// Confirms both transports share the same immutable endpoint.
pub(super) fn transports_match(transports: &HostPositionTransports, expected: &str) -> bool {
    transports.endpoint() == expected
}
