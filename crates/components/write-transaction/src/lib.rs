//! Write transaction component: intent validation, preview/confirmation
//! binding and the execution policy task machines.
//!
//! The component reads only shared data shapes and task declarations. It never
//! names plugins or the Host, never performs I/O, never reads a clock and never
//! holds key material. Slots, timers, retries and polling are injected as
//! discrete events by the Host outside the state tables.
//!
//! Only the v2 position task machines, their sessions and declared
//! event/outcome types are exposed; the deleted v1 confirmation and execution
//! tasks survive only as crate-private test-only non-executable historical
//! input machines/rules, and digest construction, validation and helpers stay
//! private:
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
//! use uniclaviger_component_write_transaction::execute::historical_write_execution_flow;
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
//! use uniclaviger_component_write_transaction::write_task::HistoricalConfirmationInput;
//! let _ = HistoricalConfirmationInput {
//!     state: unreachable!(),
//!     intent: None,
//!     confirmation_digest: None,
//!     contract_errors: Vec::new(),
//!     last_error: None,
//! };
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_write_transaction::write_task::ExecutionTask;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_write_transaction::write_execution_flow;
//! ```
//!
//! The pure signature authorization operations are the only external entries
//! for public identity, purpose and request-digest binding; their private
//! judgement helpers stay inside the owner.
//!
//! ```compile_fail
//! use uniclaviger_component_write_transaction::authorization::judge_match_identity;
//! ```

mod authorization;
#[cfg(test)]
mod digest;
#[cfg(test)]
mod intent;
mod position_digest;
mod position_execution;
mod position_policy;

#[cfg(test)]
mod tests;

/// Host-facing v2 position decision task machines and sessions.
pub mod position_task;

#[cfg(test)]
mod write_task;

pub use authorization::{
    AuthorizeEventUseInput, AuthorizeEventUseOutcome, AuthorizeEventUseTask,
    AuthorizeSignatureInput, AuthorizeSignatureOutcome, AuthorizeSignatureTask,
    EventAccountPublicBinding, EventAccountUseState, MatchIdentityInput, MatchIdentityOutcome,
    MatchIdentityTask, authorize_event_use_flow, authorize_signature_flow, match_identity_flow,
};
pub use position_task::{
    AssessPlanFacts, AssessPlanInput, AssessPlanOutcome, AssessPlanSession, AssessPlanStart,
    BorrowInput, BorrowIntent, BorrowOutcome, BorrowSession, BorrowStart, DepositCollateralInput,
    DepositCollateralOutcome, DepositCollateralSession, DepositCollateralStart, DepositIntent,
    PositionExecutionAuthority, PositionPreview, PositionTask, PositionTaskRequirement,
    PositionTaskStep, RepayInput, RepayOutcome, RepaySession, RepayStart, RepaymentIntent,
    WithdrawCollateralInput, WithdrawCollateralOutcome, WithdrawCollateralSession,
    WithdrawCollateralStart, WithdrawIntent, assess_plan_flow, borrow_flow,
    deposit_collateral_flow, position_confirmation_flow, position_execution_flow, repay_flow,
    withdraw_collateral_flow,
};
