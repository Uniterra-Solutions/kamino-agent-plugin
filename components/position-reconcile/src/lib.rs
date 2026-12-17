//! Position reconciliation component: attribution, deduplication, conflict
//! handling, page field mapping and the reconciliation task state machine.

/// Field requirement policy removed from contract data shapes.
pub mod requirements;

/// Reconciliation task state machine, attribution, dedup, conflicts and mapping.
pub mod reconcile;
