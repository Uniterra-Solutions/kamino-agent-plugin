//! Signer-client plugin: Unix sign-socket protocol client.
//!
//! The client speaks only the `GetIdentity`/`SignMessage` sign socket protocol
//! with versioned, length-prefixed frames. It never depends on OpenSSL, the
//! Signer Host control protocol, PEM/key parsing or key paths:
//!
//! ```compile_fail
//! use uniclaviger_signer_client::client::connect_signer;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_signer_client::client::sign_message;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_openssl_signer::control::ControlRequest;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_signer_client::protocol::decode_sign_request;
//! ```
use base64 as _;
use sha2 as _;
use uniclaviger_component_task_contract as _;
use uniclaviger_kernel as _;

mod client;
mod protocol;

pub use client::{
    DEFAULT_IO_TIMEOUT, PrepareSignRequestTask, SignerClient, SignerClientError,
    prepare_sign_request,
};
