//! Dependency-free allowlist test for this crate's frozen public surface.

use std::fs;
use std::path::{Path, PathBuf};

/// Every externally visible declaration this crate may contain in `src/`.
///
/// The outward contract is only the terminal task state machines, the
/// task/session/handle types, their declared methods and the public terminal
/// input/answer fields. Every internal module, helper function, constant and
/// constructor must stay private or crate-visible.
const ALLOWED_PUBLIC_DECLARATIONS: &[&str] = &[
    // Crate root re-exports and the declared output-write task handle.
    "pub mod task;",
    "pub use bridge_input::{",
    "pub use bridge_output::{BridgeReportProjectionTask, bridge_report_exit_code};",
    "pub use input::{",
    "pub use position_input::{",
    "pub use position_output::{PositionReportProjectionTask, position_report_exit_code};",
    "pub use render::{OutputProjectionTask, WritePreviewProjectionTask, WriteReportProjectionTask};",
    "pub use task::{",
    "pub use write::{WritePreviewProjectionTask, WriteReportProjectionTask};",
    "pub struct OutputWriteTask<'a> {",
    "pub fn run(&mut self, rendered: &RenderedOutput) -> OutputWriteOutcome {",
    // Bridge CLI input, endpoint and bridge-output/v1 projection contract.
    "pub enum BridgeParseOutcome {",
    "pub struct ParsedBridgeCommand {",
    "pub struct BridgeSyntaxError {",
    "pub enum BridgeExecutionMode {",
    "pub enum BridgeTransferLookup {",
    "pub enum BridgeCommandInput {",
    "pub struct BridgeReportProjectionTask;",
    "pub fn exit_code(&self) -> u8 {",
    "pub fn exit_code(&self) -> u8 {",
    "pub fn message(&self) -> &'static str {",
    "pub fn command(&self) -> BridgeCommand {",
    "pub fn input(&self) -> &BridgeCommandInput {",
    "pub fn execution(&self) -> BridgeExecutionMode {",
    "pub fn output_mode(&self) -> OutputMode {",
    "pub fn ethereum_rpc_url(&self) -> &str {",
    "pub fn arbitrum_rpc_url(&self) -> &str {",
    "pub fn iris_url(&self) -> &str {",
    "pub fn signer_socket(&self) -> Option<&SignerSocketPath> {",
    "pub fn parse_bridge_argv(",
    "pub fn bridge_help_text() -> &'static str {",
    "pub fn bridge_report_exit_code(report: &BridgeReport) -> u8 {",
    "pub fn run(report: &BridgeReport, mode: OutputMode) -> ProcessResult<RenderedOutput> {",
    // Root command recognition, help and version contract.
    "pub enum RootCommand {",
    "pub enum RootHelpTopic {",
    "pub enum RootParseOutcome {",
    "pub struct ParsedRootCommand {",
    "pub struct RootSyntaxError {",
    "pub fn command(&self) -> RootCommand {",
    "pub fn json(&self) -> bool {",
    "pub fn network(&self) -> Network {",
    "pub fn config_id(&self) -> &str {",
    "pub fn rpc_url(&self) -> Option<&str> {",
    "pub fn portfolio_url(&self) -> Option<&str> {",
    "pub fn metrics_url(&self) -> Option<&str> {",
    "pub fn parse_root_argv(argv: &[String]) -> RootParseOutcome {",
    "pub fn show_help(topic: RootHelpTopic) -> String {",
    "pub fn show_version() -> String {",
    // Position-management CLI input and v2 report projection contract.
    "pub enum PositionParseOutcome {",
    "pub struct ParsedPositionCommand {",
    "pub struct PositionSyntaxError {",
    "pub struct PositionReportProjectionTask;",
    "pub fn exit_code(&self) -> u8 {",
    "pub fn exit_code(&self) -> u8 {",
    "pub fn exit_code(&self) -> u8 {",
    "pub fn message(&self) -> &'static str {",
    "pub fn message(&self) -> &'static str {",
    "pub fn request(&self) -> &PositionRequest {",
    "pub fn rpc_url(&self) -> &str {",
    "pub fn output_mode(&self) -> OutputMode {",
    "pub fn signer_socket(&self) -> Option<&SignerSocketPath> {",
    "pub fn parse_position_argv(argv: &[String], env_rpc_url: Option<&str>) -> PositionParseOutcome {",
    "pub fn position_help_text() -> &'static str {",
    "pub fn position_report_exit_code(report: &PositionReport) -> u8 {",
    "pub fn run(report: &PositionReport, mode: OutputMode) -> ProcessResult<RenderedOutput> {",
    // Declared task state machines.
    "pub address_input_flow {",
    "pub confirmation_input_flow {",
    "pub enum WriteConfirmationAnswer {",
    "pub output_projection_flow {",
    "pub output_write_flow {",
    "pub write_confirmation_input_flow {",
    // Declared outcome/result-class types and their public answer fields.
    "pub struct AddressInputOutcome<T> {",
    "pub struct ConfirmationInputOutcome {",
    "pub struct OutputProjectionOutcome {",
    "pub struct OutputWriteOutcome {",
    "pub terminal: address_input_flow::State,",
    "pub terminal: confirmation_input_flow::State,",
    "pub terminal: output_projection_flow::State,",
    "pub terminal: output_write_flow::State,",
    "pub terminal: write_confirmation_input_flow::State,",
    "pub result: ProcessResult<T>,",
    "pub result: ProcessResult<WriteConfirmationAnswer>,",
    "pub result: ProcessResult<uniclaviger_data::contracts::ConfirmationOutcome>,",
    "pub result: ProcessResult<RenderedOutput>,",
    "pub result: ProcessResult<()>,",
    // Declared task handles and terminal I/O port.
    "pub trait TerminalIo {",
    "pub struct StdioTerminal;",
    "pub struct WriteConfirmationInputOutcome {",
    "pub struct WriteConfirmationInputTask<'a> {",
    "pub struct WritePreviewProjectionTask;",
    "pub struct WriteReportProjectionTask;",
    "pub struct AddressInputTask<'a> {",
    "pub fn new(io: &'a mut dyn TerminalIo) -> Self {",
    "pub fn new(io: &'a mut dyn TerminalIo) -> Self {",
    "pub fn new(io: &'a mut dyn TerminalIo) -> Self {",
    "pub fn new(io: &'a mut dyn TerminalIo) -> Self {",
    "pub fn run(&mut self, preview: &Preview, mode: OutputMode) -> WriteConfirmationInputOutcome {",
    "pub fn run(&mut self) -> AddressInputOutcome<AddressCandidate> {",
    "pub struct ConfirmationInputTask<'a> {",
    "pub fn run(&mut self, confirmation: &RebindConfirmation) -> ConfirmationInputOutcome {",
    "pub struct OutputProjectionTask;",
    "pub fn run(preview: &Preview, mode: OutputMode) -> ProcessResult<RenderedOutput> {",
    "pub fn run(report: &WriteReport, mode: OutputMode) -> ProcessResult<RenderedOutput> {",
    "pub fn run(request: OutputRequest) -> OutputProjectionOutcome {",
];

/// The only crate-visible helpers allowed: task-machine transition stepping
/// and internal outcome constructors, all confined to the `task` module.
const ALLOWED_CRATE_VISIBLE_DECLARATIONS: &[&str] = &[
    "pub(crate) fn new(",
    "pub(crate) fn new(",
    "pub(crate) fn new(terminal: address_input_flow::State, result: ProcessResult<T>) -> Self {",
    "pub(crate) fn new(terminal: output_write_flow::State, result: ProcessResult<()>) -> Self {",
    "pub(crate) fn new_write(",
    "pub(crate) fn advance_confirmation(",
    "pub(crate) fn advance_address(",
    "pub(crate) fn advance_projection(",
    "pub(crate) fn advance_write(",
    "pub(crate) fn advance_write_confirmation(",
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

fn declarations(files: &[PathBuf], prefix: &str) -> Vec<String> {
    let mut actual = Vec::new();
    for path in files {
        let text = fs::read_to_string(path).unwrap_or_else(|error| {
            panic!("read {}: {error}", path.display());
        });
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                continue;
            }
            if trimmed.starts_with(prefix) {
                actual.push(trimmed.to_string());
            }
        }
    }
    actual.sort();
    actual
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
        files.len() >= 6,
        "source scan must cover every module file, found {files:?}"
    );

    let actual = declarations(&files, "pub ");
    let mut expected: Vec<String> = ALLOWED_PUBLIC_DECLARATIONS
        .iter()
        .map(|declaration| declaration.to_string())
        .collect();
    expected.sort();
    assert_eq!(
        actual, expected,
        "public declarations must exactly match the frozen allowlist"
    );

    let actual_crate_visible = declarations(&files, "pub(");
    let mut expected_crate_visible: Vec<String> = ALLOWED_CRATE_VISIBLE_DECLARATIONS
        .iter()
        .map(|declaration| declaration.to_string())
        .collect();
    expected_crate_visible.sort();
    assert_eq!(
        actual_crate_visible, expected_crate_visible,
        "crate-visible declarations must stay confined to task-machine helpers"
    );
    for path in &files {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        let text = fs::read_to_string(path).unwrap();
        if text.contains("pub(") {
            assert_eq!(
                name,
                "task.rs",
                "{} must not keep crate-visible helpers",
                path.display()
            );
        }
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
