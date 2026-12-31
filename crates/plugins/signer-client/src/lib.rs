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
//!
//! The sign codec carries no control protocol types or control-socket entry;
//! the Signer Host owns the control channel locally.
//!
//! ```compile_fail
//! use uniclaviger_signer_client::ControlRequest;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_signer_client::protocol::encode_control_request;
//! ```
use base64 as _;
use sha2 as _;
use uniclaviger_component_task_contract as _;
use uniclaviger_kernel as _;

mod client;
mod protocol;

pub use client::{DEFAULT_IO_TIMEOUT, SignerClient, SignerClientError};
pub use protocol::{
    BoundRequest, DecodeRequestOutcome, DecodeRequestTask, DecodeRequestV2Outcome,
    DecodeRequestV2Task, EncodeReplyOutcome, EncodeReplyTask, EncodeReplyV2Outcome,
    EncodeReplyV2Task, EncodeRequestV2Outcome, EncodeRequestV2Task, Frame, PrepareRequestInput,
    PrepareRequestOutcome, PrepareRequestTask, SIGN_FRAME_VERSION, SIGN_FRAME_VERSION_V2,
    SIGN_KIND_GET_IDENTITY, SIGN_KIND_SIGN_MESSAGE, SignReply, ValidateReplyExpectation,
    ValidateReplyOutcome, ValidateReplyTask, ValidateReplyV2Expectation, ValidateReplyV2Outcome,
    ValidateReplyV2Task, decode_request_flow, decode_request_v2_flow, encode_reply_flow,
    encode_reply_v2_flow, encode_request_v2_flow, prepare_request_flow, validate_reply_flow,
    validate_reply_v2_flow,
};
