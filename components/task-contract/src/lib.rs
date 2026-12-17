//! Shared component-layer task contracts, write authority, result
//! classification and pure value predicates.
//!
//! These declarations are shared by the binding, query and reconciliation
//! component crates. The task contract module keeps the abstract task
//! declarations passed by value to the Host; concrete task implementations
//! live in their owning component crates.

/// Abstract task declarations and write authority.
pub mod contracts;

/// Process result classifications removed from data shapes.
pub mod results;

/// Value predicates removed from data shapes.
pub mod values;
