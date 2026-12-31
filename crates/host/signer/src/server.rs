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
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use uniclaviger_data::signer::{
    SignerKeySlot, SignerProtocolError, SignerRequestV2, SignerResponseV2, SignerSlotIdentity,
    SignerState,
};
use uniclaviger_data::write::{SignerSocketPath, WriteErrorCode};
use uniclaviger_openssl_signer::{
    ControlResponse, HardenTask, PassphraseBytes, RequestUnlockInput, RequestUnlockOutcome,
    RequestUnlockTask, UnlockChannel,
};
use uniclaviger_signer_client::{
    DecodeRequestOutcome, DecodeRequestTask, DecodeRequestV2Outcome, DecodeRequestV2Task,
    EncodeReplyOutcome, EncodeReplyTask, EncodeReplyV2Outcome, EncodeReplyV2Task, Frame, SignReply,
    SIGN_KIND_GET_IDENTITY,
};
use zeroize::Zeroizing;

pub use uniclaviger_signer_client::{SIGN_FRAME_VERSION, SIGN_FRAME_VERSION_V2};

use crate::engine::{
    AllocateEventInput, AllocateEventOutcome, AllocateEventTask, GetIdentityV1Input,
    GetIdentityV1Outcome, GetIdentityV1Task, GetIdentityV2Input, GetIdentityV2Outcome,
    GetIdentityV2Task, LockInput, LockOutcome, LockReason, LockTarget, LockTask, SignChannel,
    RetireEventInput, RetireEventOutcome, RetireEventTask, SignEventInput, SignEventOutcome,
    SignEventTask, SignMessageV1Input, SignMessageV1Outcome,
    SignMessageV1Task, SignMessageV2Input, SignMessageV2Outcome, SignMessageV2Task, SignerEngine,
    SignerHostConfig, StatusInput, StatusOutcome, StatusTarget, StatusTask, UnlockInput,
    UnlockOutcome, UnlockTask,
};
use crate::host_internal::{
    PollSet, bind_private_socket, effective_uid, ensure_private_dir, install_signal_handlers,
    peer_uid, remove_socket, signal_received,
};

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

fn encode_error(code: WriteErrorCode) -> Vec<u8> {
    serde_json::to_vec(&code).unwrap_or_else(|_| b"\"ContractViolation\"".to_vec())
}

fn write_sign_reply_v1(
    stream: &mut UnixStream,
    max_frame_bytes: u32,
    reply: &SignReply,
) {
    if let EncodeReplyOutcome::Frame(frame) =
        EncodeReplyTask::new().encode_reply(reply, max_frame_bytes)
    {
        let _ = write_encoded_frame(stream, &frame);
    }
}

fn write_sign_reply_v2(
    stream: &mut UnixStream,
    max_frame_bytes: u32,
    response: &SignerResponseV2,
) {
    if let EncodeReplyV2Outcome::Frame(frame) =
        EncodeReplyV2Task::new().encode_reply(response, max_frame_bytes)
    {
        let _ = write_encoded_frame(stream, &frame);
    }
}

fn write_encoded_frame(stream: &mut UnixStream, frame: &Frame) -> Result<(), FrameError> {
    stream
        .write_all(&frame.to_bytes())
        .and_then(|_| stream.flush())
        .map_err(|_| FrameError::Io)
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

fn handle_sign_connection_v1(
    mut stream: &mut UnixStream,
    engine: &mut SignerEngine,
    now_ms: u64,
    max_frame_bytes: u32,
    kind: u8,
    body: &Zeroizing<Vec<u8>>,
) {
    if kind == SIGN_KIND_GET_IDENTITY {
        if !body.is_empty() {
            write_sign_reply_v1(
                &mut stream,
                max_frame_bytes,
                &SignReply::Error(WriteErrorCode::ContractViolation),
            );
            return;
        }
        match GetIdentityV1Task::new().get_identity(
            engine,
            GetIdentityV1Input {
                channel: SignChannel::SignSocket,
                frame_version: SIGN_FRAME_VERSION,
            },
        ) {
            GetIdentityV1Outcome::Identity(identity) => {
                write_sign_reply_v1(
                    &mut stream,
                    max_frame_bytes,
                    &SignReply::Identity(identity),
                );
            }
            GetIdentityV1Outcome::Rejected(code) => {
                write_sign_reply_v1(&mut stream, max_frame_bytes, &SignReply::Error(code));
            }
        }
        return;
    }
    let request = match DecodeRequestTask::new().decode_request(
        SIGN_FRAME_VERSION,
        kind,
        body.as_slice(),
    ) {
        DecodeRequestOutcome::Request(request) => request,
        other => {
            let code = other
                .error_code()
                .unwrap_or(WriteErrorCode::ContractViolation);
            write_sign_reply_v1(&mut stream, max_frame_bytes, &SignReply::Error(code));
            return;
        }
    };
    match SignMessageV1Task::new().sign(
        engine,
        SignMessageV1Input {
            channel: SignChannel::SignSocket,
            frame_version: SIGN_FRAME_VERSION,
            request,
            now_ms,
        },
    ) {
        SignMessageV1Outcome::Signed(signed) => {
            write_sign_reply_v1(
                &mut stream,
                max_frame_bytes,
                &SignReply::Signed(signed),
            );
        }
        SignMessageV1Outcome::Rejected(code) => {
            write_sign_reply_v1(&mut stream, max_frame_bytes, &SignReply::Error(code));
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
    let response = match DecodeRequestV2Task::new().decode_request(
        SIGN_FRAME_VERSION_V2,
        kind,
        body.as_slice(),
    ) {
        DecodeRequestV2Outcome::Request(request) => match request {
            SignerRequestV2::GetIdentity(request) => match GetIdentityV2Task::new().get_identity(
                engine,
                GetIdentityV2Input {
                    channel: SignChannel::SignSocket,
                    frame_version: SIGN_FRAME_VERSION_V2,
                    request,
                },
            ) {
                GetIdentityV2Outcome::Identity(identity) => SignerResponseV2::Identity(identity),
                GetIdentityV2Outcome::Rejected(error) => SignerResponseV2::Error(error),
            },
            SignerRequestV2::SignMessage(request) => match SignMessageV2Task::new().sign(
                engine,
                SignMessageV2Input {
                    channel: SignChannel::SignSocket,
                    frame_version: SIGN_FRAME_VERSION_V2,
                    request,
                    now_ms,
                },
            ) {
                SignMessageV2Outcome::Signed(signed) => SignerResponseV2::Signed(signed),
                SignMessageV2Outcome::Rejected(error) => SignerResponseV2::Error(error),
            },
            SignerRequestV2::AllocateEventAccount(request) => {
                match AllocateEventTask::new().allocate(
                    engine,
                    AllocateEventInput {
                        channel: SignChannel::SignSocket,
                        frame_version: SIGN_FRAME_VERSION_V2,
                        request,
                        now_ms,
                    },
                ) {
                    AllocateEventOutcome::Allocated(allocation) => {
                        SignerResponseV2::EventAccountAllocated(allocation)
                    }
                    AllocateEventOutcome::Rejected(error) => SignerResponseV2::Error(error),
                }
            }
            SignerRequestV2::SignEventAccountDigest(request) => {
                match SignEventTask::new().sign(
                    engine,
                    SignEventInput {
                        channel: SignChannel::SignSocket,
                        frame_version: SIGN_FRAME_VERSION_V2,
                        request,
                        now_ms,
                    },
                ) {
                    SignEventOutcome::Signed(signed) => {
                        SignerResponseV2::EventAccountSigned(signed)
                    }
                    SignEventOutcome::Rejected(error) => SignerResponseV2::Error(error),
                }
            }
            SignerRequestV2::RetireEventAccount(request) => {
                match RetireEventTask::new().retire(
                    engine,
                    RetireEventInput::Request {
                        channel: SignChannel::SignSocket,
                        frame_version: SIGN_FRAME_VERSION_V2,
                        request,
                        now_ms,
                    },
                ) {
                    RetireEventOutcome::Retired(retired) => {
                        SignerResponseV2::EventAccountRetired(retired)
                    }
                    RetireEventOutcome::Rejected(error) => SignerResponseV2::Error(error),
                    RetireEventOutcome::Expired | RetireEventOutcome::ServiceEnded => {
                        debug_assert!(false, "retire request must answer Retired or Rejected");
                        SignerResponseV2::Error(SignerProtocolError::InvalidRequest)
                    }
                }
            }
        },
        DecodeRequestV2Outcome::BadVersion => {
            SignerResponseV2::Error(SignerProtocolError::UnsupportedProtocolVersion)
        }
        DecodeRequestV2Outcome::Rejected(error) => SignerResponseV2::Error(error),
    };
    write_sign_reply_v2(&mut stream, max_frame_bytes, &response);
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
            write_sign_reply_v1(
                &mut stream,
                max_frame_bytes,
                &SignReply::Error(WriteErrorCode::ContractViolation),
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
            write_sign_reply_v1(
                &mut stream,
                max_frame_bytes,
                &SignReply::Error(WriteErrorCode::ContractViolation),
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
            match UnlockTask::new().unlock(
                engine,
                UnlockInput {
                    slot: SignerKeySlot::SolanaEd25519,
                    passphrase,
                    now_ms,
                },
            ) {
                UnlockOutcome::Unlocked(_) => ControlResponse::Unlocked,
                UnlockOutcome::Rejected(code) => ControlResponse::Error(code),
                UnlockOutcome::Unavailable => {
                    ControlResponse::Error(WriteErrorCode::ContractViolation)
                }
            }
        }
        CONTROL_KIND_LOCK => {
            if !body.is_empty() {
                let _ = write_control_error(&mut stream, WriteErrorCode::ContractViolation);
                return;
            }
            match LockTask::new().lock(
                engine,
                LockInput {
                    target: LockTarget::Slot(SignerKeySlot::SolanaEd25519),
                    now_ms,
                    reason: LockReason::Explicit,
                },
            ) {
                LockOutcome::Locked(_) => ControlResponse::Locked,
                LockOutcome::AllLocked => ControlResponse::Locked,
                LockOutcome::Unavailable => {
                    ControlResponse::Error(WriteErrorCode::ContractViolation)
                }
            }
        }
        CONTROL_KIND_STATUS => {
            if !body.is_empty() {
                let _ = write_control_error(&mut stream, WriteErrorCode::ContractViolation);
                return;
            }
            match StatusTask::new().status(
                engine,
                StatusInput {
                    target: StatusTarget::Legacy,
                },
            ) {
                StatusOutcome::Status(identity) => {
                    let locked = identity.unlock_state() == SignerState::Locked;
                    let body = [u8::from(locked)];
                    let _ = write_frame(
                        &mut stream,
                        CONTROL_MAX_FRAME_BYTES,
                        CONTROL_FRAME_VERSION,
                        CONTROL_KIND_STATUS_RESPONSE,
                        &body,
                    );
                }
                StatusOutcome::Unavailable => {
                    let _ = write_control_error(&mut stream, WriteErrorCode::ContractViolation);
                }
                StatusOutcome::Rejected(code) => {
                    let _ = write_control_error(&mut stream, code);
                }
            }
            return;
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
            match UnlockTask::new().unlock(
                engine,
                UnlockInput {
                    slot,
                    passphrase,
                    now_ms,
                },
            ) {
                UnlockOutcome::Unlocked(identity) => {
                    let _ = write_control_identity_v2(
                        &mut stream,
                        CONTROL_KIND_UNLOCKED,
                        &identity,
                    );
                }
                UnlockOutcome::Rejected(code) => {
                    let _ = write_control_error_v2(&mut stream, SlotControlError::Write(code));
                }
                UnlockOutcome::Unavailable => {
                    let _ = write_control_error_v2(
                        &mut stream,
                        SlotControlError::Protocol(SignerProtocolError::UnsupportedCapability),
                    );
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
            match LockTask::new().lock(
                engine,
                LockInput {
                    target: LockTarget::Slot(slot),
                    now_ms,
                    reason: LockReason::Explicit,
                },
            ) {
                LockOutcome::Locked(identity) => {
                    let _ =
                        write_control_identity_v2(&mut stream, CONTROL_KIND_LOCKED, &identity);
                }
                LockOutcome::Unavailable => {
                    let _ = write_control_error_v2(
                        &mut stream,
                        SlotControlError::Protocol(SignerProtocolError::UnsupportedCapability),
                    );
                }
                LockOutcome::AllLocked => {
                    let _ = write_control_error_v2(
                        &mut stream,
                        SlotControlError::Write(WriteErrorCode::ContractViolation),
                    );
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
            match StatusTask::new().status(
                engine,
                StatusInput {
                    target: StatusTarget::Slot(slot),
                },
            ) {
                StatusOutcome::Status(identity) => {
                    let _ = write_control_identity_v2(
                        &mut stream,
                        CONTROL_KIND_STATUS_RESPONSE,
                        &identity,
                    );
                }
                StatusOutcome::Unavailable => {
                    let _ = write_control_error_v2(
                        &mut stream,
                        SlotControlError::Protocol(SignerProtocolError::UnsupportedCapability),
                    );
                }
                StatusOutcome::Rejected(code) => {
                    let _ = write_control_error_v2(&mut stream, SlotControlError::Write(code));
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

uniclaviger_kernel::machine! {
    /// Serve startup and shutdown operation machine: Requested ->
    /// Validating -> Hardening -> PreparingDirectories -> Probing ->
    /// BindingSignSocket -> BindingControlSocket -> Serving, with
    /// ReleasingFailed/ReleasingStopped releasing registered resources in
    /// reverse order before the terminal answer. Every non-terminal cell is
    /// declared or explicitly rejected; there are no open states.
    pub serve_flow {
        initial: Requested;
        states {
            Requested, Validating, Hardening, PreparingDirectories, Probing,
            BindingSignSocket, BindingControlSocket, Serving,
            ReleasingFailed, ReleasingStopped
        }
        terminal { Rejected, Failed, Stopped }
        events {
            Start, ConfigValidated, ConfigRejected, Hardened, HardenFailed,
            DirsPrepared, DirsFailed, Probed, ProbeFailed, SignBound,
            SignFailed, ControlBound, ControlFailed, Shutdown,
            ResourceReleased, ReleasedAll
        }
        open {}
        transitions {
            Requested {
                Start => Validating,
            }
            Validating {
                ConfigValidated => Hardening,
                ConfigRejected => Rejected,
            }
            Hardening {
                Hardened => PreparingDirectories,
                HardenFailed => ReleasingFailed,
            }
            PreparingDirectories {
                DirsPrepared => Probing,
                DirsFailed => ReleasingFailed,
            }
            Probing {
                Probed => BindingSignSocket,
                ProbeFailed => ReleasingFailed,
            }
            BindingSignSocket {
                SignBound => BindingControlSocket,
                SignFailed => ReleasingFailed,
            }
            BindingControlSocket {
                ControlBound => Serving,
                ControlFailed => ReleasingFailed,
            }
            Serving {
                Shutdown => ReleasingStopped,
            }
            ReleasingFailed {
                ResourceReleased => ReleasingFailed,
                ReleasedAll => Failed,
            }
            ReleasingStopped {
                ResourceReleased => ReleasingStopped,
                ReleasedAll => Stopped,
            }
        }
        reject {
            Requested {
                ConfigValidated, ConfigRejected, Hardened, HardenFailed,
                DirsPrepared, DirsFailed, Probed, ProbeFailed, SignBound,
                SignFailed, ControlBound, ControlFailed, Shutdown,
                ResourceReleased, ReleasedAll,
            }
            Validating {
                Start, Hardened, HardenFailed, DirsPrepared, DirsFailed,
                Probed, ProbeFailed, SignBound, SignFailed, ControlBound,
                ControlFailed, Shutdown, ResourceReleased, ReleasedAll,
            }
            Hardening {
                Start, ConfigValidated, ConfigRejected, DirsPrepared,
                DirsFailed, Probed, ProbeFailed, SignBound, SignFailed,
                ControlBound, ControlFailed, Shutdown, ResourceReleased,
                ReleasedAll,
            }
            PreparingDirectories {
                Start, ConfigValidated, ConfigRejected, Hardened,
                HardenFailed, Probed, ProbeFailed, SignBound, SignFailed,
                ControlBound, ControlFailed, Shutdown, ResourceReleased,
                ReleasedAll,
            }
            Probing {
                Start, ConfigValidated, ConfigRejected, Hardened,
                HardenFailed, DirsPrepared, DirsFailed, SignBound, SignFailed,
                ControlBound, ControlFailed, Shutdown, ResourceReleased,
                ReleasedAll,
            }
            BindingSignSocket {
                Start, ConfigValidated, ConfigRejected, Hardened,
                HardenFailed, DirsPrepared, DirsFailed, Probed, ProbeFailed,
                ControlBound, ControlFailed, Shutdown, ResourceReleased,
                ReleasedAll,
            }
            BindingControlSocket {
                Start, ConfigValidated, ConfigRejected, Hardened,
                HardenFailed, DirsPrepared, DirsFailed, Probed, ProbeFailed,
                SignBound, SignFailed, Shutdown, ResourceReleased,
                ReleasedAll,
            }
            Serving {
                Start, ConfigValidated, ConfigRejected, Hardened,
                HardenFailed, DirsPrepared, DirsFailed, Probed, ProbeFailed,
                SignBound, SignFailed, ControlBound, ControlFailed,
                ResourceReleased, ReleasedAll,
            }
            ReleasingFailed {
                Start, ConfigValidated, ConfigRejected, Hardened,
                HardenFailed, DirsPrepared, DirsFailed, Probed, ProbeFailed,
                SignBound, SignFailed, ControlBound, ControlFailed, Shutdown,
            }
            ReleasingStopped {
                Start, ConfigValidated, ConfigRejected, Hardened,
                HardenFailed, DirsPrepared, DirsFailed, Probed, ProbeFailed,
                SignBound, SignFailed, ControlBound, ControlFailed, Shutdown,
            }
        }
    }
}

enum ServiceResource {
    SignSocket { path: String },
    ControlSocket { path: String },
}

#[derive(Default)]
struct ServiceResourceStack {
    resources: Vec<ServiceResource>,
}

impl ServiceResourceStack {
    fn push(&mut self, resource: ServiceResource) {
        self.resources.push(resource);
    }

    fn pop(&mut self) -> Option<ServiceResource> {
        self.resources.pop()
    }
}

/// Single Signer Host startup and resource-stack runtime. The machine owns
/// the initialization order; each resource is registered in that order and
/// released in reverse order on any failure or shutdown.
struct SignerServeSession {
    state: serve_flow::State,
    config: Option<SignerHostConfig>,
    engine: Option<SignerEngine>,
    runtime: Option<RuntimeNow>,
    sign_listener: Option<UnixListener>,
    control_listener: Option<UnixListener>,
    resources: ServiceResourceStack,
}

impl SignerServeSession {
    fn new() -> Self {
        Self {
            state: serve_flow::State::Requested,
            config: None,
            engine: None,
            runtime: None,
            sign_listener: None,
            control_listener: None,
            resources: ServiceResourceStack::default(),
        }
    }

    fn step(&mut self, event: serve_flow::Event) {
        self.state = self
            .state
            .step(event)
            .unwrap_or_else(|| panic!("serve_flow has no cell from {:?} on {event:?}", self.state));
    }

    fn release_next(&mut self) -> bool {
        let Some(resource) = self.resources.pop() else {
            return false;
        };
        match resource {
            ServiceResource::SignSocket { path } => {
                let listener = self.sign_listener.take();
                remove_socket(Path::new(&path));
                drop(listener);
            }
            ServiceResource::ControlSocket { path } => {
                let listener = self.control_listener.take();
                remove_socket(Path::new(&path));
                drop(listener);
            }
        }
        true
    }

    fn release_failed(&mut self, code: WriteErrorCode) -> WriteErrorCode {
        while self.release_next() {
            self.step(serve_flow::Event::ResourceReleased);
        }
        self.step(serve_flow::Event::ReleasedAll);
        self.engine = None;
        self.runtime = None;
        code
    }

    fn start(&mut self, config: SignerHostConfig) -> Result<(), WriteErrorCode> {
        self.step(serve_flow::Event::Start);
        if let Err(code) = config.validate() {
            self.step(serve_flow::Event::ConfigRejected);
            return Err(code);
        }
        self.step(serve_flow::Event::ConfigValidated);
        if let Err(code) = HardenTask::new().harden().into_result() {
            self.step(serve_flow::Event::HardenFailed);
            return Err(self.release_failed(code));
        }
        self.step(serve_flow::Event::Hardened);
        install_signal_handlers();
        let sign_socket = config.sign_socket().as_str().to_string();
        let control_socket = config.control_socket().as_str().to_string();
        if let Err(code) = ensure_private_dir(Path::new(&sign_socket)) {
            self.step(serve_flow::Event::DirsFailed);
            return Err(self.release_failed(code));
        }
        if let Err(code) = ensure_private_dir(Path::new(&control_socket)) {
            self.step(serve_flow::Event::DirsFailed);
            return Err(self.release_failed(code));
        }
        self.step(serve_flow::Event::DirsPrepared);
        let runtime = RuntimeNow::start();
        let engine = match SignerEngine::new_validated(config.clone(), 0) {
            Ok(engine) => engine,
            Err(code) => {
                self.step(serve_flow::Event::ProbeFailed);
                return Err(self.release_failed(code));
            }
        };
        self.runtime = Some(runtime);
        self.engine = Some(engine);
        self.step(serve_flow::Event::Probed);
        let sign_listener = match bind_private_socket(Path::new(&sign_socket)) {
            Ok(listener) => listener,
            Err(code) => {
                self.step(serve_flow::Event::SignFailed);
                return Err(self.release_failed(code));
            }
        };
        self.sign_listener = Some(sign_listener);
        self.resources.push(ServiceResource::SignSocket {
            path: sign_socket,
        });
        self.step(serve_flow::Event::SignBound);
        let control_listener = match bind_private_socket(Path::new(&control_socket)) {
            Ok(listener) => listener,
            Err(code) => {
                self.step(serve_flow::Event::ControlFailed);
                return Err(self.release_failed(code));
            }
        };
        self.control_listener = Some(control_listener);
        self.resources.push(ServiceResource::ControlSocket {
            path: control_socket,
        });
        self.step(serve_flow::Event::ControlBound);
        self.config = Some(config);
        Ok(())
    }

    fn now_ms(&self) -> u64 {
        self.runtime
            .as_ref()
            .expect("serve runtime exists after startup")
            .now_ms()
    }

    fn engine(&self) -> &SignerEngine {
        self.engine
            .as_ref()
            .expect("signer engine exists after startup")
    }

    fn engine_mut(&mut self) -> &mut SignerEngine {
        self.engine
            .as_mut()
            .expect("signer engine exists after startup")
    }

    fn lock_all(&mut self, now_ms: u64) {
        if let Some(engine) = self.engine.as_mut() {
            let _ = LockTask::new().lock(
                engine,
                LockInput {
                    target: LockTarget::AllConfigured,
                    now_ms,
                    reason: LockReason::ProcessEnd,
                },
            );
        }
    }

    fn release_running(&mut self) {
        if self.state == serve_flow::State::Serving {
            self.step(serve_flow::Event::Shutdown);
            while self.release_next() {
                self.step(serve_flow::Event::ResourceReleased);
            }
            self.step(serve_flow::Event::ReleasedAll);
        }
        self.engine = None;
        self.runtime = None;
    }
}

impl Drop for SignerServeSession {
    fn drop(&mut self) {
        while self.release_next() {}
        self.engine = None;
        self.runtime = None;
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
    let mut session = SignerServeSession::new();
    session.start(config)?;
    use std::os::fd::AsRawFd;
    let socket_timeout = Duration::from_secs(
        session
            .config
            .as_ref()
            .expect("serve config exists after startup")
            .socket_timeout_secs(),
    );
    let mut printed_audit = 0usize;

    println!("uniclaviger-signer ready");
    let _ = std::io::stdout().flush();

    loop {
        let now_ms = session.now_ms();
        session.engine_mut().tick(now_ms);
        flush_audit(session.engine(), &mut printed_audit);
        if signal_received() {
            session.lock_all(now_ms);
            flush_audit(session.engine(), &mut printed_audit);
            session.release_running();
            break;
        }
        let sign_fd = session
            .sign_listener
            .as_ref()
            .expect("sign listener exists after startup")
            .as_raw_fd();
        let control_fd = session
            .control_listener
            .as_ref()
            .expect("control listener exists after startup")
            .as_raw_fd();
        let timeout_ms = match session.engine().earliest_idle_deadline_ms() {
            Some(deadline) if session.engine().any_unlocked() => {
                let remaining = deadline.saturating_sub(now_ms);
                remaining.min(100) as i32
            }
            _ => 100,
        };
        let (sign_ready, control_ready) = PollSet::wait(sign_fd, control_fd, timeout_ms.max(1))?;
        if !sign_ready && !control_ready {
            continue;
        }
        let now_ms = session.now_ms();
        if sign_ready {
            loop {
                let accepted = session
                    .sign_listener
                    .as_ref()
                    .expect("sign listener exists after startup")
                    .accept();
                match accepted {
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
                        handle_sign_connection(stream, session.engine_mut(), now_ms, socket_timeout);
                        flush_audit(session.engine(), &mut printed_audit);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        }
        if control_ready {
            loop {
                let accepted = session
                    .control_listener
                    .as_ref()
                    .expect("control listener exists after startup")
                    .accept();
                match accepted {
                    Ok((stream, _)) => {
                        if peer_uid(&stream) != Some(effective_uid()) {
                            eprintln!("audit event=peer_rejected");
                            continue;
                        }
                        if stream.set_nonblocking(false).is_err() {
                            continue;
                        }
                        handle_control_connection(
                            stream,
                            session.engine_mut(),
                            now_ms,
                            socket_timeout,
                        );
                        flush_audit(session.engine(), &mut printed_audit);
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
    _body: &Zeroizing<Vec<u8>>,
) -> Result<ControlResponse, WriteErrorCode> {
    match kind {
        CONTROL_KIND_UNLOCKED => Ok(ControlResponse::Unlocked),
        CONTROL_KIND_LOCKED => Ok(ControlResponse::Locked),
        _ => Err(WriteErrorCode::ContractViolation),
    }
}

/// Typed result of the single CLI `unlock` control-request entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnlockCommandOutcome {
    Unlocked {
        slot: SignerKeySlot,
        identity: Option<SignerSlotIdentity>,
    },
    Error(SlotControlError),
}

/// Send one `Unlock` control request through the protected-input operation.
/// Passphrase entry is either an inherited numeric fd or `/dev/tty` with echo
/// disabled; omitted `--slot` keeps legacy v1 single-slot control, explicit
/// slot selects the v2 slot-tagged frame. The passphrase is never accepted as
/// a CLI argument, environment variable or file argument.
pub fn unlock_command(
    control_socket: &SignerSocketPath,
    slot: Option<SignerKeySlot>,
    passphrase_fd: Option<i32>,
) -> Result<UnlockCommandOutcome, WriteErrorCode> {
    let channel = match slot {
        None => UnlockChannel::Legacy,
        Some(slot) => UnlockChannel::ExplicitSlot(slot),
    };
    let request = match RequestUnlockTask::new().request_unlock(RequestUnlockInput {
        channel,
        passphrase_fd,
    }) {
        RequestUnlockOutcome::Request(request) => request,
        RequestUnlockOutcome::Rejected(code) => return Err(code),
    };
    let (channel, passphrase) = request.into_parts();
    match channel {
        UnlockChannel::Legacy => {
            let result =
                control_roundtrip(control_socket, CONTROL_KIND_UNLOCK, passphrase.as_bytes());
            // PassphraseBytes Drop zeroizes the buffer immediately after the send.
            drop(passphrase);
            let (kind, body) = result?;
            match decode_control_response(kind, &body)? {
                ControlResponse::Unlocked => Ok(UnlockCommandOutcome::Unlocked {
                    slot: SignerKeySlot::SolanaEd25519,
                    identity: None,
                }),
                ControlResponse::Error(code) => {
                    Ok(UnlockCommandOutcome::Error(SlotControlError::Write(code)))
                }
                ControlResponse::Locked => Err(WriteErrorCode::ContractViolation),
            }
        }
        UnlockChannel::ExplicitSlot(slot) => {
            let mut body = Zeroizing::new(Vec::with_capacity(1 + passphrase.len()));
            body.push(slot_tag(slot));
            body.extend_from_slice(passphrase.as_bytes());
            let result = control_roundtrip_v2(control_socket, CONTROL_KIND_UNLOCK, &body);
            drop(passphrase);
            drop(body);
            match result? {
                V2ControlReply::Error(error) => Ok(UnlockCommandOutcome::Error(error)),
                V2ControlReply::Reply(kind, response_body) => {
                    if kind != CONTROL_KIND_UNLOCKED {
                        return Err(WriteErrorCode::ContractViolation);
                    }
                    let identity = decode_slot_identity(&response_body)?;
                    if identity.slot() != slot
                        || identity.unlock_state() != SignerState::Unlocked
                    {
                        return Err(WriteErrorCode::ContractViolation);
                    }
                    Ok(UnlockCommandOutcome::Unlocked {
                        slot,
                        identity: Some(identity),
                    })
                }
            }
        }
    }
}

/// Typed result of the single CLI `lock` control-request entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockCommandOutcome {
    Locked {
        slot: SignerKeySlot,
        identity: Option<SignerSlotIdentity>,
    },
    Error(SlotControlError),
}

/// Send one `Lock` control request. Omitted `--slot` keeps legacy v1
/// single-slot control (Solana), explicit slot selects the v2 slot-tagged
/// frame. The reply carries only public slot identity and locked state.
pub fn lock_command(
    control_socket: &SignerSocketPath,
    slot: Option<SignerKeySlot>,
) -> Result<LockCommandOutcome, WriteErrorCode> {
    match slot {
        None => {
            let (kind, body) = control_roundtrip(control_socket, CONTROL_KIND_LOCK, &[])?;
            match decode_control_response(kind, &body)? {
                ControlResponse::Locked => Ok(LockCommandOutcome::Locked {
                    slot: SignerKeySlot::SolanaEd25519,
                    identity: None,
                }),
                ControlResponse::Error(code) => {
                    Ok(LockCommandOutcome::Error(SlotControlError::Write(code)))
                }
                ControlResponse::Unlocked => Err(WriteErrorCode::ContractViolation),
            }
        }
        Some(slot) => {
            let body = [slot_tag(slot)];
            match control_roundtrip_v2(control_socket, CONTROL_KIND_LOCK, &body)? {
                V2ControlReply::Error(error) => Ok(LockCommandOutcome::Error(error)),
                V2ControlReply::Reply(kind, response_body) => {
                    if kind != CONTROL_KIND_LOCKED {
                        return Err(WriteErrorCode::ContractViolation);
                    }
                    let identity = decode_slot_identity(&response_body)?;
                    if identity.slot() != slot || identity.unlock_state() != SignerState::Locked {
                        return Err(WriteErrorCode::ContractViolation);
                    }
                    Ok(LockCommandOutcome::Locked {
                        slot,
                        identity: Some(identity),
                    })
                }
            }
        }
    }
}

/// Typed result of the single CLI `status` control-request entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusCommandOutcome {
    Legacy { locked: bool },
    Slot(SignerSlotIdentity),
    Error(SlotControlError),
}

/// Send one `Status` control request. Omitted `--slot` keeps legacy v1
/// single-slot control (Solana); explicit slot selects the v2 slot-tagged
/// frame. The reply carries only public identity and locked/unlocked state.
pub fn status_command(
    control_socket: &SignerSocketPath,
    slot: Option<SignerKeySlot>,
) -> Result<StatusCommandOutcome, WriteErrorCode> {
    match slot {
        None => {
            let (kind, body) = control_roundtrip(control_socket, CONTROL_KIND_STATUS, &[])?;
            if kind != CONTROL_KIND_STATUS_RESPONSE || body.len() != 1 || body[0] > 1 {
                return Err(WriteErrorCode::ContractViolation);
            }
            Ok(StatusCommandOutcome::Legacy {
                locked: body[0] == 1,
            })
        }
        Some(slot) => {
            let body = [slot_tag(slot)];
            match control_roundtrip_v2(control_socket, CONTROL_KIND_STATUS, &body)? {
                V2ControlReply::Error(error) => Ok(StatusCommandOutcome::Error(error)),
                V2ControlReply::Reply(kind, response_body) => {
                    if kind != CONTROL_KIND_STATUS_RESPONSE {
                        return Err(WriteErrorCode::ContractViolation);
                    }
                    let identity = decode_slot_identity(&response_body)?;
                    if identity.slot() != slot {
                        return Err(WriteErrorCode::ContractViolation);
                    }
                    Ok(StatusCommandOutcome::Slot(identity))
                }
            }
        }
    }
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

