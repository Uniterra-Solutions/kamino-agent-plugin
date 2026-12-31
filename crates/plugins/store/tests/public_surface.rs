//! Dependency-free allowlist test for this crate's frozen public surface.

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
        } else if path.extension().and_then(|extension| extension.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

/// Remove line/block comments while preserving code and string/char literals.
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
        let source = fs::read_to_string(file)
            .unwrap_or_else(|error| panic!("read {}: {error}", file.display()));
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

#[test]
fn public_surface_scans_all_sources_against_frozen_allowlist() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source_root = manifest_dir.join("src");
    let mut files = Vec::new();
    rust_sources(&source_root, &mut files);
    assert!(
        files.iter().any(|file| file.ends_with("src/lib.rs")),
        "scanner must include lib.rs"
    );
    assert!(
        files.iter().any(|file| file.ends_with("src/task.rs")),
        "scanner must include task.rs"
    );
    assert!(
        files.iter().any(|file| file.ends_with("src/preview.rs")),
        "scanner must include preview.rs"
    );
    assert!(
        files.iter().any(|file| file.ends_with("src/bridge.rs")),
        "scanner must include bridge.rs"
    );
    assert!(
        files
            .iter()
            .any(|file| file.ends_with("src/bridge_preview.rs")),
        "scanner must include bridge_preview.rs"
    );

    let expected: Vec<(String, String)> = [
        ("lib.rs", "pub mod task;"),
        ("lib.rs", "pub use task::{"),
        ("lib.rs", "pub use bridge::{"),
        (
            "lib.rs",
            "pub use bridge_preview::{",
        ),
        ("lib.rs", "pub use preview::{"),
        ("lib.rs", "pub enum LoadVersionsOutcome {"),
        ("lib.rs", "pub enum LoadFieldCatalogOutcome {"),
        ("lib.rs", "pub enum LoadDecimalsOutcome {"),
        ("lib.rs", "pub enum LoadSourcesOutcome {"),
        ("lib.rs", "pub enum LoadSemanticsOutcome {"),
        ("lib.rs", "pub load_versions_flow {"),
        ("lib.rs", "pub load_field_catalog_flow {"),
        ("lib.rs", "pub load_decimals_flow {"),
        ("lib.rs", "pub load_sources_flow {"),
        ("lib.rs", "pub load_semantics_flow {"),
        ("lib.rs", "pub struct LoadVersionsTask;"),
        ("lib.rs", "pub struct LoadFieldCatalogTask;"),
        ("lib.rs", "pub struct LoadDecimalsTask;"),
        ("lib.rs", "pub struct LoadSourcesTask;"),
        ("lib.rs", "pub struct LoadSemanticsTask;"),
        ("lib.rs", "pub fn load() -> LoadVersionsOutcome {"),
        ("lib.rs", "pub fn load() -> LoadFieldCatalogOutcome {"),
        ("lib.rs", "pub fn load() -> LoadDecimalsOutcome {"),
        ("lib.rs", "pub fn load() -> LoadSourcesOutcome {"),
        ("lib.rs", "pub fn load() -> LoadSemanticsOutcome {"),
        ("lib.rs", "pub struct LocalStore {"),
        ("lib.rs", "pub fn new(root: impl Into<PathBuf>) -> Self {"),
        (
            "lib.rs",
            "pub fn at_default_location() -> Result<Self, SafeError> {",
        ),
        ("lib.rs", "pub struct StoreReadTask<'a> {"),
        ("lib.rs", "pub fn new(store: &'a LocalStore) -> Self {"),
        ("lib.rs", "pub fn new(store: &'a LocalStore) -> Self {"),
        (
            "lib.rs",
            "pub fn run(&self, scope: &Scope) -> StoreReadOutcome {",
        ),
        ("lib.rs", "pub struct StoreWriteTask<'a> {"),
        (
            "lib.rs",
            "pub fn run(&self, proposal: &ConditionalWriteProposal) -> StoreTaskOutcome {",
        ),
        ("task.rs", "pub commit_binding_flow {"),
        ("task.rs", "pub read_binding_flow {"),
        ("task.rs", "pub enum ReadBindingOutcome {"),
        ("task.rs", "pub struct StoreReadOutcome {"),
        ("task.rs", "pub terminal: read_binding_flow::State,"),
        ("task.rs", "pub outcome: ReadBindingOutcome,"),
        (
            "task.rs",
            "pub result: ProcessResult<Binding>,",
        ),
        (
            "task.rs",
            "pub fn new(outcome: ReadBindingOutcome) -> Self {",
        ),
        ("task.rs", "pub enum CommitBindingOutcome {"),
        ("task.rs", "pub enum StoreResultClass {"),
        (
            "task.rs",
            "pub fn terminal_state(self) -> commit_binding_flow::State {",
        ),
        (
            "task.rs",
            "pub fn from_terminal(state: commit_binding_flow::State) -> Option<Self> {",
        ),
        (
            "task.rs",
            "pub fn from_result(result: &StoreWriteResult) -> Self {",
        ),
        ("task.rs", "pub struct StoreTaskOutcome {"),
        ("task.rs", "pub terminal: commit_binding_flow::State,"),
        ("task.rs", "pub outcome: CommitBindingOutcome,"),
        ("task.rs", "pub result_class: StoreResultClass,"),
        ("task.rs", "pub result: StoreWriteResult,"),
        (
            "task.rs",
            "pub fn new(outcome: CommitBindingOutcome) -> Self {",
        ),
        ("preview.rs", "pub create_position_preview_flow {"),
        ("preview.rs", "pub enum CreatePositionPreviewOutcome {"),
        ("preview.rs", "pub fn terminal_state(&self) -> create_position_preview_flow::State {"),
        ("preview.rs", "pub fn process_result(&self) -> ProcessResult<PreviewRecord> {"),
        ("preview.rs", "pub struct CreatePositionPreviewTask<'a> {"),
        ("preview.rs", "pub fn create("),
        ("preview.rs", "pub enum PreviewSignatureStage {"),
        ("preview.rs", "pub enum PreviewOutcome {"),
        ("preview.rs", "pub load_position_preview_flow {"),
        ("preview.rs", "pub enum LoadPositionPreviewReason {"),
        ("preview.rs", "pub enum LoadPositionPreviewOutcome {"),
        (
            "preview.rs",
            "pub fn terminal_state(&self) -> load_position_preview_flow::State {",
        ),
        ("preview.rs", "pub fn process_result(&self) -> ProcessResult<PreviewRecord> {"),
        ("preview.rs", "pub struct LoadPositionPreviewTask<'a> {"),
        ("preview.rs", "pub fn new(store: &'a LocalStore) -> Self {"),
        (
            "preview.rs",
            "pub fn load(&self, digest: ConfirmationDigest, now: Timestamp) -> LoadPositionPreviewOutcome {",
        ),
        ("preview.rs", "pub claim_position_preview_flow {"),
        ("preview.rs", "pub enum ClaimPositionPreviewOutcome {"),
        (
            "preview.rs",
            "pub fn terminal_state(&self) -> claim_position_preview_flow::State {",
        ),
        ("preview.rs", "pub fn process_result(&self) -> ProcessResult<PreviewRecord> {"),
        ("preview.rs", "pub struct ClaimPositionPreviewTask<'a> {"),
        ("preview.rs", "pub fn new(store: &'a LocalStore) -> Self {"),
        ("preview.rs", "pub fn claim("),
        ("preview.rs", "pub record_position_signature_flow {"),
        ("preview.rs", "pub enum RecordPositionSignatureOutcome {"),
        (
            "preview.rs",
            "pub fn terminal_state(&self) -> record_position_signature_flow::State {",
        ),
        ("preview.rs", "pub fn process_result(&self) -> ProcessResult<PreviewRecord> {"),
        ("preview.rs", "pub struct RecordPositionSignatureTask<'a> {"),
        ("preview.rs", "pub fn new(store: &'a LocalStore) -> Self {"),
        ("preview.rs", "pub fn record("),
        ("preview.rs", "pub close_position_preview_flow {"),
        ("preview.rs", "pub enum ClosePositionPreviewOutcome {"),
        (
            "preview.rs",
            "pub fn terminal_state(&self) -> close_position_preview_flow::State {",
        ),
        ("preview.rs", "pub fn process_result(&self) -> ProcessResult<PreviewRecord> {"),
        ("preview.rs", "pub struct ClosePositionPreviewTask<'a> {"),
        ("preview.rs", "pub fn new(store: &'a LocalStore) -> Self {"),
        ("preview.rs", "pub fn new(store: &'a LocalStore) -> Self {"),
        ("preview.rs", "pub fn close("),
        ("bridge.rs", "pub enum LegacyCleanupPermission {"),
        ("bridge.rs", "pub struct BridgeRecordTask<'a> {"),
        ("bridge.rs", "pub fn new(store: &'a LocalStore) -> Self {"),
        ("bridge.rs", "pub fn run("),
        ("bridge.rs", "pub fn load("),
        ("bridge.rs", "pub fn find_by_source_transaction("),
        ("bridge.rs", "pub supersede_step_preview_flow {"),
        ("bridge.rs", "pub enum SupersedeStepPreviewRefusal {"),
        ("bridge.rs", "pub enum SupersedeStepPreviewOutcome {"),
        (
            "bridge.rs",
            "pub fn terminal_state(&self) -> supersede_step_preview_flow::State {",
        ),
        ("bridge.rs", "pub fn error(&self) -> Option<&SafeError> {"),
        (
            "bridge.rs",
            "pub fn process_result(&self) -> ProcessResult<BridgeTransferRecord> {",
        ),
        ("bridge.rs", "pub record_step_progress_flow {"),
        ("bridge.rs", "pub enum RecordStepProgressOutcome {"),
        (
            "bridge.rs",
            "pub fn terminal_state(&self) -> record_step_progress_flow::State {",
        ),
        (
            "bridge.rs",
            "pub fn process_result(&self) -> ProcessResult<BridgeTransferRecord> {",
        ),
        ("bridge.rs", "pub struct RecordStepProgressTask<'a> {"),
        ("bridge.rs", "pub fn new(store: &'a LocalStore) -> Self {"),
        ("bridge.rs", "pub fn record("),
        ("bridge.rs", "pub struct SupersedeStepPreviewTask<'a> {"),
        ("bridge.rs", "pub fn new(store: &'a LocalStore) -> Self {"),
        ("bridge.rs", "pub fn compare("),
        ("bridge.rs", "pub fn commit("),
        ("bridge_preview.rs", "pub enum BridgePreviewSignatureStage {"),
        ("bridge_preview.rs", "pub enum BridgePreviewOutcome {"),
        ("bridge_preview.rs", "pub struct BridgePreviewTask<'a> {"),
        ("bridge_preview.rs", "pub fn new(store: &'a LocalStore) -> Self {"),
        ("bridge_preview.rs", "pub fn create("),
        ("bridge_preview.rs", "pub fn load(&self, digest: BridgeDigest, now: Timestamp) -> ProcessResult<BridgePreviewRecord> {"),
        ("bridge_preview.rs", "pub record_step_signature_flow {"),
        ("bridge_preview.rs", "pub enum RecordStepSignatureOutcome {"),
        (
            "bridge_preview.rs",
            "pub fn terminal_state(&self) -> record_step_signature_flow::State {",
        ),
        (
            "bridge_preview.rs",
            "pub fn process_result(&self) -> ProcessResult<BridgePreviewRecord> {",
        ),
        ("bridge_preview.rs", "pub struct RecordStepSignatureTask<'a> {"),
        ("bridge_preview.rs", "pub fn new(store: &'a LocalStore) -> Self {"),
        ("bridge_preview.rs", "pub fn record("),
        ("bridge_preview.rs", "pub close_step_preview_flow {"),
        ("bridge_preview.rs", "pub enum CloseStepPreviewOutcome {"),
        (
            "bridge_preview.rs",
            "pub fn terminal_state(&self) -> close_step_preview_flow::State {",
        ),
        (
            "bridge_preview.rs",
            "pub fn process_result(&self) -> ProcessResult<BridgePreviewRecord> {",
        ),
        ("bridge_preview.rs", "pub struct CloseStepPreviewTask<'a> {"),
        ("bridge_preview.rs", "pub fn new(store: &'a LocalStore) -> Self {"),
        ("bridge_preview.rs", "pub fn close("),
        ("bridge_preview.rs", "pub claim_step_preview_flow {"),
        ("bridge_preview.rs", "pub enum ClaimStepPreviewOutcome {"),
        (
            "bridge_preview.rs",
            "pub fn terminal_state(&self) -> claim_step_preview_flow::State {",
        ),
        ("bridge_preview.rs", "pub fn error(&self) -> Option<&SafeError> {"),
        (
            "bridge_preview.rs",
            "pub fn process_result(&self) -> ProcessResult<BridgePreviewRecord> {",
        ),
        ("bridge_preview.rs", "pub struct ClaimStepPreviewTask<'a> {"),
        ("bridge_preview.rs", "pub fn new(store: &'a LocalStore) -> Self {"),
        ("bridge_preview.rs", "pub fn claim("),
    ]
    .into_iter()
    .map(|(file, text)| (file.to_string(), text.to_string()))
    .collect();
    let mut expected = expected;
    expected.sort();

    assert_eq!(
        public_declarations(&source_root, &files),
        expected,
        "only the frozen task-machine contract may be public"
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
