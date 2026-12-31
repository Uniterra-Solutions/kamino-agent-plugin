//! Dependency-free allowlist test for this crate's frozen public surface.

use std::fs;
use std::path::{Path, PathBuf};

fn collect_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
    {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            collect_sources(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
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
    assert_eq!(public_modules, vec!["pub mod position_task;"]);

    // Every public item in src must be one of the frozen task/session items.
    let mut files = Vec::new();
    collect_sources(&root.join("src"), &mut files);
    files.sort();
    let mut public_lines = Vec::new();
    for path in &files {
        let relative = path
            .strip_prefix(root.join("src"))
            .expect("source under src")
            .to_string_lossy()
            .replace('\\', "/");
        let text = fs::read_to_string(path).expect("read source");
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("pub ")
                || trimmed.starts_with("pub enum ")
                || trimmed.starts_with("pub struct ")
            {
                public_lines.push(format!("{relative}: {trimmed}"));
            }
        }
    }
    public_lines.sort();
    for required in [
        "lib.rs: pub mod position_task;",
        "position_task.rs: pub use crate::position_policy::{",
        "position_task.rs: pub use crate::position_execution::{PositionExecutionAuthority, position_execution_flow};",
        "position_task.rs: pub position_confirmation_flow {",
        "position_policy.rs: pub assess_plan_flow {",
        "position_policy.rs: pub struct AssessPlanSession {",
        "position_policy.rs: pub struct AssessPlanFacts {",
        "position_execution.rs: pub position_execution_flow {",
        "position_task.rs: pub enum PositionTaskRequirement {",
        "position_task.rs: pub enum PositionTaskStep {",
        "position_task.rs: pub struct PositionPreview {",
        "position_task.rs: pub struct PositionTask {",
        "position_task.rs: pub fn plan_planned(",
        "position_task.rs: pub fn plan_usage(&self) -> Option<PositionPlanUsage> {",
        "position_execution.rs: pub enum PositionExecutionAuthority {",
        "position_task.rs: pub fn claim_result(",
        "position_task.rs: pub fn check_limits(",
        "position_task.rs: pub fn validate_measured_limits(", 
    ] {
        assert!(
            public_lines.iter().any(|line| line
                .ends_with(required.strip_prefix("write_task.rs: ").unwrap_or(required))
                || line.contains(required)),
            "missing frozen public declaration {required}"
        );
    }
    // Internal modules and helpers are never public.
    let forbidden = [
        "pub mod digest;",
        "pub mod intent;",
        "pub mod execute;",
        "pub mod write_task;",
        "pub use write_task::",
        "pub use crate::intent::write_intent_flow;",
        "pub use crate::execute::write_execution_flow;",
        "pub write_execution_flow {",
        "pub enum ExecutionEvent",
        "pub struct ExecutionOutcome",
        "pub struct ExecutionTask",
        "pub historical_write_intent_flow {",
        "pub enum ConfirmationEvent",
        "pub struct ConfirmationTask",
        "pub enum WriteConfirmation",
        "pub struct WriteConfirmation",
        "pub mod position_digest;",
        "pub mod position_policy;",
        "pub mod position_execution;",
        "pub fn compute_confirmation_digest",
        "pub fn validate_intent",
        "pub fn validate_quote",
        "pub fn preview_warnings",
        "pub fn instruction_summary",
        "pub fn digest_from_payload",
        "pub fn validate_plan(",
        "pub fn valid_execution_self_transition",
        "pub fn plan_ready(",
        "pub fn plan_result(",
        "pub fn plan_planned_result(",
        "pub position_policy_flow {",
        "pub enum PositionPolicyDecision",
        "pub enum PositionPolicyEvent",
        "pub enum PositionPolicyOutcome",
        "pub struct PositionPolicySession",
        "pub fn claim(",
        "locally_verified",
        "identity_checked",
    ];
    for file in &files {
        let text = fs::read_to_string(file).expect("read source");
        for token in forbidden {
            assert!(
                !text.contains(token),
                "{} leaks internal declaration {token}",
                file.display()
            );
        }
    }

    // The deleted v1 confirmation and execution paths stay non-public and
    // test-only as private historical input machines/rules.
    let lib_source = fs::read_to_string(root.join("src/lib.rs")).expect("read lib.rs");
    let write_task_source =
        fs::read_to_string(root.join("src/write_task.rs")).expect("read write_task.rs");
    let execute_source =
        fs::read_to_string(root.join("src/execute.rs")).expect("read execute.rs");
    let intent_source =
        fs::read_to_string(root.join("src/intent.rs")).expect("read intent.rs");
    assert!(lib_source.contains("#[cfg(test)]\nmod write_task;"));
    assert!(lib_source.contains("#[cfg(test)]\nmod execute;"));
    assert!(!lib_source.contains("pub mod write_task"));
    assert!(!lib_source.contains("pub use write_task"));
    assert!(write_task_source.contains("#[cfg(test)]\npub(crate) mod historical {"));
    assert!(write_task_source.contains("pub(crate) enum HistoricalConfirmationEvent"));
    assert!(write_task_source.contains("pub(crate) struct HistoricalConfirmationInput"));
    assert!(write_task_source.contains("pub(crate) enum HistoricalExecutionEvent"));
    assert!(write_task_source.contains("pub(crate) struct HistoricalExecutionInput"));
    assert!(!write_task_source.contains("pub use crate::execute::"));
    assert!(!write_task_source.contains("pub use crate::intent::"));
    assert!(!write_task_source.contains("pub struct ExecutionTask"));
    assert!(!write_task_source.contains("pub enum ExecutionEvent"));
    assert!(execute_source.contains("pub(crate) historical_write_execution_flow {"));
    assert!(!execute_source.contains("pub write_execution_flow {"));
    assert!(intent_source.contains("pub(crate) historical_write_intent_flow {"));
    assert!(!intent_source.contains("pub write_intent_flow {"));

    // The execution-authorization window judgement (fixed 300000 ms TTL,
    // now >= expiresAt expired, now < issuedAt clock regression) lives only in
    // position_digest's private PositionConfirmationWindow and is consumed by
    // the position task; policy and task carry no duplicate TTL or clock
    // comparison.
    let digest_source =
        fs::read_to_string(root.join("src/position_digest.rs")).expect("read position_digest.rs");
    let policy_source =
        fs::read_to_string(root.join("src/position_policy.rs")).expect("read position_policy.rs");
    let task_source =
        fs::read_to_string(root.join("src/position_task.rs")).expect("read position_task.rs");
    assert_eq!(digest_source.matches("PREVIEW_TTL_MILLIS").count(), 1);
    assert_eq!(digest_source.matches("now.as_millis()").count(), 2);
    assert!(digest_source.contains("struct PositionConfirmationWindow"));
    assert!(digest_source.contains("fn state_at("));
    for (label, source) in [
        ("position_policy.rs", policy_source.as_str()),
        ("position_task.rs", task_source.as_str()),
    ] {
        assert!(
            !source.contains("PREVIEW_TTL_MILLIS"),
            "{label} must not duplicate the fixed confirmation TTL"
        );
        assert!(
            !source.contains("preview_ttl_millis"),
            "{label} must not duplicate the fixed confirmation TTL policy check"
        );
        assert!(
            !source.contains("now.as_millis()"),
            "{label} must not duplicate the confirmation window clock comparison"
        );
    }
    assert!(task_source.contains("PositionConfirmationWindow::validate("));
    assert!(task_source.contains("PositionConfirmationWindow::expiry_for("));
    assert!(!task_source.contains("resend_attempts"));
    assert!(!task_source.contains("MAX_SAME_BYTES_RESENDS"));
    assert!(!task_source.contains("ResendFrozenTransaction"));
    assert!(!task_source.contains("pub fn resend_same_bytes("));
    assert!(!task_source.contains("pre_sign_rebuilds"));
    assert!(!task_source.contains("MAX_PRE_SIGN_REBUILDS"));
    assert!(task_source.contains("blockhash_changed_before_sign("));
    assert!(task_source.contains("rebuild_authorized: bool,"));

    // Execution admission, one-time claim, post-sign irreversibility and
    // replan refusal are answered by the position execution task machine; no
    // separate request-policy machine or external claim/verification answer
    // remains.
    let execution_source = fs::read_to_string(root.join("src/position_execution.rs"))
        .expect("read position_execution.rs");
    assert!(execution_source.contains("AdmissionDenied => Refused"));
    assert!(execution_source.contains("IdentityVerified => IdentityVerified"));
    assert!(execution_source.contains("ClaimAcquired => Claimed"));
    assert!(task_source.contains("Event::AdmissionDenied"));
    assert!(task_source.contains("Event::IdentityVerified"));
    assert!(task_source.contains("claim_result("));
    assert!(task_source.contains("signature_verified(\n        &mut self,\n        signature: SignatureBytes,\n        signer_public_key: SignerPublicKey,\n    )"));

    // Component depends only on kernel, data, task-contract and non-layer
    // support crates (sha2); no plugin, host or sibling component impl crate.
    let cargo = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    let allowed = [
        "uniclaviger-component-task-contract",
        "uniclaviger-data",
        "uniclaviger-kernel",
    ];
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
    let mut all_sources = Vec::new();
    collect_sources(&root.join("src"), &mut all_sources);
    for path in all_sources {
        let text = fs::read_to_string(&path).expect("read source");
        for token in [
            "uniclaviger_klend",
            "uniclaviger_metrics",
            "uniclaviger_portfolio",
            "uniclaviger_scope",
            "uniclaviger_rpc",
            "uniclaviger_solana_tx",
            "uniclaviger_tx_submit",
            "uniclaviger_signer_client",
            "uniclaviger_openssl_signer",
            "uniclaviger_store",
            "uniclaviger_terminal",
            "uniclaviger_host",
            "LocalStore",
            "StdioTerminal",
            "std::time",
            "std::fs",
            "std::net",
            "std::process",
            "std::env",
            "SystemTime",
            "UnixStream",
            "TcpStream",
        ] {
            assert!(
                !text.contains(token),
                "{} names forbidden layer token {token}",
                path.display()
            );
        }
    }
}
