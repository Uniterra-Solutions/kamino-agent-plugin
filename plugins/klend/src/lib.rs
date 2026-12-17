//! KLend direct-account read plugin.
//!
//! Pure fixed-point operations and independent obligation/reserve layout
//! decoding are combined with an offline/simulated RPC source to return account
//! facts, reserve conversions and unresolved gaps as [`ExternalEvidence`].
//!
//! Only the KLend read task machine, task handle and declared input/answer
//! types are public; fixed-point, layout, decoding and RPC internals stay
//! private:
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::fixed::liquidity_sf;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::layout::decode_obligation;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_klend::collect_klend_evidence;
//! ```
//!
//! [`ExternalEvidence`]: kamino_agent_data::contracts::ExternalEvidence

mod fixed;
mod layout;
mod read;
mod rpc;

#[cfg(test)]
mod tests;

/// KLend read task state machine and result classes.
pub mod task;

pub use read::KlendTask;
pub use rpc::{AccountResponse, KlendAccountSource, RawRpcAccount, ScanPage};
pub use task::{KlendResultClass, KlendTaskOutcome, klend_read_flow};
