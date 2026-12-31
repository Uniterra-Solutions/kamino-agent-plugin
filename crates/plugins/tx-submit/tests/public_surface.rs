//! Dependency, source-boundary and offline fixture checks for tx-submit.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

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
        if line.starts_with("uniclaviger-") {
            let allowed = [
                "uniclaviger-data",
                "uniclaviger-kernel",
                "uniclaviger-component-task-contract",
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
        "uniclaviger-klend",
        "uniclaviger-solana-tx",
        "uniclaviger-host",
    ] {
        assert!(
            !cargo.contains(forbidden),
            "tx-submit must not depend on {forbidden}"
        );
    }
}

#[test]
fn private_module_holds_no_public_declarations_and_no_sleep_or_retry_loop() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let rpc = fs::read_to_string(root.join("rpc.rs")).expect("read rpc.rs");
    for line in rpc.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") || trimmed.starts_with('*') {
            continue;
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        assert!(
            !tokens.contains(&"pub"),
            "rpc.rs must not expose raw pub declarations: {trimmed}"
        );
    }
    for file in ["lib.rs", "task.rs", "rpc.rs", "position.rs"] {
        let source = fs::read_to_string(root.join(file)).expect("read source");
        for forbidden in [
            "thread::sleep",
            "std::thread",
            "retry_loop",
            "@retry",
            "backoff(",
        ] {
            assert!(
                !source.contains(forbidden),
                "{file} must not contain sleep/retry scheduling: {forbidden}"
            );
        }
    }
    let position = fs::read_to_string(root.join("position.rs")).expect("read position.rs");
    for raw_helper in [
        "pub(crate) fn unsigned_transaction_bytes",
        "pub(crate) fn simulate_params",
        "pub(crate) fn parse_simulation",
    ] {
        assert!(
            !position.contains(raw_helper),
            "position.rs must not expose raw wire helpers: {raw_helper}"
        );
    }
    let lib = fs::read_to_string(root.join("lib.rs")).expect("read lib.rs");
    assert!(
        !lib.contains("pub mod position"),
        "position module must stay private; only declared boundary items are re-exported"
    );
    assert!(
        !lib.contains("fn get_latest_blockhash("),
        "ReadBlockhash is the sole blockhash entry; remove TxSubmitTask default context delegation"
    );
    for removed in [
        "fn simulate_transaction(",
        "fn simulate_transaction_detailed(",
    ] {
        assert!(
            !lib.contains(removed),
            "Simulate is the sole simulation entry; remove TxSubmitTask duplicate: {removed}"
        );
    }
    for removed in [
        "fn get_fee_for_message(",
        "fn get_minimum_balance_for_rent_exemption(",
    ] {
        assert!(
            !lib.contains(removed),
            "QuoteFee/QuoteRent are the sole fee/rent entries; remove TxSubmitTask duplicate: {removed}"
        );
    }
    for removed in [
        "fn get_latest_blockhash(",
        "fn get_latest_blockhash_at(",
        "fn get_minimum_balance_for_rent_exemption(",
        "fn quote_position_fee(",
        "fn quote_position_fee_at(",
        "fn quote_position_rent(",
        "fn simulate_position_transaction(",
        "fn simulate_position_transaction_at(",
        "fn simulate_position_transaction_with_context(",
    ] {
        assert!(
            !position.contains(removed),
            "PositionRpcTask must not keep a duplicate quote/blockhash entry: {removed}"
        );
    }
    for required in [
        "MAX_NETWORK_FEE_LAMPORTS",
        "MAX_RENT_LAMPORTS",
        "fn position(",
        "fn send_frozen_transaction(",
    ] {
        assert!(
            position.contains(required),
            "position.rs must keep the original fee/rent limit usage and single-shot frozen send adapter: {required}"
        );
    }
    for removed in [
        "MAX_RESENDS",
        "FrozenSubmission",
        "resends",
        "fn resend_frozen_transaction(",
        "fn check_position_signature_status(",
        "fn classify_position_status(",
    ] {
        assert!(
            !position.contains(removed),
            "position.rs must delegate resend budget and delivery classification to Host PositionDelivery: {removed}"
        );
    }
    let task = fs::read_to_string(root.join("task.rs")).expect("read task.rs");
    assert!(
        task.contains("pub fn bridge_diagnostics(&self) -> Option<BridgeSimulationDiagnostics>"),
        "task.rs must own the bounded Solana bridge diagnostics projection"
    );
    assert!(
        task.contains("fn classify_simulation_diagnostic("),
        "task.rs must own the Solana simulation diagnostic classification"
    );
    assert!(
        task.contains("fn sanitize_diagnostic_text("),
        "task.rs must own bounded diagnostic text sanitization"
    );
    for required in [
        "pub read_blockhash_flow",
        "pub struct ReadBlockhashTask",
        "pub struct ReadBlockhashRequest",
        "pub struct ReadBlockhashOutcome",
        "pub quote_fee_flow",
        "pub struct QuoteFeeTask",
        "pub struct QuoteFeeRequest",
        "pub struct QuoteFeeOutcome",
        "pub quote_rent_flow",
        "pub struct QuoteRentTask",
        "pub struct QuoteRentRequest",
        "pub struct QuoteRentOutcome",
        "pub simulate_flow",
        "pub struct SimulateTask",
        "pub struct SimulateRequest",
        "pub struct SimulateOutcome",
    ] {
        assert!(
            task.contains(required),
            "task.rs must declare the closed operation boundary: {required}"
        );
    }
    assert!(
        !rpc.contains("latest_blockhash_params_with_floor"),
        "rpc.rs must not keep the duplicate default-context blockhash builder"
    );
    for removed in [
        "fee_for_message_params_with_floor",
        "fn parse_rent_exemption(",
        "call_simulation",
        "fn parse_simulation(",
        "fn parse_simulation_detailed(",
        "fn parse_simulation_detailed_with_closed(",
        "fn simulate_params(",
    ] {
        assert!(
            !rpc.contains(removed),
            "rpc.rs must not keep the duplicate fee/rent helper: {removed}"
        );
    }
    let mut files = Vec::new();
    rust_sources(&root, &mut files);
    assert!(files.iter().any(|file| file.ends_with("src/lib.rs")));
}

#[test]
fn rpc_fixtures_are_synthetic_offline_and_hold_no_secret_material() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/rpc");
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(root.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["secretMaterial"], false);
    let doc: Value =
        serde_json::from_str(&fs::read_to_string(root.join("scripted-responses.json")).unwrap())
            .unwrap();
    let rendered = serde_json::to_string(&doc["responses"])
        .unwrap()
        .to_ascii_lowercase();
    for forbidden in [
        "passphrase",
        "private key",
        "private_key",
        "begin encrypted private key",
        "begin private key",
        "seed phrase",
        "authorization:",
        "bearer ",
    ] {
        assert!(
            !rendered.contains(forbidden),
            "rpc fixture must not contain secret/auth material marker {forbidden}"
        );
    }
    for (name, entry) in doc["responses"].as_object().unwrap() {
        if let Some(status) = entry["status"].as_u64() {
            let body = entry["body"].clone();
            if (200..300).contains(&status) && name != "malformed_json" {
                assert!(
                    body.is_object(),
                    "successful scripted response {name} must carry a JSON object body"
                );
            }
        } else {
            assert!(
                entry["transportError"].is_string(),
                "scripted response {name} must declare status or transportError"
            );
        }
    }
    let classification: Value =
        serde_json::from_str(&fs::read_to_string(root.join("classification.json")).unwrap())
            .unwrap();
    assert!(!classification["cases"].as_array().unwrap().is_empty());
}
