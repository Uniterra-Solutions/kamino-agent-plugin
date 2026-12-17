//! Shared contract crate for the Kamino Agent CLI.
//!
//! Layers:
//! * [`kernel`] declares table-driven task machines and boundary data shapes.
//! * [`data`] holds cross-boundary identifiers, observations, evidence,
//!   coverage, reports and safe error/result classifications.
//! * [`contracts`] holds abstract task declarations, conditional-write
//!   proposals, external evidence, field requirements and process results.
//! * `binding`, `reconcile` and `query` are filled by their implementation
//!   tasks without changing this shared module list.

pub mod binding;
pub mod contracts;
pub mod data;
pub use kamino_agent_kernel as kernel;
pub use kamino_agent_kernel::{data, machine};
pub mod query;
pub mod reconcile;

/// The version inherited from the workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
