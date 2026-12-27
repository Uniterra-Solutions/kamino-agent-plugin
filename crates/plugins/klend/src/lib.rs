//! KLend direct-account read and collateral planning plugin.
//!
//! Pure fixed-point operations and independent obligation/reserve layout
//! decoding are combined with an offline/simulated RPC source to return account
//! facts, reserve conversions and unresolved gaps as [`ExternalEvidence`], and
//! to discover obligations and plan canonical deposit/withdraw transactions.
//!
//! Only the KLend read task machine, collateral planning task handle and
//! declared input/answer types are public; fixed-point, layout, decoding,
//! planning and RPC internals stay private:
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::fixed::liquidity_sf;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::fixed::certificate_to_token_amount;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::fixed::render_atoms;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::fixed::WideUint;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::fixed::ScaledFactor;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::layout::decode_obligation;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::layout::decode_reserve;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::layout::DecodedReserve;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::layout::OBLIGATION_LAYOUT;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::collect_klend_evidence;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::run_klend_task;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::read::run_klend_task;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::read::KlendTask;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::rpc::KlendAccountSource;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::task::classify_klend_outcome;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::fixed_error_gap;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::collateral::plan_deposit_impl;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::KlendCollateralTask;
//! let _ = KlendCollateralTask { source: unreachable!() };
//! ```
//!
//! [`ExternalEvidence`]: kamino_agent_data::contracts::ExternalEvidence

mod collateral;
mod fixed;
mod layout;
mod position;
#[path = "position_borrow.rs"]
mod position_borrow;
mod position_core;
#[path = "position_deposit.rs"]
mod position_deposit;
mod position_farm;
mod position_oracle;
#[path = "position_repay.rs"]
mod position_repay;
mod position_scope_policy;
#[path = "position_withdraw.rs"]
mod position_withdraw;
mod read;
mod rpc;

#[cfg(test)]
mod tests;

/// KLend read task state machine and result classes.
pub mod task;

pub use collateral::{
    CollateralPlanContext, DepositPlanRequest, KlendCollateralTask, KlendSimulationClassifier,
    ObligationDiscoveryRequest, ObligationTargetRequest, ReserveTargetRequest, SimulationFailure,
    WithdrawPlanRequest,
};
pub use position::PositionPlannerTask;
pub use read::KlendTask;
pub use rpc::{AccountResponse, AccountScanQuery, KlendAccountSource, KlendBatchSource, ScanPage};
pub use task::{KlendResultClass, KlendTaskOutcome, klend_read_flow};

use kamino_agent_data::oracle::OracleWork;
use kamino_agent_data::position::{
    PlannedPosition, PositionAccountSnapshot, PositionAction, PositionError, PositionFailure,
    PositionPlan, PositionPlanningInput, PositionReadInput, PositionRequest, PositionSnapshot,
    PositionTaskResult, SimulationReceipt,
};
use kamino_agent_data::shapes::{AccountId, Slot, Timestamp};

/// Opaque T24 simulation evidence derived from one frozen plan and observed
/// snapshot. The Host can read the newest context floor and request the exact
/// post-simulation accounts before calling validation.
#[derive(Clone)]
pub struct SimulationEvidence {
    inner: position_core::SimulationEvidence,
}

impl SimulationEvidence {
    /// Newest context floor the simulation response must not predate.
    pub fn minimum_slot(&self) -> Slot {
        self.inner.minimum_slot()
    }

    /// Before-state accounts to pass to `simulateTransaction` in request order;
    /// created accounts use explicit zero-lamport/empty-data placeholders.
    pub fn required_post_accounts(&self) -> PositionTaskResult<Vec<PositionAccountSnapshot>> {
        self.inner.required_post_accounts()
    }
}

impl PositionPlannerTask {
    /// Read one complete position snapshot through the injected exploration
    /// source and the injected single final-batch port (B values only, same
    /// batch Clock, real S/F/B/T evidence).
    pub fn read_position_snapshot(
        &self,
        source: &mut dyn rpc::KlendAccountSource,
        batch_source: &mut dyn rpc::KlendBatchSource,
        input: PositionReadInput,
        genesis_hash: AccountId,
        observed_at: Timestamp,
    ) -> PositionTaskResult<PositionSnapshot> {
        crate::collateral::snapshot::read_observed_snapshot_batch(
            source,
            batch_source,
            &input,
            genesis_hash,
            observed_at,
        )
    }

    /// Describe whether the bound request and B snapshot need an external
    /// Scope decode round, returning `NoExternalDecode` or one complete
    /// `DecodeScopePrices(OracleDecodeInput)`.
    pub fn describe_position_oracles(
        &self,
        request: &PositionRequest,
        snapshot: &PositionSnapshot,
    ) -> PositionTaskResult<OracleWork> {
        PositionTaskResult::from_result(crate::position_oracle::describe_oracles(request, snapshot))
    }

    /// Plan with explicit oracle evidence and return the plan plus its strict
    /// per-round usage ceiling. Scope pricing is `SimulationOnly` except for
    /// the single reviewed KLend market/reserve execution allowlist.
    pub fn plan_position_input(
        &self,
        input: PositionPlanningInput,
    ) -> PositionTaskResult<PlannedPosition> {
        PositionTaskResult::from_result(crate::position::plan_with_input(input))
    }

    /// Run one complete T23 observed read through the injected single-endpoint
    /// account source and return the frozen typed snapshot answer.
    pub fn read_observed(
        &self,
        source: &mut dyn rpc::KlendAccountSource,
        request: &PositionRequest,
        genesis_hash: AccountId,
        block_time: Option<Timestamp>,
        observed_at: Timestamp,
        caller_floor: Option<Slot>,
    ) -> PositionTaskResult<PositionSnapshot> {
        let wallet = match request.wallet() {
            Some(wallet) => wallet.clone(),
            None => {
                return PositionTaskResult::Failed(PositionFailure::new(
                    PositionError::UnsupportedConfiguration,
                ));
            }
        };
        let target_requires_referrer_state = matches!(request.action(), PositionAction::Borrow(_));
        let allow_create_new = matches!(request.action(), PositionAction::Deposit(_));
        let read_request = crate::collateral::snapshot::ObservedSnapshotReadRequest {
            scope: request.scope().clone(),
            genesis_hash,
            wallet,
            market: request.market().clone(),
            requested_obligation: request.obligation().cloned(),
            target_reserve: request.reserve().clone(),
            allow_create_new,
            target_requires_referrer_state,
            caller_floor,
            block_time,
            observed_at,
        };
        PositionTaskResult::from_result(crate::collateral::snapshot::read_observed_snapshot(
            source,
            &read_request,
        ))
    }

    /// Plan one observed position request preserving the typed failure answer.
    pub fn plan_position(
        &self,
        request: &PositionRequest,
        snapshot: &PositionSnapshot,
    ) -> PositionTaskResult<PositionPlan> {
        PositionTaskResult::from_result(self.plan(request, snapshot))
    }

    /// Derive T24 simulation evidence and required post-simulation accounts.
    pub fn build_simulation_evidence(
        &self,
        plan: &PositionPlan,
        snapshot: &PositionSnapshot,
        selection_review_slot: Option<Slot>,
        blockhash_context_slot: Slot,
    ) -> PositionTaskResult<SimulationEvidence> {
        match position_core::build_simulation_evidence(
            plan,
            snapshot,
            selection_review_slot,
            blockhash_context_slot,
        ) {
            PositionTaskResult::Completed(inner) => {
                PositionTaskResult::Completed(SimulationEvidence { inner })
            }
            PositionTaskResult::Failed(failure) => PositionTaskResult::Failed(failure),
        }
    }

    /// Validate the same-call simulation readback against T24 evidence.
    pub fn validate_simulation_evidence(
        &self,
        evidence: &SimulationEvidence,
        receipt: &SimulationReceipt,
    ) -> PositionTaskResult<SimulationReceipt> {
        position_core::validate_simulation_evidence(&evidence.inner, receipt)
    }
}
