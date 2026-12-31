//! Positions query component: FreezeTarget target machine, query task state
//! machine, consumption of reconcile-owned field applicability, coverage
//! reduction, report sealing and the host-facing sessions.
//!
//! The outward contract is only the FreezeTarget and query task
//! machines/sessions and their declared input/answer/outcome types. Sealing,
//! coverage and private target judgement internals stay inside the crate:
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query::seal_dataset;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query::assess_dataset;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query::may_claim_no_positions;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query::requires_retry;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query::issue_for_evidence_outcome;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query::issue_for_missing_value;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query::push_issue;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query::combine_slot_ranges;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query::seal::push_issue;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query::start_query;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query::QuerySession;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query::QueryTerminal;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query::ReplyDisposition;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query::query_flow::State;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query::freeze_target_flow::State;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query::classify_freeze_target;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::results::issue_from_safe_error;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_component_positions_query::query_task::issue_from_safe_error;
//! ```

mod query;
mod results;

#[cfg(test)]
mod tests;

/// Host-facing query task machine, session and answer classes.
pub mod query_task;

pub use query_task::{
    AccountEvidenceRequirement, FieldSupplementGroup, FieldSupplementRequirement,
    FreezeTargetInput, FreezeTargetOutcome, FreezeTargetSession, FreezeTargetStart, QueryDispatch,
    QueryPlan, QueryReply, QueryStart, QueryTask, QueryTaskInput, QueryTaskOutcome,
    QueryTaskReport, QueryTaskSession, ReplyKind, RequiredField, SectionKind, SectionRequirement,
    freeze_target_flow, query_flow,
};
