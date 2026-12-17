//! Rejection and reconciliation contract checks across the five layers.
//!
//! These tests read the crate sources directly so a forbidden dependency edge,
//! hand-written boundary impl, clock inlet in a lower layer, plugin name in a
//! component or scheduling state in a Host machine fails the build.

use std::fs;
use std::path::{Path, PathBuf};

use kamino_agent_host::host::machine::{
    host_binding_flow, host_command_flow, host_lifecycle_flow, host_output_flow, host_query_flow,
};
use kamino_agent_kernel::validate_machine;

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

#[test]
fn host_has_no_direct_pure_function_dependency_edges() {
    assert_absent(
        "crates/host/cli/src",
        &[
            "kamino_agent_component_wallet_binding::binding::",
            "kamino_agent_component_positions_query::query::",
            "kamino_agent_component_task_contract::results::",
            "kamino_agent_component_wallet_binding::address::",
            "kamino_agent_component_task_contract::values::",
            "kamino_agent_component_position_reconcile::requirements::",
            "kamino_agent_component_position_reconcile::reconcile::",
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
        ],
    );
    // Host calls only declared tasks: the shared-write descriptor is used once
    // in the store task call path, and no HostTasks method exposes component
    // decision functions directly.
    let host_mod =
        fs::read_to_string(workspace_root().join("crates/host/cli/src/host/mod.rs")).unwrap();
    assert_eq!(
        host_mod.matches("StoreBindingTask::descriptor()").count(),
        1
    );
    assert_eq!(host_mod.matches("self.tasks.store_binding(").count(), 1);
    assert!(!host_mod.contains("fn decide_binding"));
    assert!(!host_mod.contains("fn answer_confirmation"));
    assert!(host_mod.contains("fn binding_task("));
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
    let specs = [
        &host_command_flow::SPEC,
        &host_binding_flow::SPEC,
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
    ];
    for crate_dir in component_crates {
        assert_absent(
            &format!("{crate_dir}/src"),
            &[
                "kamino_agent_plugin",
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
                "KlendResultClass",
                "MetricsResultClass",
            ],
        );
        let components_cargo =
            fs::read_to_string(workspace_root().join(crate_dir).join("Cargo.toml")).unwrap();
        assert!(!components_cargo.contains("kamino-agent-plugin"));
    }

    let plugin_names = ["klend", "metrics", "portfolio", "store", "terminal"];
    for plugin in plugin_names {
        let crate_dir = format!("crates/plugins/{plugin}");
        assert_absent(
            &format!("{crate_dir}/src"),
            &[
                "kamino_agent_host",
                "HostTasks",
                "HostConfig",
                "HostRequest",
                "HostOutcome",
                "HostClock",
            ],
        );
        let plugins_cargo =
            fs::read_to_string(workspace_root().join(&crate_dir).join("Cargo.toml")).unwrap();
        assert!(!plugins_cargo.contains("kamino-agent-host"));
        for (path, text) in sources(&format!("{crate_dir}/src")) {
            for other in plugin_names {
                if other == plugin {
                    continue;
                }
                assert!(
                    !text.contains(&format!("kamino_agent_plugin_{other}")),
                    "{} names another plugin kamino_agent_plugin_{other}",
                    path.display()
                );
                assert!(
                    !text.contains(&format!("kamino-agent-plugin-{other}")),
                    "{} names another plugin kamino-agent-plugin-{other}",
                    path.display()
                );
            }
        }
        for other in plugin_names {
            if other == plugin {
                continue;
            }
            assert!(
                !plugins_cargo.contains(&format!("kamino-agent-plugin-{other}")),
                "{crate_dir}/Cargo.toml names another plugin kamino-agent-plugin-{other}"
            );
        }
    }
}

#[test]
fn final_dependency_direction_and_contract_only_surfaces_hold() {
    let component_impl_crates = [
        "kamino-agent-component-wallet-binding",
        "kamino-agent-component-positions-query",
        "kamino-agent-component-position-reconcile",
    ];
    let component_dirs = [
        "crates/components/task-contract",
        "crates/components/wallet-binding",
        "crates/components/positions-query",
        "crates/components/position-reconcile",
    ];
    for crate_dir in component_dirs {
        let cargo =
            fs::read_to_string(workspace_root().join(crate_dir).join("Cargo.toml")).unwrap();
        assert!(
            !cargo.contains("kamino-agent-plugin"),
            "{crate_dir} names a plugin"
        );
        assert!(
            !cargo.contains("kamino-agent-host"),
            "{crate_dir} names host"
        );
        for line in cargo.lines() {
            let line = line.trim();
            if !line.starts_with("kamino-agent-") {
                continue;
            }
            let allowed = line.starts_with("kamino-agent-kernel")
                || line.starts_with("kamino-agent-data")
                || line.starts_with("kamino-agent-component-task-contract");
            assert!(
                allowed,
                "{crate_dir}/Cargo.toml has forbidden dependency edge {line:?}"
            );
        }
        for (path, text) in sources(&format!("{crate_dir}/src")) {
            for token in [
                "kamino_agent_plugin",
                "kamino_agent_host",
                "kamino_agent_component_wallet_binding",
                "kamino_agent_component_positions_query",
                "kamino_agent_component_position_reconcile",
            ] {
                let self_name = crate_dir
                    .strip_prefix("crates/components/")
                    .expect("component crate under crates/components")
                    .replace('-', "_");
                let self_name = format!("kamino_agent_component_{self_name}");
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

    for plugin in ["klend", "metrics", "portfolio", "store", "terminal"] {
        let crate_dir = format!("crates/plugins/{plugin}");
        let cargo =
            fs::read_to_string(workspace_root().join(&crate_dir).join("Cargo.toml")).unwrap();
        for line in cargo.lines() {
            let line = line.trim();
            if !line.starts_with("kamino-agent-") {
                continue;
            }
            let allowed = line.starts_with("kamino-agent-kernel")
                || line.starts_with("kamino-agent-data")
                || line.starts_with("kamino-agent-component-task-contract");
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
                && !text.contains("impl kamino_agent_kernel::BoundaryValue")
                && !text.contains("impl kamino_agent_kernel::BoundaryData"),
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
        "crates/plugins/klend/src",
        "crates/plugins/metrics/src",
        "crates/plugins/portfolio/src",
        "crates/plugins/store/src",
        "crates/plugins/terminal/src",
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
        2,
        "one authority enum variant plus one StoreBindingTask declaration"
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
        1
    );
}
