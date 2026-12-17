//! Dependency-free allowlist test for this crate's frozen public surface.

use std::fs;
use std::path::{Path, PathBuf};

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
        .map(|entry| entry.expect("read directory entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            if path.file_name().and_then(|name| name.to_str()) == Some("target") {
                continue;
            }
            collect_rs(&path, out);
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// Remove line and block comments while preserving code and string/char literals.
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

fn public_declarations(root: &Path, files: &[PathBuf]) -> Vec<(String, String)> {
    let mut declarations = Vec::new();
    for file in files {
        let relative = file
            .strip_prefix(root)
            .expect("source under crate root")
            .to_string_lossy()
            .replace('\\', "/");
        let source = fs::read_to_string(file)
            .unwrap_or_else(|error| panic!("read {}: {error}", file.display()));
        for line in strip_comments(&source).lines() {
            let trimmed = line.trim();
            // Only plain `pub` is part of the outward surface. `pub(crate)`
            // and private items stay crate-internal.
            if trimmed.split_whitespace().any(|token| token == "pub") {
                declarations.push((relative.clone(), trimmed.to_string()));
            }
        }
    }
    declarations.sort();
    declarations
}

#[test]
fn public_surface_scans_all_sources_against_frozen_allowlist() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    collect_rs(root, &mut files);
    assert!(
        files.iter().any(|file| file.ends_with("src/lib.rs")),
        "scanner must include src/lib.rs"
    );
    assert!(
        files.iter().any(|file| file.ends_with("src/task.rs")),
        "scanner must include src/task.rs"
    );
    assert!(
        files.iter().any(|file| file.ends_with("src/reader.rs")),
        "scanner must include src/reader.rs"
    );
    assert!(
        files.iter().any(|file| file.ends_with("src/wire.rs")),
        "scanner must include src/wire.rs"
    );

    let expected: Vec<(String, String)> = [
        // Crate root: only the task machine module and declared re-exports.
        ("src/lib.rs", "pub mod task;"),
        (
            "src/lib.rs",
            "pub use http::{HttpRequest, HttpResponse, HttpTransport, TransportError};",
        ),
        (
            "src/lib.rs",
            "pub use reader::{PortfolioConfig, PortfolioTask};",
        ),
        (
            "src/lib.rs",
            "pub use task::{PortfolioResultClass, PortfolioTaskOutcome, portfolio_read_flow};",
        ),
        // Declared HTTP boundary input/answer types required by the task.
        ("src/http.rs", "pub struct HttpRequest {"),
        ("src/http.rs", "pub url: String,"),
        ("src/http.rs", "pub fn get(url: impl Into<String>) -> Self {"),
        ("src/http.rs", "pub struct HttpResponse {"),
        ("src/http.rs", "pub status: u16,"),
        ("src/http.rs", "pub body: String,"),
        (
            "src/http.rs",
            "pub fn new(status: u16, body: impl Into<String>) -> Self {",
        ),
        ("src/http.rs", "pub fn ok(body: impl Into<String>) -> Self {"),
        ("src/http.rs", "pub enum TransportError {"),
        ("src/http.rs", "pub trait HttpTransport {"),
        // Portfolio task handle and configuration constructor.
        ("src/reader.rs", "pub struct PortfolioConfig {"),
        (
            "src/reader.rs",
            "pub fn new(base_url: impl Into<String>) -> Self {",
        ),
        (
            "src/reader.rs",
            "pub fn with_max_pages(mut self, max_pages: usize) -> Self {",
        ),
        ("src/reader.rs", "pub struct PortfolioTask<'a> {"),
        (
            "src/reader.rs",
            "pub fn new(transport: &'a dyn HttpTransport, config: PortfolioConfig) -> Self {",
        ),
        (
            "src/reader.rs",
            "pub fn run(&self, request: &PortfolioReadRequest, read_at: Timestamp) -> PortfolioTaskOutcome {",
        ),
        // Declared task machine, result class and task outcome.
        ("src/task.rs", "pub portfolio_read_flow {"),
        ("src/task.rs", "pub enum PortfolioResultClass {"),
        (
            "src/task.rs",
            "pub fn terminal_state(self) -> portfolio_read_flow::State {",
        ),
        (
            "src/task.rs",
            "pub fn from_terminal(state: portfolio_read_flow::State) -> Option<Self> {",
        ),
        ("src/task.rs", "pub struct PortfolioTaskOutcome {"),
        ("src/task.rs", "pub terminal: portfolio_read_flow::State,"),
        ("src/task.rs", "pub result_class: PortfolioResultClass,"),
        ("src/task.rs", "pub evidence: ExternalEvidence,"),
        (
            "src/task.rs",
            "pub fn new(terminal: portfolio_read_flow::State, evidence: ExternalEvidence) -> Self {",
        ),
    ]
    .into_iter()
    .map(|(file, text)| (file.to_string(), text.to_string()))
    .collect();
    let mut expected = expected;
    expected.sort();

    assert_eq!(
        public_declarations(root, &files),
        expected,
        "only the frozen task-machine contract may be public"
    );

    // The crate root exposes exactly the declared task machine module and
    // re-exports; internal modules stay private.
    let lib = fs::read_to_string(root.join("src/lib.rs")).expect("read lib.rs");
    let public_modules: Vec<&str> = lib
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("pub mod "))
        .collect();
    assert_eq!(public_modules, vec!["pub mod task;"]);
}

#[test]
fn layer_dependencies_are_allowlisted() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cargo = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    let allowed = ["kamino-agent-data", "kamino-agent-kernel"];
    for line in cargo.lines().map(str::trim) {
        if !line.starts_with("kamino-agent-") {
            continue;
        }
        assert!(
            allowed
                .iter()
                .any(|allowed| line.starts_with(&format!("{allowed}.workspace"))),
            "forbidden dependency edge: {line}"
        );
    }
}
