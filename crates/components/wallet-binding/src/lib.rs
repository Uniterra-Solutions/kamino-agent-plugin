//! Wallet binding component: address validation, pure binding decisions and
//! the host-facing binding task state machine.
//!
//! The component never reads or writes files. It consumes validated inputs and
//! the Host-injected result of the shared-setting read task, then either
//! returns the current single binding or hands back a revision-guarded
//! conditional write proposal for the Host to pass to the exclusive store task.
//!
//! The outward contract is only the ValidateAddress, View, Bind, Unbind and
//! ResolveWallet task machines/sessions and their declared
//! input/answer/outcome types. Internal modules and pure helpers are private:
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding::resolve_wallet_flow;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding::classify_resolve_wallet_read;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding::ResolveWalletReadClass;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding::judge_explicit_wallet;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding::ExplicitWalletChoice;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding::classify_unbind_read;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding::UnbindReadClass;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding::unbind_flow;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::address::classify_candidate;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding::classify_bind_read;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding::BindReadClass;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding::binding_flow;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding::bind_flow;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding::view_flow;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding::classify_view_read;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding::ViewReadClass;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::address::looks_like_sensitive_input;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::results::issue_from_safe_error;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding_is_bound;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_wallet_binding::binding_is_unbound;
//! ```

mod address;
mod binding;
mod results;

#[cfg(test)]
mod tests;

/// Host-facing binding task machine, session and answer classes.
pub mod binding_task;

pub use address::{
    ValidateAddressInput, ValidateAddressOutcome, ValidateAddressRefusal, ValidateAddressSession,
    validate_address_flow,
};
pub use binding_task::{
    BindingTaskInput, BindingTaskOutcome, BindingTaskReport, BindingTaskSession, BindingTaskStart,
    ResolveWalletInput, ResolveWalletOutcome, ResolveWalletSession, ResolveWalletStart,
    UnbindBindingInput, UnbindBindingOutcome, UnbindBindingSession, UnbindBindingStart,
    ViewBindingInput, ViewBindingOutcome, ViewBindingSession, ViewBindingStart, bind_flow,
    binding_flow, resolve_wallet_flow, unbind_flow, view_flow,
};
