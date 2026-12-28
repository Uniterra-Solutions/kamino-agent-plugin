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
        (
            "client.rs",
            "pub const DEFAULT_IO_TIMEOUT: Duration = Duration::from_secs(10);",
        ),
        ("client.rs", concat!("pub fn ", "prepare_sign_request", "(")),
        ("client.rs", "pub struct PrepareSignRequestTask;"),
        ("client.rs", "pub fn new() -> Self {"),
        ("client.rs", concat!("pub fn ", "prepare_sign_request", "(")),
        ("client.rs", "pub struct SignerClient {"),
        ("client.rs", "pub enum SignerClientError {"),
        (
            "client.rs",
            "pub fn protocol(self) -> Option<SignerProtocolError> {",
        ),
        (
            "client.rs",
            "pub fn write_code(self) -> Option<WriteErrorCode> {",
        ),
        ("client.rs", "pub fn get_identity_v2("),
        ("client.rs", "pub fn get_slot_identity("),
        ("client.rs", "pub fn sign_message_v2("),
        ("client.rs", "pub fn allocate_event_account("),
        ("client.rs", "pub fn sign_event_account_digest("),
        ("client.rs", "pub fn retire_event_account("),
        (
            "client.rs",
            "pub fn new(config: SignerConnectionConfig) -> Self {",
        ),
        ("client.rs", "pub fn with_timeout("),
        (
            "client.rs",
            "pub fn config(&self) -> &SignerConnectionConfig {",
        ),
        (
            "client.rs",
            "pub fn get_identity(&self) -> Result<SignerIdentity, WriteErrorCode> {",
        ),
        ("client.rs", "pub fn sign_message("),
        ("client.rs", "pub fn sign_message_expecting("),
        ("lib.rs", "pub use client::{"),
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
    let use_block = lib
        .split_once("pub use client::{")
        .expect("lib re-exports the frozen client surface")
        .1
        .split_once("};")
        .expect("lib re-export block is terminated")
        .0;
    let mut exports: Vec<&str> = use_block
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    exports.sort();
    assert_eq!(
        exports,
        vec![
            "DEFAULT_IO_TIMEOUT",
            "PrepareSignRequestTask",
            "SignerClient",
            "SignerClientError",
            "prepare_sign_request",
        ],
        "only the frozen plus additive v2 signer-client exports may be public"
    );
    let client = fs::read_to_string(source_root.join("client.rs")).unwrap();
    let code = strip_comments(&client);
    assert!(
        code.contains(concat!("pub struct ", "PrepareSignRequestTask")),
        "task encapsulation type must remain public"
    );
    assert!(
        code.contains(concat!("pub fn ", "prepare_sign_request")),
        "legacy preparation helper remains frozen on the public surface"
    );
}
