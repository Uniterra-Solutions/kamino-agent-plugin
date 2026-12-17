//! Position reconciliation component: attribution, deduplication, conflict
//! handling, page field mapping and the reconciliation task state machine.
//!
//! The outward contract is only the reconciliation task machine/session and
//! its declared input/answer/outcome types. Requirement extraction and
//! reconciliation internals stay inside the crate:
//!
//! ```compile_fail
//! use kamino_agent_component_position_reconcile::requirements::field_requirement_from_contract;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_position_reconcile::reconcile::reconcile;
//! ```

mod requirements;

#[cfg(test)]
mod tests;

/// Reconciliation task machine, session and result classes.
pub mod reconcile;
