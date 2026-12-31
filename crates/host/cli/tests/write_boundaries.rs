//! CLI "does not read keys" boundary scans for PR5 write wiring.
//!
//! The CLI Host dependency tree, binary strings and source must not contain
//! OpenSSL key parsing, Signer Host control protocol types or control-socket
//! clients. Key material never enters CLI argument, environment or fixture
//! surfaces.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
    {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

/// Remove line/block comments while preserving code and string/char literals so
/// source scans reject actual CLI code tokens without failing on documentation
/// prose (matching the sibling boundary audits).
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
                    && bytes[index + 2..].iter().take(6).any(|byte| *byte == b'\''));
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

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[test]
fn cli_dependency_tree_and_manifest_exclude_openssl_and_signer_host() {
    let root = workspace_root();
    let manifest = fs::read_to_string(root.join("crates/host/cli/Cargo.toml")).unwrap();
    for forbidden in [
        "openssl",
        "uniclaviger-openssl-signer",
        "uniclaviger-host-signer",
        "host-signer",
    ] {
        assert!(
            !manifest.contains(forbidden),
            "CLI manifest must not name {forbidden}"
        );
    }
    let host_signer = fs::read_to_string(root.join("crates/host/signer/Cargo.toml")).unwrap();
    let (signer_runtime, signer_dev) = host_signer
        .split_once("[dev-dependencies]")
        .expect("Signer Host has dev-dependencies section");
    assert!(
        signer_runtime.contains("uniclaviger-signer-client.workspace = true"),
        "Signer Host must formally depend on the control-free signer-client sign codec"
    );
    assert!(
        !signer_dev.contains("uniclaviger-signer-client"),
        "signer-client must not remain a dev-only Signer Host dependency"
    );
    let signer_client_manifest =
        fs::read_to_string(root.join("crates/plugins/signer-client/Cargo.toml")).unwrap();
    for forbidden in ["openssl", "host-signer", "openssl-signer"] {
        assert!(
            !signer_client_manifest.contains(forbidden),
            "signer-client manifest must not name {forbidden}"
        );
    }
    let output = Command::new(env!("CARGO"))
        .args([
            "tree",
            "--locked",
            "--offline",
            "-p",
            "uniclaviger-host",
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
        "cargo tree failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let tree = String::from_utf8_lossy(&output.stdout);
    for line in tree.lines() {
        let lower = line.to_ascii_lowercase();
        assert!(
            !lower.contains("openssl"),
            "CLI dependency tree contains OpenSSL: {line}"
        );
        assert!(
            !lower.contains("host-signer") && !lower.contains("openssl-signer"),
            "CLI dependency tree contains Signer Host: {line}"
        );
    }
}

#[test]
fn cli_binary_and_sources_contain_no_key_parsing_or_control_protocol() {
    let root = workspace_root();
    let mut files = Vec::new();
    collect_rs(&root.join("crates/host/cli/src"), &mut files);
    let forbidden = [
        "uniclaviger_openssl_signer",
        "uniclaviger_host_signer",
        "generate_event_account_key",
        "GenerateEventKeyTask",
        "GenerateHandleTask",
        "AllocateEventTask",
        "unlock_evm_key",
        "sign_evm_digest",
        "DestroyKeyTask",
        "destroy_key_flow",
        "--evm-key",
        "--evm-public-key",
        "--evm-address",
        "ControlRequest",
        "ControlResponse",
        "PassphraseBytes",
        "UnlockRequest",
        "control_socket",
        "control-socket",
        "PRIVATE KEY",
        "pkeyutl",
        "genpkey",
        "private_key_from_pem",
        "PKCS#8",
        "key_path",
        "passphrase",
    ];
    for file in &files {
        let raw = fs::read_to_string(file).unwrap();
        let text = strip_comments(&raw);
        for token in forbidden {
            assert!(
                !text.contains(token),
                "{} must not contain forbidden CLI token {token:?}",
                file.display()
            );
        }
    }
    let binary_path = PathBuf::from(env!("CARGO_BIN_EXE_uniclaviger"));
    let binary = fs::read(&binary_path).expect("read uniclaviger binary");
    for token in [
        "PRIVATE KEY",
        "pkeyutl",
        "genpkey",
        "private_key_from_pem",
        "ControlRequest",
        "ControlResponse",
        "PassphraseBytes",
        "UnlockRequest",
        "control_socket",
        "control-socket",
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
    ] {
        assert!(
            !contains_bytes(&binary, token.as_bytes()),
            "uniclaviger binary contains forbidden symbol/string {token:?}"
        );
    }
}

#[test]
fn workspace_has_no_secret_material_in_fixtures_or_repository_files() {
    let root = workspace_root();
    for relative in [
        "fixtures/klend/collateral/manifest.json",
        "fixtures/klend/collateral/existing-7u3.json",
        "fixtures/klend/collateral/existing-btu.json",
        "fixtures/klend/collateral/no-obligation-7u3.json",
        "fixtures/klend/collateral/user-metadata.json",
        "fixtures/klend/collateral/rounding-vectors.json",
        "fixtures/klend/collateral/pda-vectors.json",
        "fixtures/transactions/bridge-output.json",
    ] {
        let text = fs::read_to_string(root.join(relative)).unwrap();
        for token in [
            "PRIVATE KEY",
            "passphrase",
            "secretKey",
            "seed_phrase",
            "BEGIN ENCRYPTED PRIVATE KEY",
        ] {
            assert!(!text.contains(token), "{relative} must not contain {token}");
        }
    }
    // Every bridge fixture/vector file is public or synthetic and secret-free.
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.is_file() {
                    out.push(path);
                }
            }
        }
    }
    let mut bridge_fixtures = Vec::new();
    walk(&root.join("fixtures/bridge"), &mut bridge_fixtures);
    assert!(!bridge_fixtures.is_empty(), "bridge fixtures must exist");
    for file in bridge_fixtures {
        let text = fs::read_to_string(&file).unwrap_or_default();
        for token in [
            "PRIVATE KEY",
            "secretKey",
            "seed_phrase",
            "BEGIN ENCRYPTED PRIVATE KEY",
        ] {
            assert!(
                !text.contains(token),
                "{} must not contain {token}",
                file.display()
            );
        }
    }
    let bridge_schema = root.join("contracts/bridge/bridge-output-v1.schema.json");
    let schema_text = fs::read_to_string(bridge_schema).unwrap();
    assert!(!schema_text.contains("PRIVATE KEY"));
    assert!(!schema_text.contains("passphrase"));

    // I20d removed the legacy v1 HostTasks/RealTaskRunner empty pass-through
    // entries and the unused Cargo edges; the separated binding/preview/
    // record/signer/broadcast capability ports and store authority stay.
    let tasks_source = fs::read_to_string(root.join("crates/host/cli/src/host/tasks.rs")).unwrap();
    for forbidden in [
        "fn signer_identity(",
        "fn sign_message(",
        "fn assemble_signed_transaction(",
        "fn submit_transaction(",
        "fn resend_transaction(",
        "fn signature_status(",
        "fn freeze_target(",
        "Err(WriteErrorCode::UnsupportedOperation)",
    ] {
        assert!(
            !tasks_source.contains(forbidden),
            "RealTaskRunner must not keep empty or forwarding-only legacy entry {forbidden}"
        );
    }
    let mod_source = fs::read_to_string(root.join("crates/host/cli/src/host/mod.rs")).unwrap();
    for forbidden in [
        "fn signer_identity(",
        "fn sign_message(",
        "fn assemble_signed_transaction(",
        "fn submit_transaction(",
        "fn resend_transaction(",
        "fn signature_status(",
    ] {
        assert!(
            !mod_source.contains(forbidden),
            "HostTasks must not keep legacy v1 pass-through entry {forbidden}"
        );
    }
    for required in [
        "fn binding_task(&mut self",
        "fn view_binding(&mut self",
        "fn unbind_binding(&mut self",
        "fn read_binding(&mut self",
        "fn store_binding(&mut self",
        "fn position_load_preview(",
        "fn position_claim_preview(",
        "fn position_signer_identity(",
        "fn position_signer_request(",
        "fn position_sign_message(",
        "fn position_assemble_signed(",
        "fn position_record_signature(",
        "fn position_broadcast(",
        "fn position_delivery(",
    ] {
        assert!(
            mod_source.contains(required),
            "HostTasks must keep separated Host capability {required}"
        );
    }
    let host_manifest = fs::read_to_string(root.join("crates/host/cli/Cargo.toml")).unwrap();
    assert!(
        !host_manifest.contains("sha3.workspace = true"),
        "CLI Host must keep no unused sha3 Cargo edge"
    );
    let write_manifest = fs::read_to_string(
        root.join("crates/components/write-transaction/Cargo.toml"),
    )
    .unwrap();
    assert!(
        !write_manifest.contains("uniclaviger-component-task-contract"),
        "write-transaction keeps no unused task-contract Cargo edge"
    );
    let task_contract =
        fs::read_to_string(root.join("crates/components/task-contract/src/contracts.rs")).unwrap();
    assert_eq!(task_contract.matches("pub struct SignMessageTask;").count(), 1);
    assert_eq!(
        task_contract.matches("pub struct SubmitTransactionTask;").count(),
        1
    );
}
