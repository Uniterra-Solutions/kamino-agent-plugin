//! Host-private I/O helpers for the v2 position session.
//!
//! Host wiring for the wallet-binding ResolveWallet task machine and the
//! observed snapshot adapter. Wallet resolution drives the component
//! `ResolveWalletSession` through its single declared entry: the Host supplies
//! the optional explicit wallet and, when the machine asks for the Read
//! permit, injects one scope binding read; the component returns
//! Selected/Unbound/SettingUnreadable without any Host-side explicit wallet
//! branch or second judgement. The observed snapshot adapter delegates the
//! real T23 read to the injected planner port through the one immutable read
//! transport. All protocol validation stays with the KLend plugin; this module
//! never decodes KLend data, reads secrets, or opens a second endpoint.

use uniclaviger_component_task_contract::contracts::{
    ReadPositionBatchTask, TaskContract, TaskDescriptor, TaskKind,
};
use uniclaviger_component_wallet_binding::{
    ResolveWalletInput, ResolveWalletOutcome, ResolveWalletSession, ResolveWalletStart,
};
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::position::{
    ObservedBatch, PositionBatchInput, PositionError, PositionFailure, PositionReadInput,
    PositionRequest, PositionSnapshot, PositionTaskResult,
};
use uniclaviger_data::shapes::{Binding, Scope, Timestamp, WalletAddress};
use uniclaviger_klend::KlendBatchSource;

use super::position::PositionPlannerPort;
use super::rpc::HostPositionTransports;

/// Drive the component ResolveWallet task machine as the single wallet
/// resolution entry. The host passes the optional explicit wallet and injects
/// exactly one scope binding read when the machine returns `ReadRequired`; all
/// explicit-priority, unbound and setting-unreadable decisions stay in the
/// wallet-binding owner.
pub(super) fn run_resolve_wallet(
    scope: &Scope,
    explicit_wallet: Option<WalletAddress>,
    read: &mut dyn FnMut(&Scope) -> ProcessResult<Binding>,
) -> ResolveWalletOutcome {
    let mut session = ResolveWalletSession::new();
    let mut outcome = session.advance(ResolveWalletInput::Start(ResolveWalletStart {
        scope: scope.clone(),
        explicit_wallet,
    }));
    loop {
        match outcome {
            ResolveWalletOutcome::ReadRequired => {
                let result = read(scope);
                outcome = session.advance(ResolveWalletInput::Read(result));
            }
            other => return other,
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
                code: uniclaviger_data::write::WriteErrorCode::ContractViolation,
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
