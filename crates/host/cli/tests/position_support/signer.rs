//! Runtime test key and temporary Unix sign-socket double.
//!
//! The key is generated from the OS random device at test runtime and never
//! comes from fixtures, environment variables or the repository. The fake
//! signer speaks only the version-1 `GetIdentity`/`SignMessage` protocol on a
//! Unix socket inside the temporary test root.
#![allow(dead_code)]

use std::fs;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use base64::Engine as _;
use ed25519_dalek::{Signature, Signer as _, SigningKey, VerifyingKey};
use kamino_agent_data::shapes::{Network, RequestId, WalletAddress};
use kamino_agent_data::signer::{
    SIGNER_PROTOCOL_VERSION, SignatureScheme, SignedMessage, SignerConnectionConfig,
    SignerIdentity, SignerProvider, SignerState as DataSignerState,
};
use kamino_agent_data::write::{
    MAX_SIGNER_FRAME_BYTES, SignatureBytes, SignerPublicKey, SignerSocketPath, WriteErrorCode,
};
use kamino_agent_plugin_signer_client::SignerClient;
use serde_json::Value;

const FRAME_VERSION: u16 = 1;
const KIND_GET_IDENTITY: u8 = 1;
const KIND_SIGN_MESSAGE: u8 = 2;
const KIND_IDENTITY: u8 = 1;
const KIND_SIGNED: u8 = 2;
const KIND_ERROR: u8 = 3;

/// Ephemeral Ed25519 key generated at runtime for one test process.
#[derive(Clone)]
pub struct RuntimeKey {
    key: SigningKey,
}

impl RuntimeKey {
    pub fn generate() -> Self {
        let mut seed = [0u8; 32];
        let mut file = fs::File::open("/dev/urandom").expect("open /dev/urandom");
        file.read_exact(&mut seed).expect("read runtime key seed");
        Self {
            key: SigningKey::from_bytes(&seed),
        }
    }

    pub fn public_key_bytes(&self) -> [u8; 32] {
        self.key.verifying_key().to_bytes()
    }

    pub fn wallet(&self) -> WalletAddress {
        WalletAddress::from_bytes(self.public_key_bytes())
    }

    pub fn signer_public_key(&self) -> SignerPublicKey {
        SignerPublicKey::from_bytes(self.public_key_bytes())
    }

    pub fn signing_key(&self) -> &SigningKey {
        &self.key
    }

    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.key.sign(message).to_bytes()
    }
}

/// Verify a signature over the exact message bytes locally.
pub fn verify_ed25519(
    signer: &[u8; 32],
    message: &[u8],
    signature: &[u8; 64],
) -> Result<(), WriteErrorCode> {
    let verifying_key =
        VerifyingKey::from_bytes(signer).map_err(|_| WriteErrorCode::SignerIdentityMismatch)?;
    let signature = Signature::from_bytes(signature);
    verifying_key
        .verify_strict(message, &signature)
        .map_err(|_| WriteErrorCode::SignerIdentityMismatch)
}

/// Build a signer client for a temporary Unix socket using the production
/// protocol client with the declared frame bound.
pub fn client_for(socket: SignerSocketPath) -> SignerClient {
    let config = SignerConnectionConfig::new(
        socket,
        u32::try_from(MAX_SIGNER_FRAME_BYTES).unwrap_or(u32::MAX),
    )
    .expect("signer connection config");
    SignerClient::new(config)
}

/// Socket path that no server binds, for simulate/no-signer isolation checks.
pub fn missing_socket_path(root: &Path) -> SignerSocketPath {
    let path = root.join("missing-sign.sock");
    SignerSocketPath::parse(path.to_str().expect("utf8 missing socket path"))
        .expect("missing socket path")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignerMode {
    Normal,
    Locked,
    Denied,
    WrongIdentityKey,
    WrongSignedKey,
    WrongSignature,
    HardwareProvider,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignerStats {
    pub connections: usize,
    pub identity_calls: usize,
    pub sign_calls: usize,
    pub unknown_frames: usize,
}

struct FakeSignerState {
    key: SigningKey,
    other_key: SigningKey,
    mode: SignerMode,
    requests: Vec<Value>,
    connections: usize,
    identity_calls: usize,
    sign_calls: usize,
    unknown_frames: usize,
}

/// Fake signer listening on a temporary Unix socket inside the test temp root.
pub struct FakeSignerServer {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<FakeSignerState>>,
    handle: Option<JoinHandle<()>>,
}

impl FakeSignerServer {
    pub fn start(root: &Path, key: RuntimeKey, mode: SignerMode) -> Self {
        Self::start_named(root, "sign.sock", key, mode)
    }

    pub fn start_named(root: &Path, name: &str, key: RuntimeKey, mode: SignerMode) -> Self {
        let path = root.join(name);
        let _ = fs::remove_file(&path);
        let listener = UnixListener::bind(&path).expect("bind fake signer Unix socket");
        listener
            .set_nonblocking(true)
            .expect("nonblocking signer listener");
        let stop = Arc::new(AtomicBool::new(false));
        let other_key = RuntimeKey::generate().key;
        let state = Arc::new(Mutex::new(FakeSignerState {
            key: key.key,
            other_key,
            mode,
            requests: Vec::new(),
            connections: 0,
            identity_calls: 0,
            sign_calls: 0,
            unknown_frames: 0,
        }));
        let stop_thread = Arc::clone(&stop);
        let state_thread = Arc::clone(&state);
        let handle = std::thread::spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                        {
                            let mut state = state_thread.lock().expect("signer state");
                            state.connections += 1;
                        }
                        let _ = handle_signer_connection(stream, &state_thread);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::yield_now();
                    }
                    Err(error) => {
                        if !stop_thread.load(Ordering::Relaxed) {
                            panic!("fake signer accept failed: {error}");
                        }
                        break;
                    }
                }
            }
        });
        Self {
            path,
            stop,
            state,
            handle: Some(handle),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn socket_path(&self) -> SignerSocketPath {
        SignerSocketPath::parse(self.path.to_str().expect("utf8 signer socket path"))
            .expect("signer socket path")
    }

    pub fn wallet(&self) -> WalletAddress {
        let state = self.state.lock().expect("signer state");
        WalletAddress::from_bytes(state.key.verifying_key().to_bytes())
    }

    pub fn stats(&self) -> SignerStats {
        let state = self.state.lock().expect("signer state");
        SignerStats {
            connections: state.connections,
            identity_calls: state.identity_calls,
            sign_calls: state.sign_calls,
            unknown_frames: state.unknown_frames,
        }
    }

    pub fn connection_count(&self) -> usize {
        self.stats().connections
    }

    pub fn identity_calls(&self) -> usize {
        self.stats().identity_calls
    }

    pub fn sign_calls(&self) -> usize {
        self.stats().sign_calls
    }

    pub fn unknown_frames(&self) -> usize {
        self.stats().unknown_frames
    }

    pub fn requests(&self) -> Vec<Value> {
        self.state.lock().expect("signer state").requests.clone()
    }

    pub fn assert_zero_contact(&self) {
        let stats = self.stats();
        assert_eq!(
            stats.connections, 0,
            "signer socket must not be contacted in this path"
        );
        assert_eq!(stats.identity_calls, 0, "zero signer identity reads");
        assert_eq!(stats.sign_calls, 0, "zero signer signature requests");
        assert!(
            self.requests().is_empty(),
            "zero signer requests must be recorded"
        );
    }
}

impl Drop for FakeSignerServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        let _ = fs::remove_file(&self.path);
    }
}

fn read_frame(stream: &mut UnixStream) -> std::io::Result<(u16, u8, Vec<u8>)> {
    let mut length = [0u8; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_be_bytes(length) as usize;
    if !(3..=MAX_SIGNER_FRAME_BYTES as usize).contains(&length) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid signer frame length",
        ));
    }
    let mut payload = vec![0u8; length];
    stream.read_exact(&mut payload)?;
    let version = u16::from_be_bytes([payload[0], payload[1]]);
    let kind = payload[2];
    Ok((version, kind, payload[3..].to_vec()))
}

fn write_frame(stream: &mut UnixStream, kind: u8, body: &[u8]) -> std::io::Result<()> {
    let payload_len = 3 + body.len();
    stream.write_all(&(payload_len as u32).to_be_bytes())?;
    stream.write_all(&FRAME_VERSION.to_be_bytes())?;
    stream.write_all(&[kind])?;
    stream.write_all(body)?;
    stream.flush()
}

fn write_error(
    stream: &mut UnixStream,
    state: &Arc<Mutex<FakeSignerState>>,
    error: WriteErrorCode,
) -> std::io::Result<()> {
    if error == WriteErrorCode::ContractViolation {
        state.lock().expect("signer state").unknown_frames += 1;
    }
    write_frame(
        stream,
        KIND_ERROR,
        &serde_json::to_vec(&error).unwrap_or_else(|_| b"\"contract_violation\"".to_vec()),
    )
}

fn handle_signer_connection(
    mut stream: UnixStream,
    state_arc: &Arc<Mutex<FakeSignerState>>,
) -> std::io::Result<()> {
    let (version, kind, body) = read_frame(&mut stream)?;
    if version != FRAME_VERSION {
        return write_error(&mut stream, state_arc, WriteErrorCode::ContractViolation);
    }
    match kind {
        KIND_GET_IDENTITY => {
            let (identity, _key) = {
                let mut state = state_arc.lock().expect("signer state");
                state.identity_calls += 1;
                let key = if state.mode == SignerMode::WrongIdentityKey {
                    state.other_key.verifying_key().to_bytes()
                } else {
                    state.key.verifying_key().to_bytes()
                };
                let provider = if state.mode == SignerMode::HardwareProvider {
                    SignerProvider::Hardware
                } else {
                    SignerProvider::OpenSsl
                };
                let identity = SignerIdentity::new(
                    SIGNER_PROTOCOL_VERSION,
                    SignatureScheme::Ed25519,
                    SignerPublicKey::from_bytes(key),
                    vec![Network::MainnetBeta],
                    provider,
                    DataSignerState::Unlocked,
                )
                .expect("fake signer identity");
                (identity, key)
            };
            let _ = _key;
            write_frame(
                &mut stream,
                KIND_IDENTITY,
                &serde_json::to_vec(&identity).expect("serialize identity"),
            )
        }
        KIND_SIGN_MESSAGE => {
            let request: Value = serde_json::from_slice(&body)
                .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "bad request"))?;
            let (mode, response) = {
                let mut state = state_arc.lock().expect("signer state");
                state.requests.push(request.clone());
                state.sign_calls += 1;
                let mode = state.mode;
                match mode {
                    SignerMode::Locked => (mode, Err(WriteErrorCode::SignerLocked)),
                    SignerMode::Denied => (mode, Err(WriteErrorCode::SignerDenied)),
                    _ => {
                        let message = base64::engine::general_purpose::STANDARD
                            .decode(request["message_bytes"].as_str().unwrap_or(""))
                            .unwrap_or_default();
                        let request_id =
                            RequestId(request["request_id"].as_str().unwrap_or("").to_string());
                        let bytes_to_sign: &[u8] = if mode == SignerMode::WrongSignature {
                            b"deliberately-wrong-message"
                        } else {
                            &message
                        };
                        let signature = state.key.sign(bytes_to_sign).to_bytes();
                        let returned_key = if mode == SignerMode::WrongSignedKey {
                            state.other_key.verifying_key().to_bytes()
                        } else {
                            state.key.verifying_key().to_bytes()
                        };
                        let signed = SignedMessage::new(
                            request_id,
                            SignatureBytes::from_bytes(signature),
                            SignerPublicKey::from_bytes(returned_key),
                        )
                        .expect("fake signed message");
                        (mode, Ok(signed))
                    }
                }
            };
            let _ = mode;
            match response {
                Ok(signed) => write_frame(
                    &mut stream,
                    KIND_SIGNED,
                    &serde_json::to_vec(&signed).expect("serialize signed message"),
                ),
                Err(error) => write_error(&mut stream, state_arc, error),
            }
        }
        _ => write_error(&mut stream, state_arc, WriteErrorCode::ContractViolation),
    }
}
