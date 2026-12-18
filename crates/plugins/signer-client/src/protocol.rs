//! Sign-socket wire framing.
//!
//! Every frame is a 4-byte big-endian payload length followed by a payload
//! containing a 2-byte big-endian protocol version, a 1-byte message kind and
//! the body bytes. The version is negotiated per request/response pair: both
//! sides accept only version 1. The sign socket carries only `GetIdentity` and
//! `SignMessage`; no unlock, lock, passphrase or key-path message exists here.

use std::io::{Read, Write};

use base64::Engine as _;
use kamino_agent_data::shapes::{Network, RequestId};
use kamino_agent_data::signer::SignMessageRequest;
use kamino_agent_data::write::MessageDigest;
use serde::Serialize;

pub(crate) const FRAME_VERSION: u16 = 1;
pub(crate) const KIND_GET_IDENTITY: u8 = 1;
pub(crate) const KIND_SIGN_MESSAGE: u8 = 2;
pub(crate) const KIND_IDENTITY: u8 = 1;
pub(crate) const KIND_SIGNED: u8 = 2;
pub(crate) const KIND_ERROR: u8 = 3;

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
