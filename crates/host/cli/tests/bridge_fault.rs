mod bridge_support;

#[path = "../src/bridge_cli.rs"]
mod bridge_cli;

use std::sync::{Arc, Barrier};
use std::time::Duration;

use bridge_support::rpc::evm_receipt_value;
use bridge_support::*;
use serde_json::Value;
use uniclaviger_data::bridge::*;
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::shapes::{RequestId, Revision, Timestamp, WalletAddress};
use uniclaviger_host::HostRetryPolicy;
use uniclaviger_host::host::bridge::BridgeRunConfig;
use uniclaviger_store::{BridgeRecordTask, LegacyCleanupPermission, LocalStore};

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

fn execute_with_digest(mut argv: Vec<String>, digest: &str) -> Vec<String> {
    argv.push("--execute".into());
    argv.push("--confirm-digest".into());
    argv.push(digest.to_string());
    argv
}

fn raw_burn_for(
    h: &BridgeHarness,
    recipient: &WalletAddress,
    mode: BridgeMode,
    expiration: u64,
) -> Vec<u8> {
    let threshold = if mode == BridgeMode::Fast { 1000 } else { 2000 };
    build_burn_message(
        BridgeChain::EthereumMainnet,
        BridgeChain::SolanaMainnetBeta,
        100_000_000,
        derive_ata(recipient).bytes(),
        evm_word(h.signer.evm_address().as_str()),
        [0x99u8; 32],
        threshold,
        threshold,
        0,
        500_000,
        expiration,
    )
}

fn confirmed_burn(
    h: &mut BridgeHarness,
    recipient: &WalletAddress,
    raw: &[u8],
) -> (String, String) {
    h.evm
        .set_auto_receipt_success(vec![evm_message_sent_log(raw)]);
    let argv = burn_argv(h, recipient);
    let (code, output) = run_argv(h, &argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    let transfer_id = sim["transferId"].as_str().unwrap().to_string();
    let exec = execute_with_digest(argv, &digest);
    let (code, output) = run_argv(h, &exec);
    assert_eq!(code, 0, "{output}");
    let done: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(done["stepResult"], "confirmed");
    let source_tx = done["sourceTx"]["kind"]["value"]
        .as_str()
        .unwrap()
        .to_string();
    (transfer_id, source_tx)
}

#[test]
fn post_burn_interruption_restart_queries_original_and_never_reburns() {
    let mut h = BridgeHarness::new("fault-post-burn");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let raw = raw_burn_for(&h, &recipient, BridgeMode::Standard, 400_000_000);
    let (transfer_id, source_hash) = confirmed_burn(&mut h, &recipient, &raw);
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 1);
    let signs_after_burn = h.signer.stats().sign_calls;
    let identity_calls_after_burn = h.signer.stats().identity_calls;

    // Interruption after burn: new session has no preview and signer locked.
    std::fs::remove_dir_all(h.root.path().join("store/bridge-previews")).ok();
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    h.evm.clear_trace();
    h.evm.push_on(
        ETH_URL,
        "eth_getTransactionReceipt",
        rpc::ScriptReply::Result(evm_receipt_value(
            &source_hash,
            "0x1",
            256,
            vec![evm_message_sent_log(&raw)],
        )),
    );
    h.iris
        .push_message(iris::IrisReply::ok(iris_pending_body(&raw)));
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", transfer_id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["sourceTx"]["kind"]["value"], source_hash);
    assert_eq!(value["stepResult"], "pending");
    assert_eq!(value["transferStatus"], "attestation_pending");
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
    assert_eq!(h.signer.stats().sign_calls, signs_after_burn);
    assert_eq!(h.signer.stats().identity_calls, identity_calls_after_burn);
}

#[test]
fn burn_broadcast_unknown_never_automatically_reburns_after_restart() {
    let mut h = BridgeHarness::new("fault-burn-unknown");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let raw = raw_burn_for(&h, &recipient, BridgeMode::Standard, 400_000_000);
    let argv = burn_argv(&h, &recipient);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    let transfer_id = sim["transferId"].as_str().unwrap().to_string();
    h.evm
        .push_on(ETH_URL, "eth_sendRawTransaction", rpc::ScriptReply::Timeout);
    let exec = execute_with_digest(argv.clone(), &digest);
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "unknown");
    assert_eq!(value["submitted"], "unknown");
    assert_eq!(value["transferStatus"], "burn_unknown");
    assert_eq!(value["nextStep"], "check_status");
    assert!(value["sourceTx"].is_object());
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 1);
    let signs = h.signer.stats().sign_calls;

    // Restart: attempting to simulate/execute the same burn again never reburns.
    h.evm.clear_trace();
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["submitted"], "false");
    assert_eq!(h.evm.count_method("eth_estimateGas"), 0);
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
    assert_eq!(h.signer.stats().sign_calls, signs);
    // Status query keeps unknown until source is verified.
    h.evm.push_on(
        ETH_URL,
        "eth_getTransactionReceipt",
        rpc::ScriptReply::Timeout,
    );
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", transfer_id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "unknown");
    assert_eq!(value["transferStatus"], "burn_unknown");
}

#[test]
#[allow(clippy::too_many_lines)]
fn iris_wait_is_bounded_and_stale_wait_does_not_affect_burn_receive_eligibility() {
    let defaults = BridgeRunConfig::default();
    assert_eq!(defaults.iris_max_wait_ms, 300_000);
    assert_eq!(defaults.iris_poll_interval, Duration::from_secs(5));
    assert_eq!(defaults.status_max_attempts, 3);
    assert_eq!(defaults.status_poll_interval, Duration::from_millis(500));
    let mut h = BridgeHarness::new("fault-iris-wait");
    h.config.iris_max_wait_ms = 3_000;
    h.config.iris_poll_interval = Duration::from_millis(1_000);
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let raw = raw_burn_for(&h, &recipient, BridgeMode::Standard, 400_000_000);
    let (transfer_id, source_hash) = confirmed_burn(&mut h, &recipient, &raw);
    let proof = vec![0xABu8; 65];
    h.iris
        .push_message(iris::IrisReply::ok(iris_pending_body(&raw)));
    h.iris
        .push_message(iris::IrisReply::ok(iris_ready_body(&raw, &proof)));
    h.evm.push_on(
        ETH_URL,
        "eth_getTransactionReceipt",
        rpc::ScriptReply::Result(evm_receipt_value(
            &source_hash,
            "0x1",
            256,
            vec![evm_message_sent_log(&raw)],
        )),
    );
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", transfer_id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["transferStatus"], "attestation_ready");
    assert_eq!(value["nextStep"], "receive");
    assert_eq!(h.iris.count_messages(), 2);
    assert_eq!(h.sleeper.count(), 1);
    assert_eq!(h.sleeper.sleeps()[0], Duration::from_millis(1_000));

    // Bounded wait expiry returns pending with progress preserved.
    h.clock.set(1_700_000_020_000);
    let mut h2 = BridgeHarness::new("fault-iris-wait-expire");
    h2.config.iris_max_wait_ms = 500;
    h2.config.iris_poll_interval = Duration::from_millis(1_000);
    let recipient2 = h2.signer.solana_wallet();
    seed_solana_accounts(&h2, &recipient2);
    let raw2 = raw_burn_for(&h2, &recipient2, BridgeMode::Standard, 400_000_000);
    let (transfer_id2, source_hash2) = confirmed_burn(&mut h2, &recipient2, &raw2);
    h2.evm.push_on(
        ETH_URL,
        "eth_getTransactionReceipt",
        rpc::ScriptReply::Result(evm_receipt_value(
            &source_hash2,
            "0x1",
            256,
            vec![evm_message_sent_log(&raw2)],
        )),
    );
    for _ in 0..2 {
        h2.iris
            .push_message(iris::IrisReply::ok(iris_pending_body(&raw2)));
    }
    let (code, output) = run_argv(
        &mut h2,
        &["status", "--transfer-id", transfer_id2.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["transferStatus"], "attestation_pending");
    assert_eq!(value["nextStep"], "wait_for_attestation");
    assert_eq!(h2.iris.count_messages(), 2);
    assert_eq!(h2.sleeper.count(), 1);

    // The burn remains eligible for a later receive simulation after Iris wait.
    h2.iris
        .push_message(iris::IrisReply::ok(iris_ready_body(&raw2, &proof)));
    h2.solana.clear_trace();
    let receive_argv = vec![
        "receive".into(),
        "--transfer-id".into(),
        transfer_id2,
        "--destination".into(),
        "solana-mainnet-beta".into(),
        "--payer".into(),
        recipient2.as_str().into(),
        "--json".into(),
    ];
    let (code, output) = run_argv(&mut h2, &receive_argv);
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "simulated");
    assert!(value["confirmationDigest"].is_string());
}

#[test]
fn fast_proof_expiry_blocks_receive_simulation_and_reattest_only_queries_iris() {
    let mut h = BridgeHarness::new("fault-fast-expiry");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    // Fast message with expiration block 100 already passed by receipt block 256.
    let raw = raw_burn_for(&h, &recipient, BridgeMode::Fast, 100);
    let (transfer_id, source_hash) = confirmed_burn(&mut h, &recipient, &raw);
    let proof = vec![0xABu8; 65];
    h.iris
        .push_message(iris::IrisReply::ok(iris_ready_body(&raw, &proof)));
    h.evm.push_on(
        ETH_URL,
        "eth_getTransactionReceipt",
        rpc::ScriptReply::Result(evm_receipt_value(
            &source_hash,
            "0x1",
            256,
            vec![evm_message_sent_log(&raw)],
        )),
    );
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", transfer_id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["transferStatus"], "attestation_expired");
    assert_eq!(value["nextStep"], "request_reattestation");
    assert_eq!(value["attestation"]["status"], "fast_expired");

    // Reattest only queries Iris; no chain operation is authorized.
    let signs_before = h.signer.stats().sign_calls;
    h.evm.clear_trace();
    h.solana.clear_trace();
    h.iris
        .push_message(iris::IrisReply::ok(iris_ready_body(&raw, &proof)));
    let (code, output) = run_argv(
        &mut h,
        &["reattest", "--transfer-id", transfer_id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["command"], "reattest");
    assert_eq!(value["transferStatus"], "attestation_expired");
    assert_eq!(value["nextStep"], "request_reattestation");
    assert_eq!(h.evm.count_method("eth_estimateGas"), 0);
    assert_eq!(h.solana.count_method("simulateTransaction"), 0);
    assert_eq!(h.signer.stats().sign_calls, signs_before);

    // Expired proof cannot be used for a receive preview.
    h.solana.clear_trace();
    h.evm.push_on(
        ETH_URL,
        "eth_getTransactionReceipt",
        rpc::ScriptReply::Result(evm_receipt_value(
            &source_hash,
            "0x1",
            256,
            vec![evm_message_sent_log(&raw)],
        )),
    );
    h.iris
        .push_message(iris::IrisReply::ok(iris_ready_body(&raw, &proof)));
    let receive_argv = vec![
        "receive".into(),
        "--transfer-id".into(),
        transfer_id.clone(),
        "--destination".into(),
        "solana-mainnet-beta".into(),
        "--payer".into(),
        recipient.as_str().into(),
        "--json".into(),
    ];
    let (code, output) = run_argv(&mut h, &receive_argv);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "simulation_failed");
    assert!(value["confirmationDigest"].is_null());
    assert_eq!(h.signer.stats().sign_calls, signs_before);
    assert_eq!(h.solana.count_method("sendTransaction"), 0);
    assert_eq!(h.solana.count_method("simulateTransaction"), 0);
}

#[test]
fn destination_missing_gas_fails_receive_simulation_with_zero_digest() {
    let mut h = BridgeHarness::new("fault-missing-gas");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let raw = raw_burn_for(&h, &recipient, BridgeMode::Standard, 400_000_000);
    let (transfer_id, _) = confirmed_burn(&mut h, &recipient, &raw);
    let proof = vec![0xABu8; 65];
    h.iris
        .push_message(iris::IrisReply::ok(iris_ready_body(&raw, &proof)));
    // Destination payer has no lamports for network fee.
    h.solana.push(
        "getBalance",
        rpc::ScriptReply::Result(serde_json::json!({
            "context": {"slot": 300_000_001u64},
            "value": 0u64
        })),
    );
    h.solana.clear_trace();
    let signs_before = h.signer.stats().sign_calls;
    let receive_argv = vec![
        "receive".into(),
        "--transfer-id".into(),
        transfer_id,
        "--destination".into(),
        "solana-mainnet-beta".into(),
        "--payer".into(),
        recipient.as_str().into(),
        "--json".into(),
    ];
    let (code, output) = run_argv(&mut h, &receive_argv);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "simulation_failed");
    assert!(value["confirmationDigest"].is_null());
    assert_eq!(value["error"]["code"], "insufficient_chain_fee");
    assert_eq!(h.signer.stats().sign_calls, signs_before);
    assert_eq!(h.solana.count_method("sendTransaction"), 0);
    assert_eq!(h.solana.count_method("simulateTransaction"), 0);
}

#[test]
#[allow(clippy::too_many_lines)]
fn post_receive_submit_disconnect_retains_local_tx_and_restart_completes_without_resend() {
    let mut h = BridgeHarness::new("fault-receive-disconnect");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let raw = raw_burn_for(&h, &recipient, BridgeMode::Standard, 400_000_000);
    let (transfer_id, source_hash) = confirmed_burn(&mut h, &recipient, &raw);
    let proof = vec![0xABu8; 65];
    h.iris
        .push_message(iris::IrisReply::ok(iris_ready_body(&raw, &proof)));
    let receive_argv = vec![
        "receive".into(),
        "--transfer-id".into(),
        transfer_id.clone(),
        "--destination".into(),
        "solana-mainnet-beta".into(),
        "--payer".into(),
        recipient.as_str().into(),
        "--json".into(),
    ];
    let (code, output) = run_argv(&mut h, &receive_argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();

    h.iris
        .push_message(iris::IrisReply::ok(iris_ready_body(&raw, &proof)));
    h.solana.push("sendTransaction", rpc::ScriptReply::Timeout);
    let exec = execute_with_digest(receive_argv, &digest);
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "unknown");
    assert_eq!(value["submitted"], "unknown");
    assert_eq!(value["transferStatus"], "receive_unknown");
    assert_eq!(value["nextStep"], "check_status");
    let local_tx = value["destinationTx"]["kind"]["value"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(h.solana.count_method("sendTransaction"), 1);
    let signs_after = h.signer.stats().sign_calls;

    // Restart status sees destination still pending, preserves unknown, no resend.
    h.evm.push_on(
        ETH_URL,
        "eth_getTransactionReceipt",
        rpc::ScriptReply::Result(evm_receipt_value(
            &source_hash,
            "0x1",
            256,
            vec![evm_message_sent_log(&raw)],
        )),
    );
    h.solana.push(
        "getSignatureStatuses",
        rpc::ScriptReply::Result(rpc::signature_statuses_value(vec![
            rpc::signature_status_processed(),
        ])),
    );
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", transfer_id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "pending");
    assert_eq!(value["destinationTx"]["kind"]["value"], local_tx);
    assert_eq!(h.signer.stats().sign_calls, signs_after);
    assert_eq!(h.solana.count_method("sendTransaction"), 1);

    // Later status observes confirmation of the retained local transaction.
    h.evm.push_on(
        ETH_URL,
        "eth_getTransactionReceipt",
        rpc::ScriptReply::Result(evm_receipt_value(
            &source_hash,
            "0x1",
            256,
            vec![evm_message_sent_log(&raw)],
        )),
    );
    h.solana.push(
        "getSignatureStatuses",
        rpc::ScriptReply::Result(rpc::signature_statuses_value(vec![
            rpc::signature_status_confirmed(),
        ])),
    );
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", transfer_id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "completed");
    assert_eq!(value["transferStatus"], "completed");
    assert_eq!(value["destinationTx"]["kind"]["value"], local_tx);
    assert_eq!(h.signer.stats().sign_calls, signs_after);
    assert_eq!(h.solana.count_method("sendTransaction"), 1);
}

#[test]
fn same_preview_concurrency_produces_at_most_one_claim_and_one_signature() {
    let mut h = BridgeHarness::new("fault-concurrent");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let raw = raw_burn_for(&h, &recipient, BridgeMode::Standard, 400_000_000);
    h.evm
        .set_auto_receipt_success(vec![evm_message_sent_log(&raw)]);
    let argv = burn_argv(&h, &recipient);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    let exec = execute_with_digest(argv, &digest);
    let argv_refs: Vec<String> = exec.clone();
    let recipient_wallet = h.signer.solana_wallet();
    let store_path = h.root.path().join("store");
    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let argv = argv_refs.clone();
        let barrier = Arc::clone(&barrier);
        let store_path = store_path.clone();
        let raw = raw.clone();
        let recipient_wallet = recipient_wallet.clone();
        handles.push(std::thread::spawn(move || {
            let clock = clock::TestClock::new(1_700_000_000_000);
            let sleeper = clock::RecordingSleeper::new(clock.clone(), true);
            let solana = rpc::ScriptedSolana::new(SOL_URL);
            let mint = WalletAddress::parse(USDC_MINT).unwrap();
            solana.set_account(&mint, Some(mint_account_value()));
            solana.set_account(
                &derive_ata(&recipient_wallet),
                Some(ata_account_value(&recipient_wallet, 1_000_000_000)),
            );
            let evm = rpc::ScriptedEvm::new(ETH_URL, ARB_URL);
            evm.set_auto_receipt_success(vec![evm_message_sent_log(&raw)]);
            let iris = iris::ScriptedIris::new();
            let mut signer = signer::FakeSigner::new();
            let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
            barrier.wait();
            let terminal = bridge_cli::run_with_env(
                &argv,
                Some(ETH_URL),
                Some(ARB_URL),
                Some(IRIS_URL),
                bridge_cli::HostDependencies {
                    clock: &clock,
                    sleeper: &sleeper,
                    store: LocalStore::new(store_path),
                    solana_transport: &solana,
                    solana_read_transport: &solana,
                    ethereum_transport: &evm,
                    arbitrum_transport: &evm,
                    iris_transport: &iris,
                    signer: &mut signer,
                    solana_rpc_url: Some(SOL_URL.to_string()),
                    config: BridgeRunConfig::immediate(),
                },
            );
            let (outcome, content) = match terminal {
                bridge_cli::BridgeCliTerminal::Hosted(outcome) => {
                    (outcome.exit_code, outcome.rendered.content)
                }
                bridge_cli::BridgeCliTerminal::Exit {
                    code,
                    stdout,
                    stderr,
                } => (code, format!("{stdout}{stderr}")),
            };
            (
                outcome,
                signer.stats().evm_sign_calls,
                evm.count_method("eth_sendRawTransaction"),
                evm.count_method("eth_estimateGas"),
                content,
            )
        }));
    }
    let mut outcomes = Vec::new();
    for handle in handles {
        outcomes.push(handle.join().expect("thread join"));
    }
    let total_signs: usize = outcomes.iter().map(|entry| entry.1).sum();
    let total_sends: usize = outcomes.iter().map(|entry| entry.2).sum();
    assert_eq!(
        total_signs, 1,
        "same preview must be signed at most once: {outcomes:?}"
    );
    assert_eq!(
        total_sends, 1,
        "same preview must be broadcast at most once: {outcomes:?}"
    );
    assert!(
        outcomes.iter().any(|entry| entry.0 == 0),
        "one caller should confirm: {outcomes:?}"
    );
    assert!(
        outcomes.iter().any(|entry| entry.0 == 1),
        "one caller should fail closed: {outcomes:?}"
    );
}

#[test]
fn host_solana_retry_table_retries_only_transient_result_classes_on_same_endpoint() {
    let prepare_argv = |h: &BridgeHarness| -> Vec<String> {
        let payer = h.signer.evm_address();
        let recipient = h.signer.solana_wallet();
        vec![
            "prepare".into(),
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
    };
    for (label, reply) in [
        ("rate-limited", rpc::ScriptReply::http(429, "{}")),
        ("server-error", rpc::ScriptReply::http(503, "{}")),
        ("timeout", rpc::ScriptReply::Timeout),
        ("connection-failed", rpc::ScriptReply::ConnectionFailed),
        ("connection-reset", rpc::ScriptReply::ConnectionReset),
    ] {
        let mut h = BridgeHarness::new(&format!("fault-solana-retry-{label}"));
        let recipient = h.signer.solana_wallet();
        seed_solana_accounts(&h, &recipient);
        h.config.retry_policy =
            HostRetryPolicy::new(3, Duration::from_millis(100), Duration::from_secs(1));
        h.solana.push("getMinimumBalanceForRentExemption", reply);
        let argv = prepare_argv(&h);
        let (code, output) = run_argv(&mut h, &argv);
        assert_eq!(code, 0, "{label}: {output}");
        // One transient failed read retries once on the same Solana endpoint,
        // consumes one bounded backoff and then reads the default success.
        assert_eq!(
            h.solana.count_method("getMinimumBalanceForRentExemption"),
            2,
            "{label}: {output}"
        );
        assert_eq!(h.sleeper.count(), 1, "{label}");
        assert_eq!(h.sleeper.sleeps()[0], Duration::from_millis(100));
        for entry in h.solana.trace() {
            assert_eq!(entry.url, SOL_URL, "{label}: endpoint switched");
        }
        h.signer.assert_zero_contact();
    }
    for (label, reply) in [
        ("http-rejected", rpc::ScriptReply::http(403, "{}")),
        (
            "json-rpc-error",
            rpc::ScriptReply::error(-32_005, "rate limited"),
        ),
        (
            "malformed",
            rpc::ScriptReply::Http {
                status: 200,
                body: "not json".to_string(),
            },
        ),
    ] {
        let mut h = BridgeHarness::new(&format!("fault-solana-stop-{label}"));
        let recipient = h.signer.solana_wallet();
        seed_solana_accounts(&h, &recipient);
        h.config.retry_policy =
            HostRetryPolicy::new(3, Duration::from_millis(100), Duration::from_secs(1));
        h.solana.push("getMinimumBalanceForRentExemption", reply);
        let argv = prepare_argv(&h);
        let (code, output) = run_argv(&mut h, &argv);
        assert_eq!(code, 0, "{label}: {output}");
        // Non-retryable result classes stop after one same-endpoint observation
        // and the rent fact remains unknown.
        assert_eq!(
            h.solana.count_method("getMinimumBalanceForRentExemption"),
            1,
            "{label}: {output}"
        );
        assert_eq!(h.sleeper.count(), 0, "{label}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["quote"]["solanaRent"]["kind"], "unknown", "{label}");
        h.signer.assert_zero_contact();
    }
    // Bounded retry stops at max_attempts and preserves backoff order.
    let mut h = BridgeHarness::new("fault-solana-retry-exhausted");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    h.config.retry_policy =
        HostRetryPolicy::new(3, Duration::from_millis(100), Duration::from_secs(1));
    for _ in 0..3 {
        h.solana.push(
            "getMinimumBalanceForRentExemption",
            rpc::ScriptReply::Timeout,
        );
    }
    let argv = prepare_argv(&h);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    assert_eq!(
        h.solana.count_method("getMinimumBalanceForRentExemption"),
        3
    );
    assert_eq!(h.sleeper.count(), 2);
    assert_eq!(
        h.sleeper.sleeps(),
        vec![Duration::from_millis(100), Duration::from_millis(200)]
    );
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["quote"]["solanaRent"]["kind"], "unknown");
    h.signer.assert_zero_contact();

    // The Solana account-read branch was never retried and gains no retry.
    let mut h = BridgeHarness::new("fault-solana-account-no-retry");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    h.config.retry_policy =
        HostRetryPolicy::new(3, Duration::from_millis(100), Duration::from_secs(1));
    h.solana
        .push("getAccountInfo", rpc::ScriptReply::http(429, "{}"));
    let argv = prepare_argv(&h);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 1, "{output}");
    assert_eq!(h.solana.count_method("getAccountInfo"), 1);
    assert_eq!(
        h.solana.count_method("getMinimumBalanceForRentExemption"),
        0
    );
    assert_eq!(h.sleeper.count(), 0);
    h.signer.assert_zero_contact();
}

#[test]
fn bridge_source_request_id_round_matches_record_preview_and_frozen_format() {
    let mut h = BridgeHarness::new("fault-source-request-id");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let argv = burn_argv(&h, &recipient);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let transfer_id = sim["transferId"].as_str().unwrap().to_string();
    let preview_digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    let loaded = BridgeRecordTask::new(&h.root.store()).load(
        &BridgeTransferId::parse(&transfer_id).unwrap(),
        Timestamp::from_millis(1_700_000_000_000),
        LegacyCleanupPermission::Permitted,
    );
    let record = match loaded {
        ProcessResult::Completed((_revision, record)) => record,
        other => panic!("record load failed: {other:?}"),
    };
    let expected_digest = {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        for part in ["burn", transfer_id.as_str()] {
            hasher.update((part.len() as u32).to_be_bytes());
            hasher.update(part.as_bytes());
        }
        format!("{:x}", hasher.finalize())
    };
    let expected = RequestId(format!("req-bridge-burn-{}", &expected_digest[..24]));
    assert_eq!(record.source_request_id(), &expected);
    let preview_text = std::fs::read_to_string(
        h.root
            .path()
            .join("store/bridge-previews/v1")
            .join(format!("{preview_digest}.json")),
    )
    .unwrap();
    let preview: Value = serde_json::from_str(&preview_text).unwrap();
    assert_eq!(preview["sourceRequestId"], expected.0);
    assert_eq!(preview["transferId"], transfer_id);
    assert_eq!(preview["step"], "burn");
}

#[test]
fn host_evm_nonce_request_retries_on_same_endpoint_and_stays_in_runtime() {
    let mut h = BridgeHarness::new("fault-evm-nonce-retry");
    let payer = h.signer.evm_address();
    h.config.retry_policy =
        HostRetryPolicy::new(3, Duration::from_millis(100), Duration::from_secs(1));
    h.evm.push_on(
        ETH_URL,
        "eth_call",
        rpc::ScriptReply::Result(Value::String(format!("0x{:064x}", 10u64))),
    );
    h.evm.push_on(
        ETH_URL,
        "eth_getTransactionCount",
        rpc::ScriptReply::Timeout,
    );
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
    assert_eq!(value["stepResult"], "simulated");
    assert_eq!(h.evm.count_method("eth_getTransactionCount"), 2);
    assert_eq!(h.sleeper.count(), 1);
    assert_eq!(h.sleeper.sleeps()[0], Duration::from_millis(100));
    for entry in h
        .evm
        .trace()
        .into_iter()
        .filter(|entry| entry.method == "eth_getTransactionCount")
    {
        assert_eq!(entry.url, ETH_URL);
        assert_eq!(entry.params, serde_json::json!([payer.as_str(), "pending"]));
    }
    assert_eq!(h.signer.stats().sign_calls, 0);
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
}

#[test]
fn bridge_preview_nonce_and_evm_nonce_request_have_single_runtime_entries() {
    fn collect(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                collect(&path, out);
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
    let source_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect(&source_root, &mut files);
    let mut next_counters = Vec::new();
    let mut nonce_readers = Vec::new();
    let mut runtime_source = String::new();
    for (relative, text) in &files {
        let next = text.matches("static NEXT: AtomicU64").count();
        if next > 0 {
            next_counters.push((relative.clone(), next));
        }
        if text.contains("ReadNonceTask::new(") {
            nonce_readers.push(relative.clone());
        }
        if relative == "host/mod.rs" {
            runtime_source = text.clone();
        }
    }
    assert_eq!(next_counters, vec![("host/mod.rs".to_string(), 1)]);
    assert_eq!(nonce_readers, vec!["host/bridge_read.rs".to_string()]);
    assert!(runtime_source.contains("fn bridge_preview_nonce(now: Timestamp) -> String {"));
    assert!(runtime_source.contains("\"{}-{:x}-{:x}\""));
    assert!(runtime_source.contains("fn position_preview_nonce(now: Timestamp) -> String {"));
    assert!(runtime_source.contains("format!(\"{value:032x}\")"));
    assert!(runtime_source.contains("impl PositionNonceSource for RuntimeNow<'_> {"));
    let bridge = files
        .iter()
        .find(|(relative, _)| relative == "host/bridge.rs")
        .map(|(_, text)| text)
        .expect("bridge runtime source present");
    assert!(!bridge.contains("preview_nonce"));
    let position_cli = files
        .iter()
        .find(|(relative, _)| relative == "position_cli.rs")
        .map(|(_, text)| text)
        .expect("position runtime source present");
    assert!(!position_cli.contains("AtomicU64"));
    assert!(!position_cli.contains("std::process::id"));
    assert!(!position_cli.contains("format!(\"{value:032x}\")"));
}

#[test]
fn bridge_polling_tables_and_retry_scheduling_live_only_in_host_runtime() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let host_src = root.join("src/host");
    let bridge = std::fs::read_to_string(host_src.join("bridge.rs")).unwrap();
    for required in [
        "pub struct BridgeRunConfig {",
        "pub iris_max_wait_ms: i64,",
        "pub iris_poll_interval: Duration,",
        "pub status_max_attempts: usize,",
        "pub status_poll_interval: Duration,",
        "iris_max_wait_ms: 300_000,",
        "iris_poll_interval: Duration::from_secs(5),",
        "status_max_attempts: 3,",
        "status_poll_interval: Duration::from_millis(500),",
        "fn schedule_retry<T>(",
        "fn poll_with_schedule<T>(",
        "pub(crate) fn retry_evm<",
        "pub(crate) fn retry_solana<",
        "pub(crate) fn query_iris_attestation_with_wait(",
    ] {
        assert!(
            bridge.contains(required),
            "host/bridge.rs must own the runtime polling table and retry schedule: {required}"
        );
    }
    for entry in ["bridge_read.rs", "bridge_write.rs"] {
        let source = std::fs::read_to_string(host_src.join(entry)).unwrap();
        for forbidden in [
            "iris_max_wait_ms",
            "iris_poll_interval",
            "status_max_attempts",
            "status_poll_interval",
            "retry_policy.max_attempts()",
            "sleeper.sleep(",
            "from_millis(500)",
            "from_secs(5)",
        ] {
            assert!(
                !source.contains(forbidden),
                "{entry} must consume the runtime polling/retry schedule, not {forbidden:?}"
            );
        }
    }
    let component = root.join("../../components/bridge-transfer/src");
    for entry in ["task.rs", "status.rs"] {
        let source = std::fs::read_to_string(component.join(entry)).unwrap();
        for forbidden in [
            "std::time",
            "Duration",
            "sleep(",
            "backoff",
            "retry_policy",
            "status_max_attempts",
            "status_poll_interval",
            "iris_max_wait_ms",
            "iris_poll_interval",
        ] {
            assert!(
                !source.contains(forbidden),
                "component {entry} must keep scheduling out of machine state: {forbidden:?}"
            );
        }
    }
    let cctp = root.join("../../plugins/cctp/src");
    for entry in ["task.rs", "iris.rs"] {
        let source = std::fs::read_to_string(cctp.join(entry)).unwrap();
        for forbidden in [
            "std::time",
            "Duration",
            "sleep(",
            "backoff",
            "retry_policy",
            "status_max_attempts",
            "status_poll_interval",
            "iris_max_wait_ms",
            "iris_poll_interval",
        ] {
            assert!(
                !source.contains(forbidden),
                "cctp {entry} must keep scheduling out of machine state/outcomes: {forbidden:?}"
            );
        }
    }
}

#[test]
fn approve_write_step_and_broadcast_operations_own_host_boundaries() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/host");
    let bridge = std::fs::read_to_string(root.join("bridge.rs")).unwrap();
    let write = std::fs::read_to_string(root.join("bridge_write.rs")).unwrap();
    assert!(bridge.contains("fn submit_raw_task<'a>("));
    assert!(bridge.contains("SubmitRawTask::new("));
    assert!(write.contains("ApproveTask::new("));
    assert!(write.contains("simulate_approve_task("));
    assert!(write.contains("execute_task_with_ops("));
    assert!(write.contains("&ApproveStepOps"));
    assert!(write.contains("&BurnStepOps"));
    assert!(write.contains("&ReceiveStepOps"));
    assert!(write.contains("SendFrozenTask::new("));
    assert!(write.contains("QuerySignatureTask::new("));
    assert!(write.contains("task.resimulation_failed("));
    let broadcast_start = write.find("fn broadcast_artifact(").unwrap();
    let broadcast_end = write[broadcast_start..]
        .find("\nfn bridge_error_owned_code(")
        .map(|offset| broadcast_start + offset)
        .unwrap();
    let broadcast = &write[broadcast_start..broadcast_end];
    for required in [
        "send_frozen_flow::State::Accepted",
        "send_frozen_flow::State::Duplicate",
        "send_frozen_flow::State::PossiblySent",
        "send_frozen_flow::State::Rejected",
        "send_frozen_flow::State::ChainFailed",
        "send_frozen_flow::State::KnownReject",
        "submit_raw_flow::State::Accepted",
        "submit_raw_flow::State::Rejected",
        "submit_raw_flow::State::PossiblySent",
    ] {
        assert!(
            broadcast.contains(required),
            "broadcast_artifact must consume only the plugin single-operation classification: {required}"
        );
    }
    for removed in [
        "EvmResultClass",
        "outcome.result_class",
        "TxSubmitError",
    ] {
        assert!(
            !broadcast.contains(removed),
            "broadcast_artifact must not infer provider disposition from result/error types: {removed}"
        );
    }
    assert!(
        !bridge.contains("matches!(error, TxSubmitError::JsonRpcError { .. })"),
        "Host tx_error must not infer a Solana broadcast rejection from the provider error variant"
    );
    for removed in [
        "fn reverted_receipt(",
        "fn reissued_preview_report(",
        "match step {",
        "match rstep",
        "match bstep",
        "step == BridgeWriteStep::",
    ] {
        assert!(
            !write.contains(removed),
            "bridge_write must not keep cross-step Host switch or re-judgement: {removed}"
        );
    }
}

#[test]
fn burn_write_step_operation_owns_intent_gate_and_solana_event_order() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/host");
    let write = std::fs::read_to_string(root.join("bridge_write.rs")).unwrap();
    for required in [
        "BurnTask::new(",
        "BurnInput::Intent {",
        "BurnInput::Preview {",
        "BurnInput::Gate {",
        "BurnInput::ReissueReport {",
        "BurnGateTask::Execute(",
        "BurnAllowanceDecision::",
        "execute_burn_task(",
        "execution.requires_event_account()",
        "burn_allowance_decision(",
    ] {
        assert!(
            write.contains(required),
            "bridge_write must route burn through the BurnTask operation boundary: {required}"
        );
    }
    let burn_start = write.find("fn run_burn(").unwrap();
    let receive_start = write.find("fn run_receive(").unwrap();
    let run_burn = &write[burn_start..receive_start];
    assert!(!run_burn.contains("BridgeTransferTask::new("));
    assert!(!run_burn.contains("BridgeErrorCode::ApprovalRequired"));
    assert!(!run_burn.contains("DecideApprovalTask::new("));
    let precheck = write
        .find("let main_identity = deps.signer.slot_identity(slot)?;")
        .unwrap();
    let allocate = write
        .find("deps.signer.allocate_event_account(&allocation_request)?")
        .unwrap();
    let build = write.find("ops.build_resimulation(").unwrap();
    assert!(
        precheck < allocate && allocate < build,
        "Solana burn must verify the main slot, allocate the event account, then re-simulate with the actual public key"
    );
    for removed in [
        "fn new_record(",
        "BridgeErrorCode::ApprovalRequired",
        "execute the approve step for the exact spender and amount before burning",
        "use only the profile native USDC token and designated CCTP spender",
    ] {
        assert!(
            !write.contains(removed),
            "bridge_write must not keep burn Host re-judgement: {removed}"
        );
    }
}

#[test]
fn receive_write_step_operation_owns_intent_gate_and_no_auto_receive() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/host");
    let write = std::fs::read_to_string(root.join("bridge_write.rs")).unwrap();
    for required in [
        "ReceiveTask::new(",
        "ReceiveInput::Intent {",
        "ReceiveInput::Preview {",
        "ReceiveInput::Gate {",
        "ReceiveInput::ReissueReport {",
        "ReceiveGateTask::Execute(",
        "ReceiveGateTask::Reissue(",
        "execute_receive_task(",
        ".into_intent()?",
        "intent.effective_message_id()",
    ] {
        assert!(
            write.contains(required),
            "bridge_write must route receive through the ReceiveTask operation boundary: {required}"
        );
    }
    let receive_start = write.find("fn run_receive(").unwrap();
    let run_receive_end = write.find("pub(crate) fn run_write(").unwrap();
    let run_receive = &write[receive_start..run_receive_end];
    for removed in [
        "BridgeTransferTask::new(",
        "BridgeErrorCode::WrongChain",
        "BridgeErrorCode::DestinationProofMissing",
        "BridgeErrorCode::MessageMismatch",
        "resolved_effective_message_id(&record)",
    ] {
        assert!(
            !run_receive.contains(removed),
            "run_receive must not keep Host re-judgement: {removed}"
        );
    }
    assert!(
        !write.contains("fn execute_step_with_ops("),
        "the shared cross-step execute gate wrapper must be removed"
    );
    assert!(!write.contains("BridgeTransferTask::reissued_preview_report("));
    // The typed broadcast classification stays owned by the EVM SubmitRaw
    // operation (accepted, rejected, possibly-sent).
    let evm = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../plugins/evm/src/task.rs"),
    );
    if let Ok(evm) = evm {
        for required in [
            "submit_raw_flow::State::Accepted",
            "submit_raw_flow::State::Rejected",
            "submit_raw_flow::State::PossiblySent",
        ] {
            assert!(
                evm.contains(required),
                "evm SubmitRaw must keep the typed broadcast classification: {required}"
            );
        }
    }
}

#[test]
fn bridge_diagnostics_are_owned_by_adapters_and_host_only_carries_them() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let host = manifest_dir.join("src/host");
    let bridge = std::fs::read_to_string(host.join("bridge.rs")).unwrap();
    let read = std::fs::read_to_string(host.join("bridge_read.rs")).unwrap();
    let write = std::fs::read_to_string(host.join("bridge_write.rs")).unwrap();
    for removed in [
        "fn sanitize_diagnostic_text(",
        "fn bridge_evm_diagnostics",
        "fn bridge_submit_solana_diagnostics",
        "fn classify_simulation_diagnostic",
        "fn bridge_simulation_diagnostics",
        "fn bridge_simulation_diagnostics_from_tx_error",
        "fn bridge_simulation_diagnostics_from_write_error",
    ] {
        assert!(
            !bridge.contains(removed),
            "host/bridge.rs must not keep duplicate diagnostics judgement: {removed}"
        );
    }
    assert!(
        !bridge.contains("BridgeSimulationDiagnosticCategory::"),
        "host/bridge.rs must not classify provider diagnostics"
    );
    for removed in [
        "fn sanitize_diagnostic_text(",
        "fn bridge_evm_diagnostics",
        "fn bridge_submit_solana_diagnostics",
        "fn classify_simulation_diagnostic",
        "fn bridge_simulation_diagnostics",
        "insufficient funds",
        "blockhash expired",
    ] {
        assert!(
            !write.contains(removed),
            "host/bridge_write.rs must not keep duplicate diagnostics judgement or string parsing: {removed}"
        );
    }
    assert_eq!(
        write.matches("BridgeSimulationDiagnostics::new(").count(),
        1,
        "host/bridge_write.rs may only construct the fixed Host precondition diagnostic"
    );
    assert!(
        write.contains("simulated.bridge_diagnostics()"),
        "host/bridge_write.rs must carry the Solana Simulate diagnosis unchanged"
    );
    assert!(
        write.matches("outcome.bridge_diagnostics()").count() >= 3,
        "host/bridge_write.rs must project EVM/Solana adapter outcomes through bridge_diagnostics()"
    );
    assert!(
        read.contains("diagnostic.bridge_diagnostics()"),
        "host/bridge_read.rs must carry the Iris adapter diagnosis unchanged"
    );

    let evm = std::fs::read_to_string(
        manifest_dir.join("../../plugins/evm/src/task.rs"),
    )
    .unwrap();
    for required in [
        "pub trait EvmOutcomeDiagnostics",
        "fn bridge_diagnostics(&self) -> Option<BridgeSimulationDiagnostics>",
        "fn sanitize_diagnostic_text(",
        "fn project_bridge_diagnostics(",
        "use BridgeSimulationDiagnosticCategory as C;",
        "C::RpcRejected",
        "C::HttpRejected",
        "C::MalformedResponse",
        "diagnostics.with_http_status(status)",
        "diagnostics.with_rpc_error_data(data)",
    ] {
        assert!(
            evm.contains(required),
            "evm adapter must own bounded EVM diagnostics projection: {required}"
        );
    }
    let tx_submit = std::fs::read_to_string(
        manifest_dir.join("../../plugins/tx-submit/src/task.rs"),
    )
    .unwrap();
    for required in [
        "pub fn bridge_diagnostics(&self) -> Option<BridgeSimulationDiagnostics>",
        "fn sanitize_diagnostic_text(",
        "fn classify_simulation_diagnostic(",
        "fn bridge_simulation_diagnostics(",
        "fn bridge_simulation_diagnostics_from_tx_error(",
        "fn bridge_simulation_diagnostics_from_write_error(",
        "use BridgeSimulationDiagnosticCategory as C;",
        "C::RpcRejected",
        "C::Precondition",
        "diagnostics.with_http_status(status)",
        "diagnostics.with_rpc_error_data(data)",
    ] {
        assert!(
            tx_submit.contains(required),
            "tx-submit adapter must own bounded Solana diagnostics projection: {required}"
        );
    }
    let cctp_iris = std::fs::read_to_string(
        manifest_dir.join("../../plugins/cctp/src/iris.rs"),
    )
    .unwrap();
    let cctp_task = std::fs::read_to_string(
        manifest_dir.join("../../plugins/cctp/src/task.rs"),
    )
    .unwrap();
    for required in [
        "pub(crate) fn diagnostic_to_bridge(",
        "use BridgeSimulationDiagnosticCategory as C;",
        "C::IrisTransportError",
        "C::IrisHttpError",
        "C::IrisNonJsonResponse",
        "C::IrisShapeMismatch",
        "diagnostics.with_http_status(status)",
    ] {
        assert!(
            cctp_iris.contains(required),
            "cctp Iris adapter must own bounded Iris diagnostics projection: {required}"
        );
    }
    assert!(
        cctp_task.contains("pub fn bridge_diagnostics(&self) -> Option<BridgeSimulationDiagnostics>"),
        "cctp Iris diagnostic must expose the owner projection"
    );
}

#[test]
fn select_message_operation_owns_candidate_selection_and_host_does_not_guess() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let status = std::fs::read_to_string(
        manifest_dir.join("../../components/bridge-transfer/src/status.rs"),
    )
    .unwrap();
    for required in [
        "pub select_message_flow {",
        "pub struct SelectMessageTask",
        "pub enum SelectMessageOutcome",
        "SelectMessageOutcome::NoCandidate",
        "SelectMessageOutcome::SelectionRequired",
        "SelectMessageOutcome::WrongMessage",
        "fn judge_select_message(",
    ] {
        assert!(
            status.contains(required),
            "bridge-transfer SelectMessage operation must own candidate selection: {required}"
        );
    }
    for forbidden in [
        "BridgeCandidateSelection",
        "pub fn requires_selection",
    ] {
        assert!(
            !status.contains(forbidden),
            "bridge-transfer must withdraw old candidate selection entry: {forbidden:?}"
        );
    }
    let task = std::fs::read_to_string(
        manifest_dir.join("../../components/bridge-transfer/src/task.rs"),
    )
    .unwrap();
    assert!(
        task.contains("SelectMessageTask::new()"),
        "receive write intent must validate explicit message selection through SelectMessageTask"
    );
    let read = std::fs::read_to_string(manifest_dir.join("src/host/bridge_read.rs")).unwrap();
    assert!(
        read.contains("SelectMessageTask::new("),
        "Host bridge_read must select source/recorded message candidates through SelectMessageTask"
    );
    for forbidden in [
        "BridgeCandidateSelection",
        "requires_selection(",
        "selection.select(",
        "expected_message_id.and_then(|wanted|",
        "candidates.len() > 1",
        "candidates.first().cloned()",
    ] {
        assert!(
            !read.contains(forbidden),
            "Host bridge_read must not keep duplicate candidate selection/guessing: {forbidden:?}"
        );
    }
}

#[test]
fn resolve_evidence_operation_owns_source_status_evidence_and_removes_duplicate_paths() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let status = std::fs::read_to_string(
        manifest_dir.join("../../components/bridge-transfer/src/status.rs"),
    )
    .unwrap();
    for required in [
        "pub resolve_evidence_flow {",
        "terminal {\n            Matched, PendingVerification, Conflicting,\n            IdentityMismatch, InvalidAttestation\n        }",
        "pub enum ResolveEvidenceOutcome {",
        "PendingVerification(ResolvedEvidence)",
        "Conflicting(ResolvedEvidence)",
        "pub enum ResolvedEvidence {",
        "Status(StatusResolution)",
        "pub struct ObservedSourceEvidence<'a>",
        "pub struct ObservedProofEvidence<'a>",
        "pub struct StatusResolution {",
        "fn judge_status(",
        "fn judge_record_evidence(",
        "fn judge_observed_evidence(",
        "fn effective_message_id(",
        "fn rebuild_with_confirmed_approve(",
        "fn rebuild_with_confirmed_burn(",
        "fn rebuild_status_only(",
        "fn rebuild_with_confirmed_receive(",
        "fn record_with_attested_message_fact(",
        "fn chain_tx_from_last_known(",
        "\"destinationConsumed\"",
        "\"destinationCreditEvidence\"",
    ] {
        assert!(
            status.contains(required),
            "bridge-transfer ResolveEvidence must own source/status evidence: {required:?}"
        );
    }
    let read = std::fs::read_to_string(manifest_dir.join("src/host/bridge_read.rs")).unwrap();
    for required in [
        "InspectTransferTask::new(",
        "InspectTransferInput::Inspect {",
        "ResolveEvidenceTask::new(",
        "fn read_status_report(",
        "apply_status_transitions(",
        "fn proof_evidence_state(",
    ] {
        assert!(
            read.contains(required),
            "Host bridge_read must route status evidence through InspectTransfer and ResolveEvidence: {required:?}"
        );
    }
    for removed in [
        "fn build_status_report(",
        "fn rebuild_with_confirmed_approve(",
        "fn rebuild_with_confirmed_burn(",
        "fn rebuild_status_only(",
        "fn rebuild_with_confirmed_receive(",
        "fn attestation_status_from_outcome(",
        "fn chain_tx_from_last_known(",
        "fn source_observation_state(",
        "record_with_attested_message_fact(",
        "destinationConsumed",
        "destinationCreditEvidence",
        "destinationThirdPartyTx",
    ] {
        assert!(
            !read.contains(removed),
            "Host bridge_read must not retain duplicate source/status evidence path: {removed:?}"
        );
    }
    let bridge = std::fs::read_to_string(manifest_dir.join("src/host/bridge.rs")).unwrap();
    assert!(
        !bridge.contains("fn record_with_attested_message_fact("),
        "Host bridge.rs must not retain the record rebuild helper"
    );
    let store =
        std::fs::read_to_string(manifest_dir.join("../../plugins/store/src/bridge.rs")).unwrap();
    for removed in ["fn effective_message_id(", "\"attestedMessageId\""] {
        assert!(
            !store.contains(removed),
            "store bridge.rs must not derive effective message identity itself: {removed:?}"
        );
    }
}

#[test]
fn credit_evidence_judgement_is_owned_once_by_resolve_evidence_and_removes_duplicate_paths() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let status = std::fs::read_to_string(
        manifest_dir.join("../../components/bridge-transfer/src/status.rs"),
    )
    .unwrap();
    for required in [
        "enum DestinationCreditEvidence {",
        "NotConsumed,",
        "Credited(BridgeTransactionIdentity),",
        "CreditEvidenceMissingTransaction,",
        "ConsumedWithoutCreditEvidence,",
        "fn judge_destination_credit_evidence(",
    ] {
        assert!(
            status.contains(required),
            "ResolveEvidence must own the single typed destination credit judgement: {required:?}"
        );
    }
    for (needle, expected) in [
        ("\"destinationConsumed\"", 1usize),
        ("\"destinationCreditEvidence\"", 1),
        ("\"destinationThirdPartyTx\"", 1),
        (
            "message already consumed on the destination chain by a third party; verified destination credit evidence; do not resend",
            1,
        ),
        (
            "message already consumed but destination credit evidence is missing; verify manually",
            1,
        ),
        (
            "verify the destination credit evidence manually; never resend a consumed message",
            1,
        ),
    ] {
        assert_eq!(
            status.matches(needle).count(),
            expected,
            "ResolveEvidence must derive/emit destination credit evidence once: {needle:?}"
        );
    }
    for duplicate in [
        "let consumed = fact_value(",
        "let credit_evidence = fact_value(",
    ] {
        assert!(
            !status.contains(duplicate),
            "ResolveEvidence must not keep duplicate raw credit fact derivation: {duplicate:?}"
        );
    }
    let read = std::fs::read_to_string(manifest_dir.join("src/host/bridge_read.rs")).unwrap();
    let store =
        std::fs::read_to_string(manifest_dir.join("../../plugins/store/src/bridge.rs")).unwrap();
    let task = std::fs::read_to_string(
        manifest_dir.join("../../components/bridge-transfer/src/task.rs"),
    )
    .unwrap();
    for (label, source) in [
        ("Host bridge_read", read.as_str()),
        ("store bridge", store.as_str()),
        ("component task", task.as_str()),
    ] {
        for forbidden in [
            "destinationConsumed",
            "destinationCreditEvidence",
            "destinationThirdPartyTx",
            "judge_destination_credit_evidence(",
        ] {
            assert!(
                !source.contains(forbidden),
                "{label} must not duplicate the ResolveEvidence credit evidence judgement: {forbidden:?}"
            );
        }
    }
}

#[test]
fn resume_transfer_operation_owns_restored_steps_and_next_step_and_removes_duplicate_paths() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let status = std::fs::read_to_string(
        manifest_dir.join("../../components/bridge-transfer/src/status.rs"),
    )
    .unwrap();
    for required in [
        "pub resume_transfer_flow {",
        "terminal { Restored, AwaitProof, ReceivePossible, Complete, ManualIntervention }",
        "pub struct ResumeTransferTask",
        "pub struct ResumeTransferInput<'a>",
        "pub enum ResumeTransferOutcome {",
        "Restored(ResumeTransferAnswer)",
        "AwaitProof(ResumeTransferAnswer)",
        "ReceivePossible(ResumeTransferAnswer)",
        "Complete(ResumeTransferAnswer)",
        "ManualIntervention(ResumeTransferAnswer)",
        "fn judge_resume_transfer(",
        "fn resume_terminal(",
        "restored completed steps: {}",
        "reattest only requests a fresh Iris attestation; it never authorizes a chain operation",
    ] {
        assert!(
            status.contains(required),
            "bridge-transfer ResumeTransfer operation must own restored steps and next step: {required:?}"
        );
    }
    for forbidden in [
        "BridgeResumePlan",
        "fn from_record(",
        "resume: bool",
        "fatal_error: Some(resume_error)",
    ] {
        assert!(
            !status.contains(forbidden),
            "bridge-transfer must withdraw the old from_record state re-derivation: {forbidden:?}"
        );
    }
    let read = std::fs::read_to_string(manifest_dir.join("src/host/bridge_read.rs")).unwrap();
    for required in [
        "ResumeTransferTask::new(",
        "ResumeTransferInput {",
        "answer.next_step()",
        "answer.warnings()",
        "answer.action() == BridgeResumeAction::Complete",
        "answer.manual_intervention_error()",
    ] {
        assert!(
            read.contains(required),
            "Host bridge_read must consume ResumeTransfer answers: {required:?}"
        );
    }
    for forbidden in [
        "BridgeResumePlan",
        "BridgeResumePlan::from_record",
        "restored completed steps:",
        "reattest only requests a fresh Iris attestation",
        "fatal_error.take()",
    ] {
        assert!(
            !read.contains(forbidden),
            "Host bridge_read must not keep duplicate resume judgement: {forbidden:?}"
        );
    }
    let store =
        std::fs::read_to_string(manifest_dir.join("../../plugins/store/src/bridge.rs")).unwrap();
    for required in [
        "fn is_provenance_first_binding(",
        "BridgeStepState::Confirmed | BridgeStepState::Skipped => {",
    ] {
        assert!(
            store.contains(required),
            "store bridge.rs must keep the single provenance/immutable-step rule: {required:?}"
        );
    }
    for forbidden in [
        "\n        BridgeStepState::Skipped => {",
        "let provenance_first_binding = current_pointer.is_none()",
    ] {
        assert!(
            !store.contains(forbidden),
            "store bridge.rs must not keep duplicate status/state branches: {forbidden:?}"
        );
    }
}

#[test]
fn inspect_transfer_and_refresh_proof_operations_own_status_progress_proof_and_receive_answers() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let status = std::fs::read_to_string(
        manifest_dir.join("../../components/bridge-transfer/src/status.rs"),
    )
    .unwrap();
    for required in [
        "pub refresh_proof_flow {",
        "terminal { Ready, Pending, Expired, RateLimited, InvalidProof }",
        "pub struct RefreshProofTask",
        "pub struct RefreshProofInput<'a>",
        "pub enum RefreshProofOutcome {",
        "Ready(RefreshProofAnswer)",
        "Pending(RefreshProofAnswer)",
        "Expired(RefreshProofAnswer)",
        "RateLimited(RefreshProofAnswer)",
        "InvalidProof(RefreshProofAnswer)",
        "fn judge_refresh_proof(",
        "pub inspect_transfer_flow {",
        "terminal { Progress, Partial, ManualIntervention, NotFound, AmbiguousSource }",
        "pub struct InspectTransferTask",
        "pub enum InspectTransferInput<'a> {",
        "pub enum InspectTransferOutcome {",
        "Progress(InspectTransferAnswer)",
        "Partial(InspectTransferAnswer)",
        "ManualIntervention(InspectTransferAnswer)",
        "NotFound",
        "AmbiguousSource",
        "fn judge_inspect_transfer(",
    ] {
        assert!(
            status.contains(required),
            "bridge-transfer InspectTransfer/RefreshProof must own status and proof answers: {required:?}"
        );
    }
    for forbidden in [
        "fn proof_status_from_state(",
        "fn status_resolution(",
    ] {
        assert!(
            !status.contains(forbidden),
            "bridge-transfer must withdraw duplicate proof/status derivation: {forbidden:?}"
        );
    }
    let read = std::fs::read_to_string(manifest_dir.join("src/host/bridge_read.rs")).unwrap();
    for required in [
        "InspectTransferTask::new(",
        "InspectTransferInput::Inspect {",
        "fn inspect_transfer_answer(",
        "pub(crate) fn proof_evidence_state(",
        "ResumeTransferTask::new(",
    ] {
        assert!(
            read.contains(required),
            "Host bridge_read must consume the InspectTransfer/RefreshProof answer: {required:?}"
        );
    }
    for forbidden in [
        "ResolveEvidenceInput::Status {",
        "status_resolution(",
        "fn proof_status_from_state(",
    ] {
        assert!(
            !read.contains(forbidden),
            "Host bridge_read must not keep duplicate status/proof derivation: {forbidden:?}"
        );
    }
    let write = std::fs::read_to_string(manifest_dir.join("src/host/bridge_write.rs")).unwrap();
    for required in [
        "RefreshProofTask::new(",
        "RefreshProofInput {",
        "proof_evidence_state(&outcome)",
    ] {
        assert!(
            write.contains(required),
            "Host bridge_write receive must consume the shared RefreshProof answer: {required:?}"
        );
    }
    for forbidden in [
        "IrisAttestationResultClass::RateLimited",
        "IrisAttestationResultClass::Unavailable",
        "IrisAttestationResultClass::Refused",
        "wait for the Iris attestation or query status later",
        "request a fresh attestation from Iris before receive",
        "wait for Iris rate limiting to clear and retry status",
        "inspect the Iris endpoint manually; progress is preserved",
        "fix the Iris attestation request before retrying",
    ] {
        assert!(
            !write.contains(forbidden),
            "Host bridge_write must not keep duplicate receive proof-state mapping: {forbidden:?}"
        );
    }
    let cctp_message = std::fs::read_to_string(
        manifest_dir.join("../../plugins/cctp/src/message.rs"),
    )
    .unwrap();
    assert!(
        cctp_message.contains("pub(crate) fn verify_proof("),
        "cctp must keep protocol proof binding on the same message"
    );
    let store =
        std::fs::read_to_string(manifest_dir.join("../../plugins/store/src/bridge.rs")).unwrap();
    for forbidden in ["fn effective_message_id(", "\"attestedMessageId\""] {
        assert!(
            !store.contains(forbidden),
            "store bridge.rs must not re-derive proof/status identity: {forbidden:?}"
        );
    }
}
