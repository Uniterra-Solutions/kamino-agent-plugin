//! RPC transaction submit plugin skeleton (T2 fills blockhash, simulation,
//! sendTransaction, status and rent queries behind an injected transport).
//!
//! ```compile_fail
//! use kamino_agent_plugin_tx_submit::rpc::SolanaRpcTransport;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_tx_submit::rpc::submit_frozen_bytes;
//! ```
use base64 as _;
use kamino_agent_component_task_contract as _;

mod rpc;
