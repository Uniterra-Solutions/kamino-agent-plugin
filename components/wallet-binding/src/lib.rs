//! Wallet binding component: address validation, pure binding decisions and
//! the host-facing binding task state machine.
//!
//! The component never reads or writes files. It consumes validated inputs and
//! the Host-injected result of the shared-setting read task, then either
//! returns the current single binding or hands back a revision-guarded
//! conditional write proposal for the Host to pass to the exclusive store task.

/// Address candidate validation removed from data shapes.
pub mod address;

/// Binding flow, binding decisions, confirmation and query target creation.
pub mod binding;

/// Host-facing binding task session and outcome classes.
pub mod binding_task;
