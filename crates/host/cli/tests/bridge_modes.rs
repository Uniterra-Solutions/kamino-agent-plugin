mod bridge_support;

#[path = "../src/bridge_cli.rs"]
mod bridge_cli;

use bridge_support::*;
use serde_json::Value;
use uniclaviger_data::shapes::WalletAddress;

fn prepare_solana_recipient(h: &BridgeHarness) -> WalletAddress {
    let recipient = h.signer.solana_wallet();
    let mint = WalletAddress::parse(USDC_MINT).unwrap();
    h.solana.set_account(&mint, Some(mint_account_value()));
    h.solana.set_account(
        &derive_ata(&recipient),
        Some(ata_account_value(&recipient, 1_000_000_000)),
    );
    recipient
}

fn burn_argv(h: &BridgeHarness, recipient: &WalletAddress, extra: &[&str]) -> Vec<String> {
    let payer = h.signer.evm_address();
    let mut argv = vec![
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
    argv.extend(extra.iter().map(|arg| arg.to_string()));
    argv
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
fn default_and_simulate_only_are_identical_zero_effect_simulations() {
    for extra in [Vec::<&str>::new(), vec!["--simulate-only"]] {
        let mut h = BridgeHarness::new("modes");
        let recipient = prepare_solana_recipient(&h);
        let argv = burn_argv(&h, &recipient, &extra);
        let (code, output) = run_argv(&mut h, &argv);
        assert_eq!(code, 0, "{output}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["stepResult"], "simulated");
        assert_eq!(value["submitted"], "false");
        assert_eq!(value["transferStatus"], "burn_simulated");
        assert!(value["confirmationDigest"].is_string());
        assert!(value["expiresAt"].is_number());
        assert!(value["error"].is_null());
        assert_eq!(h.evm.count_method("eth_estimateGas"), 1);
        assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
        assert_eq!(h.evm.count_method("eth_getTransactionReceipt"), 0);
        assert_eq!(h.signer.stats().identity_calls, 0);
        assert_eq!(h.signer.stats().sign_calls, 0);
        assert_eq!(h.solana.count_method("getSignatureStatuses"), 0);
    }
}

#[test]
fn execute_requires_both_flags_digest_and_explicit_authorization() {
    let mut h = BridgeHarness::new("mode-syntax");
    let recipient = prepare_solana_recipient(&h);
    for extra in [
        vec!["--execute"],
        vec!["--execute", "--confirm-digest", "abcd"],
        vec![
            "--simulate-only",
            "--execute",
            "--confirm-digest",
            &"ab".repeat(32)[..],
        ],
        vec!["--yes"],
        vec!["--confirm"],
        vec!["--from-stdin"],
        vec!["--confirm-from-env"],
    ] {
        let argv = burn_argv(&h, &recipient, &extra);
        let (code, output) = run_argv(&mut h, &argv);
        assert_eq!(code, 2, "extra {extra:?} output {output}");
        assert!(!output.contains("Schema version"));
    }
    h.signer.assert_zero_contact();
    assert_eq!(h.evm.trace().len(), 0);
}

#[test]
fn execute_with_missing_wrong_or_stale_preview_is_refused_before_signer() {
    let mut h = BridgeHarness::new("mode-refuse");
    let recipient = prepare_solana_recipient(&h);
    let wrong_digest = "ab".repeat(32);
    let argv = burn_argv(
        &h,
        &recipient,
        &["--execute", "--confirm-digest", &wrong_digest],
    );
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "refused");
    assert_eq!(value["submitted"], "false");
    assert_eq!(value["error"]["code"], "execution_disabled");
    assert!(value["confirmationDigest"].is_null());
    h.signer.assert_zero_contact();
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
    assert_eq!(h.evm.count_method("eth_estimateGas"), 0);
}

#[test]
fn business_failures_exit_one_and_syntax_exits_two_on_stderr_only() {
    let mut h = BridgeHarness::new("mode-exit");
    let (code, output) = run_argv(
        &mut h,
        &["quote".into(), "--source".into(), "devnet".into()],
    );
    assert_eq!(code, 2);
    assert!(!output.contains("bridge-output/v1"));
    // Missing ATA fails before any burn simulation or signer contact.
    let payer = h.signer.evm_address();
    let missing_recipient =
        WalletAddress::parse("4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a").unwrap();
    let mint = WalletAddress::parse(USDC_MINT).unwrap();
    h.solana.set_account(&mint, Some(mint_account_value()));
    let argv = vec![
        "burn".into(),
        "--source".into(),
        "ethereum-mainnet".into(),
        "--destination".into(),
        "solana-mainnet-beta".into(),
        "--payer".into(),
        payer.as_str().into(),
        "--recipient".into(),
        missing_recipient.as_str().into(),
        "--amount".into(),
        "100".into(),
        "--fee-bound".into(),
        "0.5".into(),
        "--json".into(),
    ];
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["error"]["code"], "missing_ata");
    h.signer.assert_zero_contact();
    assert_eq!(h.evm.trace().len(), 0);
}
