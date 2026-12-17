//! Pure component helpers that judge values, bindings and results.
//!
//! This crate holds only pure functions depending on data shapes and the
//! kernel. It never depends on plugins or the host. PR3 populates the full
//! component state machines here; this stage carries the judgement moved out of
//! the data layer.

/// Value predicates removed from data shapes.
pub mod values;

/// Binding state predicates removed from data shapes.
pub mod binding;

/// Process result classifications removed from data shapes.
pub mod results;

/// Address candidate validation removed from data shapes.
pub mod address;

/// Field requirement policy removed from contract data shapes.
pub mod requirements;
