//! Solana transaction compiler plugin skeleton (T2 fills message/ALT
//! compilation, parsing, size checks, digests and signature verification).
//!
//! No implementation is exposed yet; internal modules remain crate-private:
//!
//! ```compile_fail
//! use kamino_agent_plugin_solana_tx::compile::compile_message;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_solana_tx::decode::decode_transaction;
//! ```
use base64 as _;
use ed25519_dalek as _;
use kamino_agent_component_task_contract as _;
use sha2 as _;
use solana_message as _;
use solana_pubkey as _;

mod compile;
mod decode;
