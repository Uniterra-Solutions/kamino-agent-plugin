mod bridge_support;

#[path = "../src/bridge_cli.rs"]
mod bridge_cli;

use bridge_support::*;
use uniclaviger_data::bridge::BridgeChain;

#[test]
fn routes_help_and_syntax_contract() {
    let mut h = BridgeHarness::new("routes");
    let (code, output) = outcome_parts(h.run(&["routes", "--json"]));
    assert_eq!(code, 0, "{output}");
    let value: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["command"], "routes");
    assert_eq!(value["schemaVersion"], "bridge-output/v1");
    let (code, output) = outcome_parts(h.run(&["routes", "--help"]));
    assert_eq!(code, 0);
    assert!(output.contains("usage: uniclaviger"));
    let (code, output) = outcome_parts(h.run(&["quote", "--source", "devnet"]));
    assert_eq!(code, 2);
    assert!(output.contains("unsupported"));
    h.signer.assert_zero_contact();
}

#[test]
fn quote_and_evm_burn_simulate_end_to_end() {
    let mut h = BridgeHarness::new("burn-sim");
    let (code, output) = outcome_parts(h.run(&[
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
    ]));
    assert_eq!(code, 0, "{output}");
    let value: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["command"], "quote");
    assert_eq!(value["quote"]["mode"], "fast");
    assert_eq!(value["quote"]["amount"], "100.000000");
    h.signer.assert_zero_contact();

    // Seed a Solana recipient ATA and run an EVM -> Solana burn simulation.
    let recipient = h.signer.solana_wallet();
    let mint = uniclaviger_data::shapes::WalletAddress::parse(USDC_MINT).unwrap();
    h.solana.set_account(&mint, Some(mint_account_value()));
    h.solana.set_account(
        &derive_ata(&recipient),
        Some(ata_account_value(&recipient, 1_000_000_000)),
    );
    let payer = h.signer.evm_address();
    let argv = [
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
        "--mode".to_string(),
        "standard".to_string(),
        "--json".to_string(),
    ];
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    let (code, output) = outcome_parts(h.run(&refs));
    assert_eq!(code, 0, "{output}");
    let value: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["command"], "burn");
    assert_eq!(value["stepResult"], "simulated");
    assert_eq!(value["submitted"], "false");
    assert_eq!(value["transferStatus"], "burn_simulated");
    assert!(value["confirmationDigest"].as_str().is_some());
    assert_eq!(value["sourceTx"], serde_json::Value::Null);
    assert_eq!(h.evm.count_method("eth_estimateGas"), 1);
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
    assert_eq!(h.signer.stats().sign_calls, 0);
    // Default/simulate-only only simulates once; no status query.
    assert_eq!(h.solana.count_method("getSignatureStatuses"), 0);
}

#[test]
#[allow(clippy::too_many_lines)]
fn evm_burn_execute_then_solana_receive_simulate_and_execute() {
    let mut h = BridgeHarness::new("burn-exec");
    let recipient = h.signer.solana_wallet();
    let mint = uniclaviger_data::shapes::WalletAddress::parse(USDC_MINT).unwrap();
    h.solana.set_account(&mint, Some(mint_account_value()));
    h.solana.set_account(
        &derive_ata(&recipient),
        Some(ata_account_value(&recipient, 1_000_000_000)),
    );
    let payer = h.signer.evm_address();
    let raw = build_burn_message(
        BridgeChain::EthereumMainnet,
        BridgeChain::SolanaMainnetBeta,
        100_000_000,
        derive_ata(&recipient).bytes(),
        evm_word(payer.as_str()),
        [0x44u8; 32],
        2000,
        2000,
        0,
        600_000,
        400_000_000,
    );
    let message_id = message_id_of(&raw);
    h.evm
        .set_auto_receipt_success(vec![evm_message_sent_log(&raw)]);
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
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    let (code, output) = outcome_parts(h.run(&refs));
    assert_eq!(code, 0, "{output}");
    let simulated: serde_json::Value = serde_json::from_str(&output).unwrap();
    let digest = simulated["confirmationDigest"]
        .as_str()
        .unwrap()
        .to_string();
    let transfer_id = simulated["transferId"].as_str().unwrap().to_string();
    assert_eq!(h.signer.stats().sign_calls, 0);

    let mut exec = argv.clone();
    exec.push("--execute".to_string());
    exec.push("--confirm-digest".to_string());
    exec.push(digest);
    let refs: Vec<&str> = exec.iter().map(String::as_str).collect();
    let (code, output) = outcome_parts(h.run(&refs));
    assert_eq!(code, 0, "{output}");
    let confirmed: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(confirmed["stepResult"], "confirmed");
    assert_eq!(confirmed["submitted"], "true");
    assert_eq!(confirmed["transferStatus"], "burn_confirmed");
    assert_eq!(confirmed["messageId"], message_id.to_hex());
    assert_eq!(confirmed["nextStep"], "wait_for_attestation");
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 1);
    assert_eq!(h.signer.stats().evm_sign_calls, 1);

    // Receive simulate on Solana destination with valid attestation proof.
    let proof = vec![0xABu8; 65];
    h.iris
        .push_message(bridge_support::iris::IrisReply::ok(iris_ready_body(
            &raw, &proof,
        )));
    let receive_argv = vec![
        "receive".to_string(),
        "--transfer-id".to_string(),
        transfer_id.clone(),
        "--destination".to_string(),
        "solana-mainnet-beta".to_string(),
        "--payer".to_string(),
        recipient.as_str().to_string(),
        "--json".to_string(),
    ];
    let refs: Vec<&str> = receive_argv.iter().map(String::as_str).collect();
    let (code, output) = outcome_parts(h.run(&refs));
    assert_eq!(code, 0, "{output}");
    let receive_sim: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(receive_sim["stepResult"], "simulated");
    assert_eq!(receive_sim["submitted"], "false");
    let receive_digest = receive_sim["confirmationDigest"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(h.solana.count_method("simulateTransaction"), 1);
    let signs_before = h.signer.stats().sign_calls;

    // Execute receive: re-read, re-simulate, sign once, broadcast, confirm.
    h.iris
        .push_message(bridge_support::iris::IrisReply::ok(iris_ready_body(
            &raw, &proof,
        )));
    let mut receive_exec = receive_argv.clone();
    receive_exec.push("--execute".to_string());
    receive_exec.push("--confirm-digest".to_string());
    receive_exec.push(receive_digest);
    let refs: Vec<&str> = receive_exec.iter().map(String::as_str).collect();
    let (code, output) = outcome_parts(h.run(&refs));
    assert_eq!(code, 0, "{output}");
    let receive_done: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(receive_done["stepResult"], "completed");
    assert_eq!(receive_done["transferStatus"], "completed");
    assert_eq!(receive_done["submitted"], "true");
    assert_eq!(receive_done["nextStep"], "complete");
    assert!(receive_done["destinationTx"].is_object());
    assert_eq!(h.solana.count_method("sendTransaction"), 1);
    assert_eq!(h.signer.stats().sign_calls, signs_before + 1);
}
