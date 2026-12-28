//! Sign-socket wire framing.
//!
//! Every frame is a 4-byte big-endian payload length followed by a payload
//! containing a 2-byte big-endian protocol version, a 1-byte message kind and
//! the body bytes. The version is negotiated per request/response pair: v1
//! carries the frozen Ed25519/Solana-only `GetIdentity` and `SignMessage`
//! bodies, while v2 carries the versioned `SignerRequestV2`/`SignerResponseV2`
//! JSON envelopes under frame version 2. The sign socket carries only
//! `GetIdentity` and `SignMessage`; no unlock, lock, passphrase or key-path
//! message exists here.

use std::io::{Read, Write};

use base64::Engine as _;
use serde::Serialize;
use uniclaviger_data::shapes::{Network, RequestId};
use uniclaviger_data::signer::{
    SignMessageRequest, SignMessageRequestV2, SignerAllocateEventAccountRequest,
    SignerGetIdentityRequestV2, SignerRequestV2, SignerResponseV2, SignerRetireEventAccountRequest,
    SignerSignEventAccountRequest,
};
use uniclaviger_data::write::MessageDigest;

pub(crate) const FRAME_VERSION: u16 = 1;
pub(crate) const FRAME_VERSION_V2: u16 = 2;
pub(crate) const KIND_GET_IDENTITY: u8 = 1;
pub(crate) const KIND_SIGN_MESSAGE: u8 = 2;
pub(crate) const KIND_ALLOCATE_EVENT_ACCOUNT: u8 = 3;
pub(crate) const KIND_SIGN_EVENT_ACCOUNT: u8 = 4;
pub(crate) const KIND_RETIRE_EVENT_ACCOUNT: u8 = 5;
pub(crate) const KIND_IDENTITY: u8 = 1;
pub(crate) const KIND_SIGNED: u8 = 2;
pub(crate) const KIND_ERROR: u8 = 3;
pub(crate) const KIND_EVENT_ACCOUNT_ALLOCATED: u8 = 4;
pub(crate) const KIND_EVENT_ACCOUNT_SIGNED: u8 = 5;
pub(crate) const KIND_EVENT_ACCOUNT_RETIRED: u8 = 6;

#[derive(Debug)]
pub(crate) struct Frame {
    pub(crate) version: u16,
    pub(crate) kind: u8,
    pub(crate) body: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClientFailure {
    Transport,
    Protocol,
}

#[derive(Serialize)]
struct WireSignMessageRequest {
    request_id: RequestId,
    message_bytes: String,
    message_digest: MessageDigest,
    network: Network,
    context: String,
}

pub(crate) fn encode_sign_request(request: &SignMessageRequest) -> Result<Vec<u8>, ClientFailure> {
    let wire = WireSignMessageRequest {
        request_id: request.request_id().clone(),
        message_bytes: base64::engine::general_purpose::STANDARD.encode(request.message_bytes()),
        message_digest: request.message_digest(),
        network: request.network(),
        context: request.context().to_string(),
    };
    serde_json::to_vec(&wire).map_err(|_| ClientFailure::Protocol)
}

pub(crate) fn encode_get_identity_request_v2(
    request: &SignerGetIdentityRequestV2,
) -> Result<Vec<u8>, ClientFailure> {
    serde_json::to_vec(&SignerRequestV2::GetIdentity(request.clone()))
        .map_err(|_| ClientFailure::Protocol)
}

pub(crate) fn encode_sign_request_v2(
    request: &SignMessageRequestV2,
) -> Result<Vec<u8>, ClientFailure> {
    serde_json::to_vec(&SignerRequestV2::SignMessage(request.clone()))
        .map_err(|_| ClientFailure::Protocol)
}

pub(crate) fn encode_allocate_event_account_request(
    request: &SignerAllocateEventAccountRequest,
) -> Result<Vec<u8>, ClientFailure> {
    serde_json::to_vec(&SignerRequestV2::AllocateEventAccount(request.clone()))
        .map_err(|_| ClientFailure::Protocol)
}

pub(crate) fn encode_sign_event_account_request(
    request: &SignerSignEventAccountRequest,
) -> Result<Vec<u8>, ClientFailure> {
    serde_json::to_vec(&SignerRequestV2::SignEventAccountDigest(request.clone()))
        .map_err(|_| ClientFailure::Protocol)
}

pub(crate) fn encode_retire_event_account_request(
    request: &SignerRetireEventAccountRequest,
) -> Result<Vec<u8>, ClientFailure> {
    serde_json::to_vec(&SignerRequestV2::RetireEventAccount(request.clone()))
        .map_err(|_| ClientFailure::Protocol)
}

pub(crate) fn decode_response_v2(body: &[u8]) -> Result<SignerResponseV2, ClientFailure> {
    serde_json::from_slice(body).map_err(|_| ClientFailure::Protocol)
}

pub(crate) fn response_v2_kind(response: &SignerResponseV2) -> u8 {
    match response {
        SignerResponseV2::Identity(_) => KIND_IDENTITY,
        SignerResponseV2::Signed(_) => KIND_SIGNED,
        SignerResponseV2::Error(_) => KIND_ERROR,
        SignerResponseV2::EventAccountAllocated(_) => KIND_EVENT_ACCOUNT_ALLOCATED,
        SignerResponseV2::EventAccountSigned(_) => KIND_EVENT_ACCOUNT_SIGNED,
        SignerResponseV2::EventAccountRetired(_) => KIND_EVENT_ACCOUNT_RETIRED,
    }
}

pub(crate) fn write_frame<W: Write>(
    writer: &mut W,
    max_frame_bytes: u32,
    version: u16,
    kind: u8,
    body: &[u8],
) -> Result<(), ClientFailure> {
    let payload_len = 3usize
        .checked_add(body.len())
        .ok_or(ClientFailure::Protocol)?;
    if payload_len > max_frame_bytes as usize || payload_len > u32::MAX as usize {
        return Err(ClientFailure::Protocol);
    }
    writer
        .write_all(&(payload_len as u32).to_be_bytes())
        .map_err(|_| ClientFailure::Transport)?;
    writer
        .write_all(&version.to_be_bytes())
        .and_then(|_| writer.write_all(&[kind]))
        .and_then(|_| writer.write_all(body))
        .and_then(|_| writer.flush())
        .map_err(|_| ClientFailure::Transport)
}

pub(crate) fn read_frame<R: Read>(
    reader: &mut R,
    max_frame_bytes: u32,
) -> Result<Frame, ClientFailure> {
    let mut length_bytes = [0u8; 4];
    reader
        .read_exact(&mut length_bytes)
        .map_err(|_| ClientFailure::Transport)?;
    let payload_len = u32::from_be_bytes(length_bytes);
    if payload_len < 3 || payload_len > max_frame_bytes {
        return Err(ClientFailure::Protocol);
    }
    let mut payload = vec![0u8; payload_len as usize];
    reader
        .read_exact(&mut payload)
        .map_err(|_| ClientFailure::Transport)?;
    let version = u16::from_be_bytes([payload[0], payload[1]]);
    let kind = payload[2];
    let body = payload[3..].to_vec();
    Ok(Frame {
        version,
        kind,
        body,
    })
}
