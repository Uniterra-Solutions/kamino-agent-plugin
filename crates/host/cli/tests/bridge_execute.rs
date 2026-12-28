mod bridge_support;

#[path = "../src/bridge_cli.rs"]
mod bridge_cli;

use bridge_support::*;
use serde_json::{Value, json};
use uniclaviger_data::bridge::*;
use uniclaviger_data::shapes::{MintId, RequestId, Revision, Timestamp, WalletAddress};
use uniclaviger_data::write::SignatureBytes;
use uniclaviger_store::BridgeRecordTask;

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

fn preview_file_count(h: &BridgeHarness) -> usize {
    let dir = h
        .root
        .path()
        .join("store")
        .join("bridge-previews")
        .join("v1");
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                .count()
        })
        .unwrap_or(0)
}

fn ethereum_receive_message(source_payer: &WalletAddress) -> (Vec<u8>, MessageId) {
    let recipient = PAYER_EVM_OTHER;
    let raw = build_burn_message(
        BridgeChain::SolanaMainnetBeta,
        BridgeChain::EthereumMainnet,
        100_000_000,
        evm_word(recipient),
        source_payer.bytes(),
        [0x66u8; 32],
        2000,
        2000,
        0,
        600_000,
        400_000_000,
    );
    let id = message_id_of(&raw);
    (raw, id)
}

#[allow(clippy::too_many_arguments)]
fn insert_confirmed_solana_burn_record(
    h: &BridgeHarness,
    transfer_id: &str,
    raw: &[u8],
    message_id: MessageId,
    source_payer: &WalletAddress,
    destination_recipient: &str,
    event_account: &WalletAddress,
    now: Timestamp,
) -> BridgeTransferId {
    let route =
        BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::EthereumMainnet).unwrap();
    let transfer_id = BridgeTransferId::parse(transfer_id).unwrap();
    let payer = ChainAccountAddress::solana(source_payer.clone());
    let recipient = BridgeRecipient::evm(
        BridgeChain::EthereumMainnet,
        EvmAddress::parse(destination_recipient).unwrap(),
    )
    .unwrap();
    let amount = UsdcAmount::parse_decimal("100").unwrap();
    let fee_bound = UsdcFee::parse_decimal("0.5").unwrap();
    let approve = BridgeStepRecord::new(
        BridgeWriteStep::Approve,
        BridgeStepState::Skipped,
        None,
        None,
    )
    .unwrap();
    let burn_tx = BridgeTransactionIdentity::solana(SignatureBytes::from_bytes([9u8; 64]));
    let burn = BridgeStepRecord::new(
        BridgeWriteStep::Burn,
        BridgeStepState::Confirmed,
        Some(burn_tx.clone()),
        None,
    )
    .unwrap();
    let receive = BridgeStepRecord::new(
        BridgeWriteStep::Receive,
        BridgeStepState::NotStarted,
        None,
        None,
    )
    .unwrap();
    let verified = VerifiedTransferFacts::new(
        CctpDomain::new(5).unwrap(),
        CctpDomain::new(0).unwrap(),
        NativeUsdcAsset::solana(MintId(USDC_MINT.to_string())).unwrap(),
        amount,
        recipient.clone(),
    )
    .unwrap();
    let record = BridgeTransferRecord::new(
        transfer_id.clone(),
        route,
        RequestId(format!("req-{transfer_id}")),
        payer,
        recipient,
        amount,
        BridgeMode::Standard,
        fee_bound,
        BridgeTransferStatus::BurnConfirmed,
        BridgeNextStep::WaitForAttestation,
        Some(burn_tx),
        Some(message_id),
        Some(verified),
        approve,
        burn,
        receive,
        vec![LastKnownFact::new("eventAccount", event_account.as_str(), now).unwrap()],
        now,
    )
    .unwrap();
    let stored = BridgeRecordTask::new(&h.root.store()).run(record, Revision::INITIAL, now);
    assert!(matches!(
        stored,
        uniclaviger_data::contracts::ProcessResult::Completed(_)
    ));
    transfer_id
}

#[test]
fn approve_simulate_then_execute_confirms_once() {
    let mut h = BridgeHarness::new("approve-exec");
    let payer = h.signer.evm_address();
    h.evm.push_on(
        ETH_URL,
        "eth_call",
        rpc::ScriptReply::Result(Value::String(format!("0x{:064x}", 10u64))),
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
    let sim: Value = serde_json::from_str(&output).unwrap();
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    h.evm.set_auto_receipt_success(Vec::new());
    let exec = execute_with_digest(argv, &digest);
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 0, "{output}");
    let done: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(done["stepResult"], "confirmed");
    assert_eq!(done["transferStatus"], "approve_confirmed");
    assert_eq!(done["nextStep"], "burn");
    assert_eq!(done["submitted"], "true");
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 1);
    assert_eq!(h.signer.stats().evm_sign_calls, 1);
}

#[test]
#[allow(clippy::too_many_lines)]
fn burn_and_solana_receive_execute_once_and_reject_replay() {
    let mut h = BridgeHarness::new("burn-receive-exec");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let raw = build_burn_message(
        BridgeChain::EthereumMainnet,
        BridgeChain::SolanaMainnetBeta,
        100_000_000,
        derive_ata(&recipient).bytes(),
        evm_word(h.signer.evm_address().as_str()),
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
    let argv = burn_argv(&h, &recipient);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    let transfer_id = sim["transferId"].as_str().unwrap().to_string();
    assert_eq!(h.signer.stats().sign_calls, 0);

    let exec = execute_with_digest(argv.clone(), &digest);
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 0, "{output}");
    let done: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(done["stepResult"], "confirmed");
    assert_eq!(done["transferStatus"], "burn_confirmed");
    assert_eq!(done["messageId"], message_id.to_hex());
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 1);
    assert_eq!(h.signer.stats().evm_sign_calls, 1);

    // Replaying the same execute digest creates no second claim, signature or send.
    let (_, replay_output) = run_argv(&mut h, &exec);
    let replay: Value = serde_json::from_str(&replay_output).unwrap();
    assert_eq!(replay["submitted"], "false");
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 1);
    assert_eq!(h.signer.stats().evm_sign_calls, 1);

    // Valid receive simulate then execute on Solana.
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
    let receive_sim: Value = serde_json::from_str(&output).unwrap();
    let receive_digest = receive_sim["confirmationDigest"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(receive_sim["stepResult"], "simulated");
    assert_eq!(h.solana.count_method("simulateTransaction"), 1);
    let signs_before = h.signer.stats().solana_sign_calls;
    h.iris
        .push_message(iris::IrisReply::ok(iris_ready_body(&raw, &proof)));
    let receive_exec = execute_with_digest(receive_argv.clone(), &receive_digest);
    let (code, output) = run_argv(&mut h, &receive_exec);
    assert_eq!(code, 0, "{output}");
    let receive_done: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(receive_done["stepResult"], "completed");
    assert_eq!(receive_done["transferStatus"], "completed");
    assert_eq!(receive_done["submitted"], "true");
    assert_eq!(receive_done["nextStep"], "complete");
    assert!(receive_done["destinationTx"].is_object());
    assert_eq!(h.solana.count_method("sendTransaction"), 1);
    assert_eq!(h.signer.stats().solana_sign_calls, signs_before + 1);

    // Replaying receive execute cannot send twice.
    let (_, replay_receive_output) = run_argv(&mut h, &receive_exec);
    let replay_receive: Value = serde_json::from_str(&replay_receive_output).unwrap();
    assert_eq!(replay_receive["submitted"], "false");
    assert_eq!(h.solana.count_method("sendTransaction"), 1);
    assert_eq!(h.signer.stats().solana_sign_calls, signs_before + 1);
}

#[test]
#[allow(clippy::too_many_lines)]
fn solana_source_to_ethereum_receive_execute_uses_single_evm_signature() {
    let mut h = BridgeHarness::new("sol-eth-receive");
    let now = h.clock.now();
    let source_payer = h.signer.solana_wallet();
    let event_account =
        WalletAddress::parse("BPDK5gCzy8Hwad2axp3xnwQpVQ6hhea7fCH4JjgKcQVu").unwrap();
    let (raw, message_id) = ethereum_receive_message(&source_payer);
    h.solana.set_account(
        &event_account,
        Some(message_sent_account_value(&raw, &source_payer)),
    );
    let transfer_id = insert_confirmed_solana_burn_record(
        &h,
        "transfer-sol-eth-001",
        &raw,
        message_id,
        &source_payer,
        PAYER_EVM_OTHER,
        &event_account,
        now,
    );
    let proof = vec![0xCDu8; 65];
    let receive_payer = h.signer.evm_address();
    let receive_argv = vec![
        "receive".into(),
        "--transfer-id".into(),
        transfer_id.as_str().into(),
        "--destination".into(),
        "ethereum-mainnet".into(),
        "--payer".into(),
        receive_payer.as_str().into(),
        "--json".into(),
    ];
    h.iris
        .push_message(iris::IrisReply::ok(iris_ready_body(&raw, &proof)));
    let (code, output) = run_argv(&mut h, &receive_argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(sim["stepResult"], "simulated");
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    assert_eq!(h.evm.count_method("eth_estimateGas"), 1);
    assert_eq!(h.signer.stats().sign_calls, 0);

    h.evm.set_auto_receipt_success(Vec::new());
    h.iris
        .push_message(iris::IrisReply::ok(iris_ready_body(&raw, &proof)));
    let exec = execute_with_digest(receive_argv, &digest);
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 0, "{output}");
    let done: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(done["stepResult"], "completed");
    assert_eq!(done["transferStatus"], "completed");
    assert_eq!(done["submitted"], "true");
    assert_eq!(done["destinationTx"]["chain"], "ethereum-mainnet");
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 1);
    assert_eq!(h.signer.stats().evm_sign_calls, 1);
    assert_eq!(h.signer.stats().solana_sign_calls, 0);
}

#[test]
fn local_signature_verification_failure_means_zero_broadcast() {
    let mut h = BridgeHarness::new("local-verify-fail");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let raw = build_burn_message(
        BridgeChain::EthereumMainnet,
        BridgeChain::SolanaMainnetBeta,
        100_000_000,
        derive_ata(&recipient).bytes(),
        evm_word(h.signer.evm_address().as_str()),
        [0x77u8; 32],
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
    h.signer.set_mode(signer::FakeSignerMode::WrongSignature);
    let exec = execute_with_digest(argv, &digest);
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "failed");
    assert_eq!(value["submitted"], "false");
    assert_eq!(value["error"]["code"], "invalid_signature");
    assert!(value["sourceTx"].is_null());
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
    assert_eq!(h.evm.count_method("eth_getTransactionReceipt"), 0);
    assert_eq!(h.signer.stats().evm_sign_calls, 1);
}

#[test]
#[allow(clippy::too_many_lines)]
fn invalid_attestation_proof_is_rejected_at_receive_simulate_without_digest_or_effect() {
    let mut h = BridgeHarness::new("invalid-proof");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let raw = build_burn_message(
        BridgeChain::EthereumMainnet,
        BridgeChain::SolanaMainnetBeta,
        100_000_000,
        derive_ata(&recipient).bytes(),
        evm_word(h.signer.evm_address().as_str()),
        [0x88u8; 32],
        2000,
        2000,
        0,
        600_000,
        400_000_000,
    );
    h.evm
        .set_auto_receipt_success(vec![evm_message_sent_log(&raw)]);
    let burn = burn_argv(&h, &recipient);
    let (code, output) = run_argv(&mut h, &burn);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let burn_digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    let transfer_id = sim["transferId"].as_str().unwrap().to_string();
    let burn_exec = execute_with_digest(burn, &burn_digest);
    let (code, output) = run_argv(&mut h, &burn_exec);
    assert_eq!(code, 0, "{output}");
    let signs_before = h.signer.stats().sign_calls;
    let previews_before = preview_file_count(&h);
    let sends_before = h.solana.count_method("sendTransaction");

    // A structurally shaped 65-byte attestation whose signatures are invalid
    // makes the on-chain re-simulation revert. No preview/digest is created.
    let invalid_proof = vec![0u8; 65];
    h.iris
        .push_message(iris::IrisReply::ok(iris_ready_body(&raw, &invalid_proof)));
    h.solana.push(
        "simulateTransaction",
        rpc::ScriptReply::Result(json!({
            "context": {"slot": 300_000_001u64},
            "value": {
                "err": {"InstructionError": [0, {"Custom": 1}]},
                "logs": ["invalid attestation proof"],
                "unitsConsumed": 1000u64
            }
        })),
    );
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
    let rejected: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(rejected["stepResult"], "simulation_failed");
    assert_eq!(rejected["submitted"], "false");
    assert!(rejected["confirmationDigest"].is_null());
    assert!(rejected["expiresAt"].is_null());
    assert!(rejected["error"].is_object());
    assert_eq!(h.signer.stats().sign_calls, signs_before);
    assert_eq!(h.solana.count_method("sendTransaction"), sends_before);
    assert_eq!(preview_file_count(&h), previews_before);
}

#[test]
#[allow(clippy::too_many_lines)]
fn invalid_attestation_proof_is_rejected_at_ethereum_receive_simulate_with_zero_effect() {
    let mut h = BridgeHarness::new("invalid-proof-eth");
    let now = h.clock.now();
    let source_payer = h.signer.solana_wallet();
    let event_account =
        WalletAddress::parse("BPDK5gCzy8Hwad2axp3xnwQpVQ6hhea7fCH4JjgKcQVu").unwrap();
    let (raw, message_id) = ethereum_receive_message(&source_payer);
    h.solana.set_account(
        &event_account,
        Some(message_sent_account_value(&raw, &source_payer)),
    );
    let transfer_id = insert_confirmed_solana_burn_record(
        &h,
        "transfer-sol-eth-invalid-proof",
        &raw,
        message_id,
        &source_payer,
        PAYER_EVM_OTHER,
        &event_account,
        now,
    );
    let invalid_proof = vec![0u8; 65];
    h.iris
        .push_message(iris::IrisReply::ok(iris_ready_body(&raw, &invalid_proof)));
    // On-chain receive simulation rejects the invalid attestation signature proof.
    h.evm.push_on(
        ETH_URL,
        "eth_estimateGas",
        rpc::ScriptReply::error(-32_000, "execution reverted: invalid attestation"),
    );
    let receive_payer = h.signer.evm_address();
    let receive_argv = vec![
        "receive".into(),
        "--transfer-id".into(),
        transfer_id.as_str().into(),
        "--destination".into(),
        "ethereum-mainnet".into(),
        "--payer".into(),
        receive_payer.as_str().into(),
        "--json".into(),
    ];
    let (code, output) = run_argv(&mut h, &receive_argv);
    assert_eq!(code, 1, "{output}");
    let rejected: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(rejected["stepResult"], "simulation_failed");
    assert_eq!(rejected["submitted"], "false");
    assert!(rejected["confirmationDigest"].is_null());
    assert!(rejected["expiresAt"].is_null());
    assert!(rejected["error"].is_object());
    assert_eq!(h.signer.stats().sign_calls, 0);
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
    assert_eq!(h.evm.count_method("eth_getTransactionReceipt"), 0);
}
