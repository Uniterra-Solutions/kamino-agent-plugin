//! Rejection and reconciliation contract checks across the five layers.
//!
//! These tests read the crate sources directly so a forbidden dependency edge,
//! hand-written boundary impl, clock inlet in a lower layer, plugin name in a
//! component or scheduling state in a Host machine fails the build.

use std::fs;
use std::path::{Path, PathBuf};

use uniclaviger_host::host::machine::{
    host_command_flow, host_lifecycle_flow, host_output_flow, host_query_flow,
};
use uniclaviger_kernel::validate_machine;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("host layer directory")
        .parent()
        .expect("crates directory")
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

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

fn sources(relative: &str) -> Vec<(PathBuf, String)> {
    let root = workspace_root().join(relative);
    let mut files = Vec::new();
    collect_rs(&root, &mut files);
    files.sort();
    files
        .into_iter()
        .map(|path| {
            let text = fs::read_to_string(&path).expect("read rust source");
            (path, text)
        })
        .collect()
}

fn assert_absent(relative: &str, forbidden: &[&str]) {
    for (path, text) in sources(relative) {
        for token in forbidden {
            assert!(
                !text.contains(token),
                "{} must not contain forbidden token {token:?}",
                path.display()
            );
        }
    }
}

/// Strip line and block comments while preserving code and string literals.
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

#[test]
fn host_has_no_direct_pure_function_dependency_edges() {
    assert_absent(
        "crates/host/cli/src",
        &[
            "uniclaviger_component_wallet_binding::binding::",
            "uniclaviger_component_positions_query::query::",
            "uniclaviger_component_task_contract::results::",
            "uniclaviger_component_wallet_binding::address::",
            "uniclaviger_component_task_contract::values::",
            "uniclaviger_component_position_reconcile::requirements::",
            "uniclaviger_component_position_reconcile::reconcile::reconcile(",
            "uniclaviger_component_position_reconcile::reconcile::reconcile_task",
            "uniclaviger_component_position_reconcile::reconcile::map_field",
            "uniclaviger_component_position_reconcile::reconcile::unit_matches_catalog",
            "uniclaviger_component_position_reconcile::reconcile::validate_field_catalog",
            "uniclaviger_component_position_reconcile::reconcile::session::",
            "ReconcileSession",
            "decide_binding",
            "answer_confirmation",
            "start_query",
            "issue_from_safe_error",
            "validate_public_address",
            "process_result_error",
            "process_result_class",
            "seal_dataset",
            "reconcile_task",
            "binding_is_bound",
            "compute_position_digest",
            "validate_position_intent",
            "validate_position_quote",
            "position_warnings",
            "uniclaviger_component_write_transaction::position_digest",
            "uniclaviger_component_write_transaction::position_policy",
            "uniclaviger_component_write_transaction::position_execution",
            "fn compute_position_digest",
            "fn validate_position_intent",
            "fn validate_position_quote",
            "fn position_warnings",
            "uniclaviger_component_bridge_transfer::digest::",
            "uniclaviger_component_bridge_transfer::policy::",
            "uniclaviger_component_bridge_transfer::status::",
            "canonical_payload(",
            "verify_record_payload(",
            "validate_preview_time(",
            "check_measured_fee(",
            "validate_fee_bound(",
            "validate_quote(",
            "uniclaviger_component_bridge_transfer::validate_",
            "BridgeAttestationSession",
            "BridgePolicySession",
            "BridgePolicyEvent",
            "BridgePolicyOutcome",
            "BridgePolicyDecision",
            "BridgePrecheckRequest",
            "BridgeApprovalDecision",
            "bridge_policy_flow",
            "uniclaviger_cctp::constants::",
            "uniclaviger_cctp::iris::",
            "uniclaviger_cctp::message::",
            "uniclaviger_cctp::quote::",
            "CctpQuoteResultClass",
            "CctpErrorCode::ProtocolFeeUnknown",
            "CctpErrorCode::FastAllowanceInsufficient",
            "uniclaviger_evm::calldata::",
            "uniclaviger_evm::encode::",
            "uniclaviger_evm::profile::",
            "uniclaviger_evm::receipt::",
            "uniclaviger_evm::event::",
            "uniclaviger_evm::endpoint::",
            "uniclaviger_solana_cctp::ata::",
            "uniclaviger_solana_cctp::event::",
            "uniclaviger_solana_cctp::fee::",
            "uniclaviger_solana_cctp::instruction::",
            "uniclaviger_solana_cctp::message::",
            "uniclaviger_solana_cctp::program::",
            "compute_quote(",
            "host_binding_flow",
            "binding_outcome_event",
            "BindingPending",
            "ViewReadBinding",
            "ViewRequested",
            "BindingViewed",
            "BindingTaskRequest::View",
            "BindingTaskRequest::Unbind",
            "BindingIntent::View",
            "BindingIntent",
            "BindingDecision",
            "decide_binding",
            "UnbindReadBinding",
            "UnbindRequested",
            "UnbindBound",
            "UnbindAlreadyUnbound",
            // I20b/I20d removed the legacy v1 write task entries.
            "fn write_execution_flow(",
            "pub struct ExecutionTask",
        ],
    );
    // The only component bridge-transfer task module path Host may import is
    // the public typed ClaimStepPreviewAnswer answer.
    let mut bridge_task_imports = Vec::new();
    for (path, text) in sources("crates/host/cli/src") {
        for line in text.lines() {
            if line.contains("uniclaviger_component_bridge_transfer::task::") {
                bridge_task_imports.push(format!("{}: {}", path.display(), line.trim()));
            }
        }
    }
    assert_eq!(
        bridge_task_imports.len(),
        1,
        "Host may reach only the public ClaimStepPreviewAnswer typed answer: {bridge_task_imports:?}"
    );
    assert!(
        bridge_task_imports[0]
            .ends_with("use uniclaviger_component_bridge_transfer::task::ClaimStepPreviewAnswer;")
    );
    assert!(bridge_task_imports[0].contains("crates/host/cli/src/host/bridge_write.rs"));
    // Host calls only declared tasks: the shared-write descriptor is used once
    // in the store task call path, and no HostTasks method exposes component
    // decision functions directly.
    let host_mod =
        fs::read_to_string(workspace_root().join("crates/host/cli/src/host/mod.rs")).unwrap();
    // I20d withdrew the legacy v1 HostTasks/RealTaskRunner signer/broadcast
    // pass-through entries; v2 position capabilities stay separated.
    let host_tasks_trait = &host_mod[host_mod
        .find("pub trait HostTasks {")
        .expect("HostTasks trait")
        ..host_mod
            .find("/// Terminal status of one Host invocation.")
            .expect("trait end")];
    for forbidden in [
        "fn signer_identity(",
        "fn sign_message(",
        "fn assemble_signed_transaction(",
        "fn submit_transaction(",
        "fn resend_transaction(",
        "fn signature_status(",
    ] {
        assert!(
            !host_tasks_trait.contains(forbidden),
            "HostTasks must not keep legacy v1 pass-through entry {forbidden}"
        );
    }
    for required in [
        "fn binding_task(&mut self, input: BindingTaskInput) -> BindingTaskOutcome;",
        "fn view_binding(&mut self, input: ViewBindingInput) -> ViewBindingOutcome;",
        "fn unbind_binding(&mut self, input: UnbindBindingInput) -> UnbindBindingOutcome;",
        "fn read_binding(&mut self, input: Scope) -> StoreReadOutcome;",
        "fn store_binding(&mut self, input: ConditionalWriteProposal) -> StoreTaskOutcome;",
        "fn position_load_preview(",
        "fn position_claim_preview(",
        "fn position_signer_identity(",
        "fn position_signer_request(",
        "fn position_sign_message(",
        "fn position_assemble_signed(",
        "fn position_record_signature(",
        "fn position_broadcast(",
        "fn position_delivery(",
    ] {
        assert!(
            host_tasks_trait.contains(required),
            "HostTasks must keep separated Host capability {required}"
        );
    }
    let host_tasks_runner =
        fs::read_to_string(workspace_root().join("crates/host/cli/src/host/tasks.rs")).unwrap();
    for forbidden in [
        "fn signer_identity(",
        "fn sign_message(",
        "fn assemble_signed_transaction(",
        "fn submit_transaction(",
        "fn resend_transaction(",
        "fn signature_status(",
        "fn freeze_target(",
    ] {
        assert!(
            !host_tasks_runner.contains(forbidden),
            "RealTaskRunner must not keep empty or forwarding-only entry {forbidden}"
        );
    }
    assert!(!host_mod.contains("StoreBindingTask"));
    assert_eq!(
        host_mod.matches("StoreBindingTask::descriptor()").count(),
        0
    );
    assert_eq!(host_mod.matches("self.tasks.store_binding(").count(), 1);
    assert!(host_mod.contains("self.tasks.store_binding(proposal)"));
    assert!(!host_mod.contains("ConfirmRebindTask::descriptor()"));
    assert_eq!(host_mod.matches("self.tasks.confirm_rebind(").count(), 1);
    assert!(host_mod.contains("self.tasks.confirm_rebind(confirmation.clone())"));
    assert!(!host_mod.contains("parse_confirmation_answer"));
    assert!(!host_mod.contains("read_line"));
    assert!(!host_mod.contains("fn decide_binding"));
    assert!(!host_mod.contains("fn answer_confirmation"));
    assert!(host_mod.contains("fn binding_task("));
    assert!(host_mod.contains("fn view_binding("));
    assert!(host_mod.contains("fn unbind_binding("));
    assert!(host_mod.contains("fn query_task("));

    // No concrete business rule discriminants or method branches in the Host
    // core outside its declared machine tables.
    assert_absent(
        "crates/host/cli/src/host",
        &[
            "Binding::bound",
            "Binding::cleared",
            "Binding::unbound",
            "BindingChange",
            "Completeness::",
            "IssueCode::",
            "WriteConflict",
            "StoreWriteResult::Applied",
            "StoreWriteResult::Conflict",
            "StoreWriteResult::Uncertain",
            "BindingDecision",
            "QueryTerminal::",
            "SourceOrigin::",
            "proposal.scope",
            "known_binding",
            ".wallet()",
            ".source.origin",
        ],
    );
}

#[test]
fn host_machines_have_no_scheduling_state_and_declare_every_cell() {
    let forbidden = [
        "wait", "retry", "backoff", "sleep", "timeout", "timed", "poll", "delay", "deadline",
        "schedule", "interval",
    ];
    let host_machine_source =
        fs::read_to_string(workspace_root().join("crates/host/cli/src/host/machine.rs")).unwrap();
    assert!(
        !host_machine_source.contains("host_binding_flow"),
        "the owner Bind machine is the only binding stage machine"
    );
    let specs = [
        &host_command_flow::SPEC,
        &host_query_flow::SPEC,
        &host_output_flow::SPEC,
        &host_lifecycle_flow::SPEC,
    ];
    for spec in specs {
        assert_eq!(validate_machine(spec), Ok(()), "{} invalid", spec.name);
        assert!(spec.open.is_empty(), "{} uses open states", spec.name);
        for name in spec
            .states
            .iter()
            .chain(spec.events.iter())
            .chain(std::iter::once(&spec.name))
        {
            let lower = name.to_ascii_lowercase();
            for token in forbidden {
                assert!(
                    !lower.contains(token),
                    "host machine {} has scheduling/time name {name}",
                    spec.name
                );
            }
        }
        for state in spec.states {
            if spec.terminal.contains(state) {
                continue;
            }
            for event in spec.events {
                assert!(
                    spec.transitions
                        .iter()
                        .any(|transition| transition.from == *state && transition.event == *event),
                    "{} missing cell ({state}, {event})",
                    spec.name
                );
            }
        }
    }
}

#[test]
fn components_never_name_plugins_and_plugins_never_name_host_or_each_other() {
    let component_crates = [
        "crates/components/wallet-binding",
        "crates/components/positions-query",
        "crates/components/position-reconcile",
        "crates/components/write-transaction",
        "crates/components/bridge-transfer",
    ];
    for crate_dir in component_crates {
        assert_absent(
            &format!("{crate_dir}/src"),
            &[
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
                "uniclaviger_cctp",
                "uniclaviger_evm",
                "uniclaviger_solana_cctp",
                "LocalStore",
                "StdioTerminal",
                "HttpTransport",
                "KlendAccountSource",
                "MetricsSource",
                "TerminalIo",
                "StoreReadTask",
                "StoreWriteTask",
                "OutputProjectionTask",
                "ConfirmationInputTask",
                "PortfolioResultClass",
                "MetricsResultClass",
            ],
        );
        let components_cargo =
            fs::read_to_string(workspace_root().join(crate_dir).join("Cargo.toml")).unwrap();
        for forbidden in [
            "uniclaviger-klend",
            "uniclaviger-metrics",
            "uniclaviger-portfolio",
            "uniclaviger-scope",
            "uniclaviger-rpc",
            "uniclaviger-solana-tx",
            "uniclaviger-tx-submit",
            "uniclaviger-signer-client",
            "uniclaviger-openssl-signer",
            "uniclaviger-store",
            "uniclaviger-terminal",
            "uniclaviger-cctp",
            "uniclaviger-evm",
            "uniclaviger-solana-cctp",
        ] {
            assert!(
                !components_cargo.contains(forbidden),
                "{crate_dir} Cargo.toml names plugin {forbidden}"
            );
        }
    }

    let plugin_names = [
        "klend",
        "metrics",
        "portfolio",
        "store",
        "terminal",
        "rpc",
        "scope",
        "solana-tx",
        "tx-submit",
        "signer-client",
        "openssl-signer",
        "cctp",
        "evm",
        "solana-cctp",
    ];
    for plugin in plugin_names {
        let crate_dir = format!("crates/plugins/{plugin}");
        assert_absent(
            &format!("{crate_dir}/src"),
            &[
                "uniclaviger_host",
                "HostTasks",
                "HostConfig",
                "HostRequest",
                "HostOutcome",
                "HostClock",
            ],
        );
        let plugins_cargo =
            fs::read_to_string(workspace_root().join(&crate_dir).join("Cargo.toml")).unwrap();
        assert!(!plugins_cargo.contains("uniclaviger-host"));
        for (path, text) in sources(&format!("{crate_dir}/src")) {
            for other in plugin_names {
                if other == plugin {
                    continue;
                }
                assert!(
                    !text.contains(&format!("uniclaviger_{other}")),
                    "{} names another plugin uniclaviger_{other}",
                    path.display()
                );
                assert!(
                    !text.contains(&format!("uniclaviger-{other}")),
                    "{} names another plugin uniclaviger-{other}",
                    path.display()
                );
            }
        }
        for other in plugin_names {
            if other == plugin {
                continue;
            }
            assert!(
                !plugins_cargo.contains(&format!("uniclaviger-{other}")),
                "{crate_dir}/Cargo.toml names another plugin uniclaviger-{other}"
            );
        }
    }
}

#[test]
fn final_dependency_direction_and_contract_only_surfaces_hold() {
    let component_impl_crates = [
        "uniclaviger-component-wallet-binding",
        "uniclaviger-component-positions-query",
        "uniclaviger-component-position-reconcile",
        "uniclaviger-component-write-transaction",
        "uniclaviger-component-bridge-transfer",
    ];
    let component_dirs = [
        "crates/components/wallet-binding",
        "crates/components/positions-query",
        "crates/components/position-reconcile",
        "crates/components/write-transaction",
        "crates/components/bridge-transfer",
    ];
    for crate_dir in component_dirs {
        let cargo =
            fs::read_to_string(workspace_root().join(crate_dir).join("Cargo.toml")).unwrap();
        for forbidden in [
            "uniclaviger-klend",
            "uniclaviger-metrics",
            "uniclaviger-portfolio",
            "uniclaviger-scope",
            "uniclaviger-rpc",
            "uniclaviger-solana-tx",
            "uniclaviger-tx-submit",
            "uniclaviger-signer-client",
            "uniclaviger-openssl-signer",
            "uniclaviger-store",
            "uniclaviger-terminal",
            "uniclaviger-cctp",
            "uniclaviger-evm",
            "uniclaviger-solana-cctp",
        ] {
            assert!(
                !cargo.contains(forbidden),
                "{crate_dir} names plugin {forbidden}"
            );
        }
        assert!(
            !cargo.contains("uniclaviger-host"),
            "{crate_dir} names host"
        );
        for line in cargo.lines() {
            let line = line.trim();
            if !line.starts_with("uniclaviger-") {
                continue;
            }
            let allowed =
                line.starts_with("uniclaviger-kernel") || line.starts_with("uniclaviger-data");
            assert!(
                allowed,
                "{crate_dir}/Cargo.toml has forbidden dependency edge {line:?}"
            );
        }
        for (path, text) in sources(&format!("{crate_dir}/src")) {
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
                "uniclaviger_component_wallet_binding",
                "uniclaviger_component_positions_query",
                "uniclaviger_component_position_reconcile",
                "uniclaviger_cctp",
                "uniclaviger_evm",
                "uniclaviger_solana_cctp",
            ] {
                let self_name = crate_dir
                    .strip_prefix("crates/components/")
                    .expect("component crate under crates/components")
                    .replace('-', "_");
                let self_name = format!("uniclaviger_component_{self_name}");
                if token == self_name.as_str() {
                    continue;
                }
                assert!(
                    !text.contains(token),
                    "{} must not import forbidden layered crate token {token:?}",
                    path.display()
                );
            }
        }
    }

    for plugin in [
        "klend",
        "metrics",
        "portfolio",
        "store",
        "terminal",
        "rpc",
        "scope",
        "solana-tx",
        "tx-submit",
        "signer-client",
        "openssl-signer",
        "cctp",
        "evm",
        "solana-cctp",
    ] {
        let crate_dir = format!("crates/plugins/{plugin}");
        let cargo =
            fs::read_to_string(workspace_root().join(&crate_dir).join("Cargo.toml")).unwrap();
        for line in cargo.lines() {
            let line = line.trim();
            if !line.starts_with("uniclaviger-") {
                continue;
            }
            let allowed =
                line.starts_with("uniclaviger-kernel") || line.starts_with("uniclaviger-data");
            assert!(
                allowed,
                "{crate_dir}/Cargo.toml has forbidden dependency edge {line:?}"
            );
        }
        for (path, text) in sources(&format!("{crate_dir}/src")) {
            for component_crate in component_impl_crates {
                let underscore = component_crate.replace('-', "_");
                assert!(
                    !text.contains(&underscore),
                    "{} must not import component implementation crate {component_crate}",
                    path.display()
                );
            }
        }
    }

    // The shared task-contract crate is withdrawn entirely: its directory,
    // workspace dependency and manifest registration no longer exist, and the
    // workspace has exactly 23 members.
    assert!(
        !workspace_root()
            .join("crates/components/task-contract")
            .exists()
    );
    let workspace = fs::read_to_string(workspace_root().join("Cargo.toml")).unwrap();
    assert!(!workspace.contains("crates/components/task-contract"));
    assert!(!workspace.contains("uniclaviger-component-task-contract"));
    let member_count = ["kernel", "data", "components", "plugins", "host"]
        .into_iter()
        .flat_map(|layer| {
            fs::read_dir(workspace_root().join("crates").join(layer))
                .expect("workspace layer directory")
        })
        .filter(|entry| {
            entry
                .as_ref()
                .map(|entry| entry.path().join("Cargo.toml").is_file())
                .unwrap_or(false)
        })
        .count();
    assert_eq!(member_count, 23, "workspace members must be exactly 23");
    for layer in ["kernel", "data", "components", "plugins", "host"] {
        for entry in fs::read_dir(workspace_root().join("crates").join(layer)).unwrap() {
            let manifest = entry.unwrap().path().join("Cargo.toml");
            if manifest.is_file() {
                let text = fs::read_to_string(&manifest).unwrap();
                assert!(
                    !text.contains("uniclaviger-component-task-contract"),
                    "{} must not depend on the withdrawn task-contract crate",
                    manifest.display()
                );
            }
        }
    }
}

#[test]
fn data_shapes_use_kernel_forms_and_kernel_has_no_business_nouns() {
    // No hand-written BoundaryValue/BoundaryData impl outside kernel.
    let mut all_sources = Vec::new();
    for layer in [
        "crates/kernel",
        "crates/data",
        "crates/components",
        "crates/plugins",
        "crates/host",
    ] {
        collect_rs(&workspace_root().join(layer), &mut all_sources);
    }
    for path in all_sources {
        let relative = path
            .strip_prefix(workspace_root())
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if relative.starts_with("crates/kernel/") || relative.contains("/tests/") {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains("impl BoundaryValue")
                && !text.contains("impl BoundaryData")
                && !text.contains("impl uniclaviger_kernel::BoundaryValue")
                && !text.contains("impl uniclaviger_kernel::BoundaryData"),
            "{relative} hand-writes a boundary implementation outside kernel"
        );
    }

    // Data layer shape declarations use the kernel macro and expose no
    // judging methods.
    let data_sources = sources("crates/data/shared/src");
    assert!(!data_sources.is_empty());
    for (path, text) in &data_sources {
        if path.file_name().is_some_and(|name| name == "lib.rs") {
            continue;
        }
        assert!(
            text.contains("data! {"),
            "{} declares data shapes without data!",
            path.display()
        );
    }
    assert_absent(
        "crates/data/shared/src",
        &[
            "fn is_zero",
            "fn is_negative",
            "fn is_bound",
            "fn is_unbound",
            "fn class(",
            "fn matches(",
            "fn from_contract",
            "fn requires_metrics",
        ],
    );

    // Kernel has form only: no concrete business nouns.
    assert_absent(
        "crates/kernel/form/src",
        &[
            "Binding",
            "Wallet",
            "Portfolio",
            "KLend",
            "Obligation",
            "Market",
            "Position",
            "Report",
            "Solana",
            "Kamino",
            "Slippage",
            "Balance",
        ],
    );
}

#[test]
fn only_host_reads_the_clock_and_store_is_the_only_shared_writer() {
    let mut clock_sources = Vec::new();
    for relative in [
        "crates/kernel/form/src",
        "crates/data/shared/src",
        "crates/components/wallet-binding/src",
        "crates/components/positions-query/src",
        "crates/components/position-reconcile/src",
        "crates/components/write-transaction/src",
        "crates/components/bridge-transfer/src",
        "crates/plugins/klend/src",
        "crates/plugins/metrics/src",
        "crates/plugins/portfolio/src",
        "crates/plugins/store/src",
        "crates/plugins/terminal/src",
        "crates/plugins/rpc/src",
        "crates/plugins/scope/src",
        "crates/plugins/solana-tx/src",
        "crates/plugins/tx-submit/src",
        "crates/plugins/signer-client/src",
        "crates/plugins/cctp/src",
        "crates/plugins/evm/src",
        "crates/plugins/solana-cctp/src",
        "crates/host/cli/src",
    ] {
        for (path, text) in sources(relative) {
            if text.contains("SystemTime::now") || text.contains("UNIX_EPOCH") {
                clock_sources.push(
                    path.strip_prefix(workspace_root())
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
            if !relative.starts_with("crates/host/cli/") {
                for token in [
                    "SystemTime",
                    "Instant::now",
                    "rand::",
                    "thread_rng",
                    "chrono::",
                ] {
                    assert!(
                        !text.contains(token),
                        "{} must not read time/randomness token {token:?}",
                        path.display()
                    );
                }
            }
        }
    }
    assert_eq!(clock_sources, vec!["crates/host/cli/src/host/mod.rs"]);

    // The shared task-contract crate and all centralized task registration
    // identifiers are withdrawn. Effect entry owners remain separated:
    // source code may not carry TaskKind, TaskSignature, TaskContract,
    // WriteAuthority or TaskDescriptor.
    assert!(
        !workspace_root()
            .join("crates/components/task-contract")
            .exists()
    );
    for layer in ["kernel", "data", "components", "plugins", "host"] {
        let layer_root = workspace_root().join("crates").join(layer);
        let mut files = Vec::new();
        collect_rs(&layer_root, &mut files);
        for path in files {
            let relative = path
                .strip_prefix(workspace_root())
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if relative.contains("/tests/") {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap();
            for token in [
                "TaskKind",
                "TaskSignature",
                "TaskContract",
                "WriteAuthority",
                "TaskDescriptor",
                "uniclaviger_component_task_contract",
                "uniclaviger-component-task-contract",
            ] {
                assert!(
                    !text.contains(token),
                    "{} must not keep centralized task registration token {token:?}",
                    path.display()
                );
            }
        }
    }
    // Host owns one shared-setting writer entry and one call site; preview
    // writes stay in store tasks reached only from Host position execution.
    let host_sources: String = sources("crates/host/cli/src")
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(host_sources.matches("self.tasks.store_binding(").count(), 1);
    assert!(!host_sources.contains("StoreBindingTask"));
    assert!(host_sources.contains("StoreWriteTask::new(&self.store).run(&input)"));
    assert!(host_sources.contains("CreatePositionPreviewTask::new(&self.store)"));
    assert!(host_sources.contains("LoadPositionPreviewTask::new(store)"));
    assert!(host_sources.contains("ClaimPositionPreviewTask::new(store)"));
    assert!(host_sources.contains("RecordPositionSignatureTask::new(store)"));
    assert!(host_sources.contains("ClosePositionPreviewTask::new(store)"));
    let store_sources: String = sources("crates/plugins/store/src")
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join("\n");
    for task in [
        "CreatePositionPreviewTask",
        "LoadPositionPreviewTask",
        "ClaimPositionPreviewTask",
        "RecordPositionSignatureTask",
        "ClosePositionPreviewTask",
        "BridgeRecordTask",
        "BridgePreviewTask",
        "ClaimStepPreviewTask",
        "RecordStepSignatureTask",
        "CloseStepPreviewTask",
        "RecordStepProgressTask",
        "SupersedeStepPreviewTask",
    ] {
        assert!(
            store_sources.contains(&format!("pub struct {task}")),
            "store owner must own effect task {task}"
        );
    }
}

// ---------------------------------------------------------------------------
// T03: v2 position-management layer boundaries and legacy call guard
// ---------------------------------------------------------------------------

fn normal_dependency_lines(cargo: &str) -> Vec<String> {
    let mut in_normal = false;
    let mut lines = Vec::new();
    for line in cargo.lines().map(str::trim) {
        if line.starts_with('[') {
            in_normal = line == "[dependencies]";
            continue;
        }
        if !in_normal || line.is_empty() || line.starts_with('#') {
            continue;
        }
        lines.push(line.to_string());
    }
    lines
}

#[test]
fn position_management_crates_keep_normal_dependency_direction_and_no_cross_plugin_edges() {
    // C = write-transaction; K/S/X/F/U/J/Q plugins.
    let component_dirs = [
        "crates/components/write-transaction",
        "crates/components/bridge-transfer",
    ];
    let plugin_dirs = [
        "crates/plugins/klend",
        "crates/plugins/solana-tx",
        "crates/plugins/tx-submit",
        "crates/plugins/store",
        "crates/plugins/terminal",
        "crates/plugins/signer-client",
        "crates/plugins/rpc",
        "crates/plugins/scope",
        "crates/plugins/metrics",
        "crates/plugins/portfolio",
        "crates/plugins/openssl-signer",
        "crates/plugins/cctp",
        "crates/plugins/evm",
        "crates/plugins/solana-cctp",
    ];
    let all_plugin_names = [
        "klend",
        "solana-tx",
        "tx-submit",
        "store",
        "terminal",
        "signer-client",
        "rpc",
        "scope",
        "metrics",
        "portfolio",
        "openssl-signer",
        "cctp",
        "evm",
        "solana-cctp",
    ];
    let component_impl_crates = [
        "uniclaviger-component-wallet-binding",
        "uniclaviger-component-positions-query",
        "uniclaviger-component-position-reconcile",
        "uniclaviger-component-write-transaction",
        "uniclaviger-component-bridge-transfer",
    ];

    let write_transaction_cargo =
        fs::read_to_string(workspace_root().join("crates/components/write-transaction/Cargo.toml"))
            .unwrap();
    assert!(
        !write_transaction_cargo.contains("uniclaviger-component-task-contract"),
        "write-transaction must not keep the unused task-contract Cargo edge"
    );
    let host_cargo =
        fs::read_to_string(workspace_root().join("crates/host/cli/Cargo.toml")).unwrap();
    assert!(
        !host_cargo.contains("sha3.workspace = true"),
        "CLI Host must not keep the unused sha3 Cargo edge"
    );
    for crate_dir in component_dirs.iter().chain(plugin_dirs.iter()) {
        let cargo =
            fs::read_to_string(workspace_root().join(crate_dir).join("Cargo.toml")).unwrap();
        // Only normal `[dependencies]` are constrained here; section header is
        // explicit so dev-dependencies cannot be mistaken for runtime edges.
        for line in normal_dependency_lines(&cargo) {
            if !line.starts_with("uniclaviger-") {
                continue;
            }
            let allowed =
                line.starts_with("uniclaviger-kernel") || line.starts_with("uniclaviger-data");
            assert!(
                allowed,
                "{crate_dir}/Cargo.toml normal dependency edge is forbidden: {line:?}"
            );
        }
        assert!(
            !cargo.contains("uniclaviger-host"),
            "{crate_dir}/Cargo.toml must not depend on the host"
        );
        for other in all_plugin_names {
            let self_plugin = crate_dir
                .strip_prefix("crates/plugins/")
                .filter(|name| *name == other)
                .is_some();
            if self_plugin {
                continue;
            }
            assert!(
                !cargo.contains(&format!("uniclaviger-{other}")),
                "{crate_dir}/Cargo.toml names another plugin uniclaviger-{other}"
            );
        }
    }

    for crate_dir in component_dirs {
        for (path, text) in sources(&format!("{crate_dir}/src")) {
            let code = strip_comments(&text);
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
                "uniclaviger_component_wallet_binding",
                "uniclaviger_component_positions_query",
                "uniclaviger_component_position_reconcile",
                "uniclaviger_cctp",
                "uniclaviger_evm",
                "uniclaviger_solana_cctp",
                "uniclaviger_component_bridge_transfer",
            ] {
                assert!(
                    !code.contains(token),
                    "{} must not name forbidden layer token {token:?}",
                    path.display()
                );
            }
        }
    }

    for crate_dir in plugin_dirs {
        let self_name = crate_dir
            .strip_prefix("crates/plugins/")
            .expect("plugin directory")
            .to_string();
        for (path, text) in sources(&format!("{crate_dir}/src")) {
            let code = strip_comments(&text);
            for token in [
                "uniclaviger_host",
                "HostTasks",
                "HostConfig",
                "HostRequest",
                "HostOutcome",
                "HostClock",
            ] {
                assert!(
                    !code.contains(token),
                    "{} must not name host token {token:?}",
                    path.display()
                );
            }
            for component in component_impl_crates {
                assert!(
                    !code.contains(&component.replace('-', "_")),
                    "{} must not name component implementation crate {component}",
                    path.display()
                );
            }
            for other in all_plugin_names {
                if other == self_name {
                    continue;
                }
                let underscore = format!("uniclaviger_{}", other.replace('-', "_"));
                assert!(
                    !code.contains(&underscore),
                    "{} names another plugin {underscore}",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn position_management_machines_keep_no_new_scheduling_words() {
    // Existing legacy machines predate T03 and already declare these explicit
    // transport/time result names. Any *new* machine state or event containing
    // scheduling vocabulary fails; the frozen baseline cannot grow here.
    let expected: Vec<String> = [
        "crates/components/write-transaction/src/write_task.rs:AwaitingSignature",
        "crates/components/write-transaction/src/write_task.rs:PollTimeout",
        "crates/plugins/rpc/src/task.rs:ReachTimeout",
        "crates/plugins/rpc/src/task.rs:TransportTimedOut",
        "crates/plugins/rpc/src/task.rs:UnavailableTimeout",
        "crates/plugins/tx-submit/src/task.rs:ReachTimedOut",
        "crates/plugins/tx-submit/src/task.rs:TimedOut",
        "crates/plugins/tx-submit/src/task.rs:TransportTimeout",
    ]
    .into_iter()
    .map(str::to_string)
    .collect();
    let forbidden = [
        "wait", "retry", "backoff", "sleep", "timeout", "timed", "poll", "delay", "deadline",
        "schedule", "interval",
    ];
    let mut found = Vec::new();
    for relative in [
        "crates/components/write-transaction/src",
        "crates/plugins/klend/src",
        "crates/plugins/solana-tx/src",
        "crates/plugins/tx-submit/src",
        "crates/plugins/store/src",
        "crates/plugins/terminal/src",
        "crates/plugins/signer-client/src",
        "crates/plugins/rpc/src",
        "crates/plugins/scope/src",
    ] {
        for (path, text) in sources(relative) {
            let code = strip_comments(&text);
            let bytes = code.as_bytes();
            let mut index = 0;
            while index < bytes.len() {
                let Some(found_at) = code[index..].find("machine!") else {
                    break;
                };
                let start = index + found_at;
                let Some(open_rel) = code[start..].find('{') else {
                    break;
                };
                let open = start + open_rel;
                let mut depth = 0usize;
                let mut end = open;
                for (offset, byte) in bytes[open..].iter().enumerate() {
                    if *byte == b'{' {
                        depth += 1;
                    } else if *byte == b'}' {
                        depth -= 1;
                        if depth == 0 {
                            end = open + offset + 1;
                            break;
                        }
                    }
                }
                assert!(
                    depth == 0,
                    "{} has an unterminated machine! block",
                    path.display()
                );
                let block = &code[open..end];
                let relative_path = path
                    .strip_prefix(workspace_root())
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let mut tokens: Vec<&str> = block
                    .split(|character: char| {
                        !(character.is_ascii_alphanumeric() || character == '_')
                    })
                    .filter(|token| !token.is_empty())
                    .collect();
                tokens.sort_unstable();
                tokens.dedup();
                for token in tokens {
                    let lower = token.to_ascii_lowercase();
                    if forbidden.iter().any(|word| lower.contains(word)) {
                        found.push(format!("{relative_path}:{token}"));
                    }
                }
                index = end;
            }
        }
    }
    found.sort();
    found.dedup();
    assert_eq!(
        found, expected,
        "new machine! declarations must not introduce scheduling/time words"
    );
}

#[test]
fn legacy_prepare_sign_request_call_sites_are_withdrawn() {
    // I21a withdrew the bare prepare_sign_request helper and descriptor
    // wrapper; v1 request preparation/binding is answered only by the
    // signer-client PrepareRequest operation.
    let mut call_sites = Vec::new();
    let mut all_files = Vec::new();
    for layer in [
        "crates/kernel",
        "crates/data",
        "crates/components",
        "crates/plugins",
        "crates/host",
    ] {
        collect_rs(&workspace_root().join(layer), &mut all_files);
    }
    all_files.sort();
    for path in all_files {
        let relative = path
            .strip_prefix(workspace_root())
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        // Do not count this guard's own pattern strings as call sites.
        if relative == "crates/host/cli/tests/boundaries.rs" {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        let code = strip_comments(&text);
        for line in code.lines() {
            if line.contains("prepare_sign_request(") && !line.contains(".contains(") {
                call_sites.push(format!("{relative}: {}", line.trim()));
            }
        }
    }
    assert!(
        call_sites.is_empty(),
        "legacy bare prepare_sign_request calls must stay withdrawn; got {call_sites:#?}"
    );
    let signer_client_lib =
        fs::read_to_string(workspace_root().join("crates/plugins/signer-client/src/lib.rs"))
            .unwrap();
    let signer_client_code = strip_comments(&signer_client_lib);
    assert!(
        !signer_client_code.contains("prepare_sign_request"),
        "signer-client must not re-export the bare prepare helper"
    );
    assert!(
        signer_client_code.contains("PrepareRequestTask")
            && signer_client_code.contains("DecodeRequestTask")
            && signer_client_code.contains("EncodeReplyTask")
            && signer_client_code.contains("ValidateReplyTask"),
        "the four v1 codec/binding operations must be the only signer-client entries"
    );
}

#[test]
fn t30_scope_plugin_is_registered_with_only_kernel_and_data_formal_dependencies() {
    let root = workspace_root();
    let workspace = fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(
        workspace.contains("uniclaviger-scope = { path = \"crates/plugins/scope\" }"),
        "workspace dependencies must register the Scope plugin path"
    );
    let host_manifest = fs::read_to_string(root.join("crates/host/cli/Cargo.toml")).unwrap();
    assert!(
        host_manifest.contains("uniclaviger-scope.workspace = true"),
        "Host must depend on the Scope plugin at the assembly point"
    );
    let scope_manifest = fs::read_to_string(root.join("crates/plugins/scope/Cargo.toml")).unwrap();
    assert!(scope_manifest.contains("name = \"uniclaviger-scope\""));
    let normal = normal_dependency_lines(&scope_manifest);
    let allowed = [
        "uniclaviger-data.workspace = true",
        "uniclaviger-kernel.workspace = true",
    ];
    assert_eq!(
        normal, allowed,
        "Scope formal dependencies must contain only kernel and data"
    );
    for forbidden in [
        "uniclaviger-host",
        "anchor-lang",
        "anchor",
        "scope-types",
        "scope_types",
        "ureq",
        "reqwest",
        "hyper",
        "tokio",
        "openssl",
        "uniclaviger-klend",
        "uniclaviger-rpc",
        "uniclaviger-solana-tx",
        "uniclaviger-tx-submit",
        "uniclaviger-store",
        "uniclaviger-terminal",
        "uniclaviger-signer-client",
        "uniclaviger-component-write-transaction",
    ] {
        assert!(
            !scope_manifest.contains(forbidden),
            "Scope manifest must not name {forbidden}"
        );
    }
    let scope_lib =
        fs::read_to_string(root.join("crates/plugins/scope/src/lib.rs")).expect("read scope shell");
    for forbidden in [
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
    ] {
        assert!(
            !scope_lib.contains(forbidden),
            "Scope shell must not name {forbidden}"
        );
    }
    assert!(!scope_lib.contains("uniclaviger_host"));
}

#[test]
fn t30_lower_layers_have_no_external_network_or_direct_network_dependency() {
    let root = workspace_root();
    let mut manifests = vec![
        "crates/data/shared/Cargo.toml".to_string(),
        "crates/components/wallet-binding/Cargo.toml".to_string(),
        "crates/components/positions-query/Cargo.toml".to_string(),
        "crates/components/position-reconcile/Cargo.toml".to_string(),
        "crates/components/write-transaction/Cargo.toml".to_string(),
    ];
    for entry in fs::read_dir(root.join("crates/plugins")).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            manifests.push(
                path.strip_prefix(&root)
                    .unwrap()
                    .join("Cargo.toml")
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
    // Only the Host may name a network client crate; lower layers declare
    // transport traits/ports and receive injected requests.
    for relative in &manifests {
        let manifest = fs::read_to_string(root.join(relative)).unwrap();
        for line in normal_dependency_lines(&manifest) {
            for forbidden in ["ureq", "reqwest", "hyper", "tokio", "curl"] {
                assert!(
                    !line.contains(forbidden),
                    "{relative} names external network dependency {forbidden}: {line}"
                );
            }
            if relative != "crates/plugins/openssl-signer/Cargo.toml" {
                assert!(
                    !line.contains("openssl"),
                    "{relative} must not depend on OpenSSL"
                );
            }
        }
    }
    for relative in [
        "crates/data/shared/src",
        "crates/components/wallet-binding/src",
        "crates/components/positions-query/src",
        "crates/components/position-reconcile/src",
        "crates/components/write-transaction/src",
        "crates/components/bridge-transfer/src",
        "crates/plugins/klend/src",
        "crates/plugins/metrics/src",
        "crates/plugins/portfolio/src",
        "crates/plugins/store/src",
        "crates/plugins/terminal/src",
        "crates/plugins/rpc/src",
        "crates/plugins/scope/src",
        "crates/plugins/solana-tx/src",
        "crates/plugins/tx-submit/src",
        "crates/plugins/signer-client/src",
        "crates/plugins/cctp/src",
        "crates/plugins/evm/src",
        "crates/plugins/solana-cctp/src",
    ] {
        for (path, text) in sources(relative) {
            for token in [
                "std::net",
                "TcpStream",
                "UdpSocket",
                "ureq::",
                "reqwest::",
                "hyper::",
                "tokio::",
            ] {
                assert!(
                    !text.contains(token),
                    "{} must not open external network access via {token:?}",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn t30_effect_entry_owners_and_shared_boundaries_stay_separated() {
    let root = workspace_root();
    assert!(
        !root.join("crates/components/task-contract").exists(),
        "task-contract crate must be removed"
    );
    // Every effect-class entry remains owned by its task operation type; no
    // centralized descriptor or authority enum is re-created.
    let store_preview = fs::read_to_string(root.join("crates/plugins/store/src/preview.rs"))
        .expect("store preview task source");
    for task in [
        "CreatePositionPreviewTask",
        "LoadPositionPreviewTask",
        "ClaimPositionPreviewTask",
        "RecordPositionSignatureTask",
        "ClosePositionPreviewTask",
    ] {
        assert_eq!(
            store_preview.matches(&format!("pub struct {task}")).count(),
            1,
            "{task} must be declared exactly once in the store preview owner"
        );
    }
    let store_binding = fs::read_to_string(root.join("crates/plugins/store/src/lib.rs"))
        .expect("store library source");
    assert!(store_binding.contains("pub struct StoreReadTask"));
    assert!(store_binding.contains("pub struct StoreWriteTask"));
    let store_bridge = fs::read_to_string(root.join("crates/plugins/store/src/bridge.rs"))
        .expect("store bridge source");
    assert_eq!(
        store_bridge.matches("pub struct BridgeRecordTask").count(),
        1
    );
    assert_eq!(
        store_bridge
            .matches("pub struct RecordStepProgressTask")
            .count(),
        1
    );
    assert_eq!(
        store_bridge
            .matches("pub struct SupersedeStepPreviewTask")
            .count(),
        1
    );
    let store_bridge_preview =
        fs::read_to_string(root.join("crates/plugins/store/src/bridge_preview.rs"))
            .expect("store bridge preview source");
    assert_eq!(
        store_bridge_preview
            .matches("pub struct BridgePreviewTask")
            .count(),
        1
    );
    assert_eq!(
        store_bridge_preview
            .matches("pub struct ClaimStepPreviewTask")
            .count(),
        1
    );
    assert_eq!(
        store_bridge_preview
            .matches("pub struct RecordStepSignatureTask")
            .count(),
        1
    );
    assert_eq!(
        store_bridge_preview
            .matches("pub struct CloseStepPreviewTask")
            .count(),
        1
    );
    // The CLI Host and the independent Signer Host share the control-free
    // signer-client sign codec; only the CLI Host owns the frozen-bytes
    // tx-submit boundary.
    let mut manifests = Vec::new();
    for layer in ["kernel", "data", "components", "plugins", "host"] {
        for entry in fs::read_dir(root.join("crates").join(layer)).unwrap() {
            let manifest = entry.unwrap().path().join("Cargo.toml");
            if manifest.is_file() {
                manifests.push(manifest);
            }
        }
    }
    manifests.sort();
    let mut signer_client_hosts = Vec::new();
    let mut tx_submit_hosts = Vec::new();
    for manifest_path in manifests {
        let manifest = fs::read_to_string(&manifest_path).unwrap();
        let relative = manifest_path
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        for line in normal_dependency_lines(&manifest) {
            if line == "uniclaviger-signer-client.workspace = true" {
                signer_client_hosts.push(relative.clone());
            }
            if line == "uniclaviger-tx-submit.workspace = true" {
                tx_submit_hosts.push(relative.clone());
            }
        }
    }
    assert_eq!(
        signer_client_hosts,
        vec![
            "crates/host/cli/Cargo.toml",
            "crates/host/signer/Cargo.toml",
        ],
        "only the CLI Host and independent Signer Host may depend on the control-free signer-client sign codec"
    );
    assert_eq!(
        tx_submit_hosts,
        vec!["crates/host/cli/Cargo.toml"],
        "only the CLI Host may own the shared tx-submit boundary"
    );
    let execution =
        fs::read_to_string(root.join("crates/host/cli/src/host/tasks/execution.rs")).unwrap();
    for boundary in [
        "if effect != EFFECT_LOAD_PREVIEW",
        "if effect != EFFECT_CLAIM_PREVIEW",
        "if effect != EFFECT_RECORD_SIGNATURE",
        "if effect != EFFECT_SIGNER_IDENTITY",
        "if effect != EFFECT_PREPARE_SIGN_REQUEST",
        "if effect != EFFECT_SIGN_MESSAGE",
        "if effect != EFFECT_ASSEMBLE_SIGNED",
        "if effect != EFFECT_BROADCAST",
        "if effect != EFFECT_DELIVERY",
        "if effect != EFFECT_BLOCK_HEIGHT",
    ] {
        assert!(
            execution.contains(boundary),
            "CLI Host execution must keep the exact effect boundary check {boundary}"
        );
    }
    assert!(
        execution.contains("SignerClient::new(") && execution.contains("PositionRpcTask::new("),
        "CLI Host execution must route through the shared signer-client and single-shot tx-submit position adapter"
    );
    // Other effect authorities are not claimed by position execution.
    assert!(!execution.contains("BridgeRecordTask"));
    assert!(!execution.contains("BridgePreviewTask"));
    assert!(!execution.contains("StoreWriteTask"));
    assert!(!execution.contains("CreatePositionPreviewTask"));
    // Planner/read adapters keep exact operation boundary checks.
    let position_cli =
        fs::read_to_string(root.join("crates/host/cli/src/position_cli.rs")).unwrap();
    for boundary in [
        "if operation != PLANNER_OPERATION_PLAN",
        "if operation != PLANNER_OPERATION_READ_SNAPSHOT",
        "if operation != PLANNER_OPERATION_DESCRIBE_PRICES",
        "if operation != PLANNER_OPERATION_DECODE_SCOPE",
        "if operation != PLANNER_OPERATION_DESCRIBE_POST",
        "if operation != PLANNER_OPERATION_VALIDATE_SIMULATION",
    ] {
        assert!(
            position_cli.contains(boundary),
            "formal position planner adapter must keep boundary {boundary}"
        );
    }
}

// ---------------------------------------------------------------------------
// I11 bridge crate boundaries and authority wiring
// ---------------------------------------------------------------------------

#[test]
fn bridge_crates_keep_layered_dependencies_and_separate_store_authorities() {
    let root = workspace_root();
    let component = "crates/components/bridge-transfer";
    let component_cargo = fs::read_to_string(root.join(component).join("Cargo.toml")).unwrap();
    for line in normal_dependency_lines(&component_cargo) {
        if !line.starts_with("uniclaviger-") {
            continue;
        }
        let allowed =
            line.starts_with("uniclaviger-kernel") || line.starts_with("uniclaviger-data");
        assert!(
            allowed,
            "{component} has forbidden dependency edge {line:?}"
        );
    }
    assert!(!component_cargo.contains("uniclaviger-host"));
    for forbidden in [
        "uniclaviger-cctp",
        "uniclaviger-evm",
        "uniclaviger-solana-cctp",
        "uniclaviger-store",
        "uniclaviger-terminal",
        "uniclaviger-signer-client",
        "uniclaviger-openssl-signer",
        "ureq",
        "openssl",
    ] {
        assert!(
            !component_cargo.contains(forbidden),
            "{component} Cargo.toml names forbidden token {forbidden}"
        );
    }
    for (path, text) in sources(&format!("{component}/src")) {
        for token in [
            "uniclaviger_host",
            "uniclaviger_cctp",
            "uniclaviger_evm",
            "uniclaviger_solana_cctp",
            "uniclaviger_store",
            "uniclaviger_terminal",
            "uniclaviger_signer_client",
            "uniclaviger_openssl_signer",
            "std::net",
            "TcpStream",
            "SystemTime",
            "Instant::now",
        ] {
            assert!(
                !strip_comments(&text).contains(token),
                "{} must not name forbidden bridge component token {token:?}",
                path.display()
            );
        }
    }

    for (path, text) in sources(&format!("{component}/src")) {
        for token in [
            "BridgePolicySession",
            "BridgePrecheckRequest",
            "bridge_policy_flow",
            "pub(crate) fn validate_quote",
            "pub(crate) fn validate_fee_bound",
            "pub(crate) fn check_measured_fee",
            "pub(crate) fn validate_preview_time",
            "fn validate_preview_time(",
            "pub(crate) fn canonical_payload",
            "pub(crate) fn verify_record_payload",
            "pub fn build(",
        ] {
            assert!(
                !strip_comments(&text).contains(token),
                "{} must not keep retired bridge policy token {token:?}",
                path.display()
            );
        }
    }

    for plugin in ["cctp", "evm", "solana-cctp"] {
        let crate_dir = format!("crates/plugins/{plugin}");
        let cargo = fs::read_to_string(root.join(&crate_dir).join("Cargo.toml")).unwrap();
        for line in normal_dependency_lines(&cargo) {
            if !line.starts_with("uniclaviger-") {
                continue;
            }
            let allowed =
                line.starts_with("uniclaviger-kernel") || line.starts_with("uniclaviger-data");
            assert!(
                allowed,
                "{crate_dir} has forbidden dependency edge {line:?}"
            );
        }
        for forbidden in [
            "uniclaviger-host",
            "uniclaviger-component-bridge-transfer",
            "uniclaviger-store",
            "uniclaviger-terminal",
            "openssl",
            "ureq",
            "reqwest",
        ] {
            assert!(
                !cargo.contains(forbidden),
                "{crate_dir} Cargo.toml names forbidden token {forbidden}"
            );
        }
        for other in ["cctp", "evm", "solana-cctp"] {
            if other == plugin {
                continue;
            }
            let token = format!("uniclaviger_{}", other.replace('-', "_"));
            for (path, text) in sources(&format!("{crate_dir}/src")) {
                assert!(
                    !strip_comments(&text).contains(&token),
                    "{} names another bridge plugin {token}",
                    path.display()
                );
            }
        }
    }

    // Bridge record and preview authorities belong uniquely to their store
    // operation tasks; namespaces stay in data facts and Host bridge wiring
    // reaches store access only through those operations.
    let store_sources: String = sources("crates/plugins/store/src")
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join("\n");
    for (task, namespace_const) in [
        ("BridgeRecordTask", "BRIDGE_TRANSFER_NAMESPACE"),
        ("BridgePreviewTask", "BRIDGE_PREVIEW_NAMESPACE"),
    ] {
        assert!(
            store_sources.contains(&format!("pub struct {task}")),
            "store must own {task}"
        );
        let owning_file = sources("crates/plugins/store/src")
            .into_iter()
            .find(|(_, text)| text.contains(&format!("pub struct {task}")))
            .map(|(_, text)| text)
            .expect("owning store file");
        assert!(
            owning_file.contains(namespace_const),
            "{task} owner must use namespace constant {namespace_const}"
        );
    }
    assert_eq!(
        source_definitions("\"bridge-transfers/v1\""),
        vec!["crates/data/shared/src/bridge.rs".to_string()],
        "bridge transfer namespace literal belongs only to frozen data"
    );
    assert_eq!(
        source_definitions("\"bridge-previews/v1\""),
        vec!["crates/data/shared/src/bridge.rs".to_string()],
        "bridge preview namespace literal belongs only to frozen data"
    );
    for (path, text) in sources("crates/host/cli/src") {
        for token in [
            "bridge-transfers/v1",
            "bridge-previews/v1",
            "persist_legacy_cleanup",
        ] {
            assert!(
                !text.contains(token),
                "{} must not own store namespace/token {token:?}",
                path.display()
            );
        }
    }
    let host_bridge = sources("crates/host/cli/src/host")
        .into_iter()
        .filter(|(path, _)| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("bridge"))
        })
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(host_bridge.contains("BridgeRecordTask::new("));
    assert!(host_bridge.contains("legacy_record_cleanup_permission()"));
    assert!(!host_bridge.contains("persist_legacy_cleanup"));
    assert!(host_bridge.contains("BridgePreviewTask::new("));
    assert!(host_bridge.contains("ClaimStepPreviewTask::new("));
    assert!(host_bridge.contains("RecordStepSignatureTask::new("));
    assert!(host_bridge.contains("CloseStepPreviewTask::new("));
    assert!(host_bridge.contains("RecordStepProgressTask::new("));
    assert!(host_bridge.contains("SupersedeStepPreviewTask::new("));
    assert!(host_bridge.contains("ApproveTask::new()"));
    assert!(host_bridge.contains("BurnTask::new()"));
    assert!(host_bridge.contains("ReceiveTask::new()"));
    assert!(host_bridge.contains("into_task()"));
    assert!(host_bridge.contains("PrepareTransferTask::new("));
    assert!(host_bridge.contains("DecideApprovalTask::new("));
    assert!(host_bridge.contains("ReadAllowanceTask::new("));
    assert!(host_bridge.contains("VerifyNetworkTask::new("));
    assert!(host_bridge.contains("ReadNonceTask::new("));
    assert!(host_bridge.contains("ReadFeeQuoteTask::new("));
    assert!(host_bridge.contains("EstimateGasTask::new("));
    assert!(host_bridge.contains("EncodeTransactionTask::new("));
    assert!(host_bridge.contains("uniclaviger_solana_cctp::VerifySignatureTask::new("));
    assert!(host_bridge.contains("VerifyAndFreezeTask::new("));
    assert!(host_bridge.contains("ReadReceiptTask::new("));
    assert!(host_bridge.contains("ExtractBurnTask::new("));
    assert!(host_bridge.contains("ExtractBurnCandidatesTask::new("));
    assert!(host_bridge.contains("ExtractApprovalTask::new("));
    assert!(host_bridge.contains("ResolveRecipientTask::new("));
    assert!(host_bridge.contains("ExtractSentTask::new("));
    assert!(host_bridge.contains("BindMessageTask::new("));
    assert!(host_bridge.contains("VerifyProofTask::new("));
    assert!(host_bridge.contains("ResolveEvidenceTask::new("));
    assert!(host_bridge.contains("SelectMessageTask::new("));
    assert!(host_bridge.contains("ResumeTransferTask::new("));
    assert!(host_bridge.contains("task.step_digest()"));
    assert!(host_bridge.contains("task.preview_load_failed("));
    assert!(host_bridge.contains("AssessFeesTask::new("));
    assert!(host_bridge.contains("PlanBurnTask::new("));
    assert!(host_bridge.contains("PlanReceiveTask::new("));
    assert!(host_bridge.contains("CompileTask::new("));
    assert!(host_bridge.contains("AssembleBurnTask::new("));
    assert!(host_bridge.contains("AssembleReceiveTask::new("));
    assert!(!host_bridge.contains("ParseMessageTask"));
    assert!(host_bridge.contains("BindMessageTask::new("));
    assert!(host_bridge.contains("VerifySignatureTask::new("));
    assert!(host_bridge.contains("ReadFeesTask::new("));
    assert!(host_bridge.contains("ReadFastAllowanceTask::new("));
    assert!(host_bridge.contains("ReadAttestationTask::new("));
    let host_endpoint =
        fs::read_to_string(root.join("crates/host/cli/src/host/endpoint.rs")).unwrap();
    assert!(host_endpoint.contains("ResolveEndpointTask::new("));
    assert!(!host_endpoint.contains("IrisConfig::new("));
    for (path, text) in sources("crates/host/cli/src/host") {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if name != "bridge_read.rs" && name != "bridge_write.rs" {
            continue;
        }
        for forbidden in [
            "ReadFeesTask::new(",
            "ReadFastAllowanceTask::new(",
            "ReadAttestationTask::new(",
            "iris_max_wait_ms",
            "iris_poll_interval",
        ] {
            assert!(
                !text.contains(forbidden),
                "{} must use the single Host Iris runtime entry, not {forbidden:?}",
                path.display()
            );
        }
    }
    let cctp_task = fs::read_to_string(root.join("crates/plugins/cctp/src/task.rs")).unwrap();
    for required in [
        "pub bind_message_flow {",
        "pub verify_proof_flow {",
        "pub resolve_endpoint_flow {",
        "pub read_fees_flow {",
        "pub read_fast_allowance_flow {",
        "pub read_attestation_flow {",
    ] {
        assert!(
            cctp_task.contains(required),
            "cctp task must declare {required}"
        );
    }
    for forbidden in [
        "pub cctp_message_flow {",
        "pub struct CctpMessageTask",
        "pub iris_attestation_flow {",
        "pub struct IrisAttestationTask",
        "pub fn query_fees(",
        "pub fn query_fast_allowance(",
        "pub fn query_attestation(",
        "pub fn new(base_url: impl Into<String>) -> Result<Self, SafeError> {",
    ] {
        assert!(
            !cctp_task.contains(forbidden),
            "cctp task must withdraw old Iris entry {forbidden:?}"
        );
    }
    for forbidden in [
        "MatchEventTemplateTask",
        "fn verify_evm_attested_template",
        "fn verify_solana_attested_template",
        "fn verify_receive_message_template",
        "fn record_verified_expected",
        "fn effective_message_id",
        "BridgeCandidateSelection",
    ] {
        assert!(
            !host_bridge.contains(forbidden),
            "Host bridge must not retain duplicate message binding/template/message-id path {forbidden:?}"
        );
    }
    for forbidden in [
        "StoreWriteTask::new(",
        "StoreReadTask::new(",
        "PreviewStoreTask::new(",
        "write_bridge_record_direct",
        "bridge_transfers/v1/",
        "bridge_previews/v1/",
        "classify_allowance",
        "decode_allowance_result",
        "encode_unsigned_transaction(",
        "encode_signed_transaction(",
        "decode_transaction(",
        "signing_digest(&",
        "transaction_hash(&",
        "validate_signed_transaction_for_profile(",
        "verify_evm_signature(",
        "secp256k1",
        "struct U256",
        "fn field_p(",
        "fn order_n(",
        "EvmTransaction::new(",
        "verify_chain_id()",
        "task.read_fee_quote(",
        "task.estimate_gas(",
        "task.read_nonce(",
        "task.transaction_receipt(",
        "extract_burn_message(",
        "extract_deposit_for_burn(",
        "extract_receive_event(",
        "parse_receipt(",
        "MESSAGE_SENT_TOPIC",
        "log.topics()",
        "log.data()",
        "derive_usdc_ata",
        "read_mint_account",
        "find_program_address",
        "validate_usdc_ata_account",
        "validate_native_usdc_mint_account",
        "data[0..32]",
        "data[32..64]",
        "solana_event_message_matches_template",
        "extract_message_sent_event",
        "extract_message_received_event",
        "check_event_account_status",
        "instruction.accounts.get(11)",
        "SolanaRentEstimate::new(",
        "solana_fee_quote(deps, &owner, 428",
        "solana_fee_quote(deps, &payer, 9",
        ".plan_burn(",
        ".plan_receive(",
        ".compile(&CctpPlan",
        "assemble_frozen_burn_signed_bytes",
        "assemble_frozen_signed_bytes",
        ".parse_message(",
        ".verify_signature(",
        ".verify_frozen_signed_bytes(",
        "SolanaCctpTask::new().parse_message",
        "SolanaCctpTask::new()\n                .verify_signature",
        "IrisAttestationTask",
        "iris_attestation_flow",
        "IrisConfig::new(",
        ".query_fees(",
        ".query_fast_allowance(",
        ".query_attestation(",
        "find_digest",
        "preview_digest_from_record",
        "fail_preview_load",
        "BridgePreviewRecord::new(",
        "BRIDGE_PREVIEW_TTL_MILLIS",
        "mark_preview_superseded",
        "supersede_old_preview",
        "stamp_record_pointer_revision",
        "fn record_step(",
        "fn claim_preview_store",
        "BridgePreviewTask::new(&deps.store).claim",
        "BridgePreviewTask::new(&deps.store).record_signature",
        "BridgePreviewTask::new(&deps.store).outcome",
        "fn record_preview_signature",
        "fn record_preview_outcome",
    ] {
        assert!(
            !host_bridge.contains(forbidden),
            "Host bridge wiring must use bridge store tasks, not {forbidden}"
        );
    }
    let rpc_exchange = fs::read_to_string(root.join("crates/plugins/rpc/src/exchange.rs")).unwrap();
    assert!(rpc_exchange.contains("\"getTransaction\""));
    for forbidden in ["\"getTransaction\"", "\"accountKeys\"", "programIdIndex"] {
        assert!(
            !host_bridge.contains(forbidden),
            "getTransaction envelope parsing belongs to rpc, not Host {forbidden}"
        );
    }
    // Plugins never import store authority or write records/previews.
    for plugin in ["cctp", "evm", "solana-cctp"] {
        for (path, text) in sources(&format!("crates/plugins/{plugin}/src")) {
            let code = strip_comments(&text);
            for token in [
                "uniclaviger_store",
                "BridgeRecordTask",
                "BridgePreviewTask",
                "HostExclusiveBridgeRecordWrite",
                "HostExclusiveBridgePreviewWrite",
            ] {
                assert!(
                    !code.contains(token),
                    "{} must not hold bridge store authority/task {token}",
                    path.display()
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Migrated task-contract (I32) authority, surface and declaration tests
// ---------------------------------------------------------------------------

fn source_definitions(token: &str) -> Vec<String> {
    let root = workspace_root();
    let mut found = Vec::new();
    for layer in ["kernel", "data", "components", "plugins", "host"] {
        let mut files = Vec::new();
        collect_rs(&root.join("crates").join(layer), &mut files);
        files.sort();
        for path in files {
            let relative = path
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if relative.contains("/tests/") {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap();
            if strip_comments(&text).contains(token) {
                found.push(relative);
            }
        }
    }
    found
}

fn assert_no_centralized_task_registration() {
    let root = workspace_root();
    assert!(
        !root.join("crates/components/task-contract").exists(),
        "task-contract crate directory must not exist"
    );
    assert!(
        !root
            .join("crates/components/task-contract/src/contracts.rs")
            .exists(),
        "shared task-contract declarations must not exist"
    );
    for token in [
        "TaskKind",
        "TaskSignature",
        "TaskContract",
        "WriteAuthority",
        "TaskDescriptor",
        "uniclaviger_component_task_contract",
        "uniclaviger-component-task-contract",
        "impl TaskContract",
        "const KIND: TaskKind",
        "const AUTHORITY:",
    ] {
        let owners = source_definitions(token);
        assert!(
            owners.is_empty(),
            "centralized task registration token {token:?} survived in {owners:?}"
        );
    }
    let manifests = source_definitions("uniclaviger-component-task-contract");
    assert!(manifests.is_empty());
}

#[test]
fn negative_authority_matrix_rejects_duplicate_or_misplaced_writers_and_signers() {
    assert_no_centralized_task_registration();
    let root = workspace_root();
    // Every exclusive store task is defined exactly once, inside the store
    // crate. Duplicate, missing or misplaced declarations fail this matrix.
    for task in [
        "CreatePositionPreviewTask",
        "LoadPositionPreviewTask",
        "ClaimPositionPreviewTask",
        "RecordPositionSignatureTask",
        "ClosePositionPreviewTask",
        "BridgeRecordTask",
        "BridgePreviewTask",
        "RecordStepProgressTask",
        "SupersedeStepPreviewTask",
    ] {
        let owners = source_definitions(&format!("pub struct {task}"));
        assert_eq!(owners.len(), 1, "{task} must be defined exactly once");
        assert!(
            owners[0].starts_with("crates/plugins/store/src/"),
            "{task} must be owned by the store, found {:?}",
            owners
        );
    }
    // Host has one shared-setting writer entry and one call site; no other
    // Host source performs a settings write.
    let host_sources: String = sources("crates/host/cli/src")
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(host_sources.matches("self.tasks.store_binding(").count(), 1);
    assert!(!host_sources.contains("StoreBindingTask"));
    assert!(!host_sources.contains("std::fs"));
    assert!(!host_sources.contains("fs::write"));
    assert!(!host_sources.contains("File::create"));
    // Exact signer capability stays on signer-client; frozen broadcast stays
    // on tx-submit; only CLI Host and Signer Host own signer-client and only
    // CLI Host owns tx-submit.
    let mut signer_client_hosts = Vec::new();
    let mut tx_submit_hosts = Vec::new();
    for layer in ["kernel", "data", "components", "plugins", "host"] {
        for entry in fs::read_dir(root.join("crates").join(layer)).unwrap() {
            let manifest_path = entry.unwrap().path().join("Cargo.toml");
            if !manifest_path.is_file() {
                continue;
            }
            let manifest = fs::read_to_string(&manifest_path).unwrap();
            let relative = manifest_path
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            for line in normal_dependency_lines(&manifest) {
                if line == "uniclaviger-signer-client.workspace = true" {
                    signer_client_hosts.push(relative.clone());
                }
                if line == "uniclaviger-tx-submit.workspace = true" {
                    tx_submit_hosts.push(relative.clone());
                }
            }
        }
    }
    signer_client_hosts.sort();
    assert_eq!(
        signer_client_hosts,
        vec![
            "crates/host/cli/Cargo.toml",
            "crates/host/signer/Cargo.toml",
        ],
        "only the CLI Host and Signer Host may depend on signer-client"
    );
    assert_eq!(
        tx_submit_hosts,
        vec!["crates/host/cli/Cargo.toml"],
        "only CLI Host may own the tx-submit broadcast boundary"
    );
    for plugin in ["cctp", "evm", "solana-cctp"] {
        for (path, text) in sources(&format!("crates/plugins/{plugin}/src")) {
            for token in ["TaskKind", "WriteAuthority", "TaskContract"] {
                assert!(
                    !text.contains(token),
                    "{} must not claim centralized authority token {token}",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn positive_authority_matrix_has_single_exclusive_writers_and_designated_sign_submit() {
    assert_no_centralized_task_registration();
    // Store owns every persisted effect task exactly once, split by namespace
    // owner modules.
    let expected = [
        (
            "crates/plugins/store/src/preview.rs",
            "CreatePositionPreviewTask",
        ),
        (
            "crates/plugins/store/src/preview.rs",
            "LoadPositionPreviewTask",
        ),
        (
            "crates/plugins/store/src/preview.rs",
            "ClaimPositionPreviewTask",
        ),
        (
            "crates/plugins/store/src/preview.rs",
            "RecordPositionSignatureTask",
        ),
        (
            "crates/plugins/store/src/preview.rs",
            "ClosePositionPreviewTask",
        ),
        ("crates/plugins/store/src/lib.rs", "StoreReadTask"),
        ("crates/plugins/store/src/lib.rs", "StoreWriteTask"),
        ("crates/plugins/store/src/bridge.rs", "BridgeRecordTask"),
        (
            "crates/plugins/store/src/bridge.rs",
            "RecordStepProgressTask",
        ),
        (
            "crates/plugins/store/src/bridge.rs",
            "SupersedeStepPreviewTask",
        ),
        (
            "crates/plugins/store/src/bridge_preview.rs",
            "BridgePreviewTask",
        ),
        (
            "crates/plugins/store/src/bridge_preview.rs",
            "ClaimStepPreviewTask",
        ),
        (
            "crates/plugins/store/src/bridge_preview.rs",
            "RecordStepSignatureTask",
        ),
        (
            "crates/plugins/store/src/bridge_preview.rs",
            "CloseStepPreviewTask",
        ),
    ];
    for (file, task) in expected {
        assert_eq!(
            source_definitions(&format!("pub struct {task}")),
            vec![file.to_string()],
            "{task} must be owned exactly by {file}"
        );
    }
    // Preview, binding, bridge record and bridge preview namespaces stay in
    // their distinct store owner modules (bridge namespace literals live in
    // frozen data and are consumed only by the store owner).
    let preview_owner =
        fs::read_to_string(workspace_root().join("crates/plugins/store/src/preview.rs")).unwrap();
    assert!(preview_owner.contains("const PREVIEW_NAMESPACE: &str = \"position-previews\";"));
    assert_eq!(
        source_definitions("\"position-previews\""),
        vec!["crates/plugins/store/src/preview.rs".to_string()]
    );
    let bridge_owner =
        fs::read_to_string(workspace_root().join("crates/plugins/store/src/bridge.rs")).unwrap();
    assert!(bridge_owner.contains("BRIDGE_TRANSFER_NAMESPACE"));
    let bridge_preview_owner =
        fs::read_to_string(workspace_root().join("crates/plugins/store/src/bridge_preview.rs"))
            .unwrap();
    assert!(bridge_preview_owner.contains("BRIDGE_PREVIEW_NAMESPACE"));
    for namespace in ["\"bridge-transfers/v1\"", "\"bridge-previews/v1\""] {
        assert_eq!(
            source_definitions(namespace),
            vec!["crates/data/shared/src/bridge.rs".to_string()]
        );
    }
    // Host position execution keeps every separated effect boundary check;
    // exact signer and single-shot broadcast route through their owners.
    let execution =
        fs::read_to_string(workspace_root().join("crates/host/cli/src/host/tasks/execution.rs"))
            .unwrap();
    for boundary in [
        "if effect != EFFECT_LOAD_PREVIEW",
        "if effect != EFFECT_CLAIM_PREVIEW",
        "if effect != EFFECT_RECORD_SIGNATURE",
        "if effect != EFFECT_SIGNER_IDENTITY",
        "if effect != EFFECT_PREPARE_SIGN_REQUEST",
        "if effect != EFFECT_SIGN_MESSAGE",
        "if effect != EFFECT_ASSEMBLE_SIGNED",
        "if effect != EFFECT_BROADCAST",
        "if effect != EFFECT_DELIVERY",
        "if effect != EFFECT_BLOCK_HEIGHT",
    ] {
        assert!(
            execution.contains(boundary),
            "position execution must keep exact effect boundary check {boundary}"
        );
    }
    assert!(execution.contains("SignerClient::new("));
    assert!(execution.contains("PositionRpcTask::new("));
    let host_sources: String = sources("crates/host/cli/src")
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(host_sources.matches("self.tasks.store_binding(").count(), 1);
    assert!(host_sources.contains("StoreWriteTask::new(&self.store).run(&input)"));
    assert!(
        host_sources.contains("CreatePositionPreviewTask::new(&self.store)")
            && host_sources.contains("LoadPositionPreviewTask::new(store)")
            && host_sources.contains("ClaimPositionPreviewTask::new(store)")
            && host_sources.contains("RecordPositionSignatureTask::new(store)")
            && host_sources.contains("ClosePositionPreviewTask::new(store)")
    );
}

#[test]
fn positive_position_task_io_matches_the_frozen_t02_shapes() {
    // Each owner operation entry keeps its declared typed input/output entry;
    // Host wiring calls only these owner operation handles.
    for (relative, entries) in [
        (
            "crates/plugins/store/src/preview.rs",
            &[
                "pub struct CreatePositionPreviewTask",
                "pub struct LoadPositionPreviewTask",
                "pub struct ClaimPositionPreviewTask",
                "pub struct RecordPositionSignatureTask",
                "pub struct ClosePositionPreviewTask",
            ][..],
        ),
        (
            "crates/plugins/store/src/lib.rs",
            &["pub struct StoreReadTask", "pub struct StoreWriteTask"][..],
        ),
        (
            "crates/plugins/klend/src/lib.rs",
            &[
                "ReadSnapshotTask",
                "DescribePricesTask",
                "DescribePostAccountsTask",
                "ValidateSimulationTask",
            ][..],
        ),
        (
            "crates/plugins/scope/src/lib.rs",
            &["DecodeScopePricesTask"][..],
        ),
        (
            "crates/plugins/solana-tx/src/lib.rs",
            &["CompilePositionTask", "VerifyFrozenTask"][..],
        ),
        (
            "crates/plugins/tx-submit/src/lib.rs",
            &[
                "ReadBlockhashTask",
                "QuoteFeeTask",
                "QuoteRentTask",
                "SimulateTask",
                "SendFrozenTask",
                "QuerySignatureTask",
            ][..],
        ),
        (
            "crates/plugins/signer-client/src/lib.rs",
            &["PrepareRequestTask", "ValidateReplyTask"][..],
        ),
        (
            "crates/plugins/terminal/src/lib.rs",
            &["PositionReportProjectionTask"][..],
        ),
    ] {
        let source = fs::read_to_string(workspace_root().join(relative)).unwrap();
        for entry in entries {
            assert!(
                source.contains(entry),
                "{relative} must keep frozen owner operation entry {entry}"
            );
        }
    }
    let host_position =
        fs::read_to_string(workspace_root().join("crates/host/cli/src/host/position.rs")).unwrap();
    let host_position_cli =
        fs::read_to_string(workspace_root().join("crates/host/cli/src/position_cli.rs")).unwrap();
    for call in [
        "CreatePositionPreviewTask::new(",
        "ReadBlockhashTask::new(",
        "CompilePositionTask::new(",
        "QuoteFeeTask::new(",
        "QuoteRentTask::new(",
        "SimulateTask::new(",
        "PositionReportProjectionTask::run(",
    ] {
        assert!(
            host_position.contains(call) || host_position_cli.contains(call),
            "Host position session must dispatch owner operation {call}"
        );
    }
}

#[test]
fn negative_bridge_authority_matrix_rejects_duplicate_missing_and_misplaced_writers() {
    assert_no_centralized_task_registration();
    // Bridge record/preview tasks each have exactly one owner, in separate
    // files and namespaces; missing or duplicated declarations fail here.
    for (file, task, namespace_const) in [
        (
            "crates/plugins/store/src/bridge.rs",
            "BridgeRecordTask",
            "BRIDGE_TRANSFER_NAMESPACE",
        ),
        (
            "crates/plugins/store/src/bridge_preview.rs",
            "BridgePreviewTask",
            "BRIDGE_PREVIEW_NAMESPACE",
        ),
    ] {
        assert_eq!(
            source_definitions(&format!("pub struct {task}")),
            vec![file.to_string()],
            "{task} must be owned exactly once by {file}"
        );
        let owner = fs::read_to_string(workspace_root().join(file)).unwrap();
        assert!(
            owner.contains(namespace_const),
            "{file} must use namespace constant {namespace_const}"
        );
    }
    for namespace in ["\"bridge-transfers/v1\"", "\"bridge-previews/v1\""] {
        assert_eq!(
            source_definitions(namespace),
            vec!["crates/data/shared/src/bridge.rs".to_string()],
            "{namespace} literal must stay only in frozen data"
        );
    }
    let host_bridge: String = sources("crates/host/cli/src")
        .into_iter()
        .filter(|(path, _)| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("bridge"))
        })
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join("\n");
    for token in [
        "bridge-transfers/v1",
        "bridge-previews/v1",
        "std::fs",
        "fs::write",
        "File::create",
    ] {
        assert!(
            !host_bridge.contains(token),
            "Host bridge wiring must not own store namespace or write {token:?}"
        );
    }
    for operation in [
        "BridgeRecordTask::new(",
        "BridgePreviewTask::new(",
        "RecordStepProgressTask::new(",
        "SupersedeStepPreviewTask::new(",
        "ClaimStepPreviewTask::new(",
        "RecordStepSignatureTask::new(",
        "CloseStepPreviewTask::new(",
    ] {
        assert!(
            host_bridge.contains(operation),
            "Host bridge wiring must route through store operation {operation}"
        );
    }
    // Bridge plugins never claim bridge store authority.
    for plugin in ["cctp", "evm", "solana-cctp"] {
        for (path, text) in sources(&format!("crates/plugins/{plugin}/src")) {
            for token in [
                "uniclaviger_store",
                "BridgeRecordTask",
                "BridgePreviewTask",
                "WriteAuthority",
            ] {
                assert!(
                    !strip_comments(&text).contains(token),
                    "{} must not claim bridge authority {token}",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn positive_bridge_authority_matrix_is_separate_from_every_legacy_writer() {
    assert_no_centralized_task_registration();
    let root = workspace_root();
    let store_bridge = fs::read_to_string(root.join("crates/plugins/store/src/bridge.rs")).unwrap();
    let store_preview =
        fs::read_to_string(root.join("crates/plugins/store/src/bridge_preview.rs")).unwrap();
    assert!(store_bridge.contains("pub struct BridgeRecordTask"));
    assert!(store_preview.contains("pub struct BridgePreviewTask"));
    assert!(store_bridge.contains("BRIDGE_TRANSFER_NAMESPACE"));
    assert!(store_preview.contains("BRIDGE_PREVIEW_NAMESPACE"));
    assert!(!store_bridge.contains("BRIDGE_PREVIEW_NAMESPACE"));
    assert!(!store_preview.contains("BRIDGE_TRANSFER_NAMESPACE"));
    assert!(!store_bridge.contains("position-previews"));
    assert!(!store_preview.contains("bridge-transfers"));
    let data_bridge = fs::read_to_string(root.join("crates/data/shared/src/bridge.rs")).unwrap();
    assert_eq!(data_bridge.matches("\"bridge-transfers/v1\"").count(), 1);
    assert_eq!(data_bridge.matches("\"bridge-previews/v1\"").count(), 1);
    let host_sources: String = sources("crates/host/cli/src")
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join("\n");
    // Position execution does not reach bridge record/preview tasks; bridge
    // wiring does not reach position preview tasks.
    let execution =
        fs::read_to_string(root.join("crates/host/cli/src/host/tasks/execution.rs")).unwrap();
    for forbidden in ["BridgeRecordTask", "BridgePreviewTask", "StoreWriteTask"] {
        assert!(
            !execution.contains(forbidden),
            "position execution must not claim {forbidden}"
        );
    }
    let host_bridge: String = sources("crates/host/cli/src/host")
        .into_iter()
        .filter(|(path, _)| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("bridge"))
        })
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join("\n");
    for forbidden in [
        "CreatePositionPreviewTask",
        "LoadPositionPreviewTask",
        "ClaimPositionPreviewTask",
        "StoreWriteTask",
    ] {
        assert!(
            !host_bridge.contains(forbidden),
            "bridge wiring must not claim position/binding effect {forbidden}"
        );
    }
    // Exact signer capability is separate from bridge record/preview writes.
    assert!(host_sources.contains("impl BridgeSignerPort for SignerClient"));
    assert!(host_sources.contains("BridgeSignerPort"));
    // Bridge submission routes through the EVM/Solana terminal broadcast ops.
    assert!(host_bridge.contains("SubmitRawTask"));
    assert!(host_bridge.contains("SendFrozenTask"));
}

#[test]
fn positive_task_and_authority_names_roundtrip_without_renaming_legacy_values() {
    // I32 retires the centralized TaskKind/WriteAuthority registration names;
    // none may be reintroduced in source, manifests, or the lockfile.
    assert_no_centralized_task_registration();
    let lock = fs::read_to_string(workspace_root().join("Cargo.lock")).unwrap();
    assert!(!lock.contains("uniclaviger-component-task-contract"));
    assert!(!lock.contains("crates/components/task-contract"));
    let root_cargo = fs::read_to_string(workspace_root().join("Cargo.toml")).unwrap();
    assert!(!root_cargo.contains("crates/components/task-contract"));
    assert!(!root_cargo.contains("uniclaviger-component-task-contract"));
    // The legacy operation values remain the only serialized protocol names;
    // bridge/position wire labels stay owned by terminal/data contracts.
    let terminal_position =
        fs::read_to_string(workspace_root().join("crates/plugins/terminal/src/position_output.rs"))
            .unwrap();
    let terminal_bridge =
        fs::read_to_string(workspace_root().join("crates/plugins/terminal/src/bridge_output.rs"))
            .unwrap();
    for label in [
        "simulated",
        "confirmed",
        "refused",
        "simulation_failed",
        "needs_preview",
        "failed",
        "rejected",
        "unknown",
    ] {
        assert!(
            terminal_position.contains(label),
            "terminal tx-output/v2 label {label} must remain"
        );
    }
    assert!(terminal_bridge.contains("bridge-output/v1"));
}

#[test]
fn bridge_declarations_remain_chain_and_plugin_neutral_and_branchless() {
    // The former centralized declaration file is gone; bridge operations live
    // in their owners with no plugin cross-calls and no centralized task list.
    assert_no_centralized_task_registration();
    let component = "crates/components/bridge-transfer/src";
    for (path, text) in sources(component) {
        let code = strip_comments(&text);
        for forbidden in [
            "uniclaviger_host",
            "uniclaviger_cctp",
            "uniclaviger_evm",
            "uniclaviger_solana_cctp",
            "uniclaviger_store",
            "uniclaviger_terminal",
            "uniclaviger_signer_client",
            "uniclaviger_openssl_signer",
            "std::net",
            "TcpStream",
            "SystemTime",
            "Instant::now",
        ] {
            assert!(
                !code.contains(forbidden),
                "{} must not name forbidden bridge component token {forbidden:?}",
                path.display()
            );
        }
    }
    for relative in [
        "crates/plugins/store/src/bridge.rs",
        "crates/plugins/store/src/bridge_preview.rs",
    ] {
        let text = fs::read_to_string(workspace_root().join(relative)).unwrap();
        let code = strip_comments(&text);
        for forbidden in [
            "uniclaviger_klend",
            "uniclaviger_metrics",
            "uniclaviger_portfolio",
            "uniclaviger_scope",
            "uniclaviger_rpc",
            "uniclaviger_solana_tx",
            "uniclaviger_tx_submit",
            "uniclaviger_signer_client",
            "uniclaviger_openssl_signer",
            "uniclaviger_terminal",
            "uniclaviger_host",
            "std::net",
            "TcpStream",
            "SystemTime",
            "Instant::now",
            "ureq",
            "reqwest",
            "openssl",
        ] {
            assert!(
                !code.contains(forbidden),
                "{relative} must not name forbidden store bridge token {forbidden:?}"
            );
        }
    }
}

#[test]
fn public_surface_and_layer_dependencies_are_allowlisted() {
    assert_no_centralized_task_registration();
    let root = workspace_root();
    // Workspace members are exactly 23 after the task-contract withdrawal, and
    // no workspace manifest may declare the withdrawn dependency.
    let mut members = Vec::new();
    for layer in ["kernel", "data", "components", "plugins", "host"] {
        for entry in fs::read_dir(root.join("crates").join(layer)).unwrap() {
            let path = entry.unwrap().path();
            if path.join("Cargo.toml").is_file() {
                members.push(path);
            }
        }
    }
    members.sort();
    assert_eq!(members.len(), 23, "workspace members must be exactly 23");
    let manifest_texts: Vec<(String, String)> = members
        .iter()
        .map(|dir| {
            let manifest = dir.join("Cargo.toml");
            (
                manifest
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
                fs::read_to_string(&manifest).unwrap(),
            )
        })
        .collect();
    for (relative, text) in &manifest_texts {
        assert!(
            !text.contains("uniclaviger-component-task-contract"),
            "{relative} must not depend on the withdrawn task-contract crate"
        );
    }
    // Component crates depend only on kernel/data (and their own support
    // crates); plugins depend only on kernel/data and non-layer crates.
    for (relative, text) in &manifest_texts {
        if !relative.starts_with("crates/components/") && !relative.starts_with("crates/plugins/") {
            continue;
        }
        for line in normal_dependency_lines(text) {
            if !line.starts_with("uniclaviger-") {
                continue;
            }
            assert!(
                line.starts_with("uniclaviger-kernel") || line.starts_with("uniclaviger-data"),
                "{relative} has forbidden dependency edge {line:?}"
            );
        }
    }
    // The removed public crate surface has no remaining declaration file or
    // public path; old negative examples cannot resolve because the crate and
    // its module paths are absent.
    assert!(!root.join("crates/components/task-contract").exists());
    assert!(
        !root
            .join("crates/components/task-contract/src/lib.rs")
            .exists()
    );
    assert!(
        !root
            .join("crates/components/task-contract/src/contracts.rs")
            .exists()
    );
    assert!(
        !root
            .join("crates/components/task-contract/Cargo.toml")
            .exists()
    );
}
