//! Dependency-free allowlist and boundary test for the EVM plugin crate.

use std::fs;
use std::path::{Path, PathBuf};

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
        .map(|entry| entry.expect("dir entry").path())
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

/// Remove line and block comments while preserving code and string literals.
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

#[test]
fn only_the_frozen_source_files_exist() {
    let source_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs(&source_root, &mut files);
    let relative: Vec<String> = files
        .iter()
        .map(|file| {
            file.strip_prefix(&source_root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    assert_eq!(
        relative,
        vec![
            "allowance.rs",
            "calldata.rs",
            "encode.rs",
            "endpoint.rs",
            "event.rs",
            "lib.rs",
            "nonce_gas.rs",
            "profile.rs",
            "receipt.rs",
            "task.rs",
            "usdc.rs",
        ],
        "only the I03 EVM plugin source files exist"
    );
}

#[test]
fn modules_are_private_except_the_task_machine_and_root_exports() {
    let source_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let lib = fs::read_to_string(source_root.join("lib.rs")).expect("read lib.rs");
    for private in [
        "mod allowance;",
        "mod calldata;",
        "mod encode;",
        "mod endpoint;",
        "mod event;",
        "mod nonce_gas;",
        "mod profile;",
        "mod receipt;",
        "mod usdc;",
    ] {
        assert!(lib.contains(private), "lib.rs must keep {private}");
    }
    assert!(lib.contains("pub mod task;"));
    for file in [
        "allowance.rs",
        "calldata.rs",
        "encode.rs",
        "endpoint.rs",
        "event.rs",
        "nonce_gas.rs",
        "profile.rs",
        "receipt.rs",
        "usdc.rs",
    ] {
        let text = fs::read_to_string(source_root.join(file)).unwrap();
        assert!(
            !text.contains("pub mod "),
            "{file} must not expose a public submodule"
        );
    }
    assert!(lib.contains("```compile_fail"));
    assert!(lib.matches("```compile_fail").count() >= 4);
    assert!(lib.contains("EvmRpcTransport"));
    assert!(lib.contains("EvmError"));
    assert!(lib.contains("EvmProfile"));
}

#[test]
fn internal_helpers_stay_private_or_crate_visible_only() {
    let source_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs(&source_root, &mut files);
    let mut crate_visible = Vec::new();
    for file in &files {
        let relative = file.file_name().unwrap().to_string_lossy().to_string();
        let source = fs::read_to_string(file).unwrap();
        assert!(
            !source.contains("pub(super)") && !source.contains("pub(in "),
            "{relative} must not use other restricted visibility"
        );
        let code = strip_comments(&source);
        for line in code.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("pub(crate)") {
                crate_visible.push((relative.clone(), trimmed.to_string()));
            }
            if trimmed.starts_with("pub ") {
                for forbidden in [
                    "rlp_",
                    "encode_request",
                    "run_call",
                    "dispatch",
                    "parse_hex_quantity",
                    "decode_hex_data",
                    "parse_log",
                    "decode_single_bytes",
                    "decode_two_dynamic_bytes",
                    "validate_call_parts",
                    "minimal_int_bytes",
                    "chain_id_for",
                    "chain_for_id",
                    "write_length_prefix",
                    "validate_usdc_call",
                    "validate_deposit_for_burn",
                    "validate_receive_message",
                    "matching_log",
                    "word_u32",
                    "word_u64",
                    "word_u256",
                    "word_address",
                    "word_bytes32",
                    "class_for_error",
                    "validation_event",
                    "extract_jsonrpc_result",
                    "classify_http_status",
                    "fn finish",
                ] {
                    assert!(
                        !trimmed.contains(forbidden),
                        "{relative} must not expose internal helper {forbidden:?}: {trimmed}"
                    );
                }
            }
        }
    }
    let names: Vec<String> = crate_visible
        .iter()
        .map(|(file, line)| format!("{file}:{line}"))
        .collect();
    for expected in [
        "allowance.rs:pub(crate) fn new(",
        "allowance.rs:pub(crate) fn decode_allowance_result(",
        "calldata.rs:pub(crate) fn validate_call_parts(",
        "calldata.rs:pub(crate) fn build_allowance_call(",
        "calldata.rs:pub(crate) fn build_approve_call(",
        "encode.rs:pub(crate) fn encode_hex_prefixed(",
        "encode.rs:pub(crate) fn parse_hex_quantity_u64(",
        "encode.rs:pub(crate) fn parse_hex_quantity_u128(",
        "encode.rs:pub(crate) fn decode_hex_data(",
    ] {
        assert!(
            names.iter().any(|name| name.starts_with(expected)),
            "expected crate-visible helper {expected} is missing"
        );
    }
    assert_eq!(
        crate_visible.len(),
        9,
        "only the nine declared crate-visible helpers may exist: {crate_visible:?}"
    );
}

#[test]
fn public_surface_exports_every_declared_contract_type() {
    let lib = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs")).unwrap();
    for required in [
        "EvmError",
        "EvmHttpRequest",
        "EvmHttpResponse",
        "EvmTransportError",
        "EvmRpcTransport",
        "EvmProfile",
        "ContractRole",
        "ResolvedEndpoint",
        "EndpointPolicyMetadata",
        "resolve_endpoint",
        "verify_endpoint_policy",
        "ValidateAssetInput",
        "ValidateAssetOutcome",
        "ValidateAssetTask",
        "validate_asset_flow",
        "ValidateSpenderInput",
        "ValidateSpenderOutcome",
        "ValidateSpenderTask",
        "validate_spender_flow",
        "AllowanceObservation",
        "DecideApprovalInput",
        "DecideApprovalOutcome",
        "DecideApprovalTask",
        "ResidualAllowance",
        "decide_approval_flow",
        "report_residual_allowance",
        "EvmCall",
        "EvmU256",
        "BuildApprovalInput",
        "BuildApprovalOutcome",
        "BuildApprovalTask",
        "build_approval_flow",
        "BuildBurnInput",
        "BuildBurnOutcome",
        "BuildBurnTask",
        "build_burn_flow",
        "BuildReceiveInput",
        "BuildReceiveOutcome",
        "BuildReceiveTask",
        "build_receive_flow",
        "ValidateCallInput",
        "ValidateCallOutcome",
        "ValidateCallTask",
        "validate_call_flow",
        "EvmFeeQuote",
        "EvmFeeBound",
        "AccessListEntry",
        "EvmTransaction",
        "DecodedEvmTransaction",
        "keccak256",
        "keccak256_hex",
        "EncodeTransactionInput",
        "EncodeTransactionOutcome",
        "EncodeTransactionTask",
        "EncodedEvmTransaction",
        "encode_transaction_flow",
        "DecodeTransactionInput",
        "DecodeTransactionOutcome",
        "DecodeTransactionTask",
        "decode_transaction_flow",
        "VerifyAndFreezeInput",
        "VerifyAndFreezeOutcome",
        "VerifyAndFreezeTask",
        "FrozenEvmTransaction",
        "verify_and_freeze_flow",
        "VerifySignatureInput",
        "VerifySignatureOutcome",
        "VerifySignatureTask",
        "verify_signature_flow",
        "EvmLog",
        "EvmReceipt",
        "ReceiptStatus",
        "ParseReceiptInput",
        "ParseReceiptOutcome",
        "ParseReceiptTask",
        "parse_receipt_flow",
        "DepositForBurnEvent",
        "BurnMessageEvent",
        "MessageReceivedEvent",
        "EvmApprovalEvent",
        "BurnMessageCandidate",
        "ExtractDepositInput",
        "ExtractDepositOutcome",
        "ExtractDepositTask",
        "extract_deposit_flow",
        "ExtractBurnInput",
        "ExtractBurnOutcome",
        "ExtractBurnTask",
        "extract_burn_flow",
        "ExtractReceiveInput",
        "ExtractReceiveOutcome",
        "ExtractReceiveTask",
        "extract_receive_flow",
        "ExtractBurnCandidatesInput",
        "ExtractBurnCandidatesOutcome",
        "ExtractBurnCandidatesTask",
        "extract_burn_candidates_flow",
        "ExtractApprovalInput",
        "ExtractApprovalOutcome",
        "ExtractApprovalTask",
        "extract_approval_flow",
        "DecodeAbiBytesOutcome",
        "DecodeAbiBytesTask",
        "decode_abi_bytes_flow",
        "EvmTask",
        "EvmOutcome",
        "EvmOutcomeDiagnostics",
        "EvmProgress",
        "EvmResultClass",
        "ReadAllowanceOutcome",
        "ReadAllowanceTask",
        "VerifyNetworkOutcome",
        "VerifyNetworkTask",
        "ReadNonceOutcome",
        "ReadNonceTask",
        "ReadFeeQuoteOutcome",
        "ReadFeeQuoteTask",
        "EstimateGasOutcome",
        "EstimateGasTask",
        "ReadReceiptOutcome",
        "ReadReceiptTask",
        "read_receipt_flow",
        "evm_rpc_flow",
        "read_allowance_flow",
        "verify_network_flow",
        "read_nonce_flow",
        "read_fee_quote_flow",
        "estimate_gas_flow",
    ] {
        assert!(lib.contains(required), "lib.rs must export {required}");
    }
    for removed in [
        "AllowanceDecision",
        "classify_allowance",
        "decode_allowance_result",
        "verify_native_usdc_address",
        "verify_native_usdc_asset",
        "verify_native_usdc_token",
        "SELECTOR_APPROVE",
        "SELECTOR_ALLOWANCE",
        "SELECTOR_DEPOSIT_FOR_BURN",
        "SELECTOR_RECEIVE_MESSAGE",
        "build_allowance_call",
        "build_approve_call",
        "build_deposit_for_burn_call",
        "build_receive_message_call",
        "validate_call_for_profile",
        "encode_unsigned_transaction",
        "encode_signed_transaction",
        "signing_digest",
        "transaction_hash",
        "validate_signed_transaction_for_profile",
        "verify_evm_signature",
        "verify_ecdsa_signature",
        "point_mul",
        "field_p",
        "extract_deposit_for_burn",
        "extract_burn_message",
        "extract_receive_event",
    ] {
        assert!(
            !lib.contains(removed),
            "lib.rs must not keep bare export {removed}"
        );
    }
    let task_file =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/task.rs"))
            .expect("read task.rs");
    assert!(
        task_file.contains("pub trait EvmOutcomeDiagnostics {"),
        "task.rs must own the bounded EVM diagnostics projection trait"
    );
    assert!(
        task_file.contains("fn bridge_diagnostics(&self) -> Option<BridgeSimulationDiagnostics>"),
        "EVM outcomes must expose the owner bridge diagnostics projection"
    );
    let receipt_file =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/receipt.rs"))
            .expect("read receipt.rs");
    assert!(
        !receipt_file.lines().any(|line| line.starts_with("pub fn parse_receipt(")),
        "receipt.rs must not keep bare parse_receipt entry"
    );
    let event_file =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/event.rs"))
            .expect("read event.rs");
    for removed in [
        "pub fn extract_deposit_for_burn(",
        "pub fn extract_burn_message(",
        "pub fn extract_receive_event(",
    ] {
        assert!(
            !event_file.lines().any(|line| line.starts_with(removed)),
            "event.rs must not keep bare event entry {removed}"
        );
    }
    let encode =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/encode.rs"))
            .expect("read encode.rs");
    for removed in [
        "pub fn encode_unsigned_transaction(",
        "pub fn encode_signed_transaction(",
        "pub fn decode_transaction(",
        "pub fn signing_digest(",
        "pub fn transaction_hash(",
        "pub fn validate_signed_transaction_for_profile(",
        "pub fn with_access_list(",
    ] {
        assert!(
            !encode.lines().any(|line| line.starts_with(removed)),
            "encode.rs must not keep bare codec entry {removed}"
        );
    }
    let endpoint =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/endpoint.rs"))
            .expect("read endpoint.rs");
    assert!(endpoint.contains("pub fn resolve_endpoint("));
    assert!(endpoint.contains("fn valid_endpoint_url("));
    assert!(!endpoint.contains("EndpointSource"));
    assert!(!endpoint.contains("for (candidate"));
    assert!(!endpoint.contains("std::env"));
    assert!(!endpoint.contains("DEFAULT_"));
}

#[test]
fn source_avoids_network_env_files_keys_and_other_plugins() {
    let source_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_rs(&source_root, &mut files);
    for file in &files {
        let relative = file.file_name().unwrap().to_string_lossy().to_string();
        let code = strip_comments(&fs::read_to_string(file).unwrap());
        for forbidden in [
            "std::fs",
            "std::net",
            "std::process",
            "std::env",
            "std::time",
            "std::thread",
            "SystemTime",
            "Instant::now",
            "TcpStream",
            "UdpSocket",
            "ureq",
            "reqwest",
            "hyper",
            "tokio",
            "openssl",
            "eth_sendTransaction",
            "eth_sign",
            "personal_sign",
            "private_key",
            "passphrase",
            "mnemonic",
            "seed_phrase",
            "UNICLAVIGER_RPC_URL",
            "--rpc-url",
            "config_file",
            "uniclaviger_cctp",
            "uniclaviger_solana_cctp",
            "uniclaviger_klend",
            "uniclaviger_rpc",
            "uniclaviger_tx_submit",
            "uniclaviger_signer_client",
            "uniclaviger_openssl_signer",
            "uniclaviger_store",
            "uniclaviger_host",
            "uniclaviger_terminal",
            "sleep(",
            "getProgramAccounts",
        ] {
            assert!(
                !code.contains(forbidden),
                "{relative} must not contain forbidden token {forbidden:?}"
            );
        }
    }
}

#[test]
fn manifest_has_only_injected_transport_and_data_dependencies() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cargo = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    let mut in_dependencies = false;
    let mut normal = Vec::new();
    for line in cargo.lines().map(str::trim) {
        if line.starts_with('[') {
            in_dependencies = line == "[dependencies]";
            continue;
        }
        if !in_dependencies || line.is_empty() || line.starts_with('#') {
            continue;
        }
        normal.push(line.to_string());
    }
    assert_eq!(
        normal,
        vec![
            "uniclaviger-component-task-contract.workspace = true",
            "uniclaviger-data.workspace = true",
            "uniclaviger-kernel.workspace = true",
            "serde.workspace = true",
            "serde_json.workspace = true",
            "sha3.workspace = true",
        ],
        "EVM plugin dependencies are frozen to data/kernel/task-contract plus codec/serde/sha3"
    );
    for forbidden in [
        "ureq",
        "reqwest",
        "openssl",
        "uniclaviger-cctp",
        "uniclaviger-solana-cctp",
        "uniclaviger-klend",
        "uniclaviger-rpc",
        "uniclaviger-store",
        "uniclaviger-host",
        "solana-message",
        "solana-pubkey",
        "ed25519-dalek",
    ] {
        assert!(!cargo.contains(forbidden), "manifest names {forbidden}");
    }
}
