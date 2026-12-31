//! Write transaction component: intent validation, preview/confirmation
//! binding and the execution policy task machines.
//!
//! The component reads only shared data shapes and task declarations. It never
//! names plugins or the Host, never performs I/O, never reads a clock and never
//! holds key material. Slots, timers, retries and polling are injected as
//! discrete events by the Host outside the state tables.
//!
//! Only the two task machines, their sessions and declared event/outcome types
//! are public; digest construction, validation and helpers stay private:
//!
//! ```compile_fail
//! use uniclaviger_component_write_transaction::digest::compute_confirmation_digest;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_write_transaction::intent::validate_intent;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_write_transaction::intent::preview_warnings;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_write_transaction::intent::instruction_summary;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_write_transaction::execute::valid_self_transition;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_write_transaction::position_digest::canonical_payload;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_write_transaction::position_policy::validate_plan;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_write_transaction::position_execution::valid_execution_self_transition;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_write_transaction::PositionTask;
//! let _ = PositionTask {
//!     request: unreachable!(),
//!     policy: unreachable!(),
//! };
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_write_transaction::write_task::ConfirmationTask;
//! let _ = ConfirmationTask {
//!     state: unreachable!(),
//!     intent: None,
//!     confirmation_digest: None,
//!     contract_errors: Vec::new(),
//!     last_error: None,
//! };
//! ```

use uniclaviger_component_task_contract as _;

mod digest;
mod execute;
mod intent;
mod position_digest;
mod position_execution;
mod position_policy;

#[cfg(test)]
mod tests;

/// Host-facing v2 position decision task machines and sessions.
pub mod position_task;

/// Host-facing write task machines and sessions.
pub mod write_task;

pub use position_task::{
    AssessPlanFacts, AssessPlanInput, AssessPlanOutcome, AssessPlanSession, AssessPlanStart,
    BorrowInput, BorrowIntent, BorrowOutcome, BorrowSession, BorrowStart, DepositCollateralInput,
    DepositCollateralOutcome, DepositCollateralSession, DepositCollateralStart, DepositIntent,
    MAX_PRE_SIGN_REBUILDS, MAX_SAME_BYTES_RESENDS, PositionExecutionAuthority,
    PositionPolicyDecision, PositionPolicyEvent, PositionPolicyOutcome, PositionPolicySession,
    PositionPreview, PositionTask, PositionTaskRequirement, PositionTaskStep, RepayInput,
    RepayOutcome, RepaySession, RepayStart, RepaymentIntent, WithdrawCollateralInput,
    WithdrawCollateralOutcome, WithdrawCollateralSession, WithdrawCollateralStart, WithdrawIntent,
    assess_plan_flow, borrow_flow, deposit_collateral_flow, position_confirmation_flow,
    position_execution_flow, position_policy_flow, repay_flow, withdraw_collateral_flow,
};
pub use write_task::{
    ConfirmationEvent, ConfirmationTask, ExecutionEvent, ExecutionOutcome, ExecutionTask,
    write_execution_flow, write_intent_flow,
};
