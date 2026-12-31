//! Dependency-free allowlist test for this crate's frozen public surface.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Every externally visible declaration this crate may contain in `src/`.
///
/// The outward contract is only the reconciliation task machine module, the
/// task/session/handle and terminal types, their declared methods and the
/// public fields of the trace edge type. Every other item and module must stay
/// private.
const ALLOWED_PUBLIC_DECLARATIONS: &[&str] = &[
    "pub mod reconcile;",
    "pub reconcile_flow {",
    "pub use session::{ReconcileEdge, ReconcileSession, ReconcileTask, ReconcileTerminal};",
    "pub struct ReconcileEdge {",
    "pub from: super::reconcile_flow::State,",
    "pub event: super::reconcile_flow::Event,",
    "pub to: super::reconcile_flow::State,",
    "pub enum ReconcileTerminal {",
    "pub fn state_name(&self) -> &'static str {",
    "pub fn positions(&self) -> &ReconciledPositions {",
    "pub fn into_positions(self) -> ReconciledPositions {",
    "pub struct ReconcileSession {",
    "pub struct ReconcileTask;",
    "pub fn run(dataset: Dataset, field_catalog: FieldCatalog, source_map: SourceMap) -> ProcessResult<ReconciledPositions> {",
    "pub fn attribute_dataset(dataset: Dataset, field_catalog: &FieldCatalog, source_map: &SourceMap) -> AttributedDataset {",
    "pub fn new(dataset: Dataset, field_catalog: FieldCatalog, source_map: SourceMap) -> Self {",
    "pub fn stage(&self) -> super::reconcile_flow::State {",
    "pub fn terminal(&self) -> Option<&ReconcileTerminal> {",
    "pub fn trace(&self) -> &[ReconcileEdge] {",
    "pub fn run_to_terminal(&mut self) -> &ReconcileTerminal {",
    "pub fn into_result(self) -> ProcessResult<ReconciledPositions> {",
];

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
        .map(|entry| entry.expect("dir entry").path())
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

#[test]
fn public_surface_and_layer_dependencies_are_allowlisted() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = root.join("src");
    let mut files = Vec::new();
    collect_rs(&src, &mut files);
    assert!(
        files.contains(&src.join("lib.rs")),
        "source scan must include lib.rs"
    );
    assert!(
        files.len() >= 4,
        "source scan must cover every module file, found {files:?}"
    );

    let mut actual = BTreeSet::new();
    let mut duplicates = Vec::new();
    for path in &files {
        let text = fs::read_to_string(path).unwrap_or_else(|error| {
            panic!("read {}: {error}", path.display());
        });
        for (index, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") || trimmed.starts_with("pub(") {
                continue;
            }
            if trimmed.starts_with("pub ") && !actual.insert(trimmed.to_string()) {
                duplicates.push(format!(
                    "{}:{}: duplicate public declaration {trimmed}",
                    path.display(),
                    index + 1
                ));
            }
        }
    }
    assert!(
        duplicates.is_empty(),
        "duplicate public declarations: {duplicates:?}"
    );

    let expected: BTreeSet<String> = ALLOWED_PUBLIC_DECLARATIONS
        .iter()
        .map(|declaration| declaration.to_string())
        .collect();
    assert_eq!(
        expected.len(),
        ALLOWED_PUBLIC_DECLARATIONS.len(),
        "allowlist must not contain duplicate entries"
    );
    let unexpected: Vec<&String> = actual.difference(&expected).collect();
    let missing: Vec<&String> = expected.difference(&actual).collect();
    assert!(
        unexpected.is_empty(),
        "extra public declarations leaked out of the crate: {unexpected:?}"
    );
    assert!(
        missing.is_empty(),
        "frozen public declarations disappeared: {missing:?}"
    );
    assert_eq!(actual, expected);

    // Requirement extraction and reconciliation internals must be plain
    // private items, not crate-visible helpers.
    for path in &files {
        let text = fs::read_to_string(path).unwrap();
        assert!(
            !text.contains("pub(crate)"),
            "{} must not keep pub(crate) helpers; use private visibility inside the module tree",
            path.display()
        );
    }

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
