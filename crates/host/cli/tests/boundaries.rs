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
            "uniclaviger_component_bridge_transfer::task::",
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
        "crates/components/task-contract",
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
        "crates/components/task-contract",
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
            let allowed = line.starts_with("uniclaviger-kernel")
                || line.starts_with("uniclaviger-data")
                || line.starts_with("uniclaviger-component-task-contract");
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
            let allowed = line.starts_with("uniclaviger-kernel")
                || line.starts_with("uniclaviger-data")
                || line.starts_with("uniclaviger-component-task-contract");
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

    // Shared declaration crate keeps declarations only: no runtime judgement
    // helpers and no non-declaration modules.
    let task_contract_lib =
        fs::read_to_string(workspace_root().join("crates/components/task-contract/src/lib.rs"))
            .unwrap();
    assert_eq!(task_contract_lib.matches("pub mod ").count(), 1);
    assert!(task_contract_lib.contains("pub mod contracts;"));
    let contracts_source = fs::read_to_string(
        workspace_root().join("crates/components/task-contract/src/contracts.rs"),
    )
    .unwrap();
    for token in [
        "fn issue_from_safe_error",
        "fn process_result_error",
        "fn process_result_class",
        "fn process_result_is_completed",
        "fn exact_decimal_is_zero",
        "fn exact_decimal_is_negative",
        "fn slot_range_matches",
    ] {
        assert!(
            !contracts_source.contains(token),
            "task-contract declarations must not define judgement helper {token:?}"
        );
    }
    assert!(!task_contract_lib.contains("pub mod results"));
    assert!(!task_contract_lib.contains("pub mod values"));
    assert!(
        !workspace_root()
            .join("crates/components/task-contract/src/results.rs")
            .exists()
    );
    assert!(
        !workspace_root()
            .join("crates/components/task-contract/src/values.rs")
            .exists()
    );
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
        "crates/components/task-contract/src",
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

    // Host authorizes shared writes only through the exclusive store task; the
    // storage plugin's own task descriptor is the only exclusive authority.
    let contracts = fs::read_to_string(
        workspace_root().join("crates/components/task-contract/src/contracts.rs"),
    )
    .unwrap();
    assert_eq!(
        contracts
            .matches("WriteAuthority::HostExclusiveSharedWrite")
            .count(),
        1,
        "one authority enum variant with the shared-write descriptor withdrawn to store"
    );
    assert_eq!(
        contracts
            .matches("WriteAuthority::HostExclusivePreviewWrite")
            .count(),
        2,
        "one authority enum variant plus one PreviewStoreTask declaration"
    );
    assert_eq!(
        contracts
            .matches("WriteAuthority::HostExclusiveBridgeRecordWrite")
            .count(),
        2,
        "one authority enum variant plus one BridgeRecordTask declaration"
    );
    assert_eq!(
        contracts
            .matches("WriteAuthority::HostExclusiveBridgePreviewWrite")
            .count(),
        2,
        "one authority enum variant plus one BridgePreviewTask declaration"
    );
    assert_eq!(contracts.matches("pub struct StoreBindingTask;").count(), 0);
    assert_eq!(contracts.matches("pub struct PreviewStoreTask;").count(), 1);
    assert_eq!(contracts.matches("pub struct BridgeRecordTask;").count(), 1);
    assert_eq!(
        contracts.matches("pub struct BridgePreviewTask;").count(),
        1
    );
    assert_eq!(contracts.matches("pub struct SignMessageTask;").count(), 1);
    assert_eq!(
        contracts
            .matches("pub struct SubmitTransactionTask;")
            .count(),
        1
    );
    let host_sources: String = sources("crates/host/cli/src")
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(host_sources.matches("self.tasks.store_binding(").count(), 1);
    assert_eq!(
        host_sources
            .matches("StoreBindingTask::descriptor()")
            .count(),
        0
    );
    assert!(!host_sources.contains("StoreBindingTask"));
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
            let allowed = line.starts_with("uniclaviger-kernel")
                || line.starts_with("uniclaviger-data")
                || line.starts_with("uniclaviger-component-task-contract");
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
            if line.contains("prepare_sign_request(") {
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
        "crates/components/task-contract/Cargo.toml".to_string(),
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
        "crates/components/task-contract/src",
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

/// Collect every task that declares `authority` inside a `TaskContract` impl
/// block in `contracts.rs`.
fn task_authority_declarers(contracts: &str, authority: &str) -> Vec<String> {
    let code = strip_comments(contracts);
    let declaration = format!("const AUTHORITY: WriteAuthority = WriteAuthority::{authority};");
    let mut declarers = Vec::new();
    let mut remaining = code.as_str();
    while let Some(start) = remaining.find("impl TaskContract for ") {
        let after_header = &remaining[start + "impl TaskContract for ".len()..];
        let name_end = after_header
            .find(|c: char| c.is_whitespace() || c == '{')
            .expect("task impl has a name");
        let task = &after_header[..name_end];
        let body_and_rest = &after_header[name_end..];
        let close = body_and_rest
            .find("\n}")
            .expect("task impl has a closing brace");
        let block = &body_and_rest[..close];
        if block.lines().any(|line| line.trim() == declaration) {
            declarers.push(task.to_string());
        }
        remaining = &body_and_rest[close + 2..];
    }
    // Catch an authority declaration accidentally placed outside any impl.
    let total = code
        .matches(&format!("= WriteAuthority::{authority};"))
        .count();
    assert_eq!(
        total,
        declarers.len(),
        "{authority} declarations must all be inside a TaskContract impl"
    );
    declarers
}

#[test]
fn t30_exclusive_authority_counts_do_not_grow() {
    let contracts = fs::read_to_string(
        workspace_root().join("crates/components/task-contract/src/contracts.rs"),
    )
    .unwrap();
    assert_eq!(
        contracts
            .matches("WriteAuthority::HostExclusiveSharedWrite")
            .count(),
        1,
        "shared write authority keeps the enum variant and no task descriptor"
    );
    assert!(!contracts.contains("StoreBindingTask"));
    assert!(
        task_authority_declarers(&contracts, "HostExclusiveSharedWrite").is_empty(),
        "the store CommitBinding task machine, not a task-contract descriptor, holds shared write"
    );
    assert_eq!(
        contracts
            .matches("WriteAuthority::HostExclusivePreviewWrite")
            .count(),
        2,
        "preview write must remain one enum variant plus one task declaration"
    );
    assert!(contracts.contains("pub struct PreviewStoreTask;"));
    // Effect capabilities are not duplicated per task name: only the
    // declarative allowlist may declare the shared signing and broadcast
    // authorities. Any unlisted task, duplicate declarer or missing declarer
    // fails this exact-set comparison.
    for (authority, allowed, label) in [
        (
            "SignExactDigest",
            &[
                "BridgeEventAccountCapabilityTask",
                "BridgeSignerCapabilityTask",
                "SignMessageTask",
            ][..],
            "exact sign",
        ),
        (
            "ExternalTransactionBroadcast",
            &["BridgeSubmitTask", "SubmitTransactionTask"][..],
            "broadcast",
        ),
    ] {
        let mut actual = task_authority_declarers(&contracts, authority);
        actual.sort();
        let mut expected: Vec<String> = allowed.iter().map(|task| (*task).to_string()).collect();
        expected.sort();
        assert_eq!(
            actual, expected,
            "{label} authority declarers must be exactly the allowlist"
        );
        for task in allowed {
            assert_eq!(
                contracts.matches(&format!("pub struct {task};")).count(),
                1,
                "{task} must be declared exactly once"
            );
            assert_eq!(
                contracts
                    .matches(&format!("impl TaskContract for {task} {{"))
                    .count(),
                1,
                "{task} must have exactly one TaskContract impl"
            );
        }
    }
    // All five declarers reuse the shared signer protocol and frozen-bytes
    // submit shapes rather than declaring a second boundary.
    for (task, input, output) in [
        (
            "SignMessageTask",
            "SignMessageRequest",
            "ProcessResult<SignedMessage>",
        ),
        (
            "BridgeSignerCapabilityTask",
            "SignMessageRequestV2",
            "ProcessResult<SignedMessageV2>",
        ),
        (
            "BridgeEventAccountCapabilityTask",
            "SignerRequestV2",
            "ProcessResult<SignerResponseV2>",
        ),
        (
            "SubmitTransactionTask",
            "SignedTransaction",
            "ProcessResult<SignatureBytes>",
        ),
        (
            "BridgeSubmitTask",
            "FrozenSignedBytes",
            "ProcessResult<BridgeTransactionIdentity>",
        ),
    ] {
        let marker = format!("impl TaskContract for {task} {{");
        let start = contracts.find(&marker).expect("task impl present");
        let block = &contracts[start..start + 400.min(contracts.len() - start)];
        assert!(
            block.contains(&format!("type Input = {input};")),
            "{task} must use the shared input shape {input}"
        );
        assert!(
            block.contains(&format!("type Output = {output};")),
            "{task} must use the shared output shape {output}"
        );
    }
    // The CLI Host and the independent Signer Host share the control-free
    // signer-client sign codec; only the CLI Host owns the frozen-bytes
    // tx-submit boundary.
    let root = workspace_root();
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
        "if task != SignMessageTask::descriptor()",
        "if task != SubmitTransactionTask::descriptor()",
    ] {
        assert!(
            execution.contains(boundary),
            "CLI Host execution must keep the shared boundary check {boundary}"
        );
    }
    assert!(
        execution.contains("SignerClient::new(") && execution.contains("PositionRpcTask::new("),
        "CLI Host execution must route through the shared signer-client and single-shot tx-submit position adapter"
    );
    // Every new T30 task is explicitly ReadOnly.
    for task in [
        "ReadPositionSnapshotTask",
        "DescribePricesTask",
        "DecodeScopePricesTask",
        "PositionPlannerTask",
    ] {
        let marker = format!("impl TaskContract for {task} {{");
        let start = contracts.find(&marker).expect("task impl present");
        let block = &contracts[start..start + 400.min(contracts.len() - start)];
        assert!(
            block.contains("const AUTHORITY: WriteAuthority = WriteAuthority::ReadOnly;"),
            "{task} must be read-only"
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
        let allowed = line.starts_with("uniclaviger-kernel")
            || line.starts_with("uniclaviger-data")
            || line.starts_with("uniclaviger-component-task-contract");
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
            let allowed = line.starts_with("uniclaviger-kernel")
                || line.starts_with("uniclaviger-data")
                || line.starts_with("uniclaviger-component-task-contract");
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

    // Bridge record and preview authorities belong uniquely to their declared
    // tasks; Host bridge wiring owns store access via those tasks only.
    let contracts =
        fs::read_to_string(root.join("crates/components/task-contract/src/contracts.rs")).unwrap();
    for (authority, task) in [
        ("HostExclusiveBridgeRecordWrite", "BridgeRecordTask"),
        ("HostExclusiveBridgePreviewWrite", "BridgePreviewTask"),
    ] {
        let declarer = format!("impl TaskContract for {task} {{");
        let start = contracts.find(&declarer).expect("bridge task impl present");
        let block = &contracts[start..start + 400.min(contracts.len() - start)];
        assert!(
            block.contains(&format!(
                "const AUTHORITY: WriteAuthority = WriteAuthority::{authority};"
            )),
            "{task} must declare {authority}"
        );
        assert_eq!(
            contracts
                .matches(&format!("= WriteAuthority::{authority};"))
                .count(),
            1,
            "{authority} must be declared by exactly one task"
        );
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
    assert!(host_bridge.contains("BridgeTransferTask::new("));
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
    assert!(host_bridge.contains("ParseMessageTask::new("));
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
        "signing_digest(",
        "transaction_hash(",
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
        "fn step_preview_replaceable",
        "fn record_step",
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
