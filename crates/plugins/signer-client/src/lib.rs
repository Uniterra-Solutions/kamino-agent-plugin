//! Signer-client plugin skeleton (T3 fills the Unix sign-socket protocol
//! client). It never depends on OpenSSL or the Signer Host control protocol.
//!
//! ```compile_fail
//! use kamino_agent_plugin_signer_client::client::connect_signer;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_signer_client::client::sign_message;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_openssl_signer::control::ControlRequest;
//! ```
use base64 as _;
use kamino_agent_component_task_contract as _;
use sha2 as _;

mod client;
mod protocol;
