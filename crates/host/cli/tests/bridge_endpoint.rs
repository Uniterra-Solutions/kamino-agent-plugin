mod bridge_support;

#[path = "../src/bridge_cli.rs"]
mod bridge_cli;

use std::time::Duration;

use bridge_support::*;
use serde_json::Value;
use uniclaviger_data::shapes::WalletAddress;
use uniclaviger_host::HostRetryPolicy;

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

fn seed_solana(h: &BridgeHarness, wallet: &WalletAddress) {
    let mint = WalletAddress::parse(USDC_MINT).unwrap();
    h.solana.set_account(&mint, Some(mint_account_value()));
    h.solana.set_account(
        &derive_ata(wallet),
        Some(ata_account_value(wallet, 1_000_000_000)),
    );
}

#[test]
fn network_specific_flag_env_default_precedence_and_first_nonblank_rejects() {
    let mut h = BridgeHarness::new("endpoint-precedence");
    // Valid flag wins over an invalid nonblank env candidate.
    let (code, output) = run_env(
        &mut h,
        &["routes", "--ethereum-rpc-url", ETH_URL],
        Some("not a url"),
        Some(ARB_URL),
        Some(IRIS_URL),
    );
    assert_eq!(code, 0, "{output}");
    // An invalid nonblank flag never falls back to a valid env or default.
    for (argv, expected) in [
        (
            vec!["routes", "--ethereum-rpc-url", "ftp://bad.invalid/rpc"],
            "invalid Ethereum RPC URL",
        ),
        (
            vec!["routes", "--arbitrum-rpc-url", "not-a-url"],
            "invalid Arbitrum RPC URL",
        ),
        (
            vec!["routes", "--iris-url", "https://bad.invalid#fragment"],
            "invalid Iris URL",
        ),
    ] {
        let (code, output) = run_env(&mut h, &argv, Some(ETH_URL), Some(ARB_URL), Some(IRIS_URL));
        assert_eq!(code, 2, "{argv:?}: {output}");
        assert_eq!(output, expected);
    }
    // Each env layer independently rejects its first nonblank invalid value.
    for (eth, arb, iris, expected) in [
        (
            Some("bad eth"),
            Some(ARB_URL),
            Some(IRIS_URL),
            "invalid Ethereum RPC URL",
        ),
        (
            Some(ETH_URL),
            Some("bad arb"),
            Some(IRIS_URL),
            "invalid Arbitrum RPC URL",
        ),
        (
            Some(ETH_URL),
            Some(ARB_URL),
            Some("bad iris"),
            "invalid Iris URL",
        ),
    ] {
        let (code, output) = run_env(&mut h, &["routes"], eth, arb, iris);
        assert_eq!(code, 2);
        assert_eq!(output, expected);
    }
    // Blank candidates are skipped and do not fail parsing.
    let (code, output) = run_env(&mut h, &["routes"], Some("   "), Some(""), Some(" \t "));
    assert_eq!(code, 0, "{output}");
    // Generic Solana aliases and config files are not bridge endpoints.
    for argv in [
        vec!["routes", "--rpc-url", "https://solana.invalid/rpc"],
        vec!["routes", "--solana-rpc-url", "https://solana.invalid/rpc"],
        vec!["routes", "--config", "default"],
        vec!["routes", "--network", "mainnet-beta"],
    ] {
        let (code, _) = run_env(&mut h, &argv, Some(ETH_URL), Some(ARB_URL), Some(IRIS_URL));
        assert_eq!(code, 2, "{argv:?}");
    }
    h.evm.clear_trace();
    h.solana.clear_trace();
    h.signer.assert_zero_contact();

    // A selected Iris endpoint is used directly for every Iris request and
    // never borrows Ethereum, Arbitrum or Solana settings.
    let mut isolated = BridgeHarness::new("endpoint-iris-isolation");
    let custom_iris = "https://bridge-iris-selected.invalid/base";
    let custom_solana = "https://bridge-solana-other.invalid/rpc";
    isolated.sol_url = custom_solana.to_string();
    let (code, output) = run_env(
        &mut isolated,
        &[
            "quote",
            "--source",
            "ethereum-mainnet",
            "--destination",
            "solana-mainnet-beta",
            "--amount",
            "100",
            "--mode",
            "fast",
            "--json",
        ],
        Some(ETH_URL),
        Some(ARB_URL),
        Some(custom_iris),
    );
    assert_eq!(code, 0, "{output}");
    let iris_trace = isolated.iris.trace();
    assert!(!iris_trace.is_empty());
    for url in &iris_trace {
        assert!(url.starts_with(custom_iris), "unexpected Iris URL {url}");
        assert!(!url.starts_with(ETH_URL));
        assert!(!url.starts_with(ARB_URL));
        assert!(!url.starts_with(custom_solana));
    }
    for entry in isolated.evm.trace() {
        assert_ne!(entry.url, custom_iris);
    }
    for entry in isolated.solana.trace() {
        assert_eq!(entry.url, custom_solana);
        assert_ne!(entry.url, custom_iris);
    }
    isolated.signer.assert_zero_contact();

    // A first non-blank invalid Iris flag or env candidate rejects with zero
    // external I/O, never falling back to another layer or another network.
    let base = [
        "quote",
        "--source",
        "ethereum-mainnet",
        "--destination",
        "solana-mainnet-beta",
        "--amount",
        "100",
    ];
    for (extra, env_iris) in [
        (
            Some(["--iris-url", "https://bad.invalid#fragment"]),
            Some(IRIS_URL),
        ),
        (None, Some("not-a-url")),
    ] {
        let mut h = BridgeHarness::new("endpoint-iris-invalid-zero-io");
        let mut argv: Vec<&str> = base.to_vec();
        if let Some(extra) = extra {
            argv.extend_from_slice(&extra);
        }
        let (code, output) = run_env(&mut h, &argv, Some(ETH_URL), Some(ARB_URL), env_iris);
        assert_eq!(code, 2, "{argv:?}: {output}");
        assert_eq!(output, "invalid Iris URL");
        assert!(h.iris.trace().is_empty());
        assert!(h.evm.trace().is_empty());
        assert!(h.solana.trace().is_empty());
        h.signer.assert_zero_contact();
    }
}

#[test]
fn evm_endpoints_are_independent_profiles_and_never_reuse_solana_settings() {
    let mut h = BridgeHarness::new("endpoint-profiles");
    let custom_solana = "https://bridge-solana-only.invalid/rpc";
    h.sol_url = custom_solana.to_string();
    // Solana -> Arbitrum quote uses only the Arbitrum endpoint for EVM calls and the Solana endpoint for Solana reads.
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
            "--mode",
            "fast",
            "--json",
        ],
        Some("https://bridge-eth-not-selected.invalid/rpc"),
        Some(ARB_URL),
        Some(IRIS_URL),
    );
    assert_eq!(code, 0, "{output}");
    let trace = h.evm.trace();
    assert!(!trace.is_empty());
    for entry in &trace {
        assert_eq!(
            entry.url, ARB_URL,
            "EVM call escaped the Arbitrum profile endpoint"
        );
        assert_ne!(entry.url, custom_solana);
        assert_ne!(entry.url, "https://bridge-eth-not-selected.invalid/rpc");
    }
    let sol_trace = h.solana.trace();
    assert!(!sol_trace.is_empty());
    for entry in &sol_trace {
        assert_eq!(entry.url, custom_solana);
    }
    // Invalid Arbitrum env rejects even for an Ethereum-source command; no
    // silent fallback to another network or default is permitted.
    let mut h = BridgeHarness::new("endpoint-independent");
    let (code, output) = run_env(
        &mut h,
        &[
            "quote",
            "--source",
            "ethereum-mainnet",
            "--destination",
            "solana-mainnet-beta",
            "--amount",
            "100",
            "--json",
        ],
        Some(ETH_URL),
        Some("not-a-url"),
        Some(IRIS_URL),
    );
    assert_eq!(code, 2, "{output}");
    assert_eq!(output, "invalid Arbitrum RPC URL");
    assert!(h.evm.trace().is_empty());
    assert!(h.solana.trace().is_empty());
    assert!(h.iris.trace().is_empty());
    h.signer.assert_zero_contact();
}

#[test]
fn wrong_chain_id_and_rate_limit_fail_closed_and_preserve_network_progress() {
    let mut h = BridgeHarness::new("endpoint-wrong-chain");
    let recipient = h.signer.solana_wallet();
    seed_solana(&h, &recipient);
    let payer = h.signer.evm_address();
    h.evm.push_on(
        ETH_URL,
        "eth_chainId",
        rpc::ScriptReply::Result(Value::String("0x2".to_string())),
    );
    let argv = vec![
        "burn".into(),
        "--source".into(),
        "ethereum-mainnet".into(),
        "--destination".into(),
        "solana-mainnet-beta".into(),
        "--payer".into(),
        payer.as_str().into(),
        "--recipient".into(),
        recipient.as_str().into(),
        "--amount".into(),
        "100".into(),
        "--fee-bound".into(),
        "0.5".into(),
        "--json".into(),
    ];
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    let (code, output) = run_env(&mut h, &refs, Some(ETH_URL), Some(ARB_URL), Some(IRIS_URL));
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "failed");
    assert_eq!(value["submitted"], "false");
    assert_eq!(value["error"]["code"], "wrong_chain");
    assert!(value["confirmationDigest"].is_null());
    assert_eq!(h.evm.count_method("eth_estimateGas"), 0);
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
    h.signer.assert_zero_contact();

    // Rate limited simulation reports the affected network and preserves the
    // request facts without contacting the signer or retrying the simulation.
    let mut h = BridgeHarness::new("endpoint-rate-limit");
    let recipient = h.signer.solana_wallet();
    seed_solana(&h, &recipient);
    let payer = h.signer.evm_address();
    h.evm.push_on(
        ETH_URL,
        "eth_estimateGas",
        rpc::ScriptReply::http(429, "{}"),
    );
    let argv = vec![
        "burn".into(),
        "--source".into(),
        "ethereum-mainnet".into(),
        "--destination".into(),
        "solana-mainnet-beta".into(),
        "--payer".into(),
        payer.as_str().into(),
        "--recipient".into(),
        recipient.as_str().into(),
        "--amount".into(),
        "100".into(),
        "--fee-bound".into(),
        "0.5".into(),
        "--json".into(),
    ];
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    let (code, output) = run_env(&mut h, &refs, Some(ETH_URL), Some(ARB_URL), Some(IRIS_URL));
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["error"]["code"], "rate_limited");
    assert_eq!(value["error"]["retryable"], true);
    assert_eq!(value["route"]["source"], "ethereum-mainnet");
    assert_eq!(value["amount"], "100.000000");
    assert_eq!(h.evm.count_method("eth_estimateGas"), 1);
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
    h.signer.assert_zero_contact();
}

#[test]
fn host_evm_retry_table_retries_only_transient_result_classes() {
    let quote_argv = [
        "quote",
        "--source",
        "ethereum-mainnet",
        "--destination",
        "solana-mainnet-beta",
        "--amount",
        "100",
        "--json",
    ];
    for (label, reply) in [
        ("rate-limited", rpc::ScriptReply::http(429, "{}")),
        ("server-error", rpc::ScriptReply::http(503, "{}")),
        ("timeout", rpc::ScriptReply::Timeout),
        ("connection-failed", rpc::ScriptReply::ConnectionFailed),
        ("connection-reset", rpc::ScriptReply::ConnectionReset),
    ] {
        let mut h = BridgeHarness::new(&format!("endpoint-evm-retry-{label}"));
        h.config.retry_policy =
            HostRetryPolicy::new(3, Duration::from_millis(100), Duration::from_secs(1));
        h.evm
            .push_on(ETH_URL, "eth_getBlockByNumber", reply.clone());
        let (code, output) = run_env(
            &mut h,
            &quote_argv,
            Some(ETH_URL),
            Some(ARB_URL),
            Some(IRIS_URL),
        );
        assert_eq!(code, 0, "{label}: {output}");
        // Two fee reads: the first retries once after the scripted transient
        // failure, so three same-endpoint attempts and one bounded backoff.
        assert_eq!(
            h.evm.count_method("eth_getBlockByNumber"),
            3,
            "{label}: {output}"
        );
        assert_eq!(h.sleeper.count(), 1, "{label}");
        assert_eq!(h.sleeper.sleeps()[0], Duration::from_millis(100));
        h.signer.assert_zero_contact();
    }
    for (label, reply) in [
        ("http-rejected", rpc::ScriptReply::http(403, "{}")),
        (
            "json-rpc-error",
            rpc::ScriptReply::error(-32_005, "rate limited"),
        ),
        ("malformed", rpc::ScriptReply::http(200, "not json")),
    ] {
        let mut h = BridgeHarness::new(&format!("endpoint-evm-stop-{label}"));
        h.config.retry_policy =
            HostRetryPolicy::new(3, Duration::from_millis(100), Duration::from_secs(1));
        h.evm
            .push_on(ETH_URL, "eth_getBlockByNumber", reply.clone());
        let (code, output) = run_env(
            &mut h,
            &quote_argv,
            Some(ETH_URL),
            Some(ARB_URL),
            Some(IRIS_URL),
        );
        assert_eq!(code, 0, "{label}: {output}");
        // Two fee reads, no retry: the scripted reply is consumed once and the
        // second read uses the default success response.
        assert_eq!(
            h.evm.count_method("eth_getBlockByNumber"),
            2,
            "{label}: {output}"
        );
        assert_eq!(h.sleeper.count(), 0, "{label}");
        h.signer.assert_zero_contact();
    }
    let mut h = BridgeHarness::new("endpoint-evm-stop-wrong-network");
    h.config.retry_policy =
        HostRetryPolicy::new(3, Duration::from_millis(100), Duration::from_secs(1));
    h.evm.push_on(
        ETH_URL,
        "eth_chainId",
        rpc::ScriptReply::Result(Value::String("0x2".to_string())),
    );
    let (code, output) = run_env(
        &mut h,
        &quote_argv,
        Some(ETH_URL),
        Some(ARB_URL),
        Some(IRIS_URL),
    );
    assert_eq!(code, 0, "{output}");
    assert_eq!(h.evm.count_method("eth_chainId"), 2);
    assert_eq!(h.sleeper.count(), 0);
    h.signer.assert_zero_contact();
}

#[test]
fn bounded_host_retry_recovers_transient_read_rate_limit() {
    let mut h = BridgeHarness::new("endpoint-retry");
    h.config.retry_policy =
        HostRetryPolicy::new(3, Duration::from_millis(100), Duration::from_secs(1));
    h.evm.push_on(
        ETH_URL,
        "eth_getBlockByNumber",
        rpc::ScriptReply::http(429, "{}"),
    );
    let (code, output) = run_env(
        &mut h,
        &[
            "quote",
            "--source",
            "ethereum-mainnet",
            "--destination",
            "solana-mainnet-beta",
            "--amount",
            "100",
            "--json",
        ],
        Some(ETH_URL),
        Some(ARB_URL),
        Some(IRIS_URL),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert!(value["quote"]["sourceNativeFee"]["kind"] == "known");
    assert_eq!(h.evm.count_method("eth_getBlockByNumber"), 3);
    assert_eq!(h.sleeper.count(), 1);
    assert_eq!(h.sleeper.sleeps()[0], Duration::from_millis(100));
    h.signer.assert_zero_contact();
}
