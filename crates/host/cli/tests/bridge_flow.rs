mod bridge_support;

#[path = "../src/bridge_cli.rs"]
mod bridge_cli;

use bridge_support::*;
use serde_json::Value;
use uniclaviger_component_bridge_transfer::{ListRoutesInput, ListRoutesOutcome, ListRoutesTask};
use uniclaviger_data::bridge::{BridgeChain, BridgeMode};

fn seed_solana_accounts(h: &BridgeHarness, wallet: &uniclaviger_data::shapes::WalletAddress) {
    let mint = uniclaviger_data::shapes::WalletAddress::parse(USDC_MINT).unwrap();
    h.solana.set_account(&mint, Some(mint_account_value()));
    h.solana.set_account(
        &derive_ata(wallet),
        Some(ata_account_value(wallet, 1_000_000_000)),
    );
}

fn run_argv(h: &mut BridgeHarness, argv: &[String]) -> (u8, String) {
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    match h.run(&refs) {
        bridge_cli::BridgeCliTerminal::Hosted(outcome) => {
            (outcome.exit_code, outcome.rendered.content)
        }
        bridge_cli::BridgeCliTerminal::Exit {
            code,
            stdout,
            stderr,
        } => (code, if stdout.is_empty() { stderr } else { stdout }),
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn four_routes_standard_and_fast_flow_through_quote_prepare_and_burn_simulation() {
    let routes = match ListRoutesTask::new().list_routes(ListRoutesInput::All) {
        ListRoutesOutcome::Routes(routes) => routes,
        ListRoutesOutcome::UnsupportedRoute => panic!("approved routes must be listed"),
    };
    for route in routes {
        for mode in [BridgeMode::Standard, BridgeMode::Fast] {
            let mut h = BridgeHarness::new("flow");
            let source = route.source();
            let destination = route.destination();
            let payer = match source {
                BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
                    h.signer.evm_address().as_str().to_string()
                }
                BridgeChain::SolanaMainnetBeta => {
                    seed_solana_accounts(&h, &h.signer.solana_wallet());
                    h.signer.solana_wallet().as_str().to_string()
                }
            };
            let recipient = match destination {
                BridgeChain::SolanaMainnetBeta => {
                    let wallet = h.signer.solana_wallet();
                    seed_solana_accounts(&h, &wallet);
                    wallet.as_str().to_string()
                }
                BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
                    PAYER_EVM_OTHER.to_string()
                }
            };
            let source_name = source.as_str();
            let destination_name = destination.as_str();
            let mode_name = mode.as_str();
            let tag = format!("{source_name}->{destination_name}/{mode_name}");

            let quote_argv = vec![
                "quote".to_string(),
                "--source".to_string(),
                source_name.to_string(),
                "--destination".to_string(),
                destination_name.to_string(),
                "--amount".to_string(),
                "100".to_string(),
                "--mode".to_string(),
                mode_name.to_string(),
                "--json".to_string(),
            ];
            let (code, output) = run_argv(&mut h, &quote_argv);
            assert_eq!(code, 0, "{tag}: {output}");
            let value: Value = serde_json::from_str(&output).unwrap();
            assert_eq!(value["schemaVersion"], "bridge-output/v1", "{tag}");
            assert_eq!(value["command"], "quote", "{tag}");
            assert_eq!(value["route"]["source"], source_name, "{tag}");
            assert_eq!(value["route"]["destination"], destination_name, "{tag}");
            assert_eq!(value["mode"], mode_name, "{tag}");
            assert_eq!(value["amount"], "100.000000", "{tag}");
            assert!(value["quote"]["protocolFee"]["kind"] == "known", "{tag}");
            assert!(value["quote"]["minReceived"].is_string(), "{tag}");
            assert_eq!(h.signer.stats().sign_calls, 0, "{tag}");

            let prepare_argv = vec![
                "prepare".to_string(),
                "--source".to_string(),
                source_name.to_string(),
                "--destination".to_string(),
                destination_name.to_string(),
                "--payer".to_string(),
                payer.clone(),
                "--recipient".to_string(),
                recipient.clone(),
                "--amount".to_string(),
                "100".to_string(),
                "--fee-bound".to_string(),
                "0.5".to_string(),
                "--mode".to_string(),
                mode_name.to_string(),
                "--json".to_string(),
            ];
            let (code, output) = run_argv(&mut h, &prepare_argv);
            assert_eq!(code, 0, "{tag}: {output}");
            let value: Value = serde_json::from_str(&output).unwrap();
            assert_eq!(value["command"], "prepare", "{tag}");
            assert!(value["quote"].is_object(), "{tag}");
            assert!(
                value["warnings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| { v.as_str().unwrap_or("").contains("public RPC can see") }),
                "{tag}"
            );

            let burn_argv = vec![
                "burn".to_string(),
                "--source".to_string(),
                source_name.to_string(),
                "--destination".to_string(),
                destination_name.to_string(),
                "--payer".to_string(),
                payer.clone(),
                "--recipient".to_string(),
                recipient.clone(),
                "--amount".to_string(),
                "100".to_string(),
                "--fee-bound".to_string(),
                "0.5".to_string(),
                "--mode".to_string(),
                mode_name.to_string(),
                "--json".to_string(),
            ];
            h.evm.clear_trace();
            h.solana.clear_trace();
            let (code, output) = run_argv(&mut h, &burn_argv);
            assert_eq!(code, 0, "{tag}: {output}");
            let value: Value = serde_json::from_str(&output).unwrap();
            assert_eq!(value["stepResult"], "simulated", "{tag}");
            assert_eq!(value["submitted"], "false", "{tag}");
            assert!(value["confirmationDigest"].is_string(), "{tag}");
            assert_eq!(h.signer.stats().sign_calls, 0, "{tag}");
            assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0, "{tag}");
            assert_eq!(h.solana.count_method("sendTransaction"), 0, "{tag}");
            match source {
                BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
                    assert_eq!(h.evm.count_method("eth_estimateGas"), 1, "{tag}");
                    assert_eq!(h.solana.count_method("simulateTransaction"), 0, "{tag}");
                }
                BridgeChain::SolanaMainnetBeta => {
                    assert_eq!(h.solana.count_method("simulateTransaction"), 1, "{tag}");
                    assert_eq!(h.evm.count_method("eth_estimateGas"), 0, "{tag}");
                }
            }
        }
    }
}

#[test]
fn approve_flow_skips_when_sufficient_and_simulates_exact_spender_when_insufficient() {
    let mut h = BridgeHarness::new("approve-flow");
    let payer = h.signer.evm_address();
    // Default allowance is high: approve is skipped.
    let argv = vec![
        "approve".into(),
        "--source".into(),
        "ethereum-mainnet".into(),
        "--destination".into(),
        "solana-mainnet-beta".into(),
        "--payer".into(),
        payer.as_str().into(),
        "--token".into(),
        "0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48".into(),
        "--spender".into(),
        TOKEN_MESSENGER_EVM.into(),
        "--amount".into(),
        "100".into(),
        "--json".into(),
    ];
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["transferStatus"], "approve_skipped");
    assert_eq!(value["stepResult"], "completed");
    assert!(value["confirmationDigest"].is_null());
    h.signer.assert_zero_contact();

    // Low allowance requires a simulated approve step.
    h.evm.push_on(
        ETH_URL,
        "eth_call",
        rpc::ScriptReply::Result(Value::String(format!("0x{:064x}", 10u64))),
    );
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "simulated");
    assert_eq!(value["transferStatus"], "approve_simulated");
    assert!(value["confirmationDigest"].is_string());
    assert_eq!(h.evm.count_method("eth_estimateGas"), 1);
    assert_eq!(h.signer.stats().sign_calls, 0);
}

#[test]
fn bridge_command_event_reads_runtime_now_once_and_observes_it() {
    let mut h = BridgeHarness::new("bridge-single-now");
    let before = h.clock.reads();
    let argv = vec![
        "quote".to_string(),
        "--source".to_string(),
        "ethereum-mainnet".to_string(),
        "--destination".to_string(),
        "solana-mainnet-beta".to_string(),
        "--amount".to_string(),
        "100".to_string(),
        "--json".to_string(),
    ];
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    assert_eq!(
        h.clock.reads() - before,
        1,
        "one bridge command event reads the runtime clock once"
    );
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["observedAt"], 1_700_000_000_000i64);
}

#[test]
fn bridge_preview_nonce_is_runtime_constructed_from_the_round_timestamp() {
    let mut h = BridgeHarness::new("flow-preview-nonce");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let argv = vec![
        "burn".to_string(),
        "--source".to_string(),
        "ethereum-mainnet".to_string(),
        "--destination".to_string(),
        "solana-mainnet-beta".to_string(),
        "--payer".to_string(),
        h.signer.evm_address().as_str().to_string(),
        "--recipient".to_string(),
        recipient.as_str().to_string(),
        "--amount".to_string(),
        "100".to_string(),
        "--fee-bound".to_string(),
        "0.5".to_string(),
        "--json".to_string(),
    ];
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    let digest = value["confirmationDigest"].as_str().unwrap();
    let preview_text = std::fs::read_to_string(
        h.root
            .path()
            .join("store/bridge-previews/v1")
            .join(format!("{digest}.json")),
    )
    .unwrap();
    let preview: Value = serde_json::from_str(&preview_text).unwrap();
    let nonce = preview["nonce"].as_str().unwrap();
    let parts: Vec<&str> = nonce.split('-').collect();
    assert_eq!(
        parts.len(),
        3,
        "frozen bridge preview nonce format: {nonce}"
    );
    assert_eq!(parts[0], "1700000000000");
    assert!(u64::from_str_radix(parts[1], 16).unwrap() >= 1);
    assert_eq!(parts[2], format!("{:x}", std::process::id()));
    assert_eq!(preview["issuedAt"], 1_700_000_000_000i64);

    // One simulation round reads the pending EVM nonce once through the Host
    // runtime and configures that round's transaction.
    assert_eq!(h.evm.count_method("eth_getTransactionCount"), 1);
    let trace = h.evm.trace();
    let nonce_request = trace
        .iter()
        .find(|entry| entry.method == "eth_getTransactionCount")
        .unwrap();
    assert_eq!(nonce_request.url, ETH_URL);
    assert_eq!(
        nonce_request.params,
        serde_json::json!([h.signer.evm_address().as_str(), "pending"])
    );
}

fn collect_host_sources(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_host_sources(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let relative = path
                .strip_prefix(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            out.push((relative, std::fs::read_to_string(&path).unwrap()));
        }
    }
}

#[test]
fn cli_runtime_owns_bridge_resource_ids_and_single_resend_sequence() {
    let source_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect_host_sources(&source_root, &mut files);
    let runtime = files
        .iter()
        .find(|(name, _)| name == "host/mod.rs")
        .map(|(_, text)| text)
        .expect("CLI runtime source present");
    for expected in [
        "fn bridge_transfer_id(",
        "fn approve_transfer_id(",
        "fn simulated_burn_message_id(",
        "fn event_account_for_transfer(",
        "format!(\"bridge-{}\"",
        "format!(\"approve-{}\"",
        "\"simulated-burn-message\"",
        "\"event-account\"",
    ] {
        assert!(runtime.contains(expected), "runtime missing {expected}");
    }
    let bridge = files
        .iter()
        .find(|(name, _)| name == "host/bridge.rs")
        .map(|(_, text)| text)
        .expect("bridge source present");
    for removed in [
        "fn transfer_id_for_transfer(",
        "fn transfer_id_for_approve(",
        "fn simulated_burn_message_id(",
        "fn event_account_for_transfer(",
        "fn sha256_hex(",
        "fn hex_bytes(",
    ] {
        assert!(!bridge.contains(removed), "bridge still owns {removed}");
    }
    let write = files
        .iter()
        .find(|(name, _)| name == "host/bridge_write.rs")
        .map(|(_, text)| text)
        .expect("bridge write source present");
    assert!(write.contains("RuntimeNow::bridge_transfer_id("));
    assert!(write.contains("RuntimeNow::approve_transfer_id("));
    assert!(write.contains("RuntimeNow::simulated_burn_message_id("));
    assert!(write.contains("RuntimeNow::event_account_for_transfer("));
    let read = files
        .iter()
        .find(|(name, _)| name == "host/bridge_read.rs")
        .map(|(_, text)| text)
        .expect("bridge read source present");
    assert!(read.contains("RuntimeNow::bridge_transfer_id("));
    assert!(read.contains("RuntimeNow::approve_transfer_id("));
    let execution = files
        .iter()
        .find(|(name, _)| name == "host/tasks/execution.rs")
        .map(|(_, text)| text)
        .expect("position execution source present");
    assert!(execution.contains("fn has_resend_budget(&self) -> bool {"));
    assert!(execution.contains("fn take_resend_sequence(&mut self) {"));
    assert_eq!(execution.matches("self.resends += 1").count(), 1);
    assert_eq!(
        execution
            .matches("self.delivery.take_resend_sequence();")
            .count(),
        1
    );
    assert!(!execution.contains("fn signature_status("));
    assert!(!execution.contains("fn resend("));
}

#[test]
fn bridge_resource_ids_are_runtime_issued_and_stable() {
    fn burn_output(prefix: &str) -> Value {
        let mut h = BridgeHarness::new(prefix);
        let recipient = h.signer.solana_wallet();
        seed_solana_accounts(&h, &recipient);
        let argv = vec![
            "burn".to_string(),
            "--source".to_string(),
            "ethereum-mainnet".to_string(),
            "--destination".to_string(),
            "solana-mainnet-beta".to_string(),
            "--payer".to_string(),
            h.signer.evm_address().as_str().to_string(),
            "--recipient".to_string(),
            recipient.as_str().to_string(),
            "--amount".to_string(),
            "100".to_string(),
            "--fee-bound".to_string(),
            "0.5".to_string(),
            "--json".to_string(),
        ];
        let (code, output) = run_argv(&mut h, &argv);
        assert_eq!(code, 0, "{output}");
        serde_json::from_str(&output).unwrap()
    }
    let first = burn_output("flow-resource-ids-a");
    let second = burn_output("flow-resource-ids-b");
    let transfer_id = first["transferId"].as_str().unwrap();
    assert!(transfer_id.starts_with("bridge-"));
    assert_eq!(transfer_id.len(), 7 + 40);
    assert!(
        transfer_id[7..]
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    );
    let message_id = first["messageId"].as_str().unwrap();
    assert_eq!(message_id.len(), 64);
    assert!(message_id.bytes().any(|byte| byte != b'0'));
    assert_eq!(first["transferId"], second["transferId"]);
    assert_eq!(first["messageId"], second["messageId"]);
}
