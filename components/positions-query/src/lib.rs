//! Positions query component: query task state machine, coverage reduction,
//! report sealing and the host-facing query task session.
//!
//! The outward contract is only the query task machine/session and their
//! declared input/answer/outcome types. Sealing and coverage internals stay
//! inside the crate:
//!
//! ```compile_fail
//! use kamino_agent_component_positions_query::query::seal_dataset;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_positions_query::query::may_claim_no_positions;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_component_positions_query::query::query_flow::State;
//! ```

mod query;
mod results;

#[cfg(test)]
mod tests;

/// Host-facing query task machine, session and answer classes.
pub mod query_task;

pub use query_task::{
    QueryDispatch, QueryPlan, QueryReply, QueryStart, QueryTask, QueryTaskInput, QueryTaskOutcome,
    QueryTaskReport, QueryTaskSession, query_flow,
};
