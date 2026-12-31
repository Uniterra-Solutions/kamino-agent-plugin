//! KLend direct-account read and collateral planning plugin.
//!
//! Pure fixed-point operations and independent obligation/reserve layout
//! decoding are combined with an offline/simulated RPC source to return account
//! facts, reserve conversions and unresolved gaps as [`ExternalEvidence`], and
//! to discover obligations and plan canonical deposit/withdraw transactions.
//!
//! Only the KLend read handle, collateral planning task handle and
//! declared input/answer types are public; fixed-point, layout, decoding,
//! planning and RPC internals stay private:
//!
//! ```compile_fail
//! use uniclaviger_klend::fixed::liquidity_sf;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_klend::fixed::certificate_to_token_amount;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_klend::fixed::render_atoms;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_klend::fixed::WideUint;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_klend::fixed::ScaledFactor;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_klend::layout::decode_obligation;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_klend::layout::decode_reserve;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_klend::layout::DecodedReserve;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_klend::layout::OBLIGATION_LAYOUT;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_klend::collect_klend_evidence;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_klend::run_klend_task;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_klend::read::run_klend_task;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_klend::read::KlendTask;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_klend::rpc::KlendAccountSource;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_klend::fixed_error_gap;
//! ```
//!
//! [`ExternalEvidence`]: uniclaviger_data::contracts::ExternalEvidence

mod collateral;
mod fixed;
mod layout;
mod observed;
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
#[path = "position_withdraw.rs"]
mod position_withdraw;
mod query_read;
mod read;
mod rpc;

#[cfg(test)]
mod tests;

pub use position::PositionPlannerTask;
pub use position_oracle::PlanAdmissionEvidence;
pub use read::KlendTask;
pub use rpc::{AccountReadQuery, AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};

use uniclaviger_data::oracle::PriceDemand;
use uniclaviger_data::position::{
    ObservedBatch, PlannedPosition, PositionAccountSnapshot, PositionBatchInput, PositionPlan,
    PositionPlanningInput, PositionReadInput, PositionRequest, PositionSnapshot,
    PositionTaskResult, SimulationReceipt,
};
use uniclaviger_data::shapes::{AccountId, Slot, Timestamp};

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

/// One typed step of the KLend ReadSnapshot operation: ask the Host for one
/// final single-batch read, or return the single terminal snapshot/failure.
pub enum ReadSnapshotStep {
    Batch(PositionBatchInput),
    Done(PositionTaskResult<PositionSnapshot>),
}

/// Host-driven KLend ReadSnapshot task: it owns the final B batch demand,
/// same-batch Clock, slot floor, absence evidence, bounded one-round refetch
/// and all selection verification. Exploration reads use the injected account
/// source; the single final batch is a Host-forwarded typed read event, never
/// a plugin callback.
pub struct ReadSnapshotTask {
    session: Option<crate::collateral::snapshot::SnapshotReadSession>,
}

impl ReadSnapshotTask {
    pub fn new() -> Self {
        Self { session: None }
    }

    /// Begin one snapshot read and return the first typed batch request or a
    /// terminal failure.
    pub fn start(
        &mut self,
        source: &mut dyn rpc::KlendAccountSource,
        input: PositionReadInput,
        genesis_hash: AccountId,
        observed_at: Timestamp,
    ) -> ReadSnapshotStep {
        let request = match crate::collateral::snapshot::snapshot_read_request(
            &input,
            genesis_hash,
            observed_at,
        ) {
            Ok(request) => request,
            Err(failure) => return ReadSnapshotStep::Done(PositionTaskResult::Failed(failure)),
        };
        let action_side = Some(crate::layout::farm_layout::FarmSide::for_action(
            input.request().action(),
        ));
        let mut session =
            crate::collateral::snapshot::SnapshotReadSession::new(request, action_side);
        let step = session.start(source);
        self.session = Some(session);
        map_snapshot_step(step)
    }

    /// Accept one Host-forwarded final-batch answer and return the next typed
    /// batch request, completed snapshot or terminal failure.
    pub fn accept_batch(
        &mut self,
        source: &mut dyn rpc::KlendAccountSource,
        result: PositionTaskResult<ObservedBatch>,
    ) -> ReadSnapshotStep {
        let session = self
            .session
            .as_mut()
            .expect("ReadSnapshotTask::start must precede accept_batch");
        let step = session.accept_batch(source, result);
        if matches!(step, crate::collateral::snapshot::SnapshotReadStep::Done(_)) {
            self.session = None;
        }
        map_snapshot_step(step)
    }
}

impl Default for ReadSnapshotTask {
    fn default() -> Self {
        Self::new()
    }
}

fn map_snapshot_step(step: crate::collateral::snapshot::SnapshotReadStep) -> ReadSnapshotStep {
    match step {
        crate::collateral::snapshot::SnapshotReadStep::Batch(input) => {
            ReadSnapshotStep::Batch(input)
        }
        crate::collateral::snapshot::SnapshotReadStep::Done(result) => {
            ReadSnapshotStep::Done(result)
        }
    }
}

/// Public KLend DescribePrices operation: it answers the price demand for one
/// bound request and final batch B snapshot, returning either
/// `PriceDemand::NoExternalDecode` or one complete
/// `PriceDemand::DecodeScopePrices(OracleDecodeInput)`. All single-segment
/// spot/TWAP demand and reserve feed roles stay private in this plugin; raw
/// Scope account layout decoding and decoded-evidence binding stay in Scope.
pub struct DescribePricesTask;

impl DescribePricesTask {
    /// Answer the single price demand for the bound request and batch B
    /// snapshot. No external I/O, clock, retry or persistence is performed.
    pub fn describe_prices(
        &self,
        request: &PositionRequest,
        snapshot: &PositionSnapshot,
    ) -> PositionTaskResult<PriceDemand> {
        PositionTaskResult::from_result(crate::position_oracle::describe_prices(request, snapshot))
    }
}

impl PositionPlannerTask {
    /// Extract the admission evidence/config facts for one planning input.
    /// The write-transaction AssessPlan operation owns the exact allowlist and
    /// usage policy; KLend returns only evidence and configuration facts.
    pub fn describe_plan_admission(
        &self,
        input: &PositionPlanningInput,
    ) -> PositionTaskResult<PlanAdmissionEvidence> {
        PositionTaskResult::from_result(crate::position_oracle::describe_admission(input))
    }

    /// Plan with explicit oracle evidence and return the plan with its source
    /// evidence ceiling. KLend does not decide the exact execution allowlist;
    /// the write-transaction AssessPlan operation answers the admission usage.
    pub fn plan_position_input(
        &self,
        input: PositionPlanningInput,
    ) -> PositionTaskResult<PlannedPosition> {
        PositionTaskResult::from_result(crate::position::plan_with_input(input))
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
