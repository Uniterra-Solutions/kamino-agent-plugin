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
use serde_json::Value;
use sha2::{Digest, Sha256};
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::shapes::{Network, RequestId, SafeErrorCode};
use uniclaviger_data::signer::{
    EvmAddress, EvmPublicKey, EvmSignature, SIGNER_PROTOCOL_VERSION, SIGNER_PROTOCOL_VERSION_V2,
    SignMessageRequest, SignMessageRequestV2, SignatureScheme, SignedMessage, SignedMessageV2,
    SignerCapability, SignerChain, SignerConnectionConfig, SignerGetIdentityRequestV2,
    SignerIdentity, SignerKeySlot, SignerProtocolError, SignerProvider, SignerRequestV2,
    SignerResponseV2, SignerSignature, SignerSlotIdentity, SignerSlotPublicIdentity, SignerState,
};
use uniclaviger_data::write::{
    MessageDigest, SignatureBytes, SignerPublicKey, UnsignedMessage, WriteErrorCode,
};
use uniclaviger_signer_client::{
    DecodeRequestOutcome, DecodeRequestTask, EncodeReplyOutcome, EncodeReplyTask,
    PrepareRequestInput, PrepareRequestOutcome, PrepareRequestTask, SignReply, SignerClient,
    SignerClientError, ValidateReplyExpectation, ValidateReplyOutcome, ValidateReplyTask,
};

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
            uniclaviger_data::write::SignerSocketPath::parse(self.path().to_str().unwrap())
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
    match PrepareRequestTask::new().prepare(PrepareRequestInput::Message {
        request_id: RequestId("req-1".to_string()),
        message_bytes: message.to_vec(),
        context: "deposit-collateral".to_string(),
    }) {
        PrepareRequestOutcome::BoundRequest(bound) => bound.into_request(),
        other => panic!("prepare request failed: {other:?}"),
    }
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
    assert_eq!(
        PrepareRequestTask::new().prepare(PrepareRequestInput::Message {
            request_id: RequestId("r".to_string()),
            message_bytes: Vec::new(),
            context: "ctx".to_string(),
        }),
        PrepareRequestOutcome::Rejected(WriteErrorCode::ContractViolation)
    );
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
        uniclaviger_data::write::SignerSocketPath::parse(socket.path().to_str().unwrap()).unwrap(),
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
        if line.starts_with("uniclaviger-") || line.starts_with("openssl") {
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
fn prepare_request_operation_binds_v1_request_and_validation() {
    let message = UnsignedMessage::new(b"exact task message bytes".to_vec()).unwrap();
    let input = PrepareRequestInput::Message {
        request_id: RequestId("req-task-1".to_string()),
        message_bytes: message.bytes().to_vec(),
        context: "repay".to_string(),
    };
    let bound = match PrepareRequestTask::new().prepare(input.clone()) {
        PrepareRequestOutcome::BoundRequest(bound) => bound,
        other => panic!("valid request was refused: {other:?}"),
    };
    let request = bound.request();
    assert_eq!(request.request_id().0, "req-task-1");
    assert_eq!(request.message_bytes(), message.bytes());
    assert_eq!(request.context(), "repay");
    assert_eq!(request.network(), Network::MainnetBeta);
    let digest = Sha256::digest(message.bytes());
    assert_eq!(request.message_digest().bytes(), digest.as_slice());
    assert_eq!(bound.frame().version(), 1);
    assert_eq!(bound.frame().kind(), 2);
    let decoded = DecodeRequestTask::new().decode_request(
        bound.frame().version(),
        bound.frame().kind(),
        bound.frame().body(),
    );
    assert_eq!(decoded, DecodeRequestOutcome::Request(request.clone()));
    assert_eq!(bound.clone().into_request(), request.clone());

    // The old bare helper/descriptor wrapper is withdrawn; validation remains
    // fail-closed with the same fixed safe-error classification.
    assert_eq!(
        PrepareRequestTask::new()
            .prepare(input)
            .into_process_result(),
        ProcessResult::Completed(request.clone())
    );
    assert_eq!(
        PrepareRequestTask::new().prepare(PrepareRequestInput::Message {
            request_id: RequestId("req-task-1".to_string()),
            message_bytes: message.bytes().to_vec(),
            context: "x".repeat(257),
        }),
        PrepareRequestOutcome::Rejected(WriteErrorCode::ContractViolation)
    );
    match PrepareRequestTask::new()
        .prepare(PrepareRequestInput::Message {
            request_id: RequestId("req-task-1".to_string()),
            message_bytes: message.bytes().to_vec(),
            context: "x".repeat(257),
        })
        .into_process_result()
    {
        ProcessResult::Refused(error) => {
            assert_eq!(error.code, SafeErrorCode::ContractViolation)
        }
        other => panic!("oversized context must be refused: {other:?}"),
    }
    assert_eq!(
        PrepareRequestTask::new().prepare(PrepareRequestInput::Message {
            request_id: RequestId(String::new()),
            message_bytes: message.bytes().to_vec(),
            context: "repay".to_string(),
        }),
        PrepareRequestOutcome::Rejected(WriteErrorCode::ContractViolation)
    );
    let bad_digest = SignMessageRequest::new(
        RequestId("bad".to_string()),
        message.bytes().to_vec(),
        MessageDigest::from_bytes([0u8; 32]),
        Network::MainnetBeta,
        "context",
    )
    .unwrap();
    assert_eq!(
        PrepareRequestTask::new().prepare(PrepareRequestInput::Validate(bad_digest)),
        PrepareRequestOutcome::Rejected(WriteErrorCode::ContractViolation)
    );

    // DecodeRequest owns version/kind/wire decoding and request binding.
    assert_eq!(
        DecodeRequestTask::new().decode_request(2, 2, bound.frame().body()),
        DecodeRequestOutcome::BadVersion
    );
    assert_eq!(
        DecodeRequestTask::new().decode_request(1, 1, bound.frame().body()),
        DecodeRequestOutcome::BadFrame(WriteErrorCode::ContractViolation)
    );
    assert_eq!(
        DecodeRequestTask::new().decode_request(1, 2, b"not-json"),
        DecodeRequestOutcome::BadFrame(WriteErrorCode::ContractViolation)
    );
    let devnet_body = serde_json::to_vec(&serde_json::json!({
        "request_id": "req-1",
        "message_bytes": base64::engine::general_purpose::STANDARD.encode(b"message"),
        "message_digest": MessageDigest::from_bytes([0u8; 32]),
        "network": Network::Devnet,
        "context": "ctx",
    }))
    .unwrap();
    assert_eq!(
        DecodeRequestTask::new().decode_request(1, 2, &devnet_body),
        DecodeRequestOutcome::BindingMismatch(WriteErrorCode::UnsupportedNetwork)
    );
    let bad_digest_body = serde_json::to_vec(&serde_json::json!({
        "request_id": "req-1",
        "message_bytes": base64::engine::general_purpose::STANDARD.encode(b"message"),
        "message_digest": MessageDigest::from_bytes([0u8; 32]),
        "network": Network::MainnetBeta,
        "context": "ctx",
    }))
    .unwrap();
    assert_eq!(
        DecodeRequestTask::new().decode_request(1, 2, &bad_digest_body),
        DecodeRequestOutcome::BindingMismatch(WriteErrorCode::ContractViolation)
    );

    // EncodeReply and ValidateReply own reply framing and request binding.
    let fixture = protocol_fixture();
    let identity: SignerIdentity =
        serde_json::from_value(fixture["v1"]["identity"].clone()).unwrap();
    let encoded = match EncodeReplyTask::new().encode_reply(
        &SignReply::Identity(identity.clone()),
        65_536,
    ) {
        EncodeReplyOutcome::Frame(frame) => frame,
        other => panic!("identity reply must encode: {other:?}"),
    };
    assert_eq!(encoded.version(), 1);
    assert_eq!(encoded.kind(), 1);
    assert_eq!(
        ValidateReplyTask::new().validate_reply(
            encoded.version(),
            encoded.kind(),
            encoded.body(),
            &ValidateReplyExpectation::Identity,
        ),
        ValidateReplyOutcome::Matched(SignReply::Identity(identity))
    );
    assert_eq!(
        ValidateReplyTask::new().validate_reply(
            2,
            encoded.kind(),
            encoded.body(),
            &ValidateReplyExpectation::Identity,
        ),
        ValidateReplyOutcome::BadVersion
    );
    assert_eq!(
        ValidateReplyTask::new().validate_reply(
            1,
            2,
            encoded.body(),
            &ValidateReplyExpectation::Identity,
        ),
        ValidateReplyOutcome::BadFrame(WriteErrorCode::ContractViolation)
    );
    let error_frame = match EncodeReplyTask::new()
        .encode_reply(&SignReply::Error(WriteErrorCode::SignerLocked), 65_536)
    {
        EncodeReplyOutcome::Frame(frame) => frame,
        other => panic!("error reply must encode: {other:?}"),
    };
    assert_eq!(error_frame.version(), 1);
    assert_eq!(error_frame.kind(), 3);
    assert_eq!(
        ValidateReplyTask::new().validate_reply(
            error_frame.version(),
            error_frame.kind(),
            error_frame.body(),
            &ValidateReplyExpectation::Identity,
        ),
        ValidateReplyOutcome::Matched(SignReply::Error(WriteErrorCode::SignerLocked))
    );
    assert_eq!(
        EncodeReplyTask::new().encode_reply(
            &SignReply::Error(WriteErrorCode::SignerLocked),
            3,
        ),
        EncodeReplyOutcome::BadFrame(WriteErrorCode::ContractViolation)
    );
    let public_key = SignerPublicKey::from_bytes([9u8; 32]);
    let signed = SignedMessage::new(
        RequestId("req-1".to_string()),
        SignatureBytes::from_bytes([7u8; 64]),
        public_key.clone(),
    )
    .unwrap();
    let signed_frame =
        match EncodeReplyTask::new().encode_reply(&SignReply::Signed(signed.clone()), 65_536) {
            EncodeReplyOutcome::Frame(frame) => frame,
            other => panic!("signed reply must encode: {other:?}"),
        };
    assert_eq!(signed_frame.kind(), 2);
    let signed_expectation = ValidateReplyExpectation::Signed {
        request: request_for(b"message"),
        expected_public_key: Some(public_key.clone()),
    };
    assert_eq!(
        ValidateReplyTask::new().validate_reply(
            signed_frame.version(),
            signed_frame.kind(),
            signed_frame.body(),
            &signed_expectation,
        ),
        ValidateReplyOutcome::Matched(SignReply::Signed(signed))
    );
    assert_eq!(
        ValidateReplyTask::new().validate_reply(
            signed_frame.version(),
            signed_frame.kind(),
            signed_frame.body(),
            &ValidateReplyExpectation::Signed {
                request: request_for(b"message"),
                expected_public_key: Some(SignerPublicKey::from_bytes([8u8; 32])),
            },
        ),
        ValidateReplyOutcome::BindingMismatch(WriteErrorCode::SignerIdentityMismatch)
    );
    let wrong_request_signed = SignedMessage::new(
        RequestId("other-id".to_string()),
        SignatureBytes::from_bytes([7u8; 64]),
        public_key,
    )
    .unwrap();
    let wrong_frame = match EncodeReplyTask::new()
        .encode_reply(&SignReply::Signed(wrong_request_signed), 65_536)
    {
        EncodeReplyOutcome::Frame(frame) => frame,
        other => panic!("signed reply must encode: {other:?}"),
    };
    assert_eq!(
        ValidateReplyTask::new().validate_reply(
            wrong_frame.version(),
            wrong_frame.kind(),
            wrong_frame.body(),
            &signed_expectation,
        ),
        ValidateReplyOutcome::BindingMismatch(WriteErrorCode::ContractViolation)
    );
    assert_eq!(
        ValidateReplyTask::new().validate_reply(
            1,
            3,
            b"not-json",
            &signed_expectation,
        ),
        ValidateReplyOutcome::BadFrame(WriteErrorCode::ContractViolation)
    );
}

const PROTOCOL_FIXTURE: &str =
    include_str!("../../../../fixtures/transactions/signer-protocol-v2.json");
const EVM_PUBLIC_KEY_HEX: &str = "0x12121212121212121212121212121212121212121212121212121212121212123434343434343434343434343434343434343434343434343434343434343434";
const EVM_ADDRESS_HEX: &str = "0xabababababababababababababababababababab";

fn protocol_fixture() -> Value {
    serde_json::from_str(PROTOCOL_FIXTURE).unwrap()
}

fn evm_public_key() -> EvmPublicKey {
    EvmPublicKey::parse(EVM_PUBLIC_KEY_HEX).unwrap()
}

fn evm_address() -> EvmAddress {
    EvmAddress::parse(EVM_ADDRESS_HEX).unwrap()
}

fn evm_identity() -> SignerSlotPublicIdentity {
    SignerSlotPublicIdentity::evm_ecdsa(evm_public_key(), evm_address())
}

fn solana_identity() -> SignerSlotPublicIdentity {
    SignerSlotPublicIdentity::solana_ed25519(SignerPublicKey::from_bytes([0x33u8; 32]))
}

fn evm_signature() -> EvmSignature {
    EvmSignature::new([0x11u8; 32], [0x22u8; 32], 27).unwrap()
}

fn fixture_evm_request(name: &str) -> SignMessageRequestV2 {
    let fixture = protocol_fixture();
    serde_json::from_value(fixture["v2"]["requests"][name].clone()).unwrap()
}

fn evm_request(
    request_id: &str,
    chain: SignerChain,
    message: &[u8],
    digest: [u8; 32],
) -> SignMessageRequestV2 {
    SignMessageRequestV2::new(
        SIGNER_PROTOCOL_VERSION_V2,
        RequestId(request_id.to_string()),
        message.to_vec(),
        MessageDigest::from_bytes(digest),
        chain,
        SignerKeySlot::EvmEcdsa,
        SignatureScheme::EvmEcdsa,
        SignerCapability::EvmEcdsa,
        evm_identity(),
        "bridge-burn",
    )
    .unwrap()
}

fn evm_signed(
    request: &SignMessageRequestV2,
    identity: SignerSlotPublicIdentity,
) -> SignedMessageV2 {
    SignedMessageV2::new(
        SIGNER_PROTOCOL_VERSION_V2,
        request.request_id().clone(),
        request.message_digest(),
        request.scheme(),
        request.chain(),
        request.slot(),
        request.capability(),
        identity,
        SignerSignature::EvmEcdsa(evm_signature()),
    )
    .unwrap()
}

fn v2_identity_body(response: &SignerResponseV2) -> Vec<u8> {
    serde_json::to_vec(response).unwrap()
}

fn raw_server(path: &Path, response: Vec<u8>) -> (JoinHandle<()>, Receiver<Vec<u8>>) {
    let listener = UnixListener::bind(path).unwrap();
    let (sender, receiver) = mpsc::channel();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut length_bytes = [0u8; 4];
        stream.read_exact(&mut length_bytes).unwrap();
        let payload_len = u32::from_be_bytes(length_bytes) as usize;
        let mut payload = vec![0u8; payload_len];
        stream.read_exact(&mut payload).unwrap();
        let mut frame = Vec::with_capacity(4 + payload.len());
        frame.extend_from_slice(&length_bytes);
        frame.extend_from_slice(&payload);
        let _ = sender.send(frame);
        stream.write_all(&response).unwrap();
        stream.flush().unwrap();
    });
    (handle, receiver)
}

fn encode_frame(version: u16, kind: u8, body: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(4 + 3 + body.len());
    frame.extend_from_slice(&(3u32 + body.len() as u32).to_be_bytes());
    frame.extend_from_slice(&version.to_be_bytes());
    frame.push(kind);
    frame.extend_from_slice(body);
    frame
}

#[test]
fn fixed_v1_v2_framing_vectors_match_fixture() {
    // Frozen v1 GetIdentity frame: length=3, version=1, kind=1, empty body.
    let socket = TempSocket::new();
    let fixture = protocol_fixture();
    let v1_identity_value = &fixture["v1"]["identity"];
    let v1_identity: SignerIdentity = serde_json::from_value(v1_identity_value.clone()).unwrap();
    let v1_body = serde_json::to_vec(&v1_identity_value).unwrap();
    let v1_response = encode_frame(1, 1, &v1_body);
    let (handle, captured) = raw_server(socket.path(), v1_response);
    let got = SignerClient::new(socket.config()).get_identity().unwrap();
    assert_eq!(got, v1_identity);
    let frame = captured.recv().unwrap();
    assert_eq!(frame, vec![0, 0, 0, 3, 0, 1, 1]);
    handle.join().unwrap();

    // Frozen v2 GetIdentity EVM frame: length=3+body, version=2, kind=1 and
    // the fixed request envelope JSON body.
    let socket = TempSocket::new();
    let get_identity_evm: SignerGetIdentityRequestV2 =
        serde_json::from_value(fixture["v2"]["requests"]["getIdentityEvm"].clone()).unwrap();
    let expected_body =
        br#"{"get_identity":{"protocol_version":2,"slot":"evm_ecdsa","capability":"evm_ecdsa"}}"#;
    assert_eq!(
        serde_json::to_value(SignerRequestV2::GetIdentity(get_identity_evm.clone())).unwrap(),
        fixture["v2"]["requestEnvelopes"]["getIdentityEvm"]
    );
    let identity_envelope: SignerResponseV2 =
        serde_json::from_value(fixture["v2"]["responseEnvelopes"]["identityEvm"].clone()).unwrap();
    let identity_body = serde_json::to_vec(&identity_envelope).unwrap();
    let v2_response = encode_frame(2, 1, &identity_body);
    let (handle, captured) = raw_server(socket.path(), v2_response);
    let got = SignerClient::new(socket.config())
        .get_identity_v2(&get_identity_evm)
        .unwrap();
    let expected_identity: SignerSlotIdentity = serde_json::from_value(
        fixture["v2"]["identities"]["singleEvmSlotUnlocked"]["slots"][0].clone(),
    )
    .unwrap();
    assert_eq!(got, expected_identity);
    let frame = captured.recv().unwrap();
    assert_eq!(frame, encode_frame(2, 1, expected_body));
    handle.join().unwrap();
}

#[test]
fn v2_evm_ecdsa_sign_roundtrip_uses_fixture_vectors() {
    let fixture = protocol_fixture();
    let eth_request = fixture_evm_request("signMessageEvmEthereum");
    let signed_envelope: SignerResponseV2 =
        serde_json::from_value(fixture["v2"]["responseEnvelopes"]["signedEvm"].clone()).unwrap();
    let expected_signed: SignedMessageV2 =
        serde_json::from_value(fixture["v2"]["signedMessages"]["evmEcdsa"].clone()).unwrap();
    assert_eq!(
        serde_json::to_value(SignerResponseV2::Signed(expected_signed.clone())).unwrap(),
        fixture["v2"]["responseEnvelopes"]["signedEvm"]
    );
    let response_body = serde_json::to_vec(&signed_envelope).unwrap();
    let expected_request_body =
        serde_json::to_vec(&SignerRequestV2::SignMessage(eth_request.clone())).unwrap();
    let socket = TempSocket::new();
    let (handle, captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, request, stream| {
            assert_eq!(request.version, 2);
            assert_eq!(request.kind, 2);
            assert_eq!(request.body, expected_request_body);
            write_frame(stream, 2, 2, &response_body);
        }),
    );
    let signed = SignerClient::new(socket.config())
        .sign_message_v2(&eth_request)
        .unwrap();
    assert_eq!(signed, expected_signed);
    assert_eq!(signed.validate_against_request(&eth_request), Ok(()));
    handle.join().unwrap();
    assert_eq!(captured.recv().unwrap().version, 2);

    // Arbitrum request envelope matches the fixture exactly and returns a
    // chain-bound Arbitrum signed reply.
    let arb_request = fixture_evm_request("signMessageEvmArbitrum");
    assert_eq!(
        serde_json::to_value(SignerRequestV2::SignMessage(arb_request.clone())).unwrap(),
        fixture["v2"]["requestEnvelopes"]["signMessageEvmArbitrum"]
    );
    let arb_signed = evm_signed(&arb_request, evm_identity());
    let arb_body = serde_json::to_vec(&SignerResponseV2::Signed(arb_signed.clone())).unwrap();
    let socket = TempSocket::new();
    let expected_arb_body =
        serde_json::to_vec(&SignerRequestV2::SignMessage(arb_request.clone())).unwrap();
    let (handle, _captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, request, stream| {
            assert_eq!(request.version, 2);
            assert_eq!(request.kind, 2);
            assert_eq!(request.body, expected_arb_body);
            write_frame(stream, 2, 2, &arb_body);
        }),
    );
    let signed = SignerClient::new(socket.config())
        .sign_message_v2(&arb_request)
        .unwrap();
    assert_eq!(signed, arb_signed);
    assert_eq!(signed.validate_against_request(&arb_request), Ok(()));
    handle.join().unwrap();
}

#[test]
fn v2_slot_identity_queries_are_explicit_and_not_guessed() {
    // EVM slot query while locked still returns the public identity and state.
    let socket = TempSocket::new();
    let locked_evm =
        SignerSlotIdentity::evm_ecdsa(evm_public_key(), evm_address(), SignerState::Locked);
    let body = v2_identity_body(&SignerResponseV2::Identity(locked_evm.clone()));
    let expected_body = serde_json::to_vec(&SignerRequestV2::GetIdentity(
        SignerGetIdentityRequestV2::new(
            SIGNER_PROTOCOL_VERSION_V2,
            SignerKeySlot::EvmEcdsa,
            SignerCapability::EvmEcdsa,
        )
        .unwrap(),
    ))
    .unwrap();
    let (handle, _captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, request, stream| {
            assert_eq!(request.version, 2);
            assert_eq!(request.kind, 1);
            assert_eq!(request.body, expected_body);
            write_frame(stream, 2, 1, &body);
        }),
    );
    let got = SignerClient::new(socket.config())
        .get_slot_identity(SignerKeySlot::EvmEcdsa)
        .unwrap();
    assert_eq!(got, locked_evm);
    assert_eq!(got.slot(), SignerKeySlot::EvmEcdsa);
    assert_eq!(got.capability(), SignerCapability::EvmEcdsa);
    assert_eq!(got.unlock_state(), SignerState::Locked);
    handle.join().unwrap();

    // Solana slot query returns a Solana-only slot identity.
    let socket = TempSocket::new();
    let solana = SignerSlotIdentity::solana_ed25519(
        SignerPublicKey::from_bytes([0x33u8; 32]),
        SignerState::Unlocked,
    );
    let body = v2_identity_body(&SignerResponseV2::Identity(solana.clone()));
    let expected_body = serde_json::to_vec(&SignerRequestV2::GetIdentity(
        SignerGetIdentityRequestV2::new(
            SIGNER_PROTOCOL_VERSION_V2,
            SignerKeySlot::SolanaEd25519,
            SignerCapability::SolanaEd25519,
        )
        .unwrap(),
    ))
    .unwrap();
    let (handle, _captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, request, stream| {
            assert_eq!(request.version, 2);
            assert_eq!(request.body, expected_body);
            write_frame(stream, 2, 1, &body);
        }),
    );
    let got = SignerClient::new(socket.config())
        .get_slot_identity(SignerKeySlot::SolanaEd25519)
        .unwrap();
    assert_eq!(got, solana);
    assert_eq!(got.chains(), &[SignerChain::SolanaMainnetBeta]);
    handle.join().unwrap();

    // Requesting the EVM slot from a Solana-only signer returns the explicit
    // unsupported-capability protocol error.
    let socket = TempSocket::new();
    let error_body = serde_json::to_vec(&SignerResponseV2::Error(
        SignerProtocolError::UnsupportedCapability,
    ))
    .unwrap();
    let (handle, _captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, _request, stream| {
            write_frame(stream, 2, 3, &error_body);
        }),
    );
    let error = SignerClient::new(socket.config())
        .get_slot_identity(SignerKeySlot::EvmEcdsa)
        .unwrap_err();
    assert_eq!(
        error,
        SignerClientError::Protocol(SignerProtocolError::UnsupportedCapability)
    );
    assert_eq!(
        error.protocol(),
        Some(SignerProtocolError::UnsupportedCapability)
    );
    assert_eq!(error.write_code(), None);
    handle.join().unwrap();

    // A reply identity for the wrong slot is refused, never accepted as the
    // requested slot or downgraded to another scheme.
    let socket = TempSocket::new();
    let wrong_slot = SignerSlotIdentity::solana_ed25519(
        SignerPublicKey::from_bytes([0x33u8; 32]),
        SignerState::Unlocked,
    );
    let body = v2_identity_body(&SignerResponseV2::Identity(wrong_slot));
    let (handle, _captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, _request, stream| {
            write_frame(stream, 2, 1, &body);
        }),
    );
    let error = SignerClient::new(socket.config())
        .get_slot_identity(SignerKeySlot::EvmEcdsa)
        .unwrap_err();
    assert_eq!(
        error,
        SignerClientError::Protocol(SignerProtocolError::SlotMismatch)
    );
    handle.join().unwrap();
}

#[test]
fn v2_rejects_wrong_chain_scheme_identity_digest_and_locked() {
    let request = evm_request(
        "req-v2-evm-eth",
        SignerChain::EthereumMainnet,
        &[222, 173, 190, 239],
        [0x0au8; 32],
    );
    let cases: Vec<(SignerResponseV2, SignerProtocolError)> = vec![
        (
            SignerResponseV2::Signed(
                SignedMessageV2::new(
                    2,
                    request.request_id().clone(),
                    request.message_digest(),
                    SignatureScheme::EvmEcdsa,
                    SignerChain::ArbitrumOne,
                    SignerKeySlot::EvmEcdsa,
                    SignerCapability::EvmEcdsa,
                    evm_identity(),
                    SignerSignature::EvmEcdsa(evm_signature()),
                )
                .unwrap(),
            ),
            SignerProtocolError::ChainMismatch,
        ),
        (
            SignerResponseV2::Signed(
                SignedMessageV2::new(
                    2,
                    request.request_id().clone(),
                    request.message_digest(),
                    SignatureScheme::Ed25519,
                    SignerChain::SolanaMainnetBeta,
                    SignerKeySlot::SolanaEd25519,
                    SignerCapability::SolanaEd25519,
                    solana_identity(),
                    SignerSignature::Ed25519(SignatureBytes::from_bytes([0x44u8; 64])),
                )
                .unwrap(),
            ),
            SignerProtocolError::SchemeMismatch,
        ),
        (
            SignerResponseV2::Signed(
                SignedMessageV2::new(
                    2,
                    request.request_id().clone(),
                    request.message_digest(),
                    SignatureScheme::EvmEcdsa,
                    SignerChain::EthereumMainnet,
                    SignerKeySlot::EvmEcdsa,
                    SignerCapability::EvmEcdsa,
                    SignerSlotPublicIdentity::evm_ecdsa(
                        EvmPublicKey::from_bytes([0x55u8; 64]).unwrap(),
                        EvmAddress::from_bytes([0x66u8; 20]).unwrap(),
                    ),
                    SignerSignature::EvmEcdsa(evm_signature()),
                )
                .unwrap(),
            ),
            SignerProtocolError::ExpectedIdentityMismatch,
        ),
        (
            SignerResponseV2::Signed(
                SignedMessageV2::new(
                    2,
                    RequestId("other-request".to_string()),
                    request.message_digest(),
                    SignatureScheme::EvmEcdsa,
                    SignerChain::EthereumMainnet,
                    SignerKeySlot::EvmEcdsa,
                    SignerCapability::EvmEcdsa,
                    evm_identity(),
                    SignerSignature::EvmEcdsa(evm_signature()),
                )
                .unwrap(),
            ),
            SignerProtocolError::InvalidRequest,
        ),
        (
            SignerResponseV2::Signed(
                SignedMessageV2::new(
                    2,
                    request.request_id().clone(),
                    MessageDigest::from_bytes([0x0bu8; 32]),
                    SignatureScheme::EvmEcdsa,
                    SignerChain::EthereumMainnet,
                    SignerKeySlot::EvmEcdsa,
                    SignerCapability::EvmEcdsa,
                    evm_identity(),
                    SignerSignature::EvmEcdsa(evm_signature()),
                )
                .unwrap(),
            ),
            SignerProtocolError::InvalidRequest,
        ),
        (
            SignerResponseV2::Error(SignerProtocolError::SignerLocked),
            SignerProtocolError::SignerLocked,
        ),
        (
            SignerResponseV2::Error(SignerProtocolError::ChainMismatch),
            SignerProtocolError::ChainMismatch,
        ),
        (
            SignerResponseV2::Error(SignerProtocolError::ExpectedIdentityMismatch),
            SignerProtocolError::ExpectedIdentityMismatch,
        ),
        (
            SignerResponseV2::Error(SignerProtocolError::SlotMismatch),
            SignerProtocolError::SlotMismatch,
        ),
    ];
    for (response, expected) in cases {
        let socket = TempSocket::new();
        let body = serde_json::to_vec(&response).unwrap();
        let (handle, _captured) = fake_server(
            socket.path(),
            1,
            Arc::new(move |_index, request_frame, stream| {
                assert_eq!(request_frame.version, 2);
                let kind = match serde_json::from_slice::<SignerResponseV2>(&body).unwrap() {
                    SignerResponseV2::Identity(_) => 1,
                    SignerResponseV2::Signed(_) => 2,
                    SignerResponseV2::Error(_) => 3,
                    SignerResponseV2::EventAccountAllocated(_) => 4,
                    SignerResponseV2::EventAccountSigned(_) => 5,
                    SignerResponseV2::EventAccountRetired(_) => 6,
                };
                write_frame(stream, 2, kind, &body);
            }),
        );
        let result = SignerClient::new(socket.config()).sign_message_v2(&request);
        match expected {
            SignerProtocolError::SignerLocked => {
                assert_eq!(
                    result.unwrap_err(),
                    SignerClientError::Protocol(SignerProtocolError::SignerLocked)
                );
            }
            _ => {
                assert_eq!(
                    result.unwrap_err(),
                    SignerClientError::Protocol(expected),
                    "unexpected result for {expected:?}"
                );
            }
        }
        handle.join().unwrap();
    }
}

#[test]
fn v2_client_against_v1_only_signer_reports_protocol_version_without_downgrade() {
    // A v1-only server answers a v2 frame with its frozen version-1 error
    // frame and ContractViolation code. The v2 client must surface an explicit
    // protocol-version refusal, not fall back to v1 framing.
    let socket = TempSocket::new();
    let (handle, captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, request, stream| {
            assert_eq!(request.version, 2);
            assert_eq!(request.kind, 1);
            write_frame(stream, 1, 3, &error_body(WriteErrorCode::ContractViolation));
        }),
    );
    let error = SignerClient::new(socket.config())
        .get_slot_identity(SignerKeySlot::EvmEcdsa)
        .unwrap_err();
    assert_eq!(
        error,
        SignerClientError::Protocol(SignerProtocolError::UnsupportedProtocolVersion)
    );
    let captured = captured.recv().unwrap();
    assert_eq!(captured.version, 2);
    assert_eq!(
        serde_json::from_slice::<SignerRequestV2>(&captured.body).unwrap(),
        SignerRequestV2::GetIdentity(
            SignerGetIdentityRequestV2::new(
                SIGNER_PROTOCOL_VERSION_V2,
                SignerKeySlot::EvmEcdsa,
                SignerCapability::EvmEcdsa,
            )
            .unwrap()
        )
    );
    handle.join().unwrap();

    let socket = TempSocket::new();
    let request = evm_request(
        "req-v2-evm-eth",
        SignerChain::EthereumMainnet,
        &[222, 173, 190, 239],
        [0x0au8; 32],
    );
    let (handle, captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, request_frame, stream| {
            assert_eq!(request_frame.version, 2);
            assert_eq!(request_frame.kind, 2);
            write_frame(stream, 1, 3, &error_body(WriteErrorCode::ContractViolation));
        }),
    );
    let error = SignerClient::new(socket.config())
        .sign_message_v2(&request)
        .unwrap_err();
    assert_eq!(
        error,
        SignerClientError::Protocol(SignerProtocolError::UnsupportedProtocolVersion)
    );
    assert_eq!(captured.recv().unwrap().version, 2);
    handle.join().unwrap();

    // A v2 server's explicit protocol error is forwarded intact.
    let socket = TempSocket::new();
    let body = serde_json::to_vec(&SignerResponseV2::Error(
        SignerProtocolError::UnsupportedProtocolVersion,
    ))
    .unwrap();
    let (handle, _captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, _request, stream| {
            write_frame(stream, 2, 3, &body);
        }),
    );
    assert_eq!(
        SignerClient::new(socket.config())
            .sign_message_v2(&request)
            .unwrap_err(),
        SignerClientError::Protocol(SignerProtocolError::UnsupportedProtocolVersion)
    );
    handle.join().unwrap();
}

#[test]
fn v2_offline_malformed_and_large_messages_fail_closed() {
    let request = evm_request(
        "req-v2-evm-eth",
        SignerChain::EthereumMainnet,
        &[222, 173, 190, 239],
        [0x0au8; 32],
    );
    // Offline signer maps to SignerUnavailable without falling back.
    let missing = TempSocket::new();
    let client = SignerClient::new(missing.config());
    assert_eq!(
        client
            .get_slot_identity(SignerKeySlot::EvmEcdsa)
            .unwrap_err(),
        SignerClientError::Write(WriteErrorCode::SignerUnavailable)
    );
    assert_eq!(
        client.sign_message_v2(&request).unwrap_err(),
        SignerClientError::Write(WriteErrorCode::SignerUnavailable)
    );

    // Malformed body, wrong frame kind for the envelope, and unknown frame
    // version all fail closed.
    let cases: Vec<(u16, u8, Vec<u8>, SignerClientError)> = vec![
        (
            2,
            2,
            b"not-json".to_vec(),
            SignerClientError::Write(WriteErrorCode::ContractViolation),
        ),
        (
            2,
            1,
            serde_json::to_vec(&SignerResponseV2::Signed(evm_signed(
                &request,
                evm_identity(),
            )))
            .unwrap(),
            SignerClientError::Write(WriteErrorCode::ContractViolation),
        ),
        (
            99,
            2,
            b"{}".to_vec(),
            SignerClientError::Protocol(SignerProtocolError::UnsupportedProtocolVersion),
        ),
    ];
    for (version, kind, body, expected) in cases {
        let socket = TempSocket::new();
        let (handle, _captured) = fake_server(
            socket.path(),
            1,
            Arc::new(move |_index, _request, stream| {
                write_frame(stream, version, kind, &body);
            }),
        );
        let error = SignerClient::new(socket.config())
            .sign_message_v2(&request)
            .unwrap_err();
        assert_eq!(error, expected);
        handle.join().unwrap();
    }

    // EVM messages larger than the Solana v1 1,232-byte cap are accepted up to
    // the v2 signer message limit, and the reply must match the digest.
    let large_message = vec![0x5au8; 5_000];
    let large_request = evm_request(
        "req-v2-evm-large",
        SignerChain::ArbitrumOne,
        &large_message,
        [0x0cu8; 32],
    );
    let signed = evm_signed(&large_request, evm_identity());
    let body = serde_json::to_vec(&SignerResponseV2::Signed(signed.clone())).unwrap();
    let socket = TempSocket::new();
    let (handle, captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, request_frame, stream| {
            assert_eq!(request_frame.version, 2);
            assert_eq!(request_frame.kind, 2);
            write_frame(stream, 2, 2, &body);
        }),
    );
    let got = SignerClient::new(socket.config())
        .sign_message_v2(&large_request)
        .unwrap();
    assert_eq!(got, signed);
    assert_eq!(got.validate_against_request(&large_request), Ok(()));
    let seen = captured.recv().unwrap();
    let decoded: SignerRequestV2 = serde_json::from_slice(&seen.body).unwrap();
    match decoded {
        SignerRequestV2::SignMessage(sent) => {
            assert_eq!(sent.message_bytes(), large_message.as_slice());
            assert_eq!(
                sent.message_digest(),
                MessageDigest::from_bytes([0x0cu8; 32])
            );
        }
        other => panic!("expected sign_message envelope, got {other:?}"),
    }
    handle.join().unwrap();

    // Oversized outgoing v2 frame is rejected locally before sending.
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
        uniclaviger_data::write::SignerSocketPath::parse(socket.path().to_str().unwrap()).unwrap(),
        128,
    )
    .unwrap();
    let client = SignerClient::new(config);
    let oversized = evm_request(
        "req-v2-evm-too-large",
        SignerChain::EthereumMainnet,
        &vec![0x5au8; 400],
        [0x0cu8; 32],
    );
    assert_eq!(
        client.sign_message_v2(&oversized).unwrap_err(),
        SignerClientError::Write(WriteErrorCode::ContractViolation)
    );
    drop(client);
    handle.join().unwrap();
}

#[test]
fn event_account_capability_v2_roundtrip_and_binding_fail_closed() {
    use uniclaviger_data::bridge::{BridgeTransferId, BridgeWriteStep};
    use uniclaviger_data::signer::{
        SignerAllocateEventAccountRequest, SignerEventAccountAllocation,
        SignerEventAccountCapability, SignerEventAccountHandle, SignerEventAccountRetirement,
        SignerEventAccountSignature, SignerRetireEventAccountRequest,
        SignerSignEventAccountRequest,
    };

    let transfer = BridgeTransferId::parse("bridge-client-event-1").unwrap();
    let handle = SignerEventAccountHandle::parse("event-client-handle-1").unwrap();
    let event_key = SignerPublicKey::from_bytes([0x61u8; 32]);
    let message = b"exact frozen burn message bytes".to_vec();
    let message_digest = {
        let hash = Sha256::digest(&message);
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(&hash);
        MessageDigest::from_bytes(bytes)
    };
    let allocate_request = SignerAllocateEventAccountRequest::new(
        SIGNER_PROTOCOL_VERSION_V2,
        transfer.clone(),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
    )
    .unwrap();
    let allocation = SignerEventAccountAllocation::new(
        SIGNER_PROTOCOL_VERSION_V2,
        handle.clone(),
        transfer.clone(),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        event_key.clone(),
        300_000,
    )
    .unwrap();
    let expected_allocate_body = serde_json::to_vec(&SignerRequestV2::AllocateEventAccount(
        allocate_request.clone(),
    ))
    .unwrap();
    let response_body =
        serde_json::to_vec(&SignerResponseV2::EventAccountAllocated(allocation.clone())).unwrap();
    let socket = TempSocket::new();
    let (server, captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, request, stream| {
            assert_eq!(request.version, 2);
            assert_eq!(request.kind, 3);
            assert_eq!(request.body, expected_allocate_body);
            write_frame(stream, 2, 4, &response_body);
        }),
    );
    let got = SignerClient::new(socket.config())
        .allocate_event_account(&allocate_request)
        .unwrap();
    assert_eq!(got, allocation);
    assert_eq!(got.handle(), &handle);
    assert_eq!(got.event_public_key(), &event_key);
    assert_eq!(got.capability_expires_at_ms(), 300_000);
    server.join().unwrap();
    assert_eq!(captured.recv().unwrap().kind, 3);

    // Wrong allocation binding in the reply is refused.
    let wrong_allocation = SignerEventAccountAllocation::new(
        SIGNER_PROTOCOL_VERSION_V2,
        handle.clone(),
        BridgeTransferId::parse("bridge-other").unwrap(),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        event_key.clone(),
        300_000,
    )
    .unwrap();
    let wrong_body =
        serde_json::to_vec(&SignerResponseV2::EventAccountAllocated(wrong_allocation)).unwrap();
    let socket = TempSocket::new();
    let (server, _captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, _request, stream| {
            write_frame(stream, 2, 4, &wrong_body);
        }),
    );
    assert_eq!(
        SignerClient::new(socket.config())
            .allocate_event_account(&allocate_request)
            .unwrap_err(),
        SignerClientError::Protocol(SignerProtocolError::EventAccountBindingMismatch)
    );
    server.join().unwrap();

    // Event-account exact digest signing roundtrip.
    let sign_request = SignerSignEventAccountRequest::new(
        SIGNER_PROTOCOL_VERSION_V2,
        RequestId("req-client-event-1".to_string()),
        handle.clone(),
        transfer.clone(),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        event_key.clone(),
        message.clone(),
        message_digest,
    )
    .unwrap();
    let event_signature = SignerEventAccountSignature::new(
        SIGNER_PROTOCOL_VERSION_V2,
        RequestId("req-client-event-1".to_string()),
        handle.clone(),
        transfer.clone(),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        event_key.clone(),
        message_digest,
        SignatureBytes::from_bytes([0x71u8; 64]),
        300_000,
    )
    .unwrap();
    let expected_sign_body = serde_json::to_vec(&SignerRequestV2::SignEventAccountDigest(
        sign_request.clone(),
    ))
    .unwrap();
    let signed_body = serde_json::to_vec(&SignerResponseV2::EventAccountSigned(
        event_signature.clone(),
    ))
    .unwrap();
    let socket = TempSocket::new();
    let (server, captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, request, stream| {
            assert_eq!(request.version, 2);
            assert_eq!(request.kind, 4);
            assert_eq!(request.body, expected_sign_body);
            write_frame(stream, 2, 5, &signed_body);
        }),
    );
    let signed = SignerClient::new(socket.config())
        .sign_event_account_digest(&sign_request)
        .unwrap();
    assert_eq!(signed, event_signature);
    assert_eq!(signed.signature().bytes().len(), 64);
    server.join().unwrap();
    assert_eq!(captured.recv().unwrap().kind, 4);

    // Digest mismatch is rejected locally before any connection attempt.
    let bad_digest_request = SignerSignEventAccountRequest::new(
        SIGNER_PROTOCOL_VERSION_V2,
        RequestId("req-client-event-bad".to_string()),
        handle.clone(),
        transfer.clone(),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        event_key.clone(),
        message.clone(),
        MessageDigest::from_bytes([0u8; 32]),
    )
    .unwrap();
    let missing = TempSocket::new();
    assert_eq!(
        SignerClient::new(missing.config())
            .sign_event_account_digest(&bad_digest_request)
            .unwrap_err(),
        SignerClientError::Protocol(SignerProtocolError::InvalidRequest)
    );

    // Wrong signer reply binding/digest is refused.
    let wrong_reply = SignerEventAccountSignature::new(
        SIGNER_PROTOCOL_VERSION_V2,
        RequestId("req-client-event-1".to_string()),
        handle.clone(),
        BridgeTransferId::parse("bridge-other").unwrap(),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        event_key.clone(),
        message_digest,
        SignatureBytes::from_bytes([0x71u8; 64]),
        300_000,
    )
    .unwrap();
    let wrong_reply_body =
        serde_json::to_vec(&SignerResponseV2::EventAccountSigned(wrong_reply)).unwrap();
    let socket = TempSocket::new();
    let (server, _captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, _request, stream| {
            write_frame(stream, 2, 5, &wrong_reply_body);
        }),
    );
    assert_eq!(
        SignerClient::new(socket.config())
            .sign_event_account_digest(&sign_request)
            .unwrap_err(),
        SignerClientError::Protocol(SignerProtocolError::EventAccountBindingMismatch)
    );
    server.join().unwrap();

    // Retirement roundtrip and binding failure.
    let retire_request = SignerRetireEventAccountRequest::new(
        SIGNER_PROTOCOL_VERSION_V2,
        handle.clone(),
        transfer.clone(),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        event_key.clone(),
    )
    .unwrap();
    let retirement = SignerEventAccountRetirement::new(
        SIGNER_PROTOCOL_VERSION_V2,
        handle.clone(),
        transfer.clone(),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        event_key.clone(),
        true,
    )
    .unwrap();
    let expected_retire_body =
        serde_json::to_vec(&SignerRequestV2::RetireEventAccount(retire_request.clone())).unwrap();
    let retire_body =
        serde_json::to_vec(&SignerResponseV2::EventAccountRetired(retirement.clone())).unwrap();
    let socket = TempSocket::new();
    let (server, captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, request, stream| {
            assert_eq!(request.version, 2);
            assert_eq!(request.kind, 5);
            assert_eq!(request.body, expected_retire_body);
            write_frame(stream, 2, 6, &retire_body);
        }),
    );
    let retired = SignerClient::new(socket.config())
        .retire_event_account(&retire_request)
        .unwrap();
    assert_eq!(retired, retirement);
    assert!(retired.retired());
    server.join().unwrap();
    assert_eq!(captured.recv().unwrap().kind, 5);

    let wrong_retire_reply = SignerEventAccountRetirement::new(
        SIGNER_PROTOCOL_VERSION_V2,
        handle,
        BridgeTransferId::parse("bridge-other").unwrap(),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        event_key,
        true,
    )
    .unwrap();
    let wrong_retire_body =
        serde_json::to_vec(&SignerResponseV2::EventAccountRetired(wrong_retire_reply)).unwrap();
    let socket = TempSocket::new();
    let (server, _captured) = fake_server(
        socket.path(),
        1,
        Arc::new(move |_index, _request, stream| {
            write_frame(stream, 2, 6, &wrong_retire_body);
        }),
    );
    assert_eq!(
        SignerClient::new(socket.config())
            .retire_event_account(&retire_request)
            .unwrap_err(),
        SignerClientError::Protocol(SignerProtocolError::EventAccountBindingMismatch)
    );
    server.join().unwrap();

    // Offline signer fails closed for every event capability operation.
    let missing = TempSocket::new();
    let offline = SignerClient::new(missing.config());
    assert_eq!(
        offline
            .allocate_event_account(&allocate_request)
            .unwrap_err(),
        SignerClientError::Write(WriteErrorCode::SignerUnavailable)
    );
    assert_eq!(
        offline
            .sign_event_account_digest(&sign_request)
            .unwrap_err(),
        SignerClientError::Write(WriteErrorCode::SignerUnavailable)
    );
    assert_eq!(
        offline.retire_event_account(&retire_request).unwrap_err(),
        SignerClientError::Write(WriteErrorCode::SignerUnavailable)
    );
}
