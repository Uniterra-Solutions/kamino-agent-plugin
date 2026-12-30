//! Dependency-free allowlist test for this crate's frozen public surface.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Every plain `pub` declaration allowed in this crate. `pub(crate)` and
/// private items stay internal and are deliberately absent.
const ALLOWED_PUBLIC_ITEMS: &[&str] = &[
    // Crate root: only the task machine module and its declared re-exports.
    "pub mod binding_task;",
    "pub use address::{",
    "pub use binding_task::{",
    // Task machine declarations live in private modules and are re-exported
    // only as the declared task machines.
    "pub use crate::binding::bind_flow;",
    "pub use crate::binding::binding_flow;",
    "pub use crate::binding::resolve_wallet_flow;",
    "pub use crate::binding::unbind_flow;",
    "pub use crate::binding::view_flow;",
    "pub bind_flow {",
    "pub binding_flow {",
    "pub resolve_wallet_flow {",
    "pub unbind_flow {",
    "pub view_flow {",
    "pub validate_address_flow {",
    // ValidateAddress task machine inputs, refusals and typed outcomes.
    "pub enum ValidateAddressInput {",
    "pub enum ValidateAddressRefusal {",
    "pub enum ValidateAddressOutcome {",
    "pub struct ValidateAddressSession {",
    "pub fn advance(&mut self, input: ValidateAddressInput) -> ValidateAddressOutcome {",
    // View task machine inputs, outcomes, displayable report facts and session.
    "pub struct ViewBindingStart {",
    "pub enum ViewBindingInput {",
    "pub enum ViewBindingOutcome {",
    "pub struct ViewBindingSession {",
    "pub fn advance(&mut self, input: ViewBindingInput) -> ViewBindingOutcome {",
    // Unbind task machine inputs, outcomes, report facts and session.
    "pub struct UnbindBindingStart {",
    "pub enum UnbindBindingInput {",
    "pub enum UnbindBindingOutcome {",
    "pub struct UnbindBindingSession {",
    "pub fn advance(&mut self, input: UnbindBindingInput) -> UnbindBindingOutcome {",
    // ResolveWallet task machine inputs, outcomes and session.
    "pub struct ResolveWalletStart {",
    "pub explicit_wallet: Option<WalletAddress>,",
    "pub enum ResolveWalletInput {",
    "pub enum ResolveWalletOutcome {",
    "pub struct ResolveWalletSession {",
    "pub fn advance(&mut self, input: ResolveWalletInput) -> ResolveWalletOutcome {",
    // Declared Bind task inputs, answers, reports and host-facing session.
    "pub struct BindingTaskStart {",
    "pub scope: Scope,",
    "pub observed_at: Timestamp,",
    "pub page_version: PageVersion,",
    "pub enum BindingTaskInput {",
    "pub struct BindingTaskReport {",
    "pub report: Report,",
    "pub contract_errors: Vec<SafeError>,",
    "pub store_write: Option<StoreWriteResult>,",
    "pub enum BindingTaskOutcome {",
    "pub struct BindingTaskSession {",
    "pub fn new() -> Self {",
    "pub fn advance(&mut self, input: BindingTaskInput) -> BindingTaskOutcome {",
];

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
    {
        let path = entry.expect("dir entry").path();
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
            .expect("source under crate root")
            .to_string_lossy()
            .replace('\\', "/");
        let text = fs::read_to_string(&path).expect("read rust source");
        for (index, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            // Only plain `pub` is part of the outward surface; `pub(crate)`
            // and private declarations remain crate-internal.
            if trimmed.starts_with("pub ") {
                found.push((relative.clone(), index + 1, trimmed.to_string()));
            }
        }
    }
    found
}

#[test]
fn public_surface_and_layer_dependencies_are_allowlisted() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let allowed: BTreeSet<&str> = ALLOWED_PUBLIC_ITEMS.iter().copied().collect();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for (path, line, text) in public_lines(root) {
        assert!(
            allowed.contains(text.as_str()),
            "unexpected public item at {path}:{line}: {text}"
        );
        *counts.entry(text).or_insert(0) += 1;
    }
    for item in &allowed {
        let expected = match *item {
            "pub fn new() -> Self {" => 5,
            "pub scope: Scope," => 4,
            "pub observed_at: Timestamp," | "pub page_version: PageVersion," => 3,
            _ => 1,
        };
        assert_eq!(
            counts.get(*item).copied().unwrap_or(0),
            expected,
            "frozen public item missing or duplicated: {item}"
        );
    }

    // The crate root re-exports exactly the frozen task machine and task
    // session/handle/answer types.
    let lib = fs::read_to_string(root.join("src/lib.rs")).expect("read lib.rs");
    assert_eq!(
        lib.lines()
            .map(str::trim)
            .filter(|line| line.starts_with("pub mod "))
            .collect::<Vec<_>>(),
        vec!["pub mod binding_task;"]
    );
    let address_exports = lib
        .split_once("pub use address::{")
        .expect("crate root re-exports address task machine")
        .1
        .split_once("};")
        .expect("closed address re-export block")
        .0;
    let mut address_names: Vec<&str> = address_exports
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .collect();
    address_names.sort_unstable();
    assert_eq!(
        address_names,
        vec![
            "ValidateAddressInput",
            "ValidateAddressOutcome",
            "ValidateAddressRefusal",
            "ValidateAddressSession",
            "validate_address_flow",
        ]
    );
    let export_block = lib
        .split_once("pub use binding_task::{")
        .expect("crate root re-exports binding_task")
        .1
        .split_once("};")
        .expect("closed binding_task re-export block")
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
            "BindingTaskInput",
            "BindingTaskOutcome",
            "BindingTaskReport",
            "BindingTaskSession",
            "BindingTaskStart",
            "ResolveWalletInput",
            "ResolveWalletOutcome",
            "ResolveWalletSession",
            "ResolveWalletStart",
            "UnbindBindingInput",
            "UnbindBindingOutcome",
            "UnbindBindingSession",
            "UnbindBindingStart",
            "ViewBindingInput",
            "ViewBindingOutcome",
            "ViewBindingSession",
            "ViewBindingStart",
            "bind_flow",
            "binding_flow",
            "resolve_wallet_flow",
            "unbind_flow",
            "view_flow",
        ]
    );

    let cargo = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    let allowed_dependencies = ["uniclaviger-data", "uniclaviger-kernel"];
    for line in cargo.lines().map(str::trim) {
        if !line.starts_with("uniclaviger-") {
            continue;
        }
        assert!(
            allowed_dependencies
                .iter()
                .any(|allowed| line.starts_with(&format!("{allowed}.workspace"))),
            "forbidden dependency edge: {line}"
        );
    }
}
