//! Dependency-free allowlist test for the T32 Scope plugin public surface.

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

fn public_declarations(source_root: &Path, files: &[PathBuf]) -> Vec<(String, String)> {
    let mut declarations = Vec::new();
    for file in files {
        let relative = file
            .strip_prefix(source_root)
            .expect("source under src")
            .to_string_lossy()
            .replace('\\', "/");
        let source = fs::read_to_string(file).expect("read source");
        for line in strip_comments(&source).lines() {
            let trimmed = line.trim();
            if trimmed.split_whitespace().any(|token| token == "pub") {
                declarations.push((relative.clone(), trimmed.to_string()));
            }
        }
    }
    declarations.sort();
    declarations
}

fn normal_dependency_lines(cargo: &str) -> Vec<String> {
    let mut in_normal = false;
    let mut lines = Vec::new();
    for line in cargo.lines().map(str::trim) {
        if line.starts_with('[') {
            in_normal = line == "[dependencies]";
            continue;
        }
        if !in_normal || line.is_empty() || line.starts_with('#') {
            continue;
        }
        lines.push(line.to_string());
    }
    lines
}

#[test]
fn public_surface_scans_all_sources_against_frozen_allowlist() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source_root = manifest_dir.join("src");
    let mut files = Vec::new();
    collect_rs(&source_root, &mut files);
    for required in [
        "src/lib.rs",
        "src/task.rs",
        "src/layout.rs",
        "src/decode.rs",
    ] {
        assert!(
            files.iter().any(|file| file.ends_with(required)),
            "source scan must cover {required}"
        );
    }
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
        vec!["decode.rs", "layout.rs", "lib.rs", "task.rs"],
        "only the frozen Scope plugin source files exist"
    );

    let expected: Vec<(String, String)> = [
        ("lib.rs", "pub mod task;"),
        ("lib.rs", "pub use task::scope_decode_flow;"),
        ("lib.rs", "pub struct DecodeScopePricesTask;"),
        (
            "lib.rs",
            "pub fn run(&self, input: &OracleDecodeInput) -> OracleDecodeAnswer {",
        ),
        ("task.rs", "pub scope_decode_flow {"),
    ]
    .into_iter()
    .map(|(file, text)| (file.to_string(), text.to_string()))
    .collect();
    let mut expected = expected;
    expected.sort();

    assert_eq!(
        public_declarations(&source_root, &files),
        expected,
        "only the decode task and machine may be public"
    );

    let lib = fs::read_to_string(source_root.join("lib.rs")).expect("read lib.rs");
    assert!(lib.contains("mod decode;"));
    assert!(lib.contains("mod layout;"));
    assert!(lib.contains("pub mod task;"));
    assert!(!lib.contains("pub mod decode;"));
    assert!(!lib.contains("pub mod layout;"));
    assert!(lib.contains("```compile_fail"));

    // Raw Scope OraclePrices layout decoding stays only in this Scope plugin:
    // KLend and the Host must not carry a second entry/header decoder.
    let workspace_root = manifest_dir
        .parent()
        .expect("plugins layer")
        .parent()
        .expect("crates layer")
        .parent()
        .expect("workspace root");
    for crate_path in ["crates/plugins/klend/src", "crates/host/cli/src"] {
        let mut sources = Vec::new();
        collect_rs(&workspace_root.join(crate_path), &mut sources);
        for file in sources {
            let code = strip_comments(&fs::read_to_string(&file).unwrap());
            for forbidden in [
                "SCOPE_PRICES_HEADER_BYTES",
                "SCOPE_PRICE_ENTRY_BYTES",
                "verify_fact_against_batch",
            ] {
                assert!(
                    !code.contains(forbidden),
                    "{} must not duplicate Scope price layout decoding ({forbidden})",
                    file.display()
                );
            }
        }
    }

    for file in &files {
        let relative = file.strip_prefix(&source_root).unwrap();
        let code = strip_comments(&fs::read_to_string(file).unwrap());
        for forbidden in [
            "std::fs",
            "std::net",
            "std::process",
            "std::time",
            "SystemTime",
            "Instant::now",
            "UNIX_EPOCH",
            "TcpStream",
            "UdpSocket",
            "rand::",
            "thread_rng",
            "chrono::",
            "ureq",
            "reqwest",
            "hyper",
            "tokio",
            "openssl",
            "anchor",
            "scope_types",
            "scope-types",
            "uniclaviger_klend",
            "uniclaviger_metrics",
            "uniclaviger_portfolio",
            "uniclaviger_scope",
            "uniclaviger_rpc",
            "uniclaviger_solana_tx",
            "uniclaviger_tx_submit",
            "uniclaviger_signer_client",
            "uniclaviger_openssl_signer",
            "uniclaviger_store",
            "uniclaviger_terminal",
            "uniclaviger_host",
            "LocalStore",
            "SignMessageTask",
            "SubmitTransactionTask",
            "sleep",
            "retry",
            "sendTransaction",
            "getMultipleAccounts",
            "getProgramAccounts",
        ] {
            assert!(
                !code.contains(forbidden),
                "{} must not contain forbidden token {forbidden:?}",
                relative.display()
            );
        }
    }
}

#[test]
fn scope_formal_dependencies_are_only_kernel_and_data_and_contract_types_compile() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cargo = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    let normal = normal_dependency_lines(&cargo);
    assert_eq!(
        normal,
        vec![
            "uniclaviger-data.workspace = true",
            "uniclaviger-kernel.workspace = true",
        ],
        "Scope formal dependencies must contain only kernel and data"
    );
    for forbidden in [
        "uniclaviger-host",
        "uniclaviger-klend",
        "uniclaviger-rpc",
        "uniclaviger-component-handler",
        "anchor-lang",
        "scope-types =",
        "ureq",
        "reqwest",
        "openssl",
    ] {
        assert!(!cargo.contains(forbidden), "manifest names {forbidden}");
    }

    use uniclaviger_data::oracle::{OracleDecodeAnswer, OracleDecodeInput};
    use uniclaviger_scope::DecodeScopePricesTask;
    // The task method accepts the frozen T30 input and returns its frozen answer.
    let _: fn(&DecodeScopePricesTask, &OracleDecodeInput) -> OracleDecodeAnswer =
        DecodeScopePricesTask::run;
    let machine = &uniclaviger_scope::scope_decode_flow::SPEC;
    assert!(machine.terminal.contains(&"Decoded"));
    assert!(machine.terminal.contains(&"InvalidRequest"));
    assert!(machine.terminal.contains(&"Incomplete"));
    assert!(machine.terminal.contains(&"WrongFeed"));
    assert!(machine.terminal.contains(&"UnsupportedFormat"));
    assert!(machine.terminal.contains(&"MissingPrice"));
    assert!(machine.terminal.contains(&"InvalidData"));
}
