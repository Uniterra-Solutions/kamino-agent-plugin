//! Fake Unix-socket signer server tests for the sign-socket client. No real
//! keys, no OpenSSL, no network and no control socket are used.

use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use base64::Engine as _;
use kamino_agent_component_task_contract::contracts::{
    PrepareSignRequestTask as PrepareSignRequestContract, TaskContract,
};
use kamino_agent_data::contracts::ProcessResult;
use kamino_agent_data::shapes::{Network, RequestId, SafeErrorCode};
use kamino_agent_data::signer::{
    SIGNER_PROTOCOL_VERSION, SignMessageRequest, SignatureScheme, SignedMessage,
    SignerConnectionConfig, SignerIdentity, SignerProvider, SignerState,
};
use kamino_agent_data::write::{
    MessageDigest, SignatureBytes, SignerPublicKey, UnsignedMessage, WriteErrorCode,
};
use kamino_agent_plugin_signer_client::{
    PrepareSignRequestTask, SignerClient, prepare_sign_request,
};
use sha2::{Digest, Sha256};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempSocket {
    dir: PathBuf,
    path: PathBuf,
}

impl TempSocket {
    fn new() -> Self {
        let dir = PathBuf::from("/tmp").join(format!(
            "ksc-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        let mut builder = fs::DirBuilder::new();
        builder.mode(0o700);
        builder.create(&dir).unwrap();
        let path = dir.join("sign.sock");
        Self { dir, path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn config(&self) -> SignerConnectionConfig {
        SignerConnectionConfig::new(
            kamino_agent_data::write::SignerSocketPath::parse(self.path().to_str().unwrap())
                .unwrap(),
            65_536,
        )
        .unwrap()
    }
}

impl Drop for TempSocket {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[derive(Debug, Clone)]
struct CapturedRequest {
    version: u16,
    kind: u8,
    body: Vec<u8>,
}

fn read_frame(stream: &mut UnixStream) -> Option<(u16, u8, Vec<u8>)> {
    let mut length_bytes = [0u8; 4];
    stream.read_exact(&mut length_bytes).ok()?;
    let length = u32::from_be_bytes(length_bytes) as usize;
    let mut payload = vec![0u8; length];
    stream.read_exact(&mut payload).ok()?;
    if payload.len() < 3 {
        return None;
    }
    let version = u16::from_be_bytes([payload[0], payload[1]]);
    let kind = payload[2];
    Some((version, kind, payload[3..].to_vec()))
}

fn write_frame(stream: &mut UnixStream, version: u16, kind: u8, body: &[u8]) {
    let length = (3 + body.len()) as u32;
    stream.write_all(&length.to_be_bytes()).unwrap();
    stream.write_all(&version.to_be_bytes()).unwrap();
    stream.write_all(&[kind]).unwrap();
    stream.write_all(body).unwrap();
    stream.flush().unwrap();
}

type Handler = Arc<dyn Fn(usize, CapturedRequest, &mut UnixStream) + Send + Sync>;

fn fake_server(
    path: &Path,
    connections: usize,
    handler: Handler,
) -> (JoinHandle<()>, Receiver<CapturedRequest>) {
    let listener = UnixListener::bind(path).unwrap();
    let (sender, receiver) = mpsc::channel();
    let handle = thread::spawn(move || {
        for index in 0..connections {
            let (mut stream, _) = match listener.accept() {
                Ok(pair) => pair,
                Err(_) => break,
            };
            let request = match read_frame(&mut stream) {
                Some((version, kind, body)) => CapturedRequest {
                    version,
                    kind,
                    body,
                },
                None => continue,
            };
            let _ = sender.send(request.clone());
            handler(index, request, &mut stream);
        }
    });
    (handle, receiver)
}

fn identity(
    public_key: SignerPublicKey,
    provider: SignerProvider,
    state: SignerState,
) -> SignerIdentity {
    SignerIdentity::new(
        SIGNER_PROTOCOL_VERSION,
        SignatureScheme::Ed25519,
        public_key,
        vec![Network::MainnetBeta],
        provider,
        state,
    )
    .unwrap()
}

fn request_for(message: &[u8]) -> SignMessageRequest {
    prepare_sign_request(
        RequestId("req-1".to_string()),
        message,
        "deposit-collateral",
    )
    .unwrap()
}

fn json_signed(
    request_id: &str,
    signature: SignatureBytes,
    public_key: SignerPublicKey,
) -> Vec<u8> {
    serde_json::to_vec(
        &SignedMessage::new(RequestId(request_id.to_string()), signature, public_key).unwrap(),
    )
    .unwrap()
}

fn error_body(code: WriteErrorCode) -> Vec<u8> {
    serde_json::to_vec(&code).unwrap()
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push_str(&format!("{byte:02x}"));
    }
    output
}

#[test]
fn get_identity_roundtrip_and_reserved_provider_shapes() {
    let socket = TempSocket::new();
    let public_key = SignerPublicKey::from_bytes([3u8; 32]);
    let expected = identity(
        public_key.clone(),
        SignerProvider::OpenSsl,
        SignerState::Locked,
    );
    let server_identity = serde_json::to_vec(&expected).unwrap();
    let (handle, captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, request, stream| {
            assert_eq!(request.version, 1);
            assert_eq!(request.kind, 1);
            assert!(request.body.is_empty());
            write_frame(stream, 1, 1, &server_identity);
        }),
    );
    let client = SignerClient::new(socket.config());
    let got = client.get_identity().unwrap();
    assert_eq!(got, expected);
    handle.join().unwrap();
    let seen = captured.recv().unwrap();
    assert_eq!(seen.kind, 1);

    // Reserved hardware provider round-trips through the public data shape.
    let hardware = identity(public_key, SignerProvider::Hardware, SignerState::Unlocked);
    let encoded = serde_json::to_string(&hardware).unwrap();
    let decoded: SignerIdentity = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.provider(), SignerProvider::Hardware);
}

#[test]
fn sign_message_sends_only_exact_bytes_digest_and_context() {
    let socket = TempSocket::new();
    let public_key = SignerPublicKey::from_bytes([9u8; 32]);
    let message = b"complete unsigned message bytes";
    let expected_signature = SignatureBytes::from_bytes([7u8; 64]);
    let response_key = public_key.clone();
    let response_signature = expected_signature;
    let (handle, captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, request, stream| {
            assert_eq!(request.version, 1);
            assert_eq!(request.kind, 2);
            let value: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
            let object = value.as_object().unwrap();
            let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
            keys.sort();
            assert_eq!(
                keys,
                vec![
                    "context",
                    "message_bytes",
                    "message_digest",
                    "network",
                    "request_id"
                ]
            );
            assert_eq!(value["request_id"], "req-1");
            assert_eq!(value["context"], "deposit-collateral");
            assert_eq!(value["network"], "mainnet_beta");
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(value["message_bytes"].as_str().unwrap())
                .unwrap();
            assert_eq!(bytes, message);
            let digest = Sha256::digest(message);
            assert_eq!(
                value["message_digest"].as_str().unwrap(),
                hex_encode(&digest)
            );
            let raw = String::from_utf8_lossy(&request.body);
            assert!(!raw.contains("/tmp"));
            assert!(!raw.contains("PRIVATE KEY"));
            assert!(!raw.contains("passphrase"));
            assert!(!raw.contains("SECRET_ENV_MARKER"));
            write_frame(
                stream,
                1,
                2,
                &json_signed("req-1", response_signature, response_key.clone()),
            );
        }),
    );
    let client = SignerClient::with_timeout(socket.config(), Duration::from_secs(5)).unwrap();
    let request = request_for(message);
    let signed = client
        .sign_message_expecting(&public_key, &request)
        .unwrap();
    assert_eq!(signed.request_id(), request.request_id());
    assert_eq!(signed.signature(), expected_signature);
    assert_eq!(signed.signer_public_key(), &public_key);
    handle.join().unwrap();
    let seen = captured.recv().unwrap();
    assert_eq!(seen.kind, 2);
}

#[test]
fn signer_errors_are_forwarded_with_fixed_codes() {
    let codes = [
        WriteErrorCode::SignerLocked,
        WriteErrorCode::SignerProviderUnsupported,
        WriteErrorCode::HardwareSignerUnavailable,
    ];
    let socket = TempSocket::new();
    let handler_codes = codes.to_vec();
    let (handle, _captured) = fake_server(
        socket.path(),
        codes.len(),
        Arc::new(move |index, _request, stream| {
            write_frame(stream, 1, 3, &error_body(handler_codes[index]));
        }),
    );
    let client = SignerClient::new(socket.config());
    let request = request_for(b"locked or unsupported");
    for code in codes {
        assert_eq!(client.sign_message(&request).unwrap_err(), code);
    }
    handle.join().unwrap();
}

#[test]
fn public_key_mismatch_and_request_validation_fail_closed() {
    let socket = TempSocket::new();
    let signer_key = SignerPublicKey::from_bytes([3u8; 32]);
    let wallet_key = SignerPublicKey::from_bytes([4u8; 32]);
    let response_key = signer_key.clone();
    let (handle, _captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, _request, stream| {
            write_frame(
                stream,
                1,
                2,
                &json_signed(
                    "req-1",
                    SignatureBytes::from_bytes([5u8; 64]),
                    response_key.clone(),
                ),
            );
        }),
    );
    let client = SignerClient::new(socket.config());
    let request = request_for(b"message");
    assert_eq!(
        client
            .sign_message_expecting(&wallet_key, &request)
            .unwrap_err(),
        WriteErrorCode::SignerIdentityMismatch
    );
    handle.join().unwrap();

    // Digest mismatch is rejected locally before any connection is attempted.
    let bad_request = SignMessageRequest::new(
        RequestId("bad".to_string()),
        b"message".to_vec(),
        MessageDigest::from_bytes([0u8; 32]),
        Network::MainnetBeta,
        "context",
    )
    .unwrap();
    let missing = TempSocket::new();
    let offline_client = SignerClient::new(missing.config());
    assert_eq!(
        offline_client.sign_message(&bad_request).unwrap_err(),
        WriteErrorCode::ContractViolation
    );

    // Empty message bytes cannot be constructed as a request.
    assert!(prepare_sign_request(RequestId("r".to_string()), &[], "ctx").is_err());
}

#[test]
fn malformed_and_malicious_responses_fail_closed() {
    type RawReply = Arc<dyn Fn(&mut UnixStream) + Send + Sync>;
    let public_key = SignerPublicKey::from_bytes([3u8; 32]);
    let cases: Vec<RawReply> = vec![
        // Unknown response protocol version.
        Arc::new(|stream: &mut UnixStream| write_frame(stream, 2, 1, b"{}")),
        // Unknown response kind.
        Arc::new(|stream: &mut UnixStream| write_frame(stream, 1, 99, b"{}")),
        // Malformed identity JSON.
        Arc::new(|stream: &mut UnixStream| write_frame(stream, 1, 1, b"not-json")),
        // Wrong request id in signed response.
        Arc::new({
            let key = public_key.clone();
            move |stream: &mut UnixStream| {
                write_frame(
                    stream,
                    1,
                    2,
                    &json_signed(
                        "other-id",
                        SignatureBytes::from_bytes([1u8; 64]),
                        key.clone(),
                    ),
                );
            }
        }),
        // Wrong signature length (cannot deserialize into SignatureBytes).
        Arc::new(move |stream: &mut UnixStream| {
            let body = format!(
                r#"{{"request_id":"req-1","signature":"111","signer_public_key":"{}"}}"#,
                public_key.as_str()
            );
            write_frame(stream, 1, 2, body.as_bytes());
        }),
        // Oversized declared frame: client rejects before reading the body.
        Arc::new(|stream: &mut UnixStream| {
            let length = 65_537u32;
            stream.write_all(&length.to_be_bytes()).unwrap();
            stream.flush().unwrap();
        }),
        // Truncated body.
        Arc::new(|stream: &mut UnixStream| {
            let length = 20u32;
            stream.write_all(&length.to_be_bytes()).unwrap();
            stream.write_all(&[0u8; 3]).unwrap();
            stream.flush().unwrap();
        }),
    ];
    let expected = [
        WriteErrorCode::ContractViolation,
        WriteErrorCode::ContractViolation,
        WriteErrorCode::ContractViolation,
        WriteErrorCode::ContractViolation,
        WriteErrorCode::ContractViolation,
        WriteErrorCode::ContractViolation,
        WriteErrorCode::SignerUnavailable,
    ];
    for (case, expected_error) in cases.into_iter().zip(expected) {
        let socket = TempSocket::new();
        let (handle, _captured) = fake_server(
            socket.path(),
            1,
            Arc::new(move |_index, _request, stream| case(stream)),
        );
        let client = SignerClient::with_timeout(socket.config(), Duration::from_secs(2)).unwrap();
        let result = client.sign_message(&request_for(b"message"));
        assert_eq!(result.unwrap_err(), expected_error);
        handle.join().unwrap();
    }

    // Oversized outgoing request is rejected before sending.
    let socket = TempSocket::new();
    let (handle, _captured) = fake_server(
        socket.path(),
        1,
        Arc::new(|_index, _request, stream| {
            let mut byte = [0u8; 1];
            while let Ok(count) = stream.read(&mut byte) {
                if count == 0 {
                    break;
                }
            }
        }),
    );
    let config = SignerConnectionConfig::new(
        kamino_agent_data::write::SignerSocketPath::parse(socket.path().to_str().unwrap()).unwrap(),
        128,
    )
    .unwrap();
    let client = SignerClient::new(config);
    let result = client.sign_message(&request_for(&vec![1u8; 400]));
    assert_eq!(result.unwrap_err(), WriteErrorCode::ContractViolation);
    drop(client);
    handle.join().unwrap();
}

#[test]
fn timeout_and_missing_socket_map_to_signer_unavailable() {
    let socket = TempSocket::new();
    let (handle, _captured) = fake_server(
        socket.path(),
        1,
        Arc::new(|_index, _request, stream| {
            // Wait for the client timeout to close the connection; no response.
            let mut byte = [0u8; 1];
            while let Ok(count) = stream.read(&mut byte) {
                if count == 0 {
                    break;
                }
            }
        }),
    );
    let client = SignerClient::with_timeout(socket.config(), Duration::from_millis(120)).unwrap();
    assert_eq!(
        client.get_identity().unwrap_err(),
        WriteErrorCode::SignerUnavailable
    );
    handle.join().unwrap();

    let missing = TempSocket::new();
    let offline = SignerClient::new(missing.config());
    assert_eq!(
        offline.get_identity().unwrap_err(),
        WriteErrorCode::SignerUnavailable
    );
}

#[test]
fn client_crate_has_no_openssl_or_control_dependency() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = fs::read_to_string(manifest_dir.join("Cargo.toml")).unwrap();
    for line in manifest.lines().map(str::trim) {
        if line.starts_with("kamino-agent-") || line.starts_with("openssl") {
            assert!(!line.contains("openssl"), "forbidden dependency {line}");
            assert!(!line.contains("control"), "forbidden dependency {line}");
        }
    }
    for file in ["client.rs", "protocol.rs"] {
        let source = fs::read_to_string(manifest_dir.join("src").join(file)).unwrap();
        let code: String = source
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for token in [
            "openssl",
            "Passphrase",
            "Unlock",
            "control_socket",
            "PRIVATE KEY",
        ] {
            assert!(
                !code.contains(token),
                "{file} must not contain forbidden token {token}"
            );
        }
    }
}

#[test]
fn prepare_sign_request_task_wraps_descriptor_and_validation() {
    let task = PrepareSignRequestTask::new();
    let run = PrepareSignRequestTask::prepare_sign_request;
    let message = UnsignedMessage::new(b"exact task message bytes".to_vec()).unwrap();
    match run(
        &task,
        PrepareSignRequestContract::descriptor(),
        (
            message.clone(),
            RequestId("req-task-1".to_string()),
            "repay".to_string(),
        ),
    ) {
        ProcessResult::Completed(request) => {
            assert_eq!(request.request_id().0, "req-task-1");
            assert_eq!(request.message_bytes(), message.bytes());
            assert_eq!(request.context(), "repay");
            assert_eq!(request.network(), Network::MainnetBeta);
            let digest = Sha256::digest(message.bytes());
            assert_eq!(request.message_digest().bytes(), digest.as_slice());
        }
        other => panic!("valid task request was refused: {other:?}"),
    }

    let wrong = kamino_agent_component_task_contract::contracts::SignMessageTask::descriptor();
    match run(
        &task,
        wrong,
        (
            message.clone(),
            RequestId("req-task-1".to_string()),
            "repay".to_string(),
        ),
    ) {
        ProcessResult::Refused(error) => assert_eq!(error.code, SafeErrorCode::ContractViolation),
        other => panic!("wrong descriptor must be refused: {other:?}"),
    }

    match run(
        &task,
        PrepareSignRequestContract::descriptor(),
        (
            message,
            RequestId("req-task-1".to_string()),
            "x".repeat(257),
        ),
    ) {
        ProcessResult::Refused(error) => assert_eq!(error.code, SafeErrorCode::ContractViolation),
        other => panic!("oversized context must be refused: {other:?}"),
    }
}
