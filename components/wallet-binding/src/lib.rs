//! Wallet binding component: address validation, pure binding decisions and
//! the host-facing binding task state machine.
//!
//! The component never reads or writes files. It consumes validated inputs and
//! the Host-injected result of the shared-setting read task, then either
//! returns the current single binding or hands back a revision-guarded
//! conditional write proposal for the Host to pass to the exclusive store task.
//!
//! The outward contract is only the binding task machine/session, the address
//! validation task and their declared input/answer/outcome types. Internal
//! modules and pure helpers are private:
//!
//! ```compile_fail
//! use kamino_agent_component_wallet_binding::binding::decide_binding;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_wallet_binding::binding::validate_public_address;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_wallet_binding::binding::answer_confirmation;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_wallet_binding::binding::PendingRebind;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_wallet_binding::binding::BindingDecision;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_wallet_binding::binding::BindingIntent;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_wallet_binding::binding::binding_flow;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_wallet_binding::address::validate_address_candidate;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_wallet_binding::results::issue_from_safe_error;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_wallet_binding::binding_task::decide_binding;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_wallet_binding::binding_is_bound;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_wallet_binding::binding_is_unbound;
//! ```

mod address;
mod binding;
mod results;

#[cfg(test)]
mod tests;

/// Host-facing binding task machine, session and answer classes.
pub mod binding_task;

pub use binding_task::{
    AddressValidationTask, BindingTask, BindingTaskInput, BindingTaskOutcome, BindingTaskReport,
    BindingTaskRequest, BindingTaskSession, BindingTaskStart, binding_flow,
};
