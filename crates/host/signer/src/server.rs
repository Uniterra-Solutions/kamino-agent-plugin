//! Signer Host socket servers and control clients.
//!
//! The sign socket accepts only `GetIdentity` and `SignMessage`; the control
//! socket accepts only `Unlock`, `Lock` and `Status`. Both use Unix domain
//! sockets in 0700 directories with 0600 socket files and peer UID checks.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use base64::Engine as _;
use kamino_agent_data::shapes::{Network, RequestId, SafeErrorCode};
use kamino_agent_data::signer::{SignMessageRequest, SignerProvider, SignerResponse};
use kamino_agent_data::write::{MessageDigest, SignerSocketPath, WriteErrorCode};
use kamino_agent_plugin_openssl_signer::{ControlResponse, PassphraseBytes, harden_process};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::engine::{LockReason, SignerEngine, SignerHostConfig};
use crate::host_internal::{
    PollSet, bind_private_socket, effective_uid, ensure_private_dir, install_signal_handlers,
    peer_uid, read_passphrase_from_fd, read_passphrase_from_tty, remove_socket, signal_received,
};

/// Sign-socket frame version implemented by P0.
pub const SIGN_FRAME_VERSION: u16 = 1;
/// Sign-socket request kinds.
pub const SIGN_KIND_GET_IDENTITY: u8 = 1;
pub const SIGN_KIND_SIGN_MESSAGE: u8 = 2;
/// Sign-socket response kinds.
pub const SIGN_KIND_IDENTITY: u8 = 1;
pub const SIGN_KIND_SIGNED: u8 = 2;
pub const SIGN_KIND_ERROR: u8 = 3;
/// Control-socket request/response kinds use a distinct namespace so a control
/// frame can never be accepted by the sign socket and vice versa.
pub const CONTROL_FRAME_VERSION: u16 = 1;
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

fn write_control_error(stream: &mut UnixStream, code: WriteErrorCode) -> Result<(), FrameError> {
    write_frame(
        stream,
        CONTROL_MAX_FRAME_BYTES,
        CONTROL_FRAME_VERSION,
        CONTROL_KIND_ERROR,
        &encode_error(code),
    )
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
    if version != SIGN_FRAME_VERSION {
        let _ = write_sign_error(
            &mut stream,
            max_frame_bytes,
            WriteErrorCode::ContractViolation,
        );
        return;
    }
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
            let request = match decode_sign_request(&body) {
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
    if version != CONTROL_FRAME_VERSION {
        let _ = write_control_error(&mut stream, WriteErrorCode::ContractViolation);
        return;
    }
    let response = match kind {
        CONTROL_KIND_UNLOCK => {
            let passphrase = match PassphraseBytes::from_bytes(&body) {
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
        eprintln!(
            "audit event={} time_ms={} detail={}",
            event.event(),
            event.time_ms(),
            event.detail()
        );
        *printed += 1;
    }
}

/// Run the independent Signer Host `serve` loop. Returns after a SIGTERM or
/// SIGINT has locked the cache and removed both sockets.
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
    let start = Instant::now();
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

    println!("kamino-signer ready");
    let _ = std::io::stdout().flush();

    loop {
        let now_ms = start.elapsed().as_millis() as u64;
        engine.tick(now_ms);
        flush_audit(&engine, &mut printed_audit);
        if signal_received() {
            engine.lock(now_ms, LockReason::ProcessEnd);
            flush_audit(&engine, &mut printed_audit);
            break;
        }
        let timeout_ms = match engine.idle_deadline_ms() {
            Some(deadline) if !engine.is_locked() => {
                let remaining = deadline.saturating_sub(now_ms);
                remaining.min(100) as i32
            }
            _ => 100,
        };
        let (sign_ready, control_ready) = PollSet::wait(sign_fd, control_fd, timeout_ms.max(1))?;
        let now_ms = start.elapsed().as_millis() as u64;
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

/// Send one `Unlock` frame to the control socket. Passphrase entry is either
/// an inherited numeric fd or `/dev/tty` with echo disabled; the passphrase is
/// never accepted as a CLI argument, environment variable or file argument.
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

/// Send one `Lock` frame to the control socket.
pub fn lock_command(control_socket: &SignerSocketPath) -> Result<ControlResponse, WriteErrorCode> {
    let (kind, body) = control_roundtrip(control_socket, CONTROL_KIND_LOCK, &[])?;
    decode_control_response(kind, &body)
}

/// Send one `Status` frame to the control socket.
pub fn status_command(
    control_socket: &SignerSocketPath,
) -> Result<ControlResponse, WriteErrorCode> {
    let (kind, body) = control_roundtrip(control_socket, CONTROL_KIND_STATUS, &[])?;
    decode_control_response(kind, &body)
}
