//! Position reconciliation component: attribution, deduplication, conflict
//! handling, field/display-group applicability and the reconciliation task
//! state machine.
//!
//! The outward contract is only the reconciliation task machine/session and
//! its declared input/answer/outcome types. Requirement extraction and
//! reconciliation internals stay private and cannot be reached outside the
//! crate:
//!
//! ```compile_fail
//! use uniclaviger_component_position_reconcile::requirements::field_requirement_from_contract;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_position_reconcile::reconcile::requirements::field_requirement_from_contract;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_position_reconcile::reconcile::reconcile;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_position_reconcile::reconcile::build_attributed_dataset;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_position_reconcile::reconcile::reconcile_task;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_position_reconcile::reconcile::map_field;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_position_reconcile::reconcile::unit_matches_catalog;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_position_reconcile::reconcile::validate_field_catalog;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_position_reconcile::reconcile::position_accounts;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_position_reconcile::reconcile::requirements::field_applicability_status;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_position_reconcile::reconcile::session::ReconcileSession;
//! ```
//!
//! A session cannot be constructed by naming its internal fields:
//!
//! ```compile_fail
//! use uniclaviger_component_position_reconcile::reconcile::ReconcileSession;
//!
//! fn main() {
//!     let _ = ReconcileSession {
//!         stage: unreachable!(),
//!         dataset: unreachable!(),
//!         attributed: unreachable!(),
//!         deduplicated: unreachable!(),
//!         mapped: unreachable!(),
//!         attributed_dataset: unreachable!(),
//!         terminal: unreachable!(),
//!         trace: unreachable!(),
//!     };
//! }
//! ```

/// Reconciliation task machine, session and result classes.
pub mod reconcile;
