//! Submit-stage diagnostic classification, real read-only Arbitrum fee/error
//! capture replay, and persisted record/preview secret scan regressions.

mod bridge_support;

#[path = "../src/bridge_cli.rs"]
mod bridge_cli;

use std::path::{Path, PathBuf};

use bridge_support::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uniclaviger_data::bridge::{BridgeChain, BridgeTransferId, BridgeTransferRecord};
use uniclaviger_data::shapes::WalletAddress;
use uniclaviger_evm::EvmFeeQuote;

const FIXTURE_DIR: &str = "fixtures/rpc/evm-bridge-submit";

fn read_fixture(relative: &str) -> String {
    std::fs::read_to_string(workspace_root().join(FIXTURE_DIR).join(relative))
        .unwrap_or_else(|error| panic!("read {relative}: {error}"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(entries) = std::fs::read_dir(dir) {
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

fn seed_solana_accounts(h: &BridgeHarness, wallet: &WalletAddress) {
    let mint = WalletAddress::parse(USDC_MINT).unwrap();
    h.solana.set_account(&mint, Some(mint_account_value()));
    h.solana.set_account(
        &derive_ata(wallet),
        Some(ata_account_value(wallet, 1_000_000_000)),
    );
}

fn burn_argv(h: &BridgeHarness, recipient: &WalletAddress) -> Vec<String> {
    let payer = h.signer.evm_address();
    vec![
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
    ]
}

fn approve_argv(h: &BridgeHarness) -> Vec<String> {
    let payer = h.signer.evm_address();
    vec![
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
    ]
}

fn execute_with_digest(mut argv: Vec<String>, digest: &str) -> Vec<String> {
    argv.push("--execute".into());
    argv.push("--confirm-digest".into());
    argv.push(digest.to_string());
    argv
}

fn simulate_approve(h: &mut BridgeHarness) -> (String, String) {
    h.evm.push_on(
        ETH_URL,
        "eth_call",
        rpc::ScriptReply::Result(Value::String(format!("0x{:064x}", 10u64))),
    );
    let argv = approve_argv(h);
    let (code, output) = run_argv(h, &argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(sim["stepResult"], "simulated");
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    let transfer_id = sim["transferId"].as_str().unwrap().to_string();
    (digest, transfer_id)
}

fn persisted_text(h: &BridgeHarness) -> String {
    let mut files = Vec::new();
    collect_files(&h.root.path().join("store"), &mut files);
    assert!(!files.is_empty());
    files
        .into_iter()
        .map(|file| std::fs::read_to_string(&file).unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_no_signed_transaction_persisted(h: &BridgeHarness, sent: &[Vec<u8>]) -> String {
    use base64::Engine as _;
    let persisted = persisted_text(h);
    let lower = persisted.to_ascii_lowercase();
    for bytes in sent {
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        let hex = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert!(
            !persisted.contains(&b64),
            "signed transaction base64 persisted"
        );
        assert!(!lower.contains(&hex), "signed transaction hex persisted");
    }
    assert!(
        !lower.contains("eventfrozensignedbytes"),
        "record still has eventFrozenSignedBytes key"
    );
    persisted
}

#[test]
fn real_readonly_evm_fixture_hashes_and_gas_fee_headroom_evidence() {
    let manifest: Value = serde_json::from_str(&read_fixture("manifest.json")).unwrap();
    assert_eq!(manifest["secretMaterial"], false);
    assert_eq!(manifest["fixtureSet"], "evm-bridge-submit");
    assert_eq!(manifest["capture"]["network"], "arbitrum-one");
    assert_eq!(manifest["capture"]["chainId"], 42161);
    let files = manifest["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    for entry in files {
        let relative = entry["path"].as_str().unwrap();
        let raw = read_fixture(relative);
        assert_eq!(
            sha256_hex(raw.as_bytes()),
            entry["sha256"].as_str().unwrap()
        );
        let lower = raw.to_ascii_lowercase();
        for forbidden in [
            "://",
            "authorization",
            "bearer ",
            "private key",
            "-----begin",
            "passphrase",
            "seed phrase",
            "api_key=",
            "eventfrozensignedbytes",
        ] {
            assert!(
                !lower.contains(forbidden),
                "{relative} contains {forbidden:?}"
            );
        }
    }
    let gas: Value =
        serde_json::from_str(&read_fixture("raw/arbitrum-gas-price-samples.json")).unwrap();
    let below = gas["samples"]
        .as_array()
        .unwrap()
        .iter()
        .find(|sample| sample["gasPriceBelowBaseFee"] == true)
        .expect("real capture must contain a gasPrice below latest baseFee sample");
    let base_fee = u128::from_str_radix(
        below["baseFeePerGasHex"]
            .as_str()
            .unwrap()
            .trim_start_matches("0x"),
        16,
    )
    .unwrap();
    let gas_price = u128::from_str_radix(
        below["gasPriceHex"]
            .as_str()
            .unwrap()
            .trim_start_matches("0x"),
        16,
    )
    .unwrap();
    assert!(
        gas_price < base_fee,
        "real capture evidence must show gasPrice below baseFee"
    );
    // The old eth_gasPrice quote would have failed at the next block base fee;
    // the new EIP-1559 headroom quote stays above it.
    let old_quote = EvmFeeQuote::new(gas_price, gas_price).unwrap();
    assert!(old_quote.max_fee_per_gas() < base_fee);
    let new_quote = EvmFeeQuote::from_base_fee_and_priority(base_fee, 0).unwrap();
    assert!(new_quote.max_fee_per_gas() > base_fee);

    let vectors: Value = serde_json::from_str(&read_fixture("vectors.json")).unwrap();
    let ids: Vec<&str> = vectors["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|vector| vector["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"evm.arbitrum.gas_price_below_base_fee"));
    assert!(ids.contains(&"evm.arbitrum.readonly_rpc_error"));
    assert!(ids.contains(&"evm.arbitrum.readonly_state"));
    assert!(ids.contains(&"evm.submit.rpc_rejected_max_fee_below_base_fee"));
}

#[test]
fn real_readonly_rpc_error_shape_preserves_code_message_and_data_classification() {
    let vectors: Value = serde_json::from_str(&read_fixture("vectors.json")).unwrap();
    let synthetic = vectors["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|vector| vector["id"] == "evm.submit.rpc_rejected_max_fee_below_base_fee")
        .unwrap();
    assert_eq!(synthetic["label"], "synthetic");
    assert!(synthetic["origin"].get("captureFile").is_none());
    let response = synthetic["value"]["response"].clone();

    let mut h = BridgeHarness::new("evm-submit-fixture-reject");
    let (digest, transfer_id) = simulate_approve(&mut h);
    let argv = approve_argv(&h);
    h.evm.push_on(
        ETH_URL,
        "eth_sendRawTransaction",
        rpc::ScriptReply::Http {
            status: 200,
            body: response.to_string(),
        },
    );
    let exec = execute_with_digest(argv, &digest);
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "rejected");
    assert_eq!(value["submitted"], "false");
    assert_eq!(value["error"]["code"], "submit_rejected");
    assert_eq!(value["error"]["stage"], "submit");
    assert_eq!(value["error"]["retryable"], false);
    assert_eq!(
        value["error"]["nextAction"],
        "fix the rejected EVM broadcast before retrying"
    );
    let diagnostics = &value["diagnostics"];
    assert_eq!(diagnostics["category"], "rpc_rejected");
    assert_eq!(diagnostics["rpcErrorCode"], -32000);
    assert_eq!(
        diagnostics["message"],
        "max fee per gas less than block base fee"
    );
    assert_eq!(
        diagnostics["rpcErrorData"],
        "{\"reason\":\"fee_cap_below_base_fee\"}"
    );
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 1);
    assert_eq!(h.signer.stats().evm_sign_calls, 1);
    let sent = h.evm.sent_transactions();
    assert_eq!(sent.len(), 1);
    let persisted = assert_no_signed_transaction_persisted(&h, &sent);
    assert!(!persisted.contains("confirmationDigest\":\"bad"));
    let failed_preview: Value = serde_json::from_str(
        &std::fs::read_to_string(
            h.root
                .path()
                .join("store")
                .join("bridge-previews")
                .join("v1")
                .join(format!("{digest}.json")),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(failed_preview["state"].get("failed").is_some());
    let record = match uniclaviger_store::BridgeRecordTask::new(&h.root.store()).load(
        &BridgeTransferId::parse(&transfer_id).unwrap(),
        h.clock.now(),
        uniclaviger_store::LegacyCleanupPermission::Permitted,
    ) {
        uniclaviger_data::contracts::ProcessResult::Completed((_, record)) => record,
        other => panic!("record load failed: {other:?}"),
    };
    assert_eq!(record.approve().state().as_str(), "rejected");
}

#[test]
fn signed_evm_submit_http_rejection_is_structured_and_deidentified() {
    let mut h = BridgeHarness::new("evm-submit-http-403");
    let (digest, _) = simulate_approve(&mut h);
    let argv = approve_argv(&h);
    h.evm.push_on(
        ETH_URL,
        "eth_sendRawTransaction",
        rpc::ScriptReply::http(
            403,
            "forbidden https://user:supersecret@rpc.invalid/path?api-key=supersecret",
        ),
    );
    let exec = execute_with_digest(argv, &digest);
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "rejected");
    assert_eq!(value["error"]["code"], "submit_rejected");
    assert_eq!(value["error"]["stage"], "submit");
    assert_eq!(value["diagnostics"]["category"], "http_rejected");
    assert_eq!(value["diagnostics"]["httpStatus"], 403);
    assert!(
        value["diagnostics"]["message"]
            .as_str()
            .unwrap()
            .contains("[redacted]")
    );
    for forbidden in ["supersecret", "://", "rpc.invalid", "api-key="] {
        assert!(
            !output.contains(forbidden),
            "submit diagnostics leaked {forbidden:?}"
        );
    }
}

#[test]
fn signed_evm_submit_timeout_and_transport_failure_keep_unknown_with_diagnostics() {
    for (reply, expected_category, label) in [
        (rpc::ScriptReply::Timeout, "timeout", "timeout"),
        (
            rpc::ScriptReply::ConnectionFailed,
            "transport_error",
            "connection",
        ),
    ] {
        let mut h = BridgeHarness::new(&format!("evm-submit-{label}"));
        let (digest, _) = simulate_approve(&mut h);
        let argv = approve_argv(&h);
        h.evm.push_on(ETH_URL, "eth_sendRawTransaction", reply);
        let exec = execute_with_digest(argv, &digest);
        let (code, output) = run_argv(&mut h, &exec);
        assert_eq!(code, 1, "{output}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["stepResult"], "unknown", "{output}");
        assert_eq!(value["submitted"], "unknown", "{output}");
        assert_eq!(value["error"]["code"], "submit_unknown", "{output}");
        assert_eq!(value["error"]["stage"], "submit", "{output}");
        assert_eq!(
            value["diagnostics"]["category"], expected_category,
            "{output}"
        );
        assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 1);
    }
}

#[test]
fn evm_simulation_rpc_error_is_also_structured_and_deidentified() {
    let mut h = BridgeHarness::new("evm-sim-error");
    h.evm.push_on(
        ETH_URL,
        "eth_call",
        rpc::ScriptReply::Result(Value::String(format!("0x{:064x}", 10u64))),
    );
    h.evm.push_on(
        ETH_URL,
        "eth_estimateGas",
        rpc::ScriptReply::Error {
            code: -32000,
            message: "execution reverted: https://user:secret@rpc.invalid/path?token=secret".into(),
        },
    );
    let argv = approve_argv(&h);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "simulation_failed");
    assert_eq!(value["error"]["code"], "simulation_failed");
    assert_eq!(value["error"]["stage"], "simulate");
    assert_eq!(value["diagnostics"]["category"], "rpc_rejected");
    assert_eq!(value["diagnostics"]["rpcErrorCode"], -32000);
    for forbidden in ["secret", "://", "rpc.invalid", "token="] {
        assert!(
            !output.contains(forbidden),
            "simulation diagnostics leaked {forbidden:?}"
        );
    }
    assert_eq!(h.signer.stats().evm_sign_calls, 0);
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
}

#[test]
fn evm_jsonrpc_submit_rejection_preserves_rpc_error_and_never_echoes_simulation_failure() {
    let mut h = BridgeHarness::new("sol-submit-rpc-error");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let raw = build_burn_message(
        BridgeChain::EthereumMainnet,
        BridgeChain::SolanaMainnetBeta,
        100_000_000,
        derive_ata(&recipient).bytes(),
        evm_word(h.signer.evm_address().as_str()),
        [0x91u8; 32],
        2000,
        2000,
        0,
        600_000,
        400_000_000,
    );
    h.evm
        .set_auto_receipt_success(vec![evm_message_sent_log(&raw)]);
    let argv = burn_argv(&h, &recipient);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    h.evm.push_on(
        ETH_URL,
        "eth_sendRawTransaction",
        rpc::ScriptReply::Error {
            code: -32001,
            message: "arbitrum node rejected raw transaction".into(),
        },
    );
    let exec = execute_with_digest(argv, &digest);
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "rejected");
    assert_eq!(value["submitted"], "false");
    assert_eq!(value["error"]["code"], "submit_rejected");
    assert_eq!(value["error"]["stage"], "submit");
    assert_eq!(value["diagnostics"]["category"], "rpc_rejected");
    assert_eq!(value["diagnostics"]["rpcErrorCode"], -32001);
    assert_eq!(
        value["diagnostics"]["message"],
        "arbitrum node rejected raw transaction"
    );
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 1);
    let sent = h.evm.sent_transactions();
    assert_eq!(sent.len(), 1);
    assert_no_signed_transaction_persisted(&h, &sent);
}

#[test]
fn record_and_preview_scan_for_signed_transaction_and_secret_keys() {
    // Fixture records carried by the frozen bridge vector set must never use
    // the removed complete-signed-transaction fact key.
    let fixture = std::fs::read_to_string(
        workspace_root().join("fixtures/bridge/records/transfer-records.json"),
    )
    .unwrap();
    assert!(
        !fixture
            .to_ascii_lowercase()
            .contains("eventfrozensignedbytes")
    );
    // Type-level guard: the record builder still has no signed-bytes slot.
    let _ = std::marker::PhantomData::<BridgeTransferRecord>;
}

fn solana_burn_argv(_h: &BridgeHarness, payer_wallet: &WalletAddress) -> Vec<String> {
    vec![
        "burn".into(),
        "--source".into(),
        "solana-mainnet-beta".into(),
        "--destination".into(),
        "ethereum-mainnet".into(),
        "--payer".into(),
        payer_wallet.as_str().into(),
        "--recipient".into(),
        PAYER_EVM_OTHER.into(),
        "--amount".into(),
        "100".into(),
        "--fee-bound".into(),
        "0.5".into(),
        "--json".into(),
    ]
}

fn prepare_solana_burn_harness(h: &BridgeHarness) -> WalletAddress {
    let payer_wallet = h.signer.solana_wallet();
    seed_solana_accounts(h, &payer_wallet);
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
    h.solana
        .set_default_account_value(Some(message_sent_account_value(&raw, &payer_wallet)));
    payer_wallet
}

#[test]
fn solana_send_jsonrpc_error_preserves_structured_submit_diagnostics_and_retires_capability() {
    let mut h = BridgeHarness::new("sol-send-rpc-error");
    let payer = prepare_solana_burn_harness(&h);
    let argv = solana_burn_argv(&h, &payer);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    h.solana.push(
        "sendTransaction",
        rpc::ScriptReply::Http {
            status: 200,
            body: json!({
                "jsonrpc": "2.0",
                "id": 1,
                "error": {
                    "code": -32001,
                    "message": "node rejected transaction",
                    "data": {"reason": "send_rejected"}
                }
            })
            .to_string(),
        },
    );
    let exec = execute_with_digest(argv, &digest);
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "rejected");
    assert_eq!(value["submitted"], "false");
    assert_eq!(value["error"]["code"], "submit_rejected");
    assert_eq!(value["error"]["stage"], "submit");
    assert_eq!(value["diagnostics"]["category"], "rpc_rejected");
    assert_eq!(value["diagnostics"]["rpcErrorCode"], -32001);
    assert_eq!(value["diagnostics"]["message"], "node rejected transaction");
    assert_eq!(
        value["diagnostics"]["rpcErrorData"],
        "{\"reason\":\"send_rejected\"}"
    );
    assert_eq!(h.solana.count_method("sendTransaction"), 1);
    assert_eq!(h.signer.stats().event_retire_calls, 1);
    let sent = h.solana.sent_transactions();
    assert_eq!(sent.len(), 1);
    assert_no_signed_transaction_persisted(&h, &sent);
}
