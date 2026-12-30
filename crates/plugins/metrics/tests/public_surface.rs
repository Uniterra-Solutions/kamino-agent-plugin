//! Dependency-free allowlist test for this crate's frozen public surface.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Every plain `pub` declaration allowed in this crate's `src/` tree.
///
/// Only the metrics task machine module, task handle, declared input/answer
/// types and declared result classes may be outward visible. Pure judgement,
/// display and processing helpers stay private.
const ALLOWED_PUBLIC_ITEMS: &[&str] = &[
    // Crate root: task module re-export and declared metric input/answer types.
    "pub mod task;",
    "pub use http::{HttpRequest, HttpResponse, HttpTransport, TransportError};",
    "pub use http_source::{MetricsConfig, MetricsHttpSource};",
    "pub use task::{",
    // Declared metrics HTTP boundary types.
    "pub struct HttpRequest {",
    "pub url: String,",
    "pub fn get(url: impl Into<String>) -> Self {",
    "pub struct HttpResponse {",
    "pub status: u16,",
    "pub body: String,",
    "pub fn new(status: u16, body: impl Into<String>) -> Self {",
    "pub fn ok(body: impl Into<String>) -> Self {",
    "pub enum TransportError {",
    "pub trait HttpTransport {",
    // HTTP-backed metrics source configuration and constructor.
    "pub struct MetricsConfig {",
    "pub fn new(base_url: impl Into<String>) -> Self {",
    "pub struct MetricsHttpSource {",
    "pub fn new(transport: Box<dyn HttpTransport>, config: MetricsConfig, field_catalog: &FieldCatalog) -> Self {",
    "pub enum MetricQuality {",
    "pub struct MetricFact {",
    "pub observation: Observation,",
    "pub basis: PricingBasis,",
    "pub quality: MetricQuality,",
    "pub enum MetricLookup {",
    "pub trait MetricsSource {",
    "pub struct MetricTable {",
    "pub fn new() -> Self {",
    "pub fn insert(&mut self, fact: MetricFact) -> Option<MetricFact> {",
    "pub fn fail(",
    "pub fn mark_not_provided(",
    "pub struct FieldMetricAnswer {",
    "pub key: PositionKey,",
    "pub field: FieldId,",
    "pub requested_basis: PricingBasis,",
    "pub source_basis: Option<PricingBasis>,",
    "pub answer: FieldAnswer,",
    "pub struct MetricsCollection {",
    "pub answers: Vec<FieldMetricAnswer>,",
    "pub evidence: ExternalEvidence,",
    "pub struct MetricsReadTask<'a> {",
    "pub fn new(source: &'a dyn MetricsSource, field_catalog: &'a FieldCatalog) -> Self {",
    "pub fn run(&self, request: MetricsReadRequest) -> MetricsTaskOutcome {",
    // Task module: declared machine, result class and terminal outcome.
    "pub metrics_read_flow {",
    "pub read_liquidity_pnl_flow {",
    "pub read_obligation_pnl_flow {",
    "pub read_strategy_metrics_flow {",
    "pub read_vault_metrics_flow {",
    "pub read_vault_pnl_flow {",
    "pub enum MetricsResultClass {",
    "pub fn terminal_state(self) -> metrics_read_flow::State {",
    "pub fn from_terminal(state: metrics_read_flow::State) -> Option<Self> {",
    "pub struct MetricsTaskOutcome {",
    "pub terminal: metrics_read_flow::State,",
    "pub result_class: MetricsResultClass,",
    "pub collection: MetricsCollection,",
    "pub fn new(terminal: metrics_read_flow::State, collection: MetricsCollection) -> Self {",
    "pub fn evidence(&self) -> &ExternalEvidence {",
];

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
        .map(|entry| entry.expect("directory entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_rs(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

fn public_lines(root: &Path) -> Vec<(String, usize, String)> {
    let mut files = Vec::new();
    collect_rs(root, &mut files);
    files.sort();
    let mut found = Vec::new();
    for path in files {
        let relative = path
            .strip_prefix(root)
            .expect("source under crate src")
            .to_string_lossy()
            .replace('\\', "/");
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
        assert!(
            !text.contains("pub(crate)") && !text.contains("pub(super)"),
            "{relative} must not keep crate-visible helpers; use private visibility"
        );
        for (index, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            // Only plain `pub` is part of the outward surface; comments and
            // crate-private visibility are not public declarations.
            if trimmed.starts_with("//") {
                continue;
            }
            if trimmed.starts_with("pub ") || trimmed.starts_with("pub\t") {
                found.push((relative.clone(), index + 1, trimmed.to_string()));
            }
        }
    }
    found
}

#[test]
fn public_surface_scans_all_sources_against_frozen_allowlist() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = root.join("src");
    let mut files = Vec::new();
    collect_rs(&src, &mut files);
    assert!(
        files.contains(&src.join("lib.rs")),
        "source scan must include lib.rs"
    );
    assert!(
        files.contains(&src.join("task.rs")),
        "source scan must include task.rs"
    );
    assert!(
        files.iter().any(|path| path.ends_with("src/tests/mod.rs")),
        "source scan must include crate-internal unit test modules"
    );

    let mut allowed_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for item in ALLOWED_PUBLIC_ITEMS {
        *allowed_counts.entry(item).or_insert(0) += 1;
    }
    assert!(
        allowed_counts.values().all(|count| *count == 1),
        "allowlist must not contain duplicate entries"
    );

    let mut actual_counts: BTreeMap<String, usize> = BTreeMap::new();
    for (path, line, text) in public_lines(&src) {
        assert!(
            allowed_counts.contains_key(text.as_str()),
            "unexpected public item at src/{path}:{line}: {text}"
        );
        *actual_counts.entry(text).or_insert(0) += 1;
    }
    for item in ALLOWED_PUBLIC_ITEMS {
        assert_eq!(
            actual_counts.get(*item).copied().unwrap_or(0),
            1,
            "frozen public item missing or duplicated: {item}"
        );
    }

    // The crate root exposes exactly the task module and its declared
    // re-exports.
    let lib = fs::read_to_string(src.join("lib.rs")).expect("read lib.rs");
    let public_modules: Vec<&str> = lib
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("pub mod "))
        .collect();
    assert_eq!(public_modules, vec!["pub mod task;"]);
    let export_block = lib
        .split_once("pub use task::{")
        .expect("crate root re-exports task items")
        .1
        .split_once("};")
        .expect("closed task re-export block")
        .0;
    let mut exports: Vec<&str> = export_block
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    exports.sort_unstable();
    assert_eq!(
        exports,
        vec![
            "MetricsResultClass",
            "MetricsTaskOutcome",
            "metrics_read_flow",
            "read_liquidity_pnl_flow",
            "read_obligation_pnl_flow",
            "read_strategy_metrics_flow",
            "read_vault_metrics_flow",
            "read_vault_pnl_flow"
        ]
    );
}

#[test]
fn layer_dependencies_are_allowlisted() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cargo = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    let allowed = ["uniclaviger-data", "uniclaviger-kernel"];
    for line in cargo.lines().map(str::trim) {
        if !line.starts_with("uniclaviger-") {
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
