//! T6 boundary audit: dependency tree, binary symbols, public surface and
//! repository secret hygiene for the "CLI never reads keys" boundary.
//!
//! Every check is offline and local. No real key, passphrase or network access
//! is used; test keys elsewhere in the workspace are generated at runtime in
//! temporary directories.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("host layer directory")
        .parent()
        .expect("crates directory")
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

/// Strip Rust line/block comments while preserving code and string literals.
fn strip_comments(source: &str) -> String {
    let bytes = source.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    let mut block_depth = 0usize;
    let mut in_string = false;
    let mut in_char = false;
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
        if in_char {
            out.push(byte);
            if byte == b'\\' && index + 1 < bytes.len() {
                out.push(bytes[index + 1]);
                index += 2;
                continue;
            }
            if byte == b'\'' {
                in_char = false;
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
        if byte == b'\'' {
            let is_char_literal = (index + 2 < bytes.len() && bytes[index + 2] == b'\'')
                || (index + 1 < bytes.len()
                    && bytes[index + 1] == b'\\'
                    && bytes[index + 2..].iter().take(6).any(|b| *b == b'\''));
            if is_char_literal {
                in_char = true;
            }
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

fn cargo_tree_packages(package: &str) -> BTreeSet<String> {
    let root = workspace_root();
    let output = Command::new(env!("CARGO"))
        .args([
            "tree",
            "--locked",
            "--offline",
            "-p",
            package,
            "--edges",
            "normal",
            "--prefix",
            "none",
        ])
        .current_dir(&root)
        .output()
        .expect("run cargo tree");
    assert!(
        output.status.success(),
        "cargo tree -p {package} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_string)
        .collect()
}

fn assert_no_forbidden_packages(package: &str, forbidden: &[&str]) {
    for name in cargo_tree_packages(package) {
        let lower = name.to_ascii_lowercase();
        for token in forbidden {
            assert!(
                !lower.contains(token),
                "{package} dependency tree contains forbidden package {name:?} (token {token:?})"
            );
        }
    }
}

/// Remove inline `#[cfg(test)] mod tests { ... }` blocks while keeping
/// production code and all other test files covered by the scan.
fn strip_test_modules(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    loop {
        let Some(index) = rest.find("#[cfg(test)]") else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..index]);
        let after = &rest[index + "#[cfg(test)]".len()..];
        let trimmed = after.trim_start();
        if !trimmed.starts_with("mod ") {
            out.push_str("#[cfg(test)]");
            rest = after;
            continue;
        }
        let Some(open) = after.find('{') else {
            rest = after;
            continue;
        };
        let mut depth = 0usize;
        let mut in_string = false;
        let mut escaped = false;
        let bytes = after.as_bytes();
        let mut end = after.len();
        for (offset, byte) in bytes.iter().enumerate().skip(open) {
            if in_string {
                if escaped {
                    escaped = false;
                } else if *byte == b'\\' {
                    escaped = true;
                } else if *byte == b'"' {
                    in_string = false;
                }
                continue;
            }
            match *byte {
                b'"' => in_string = true,
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = offset + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        rest = &after[end..];
    }
    out
}

#[test]
fn cli_and_signer_client_dependency_trees_exclude_openssl_key_parsers_and_control() {
    let cli_forbidden = [
        "openssl",
        "pkcs8",
        "pkcs1",
        "pem",
        "rsa",
        "host-signer",
        "openssl-signer",
        "signer-host",
    ];
    assert_no_forbidden_packages("uniclaviger-host", &cli_forbidden);
    assert_no_forbidden_packages("uniclaviger-signer-client", &cli_forbidden);
    // The independent Signer Host is expected to link OpenSSL; only that
    // package may carry the OpenSSL dependency edge.
    let signer_packages = cargo_tree_packages("uniclaviger-host-signer");
    assert!(
        signer_packages.iter().any(|name| name == "openssl"),
        "Signer Host must be the process that links OpenSSL"
    );
    let client_packages = cargo_tree_packages("uniclaviger-signer-client");
    assert!(
        !client_packages.iter().any(|name| name == "openssl"),
        "signer-client must not link OpenSSL"
    );

    // Only plugins/openssl-signer may depend on OpenSSL at runtime; the
    // Signer Host may use it as a dev-dependency for dynamic test keys.
    let root = workspace_root();
    for relative in [
        "crates/data/shared/Cargo.toml",
        "crates/components/task-contract/Cargo.toml",
        "crates/components/write-transaction/Cargo.toml",
        "crates/components/wallet-binding/Cargo.toml",
        "crates/components/positions-query/Cargo.toml",
        "crates/components/position-reconcile/Cargo.toml",
        "crates/components/bridge-transfer/Cargo.toml",
        "crates/plugins/signer-client/Cargo.toml",
        "crates/plugins/terminal/Cargo.toml",
        "crates/plugins/solana-tx/Cargo.toml",
        "crates/plugins/tx-submit/Cargo.toml",
        "crates/plugins/klend/Cargo.toml",
        "crates/plugins/cctp/Cargo.toml",
        "crates/plugins/evm/Cargo.toml",
        "crates/plugins/solana-cctp/Cargo.toml",
        "crates/host/cli/Cargo.toml",
    ] {
        let manifest = fs::read_to_string(root.join(relative)).unwrap();
        for forbidden in ["openssl", "host-signer", "signer-host", "openssl-signer"] {
            assert!(
                !manifest.contains(forbidden),
                "{relative} must not contain forbidden dependency token {forbidden:?}"
            );
        }
    }
    let signer_host_manifest =
        fs::read_to_string(root.join("crates/host/signer/Cargo.toml")).unwrap();
    let (runtime_section, dev_section) = signer_host_manifest
        .split_once("[dev-dependencies]")
        .expect("Signer Host has dev-dependencies section");
    assert!(
        !runtime_section
            .lines()
            .any(|line| line.trim_start().starts_with("openssl")),
        "Signer Host must only link OpenSSL through the openssl-signer plugin crate"
    );
    assert!(dev_section.contains("openssl.workspace = true"));
    assert!(
        runtime_section.contains("uniclaviger-signer-client.workspace = true"),
        "Signer Host must formally depend on the control-free signer-client sign codec"
    );
    assert!(
        !dev_section.contains("uniclaviger-signer-client"),
        "signer-client must not remain a dev-only Signer Host dependency"
    );
}

#[test]
fn cli_facing_sources_have_no_secret_fields_or_control_protocol_types() {
    let root = workspace_root();
    let source_dirs = [
        "crates/data/shared/src",
        "crates/components/task-contract/src",
        "crates/components/write-transaction/src",
        "crates/components/wallet-binding/src",
        "crates/components/positions-query/src",
        "crates/components/position-reconcile/src",
        "crates/components/bridge-transfer/src",
        "crates/plugins/signer-client/src",
        "crates/plugins/terminal/src",
        "crates/plugins/solana-tx/src",
        "crates/plugins/tx-submit/src",
        "crates/plugins/klend/src",
        "crates/plugins/cctp/src",
        "crates/plugins/evm/src",
        "crates/plugins/solana-cctp/src",
        "crates/host/cli/src",
    ];
    let forbidden = [
        "passphrase",
        "passphrasebytes",
        "controlrequest",
        "controlresponse",
        "unlockrequest",
        "control_socket",
        "control-socket",
        "private_key",
        "secret_key",
        "secretkey",
        "seed_phrase",
        "key_path",
        "key_file",
        "keystore",
        "pkcs8",
        "pkcs#8",
        "private key",
        "pkeyutl",
        "genpkey",
    ];
    for dir in source_dirs {
        let mut files = Vec::new();
        collect_rs(&root.join(dir), &mut files);
        assert!(!files.is_empty(), "{dir} must contain sources");
        for file in files {
            let relative = file
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            // Test-only modules are not part of the outward contract surface.
            if relative.contains("/tests/") || relative.ends_with("tests.rs") {
                continue;
            }
            let source = fs::read_to_string(&file).expect("read rust source");
            let code = strip_test_modules(&strip_comments(&source));
            // `WrongPassphrase` is the fixed public error code (and
            // `wrong_passphrase` its serialized name); it carries no secret.
            let lower = code
                .to_ascii_lowercase()
                .replace("wrongpassphrase", "")
                .replace("wrong_passphrase", "");
            for token in forbidden {
                assert!(
                    !lower.contains(token),
                    "{relative} exposes forbidden secret/control token {token:?}"
                );
            }
        }
    }

    // CLI-facing signer protocol data must not re-export control protocol
    // shapes, and signer-client has compile_fail boundary doctests.
    let data_signer = fs::read_to_string(root.join("crates/data/shared/src/signer.rs")).unwrap();
    assert!(data_signer.contains("compile_fail"));
    assert!(!data_signer.contains("pub mod control"));
    let signer_client_lib =
        fs::read_to_string(root.join("crates/plugins/signer-client/src/lib.rs")).unwrap();
    assert!(signer_client_lib.contains("compile_fail"));
    let signer_client_lib_code = strip_comments(&signer_client_lib);
    assert!(
        !signer_client_lib_code.contains("prepare_sign_request")
            && !signer_client_lib_code.contains("PrepareSignRequestTask"),
        "signer-client must withdraw the old bare prepare helper and descriptor wrapper"
    );
    for required in [
        "PrepareRequestTask",
        "DecodeRequestTask",
        "EncodeReplyTask",
        "ValidateReplyTask",
        "EncodeRequestV2Task",
        "DecodeRequestV2Task",
        "EncodeReplyV2Task",
        "ValidateReplyV2Task",
        "prepare_request_flow",
        "decode_request_flow",
        "encode_reply_flow",
        "validate_reply_flow",
        "encode_request_v2_flow",
        "decode_request_v2_flow",
        "encode_reply_v2_flow",
        "validate_reply_v2_flow",
    ] {
        assert!(
            signer_client_lib.contains(required),
            "signer-client must export the single v1/v2 codec/binding operation {required}"
        );
    }
    let signer_client_client =
        fs::read_to_string(root.join("crates/plugins/signer-client/src/client.rs")).unwrap();
    assert!(
        !signer_client_client.contains("prepare_sign_request")
            && !signer_client_client.contains("PrepareSignRequestTask"),
        "signer-client client must not keep the bare prepare path or descriptor wrapper"
    );
    let signer_client_protocol =
        fs::read_to_string(root.join("crates/plugins/signer-client/src/protocol.rs")).unwrap();
    for required in [
        "pub prepare_request_flow {",
        "pub decode_request_flow {",
        "pub encode_reply_flow {",
        "pub validate_reply_flow {",
        "pub encode_request_v2_flow {",
        "pub decode_request_v2_flow {",
        "pub encode_reply_v2_flow {",
        "pub validate_reply_v2_flow {",
    ] {
        assert!(
            signer_client_protocol.contains(required),
            "signer-client protocol must declare {required}"
        );
    }
    assert_eq!(
        signer_client_protocol.matches("open {}").count(),
        8,
        "all eight v1/v2 codec/binding operation machines must close open explicitly"
    );
    assert!(
        !signer_client_protocol.contains("pub mod control")
            && !signer_client_lib_code.contains("pub mod control"),
        "signer-client must keep no control protocol module"
    );
    let signer_server =
        fs::read_to_string(root.join("crates/host/signer/src/server.rs")).unwrap();
    for required in [
        "DecodeRequestTask::new()",
        "EncodeReplyTask::new()",
        "DecodeRequestV2Task::new()",
        "EncodeReplyV2Task::new()",
    ] {
        assert!(
            signer_server.contains(required),
            "Signer Host sign path must use the signer-client sign codec only: missing {required}"
        );
    }
    for removed in [
        "SignerRequestV2Wire",
        "SignerGetIdentityRequestV2Wire",
        "SignMessageRequestV2Wire",
        "fn decode_request_v2(",
        "fn decode_sign_request(",
        "SIGN_KIND_ALLOCATE_EVENT_ACCOUNT",
        "SIGN_KIND_SIGN_EVENT_ACCOUNT",
        "SIGN_KIND_RETIRE_EVENT_ACCOUNT",
        "SIGN_KIND_EVENT_ACCOUNT_ALLOCATED",
    ] {
        assert!(
            !signer_server.contains(removed),
            "Signer Host must not duplicate the sign codec frame/kind mapping: {removed}"
        );
    }
    let host_bridge =
        fs::read_to_string(root.join("crates/host/cli/src/host/bridge.rs")).unwrap();
    assert!(
        !host_bridge.contains("SignerClientPort"),
        "Host bridge must not keep the forwarding-only SignerClientPort wrapper"
    );
    assert!(
        host_bridge.contains("impl BridgeSignerPort for SignerClient {"),
        "Host bridge must implement the signer port directly on the signer client"
    );
    let host_execution =
        fs::read_to_string(root.join("crates/host/cli/src/host/tasks/execution.rs")).unwrap();
    assert!(
        !host_execution.contains("identity.protocol_version() != SIGNER_PROTOCOL_VERSION")
            && !host_execution.contains("identity.scheme() != SignatureScheme::Ed25519")
            && !host_execution.contains("identity.network_supported().contains(&Network::MainnetBeta)"),
        "Host execution must not duplicate the signer-client identity validation"
    );
    assert!(
        host_execution.contains("PrepareRequestTask")
            && !host_execution.contains("prepare_sign_request(")
            && !host_execution.contains("PrepareSignRequestTask"),
        "Host execution must prepare v1 requests only through the PrepareRequest operation"
    );

    // The shared signer-socket grammar, path validation and execute-only
    // environment resolution live once in the terminal crate; the Host CLI
    // consumes the parsed socket and keeps no resolution module or helper.
    assert!(
        !root.join("crates/host/cli/src/signer_socket.rs").exists(),
        "Host signer_socket module must stay deleted"
    );
    let terminal_lib = fs::read_to_string(root.join("crates/plugins/terminal/src/lib.rs")).unwrap();
    assert!(terminal_lib.contains("fn extract_signer_socket("));
    assert!(terminal_lib.contains("fn resolve_signer_socket("));
    for relative in [
        "crates/host/cli/src/position_cli.rs",
        "crates/host/cli/src/bridge_cli.rs",
    ] {
        let source = fs::read_to_string(root.join(relative)).unwrap();
        assert!(
            !source.contains("resolve_signer_socket"),
            "{relative} must consume the terminal-resolved signer socket"
        );
        assert!(
            !source.contains("extract_signer_socket"),
            "{relative} must not parse signer-socket flags"
        );
        assert!(
            !source.contains("signer_socket::"),
            "{relative} must not keep a Host signer_socket module"
        );
    }
}

#[test]
fn cli_binary_symbols_contain_no_key_parsing_control_or_signer_host_symbols() {
    let binary_path = PathBuf::from(env!("CARGO_BIN_EXE_uniclaviger"));
    let binary = fs::read(&binary_path).expect("read uniclaviger binary");
    let contains = |needle: &str| {
        let needle = needle.as_bytes();
        binary.windows(needle.len()).any(|window| window == needle)
    };
    for forbidden in [
        "PRIVATE KEY",
        "pkeyutl",
        "genpkey",
        "private_key_from_pem",
        "PEM_read_bio",
        "EVP_PKEY",
        "openssl_version",
        "PassphraseBytes",
        "ControlRequest",
        "ControlResponse",
        "UnlockRequest",
        "control_socket",
        "control-socket",
        "uniclaviger-signer serve",
        "uniclaviger-signer unlock",
        "uniclaviger-host-signer",
        "uniclaviger-openssl-signer",
        "--evm-key",
        "--evm-public-key",
        "--evm-address",
        "generate_event_account_key",
        "GenerateEventKeyTask",
        "GenerateHandleTask",
        "AllocateEventTask",
        "unlock_evm_key",
        "sign_evm_digest",
        "DestroyKeyTask",
        "destroy_key_flow",
        "status_flow",
        "StatusOutcome",
        "StatusInput",
        "StatusTarget",
    ] {
        assert!(
            !contains(forbidden),
            "uniclaviger binary contains forbidden symbol/string {forbidden:?}"
        );
    }
}

#[test]
fn signer_host_source_owns_both_slots_and_event_account_capability_while_cli_does_not() {
    let root = workspace_root();
    let signer_main = fs::read_to_string(root.join("crates/host/signer/src/main.rs")).unwrap();
    let signer_engine = fs::read_to_string(root.join("crates/host/signer/src/engine.rs")).unwrap();
    let signer_server = fs::read_to_string(root.join("crates/host/signer/src/server.rs")).unwrap();
    for token in [
        "--evm-key",
        "--evm-public-key",
        "--evm-address",
        "--slot",
        "evm_ecdsa",
        "solana_ed25519",
    ] {
        assert!(
            signer_main.contains(token),
            "Signer Host CLI missing {token}"
        );
    }
    for token in [
        "with_evm_slot",
        "UnlockTask",
        "unlock_flow",
        "LockTask",
        "lock_flow",
        "LockInput",
        "LockOutcome",
        "LockTarget",
        "DestroyKeyTask",
        "StatusTask",
        "status_flow",
        "StatusInput",
        "StatusOutcome",
        "StatusTarget",
        "GetIdentityV1Task",
        "get_identity_v1_flow",
        "GetIdentityV2Task",
        "get_identity_v2_flow",
        "SignMessageV1Task",
        "sign_message_v1_flow",
        "SignMessageV2Task",
        "sign_message_v2_flow",
        "slot_identity",
        "AllocateEventTask",
        "allocate_event_flow",
        "allocate_event_account_handle",
        "SignEventTask",
        "sign_event_flow",
        "RetireEventTask",
        "retire_event_flow",
        "EventAccount",
        "event_account_wipe",
    ] {
        assert!(
            signer_engine.contains(token) || signer_server.contains(token),
            "Signer Host source missing dual-slot/event-account capability {token}"
        );
    }
    for removed in [
        "lock_slot",
        "fn lock_runtime",
        "fn tick_runtime",
        "pub fn is_locked(&self)",
        "pub fn slot_state(",
        "pub fn identity(&self)",
        "pub fn identity_v2(&self)",
        "pub fn slot_identity(",
        "pub fn identity_for_request(",
        "pub fn sign(&mut self",
        "pub fn sign_v2(",
        "sign_evm_digest(",
        "pub fn allocate_event_account(",
        "pub fn sign_event_account(",
        "pub fn retire_event_account(",
        "fn tick_event_accounts",
        "fn wipe_event_accounts_for_process_end",
    ] {
        assert!(
            !signer_engine.contains(removed),
            "Signer Host engine must not keep the duplicate lock/status/signing entry {removed}"
        );
    }
    for removed in [
        "pub fn status_slot_command(",
        "fn status_slot_command(",
        "SlotControlResponse",
        "engine.is_locked(",
    ] {
        assert!(
            !signer_server.contains(removed),
            "Signer Host server must not keep the duplicate status entry {removed}"
        );
    }
    assert!(
        signer_server.contains("StatusTask::new().status("),
        "Signer Host status handlers must route through the single StatusTask operation"
    );
    assert!(
        signer_engine.contains(
            "pub fn status(&self, engine: &SignerEngine, input: StatusInput) -> StatusOutcome"
        ),
        "StatusTask must borrow the engine immutably so status cannot sign or mutate keys"
    );
    for required in [
        "AllocateEventTask::new().allocate(",
        "SignEventTask::new().sign(",
        "RetireEventTask::new().retire(",
        "GetIdentityV1Task::new().get_identity(",
        "GetIdentityV2Task::new().get_identity(",
        "SignMessageV1Task::new().sign(",
        "SignMessageV2Task::new().sign(",
    ] {
        assert!(
            signer_server.contains(required),
            "Signer Host sign handlers must route through the single operation: missing {required}"
        );
    }
    for required in [
        "pub allocate_event_flow {",
        "pub sign_event_flow {",
        "pub retire_event_flow {",
        "pub get_identity_v1_flow {",
        "pub get_identity_v2_flow {",
        "pub sign_message_v1_flow {",
        "pub sign_message_v2_flow {",
        "pub struct AllocateEventTask;",
        "pub struct SignEventTask;",
        "pub struct RetireEventTask;",
        "pub struct GetIdentityV1Task;",
        "pub struct GetIdentityV2Task;",
        "pub struct SignMessageV1Task;",
        "pub struct SignMessageV2Task;",
        "AuthorizeSignatureTask::new().authorize_signature(",
        "AuthorizeEventUseTask::new().authorize_event_use(",
        "MatchIdentityTask::new().match_identity(",
        "GenerateEventKeyTask::new().generate()",
        "SignMessageTask::new().sign(",
        "OpenSslSignEventTask::new().sign(",
        "SignDigestTask::new().sign(",
    ] {
        assert!(
            signer_engine.contains(required),
            "Signer Host engine missing sign operation evidence {required}"
        );
    }
    let openssl_lib = fs::read_to_string(root.join("crates/plugins/openssl-signer/src/lib.rs"))
        .unwrap();
    for removed in [
        "pub fn sign_message(",
        "pub fn sign_evm_digest(",
        "pub fn generate_event_account_key(",
        "pub fn random_event_account_handle(",
        "pub fn sign_event_account_message(",
    ] {
        assert!(
            !openssl_lib.contains(removed),
            "openssl-signer must withdraw the raw entry {removed}"
        );
    }
    let openssl_task = fs::read_to_string(root.join("crates/plugins/openssl-signer/src/task.rs"))
        .unwrap();
    for required in [
        "pub generate_event_key_flow {",
        "pub struct GenerateEventKeyTask;",
        "pub generate_handle_flow {",
        "pub struct GenerateHandleTask;",
        "pub sign_message_flow {",
        "pub struct SignMessageTask;",
        "pub sign_digest_flow {",
        "pub struct SignDigestTask;",
        "pub sign_event_flow {",
        "pub struct SignEventTask;",
    ] {
        assert!(
            openssl_task.contains(required),
            "openssl-signer must own the single signing provider operation {required}"
        );
    }
    let openssl_key_store =
        fs::read_to_string(root.join("crates/plugins/openssl-signer/src/key_store.rs")).unwrap();
    for removed in ["pub fn sign_message(&self", "pub fn sign_digest(&self"] {
        assert!(
            !openssl_key_store.contains(removed),
            "openssl-signer key store must not keep the raw key signing method {removed}"
        );
    }
    let signer_client = fs::read_to_string(root.join("crates/plugins/signer-client/src/client.rs"))
        .unwrap();
    for required in [
        "allocate_event_account_flow {",
        "sign_event_account_flow {",
        "retire_event_account_flow {",
        "get_identity_v1_flow {",
        "sign_message_v1_flow {",
        "get_identity_v2_flow {",
        "sign_message_v2_flow {",
    ] {
        assert!(
            signer_client.contains(required),
            "signer-client must own the single sign socket exchange operation {required}"
        );
    }
    let mut files = Vec::new();
    collect_rs(&root.join("crates/host/cli/src"), &mut files);
    assert!(!files.is_empty());
    for path in files {
        let text = fs::read_to_string(&path).unwrap();
        let code = strip_comments(&text);
        for token in [
            "--evm-key",
            "--evm-public-key",
            "--evm-address",
            "generate_event_account_key",
            "GenerateEventKeyTask",
            "GenerateHandleTask",
            "AllocateEventTask",
            "unlock_evm_key",
            "sign_evm_digest",
        ] {
            assert!(
                !code.contains(token),
                "{} CLI must not implement signer key/event capability {token:?}",
                path.display()
            );
        }
    }
}

fn tracked_files() -> Vec<PathBuf> {
    let root = workspace_root();
    let output = Command::new("git")
        .args([
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ])
        .current_dir(&root)
        .output();
    if let Ok(output) = output
        && output.status.success()
    {
        let mut files = Vec::new();
        for raw in output.stdout.split(|byte| *byte == 0) {
            if raw.is_empty() {
                continue;
            }
            let text = String::from_utf8_lossy(raw).to_string();
            files.push(root.join(text));
        }
        return files;
    }
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(_) => return,
        };
        for entry in entries {
            let path = entry.expect("dir entry").path();
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            if path.is_dir() {
                if name != ".git" && name != "target" {
                    walk(&path, out);
                }
            } else {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(&root, &mut files);
    files
}

fn contains_private_key_pem_block(text: &str) -> bool {
    let mut in_block = false;
    let mut saw_body = false;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if !in_block {
            if line.starts_with("-----BEGIN ") && line.ends_with("PRIVATE KEY-----") {
                in_block = true;
                saw_body = false;
            }
            continue;
        }
        if line.starts_with("-----END ") && line.ends_with("PRIVATE KEY-----") {
            if saw_body {
                return true;
            }
            in_block = false;
            continue;
        }
        if !line.is_empty()
            && line.len() >= 16
            && line
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='))
        {
            saw_body = true;
        }
    }
    false
}

fn contains_solana_keypair_json(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Array(items) => {
            items.len() == 64
                && items
                    .iter()
                    .all(|item| item.as_u64().is_some_and(|number| number <= 255))
        }
        serde_json::Value::Object(map) => map.keys().any(|key| {
            matches!(
                key.to_ascii_lowercase().as_str(),
                "secretkey" | "secret_key" | "keypair" | "passphrase" | "seed_phrase" | "mnemonic"
            )
        }),
        _ => false,
    }
}

#[test]
fn repository_contains_no_private_key_passphrase_or_keypair_files() {
    let root = workspace_root();
    let files = tracked_files();
    assert!(!files.is_empty(), "repository file list must not be empty");
    for path in files {
        let relative = path
            .strip_prefix(&root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let lower = relative.to_ascii_lowercase();
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        for suffix in [".pem", ".key", ".p8", ".p12", ".pfx", ".jks"] {
            assert!(
                !lower.ends_with(suffix),
                "repository contains a private-key-like file: {relative}"
            );
        }
        assert!(
            file_name != "id.json"
                && !file_name.contains("keypair")
                && !file_name.contains("passphrase")
                && !file_name.contains("secret_key")
                && file_name != ".env",
            "repository contains a secret-named file: {relative}"
        );

        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => continue,
        };
        let Ok(text) = std::str::from_utf8(&bytes) else {
            continue;
        };
        assert!(
            !contains_private_key_pem_block(text),
            "{relative} contains a complete PEM private-key block"
        );
        if lower.ends_with(".json")
            && let Ok(value) = serde_json::from_str::<serde_json::Value>(text)
        {
            assert!(
                !contains_solana_keypair_json(&value),
                "{relative} contains a Solana keypair or secret JSON shape"
            );
        }
    }
}
