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
//!
//! The old bare request helper and task wrapper are withdrawn; the four v1
//! codec/binding operations are the only entries:
//!
//! ```compile_fail
//! use uniclaviger_signer_client::prepare_sign_request;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_signer_client::PrepareSignRequestTask;
//! ```
use base64 as _;
use sha2 as _;
use uniclaviger_component_task_contract as _;
use uniclaviger_kernel as _;

mod client;
mod protocol;

pub use client::{DEFAULT_IO_TIMEOUT, SignerClient, SignerClientError};
pub use protocol::{
    BoundRequest, DecodeRequestOutcome, DecodeRequestTask, EncodeReplyOutcome, EncodeReplyTask,
    Frame, PrepareRequestInput, PrepareRequestOutcome, PrepareRequestTask, SignReply,
    ValidateReplyExpectation, ValidateReplyOutcome, ValidateReplyTask, decode_request_flow,
    encode_reply_flow, prepare_request_flow, validate_reply_flow,
};
