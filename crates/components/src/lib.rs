//! Component layer: essential business judgement and task state machines.
//!
//! This crate holds pure judgement helpers and the declared component task
//! machines for binding, querying and reconciliation. It depends only on the
//! kernel form layer and the data shapes crate; it never depends on plugins or
//! the host and never names a concrete plugin implementation, SDK, network,
//! file or clock.

/// Value predicates removed from data shapes.
pub mod values;

/// Binding flow, binding decisions, confirmation and query target creation.
pub mod binding;

/// Process result classifications removed from data shapes.
pub mod results;

/// Address candidate validation removed from data shapes.
pub mod address;

/// Field requirement policy removed from contract data shapes.
pub mod requirements;

/// Abstract task declarations and write authority.
pub mod contracts;

/// Host-facing binding task session and outcome classes.
pub mod binding_task;

/// Host-facing query task session and outcome classes.
pub mod query_task;

/// Query task state machine, coverage reduction and scripted session.
pub mod query;

/// Reconciliation task state machine, attribution, dedup, conflicts and mapping.
pub mod reconcile;
