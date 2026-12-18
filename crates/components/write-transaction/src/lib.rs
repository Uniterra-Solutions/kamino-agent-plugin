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
//! use kamino_agent_component_write_transaction::digest::compute_confirmation_digest;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_write_transaction::intent::validate_intent;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_write_transaction::intent::preview_warnings;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_write_transaction::intent::instruction_summary;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_write_transaction::execute::valid_self_transition;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_write_transaction::write_task::ConfirmationTask;
//! let _ = ConfirmationTask {
//!     state: unreachable!(),
//!     intent: None,
//!     confirmation_digest: None,
//!     contract_errors: Vec::new(),
//!     last_error: None,
//! };
//! ```

use kamino_agent_component_task_contract as _;

mod digest;
mod execute;
mod intent;

#[cfg(test)]
mod tests;

/// Host-facing write task machines and sessions.
pub mod write_task;

pub use write_task::{
    ConfirmationEvent, ConfirmationTask, ExecutionEvent, ExecutionOutcome, ExecutionTask,
    write_execution_flow, write_intent_flow,
};
