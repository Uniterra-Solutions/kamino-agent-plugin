//! Dependency-free allowlist test for this crate's frozen public surface.

use std::fs;
use std::path::Path;

#[test]
fn public_surface_and_layer_dependencies_are_allowlisted() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lib = fs::read_to_string(root.join("src/lib.rs")).expect("read lib.rs");
    let public_modules: Vec<&str> = lib
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("pub mod "))
        .collect();
    assert_eq!(public_modules, vec!["pub mod binding_task;"]);

    let cargo = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    let allowed = [
        "kamino-agent-component-task-contract",
        "kamino-agent-data",
        "kamino-agent-kernel",
    ];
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
