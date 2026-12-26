//! Host-private I/O helpers for the v2 position session.
//!
//! Wallet resolution reads the single local binding task, and the observed
//! snapshot adapter delegates the real T23 read to the injected planner port
//! through the one immutable read transport. All protocol validation stays
//! with the KLend plugin; this module never decodes KLend data, reads secrets,
//! or opens a second endpoint.

use kamino_agent_component_task_contract::contracts::{
    ReadPositionBatchTask, TaskContract, TaskDescriptor, TaskKind,
};
use kamino_agent_data::contracts::ProcessResult;
use kamino_agent_data::position::{
    ObservedBatch, PositionBatchInput, PositionError, PositionFailure, PositionReadInput,
    PositionRequest, PositionSnapshot, PositionTaskResult,
};
use kamino_agent_data::shapes::{Timestamp, WalletAddress};
use kamino_agent_plugin_klend::KlendBatchSource;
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

/// Run one complete observed position read through K's single-batch reader:
/// exploration via the injected single-endpoint source, final values via Q's
/// one confirmed getMultipleAccounts batch, then describe/decode/plan through
/// the injected checked planner port. The Host only forwards typed answers and
/// records the declared task descriptors; it never decodes accounts, fills
/// batch values from exploration, reads block time, or redoes policy.
pub(super) fn read_observed(
    transports: &HostPositionTransports,
    planner: &mut dyn PositionPlannerPort,
    descriptor: TaskDescriptor,
    batch_descriptor: TaskDescriptor,
    request: &PositionRequest,
    observed_at: Timestamp,
    on_batch: &mut dyn FnMut(TaskKind),
) -> PositionTaskResult<PositionSnapshot> {
    let genesis = match transports.reader().genesis_hash() {
        Ok(genesis) => genesis,
        Err(error) => return PositionTaskResult::Failed(PositionFailure::new(error)),
    };
    let input = match PositionReadInput::new(request.clone(), None) {
        Ok(input) => input,
        Err(_) => {
            return PositionTaskResult::Failed(PositionFailure::new(PositionError::Write {
                code: kamino_agent_data::write::WriteErrorCode::ContractViolation,
            }));
        }
    };
    let mut source = transports.account_source();
    let mut batch = RecordingBatchSource {
        inner: transports.batch_source(),
        on_batch,
    };
    planner.read_position_snapshot(
        descriptor,
        batch_descriptor,
        &mut source,
        &mut batch,
        input,
        genesis,
        observed_at,
    )
}

struct RecordingBatchSource<'a, 'b> {
    inner: super::rpc::HostPositionBatchSource<'a>,
    on_batch: &'b mut dyn FnMut(TaskKind),
}

impl KlendBatchSource for RecordingBatchSource<'_, '_> {
    fn read_batch(&mut self, input: PositionBatchInput) -> PositionTaskResult<ObservedBatch> {
        (self.on_batch)(ReadPositionBatchTask::descriptor().kind);
        self.inner.read_batch(input)
    }
}

/// Confirms both transports share the same immutable endpoint.
pub(super) fn transports_match(transports: &HostPositionTransports, expected: &str) -> bool {
    transports.endpoint() == expected
}
