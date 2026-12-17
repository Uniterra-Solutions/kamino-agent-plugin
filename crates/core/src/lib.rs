//! Shared component contracts and task logic for the Kamino Agent CLI.
//!
//! Layers:
//! * `kamino-agent-kernel` declares table-driven task machines and boundary
//!   data shapes.
//! * `kamino-agent-data` holds cross-boundary identifiers, observations,
//!   evidence, coverage, reports, request/result shapes and embedded contracts.
//! * [`contracts`] holds abstract task declarations and write authority.
//! * `binding`, `reconcile` and `query` are pure component modules that consume
//!   the shared declarations and data shapes.

pub mod binding;
pub mod contracts;
pub mod query;
pub mod reconcile;

/// The version inherited from the workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
