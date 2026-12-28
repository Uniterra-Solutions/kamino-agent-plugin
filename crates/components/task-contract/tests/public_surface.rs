//! Dependency-free allowlist test for this crate's frozen public surface.

use std::fs;
use std::path::{Path, PathBuf};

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

fn public_declarations(source: &str) -> Vec<String> {
    source
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("pub "))
        .map(str::to_string)
        .collect()
}

#[test]
fn public_surface_and_layer_dependencies_are_allowlisted() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lib = fs::read_to_string(root.join("src/lib.rs")).expect("read lib.rs");
    let public_modules: Vec<&str> = lib
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("pub mod "))
        .collect();
    assert_eq!(public_modules, vec!["pub mod contracts;"]);

    // Only the two declaration files exist in the component source tree.
    let mut source_files = Vec::new();
    collect_rs(&root.join("src"), &mut source_files);
    source_files.sort();
    let relative: Vec<String> = source_files
        .iter()
        .map(|path| {
            path.strip_prefix(root.join("src"))
                .expect("source under src")
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    assert_eq!(relative, vec!["contracts.rs", "lib.rs"]);

    // Every public path and signature of the shared declaration crate is
    // enumerated here; new task declarations must be added deliberately.
    let contracts = fs::read_to_string(root.join("src/contracts.rs")).expect("read contracts.rs");
    let expected: Vec<&str> = vec![
        "pub enum WriteAuthority {",
        "pub enum TaskKind {",
        "pub struct TaskDescriptor {",
        "pub kind: TaskKind,",
        "pub input_type: &'static str,",
        "pub output_type: &'static str,",
        "pub authority: WriteAuthority,",
        "pub trait TaskContract {",
        "pub struct ValidateAddressTask;",
        "pub struct ReadBindingTask;",
        "pub struct ConfirmRebindTask;",
        "pub struct StoreBindingTask;",
        "pub struct CreateQueryTargetTask;",
        "pub struct CollectPortfolioTask;",
        "pub struct CollectKlendTask;",
        "pub struct CollectMetricsTask;",
        "pub struct ReconcilePositionsTask;",
        "pub struct SealReportTask;",
        "pub struct ProjectOutputTask;",
        "pub struct ValidateWriteIntentTask;",
        "pub struct ConfirmWriteIntentTask;",
        "pub struct DiscoverKlendObligationsTask;",
        "pub struct ReadObligationTargetTask;",
        "pub struct PlanKlendObligationInitTask;",
        "pub struct PlanKlendDepositCollateralTask;",
        "pub struct PlanKlendWithdrawCollateralTask;",
        "pub struct CompileTransactionTask;",
        "pub struct SimulateTransactionTask;",
        "pub struct SignMessageTask;",
        "pub struct SubmitTransactionTask;",
        "pub struct CheckSignatureStatusTask;",
        "pub struct ProjectWriteOutputTask;",
        "pub struct ReadPositionSnapshotTask;",
        "pub struct ReadPositionBatchTask;",
        "pub struct DescribePositionOraclesTask;",
        "pub struct DecodeScopePricesTask;",
        "pub struct PositionPlannerTask;",
        "pub struct CompilePositionPlanTask;",
        "pub struct SimulatePositionTransactionTask;",
        "pub struct QuotePositionFeeTask;",
        "pub struct QuotePositionRentTask;",
        "pub struct ReadPositionBlockHeightTask;",
        "pub struct PreviewStoreTask;",
        "pub struct ConfirmPositionIntentTask;",
        "pub struct PrepareSignRequestTask;",
        "pub struct CheckPositionSignatureStatusTask;",
        "pub struct ProjectPositionOutputTask;",
        "pub struct BridgePrecheckQuoteTask;",
        "pub struct BridgeApproveTask;",
        "pub struct BridgeBurnTask;",
        "pub struct BridgeAttestStatusTask;",
        "pub struct BridgeResumeTask;",
        "pub struct BridgeReceiveTask;",
        "pub struct BridgeSignerCapabilityTask;",
        "pub struct BridgeEventAccountCapabilityTask;",
        "pub struct BridgeSubmitTask;",
        "pub struct BridgeRecordTask;",
        "pub struct BridgePreviewTask;",
        "pub struct TaskSignature<I, O>(PhantomData<fn(I) -> O>);",
        "pub const fn new() -> Self {",
    ];
    assert_eq!(
        public_declarations(&contracts),
        expected,
        "only frozen task declarations may be public in contracts.rs"
    );

    // Legacy negative examples remain in the crate root docs.
    for compile_fail in [
        "use uniclaviger_component_task_contract::results::issue_from_safe_error;",
        "use uniclaviger_component_task_contract::values::exact_decimal_is_zero;",
    ] {
        assert!(
            lib.contains(compile_fail),
            "legacy negative example missing: {compile_fail}"
        );
    }
    assert!(lib.contains("```compile_fail"));

    // The declaration crate carries no implementation helpers, I/O or
    // scheduling state.
    for forbidden in [
        "std::fs",
        "std::net",
        "std::process",
        "std::time",
        "SystemTime",
        "Instant",
        "UnixStream",
        "TcpStream",
        "ureq",
        "reqwest",
        "openssl",
        "machine!",
        "fn issue_from_safe_error",
        "fn process_result_error",
        "fn process_result_class",
        "fn process_result_is_completed",
        "fn exact_decimal_is_zero",
        "fn exact_decimal_is_negative",
        "fn slot_range_matches",
        "fn compute_position_digest",
        "fn validate_position_intent",
        "fn plan_position",
        "fn simulate_position",
        "fn render_position",
    ] {
        assert!(
            !contracts.contains(forbidden),
            "contracts.rs must not contain implementation/I/O token {forbidden:?}"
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
    for forbidden in [
        "uniclaviger-klend",
        "uniclaviger-host",
        "ureq",
        "reqwest",
        "openssl",
    ] {
        assert!(
            !cargo.contains(forbidden),
            "task-contract manifest must not name {forbidden}"
        );
    }
}
