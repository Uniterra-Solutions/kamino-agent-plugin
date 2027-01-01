//! Dependency-free allowlist test for the signer-client public surface.

use std::fs;
use std::path::{Path, PathBuf};

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
        .map(|entry| entry.expect("read dir entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn strip_comments(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut block_depth = 0usize;
    let mut in_string = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if block_depth > 0 {
            if index + 1 < bytes.len() && byte == b'/' && bytes[index + 1] == b'*' {
                block_depth += 1;
                index += 2;
            } else if index + 1 < bytes.len() && byte == b'*' && bytes[index + 1] == b'/' {
                block_depth -= 1;
                index += 2;
            } else {
                if byte == b'\n' {
                    out.push(b'\n');
                }
                index += 1;
            }
            continue;
        }
        if in_string {
            out.push(byte);
            if byte == b'\\' && index + 1 < bytes.len() {
                out.push(bytes[index + 1]);
                index += 2;
                continue;
            }
            if byte == b'"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if byte == b'"' {
            in_string = true;
            out.push(byte);
            index += 1;
            continue;
        }
        if index + 1 < bytes.len() && byte == b'/' && bytes[index + 1] == b'/' {
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
            continue;
        }
        if index + 1 < bytes.len() && byte == b'/' && bytes[index + 1] == b'*' {
            block_depth = 1;
            index += 2;
            continue;
        }
        out.push(byte);
        index += 1;
    }
    String::from_utf8(out).expect("comment stripping preserves UTF-8")
}

#[test]
fn signer_client_public_surface_matches_frozen_allowlist() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source_root = manifest_dir.join("src");
    let mut files = Vec::new();
    collect_rs(&source_root, &mut files);
    let mut declarations = Vec::new();
    for file in &files {
        let relative = file
            .strip_prefix(&source_root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let source = fs::read_to_string(file).unwrap();
        for line in strip_comments(&source).lines() {
            let trimmed = line.trim();
            if trimmed.split_whitespace().any(|token| token == "pub") {
                declarations.push((relative.clone(), trimmed.to_string()));
            }
        }
    }
    declarations.sort();
    let mut expected: Vec<(String, String)> = [
        ("client.rs", "pub const DEFAULT_IO_TIMEOUT: Duration = Duration::from_secs(10);"),
        ("client.rs", "pub enum SignerClientError {"),
        ("client.rs", "pub fn allocate_event_account("),
        ("client.rs", "pub fn config(&self) -> &SignerConnectionConfig {"),
        ("client.rs", "pub fn get_identity(&self) -> Result<SignerIdentity, WriteErrorCode> {"),
        ("client.rs", "pub fn get_identity_v2("),
        ("client.rs", "pub fn get_slot_identity("),
        ("client.rs", "pub fn new(config: SignerConnectionConfig) -> Self {"),
        ("client.rs", "pub fn protocol(self) -> Option<SignerProtocolError> {"),
        ("client.rs", "pub fn retire_event_account("),
        ("client.rs", "pub fn sign_event_account_digest("),
        ("client.rs", "pub fn sign_message("),
        ("client.rs", "pub fn sign_message_expecting("),
        ("client.rs", "pub fn sign_message_v2("),
        ("client.rs", "pub fn with_timeout("),
        ("client.rs", "pub fn write_code(self) -> Option<WriteErrorCode> {"),
        ("client.rs", "pub struct SignerClient {"),
        ("lib.rs", "pub use client::{DEFAULT_IO_TIMEOUT, SignerClient, SignerClientError};"),
        ("lib.rs", "pub use protocol::{"),
        ("protocol.rs", "pub const SIGN_FRAME_VERSION: u16 = 1;"),
        ("protocol.rs", "pub const SIGN_FRAME_VERSION_V2: u16 = 2;"),
        ("protocol.rs", "pub const SIGN_KIND_GET_IDENTITY: u8 = 1;"),
        ("protocol.rs", "pub const SIGN_KIND_SIGN_MESSAGE: u8 = 2;"),
        ("protocol.rs", "pub decode_request_flow {"),
        ("protocol.rs", "pub decode_request_v2_flow {"),
        ("protocol.rs", "pub encode_reply_flow {"),
        ("protocol.rs", "pub encode_reply_v2_flow {"),
        ("protocol.rs", "pub encode_request_v2_flow {"),
        ("protocol.rs", "pub enum DecodeRequestOutcome {"),
        ("protocol.rs", "pub enum DecodeRequestV2Outcome {"),
        ("protocol.rs", "pub enum EncodeReplyOutcome {"),
        ("protocol.rs", "pub enum EncodeReplyV2Outcome {"),
        ("protocol.rs", "pub enum EncodeRequestV2Outcome {"),
        ("protocol.rs", "pub enum PrepareRequestInput {"),
        ("protocol.rs", "pub enum PrepareRequestOutcome {"),
        ("protocol.rs", "pub enum SignReply {"),
        ("protocol.rs", "pub enum ValidateReplyExpectation {"),
        ("protocol.rs", "pub enum ValidateReplyOutcome {"),
        ("protocol.rs", "pub enum ValidateReplyV2Expectation {"),
        ("protocol.rs", "pub enum ValidateReplyV2Outcome {"),
        ("protocol.rs", "pub fn body(&self) -> &[u8] {"),
        (
            "protocol.rs",
            "pub fn decode_request(&self, version: u16, kind: u8, body: &[u8]) -> DecodeRequestOutcome {",
        ),
        (
            "protocol.rs",
            "pub fn decode_request(&self, version: u16, kind: u8, body: &[u8]) -> DecodeRequestV2Outcome {",
        ),
        ("protocol.rs", "pub fn encode_reply("),
        ("protocol.rs", "pub fn encode_reply(&self, reply: &SignReply, max_frame_bytes: u32) -> EncodeReplyOutcome {"),
        ("protocol.rs", "pub fn encode_request("),
        ("protocol.rs", "pub fn error_code(&self) -> Option<WriteErrorCode> {"),
        ("protocol.rs", "pub fn error_code(&self) -> Option<WriteErrorCode> {"),
        ("protocol.rs", "pub fn error_code(&self) -> Option<WriteErrorCode> {"),
        ("protocol.rs", "pub fn frame(&self) -> &Frame {"),
        ("protocol.rs", "pub fn into_process_result(self) -> ProcessResult<SignMessageRequest> {"),
        ("protocol.rs", "pub fn into_request(self) -> SignMessageRequest {"),
        ("protocol.rs", "pub fn kind(&self) -> u8 {"),
        ("protocol.rs", "pub fn new() -> Self {"),
        ("protocol.rs", "pub fn new() -> Self {"),
        ("protocol.rs", "pub fn new() -> Self {"),
        ("protocol.rs", "pub fn new() -> Self {"),
        ("protocol.rs", "pub fn new() -> Self {"),
        ("protocol.rs", "pub fn new() -> Self {"),
        ("protocol.rs", "pub fn new() -> Self {"),
        ("protocol.rs", "pub fn new() -> Self {"),
        ("protocol.rs", "pub fn prepare(&self, input: PrepareRequestInput) -> PrepareRequestOutcome {"),
        ("protocol.rs", "pub fn request(&self) -> &SignMessageRequest {"),
        ("protocol.rs", "pub fn terminal_state(&self) -> decode_request_flow::State {"),
        ("protocol.rs", "pub fn terminal_state(&self) -> decode_request_v2_flow::State {"),
        ("protocol.rs", "pub fn terminal_state(&self) -> encode_reply_flow::State {"),
        ("protocol.rs", "pub fn terminal_state(&self) -> encode_reply_v2_flow::State {"),
        ("protocol.rs", "pub fn terminal_state(&self) -> encode_request_v2_flow::State {"),
        ("protocol.rs", "pub fn terminal_state(&self) -> prepare_request_flow::State {"),
        ("protocol.rs", "pub fn terminal_state(&self) -> validate_reply_flow::State {"),
        ("protocol.rs", "pub fn terminal_state(&self) -> validate_reply_v2_flow::State {"),
        ("protocol.rs", "pub fn to_bytes(&self) -> Vec<u8> {"),
        ("protocol.rs", "pub fn validate_reply("),
        ("protocol.rs", "pub fn validate_reply("),
        ("protocol.rs", "pub fn version(&self) -> u16 {"),
        ("protocol.rs", "pub prepare_request_flow {"),
        ("protocol.rs", "pub struct BoundRequest {"),
        ("protocol.rs", "pub struct DecodeRequestTask;"),
        ("protocol.rs", "pub struct DecodeRequestV2Task;"),
        ("protocol.rs", "pub struct EncodeReplyTask;"),
        ("protocol.rs", "pub struct EncodeReplyV2Task;"),
        ("protocol.rs", "pub struct EncodeRequestV2Task;"),
        ("protocol.rs", "pub struct Frame {"),
        ("protocol.rs", "pub struct PrepareRequestTask;"),
        ("protocol.rs", "pub struct ValidateReplyTask;"),
        ("protocol.rs", "pub struct ValidateReplyV2Task;"),
        ("protocol.rs", "pub validate_reply_flow {"),
        ("protocol.rs", "pub validate_reply_v2_flow {"),
    ]
    .into_iter()
    .map(|(file, text): (&str, &str)| (file.to_string(), text.to_string()))
    .collect();
    expected.sort();
    assert_eq!(
        declarations, expected,
        "only the frozen signer-client contract may be public"
    );

    let lib = fs::read_to_string(source_root.join("lib.rs")).unwrap();
    assert!(lib.contains("compile_fail"));
    assert!(!lib.contains("pub mod control"));
    let mut exports: Vec<&str> = Vec::new();
    let mut remaining = lib.as_str();
    while let Some((_, tail)) = remaining.split_once("pub use ") {
        let (block, rest) = tail
            .split_once("};")
            .expect("lib re-export block is terminated");
        if let Some((_, names)) = block.split_once("::{") {
            exports.extend(
                names
                    .split(',')
                    .map(str::trim)
                    .filter(|name| !name.is_empty()),
            );
        }
        remaining = rest;
    }
    exports.sort();
    assert_eq!(
        exports,
        vec![
            "BoundRequest",
            "DEFAULT_IO_TIMEOUT",
            "DecodeRequestOutcome",
            "DecodeRequestTask",
            "DecodeRequestV2Outcome",
            "DecodeRequestV2Task",
            "EncodeReplyOutcome",
            "EncodeReplyTask",
            "EncodeReplyV2Outcome",
            "EncodeReplyV2Task",
            "EncodeRequestV2Outcome",
            "EncodeRequestV2Task",
            "Frame",
            "PrepareRequestInput",
            "PrepareRequestOutcome",
            "PrepareRequestTask",
            "SIGN_FRAME_VERSION",
            "SIGN_FRAME_VERSION_V2",
            "SIGN_KIND_GET_IDENTITY",
            "SIGN_KIND_SIGN_MESSAGE",
            "SignReply",
            "SignerClient",
            "SignerClientError",
            "ValidateReplyExpectation",
            "ValidateReplyOutcome",
            "ValidateReplyTask",
            "ValidateReplyV2Expectation",
            "ValidateReplyV2Outcome",
            "ValidateReplyV2Task",
            "decode_request_flow",
            "decode_request_v2_flow",
            "encode_reply_flow",
            "encode_reply_v2_flow",
            "encode_request_v2_flow",
            "prepare_request_flow",
            "validate_reply_flow",
            "validate_reply_v2_flow",
        ],
        "only the single v1 codec/binding operations and plus additive v2 signer-client exports may be public"
    );
    let client = fs::read_to_string(source_root.join("client.rs")).unwrap();
    let code = strip_comments(&client);
    assert!(
        !code.contains(concat!("prepare_sign_request")),
        "bare legacy prepare helper and task wrapper must stay withdrawn"
    );
    assert!(
        !code.contains(concat!("PrepareSignRequestTask")),
        "old descriptor task wrapper must stay withdrawn from signer-client"
    );
    let protocol = fs::read_to_string(source_root.join("protocol.rs")).unwrap();
    let protocol_code = strip_comments(&protocol);
    for required in [
        concat!("pub struct ", "PrepareRequestTask;"),
        concat!("pub struct ", "DecodeRequestTask;"),
        concat!("pub struct ", "EncodeReplyTask;"),
        concat!("pub struct ", "ValidateReplyTask;"),
        concat!("pub struct ", "EncodeRequestV2Task;"),
        concat!("pub struct ", "DecodeRequestV2Task;"),
        concat!("pub struct ", "EncodeReplyV2Task;"),
        concat!("pub struct ", "ValidateReplyV2Task;"),
        concat!("pub fn ", "prepare("),
        concat!("pub fn ", "decode_request("),
        concat!("pub fn ", "encode_reply("),
        concat!("pub fn ", "validate_reply("),
        concat!("pub fn ", "encode_request("),
    ] {
        assert!(
            protocol_code.contains(required),
            "v1/v2 codec/binding operation entry must be public: {required}"
        );
    }
    for flow in [
        concat!("pub ", "prepare_request_flow {"),
        concat!("pub ", "decode_request_flow {"),
        concat!("pub ", "encode_reply_flow {"),
        concat!("pub ", "validate_reply_flow {"),
        concat!("pub ", "encode_request_v2_flow {"),
        concat!("pub ", "decode_request_v2_flow {"),
        concat!("pub ", "encode_reply_v2_flow {"),
        concat!("pub ", "validate_reply_v2_flow {"),
    ] {
        assert!(
            protocol_code.contains(flow),
            "closed operation machine must be declared: {flow}"
        );
    }
    for expected_const in [
        concat!("pub const ", "SIGN_FRAME_VERSION: u16 = 1;"),
        concat!("pub const ", "SIGN_FRAME_VERSION_V2: u16 = 2;"),
        concat!("pub const ", "SIGN_KIND_GET_IDENTITY: u8 = 1;"),
        concat!("pub const ", "SIGN_KIND_SIGN_MESSAGE: u8 = 2;"),
    ] {
        assert!(
            protocol_code.contains(expected_const),
            "sign frame protocol constant must be public: {expected_const}"
        );
    }
    assert_eq!(
        protocol_code.matches("open {}").count(),
        8,
        "all eight v1/v2 codec/binding operation machines must close open explicitly"
    );
    assert!(
        !protocol_code.contains("pub mod control")
            && !protocol_code.contains("control_socket")
            && !protocol_code.contains("ControlRequest"),
        "signer-client must expose only the control-free sign codec"
    );
}
