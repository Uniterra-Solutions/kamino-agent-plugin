//! Signer Host socket servers and control clients.
//!
//! The sign socket accepts only `GetIdentity` and `SignMessage`; the control
//! socket accepts only `Unlock`, `Lock` and `Status`. Both use Unix domain
//! sockets in 0700 directories with 0600 socket files and peer UID checks.
//!
//! Frame version 1 remains the frozen single-key Solana wire contract. Frame
//! version 2 carries the versioned `SignerRequestV2`/`SignerResponseV2` JSON
//! envelopes on the sign socket and explicit slot-tagged control frames on
//! the control socket.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use uniclaviger_data::bridge::{BridgeTransferId, BridgeWriteStep};
use uniclaviger_data::shapes::{Network, RequestId, SafeErrorCode};
use uniclaviger_data::signer::{
    SignMessageRequest, SignMessageRequestV2, SignatureScheme, SignerAllocateEventAccountRequest,
    SignerCapability, SignerChain, SignerEventAccountCapability, SignerEventAccountHandle,
    SignerGetIdentityRequestV2, SignerKeySlot, SignerProtocolError, SignerProvider, SignerResponse,
    SignerResponseV2, SignerRetireEventAccountRequest, SignerSignEventAccountRequest,
    SignerSlotIdentity, SignerSlotPublicIdentity, SignerState,
};
use uniclaviger_data::write::{MessageDigest, SignerPublicKey, SignerSocketPath, WriteErrorCode};
use uniclaviger_openssl_signer::{ControlResponse, PassphraseBytes, harden_process};
use zeroize::Zeroizing;

use crate::engine::{LockReason, SignerEngine, SignerHostConfig};
use crate::host_internal::{
    PollSet, bind_private_socket, effective_uid, ensure_private_dir, install_signal_handlers,
    peer_uid, read_passphrase_from_fd, read_passphrase_from_tty, remove_socket, signal_received,
};

/// Sign-socket frame version implemented by the frozen v1 wire contract.
pub const SIGN_FRAME_VERSION: u16 = 1;
/// Sign-socket frame version for the explicit-slot v2 envelope protocol.
pub const SIGN_FRAME_VERSION_V2: u16 = 2;
/// Sign-socket request kinds.
pub const SIGN_KIND_GET_IDENTITY: u8 = 1;
pub const SIGN_KIND_SIGN_MESSAGE: u8 = 2;
pub const SIGN_KIND_ALLOCATE_EVENT_ACCOUNT: u8 = 3;
pub const SIGN_KIND_SIGN_EVENT_ACCOUNT: u8 = 4;
pub const SIGN_KIND_RETIRE_EVENT_ACCOUNT: u8 = 5;
/// Sign-socket response kinds.
pub const SIGN_KIND_IDENTITY: u8 = 1;
pub const SIGN_KIND_SIGNED: u8 = 2;
pub const SIGN_KIND_ERROR: u8 = 3;
pub const SIGN_KIND_EVENT_ACCOUNT_ALLOCATED: u8 = 4;
pub const SIGN_KIND_EVENT_ACCOUNT_SIGNED: u8 = 5;
pub const SIGN_KIND_EVENT_ACCOUNT_RETIRED: u8 = 6;
/// Control-socket request/response kinds use a distinct namespace so a control
/// frame can never be accepted by the sign socket and vice versa.
pub const CONTROL_FRAME_VERSION: u16 = 1;
/// Slot-tagged control frame version (explicit slot unlock/lock/status).
pub const CONTROL_FRAME_VERSION_V2: u16 = 2;
pub const CONTROL_KIND_UNLOCK: u8 = 0x81;
pub const CONTROL_KIND_LOCK: u8 = 0x82;
pub const CONTROL_KIND_STATUS: u8 = 0x83;
pub const CONTROL_KIND_UNLOCKED: u8 = 0x81;
pub const CONTROL_KIND_LOCKED: u8 = 0x82;
pub const CONTROL_KIND_STATUS_RESPONSE: u8 = 0x83;
pub const CONTROL_KIND_ERROR: u8 = 0x84;
/// Fixed frame cap for control messages.
pub const CONTROL_MAX_FRAME_BYTES: u32 = 4_096;
const DEFAULT_CONTROL_TIMEOUT_SECS: u64 = 5;
const SLOT_TAG_SOLANA_ED25519: u8 = 1;
const SLOT_TAG_EVM_ECDSA: u8 = 2;

/// Slot-aware control protocol error. Write errors keep the frozen codes;
/// protocol errors keep the structured signer protocol codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "code", rename_all = "snake_case")]
pub enum SlotControlError {
    Write(WriteErrorCode),
    Protocol(SignerProtocolError),
}

impl SlotControlError {
    pub const fn as_str(self) -> &'static str {
        match self {
            SlotControlError::Write(code) => code.as_str(),
            SlotControlError::Protocol(error) => error.as_str(),
        }
    }
}

impl std::fmt::Display for SlotControlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Slot-aware control response carrying only public slot identity and state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotControlResponse {
    Unlocked(SignerSlotIdentity),
    Locked(SignerSlotIdentity),
    Status(SignerSlotIdentity),
    Error(SlotControlError),
}

#[derive(Debug)]
enum FrameError {
    Io,
    Protocol,
}

fn read_frame<R: Read>(
    reader: &mut R,
    max_frame_bytes: u32,
) -> Result<(u16, u8, Zeroizing<Vec<u8>>), FrameError> {
    let mut length_bytes = [0u8; 4];
    reader
        .read_exact(&mut length_bytes)
        .map_err(|_| FrameError::Io)?;
    let payload_len = u32::from_be_bytes(length_bytes);
    if payload_len < 3 || payload_len > max_frame_bytes {
        return Err(FrameError::Protocol);
    }
    let mut payload = Zeroizing::new(vec![0u8; payload_len as usize]);
    reader
        .read_exact(&mut payload)
        .map_err(|_| FrameError::Io)?;
    let version = u16::from_be_bytes([payload[0], payload[1]]);
    let kind = payload[2];
    let body = Zeroizing::new(payload.split_off(3));
    Ok((version, kind, body))
}

fn write_frame<W: Write>(
    writer: &mut W,
    max_frame_bytes: u32,
    version: u16,
    kind: u8,
    body: &[u8],
) -> Result<(), FrameError> {
    let payload_len = 3usize.checked_add(body.len()).ok_or(FrameError::Protocol)?;
    if payload_len > max_frame_bytes as usize || payload_len > u32::MAX as usize {
        return Err(FrameError::Protocol);
    }
    writer
        .write_all(&(payload_len as u32).to_be_bytes())
        .and_then(|_| writer.write_all(&version.to_be_bytes()))
        .and_then(|_| writer.write_all(&[kind]))
        .and_then(|_| writer.write_all(body))
        .and_then(|_| writer.flush())
        .map_err(|_| FrameError::Io)
}

#[derive(Serialize, Deserialize)]
struct WireSignMessageRequest {
    request_id: RequestId,
    message_bytes: String,
    message_digest: MessageDigest,
    network: Network,
    context: String,
}

fn decode_sign_request(body: &[u8]) -> Result<SignMessageRequest, WriteErrorCode> {
    let wire: WireSignMessageRequest =
        serde_json::from_slice(body).map_err(|_| WriteErrorCode::ContractViolation)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(wire.message_bytes.as_bytes())
        .map_err(|_| WriteErrorCode::ContractViolation)?;
    SignMessageRequest::new(
        wire.request_id,
        bytes,
        wire.message_digest,
        wire.network,
        wire.context,
    )
    .map_err(|error| match error.code {
        SafeErrorCode::UnsupportedSource => WriteErrorCode::UnsupportedNetwork,
        _ => WriteErrorCode::ContractViolation,
    })
}

fn encode_error(code: WriteErrorCode) -> Vec<u8> {
    serde_json::to_vec(&code).unwrap_or_else(|_| b"\"ContractViolation\"".to_vec())
}

fn write_sign_error(
    stream: &mut UnixStream,
    max_frame_bytes: u32,
    code: WriteErrorCode,
) -> Result<(), FrameError> {
    write_frame(
        stream,
        max_frame_bytes,
        SIGN_FRAME_VERSION,
        SIGN_KIND_ERROR,
        &encode_error(code),
    )
}

fn write_sign_response_v2(
    stream: &mut UnixStream,
    max_frame_bytes: u32,
    response: &SignerResponseV2,
) -> Result<(), FrameError> {
    let kind = match response {
        SignerResponseV2::Identity(_) => SIGN_KIND_IDENTITY,
        SignerResponseV2::Signed(_) => SIGN_KIND_SIGNED,
        SignerResponseV2::Error(_) => SIGN_KIND_ERROR,
        SignerResponseV2::EventAccountAllocated(_) => SIGN_KIND_EVENT_ACCOUNT_ALLOCATED,
        SignerResponseV2::EventAccountSigned(_) => SIGN_KIND_EVENT_ACCOUNT_SIGNED,
        SignerResponseV2::EventAccountRetired(_) => SIGN_KIND_EVENT_ACCOUNT_RETIRED,
    };
    let body = serde_json::to_vec(response).map_err(|_| FrameError::Protocol)?;
    write_frame(stream, max_frame_bytes, SIGN_FRAME_VERSION_V2, kind, &body)
}

fn write_control_error(stream: &mut UnixStream, code: WriteErrorCode) -> Result<(), FrameError> {
    write_frame(
        stream,
        CONTROL_MAX_FRAME_BYTES,
        CONTROL_FRAME_VERSION,
        CONTROL_KIND_ERROR,
        &encode_error(code),
    )
}

fn write_control_error_v2(
    stream: &mut UnixStream,
    error: SlotControlError,
) -> Result<(), FrameError> {
    let body = serde_json::to_vec(&error)
        .unwrap_or_else(|_| b"{\"kind\":\"write\",\"code\":\"ContractViolation\"}".to_vec());
    write_frame(
        stream,
        CONTROL_MAX_FRAME_BYTES,
        CONTROL_FRAME_VERSION_V2,
        CONTROL_KIND_ERROR,
        &body,
    )
}

fn write_control_identity_v2(
    stream: &mut UnixStream,
    kind: u8,
    identity: &SignerSlotIdentity,
) -> Result<(), FrameError> {
    let body = serde_json::to_vec(identity).map_err(|_| FrameError::Protocol)?;
    write_frame(
        stream,
        CONTROL_MAX_FRAME_BYTES,
        CONTROL_FRAME_VERSION_V2,
        kind,
        &body,
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum SignerRequestV2Wire {
    GetIdentity(SignerGetIdentityRequestV2Wire),
    SignMessage(SignMessageRequestV2Wire),
    AllocateEventAccount(SignerAllocateEventAccountRequestWire),
    SignEventAccountDigest(SignerSignEventAccountRequestWire),
    RetireEventAccount(SignerRetireEventAccountRequestWire),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerGetIdentityRequestV2Wire {
    protocol_version: u16,
    slot: SignerKeySlot,
    capability: SignerCapability,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignMessageRequestV2Wire {
    protocol_version: u16,
    request_id: RequestId,
    message_bytes: Vec<u8>,
    message_digest: MessageDigest,
    chain: SignerChain,
    slot: SignerKeySlot,
    scheme: SignatureScheme,
    capability: SignerCapability,
    expected_public_identity: SignerSlotPublicIdentity,
    context: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerAllocateEventAccountRequestWire {
    protocol_version: u16,
    transfer_id: BridgeTransferId,
    step: BridgeWriteStep,
    chain: SignerChain,
    capability: SignerEventAccountCapability,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerSignEventAccountRequestWire {
    protocol_version: u16,
    request_id: RequestId,
    handle: SignerEventAccountHandle,
    transfer_id: BridgeTransferId,
    step: BridgeWriteStep,
    chain: SignerChain,
    capability: SignerEventAccountCapability,
    event_public_key: SignerPublicKey,
    message_bytes: Vec<u8>,
    message_digest: MessageDigest,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerRetireEventAccountRequestWire {
    protocol_version: u16,
    handle: SignerEventAccountHandle,
    transfer_id: BridgeTransferId,
    step: BridgeWriteStep,
    chain: SignerChain,
    capability: SignerEventAccountCapability,
    event_public_key: SignerPublicKey,
}

enum DecodedRequestV2 {
    GetIdentity(SignerGetIdentityRequestV2),
    SignMessage(SignMessageRequestV2),
    AllocateEventAccount(SignerAllocateEventAccountRequest),
    SignEventAccountDigest(SignerSignEventAccountRequest),
    RetireEventAccount(SignerRetireEventAccountRequest),
}

fn decode_request_v2(kind: u8, body: &[u8]) -> Result<DecodedRequestV2, SignerProtocolError> {
    let wire: SignerRequestV2Wire =
        serde_json::from_slice(body).map_err(|_| SignerProtocolError::InvalidRequest)?;
    match (kind, wire) {
        (SIGN_KIND_GET_IDENTITY, SignerRequestV2Wire::GetIdentity(wire)) => {
            let request =
                SignerGetIdentityRequestV2::new(wire.protocol_version, wire.slot, wire.capability)?;
            Ok(DecodedRequestV2::GetIdentity(request))
        }
        (SIGN_KIND_SIGN_MESSAGE, SignerRequestV2Wire::SignMessage(wire)) => {
            let request = SignMessageRequestV2::new(
                wire.protocol_version,
                wire.request_id,
                wire.message_bytes,
                wire.message_digest,
                wire.chain,
                wire.slot,
                wire.scheme,
                wire.capability,
                wire.expected_public_identity,
                wire.context,
            )?;
            Ok(DecodedRequestV2::SignMessage(request))
        }
        (SIGN_KIND_ALLOCATE_EVENT_ACCOUNT, SignerRequestV2Wire::AllocateEventAccount(wire)) => {
            let request = SignerAllocateEventAccountRequest::new(
                wire.protocol_version,
                wire.transfer_id,
                wire.step,
                wire.chain,
                wire.capability,
            )?;
            Ok(DecodedRequestV2::AllocateEventAccount(request))
        }
        (SIGN_KIND_SIGN_EVENT_ACCOUNT, SignerRequestV2Wire::SignEventAccountDigest(wire)) => {
            let request = SignerSignEventAccountRequest::new(
                wire.protocol_version,
                wire.request_id,
                wire.handle,
                wire.transfer_id,
                wire.step,
                wire.chain,
                wire.capability,
                wire.event_public_key,
                wire.message_bytes,
                wire.message_digest,
            )?;
            Ok(DecodedRequestV2::SignEventAccountDigest(request))
        }
        (SIGN_KIND_RETIRE_EVENT_ACCOUNT, SignerRequestV2Wire::RetireEventAccount(wire)) => {
            let request = SignerRetireEventAccountRequest::new(
                wire.protocol_version,
                wire.handle,
                wire.transfer_id,
                wire.step,
                wire.chain,
                wire.capability,
                wire.event_public_key,
            )?;
            Ok(DecodedRequestV2::RetireEventAccount(request))
        }
        _ => Err(SignerProtocolError::InvalidRequest),
    }
}

fn handle_sign_connection_v1(
    mut stream: &mut UnixStream,
    engine: &mut SignerEngine,
    now_ms: u64,
    max_frame_bytes: u32,
    kind: u8,
    body: &Zeroizing<Vec<u8>>,
) {
    match kind {
        SIGN_KIND_GET_IDENTITY => {
            if !body.is_empty() {
                let _ = write_sign_error(
                    &mut stream,
                    max_frame_bytes,
                    WriteErrorCode::ContractViolation,
                );
                return;
            }
            match engine.identity() {
                Ok(identity) => {
                    if let Ok(encoded) = serde_json::to_vec(&identity) {
                        let _ = write_frame(
                            &mut stream,
                            max_frame_bytes,
                            SIGN_FRAME_VERSION,
                            SIGN_KIND_IDENTITY,
                            &encoded,
                        );
                    }
                }
                Err(code) => {
                    let _ = write_sign_error(&mut stream, max_frame_bytes, code);
                }
            }
        }
        SIGN_KIND_SIGN_MESSAGE => {
            let request = match decode_sign_request(body) {
                Ok(request) => request,
                Err(code) => {
                    let _ = write_sign_error(&mut stream, max_frame_bytes, code);
                    return;
                }
            };
            match engine.sign(&request, now_ms) {
                SignerResponse::Signed(signed) => {
                    if let Ok(encoded) = serde_json::to_vec(&signed) {
                        let _ = write_frame(
                            &mut stream,
                            max_frame_bytes,
                            SIGN_FRAME_VERSION,
                            SIGN_KIND_SIGNED,
                            &encoded,
                        );
                    }
                }
                SignerResponse::Error(code) => {
                    let _ = write_sign_error(&mut stream, max_frame_bytes, code);
                }
                SignerResponse::Identity(_) => {
                    let _ = write_sign_error(
                        &mut stream,
                        max_frame_bytes,
                        WriteErrorCode::ContractViolation,
                    );
                }
            }
        }
        _ => {
            let _ = write_sign_error(
                &mut stream,
                max_frame_bytes,
                WriteErrorCode::ContractViolation,
            );
        }
    }
}

fn handle_sign_connection_v2(
    mut stream: &mut UnixStream,
    engine: &mut SignerEngine,
    now_ms: u64,
    max_frame_bytes: u32,
    kind: u8,
    body: &Zeroizing<Vec<u8>>,
) {
    let response = match decode_request_v2(kind, body) {
        Ok(DecodedRequestV2::GetIdentity(request)) => match engine.slot_identity(request.slot()) {
            Ok(identity) => SignerResponseV2::Identity(identity),
            Err(error) => SignerResponseV2::Error(error),
        },
        Ok(DecodedRequestV2::SignMessage(request)) => engine.sign_v2(&request, now_ms),
        Ok(DecodedRequestV2::AllocateEventAccount(request)) => {
            engine.allocate_event_account(&request, now_ms)
        }
        Ok(DecodedRequestV2::SignEventAccountDigest(request)) => {
            engine.sign_event_account(&request, now_ms)
        }
        Ok(DecodedRequestV2::RetireEventAccount(request)) => {
            engine.retire_event_account(&request, now_ms)
        }
        Err(error) => SignerResponseV2::Error(error),
    };
    let _ = write_sign_response_v2(&mut stream, max_frame_bytes, &response);
}

fn handle_sign_connection(
    mut stream: UnixStream,
    engine: &mut SignerEngine,
    now_ms: u64,
    timeout: Duration,
) {
    let max_frame_bytes = engine.config().max_frame_bytes();
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let (version, kind, body) = match read_frame(&mut stream, max_frame_bytes) {
        Ok(frame) => frame,
        Err(FrameError::Protocol) => {
            let _ = write_sign_error(
                &mut stream,
                max_frame_bytes,
                WriteErrorCode::ContractViolation,
            );
            return;
        }
        Err(FrameError::Io) => return,
    };
    match version {
        SIGN_FRAME_VERSION => {
            handle_sign_connection_v1(&mut stream, engine, now_ms, max_frame_bytes, kind, &body);
        }
        SIGN_FRAME_VERSION_V2 => {
            handle_sign_connection_v2(&mut stream, engine, now_ms, max_frame_bytes, kind, &body);
        }
        _ => {
            let _ = write_sign_error(
                &mut stream,
                max_frame_bytes,
                WriteErrorCode::ContractViolation,
            );
        }
    }
}

fn decode_slot_tag(tag: u8) -> Option<SignerKeySlot> {
    match tag {
        SLOT_TAG_SOLANA_ED25519 => Some(SignerKeySlot::SolanaEd25519),
        SLOT_TAG_EVM_ECDSA => Some(SignerKeySlot::EvmEcdsa),
        _ => None,
    }
}

fn slot_tag(slot: SignerKeySlot) -> u8 {
    match slot {
        SignerKeySlot::SolanaEd25519 => SLOT_TAG_SOLANA_ED25519,
        SignerKeySlot::EvmEcdsa => SLOT_TAG_EVM_ECDSA,
    }
}

fn handle_control_connection_v1(
    mut stream: &mut UnixStream,
    engine: &mut SignerEngine,
    now_ms: u64,
    kind: u8,
    body: &Zeroizing<Vec<u8>>,
) {
    let response = match kind {
        CONTROL_KIND_UNLOCK => {
            let passphrase = match PassphraseBytes::from_bytes(body) {
                Ok(value) => value,
                Err(_) => {
                    let _ = write_control_error(&mut stream, WriteErrorCode::UnlockFailed);
                    return;
                }
            };
            // The frame body was held in a Zeroizing buffer and is cleared on drop.
            engine.unlock(passphrase, now_ms)
        }
        CONTROL_KIND_LOCK => {
            if !body.is_empty() {
                let _ = write_control_error(&mut stream, WriteErrorCode::ContractViolation);
                return;
            }
            engine.lock(now_ms, LockReason::Explicit)
        }
        CONTROL_KIND_STATUS => {
            if !body.is_empty() {
                let _ = write_control_error(&mut stream, WriteErrorCode::ContractViolation);
                return;
            }
            ControlResponse::Status {
                locked: engine.is_locked(),
            }
        }
        _ => {
            let _ = write_control_error(&mut stream, WriteErrorCode::ContractViolation);
            return;
        }
    };
    match response {
        ControlResponse::Unlocked => {
            let _ = write_frame(
                &mut stream,
                CONTROL_MAX_FRAME_BYTES,
                CONTROL_FRAME_VERSION,
                CONTROL_KIND_UNLOCKED,
                &[],
            );
        }
        ControlResponse::Locked => {
            let _ = write_frame(
                &mut stream,
                CONTROL_MAX_FRAME_BYTES,
                CONTROL_FRAME_VERSION,
                CONTROL_KIND_LOCKED,
                &[],
            );
        }
        ControlResponse::Status { locked } => {
            let body = [u8::from(locked)];
            let _ = write_frame(
                &mut stream,
                CONTROL_MAX_FRAME_BYTES,
                CONTROL_FRAME_VERSION,
                CONTROL_KIND_STATUS_RESPONSE,
                &body,
            );
        }
        ControlResponse::Error(code) => {
            let _ = write_control_error(&mut stream, code);
        }
    }
}

fn handle_control_connection_v2(
    mut stream: &mut UnixStream,
    engine: &mut SignerEngine,
    now_ms: u64,
    kind: u8,
    body: &Zeroizing<Vec<u8>>,
) {
    match kind {
        CONTROL_KIND_UNLOCK => {
            let Some(&tag) = body.first() else {
                let _ = write_control_error_v2(
                    &mut stream,
                    SlotControlError::Write(WriteErrorCode::ContractViolation),
                );
                return;
            };
            let Some(slot) = decode_slot_tag(tag) else {
                let _ = write_control_error_v2(
                    &mut stream,
                    SlotControlError::Write(WriteErrorCode::ContractViolation),
                );
                return;
            };
            let passphrase = match PassphraseBytes::from_bytes(&body[1..]) {
                Ok(value) => value,
                Err(_) => {
                    let _ = write_control_error_v2(
                        &mut stream,
                        SlotControlError::Write(WriteErrorCode::UnlockFailed),
                    );
                    return;
                }
            };
            match engine.unlock_slot(slot, passphrase, now_ms) {
                Ok(ControlResponse::Unlocked) => match engine.slot_identity(slot) {
                    Ok(identity) => {
                        let _ = write_control_identity_v2(
                            &mut stream,
                            CONTROL_KIND_UNLOCKED,
                            &identity,
                        );
                    }
                    Err(error) => {
                        let _ =
                            write_control_error_v2(&mut stream, SlotControlError::Protocol(error));
                    }
                },
                Ok(ControlResponse::Error(code)) => {
                    let _ = write_control_error_v2(&mut stream, SlotControlError::Write(code));
                }
                Ok(ControlResponse::Locked | ControlResponse::Status { .. }) => {
                    let _ = write_control_error_v2(
                        &mut stream,
                        SlotControlError::Write(WriteErrorCode::ContractViolation),
                    );
                }
                Err(error) => {
                    let _ = write_control_error_v2(&mut stream, SlotControlError::Protocol(error));
                }
            }
        }
        CONTROL_KIND_LOCK => {
            if body.len() != 1 {
                let _ = write_control_error_v2(
                    &mut stream,
                    SlotControlError::Write(WriteErrorCode::ContractViolation),
                );
                return;
            }
            let Some(slot) = decode_slot_tag(body[0]) else {
                let _ = write_control_error_v2(
                    &mut stream,
                    SlotControlError::Write(WriteErrorCode::ContractViolation),
                );
                return;
            };
            match engine.lock_slot(slot, now_ms, LockReason::Explicit) {
                Ok(ControlResponse::Locked) => match engine.slot_identity(slot) {
                    Ok(identity) => {
                        let _ =
                            write_control_identity_v2(&mut stream, CONTROL_KIND_LOCKED, &identity);
                    }
                    Err(error) => {
                        let _ =
                            write_control_error_v2(&mut stream, SlotControlError::Protocol(error));
                    }
                },
                Ok(_) => {
                    let _ = write_control_error_v2(
                        &mut stream,
                        SlotControlError::Write(WriteErrorCode::ContractViolation),
                    );
                }
                Err(error) => {
                    let _ = write_control_error_v2(&mut stream, SlotControlError::Protocol(error));
                }
            }
        }
        CONTROL_KIND_STATUS => {
            if body.len() != 1 {
                let _ = write_control_error_v2(
                    &mut stream,
                    SlotControlError::Write(WriteErrorCode::ContractViolation),
                );
                return;
            }
            let Some(slot) = decode_slot_tag(body[0]) else {
                let _ = write_control_error_v2(
                    &mut stream,
                    SlotControlError::Write(WriteErrorCode::ContractViolation),
                );
                return;
            };
            match engine.slot_identity(slot) {
                Ok(identity) => {
                    let _ = write_control_identity_v2(
                        &mut stream,
                        CONTROL_KIND_STATUS_RESPONSE,
                        &identity,
                    );
                }
                Err(error) => {
                    let _ = write_control_error_v2(&mut stream, SlotControlError::Protocol(error));
                }
            }
        }
        _ => {
            let _ = write_control_error_v2(
                &mut stream,
                SlotControlError::Write(WriteErrorCode::ContractViolation),
            );
        }
    }
}

fn handle_control_connection(
    mut stream: UnixStream,
    engine: &mut SignerEngine,
    now_ms: u64,
    timeout: Duration,
) {
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let (version, kind, body) = match read_frame(&mut stream, CONTROL_MAX_FRAME_BYTES) {
        Ok(frame) => frame,
        Err(FrameError::Protocol) => {
            let _ = write_control_error(&mut stream, WriteErrorCode::ContractViolation);
            return;
        }
        Err(FrameError::Io) => return,
    };
    match version {
        CONTROL_FRAME_VERSION => {
            handle_control_connection_v1(&mut stream, engine, now_ms, kind, &body);
        }
        CONTROL_FRAME_VERSION_V2 => {
            handle_control_connection_v2(&mut stream, engine, now_ms, kind, &body);
        }
        _ => {
            let _ = write_control_error(&mut stream, WriteErrorCode::ContractViolation);
        }
    }
}

/// Signer Host runtime `now` entry. The service samples one monotonic
/// elapsed-millisecond value from this single entry per timer or readiness
/// event and passes it to every consumer. This elapsed base is process-local
/// and is never subtracted from the CLI Host wall-clock timestamp base.
struct RuntimeNow {
    start: Instant,
}

impl RuntimeNow {
    fn start() -> Self {
        Self {
            start: Instant::now(),
        }
    }

    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
}

struct SocketCleanup {
    sign: String,
    control: String,
}

impl Drop for SocketCleanup {
    fn drop(&mut self) {
        remove_socket(Path::new(&self.sign));
        remove_socket(Path::new(&self.control));
    }
}

fn flush_audit(engine: &SignerEngine, printed: &mut usize) {
    let events = engine.audit_events();
    while *printed < events.len() {
        let event = &events[*printed];
        if event.is_event_account() {
            eprintln!(
                "audit event={} time_ms={} detail={} capability=event_account",
                event.event(),
                event.time_ms(),
                event.detail()
            );
        } else {
            eprintln!(
                "audit event={} time_ms={} detail={} slot={}",
                event.event(),
                event.time_ms(),
                event.detail(),
                event.slot().as_str()
            );
        }
        *printed += 1;
    }
}

/// Run the independent Signer Host `serve` loop. Returns after a SIGTERM or
/// SIGINT has locked every configured slot and removed both sockets.
pub fn serve(config: SignerHostConfig) -> Result<(), WriteErrorCode> {
    config.validate()?;
    if config.provider() != SignerProvider::OpenSsl {
        return Err(WriteErrorCode::HardwareSignerUnavailable);
    }
    harden_process()?;
    install_signal_handlers();
    let sign_socket = config.sign_socket().as_str().to_string();
    let control_socket = config.control_socket().as_str().to_string();
    // Validate directory privacy and key file metadata before binding.
    ensure_private_dir(Path::new(&sign_socket))?;
    ensure_private_dir(Path::new(&control_socket))?;
    let runtime = RuntimeNow::start();
    let mut engine = SignerEngine::new(config.clone(), 0)?;
    let sign_listener = bind_private_socket(Path::new(&sign_socket))?;
    let control_listener = match bind_private_socket(Path::new(&control_socket)) {
        Ok(listener) => listener,
        Err(error) => {
            remove_socket(Path::new(&sign_socket));
            return Err(error);
        }
    };
    let _cleanup = SocketCleanup {
        sign: sign_socket,
        control: control_socket,
    };
    use std::os::fd::AsRawFd;
    let sign_fd = sign_listener.as_raw_fd();
    let control_fd = control_listener.as_raw_fd();
    let socket_timeout = Duration::from_secs(config.socket_timeout_secs());
    let mut printed_audit = 0usize;

    println!("uniclaviger-signer ready");
    let _ = std::io::stdout().flush();

    loop {
        let now_ms = runtime.now_ms();
        engine.tick(now_ms);
        flush_audit(&engine, &mut printed_audit);
        if signal_received() {
            engine.lock_all(now_ms, LockReason::ProcessEnd);
            flush_audit(&engine, &mut printed_audit);
            break;
        }
        let timeout_ms = match engine.earliest_idle_deadline_ms() {
            Some(deadline) if engine.any_unlocked() => {
                let remaining = deadline.saturating_sub(now_ms);
                remaining.min(100) as i32
            }
            _ => 100,
        };
        let (sign_ready, control_ready) = PollSet::wait(sign_fd, control_fd, timeout_ms.max(1))?;
        if !sign_ready && !control_ready {
            continue;
        }
        let now_ms = runtime.now_ms();
        if sign_ready {
            loop {
                match sign_listener.accept() {
                    Ok((stream, _)) => {
                        if peer_uid(&stream) != Some(effective_uid()) {
                            eprintln!("audit event=peer_rejected");
                            continue;
                        }
                        // Accepted sockets may inherit non-blocking mode from the
                        // listening socket; force blocking so timeouts apply to reads.
                        if stream.set_nonblocking(false).is_err() {
                            continue;
                        }
                        handle_sign_connection(stream, &mut engine, now_ms, socket_timeout);
                        flush_audit(&engine, &mut printed_audit);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        }
        if control_ready {
            loop {
                match control_listener.accept() {
                    Ok((stream, _)) => {
                        if peer_uid(&stream) != Some(effective_uid()) {
                            eprintln!("audit event=peer_rejected");
                            continue;
                        }
                        if stream.set_nonblocking(false).is_err() {
                            continue;
                        }
                        handle_control_connection(stream, &mut engine, now_ms, socket_timeout);
                        flush_audit(&engine, &mut printed_audit);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        }
    }
    Ok(())
}

fn control_roundtrip(
    socket: &SignerSocketPath,
    kind: u8,
    body: &[u8],
) -> Result<(u8, Zeroizing<Vec<u8>>), WriteErrorCode> {
    let timeout = Duration::from_secs(DEFAULT_CONTROL_TIMEOUT_SECS);
    let mut stream =
        UnixStream::connect(socket.as_str()).map_err(|_| WriteErrorCode::SignerUnavailable)?;
    stream
        .set_read_timeout(Some(timeout))
        .and_then(|_| stream.set_write_timeout(Some(timeout)))
        .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    write_frame(
        &mut stream,
        CONTROL_MAX_FRAME_BYTES,
        CONTROL_FRAME_VERSION,
        kind,
        body,
    )
    .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    let (version, response_kind, response_body) = read_frame(&mut stream, CONTROL_MAX_FRAME_BYTES)
        .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    if version != CONTROL_FRAME_VERSION {
        return Err(WriteErrorCode::ContractViolation);
    }
    if response_kind == CONTROL_KIND_ERROR {
        let code: WriteErrorCode = serde_json::from_slice(&response_body)
            .map_err(|_| WriteErrorCode::ContractViolation)?;
        return Err(code);
    }
    Ok((response_kind, response_body))
}

fn decode_control_response(
    kind: u8,
    body: &Zeroizing<Vec<u8>>,
) -> Result<ControlResponse, WriteErrorCode> {
    match kind {
        CONTROL_KIND_UNLOCKED => Ok(ControlResponse::Unlocked),
        CONTROL_KIND_LOCKED => Ok(ControlResponse::Locked),
        CONTROL_KIND_STATUS_RESPONSE => {
            if body.len() != 1 || body[0] > 1 {
                return Err(WriteErrorCode::ContractViolation);
            }
            Ok(ControlResponse::Status {
                locked: body[0] == 1,
            })
        }
        _ => Err(WriteErrorCode::ContractViolation),
    }
}

/// Send one legacy v1 `Unlock` frame to the control socket (Solana slot only).
/// Passphrase entry is either an inherited numeric fd or `/dev/tty` with echo
/// disabled; the passphrase is never accepted as a CLI argument, environment
/// variable or file argument.
pub fn unlock_command(
    control_socket: &SignerSocketPath,
    passphrase_fd: Option<i32>,
) -> Result<ControlResponse, WriteErrorCode> {
    let mut raw = match passphrase_fd {
        Some(fd) => read_passphrase_from_fd(fd)?,
        None => read_passphrase_from_tty()?,
    };
    let passphrase = PassphraseBytes::from_bytes(&raw).map_err(|_| WriteErrorCode::UnlockFailed)?;
    raw.clear();
    drop(raw);
    let response = send_unlock(control_socket, passphrase)?;
    Ok(response)
}

fn send_unlock(
    control_socket: &SignerSocketPath,
    passphrase: PassphraseBytes,
) -> Result<ControlResponse, WriteErrorCode> {
    let result = control_roundtrip(control_socket, CONTROL_KIND_UNLOCK, passphrase.as_bytes());
    // PassphraseBytes Drop zeroizes the buffer immediately after the send.
    drop(passphrase);
    let (kind, body) = result?;
    decode_control_response(kind, &body)
}

/// Send one legacy v1 `Lock` frame to the control socket (Solana slot only).
pub fn lock_command(control_socket: &SignerSocketPath) -> Result<ControlResponse, WriteErrorCode> {
    let (kind, body) = control_roundtrip(control_socket, CONTROL_KIND_LOCK, &[])?;
    decode_control_response(kind, &body)
}

/// Send one legacy v1 `Status` frame to the control socket (Solana slot only).
pub fn status_command(
    control_socket: &SignerSocketPath,
) -> Result<ControlResponse, WriteErrorCode> {
    let (kind, body) = control_roundtrip(control_socket, CONTROL_KIND_STATUS, &[])?;
    decode_control_response(kind, &body)
}

enum V2ControlReply {
    Reply(u8, Zeroizing<Vec<u8>>),
    Error(SlotControlError),
}

fn control_roundtrip_v2(
    socket: &SignerSocketPath,
    kind: u8,
    body: &[u8],
) -> Result<V2ControlReply, WriteErrorCode> {
    let timeout = Duration::from_secs(DEFAULT_CONTROL_TIMEOUT_SECS);
    let mut stream =
        UnixStream::connect(socket.as_str()).map_err(|_| WriteErrorCode::SignerUnavailable)?;
    stream
        .set_read_timeout(Some(timeout))
        .and_then(|_| stream.set_write_timeout(Some(timeout)))
        .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    write_frame(
        &mut stream,
        CONTROL_MAX_FRAME_BYTES,
        CONTROL_FRAME_VERSION_V2,
        kind,
        body,
    )
    .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    let (version, response_kind, response_body) = read_frame(&mut stream, CONTROL_MAX_FRAME_BYTES)
        .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    if version != CONTROL_FRAME_VERSION_V2 {
        return Err(WriteErrorCode::ContractViolation);
    }
    if response_kind == CONTROL_KIND_ERROR {
        let error: SlotControlError = serde_json::from_slice(&response_body)
            .map_err(|_| WriteErrorCode::ContractViolation)?;
        return Ok(V2ControlReply::Error(error));
    }
    Ok(V2ControlReply::Reply(response_kind, response_body))
}

fn decode_slot_identity(body: &Zeroizing<Vec<u8>>) -> Result<SignerSlotIdentity, WriteErrorCode> {
    serde_json::from_slice(body).map_err(|_| WriteErrorCode::ContractViolation)
}

/// Send one v2 slot-tagged `Unlock` frame for the explicit `slot`. A missing
/// slot fails with `UnsupportedCapability`; unlocking one slot never grants
/// the other slot's capability.
pub fn unlock_slot_command(
    control_socket: &SignerSocketPath,
    slot: SignerKeySlot,
    passphrase_fd: Option<i32>,
) -> Result<SlotControlResponse, WriteErrorCode> {
    let mut raw = match passphrase_fd {
        Some(fd) => read_passphrase_from_fd(fd)?,
        None => read_passphrase_from_tty()?,
    };
    let passphrase = PassphraseBytes::from_bytes(&raw).map_err(|_| WriteErrorCode::UnlockFailed)?;
    raw.clear();
    drop(raw);
    let mut body = Zeroizing::new(Vec::with_capacity(1 + passphrase.len()));
    body.push(slot_tag(slot));
    body.extend_from_slice(passphrase.as_bytes());
    let result = control_roundtrip_v2(control_socket, CONTROL_KIND_UNLOCK, &body);
    drop(passphrase);
    drop(body);
    match result? {
        V2ControlReply::Error(error) => Ok(SlotControlResponse::Error(error)),
        V2ControlReply::Reply(kind, response_body) => {
            if kind != CONTROL_KIND_UNLOCKED {
                return Err(WriteErrorCode::ContractViolation);
            }
            let identity = decode_slot_identity(&response_body)?;
            if identity.slot() != slot || identity.unlock_state() != SignerState::Unlocked {
                return Err(WriteErrorCode::ContractViolation);
            }
            Ok(SlotControlResponse::Unlocked(identity))
        }
    }
}

/// Send one v2 slot-tagged `Lock` frame for the explicit `slot`.
pub fn lock_slot_command(
    control_socket: &SignerSocketPath,
    slot: SignerKeySlot,
) -> Result<SlotControlResponse, WriteErrorCode> {
    let body = [slot_tag(slot)];
    match control_roundtrip_v2(control_socket, CONTROL_KIND_LOCK, &body)? {
        V2ControlReply::Error(error) => Ok(SlotControlResponse::Error(error)),
        V2ControlReply::Reply(kind, response_body) => {
            if kind != CONTROL_KIND_LOCKED {
                return Err(WriteErrorCode::ContractViolation);
            }
            let identity = decode_slot_identity(&response_body)?;
            if identity.slot() != slot || identity.unlock_state() != SignerState::Locked {
                return Err(WriteErrorCode::ContractViolation);
            }
            Ok(SlotControlResponse::Locked(identity))
        }
    }
}

/// Send one v2 slot-tagged `Status` frame for the explicit `slot`. The reply
/// carries only public slot identity, scheme, chains, capability summary and
/// locked/unlocked state.
pub fn status_slot_command(
    control_socket: &SignerSocketPath,
    slot: SignerKeySlot,
) -> Result<SlotControlResponse, WriteErrorCode> {
    let body = [slot_tag(slot)];
    match control_roundtrip_v2(control_socket, CONTROL_KIND_STATUS, &body)? {
        V2ControlReply::Error(error) => Ok(SlotControlResponse::Error(error)),
        V2ControlReply::Reply(kind, response_body) => {
            if kind != CONTROL_KIND_STATUS_RESPONSE {
                return Err(WriteErrorCode::ContractViolation);
            }
            let identity = decode_slot_identity(&response_body)?;
            if identity.slot() != slot {
                return Err(WriteErrorCode::ContractViolation);
            }
            Ok(SlotControlResponse::Status(identity))
        }
    }
}
