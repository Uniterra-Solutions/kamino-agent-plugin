//! Replay contract tests for real read-only Solana mainnet-beta
//! simulateTransaction captures (success, top-level JSON-RPC error and
//! result.value.err program error) through parse -> bridge Host -> projection.

mod bridge_support;

#[path = "../src/bridge_cli.rs"]
mod bridge_cli;

use bridge_support::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uniclaviger_data::shapes::WalletAddress;
use uniclaviger_tx_submit::{RpcHttpRequest as TxHttpRequest, SolanaRpcTransport};

const FIXTURE_DIR: &str = "fixtures/rpc/solana-bridge-simulate";

fn read_fixture(relative: &str) -> String {
    std::fs::read_to_string(workspace_root().join(FIXTURE_DIR).join(relative))
        .unwrap_or_else(|error| panic!("read {relative}: {error}"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn fixture_manifest() -> Value {
    serde_json::from_str(&read_fixture("manifest.json")).expect("fixture manifest JSON")
}

fn fixture_raw(relative: &str) -> String {
    let manifest = fixture_manifest();
    let entries = manifest["files"].as_array().expect("manifest files");
    let expected = entries
        .iter()
        .find(|entry| entry["path"].as_str() == Some(relative))
        .and_then(|entry| entry["sha256"].as_str())
        .unwrap_or_else(|| panic!("{relative} missing from fixture manifest"));
    let text = read_fixture(relative);
    assert_eq!(
        sha256_hex(text.as_bytes()),
        expected,
        "{relative} sha256 disagrees with manifest"
    );
    text
}

fn seed_solana_payer(h: &BridgeHarness) -> WalletAddress {
    let payer = h.signer.solana_wallet();
    let mint = WalletAddress::parse(USDC_MINT).unwrap();
    h.solana.set_account(&mint, Some(mint_account_value()));
    h.solana.set_account(
        &derive_ata(&payer),
        Some(ata_account_value(&payer, 1_000_000_000)),
    );
    h.solana.set_account(
        &payer,
        Some(json!({
            "lamports": 1_000_000_000u64,
            "owner": "11111111111111111111111111111111",
            "data": ["", "base64"],
            "executable": false,
            "rentEpoch": 0u64
        })),
    );
    payer
}

fn solana_burn_argv(_h: &BridgeHarness, payer: &WalletAddress, amount: &str) -> Vec<String> {
    vec![
        "burn".into(),
        "--source".into(),
        "solana-mainnet-beta".into(),
        "--destination".into(),
        "arbitrum-one".into(),
        "--payer".into(),
        payer.as_str().into(),
        "--recipient".into(),
        PAYER_EVM_OTHER.into(),
        "--amount".into(),
        amount.into(),
        "--fee-bound".into(),
        "0.000000".into(),
        "--mode".into(),
        "standard".into(),
        "--json".into(),
    ]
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
fn fixture_manifest_hashes_and_provenance_are_consistent_and_secret_free() {
    let manifest = fixture_manifest();
    assert_eq!(manifest["secretMaterial"], false);
    assert_eq!(manifest["fixtureSet"], "solana-bridge-simulate");
    assert_eq!(manifest["capture"]["method"], "simulateTransaction");
    assert_eq!(
        manifest["capture"]["genesisHash"],
        "5eykt4UsFv8P8NJdTREpY1vzqKqZKvdpKuc147dw2N9d"
    );
    assert!(
        manifest["capture"]["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|source| source["node"] == "api.mainnet-beta.solana.com")
    );
    assert!(
        manifest["capture"]["sources"]
            .as_array()
            .unwrap()
            .iter()
            .any(|source| source["node"] == "rpc.publicnode.com")
    );
    let files = manifest["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    for entry in files {
        let relative = entry["path"].as_str().unwrap();
        assert_eq!(
            sha256_hex(fixture_raw(relative).as_bytes()),
            entry["sha256"].as_str().unwrap()
        );
    }
    for relative in [
        "raw/simulate-success.json",
        "raw/simulate-program-error.json",
        "raw/simulate-top-level-error.json",
    ] {
        let raw = fixture_raw(relative).to_ascii_lowercase();
        for forbidden in [
            "://",
            "authorization",
            "bearer ",
            "private key",
            "-----begin",
            "passphrase",
            "seed phrase",
            "api_key=",
            "apikey=",
        ] {
            assert!(
                !raw.contains(forbidden),
                "{relative} contains forbidden marker {forbidden:?}"
            );
        }
    }
}

#[test]
fn real_success_capture_replays_through_host_with_two_signature_envelope() {
    let raw = fixture_raw("raw/simulate-success.json");
    let mut h = BridgeHarness::new("sim-replay-success");
    let payer = seed_solana_payer(&h);
    h.solana.push(
        "simulateTransaction",
        rpc::ScriptReply::Http {
            status: 200,
            body: raw,
        },
    );
    let argv = solana_burn_argv(&h, &payer, "0.000001");
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "simulated");
    assert_eq!(value["transferStatus"], "burn_simulated");
    assert_eq!(value["submitted"], "false");
    assert!(value["confirmationDigest"].is_string());
    assert!(value["messageId"].is_string());
    assert!(value.get("diagnostics").is_none());
    assert_eq!(h.solana.count_method("simulateTransaction"), 1);
    assert_eq!(h.solana.count_method("sendTransaction"), 0);
    assert_eq!(h.solana.count_method("getSignatureStatuses"), 0);
    let trace = h.solana.trace();
    let simulate = trace
        .iter()
        .find(|entry| entry.method == "simulateTransaction")
        .expect("simulate request");
    let summary = wire::validate_simulate_envelope(&simulate.params)
        .expect("scripted RPC must accept the corrected two-signature envelope");
    assert_eq!(summary.version, "legacy");
    assert_eq!(summary.signature_count, 2);
    assert_eq!(summary.required_signatures, 2);
    assert_eq!(summary.instruction_count, 1);
}

#[test]
fn real_top_level_rpc_error_replays_to_fixed_error_plus_bounded_diagnostics() {
    let raw = fixture_raw("raw/simulate-top-level-error.json");
    let mut h = BridgeHarness::new("sim-replay-top-error");
    let payer = seed_solana_payer(&h);
    h.solana.push(
        "simulateTransaction",
        rpc::ScriptReply::Http {
            status: 200,
            body: raw,
        },
    );
    let argv = solana_burn_argv(&h, &payer, "0.000001");
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "simulation_failed");
    assert_eq!(value["transferStatus"], "burn_failed");
    assert_eq!(value["submitted"], "false");
    assert!(value["confirmationDigest"].is_null());
    assert!(value["expiresAt"].is_null());
    let error = &value["error"];
    assert_eq!(error["code"], "simulation_failed");
    assert_eq!(error["stage"], "simulate");
    assert_eq!(error["retryable"], false);
    assert_eq!(
        error["nextAction"],
        "fix the Solana request or check the step prerequisites"
    );
    let diagnostics = &value["diagnostics"];
    assert_eq!(diagnostics["category"], "rpc_request_error");
    assert_eq!(diagnostics["rpcErrorCode"], -32602);
    assert_eq!(
        diagnostics["message"],
        "invalid transaction: Transaction failed to sanitize accounts offsets correctly"
    );
    assert!(diagnostics.get("logs").is_none());
    assert!(diagnostics.get("unitsConsumed").is_none());
    assert!(!output.contains("://"));
    assert_eq!(h.signer.stats().sign_calls, 0);
    assert_eq!(h.signer.stats().event_allocate_calls, 0);
    assert_eq!(h.solana.count_method("sendTransaction"), 0);
    assert_eq!(h.solana.count_method("getSignatureStatuses"), 0);
}

#[test]
fn real_program_error_replays_to_precondition_diagnostics_with_fixed_error() {
    let raw = fixture_raw("raw/simulate-program-error.json");
    let mut h = BridgeHarness::new("sim-replay-program-error");
    let payer = seed_solana_payer(&h);
    h.solana.push(
        "simulateTransaction",
        rpc::ScriptReply::Http {
            status: 200,
            body: raw,
        },
    );
    let argv = solana_burn_argv(&h, &payer, "9999999");
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "simulation_failed");
    assert_eq!(value["error"]["code"], "simulation_failed");
    assert_eq!(value["error"]["stage"], "simulate");
    assert_eq!(value["error"]["retryable"], false);
    assert_eq!(
        value["error"]["nextAction"],
        "fix the Solana burn simulation failure before requesting a new preview"
    );
    let diagnostics = &value["diagnostics"];
    assert_eq!(diagnostics["category"], "precondition");
    assert_eq!(
        diagnostics["message"],
        "{\"InstructionError\":[0,{\"Custom\":1}]}"
    );
    assert_eq!(diagnostics["unitsConsumed"], 18500);
    assert_eq!(diagnostics["logs"].as_array().unwrap().len(), 8);
    assert!(
        diagnostics["logs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| line.as_str().unwrap().contains("insufficient funds"))
    );
    assert!(value["confirmationDigest"].is_null());
    assert_eq!(h.signer.stats().sign_calls, 0);
    assert_eq!(h.solana.count_method("sendTransaction"), 0);
    assert_eq!(h.solana.count_method("getSignatureStatuses"), 0);
}

#[test]
fn synthetic_program_rejection_maps_to_program_rejected_diagnostic_category() {
    let mut h = BridgeHarness::new("sim-replay-program-rejected");
    let payer = seed_solana_payer(&h);
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": {
            "context": {"slot": 9},
            "value": {
                "err": {"InstructionError": [0, {"Custom": 6001}]},
                "logs": [
                    "Program CCTPV2vPZJS2u2BBsUoscuikbYjnpFmbFsvVuJdgUMQe invoke [1]",
                    "Program log: Error Code: InvalidArgument",
                    "Program CCTPV2vPZJS2u2BBsUoscuikbYjnpFmbFsvVuJdgUMQe failed: custom program error: 0x1771"
                ],
                "unitsConsumed": 2222
            }
        }
    })
    .to_string();
    h.solana.push(
        "simulateTransaction",
        rpc::ScriptReply::Http { status: 200, body },
    );
    let argv = solana_burn_argv(&h, &payer, "0.000001");
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["error"]["code"], "simulation_failed");
    assert_eq!(value["diagnostics"]["category"], "program_rejected");
    assert_eq!(value["diagnostics"]["unitsConsumed"], 2222);
}

#[test]
fn scripted_rpc_rejects_single_signature_placeholder_for_two_signer_burn_message() {
    // Build a valid 2-signer legacy burn envelope but corrupt only the
    // placeholder signature count to 1, reproducing the original mainnet
    // top-level sanitize error offline through the scripted RPC.
    let mut h = BridgeHarness::new("sim-reject-one-sig");
    let payer = seed_solana_payer(&h);
    let argv = solana_burn_argv(&h, &payer, "0.000001");
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let trace = h.solana.trace();
    let simulate = trace
        .iter()
        .find(|entry| entry.method == "simulateTransaction")
        .expect("simulate request");
    let base64 = simulate.params[0].as_str().unwrap();
    let bytes = wire::base64_decode(base64);
    // Corrected envelope is [count=2] + 2*64 zero signatures + message.
    // Rebuild the pre-fix buggy shape: [count=1] + 64 zeros + message.
    assert_eq!(bytes[0], 2);
    let message = &bytes[1 + 2 * 64..];
    let mut bad_bytes = vec![1u8];
    bad_bytes.extend_from_slice(&[0u8; 64]);
    bad_bytes.extend_from_slice(message);
    let bad = wire::base64_encode(&bad_bytes);
    let params = json!([bad, simulate.params[1]]);
    let summary = wire::validate_simulate_envelope(&params);
    assert!(
        summary.is_err(),
        "1-signature burn envelope must be rejected"
    );
    let error = summary.unwrap_err();
    assert!(
        error.contains("signature count") || error.contains("required signers"),
        "unexpected validator error: {error}"
    );

    // The scripted RPC transport itself returns the same top-level JSON-RPC
    // sanitize error shape as the real RPC, so an unfixed envelope is caught
    // offline instead of receiving an unconditional mock success.
    let request_body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "simulateTransaction",
        "params": params,
    })
    .to_string();
    let response = h
        .solana
        .post(&TxHttpRequest {
            url: SOL_URL.to_string(),
            body: request_body,
        })
        .expect("scripted RPC response");
    assert_eq!(response.status, 200);
    let reply: Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(reply["error"]["code"], -32602);
    assert_eq!(
        reply["error"]["message"],
        "invalid transaction: Transaction failed to sanitize accounts offsets correctly"
    );
    assert!(reply.get("result").is_none());
}

#[test]
fn diagnostics_sanitizer_redacts_credentials_and_enforces_bounds() {
    let mut h = BridgeHarness::new("sim-diag-sanitize");
    let payer = seed_solana_payer(&h);
    let long_line = format!(
        "{} https://user:topsecret@rpc.example/path?api-key=topsecret",
        "A".repeat(400)
    );
    let logs: Vec<String> = (0..12).map(|_| long_line.clone()).collect();
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": {
            "context": {"slot": 9},
            "value": {
                "err": {
                    "InstructionError": [0, {
                        "Custom": 1,
                        "detail": "https://user:topsecret@rpc.example/path?api-key=topsecret insufficient funds"
                    }]
                },
                "logs": logs,
                "unitsConsumed": 123
            }
        }
    })
    .to_string();
    h.solana.push(
        "simulateTransaction",
        rpc::ScriptReply::Http { status: 200, body },
    );
    let argv = solana_burn_argv(&h, &payer, "0.000001");
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["error"]["code"], "simulation_failed");
    let diagnostics = &value["diagnostics"];
    assert_eq!(diagnostics["category"], "precondition");
    let message = diagnostics["message"].as_str().unwrap();
    assert!(message.chars().count() <= 256);
    assert!(!message.contains("topsecret"));
    assert!(!message.contains("://"));
    let out_logs = diagnostics["logs"].as_array().unwrap();
    assert!(out_logs.len() <= 8);
    let mut total = 0usize;
    for line in out_logs {
        let line = line.as_str().unwrap();
        assert!(line.chars().count() <= 256);
        assert!(!line.contains("topsecret"));
        assert!(!line.contains("://"));
        total += line.chars().count();
    }
    assert!(total <= 1_024);
    for forbidden in ["topsecret", "rpc.example", "api-key=", "://"] {
        assert!(
            !output.contains(forbidden),
            "de-identified bridge output contains {forbidden:?}"
        );
    }
    assert_eq!(diagnostics["unitsConsumed"], 123);
}

#[test]
fn solana_simulation_failure_is_single_observation_with_no_host_retry() {
    for (label, reply) in [
        ("timeout", rpc::ScriptReply::Timeout),
        ("rate-limited", rpc::ScriptReply::http(429, "{}")),
        (
            "rpc-error",
            rpc::ScriptReply::error(-32_005, "rate limited"),
        ),
    ] {
        let mut h = BridgeHarness::new(&format!("sim-no-retry-{label}"));
        let payer = seed_solana_payer(&h);
        h.config.retry_policy = uniclaviger_host::HostRetryPolicy::new(
            3,
            std::time::Duration::from_millis(100),
            std::time::Duration::from_secs(1),
        );
        h.solana.push("simulateTransaction", reply);
        let argv = solana_burn_argv(&h, &payer, "0.000001");
        let (code, output) = run_argv(&mut h, &argv);
        assert_eq!(code, 1, "{label}: {output}");
        // simulate/send paths are never wrapped by the Host Solana retry
        // table: one failure observation, zero sleeps, no signature or send.
        assert_eq!(
            h.solana.count_method("simulateTransaction"),
            1,
            "{label}: {output}"
        );
        assert_eq!(h.solana.count_method("sendTransaction"), 0, "{label}");
        assert_eq!(h.solana.count_method("getSignatureStatuses"), 0, "{label}");
        assert_eq!(h.sleeper.count(), 0, "{label}");
        assert_eq!(h.signer.stats().sign_calls, 0, "{label}");
        assert_eq!(h.signer.stats().event_allocate_calls, 0, "{label}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["stepResult"], "simulation_failed", "{label}");
        assert_eq!(value["submitted"], "false", "{label}");
        assert!(value["confirmationDigest"].is_null(), "{label}");
    }
}
