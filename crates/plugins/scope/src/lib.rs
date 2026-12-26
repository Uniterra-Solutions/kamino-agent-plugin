//! Scope oracle price decoding plugin.
//!
//! This crate owns only the read-only, stateless Scope OraclePrices decode task
//! machine and its checked price facts. It depends only on the kernel and
//! shared data shapes and never uses another plugin, the Host, Anchor, the
//! scope-types runtime, network access, a clock, signing or persistence.
//!
//! Only the decode task, its result machine and the necessary declaration
//! entry point are public; private layout and decode operations stay internal:
//!
//! ```compile_fail
//! use kamino_agent_plugin_scope::layout::read_entry;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_scope::decode::run_decode;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_data::oracle::OracleDecodeInput;
//! use kamino_agent_plugin_scope::DecodeScopePricesTask;
//!
//! fn main(input: &OracleDecodeInput) {
//!     let _ = DecodeScopePricesTask { private: input };
//! }
//! ```

mod decode;
mod layout;
pub mod task;

use kamino_agent_data::oracle::{OracleDecodeAnswer, OracleDecodeInput};

pub use task::scope_decode_flow;

/// The single public Scope price decode task handle. It consumes one checked
/// `OracleDecodeInput` and returns one `OracleDecodeAnswer` without network,
/// clock, retry, persistence or shared state.
pub struct DecodeScopePricesTask;

impl DecodeScopePricesTask {
    /// Run one complete decode round, consuming one requested item per step
    /// and returning either complete facts or one typed failure.
    pub fn run(&self, input: &OracleDecodeInput) -> OracleDecodeAnswer {
        decode::run_decode(input)
    }
}
