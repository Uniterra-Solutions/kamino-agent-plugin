//! I11 R20 offline compatibility and bridge boundary suite.
//!
//! Runs the real bridge CLI wiring with scripted transports/fake signer for
//! bridge positive/negative cases, verifies EVM endpoint isolation from
//! Solana settings, scans bridge output and persisted store data for secrets,
//! and exercises the unchanged old binding/view/query/position CLI surface
//! through the real binary without network, real keys, or a keychain.

mod bridge_support;

#[path = "../src/bridge_cli.rs"]
mod bridge_cli;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use bridge_support::*;
use serde_json::Value;
use uniclaviger_data::bridge::{
    BRIDGE_OUTPUT_SCHEMA_VERSION, BridgeChain, BridgeTransferId, FrozenSignedBytes, MessageId,
};
use uniclaviger_data::shapes::WalletAddress;
use uniclaviger_data::write::MessageDigest;
use uniclaviger_store::{BridgePreviewTask, BridgeRecordTask, LegacyCleanupPermission};
use uniclaviger_terminal::{
    BridgeExecutionMode, BridgeParseOutcome, PositionParseOutcome, parse_bridge_argv,
    parse_position_argv,
};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempConfig {
    path: PathBuf,
}

impl TempConfig {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "uniclaviger-i11-compat-{label}-{}-{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("temp config dir");
        Self { path }
    }
}

impl Drop for TempConfig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_files(&path, out);
            } else if path.is_file() {
                out.push(path);
            }
        }
    }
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

fn run_env(
    h: &mut BridgeHarness,
    argv: &[&str],
    eth_env: Option<&str>,
    arb_env: Option<&str>,
    iris_env: Option<&str>,
) -> (u8, String) {
    match h.run_env(argv, eth_env, arb_env, iris_env) {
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

fn execute_with_digest(mut argv: Vec<String>, digest: &str) -> Vec<String> {
    argv.push("--execute".into());
    argv.push("--confirm-digest".into());
    argv.push(digest.to_string());
    argv
}

fn seed_solana_accounts(h: &BridgeHarness, wallet: &WalletAddress) {
    let mint = WalletAddress::parse(USDC_MINT).unwrap();
    h.solana.set_account(&mint, Some(mint_account_value()));
    h.solana.set_account(
        &derive_ata(wallet),
        Some(ata_account_value(wallet, 1_000_000_000)),
    );
}

fn run_binary(config_root: &Path, args: &[&str], stdin: Option<&str>) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_uniclaviger"));
    command
        .args(args)
        .env("XDG_CONFIG_HOME", config_root)
        .env("HOME", config_root)
        .env_remove("UNICLAVIGER_RPC_URL")
        .env_remove("UNICLAVIGER_PORTFOLIO_URL")
        .env_remove("UNICLAVIGER_METRICS_URL")
        .env_remove("UNICLAVIGER_ETHEREUM_RPC_URL")
        .env_remove("UNICLAVIGER_ARBITRUM_RPC_URL")
        .env_remove("UNICLAVIGER_IRIS_URL")
        .env_remove("UNICLAVIGER_SIGNER_SOCKET")
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn uniclaviger");
    if let Some(input) = stdin {
        child
            .stdin
            .as_mut()
            .expect("stdin pipe")
            .write_all(input.as_bytes())
            .expect("write stdin");
    }
    child.wait_with_output().expect("wait uniclaviger")
}

#[test]
fn old_binding_query_position_and_help_commands_remain_unchanged_offline() {
    let temp = TempConfig::new("old-cli");

    // Version and root help remain the old read-only/position surface; bridge
    // help is its own documented entry.
    let version = run_binary(&temp.path, &["--version"], None);
    assert!(version.status.success());
    assert!(String::from_utf8_lossy(&version.stdout).contains("uniclaviger "));
    let help = run_binary(&temp.path, &["--help"], None);
    assert!(help.status.success());
    let help_text = String::from_utf8_lossy(&help.stdout);
    for command in [
        "bind",
        "view",
        "show",
        "unbind",
        "clear",
        "query",
        "deposit-collateral",
        "withdraw-collateral",
        "repay",
        "borrow",
    ] {
        assert!(help_text.contains(command), "root help missing {command}");
    }
    let bridge_help = run_binary(&temp.path, &["routes", "--help"], None);
    assert!(bridge_help.status.success());
    let bridge_help_text = String::from_utf8_lossy(&bridge_help.stdout);
    assert!(bridge_help_text.contains(
        "usage: uniclaviger <routes|quote|prepare|approve|burn|status|resume|reattest|receive>"
    ));
    assert!(bridge_help_text.contains("--ethereum-rpc-url"));
    assert!(bridge_help_text.contains("--iris-url"));
    assert!(bridge_help_text.contains("public RPC"));

    // Binding/view/unbind remain local, offline, public-address-only.
    let wallet = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
    let bind = run_binary(
        &temp.path,
        &[
            "bind",
            "--network",
            "mainnet-beta",
            "--config",
            "default",
            "--json",
        ],
        Some(&format!("{wallet}\n")),
    );
    assert!(
        bind.status.success(),
        "{}",
        String::from_utf8_lossy(&bind.stderr)
    );
    let bind_json: Value = serde_json::from_slice(&bind.stdout).expect("bind JSON");
    assert_eq!(bind_json["binding"]["wallet"], wallet);
    assert_eq!(bind_json["binding"]["state"], "bound");

    let view = run_binary(
        &temp.path,
        &[
            "view",
            "--network",
            "mainnet-beta",
            "--config",
            "default",
            "--json",
        ],
        None,
    );
    assert!(view.status.success());
    let view_json: Value = serde_json::from_slice(&view.stdout).expect("view JSON");
    assert_eq!(view_json["command"], "view_binding");
    assert_eq!(view_json["binding"]["wallet"], wallet);

    // Query on a non-mainnet scope with a local binding fails before any
    // source request, unchanged.
    let bind_devnet = run_binary(
        &temp.path,
        &[
            "bind",
            "--network",
            "devnet",
            "--config",
            "default",
            "--json",
        ],
        Some(&format!("{wallet}\n")),
    );
    assert!(bind_devnet.status.success());
    let devnet = run_binary(
        &temp.path,
        &[
            "query",
            "--network",
            "devnet",
            "--config",
            "default",
            "--json",
        ],
        None,
    );
    assert_eq!(devnet.status.code(), Some(1));
    let devnet_json: Value = serde_json::from_slice(&devnet.stdout).expect("devnet report");
    assert_eq!(devnet_json["status"], "error");
    assert_eq!(devnet_json["issues"][0]["code"], "unsupported_network");

    let unbind = run_binary(
        &temp.path,
        &[
            "unbind",
            "--network",
            "mainnet-beta",
            "--config",
            "default",
            "--json",
        ],
        None,
    );
    assert!(unbind.status.success());
    let unbind_json: Value = serde_json::from_slice(&unbind.stdout).expect("unbind JSON");
    assert_eq!(unbind_json["binding"]["state"], "cleared");

    // Old position commands still parse with the same rules and reject the old
    // authorization/removed flags; read-only commands still reject write flags.
    let market = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
    let reserve = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";
    let old_ok = vec![
        "repay".to_string(),
        "--market".to_string(),
        market.to_string(),
        "--reserve".to_string(),
        reserve.to_string(),
        "--liquidity-base-units".to_string(),
        "40".to_string(),
        "--network".to_string(),
        "mainnet-beta".to_string(),
    ];
    assert!(matches!(
        parse_position_argv(&old_ok, None, None),
        PositionParseOutcome::Parsed(_)
    ));
    for argv in [
        vec!["repay", "--all"],
        vec!["repay", "--yes"],
        vec!["borrow", "--confirm-digest", &"ab".repeat(32)[..]],
        vec!["deposit-collateral", "--execute"],
    ] {
        let owned: Vec<String> = argv.iter().map(|value| (*value).to_string()).collect();
        assert!(
            matches!(
                parse_position_argv(&owned, None, None),
                PositionParseOutcome::Syntax(_)
            ),
            "old position syntax must stay rejected: {argv:?}"
        );
        assert_eq!(parse_position_argv(&owned, None, None).exit_code(), 2);
    }
    let read_only_with_write =
        run_binary(&temp.path, &["view", "--market", market, "--json"], None);
    assert_eq!(read_only_with_write.status.code(), Some(2));
    assert!(read_only_with_write.stdout.is_empty());
    assert!(!read_only_with_write.stderr.is_empty());

    // Old tx-output/v2 schema and contract fixture remain unchanged.
    let position_schema: Value = serde_json::from_str(
        &fs::read_to_string(workspace_root().join("contracts/position/tx-output-v2.schema.json"))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        position_schema["properties"]["schemaVersion"]["const"],
        "tx-output/v2"
    );
    assert_eq!(
        position_schema["properties"]["status"]["enum"],
        serde_json::json!([
            "simulated",
            "confirmed",
            "refused",
            "simulation_failed",
            "needs_preview",
            "failed",
            "rejected",
            "unknown"
        ])
    );
    let position_fixture: Value = serde_json::from_str(
        &fs::read_to_string(workspace_root().join("fixtures/transactions/position-output.json"))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(position_fixture["schemaVersion"], "tx-output/v2");
    assert_eq!(position_fixture["command"], "repay");
    assert_eq!(position_fixture["status"], "simulated");
}

#[test]
fn bridge_positive_negative_status_resume_and_mode_contracts() {
    let mut h = BridgeHarness::new("compat-bridge");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let payer = h.signer.evm_address();

    // Read-only routes positive case, bridge-output/v1 only.
    let (code, output) = run_argv(&mut h, &["routes".into(), "--json".into()]);
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["schemaVersion"], BRIDGE_OUTPUT_SCHEMA_VERSION);
    assert_eq!(value["command"], "routes");
    assert_ne!(value["schemaVersion"], "tx-output/v2");

    let burn = vec![
        "burn".to_string(),
        "--source".to_string(),
        "ethereum-mainnet".to_string(),
        "--destination".to_string(),
        "solana-mainnet-beta".to_string(),
        "--payer".to_string(),
        payer.as_str().to_string(),
        "--recipient".to_string(),
        recipient.as_str().to_string(),
        "--amount".to_string(),
        "100".to_string(),
        "--fee-bound".to_string(),
        "0.5".to_string(),
        "--json".to_string(),
    ];
    // Default and --simulate-only: one simulate, zero signer/send/status, no preview read.
    let mut simulate_flag = burn.clone();
    simulate_flag.push("--simulate-only".into());
    for argv in [&burn, &simulate_flag] {
        h.evm.clear_trace();
        h.solana.clear_trace();
        let (code, output) = run_argv(&mut h, argv);
        assert_eq!(code, 0, "{output}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["stepResult"], "simulated");
        assert_eq!(value["submitted"], "false");
        assert_eq!(value["transferStatus"], "burn_simulated");
        assert!(
            value["confirmationDigest"]
                .as_str()
                .is_some_and(|d| d.len() == 64)
        );
        assert!(value["expiresAt"].as_i64().is_some());
        assert_eq!(value["sourceTx"], Value::Null);
        assert!(
            value["missingReasons"]
                .as_array()
                .is_some_and(|items| !items.is_empty())
        );
        assert_eq!(h.signer.stats().identity_calls, 0);
        assert_eq!(h.signer.stats().sign_calls, 0);
        assert_eq!(h.evm.count_method("eth_estimateGas"), 1);
        assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
        assert_eq!(h.solana.count_method("getSignatureStatuses"), 0);
    }
    h.signer.assert_zero_contact();

    // Status/resume work with the signer locked, original previews gone, and
    // never resimulate, sign, or send.
    let (_, output) = run_argv(&mut h, &burn);
    let simulated: Value = serde_json::from_str(&output).unwrap();
    let transfer_id = simulated["transferId"].as_str().unwrap().to_string();
    let digest = simulated["confirmationDigest"]
        .as_str()
        .unwrap()
        .to_string();
    fs::remove_dir_all(h.root.path().join("store/bridge-previews")).ok();
    h.signer
        .set_mode(bridge_support::signer::FakeSignerMode::Locked);
    h.evm.clear_trace();
    h.solana.clear_trace();
    for command in ["status", "resume", "reattest"] {
        let argv = vec![
            command.to_string(),
            "--transfer-id".to_string(),
            transfer_id.clone(),
            "--json".to_string(),
        ];
        let (code, output) = run_argv(&mut h, &argv);
        assert_eq!(code, 0, "{command}: {output}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["transferId"], transfer_id.as_str());
        assert_eq!(value["command"], command);
        assert_eq!(value["confirmationDigest"], Value::Null);
    }
    assert_eq!(h.signer.stats().identity_calls, 0);
    assert_eq!(h.signer.stats().sign_calls, 0);
    assert_eq!(h.evm.count_method("eth_estimateGas"), 0);
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
    assert_eq!(h.solana.count_method("sendTransaction"), 0);

    // Missing Solana recipient ATA fails before any EVM/signer effect, exit 1.
    let mut missing = BridgeHarness::new("compat-missing-ata");
    let missing_recipient =
        WalletAddress::parse("4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a").unwrap();
    let mint = WalletAddress::parse(USDC_MINT).unwrap();
    missing
        .solana
        .set_account(&mint, Some(mint_account_value()));
    let argv = vec![
        "burn".into(),
        "--source".into(),
        "ethereum-mainnet".into(),
        "--destination".into(),
        "solana-mainnet-beta".into(),
        "--payer".into(),
        missing.signer.evm_address().as_str().into(),
        "--recipient".into(),
        missing_recipient.as_str().into(),
        "--amount".into(),
        "100".into(),
        "--fee-bound".into(),
        "0.5".into(),
        "--json".into(),
    ];
    let (code, output) = run_argv(&mut missing, &argv);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "failed");
    assert_eq!(value["submitted"], "false");
    assert_eq!(value["error"]["code"], "missing_ata");
    assert!(value["confirmationDigest"].is_null());
    missing.signer.assert_zero_contact();
    assert!(missing.evm.trace().is_empty());

    // Execute syntax rejects single flags / non-consent options (exit 2,
    // stderr only) and missing preview refuses before signer (exit 1).
    for extra in [
        vec!["--execute"],
        vec!["--confirm-digest", &digest[..]],
        vec![
            "--simulate-only",
            "--execute",
            "--confirm-digest",
            &digest[..],
        ],
        vec!["--yes"],
        vec!["--from-stdin"],
        vec!["--confirm-from-env"],
    ] {
        let mut argv = burn.clone();
        argv.extend(extra.iter().map(|value| (*value).to_string()));
        let (code, output) = run_argv(&mut h, &argv);
        assert_eq!(code, 2, "{extra:?}: {output}");
        assert!(!output.contains("bridge-output/v1"));
    }
    let exec_missing = execute_with_digest(burn.clone(), &"ab".repeat(32));
    let (code, output) = run_argv(&mut h, &exec_missing);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["submitted"], "false");
    assert!(matches!(
        value["error"]["code"].as_str(),
        Some("execution_disabled" | "confirmation_digest_mismatch" | "preview_unavailable")
    ));
    // A fresh mismatched preview may be reported for a new confirmation, but
    // it never authorizes this invocation: zero signer/send/status effect.
    assert_eq!(h.signer.stats().identity_calls, 0);
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
}

#[test]
fn evm_endpoints_never_fall_back_to_solana_settings_and_precedence_holds() {
    let mut h = BridgeHarness::new("compat-endpoint");
    let custom_solana = "https://compat-solana-only.invalid/rpc";
    h.sol_url = custom_solana.to_string();
    h.evm.clear_trace();
    h.solana.clear_trace();
    let (code, output) = run_env(
        &mut h,
        &[
            "quote",
            "--source",
            "solana-mainnet-beta",
            "--destination",
            "arbitrum-one",
            "--amount",
            "100",
            "--json",
        ],
        Some("https://compat-eth-not-used.invalid/rpc"),
        Some(ARB_URL),
        Some(IRIS_URL),
    );
    assert_eq!(code, 0, "{output}");
    let evm_trace = h.evm.trace();
    assert!(!evm_trace.is_empty());
    for entry in evm_trace {
        assert_eq!(entry.url, ARB_URL, "EVM call escaped Arbitrum endpoint");
        assert_ne!(entry.url, custom_solana);
        assert_ne!(entry.url, "https://compat-eth-not-used.invalid/rpc");
    }
    let sol_trace = h.solana.trace();
    assert!(!sol_trace.is_empty());
    for entry in sol_trace {
        assert_eq!(entry.url, custom_solana);
    }
    // First non-blank invalid endpoint rejects without using Solana or default.
    let mut h2 = BridgeHarness::new("compat-endpoint-invalid");
    let (code, output) = run_env(
        &mut h2,
        &["routes"],
        Some("not-a-url"),
        Some(ARB_URL),
        Some(IRIS_URL),
    );
    assert_eq!(code, 2);
    assert_eq!(output, "invalid Ethereum RPC URL");
    assert!(h2.evm.trace().is_empty());
    assert!(h2.solana.trace().is_empty());
    assert!(h2.iris.trace().is_empty());
    // Blank values skip to next layer/default; Solana env does not feed EVM.
    let (code, output) = run_env(
        &mut h2,
        &["routes", "--json"],
        Some("   "),
        Some(""),
        Some("\t"),
    );
    assert_eq!(code, 0, "{output}");
    let parsed = match parse_bridge_argv(&["routes".to_string()], Some("   "), None, None, None) {
        BridgeParseOutcome::Parsed(parsed) => parsed,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        parsed.ethereum_rpc_url(),
        "https://ethereum-rpc.publicnode.com"
    );
    assert_eq!(parsed.arbitrum_rpc_url(), "https://arb1.arbitrum.io/rpc");
    assert_eq!(parsed.iris_url(), "https://iris-api.circle.com");
    for rejected in [
        vec!["routes", "--rpc-url", "https://solana.invalid/rpc"],
        vec!["routes", "--solana-rpc-url", "https://solana.invalid/rpc"],
        vec!["routes", "--config", "default"],
        vec!["routes", "--network", "mainnet-beta"],
    ] {
        let owned: Vec<String> = rejected.iter().map(|value| (*value).to_string()).collect();
        let outcome = parse_bridge_argv(&owned, Some(ETH_URL), Some(ARB_URL), Some(IRIS_URL), None);
        assert!(matches!(outcome, BridgeParseOutcome::Syntax(_)));
    }
    // Bridge write commands default to simulate, never execute without pair.
    let owned = vec![
        "burn".to_string(),
        "--source".to_string(),
        "ethereum-mainnet".to_string(),
        "--destination".to_string(),
        "solana-mainnet-beta".to_string(),
        "--payer".to_string(),
        "0x1111111111111111111111111111111111111111".to_string(),
        "--recipient".to_string(),
        "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r".to_string(),
        "--amount".to_string(),
        "100".to_string(),
        "--fee-bound".to_string(),
        "0.5".to_string(),
    ];
    let parsed = match parse_bridge_argv(&owned, None, None, None, None) {
        BridgeParseOutcome::Parsed(parsed) => parsed,
        other => panic!("{other:?}"),
    };
    assert_eq!(parsed.execution(), BridgeExecutionMode::Simulate);
}

#[test]
#[allow(clippy::too_many_lines)]
fn bridge_output_and_persisted_data_never_contain_secrets_and_event_key_is_ephemeral() {
    // Solana-source burn execute exercises the ephemeral event-account flow.
    let mut h = BridgeHarness::new("compat-secrets");
    let payer_wallet = h.signer.solana_wallet();
    seed_solana_accounts(&h, &payer_wallet);
    // Payer wallet account needs lamports for Solana fee.
    h.solana.set_account(
        &payer_wallet,
        Some(serde_json::json!({
            "lamports": 1_000_000_000u64,
            "owner": "11111111111111111111111111111111111111",
            "data": ["", "base64"],
            "executable": false,
            "rentEpoch": 0u64
        })),
    );
    let raw = build_burn_message(
        BridgeChain::SolanaMainnetBeta,
        BridgeChain::EthereumMainnet,
        100_000_000,
        evm_word(PAYER_EVM_OTHER),
        payer_wallet.bytes(),
        [0x5au8; 32],
        2000,
        2000,
        0,
        500_000,
        400_000_000,
    );
    let message_id = message_id_of(&raw);
    h.solana
        .set_default_account_value(Some(message_sent_account_value(&raw, &payer_wallet)));
    let burn = vec![
        "burn".to_string(),
        "--source".to_string(),
        "solana-mainnet-beta".to_string(),
        "--destination".to_string(),
        "ethereum-mainnet".to_string(),
        "--payer".to_string(),
        payer_wallet.as_str().to_string(),
        "--recipient".to_string(),
        PAYER_EVM_OTHER.to_string(),
        "--amount".to_string(),
        "100".to_string(),
        "--fee-bound".to_string(),
        "0.5".to_string(),
        "--json".to_string(),
    ];
    let (code, sim_output) = run_argv(&mut h, &burn);
    assert_eq!(code, 0, "{sim_output}");
    let sim: Value = serde_json::from_str(&sim_output).unwrap();
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    let transfer_id = BridgeTransferId::parse(sim["transferId"].as_str().unwrap()).unwrap();
    let exec = execute_with_digest(burn, &digest);
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 0, "{output}");
    let done: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(done["stepResult"], "confirmed");
    assert_eq!(done["submitted"], "true");
    assert_eq!(done["messageId"], message_id.to_hex());
    assert_eq!(h.signer.stats().event_allocate_calls, 1);
    assert_eq!(h.signer.stats().event_sign_calls, 1);
    assert_eq!(h.signer.stats().event_wipe_calls, 1);
    assert_eq!(h.signer.stats().event_retire_calls, 0);
    let event_wallet = h.signer.last_event_public_key().unwrap();
    let sent = h.solana.sent_transactions();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0][0], 2);
    // Frozen bytes bind both identities; the event secret never leaks.
    use sha2::{Digest, Sha256};
    let message_offset = 1 + 2 * 64;
    let hash = Sha256::digest(&sent[0][message_offset..]);
    let mut digest_bytes = [0u8; 32];
    digest_bytes.copy_from_slice(&hash);
    let envelope = FrozenSignedBytes::new(
        BridgeChain::SolanaMainnetBeta,
        sent[0].clone(),
        MessageDigest::from_bytes(digest_bytes),
    )
    .unwrap();
    let verified = match uniclaviger_solana_cctp::VerifyFrozenTask::new().run(
        uniclaviger_solana_cctp::VerifyFrozenInput {
            envelope: &envelope,
            expected_signers: &[payer_wallet.clone(), event_wallet.clone()],
        },
    ) {
        uniclaviger_solana_cctp::VerifyFrozenOutcome::Verified(verified) => verified,
        uniclaviger_solana_cctp::VerifyFrozenOutcome::Rejected(error) => {
            panic!("frozen bytes rejected: {error:?}")
        }
    };
    assert_eq!(verified.signatures().len(), 2);
    let event_secret = h.signer.last_event_secret_hex().unwrap();

    // Scan output and every persisted file for secret/sensitive markers.
    let all_output = format!("{sim_output}\n{output}");
    let lowered = all_output.to_ascii_lowercase();
    for marker in [
        event_secret.as_str(),
        "passphrase",
        "private key",
        "secret_key",
        "seed phrase",
        "uniclaviger_signer_socket",
        ".sock",
        "://",
        "signed_transaction",
    ] {
        assert!(!lowered.contains(marker), "bridge output leaked {marker:?}");
    }
    use base64::Engine as _;
    let sent_b64 = base64::engine::general_purpose::STANDARD.encode(&sent[0]);
    let sent_hex = sent[0]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let mut files = Vec::new();
    collect_files(&h.root.path().join("store"), &mut files);
    assert!(!files.is_empty());
    for file in files {
        let text = fs::read_to_string(&file).unwrap_or_default();
        let lower = text.to_ascii_lowercase();
        assert!(
            !text.contains(&event_secret),
            "event secret persisted in {file:?}"
        );
        assert!(
            !text.contains(&sent_b64),
            "complete signed transaction base64 persisted in {file:?}"
        );
        assert!(
            !lower.contains(&sent_hex),
            "complete signed transaction hex persisted in {file:?}"
        );
        for marker in [
            "passphrase",
            "private key",
            "secret_key",
            "seed phrase",
            ".sock",
            "://",
            "eventfrozensignedbytes",
        ] {
            assert!(
                !lower.contains(marker),
                "bridge persisted data leaked {marker:?} in {file:?}"
            );
        }
    }

    // Record/preview separation: immutable digest previews, record pointer only,
    // no secret or complete signed transaction in preview payload.
    let now = h.clock.now();
    let record = match BridgeRecordTask::new(&h.root.store()).load(
        &transfer_id,
        now,
        LegacyCleanupPermission::Permitted,
    ) {
        uniclaviger_data::contracts::ProcessResult::Completed((_, record)) => record,
        other => panic!("record load failed: {other:?}"),
    };
    let current = record
        .burn()
        .current_preview_digest()
        .expect("current pointer");
    assert_eq!(current.to_hex(), digest);
    let preview = match BridgePreviewTask::new(&h.root.store()).load(current, now) {
        uniclaviger_data::contracts::ProcessResult::Completed(preview) => preview,
        other => panic!("preview load failed: {other:?}"),
    };
    assert_eq!(preview.transfer_id(), &transfer_id);
    let payload = String::from_utf8_lossy(preview.canonical_payload()).to_ascii_lowercase();
    assert!(!payload.contains(&event_secret));
    assert!(!payload.contains("event_signature"));
    // Event account public identity/signature are public record facts only.
    let fact = |key: &str| {
        record
            .last_known()
            .iter()
            .find(|fact| fact.key() == key)
            .map(|fact| fact.value().to_string())
    };
    assert_eq!(
        fact("eventAccount"),
        Some(event_wallet.as_str().to_string())
    );
    assert!(fact("eventSignature").is_some());
    assert!(fact("eventAccountDigest").is_some());
    assert!(fact("eventFrozenSignedBytes").is_none());

    // EVM-source burn output/store also stays secret-free.
    let mut evm_h = BridgeHarness::new("compat-secrets-evm");
    let recipient = evm_h.signer.solana_wallet();
    seed_solana_accounts(&evm_h, &recipient);
    let payer = evm_h.signer.evm_address();
    let argv = vec![
        "burn".to_string(),
        "--source".to_string(),
        "ethereum-mainnet".to_string(),
        "--destination".to_string(),
        "solana-mainnet-beta".to_string(),
        "--payer".to_string(),
        payer.as_str().to_string(),
        "--recipient".to_string(),
        recipient.as_str().to_string(),
        "--amount".to_string(),
        "100".to_string(),
        "--fee-bound".to_string(),
        "0.5".to_string(),
        "--json".to_string(),
    ];
    let (code, output) = run_argv(&mut evm_h, &argv);
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "simulated");
    assert_eq!(value["submitted"], "false");
    let mut files = Vec::new();
    collect_files(&evm_h.root.path().join("store"), &mut files);
    for file in files {
        let text = fs::read_to_string(&file)
            .unwrap_or_default()
            .to_ascii_lowercase();
        for marker in ["passphrase", "private key", "secret_key", ".sock", "://"] {
            assert!(!text.contains(marker), "EVM bridge store leaked {marker:?}");
        }
    }
}

#[test]
fn bridge_parser_exposes_no_solana_endpoint_fallback_arguments() {
    // parse_bridge_argv takes only three network-specific env candidates; the
    // Solana env/flag aliases are rejected by the grammar and never appear in
    // help or docs as bridge endpoint keys.
    let help = uniclaviger_terminal::bridge_help_text().to_ascii_lowercase();
    assert!(help.contains("--ethereum-rpc-url"));
    assert!(help.contains("--arbitrum-rpc-url"));
    assert!(help.contains("--iris-url"));
    assert!(help.contains("uniclaviger_rpc_url") && help.contains("do not participate"));
    assert!(help.contains("--rpc-url") && help.contains("do not participate"));
    for argv in [
        vec!["routes", "--rpc-url", "https://solana.invalid"],
        vec!["routes", "--solana-rpc-url", "https://solana.invalid"],
        vec![
            "quote",
            "--source",
            "ethereum-mainnet",
            "--destination",
            "solana-mainnet-beta",
            "--amount",
            "1",
            "--rpc-url",
            "https://solana.invalid",
        ],
    ] {
        let owned: Vec<String> = argv.iter().map(|value| (*value).to_string()).collect();
        let outcome = parse_bridge_argv(&owned, None, None, None, None);
        assert!(matches!(outcome, BridgeParseOutcome::Syntax(_)));
        assert_eq!(outcome.exit_code(), 2);
    }
    // Message id selection is explicit; multiple candidates cannot be guessed
    // by the parser or accepted via an unsupported flag.
    let owned: Vec<String> = [
        "status",
        "--source",
        "ethereum-mainnet",
        "--tx-hash",
        "0x1212121212121212121212121212121212121212121212121212121212121212",
        "--message-id",
        "0303030303030303030303030303030303030303030303030303030303030303",
    ]
    .iter()
    .map(|value| (*value).to_string())
    .collect();
    assert!(matches!(
        parse_bridge_argv(&owned, None, None, None, None),
        BridgeParseOutcome::Parsed(_)
    ));
    let mut mixed = owned.clone();
    mixed.push("--transfer-id".into());
    mixed.push("transfer-0001".into());
    assert!(matches!(
        parse_bridge_argv(&mixed, None, None, None, None),
        BridgeParseOutcome::Syntax(_)
    ));
    let _ =
        MessageId::parse_hex("0303030303030303030303030303030303030303030303030303030303030303")
            .unwrap();
}
