//! Dependency and source-boundary checks for the solana-tx plugin.

use std::fs;
use std::path::{Path, PathBuf};

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
        .map(|entry| entry.expect("read directory entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

#[test]
fn dependency_edges_are_allowlisted_and_no_network_or_key_crates_are_used() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cargo = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    for line in cargo.lines().map(str::trim) {
        if line.starts_with("kamino-agent-") {
            let allowed = [
                "kamino-agent-data",
                "kamino-agent-kernel",
                "kamino-agent-component-task-contract",
            ];
            assert!(
                allowed
                    .iter()
                    .any(|allowed| line.starts_with(&format!("{allowed}.workspace"))),
                "forbidden dependency edge: {line}"
            );
        }
    }
    for forbidden in [
        "ureq",
        "reqwest",
        "hyper",
        "rustls",
        "openssl",
        "kamino-agent-plugin-klend",
        "kamino-agent-plugin-tx-submit",
        "kamino-agent-host",
    ] {
        assert!(
            !cargo.contains(forbidden),
            "solana-tx must not depend on {forbidden}"
        );
    }
}

#[test]
fn private_modules_hold_no_public_declarations() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for module in ["codec.rs", "compile.rs", "decode.rs", "sign.rs"] {
        let source = fs::read_to_string(root.join(module)).expect("read private module");
        for line in source.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") || trimmed.starts_with('*') {
                continue;
            }
            let tokens: Vec<&str> = trimmed.split_whitespace().collect();
            assert!(
                !tokens.contains(&"pub"),
                "private module {module} must not expose raw pub declarations: {trimmed}"
            );
        }
    }
    let mut files = Vec::new();
    rust_sources(&root, &mut files);
    assert!(files.iter().any(|file| file.ends_with("src/lib.rs")));
}
