mod bridge_support;

#[path = "../src/bridge_cli.rs"]
mod bridge_cli;

use bridge_support::*;
use serde_json::{Value, json};
use uniclaviger_data::bridge::*;
use uniclaviger_data::shapes::{MintId, RequestId, Revision, Timestamp, WalletAddress};
use uniclaviger_data::write::SignatureBytes;
use uniclaviger_evm::{DecodeTransactionInput, DecodeTransactionTask, DecodedEvmTransaction};
use uniclaviger_store::{
    BridgePreviewTask, BridgeRecordTask, ClaimStepPreviewOutcome, ClaimStepPreviewTask,
    LegacyCleanupPermission,
};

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
    let route = BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::EthereumMainnet);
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

fn solana_burn_argv(h: &BridgeHarness, payer_wallet: &WalletAddress) -> Vec<String> {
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

fn solana_burn_raw_for(payer_wallet: &WalletAddress) -> Vec<u8> {
    build_burn_message(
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
    )
}

fn prepare_solana_burn_harness(h: &BridgeHarness) -> (WalletAddress, WalletAddress, Vec<u8>) {
    let payer_wallet = h.signer.solana_wallet();
    seed_solana_accounts(h, &payer_wallet);
    let raw = solana_burn_raw_for(&payer_wallet);
    h.solana
        .set_default_account_value(Some(message_sent_account_value(&raw, &payer_wallet)));
    (payer_wallet, h.signer.solana_wallet(), raw)
}

fn collect_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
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

#[test]
#[allow(clippy::too_many_lines)]
fn solana_source_burn_execute_uses_main_slot_and_event_account_two_signatures() {
    let mut h = BridgeHarness::new("sol-burn-exec");
    let (payer_wallet, _, raw) = prepare_solana_burn_harness(&h);
    let message_id = message_id_of(&raw);
    let argv = solana_burn_argv(&h, &payer_wallet);

    // Simulate-only never contacts the signer and never allocates an event
    // capability; it compiles with the simulation-only event address.
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(sim["stepResult"], "simulated");
    assert_eq!(sim["submitted"], "false");
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    let transfer_id = sim["transferId"].as_str().unwrap().to_string();
    assert_eq!(h.signer.stats().identity_calls, 0);
    assert_eq!(h.signer.stats().sign_calls, 0);
    assert_eq!(h.signer.stats().event_allocate_calls, 0);
    assert_eq!(h.signer.stats().event_sign_calls, 0);
    assert_eq!(h.solana.count_method("simulateTransaction"), 1);
    assert_eq!(h.solana.count_method("sendTransaction"), 0);

    // Execute re-simulates with a freshly allocated one-time event account,
    // checks the separate main slot identity, signs both identities and
    // broadcasts the frozen two-signature bytes once.
    let exec = execute_with_digest(argv, &digest);
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 0, "{output}");
    let done: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(done["stepResult"], "confirmed");
    assert_eq!(done["transferStatus"], "burn_confirmed");
    assert_eq!(done["submitted"], "true");
    assert_eq!(done["messageId"], message_id.to_hex());
    assert_eq!(done["nextStep"], "wait_for_attestation");
    let stats = h.signer.stats();
    assert_eq!(stats.identity_calls, 1);
    assert_eq!(stats.event_allocate_calls, 1);
    assert_eq!(stats.event_sign_calls, 1);
    assert_eq!(stats.solana_sign_calls, 1);
    assert_eq!(stats.sign_calls, 2);
    assert_eq!(stats.event_wipe_calls, 1);
    assert_eq!(stats.event_retire_calls, 0);
    assert_eq!(h.solana.count_method("sendTransaction"), 1);
    let sent = h.solana.sent_transactions();
    assert_eq!(sent.len(), 1);
    let event_wallet = h.signer.last_event_public_key().unwrap();
    assert_eq!(sent[0][0], 2, "two signatures in the frozen transaction");

    // Verify the frozen bytes bind both public identities and the message.
    use sha2::{Digest, Sha256};
    use uniclaviger_data::write::MessageDigest;
    let message_offset = 1 + 2 * 64;
    let message_digest = {
        let hash = Sha256::digest(&sent[0][message_offset..]);
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(&hash);
        MessageDigest::from_bytes(bytes)
    };
    let envelope = FrozenSignedBytes::new(
        BridgeChain::SolanaMainnetBeta,
        sent[0].clone(),
        message_digest,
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

    // Record carries only public key, event signature and message digest; it
    // never stores a complete signed transaction or any signing secret.
    let now = h.clock.now();
    let record = match BridgeRecordTask::new(&h.root.store()).load(
        &BridgeTransferId::parse(&transfer_id).unwrap(),
        now,
        LegacyCleanupPermission::Permitted,
    ) {
        uniclaviger_data::contracts::ProcessResult::Completed((_, record)) => record,
        other => panic!("record load failed: {other:?}"),
    };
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
    assert!(
        fact("eventFrozenSignedBytes").is_none(),
        "record must never persist complete signed transaction bytes"
    );

    let secret_hex = h.signer.last_event_secret_hex().unwrap();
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
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let lower = text.to_ascii_lowercase();
        assert!(!text.contains(&secret_hex), "secret leaked into {:?}", file);
        assert!(!lower.contains("private key"));
        assert!(!lower.contains(&secret_hex));
        assert!(
            !text.contains(&sent_b64),
            "complete signed transaction base64 persisted in {:?}",
            file
        );
        assert!(
            !lower.contains(&sent_hex),
            "complete signed transaction hex persisted in {:?}",
            file
        );
    }
    let output_lower = output.to_ascii_lowercase();
    assert!(!output_lower.contains(&secret_hex));
    assert!(!output_lower.contains("private key"));
}

#[test]
#[allow(clippy::too_many_lines)]
fn solana_source_unknown_resends_only_same_bytes_and_definite_failure_retires() {
    let mut h = BridgeHarness::new("sol-burn-unknown");
    let (payer_wallet, _, raw) = prepare_solana_burn_harness(&h);
    let argv = solana_burn_argv(&h, &payer_wallet);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    let transfer_id = sim["transferId"].as_str().unwrap().to_string();
    let _ = raw;

    // Ambiguous send retains the local frozen bytes and never retires the
    // capability silently.
    h.solana.push("sendTransaction", rpc::ScriptReply::Timeout);
    let exec = execute_with_digest(argv.clone(), &digest);
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 1, "{output}");
    let unknown: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(unknown["stepResult"], "unknown");
    assert_eq!(unknown["submitted"], "unknown");
    assert_eq!(unknown["transferStatus"], "burn_unknown");
    assert_eq!(unknown["error"]["code"], "submit_unknown");
    assert_eq!(unknown["diagnostics"]["category"], "timeout");
    let stats = h.signer.stats();
    assert_eq!(stats.event_allocate_calls, 1);
    assert_eq!(stats.event_sign_calls, 1);
    assert_eq!(stats.event_retire_calls, 0);
    let sent_bytes = h.solana.sent_transactions();
    assert_eq!(sent_bytes.len(), 1);
    let event_account = h.signer.last_event_public_key().unwrap();
    let now = h.clock.now();
    let record_before = match BridgeRecordTask::new(&h.root.store()).load(
        &BridgeTransferId::parse(&transfer_id).unwrap(),
        now,
        LegacyCleanupPermission::Permitted,
    ) {
        uniclaviger_data::contracts::ProcessResult::Completed((_, record)) => record,
        other => panic!("record load failed: {other:?}"),
    };
    assert!(
        record_before
            .last_known()
            .iter()
            .all(|fact| fact.key() != "eventFrozenSignedBytes"),
        "record must never persist complete signed transaction bytes"
    );

    // Re-running the same execute never rebuilds the event account or
    // re-burns; status/resume also never re-send.
    h.solana.clear_trace();
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 1, "{output}");
    let refused: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(refused["stepResult"], "failed", "{output}");
    assert_eq!(refused["error"]["code"], "submit_unknown", "{output}");
    assert_eq!(refused["submitted"], "false", "{output}");
    assert_eq!(h.solana.count_method("sendTransaction"), 0);
    assert_eq!(h.signer.stats().event_allocate_calls, 1);
    assert_eq!(h.signer.stats().event_sign_calls, 1);
    assert_eq!(h.signer.stats().event_retire_calls, 0);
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
    assert_eq!(value["stepResult"], "unknown");
    assert_eq!(h.solana.count_method("sendTransaction"), 0);
    assert_eq!(h.signer.stats().event_allocate_calls, 1);
    assert_eq!(h.signer.stats().event_retire_calls, 0);
    let record_after = match BridgeRecordTask::new(&h.root.store()).load(
        &BridgeTransferId::parse(&transfer_id).unwrap(),
        now,
        LegacyCleanupPermission::Permitted,
    ) {
        uniclaviger_data::contracts::ProcessResult::Completed((_, record)) => record,
        other => panic!("record load failed: {other:?}"),
    };
    assert!(
        record_after
            .last_known()
            .iter()
            .all(|fact| fact.key() != "eventFrozenSignedBytes"),
        "record must never persist complete signed transaction bytes"
    );
    assert_eq!(
        record_after
            .last_known()
            .iter()
            .find(|fact| fact.key() == "eventAccount")
            .unwrap()
            .value(),
        event_account.as_str()
    );

    // Separate transfer: a definite pre-broadcast rejection retires the old
    // capability; the next explicit re-simulation/confirmation allocates a
    // fresh event account and never reuses the retired one.
    let mut second = BridgeHarness::new("sol-burn-retire");
    let (payer2, _, _) = prepare_solana_burn_harness(&second);
    let argv2 = solana_burn_argv(&second, &payer2);
    let (code, output) = run_argv(&mut second, &argv2);
    assert_eq!(code, 0, "{output}");
    let sim2: Value = serde_json::from_str(&output).unwrap();
    let digest2 = sim2["confirmationDigest"].as_str().unwrap().to_string();
    second.solana.push(
        "sendTransaction",
        rpc::ScriptReply::error(-32002, "rejected locally"),
    );
    let exec2 = execute_with_digest(argv2.clone(), &digest2);
    let (code, output) = run_argv(&mut second, &exec2);
    assert_eq!(code, 1, "{output}");
    let rejected: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(rejected["stepResult"], "rejected");
    assert_eq!(rejected["submitted"], "false");
    assert_eq!(rejected["error"]["code"], "submit_rejected");
    assert_eq!(rejected["diagnostics"]["category"], "program_rejected");
    assert_eq!(rejected["diagnostics"]["rpcErrorCode"], -32002);
    assert_eq!(second.signer.stats().event_retire_calls, 1);
    let retired_event = second.signer.last_event_public_key().unwrap();

    // Explicit new simulation and confirmation creates a new event account.
    let (code, output) = run_argv(&mut second, &argv2);
    assert_eq!(code, 0, "{output}");
    let sim3: Value = serde_json::from_str(&output).unwrap();
    let digest3 = sim3["confirmationDigest"].as_str().unwrap().to_string();
    let exec3 = execute_with_digest(argv2, &digest3);
    let (code, output) = run_argv(&mut second, &exec3);
    assert_eq!(code, 0, "{output}");
    let confirmed: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(confirmed["stepResult"], "confirmed");
    assert_eq!(second.signer.stats().event_allocate_calls, 2);
    let fresh_event = second.signer.last_event_public_key().unwrap();
    assert_ne!(fresh_event, retired_event);
}

#[test]
fn solana_source_signer_lock_and_event_capability_failures_fail_closed() {
    // Main slot locked: event capability never authorizes main and the Host
    // fails before allocating, signing or broadcasting.
    let mut h = BridgeHarness::new("sol-burn-locked");
    let (payer, _, _) = prepare_solana_burn_harness(&h);
    let argv = solana_burn_argv(&h, &payer);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    let (code, output) = run_argv(&mut h, &execute_with_digest(argv.clone(), &digest));
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "failed");
    assert_eq!(value["error"]["code"], "signer_locked");
    assert_eq!(h.signer.stats().event_allocate_calls, 0);
    assert_eq!(h.signer.stats().event_sign_calls, 0);
    assert_eq!(h.signer.stats().solana_sign_calls, 0);
    assert_eq!(h.solana.count_method("sendTransaction"), 0);

    // Main slot unlocked but event capability denied: never falls back to
    // the main slot or skips the event signature.
    let mut h2 = BridgeHarness::new("sol-burn-event-denied");
    let (payer2, _, _) = prepare_solana_burn_harness(&h2);
    let argv2 = solana_burn_argv(&h2, &payer2);
    let (code, output) = run_argv(&mut h2, &argv2);
    assert_eq!(code, 0, "{output}");
    let sim2: Value = serde_json::from_str(&output).unwrap();
    let digest2 = sim2["confirmationDigest"].as_str().unwrap().to_string();
    h2.signer.set_mode(signer::FakeSignerMode::EventDenied);
    let (code, output) = run_argv(&mut h2, &execute_with_digest(argv2.clone(), &digest2));
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "failed");
    assert_eq!(value["submitted"], "false");
    assert_eq!(h2.signer.stats().solana_sign_calls, 0);
    assert_eq!(h2.signer.stats().event_sign_calls, 0);
    assert_eq!(h2.solana.count_method("sendTransaction"), 0);

    // Wrong event signature is rejected locally with zero broadcast.
    let mut h3 = BridgeHarness::new("sol-burn-event-bad-sig");
    let (payer3, _, _) = prepare_solana_burn_harness(&h3);
    let argv3 = solana_burn_argv(&h3, &payer3);
    let (code, output) = run_argv(&mut h3, &argv3);
    assert_eq!(code, 0, "{output}");
    let sim3: Value = serde_json::from_str(&output).unwrap();
    let digest3 = sim3["confirmationDigest"].as_str().unwrap().to_string();
    h3.signer
        .set_mode(signer::FakeSignerMode::EventWrongSignature);
    let (code, output) = run_argv(&mut h3, &execute_with_digest(argv3, &digest3));
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "failed");
    assert_eq!(value["error"]["code"], "invalid_signature");
    assert_eq!(value["submitted"], "false");
    assert_eq!(h3.solana.count_method("sendTransaction"), 0);
    assert_eq!(h3.signer.stats().event_sign_calls, 1);

    // A signer reply bound to a different transfer identity is rejected
    // locally with zero broadcast; the main slot or arbitrary digest is never
    // substituted for the event capability.
    let mut h4 = BridgeHarness::new("sol-burn-event-bind-mismatch");
    let (payer4, _, _) = prepare_solana_burn_harness(&h4);
    let argv4 = solana_burn_argv(&h4, &payer4);
    let (code, output) = run_argv(&mut h4, &argv4);
    assert_eq!(code, 0, "{output}");
    let sim4: Value = serde_json::from_str(&output).unwrap();
    let digest4 = sim4["confirmationDigest"].as_str().unwrap().to_string();
    h4.signer
        .set_mode(signer::FakeSignerMode::EventBindingMismatch);
    let (code, output) = run_argv(&mut h4, &execute_with_digest(argv4, &digest4));
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "rejected");
    assert_eq!(value["error"]["code"], "signer_identity_mismatch");
    assert_eq!(value["submitted"], "false");
    assert_eq!(h4.solana.count_method("sendTransaction"), 0);
    assert_eq!(h4.signer.stats().event_sign_calls, 1);
}

#[test]
fn resimulation_creates_new_immutable_preview_and_moves_current_pointer() {
    let mut h = BridgeHarness::new("pointer-resim");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let argv = burn_argv(&h, &recipient);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let first: Value = serde_json::from_str(&output).unwrap();
    let digest1 = BridgeDigest::parse_hex(first["confirmationDigest"].as_str().unwrap()).unwrap();
    let transfer_id = BridgeTransferId::parse(first["transferId"].as_str().unwrap()).unwrap();
    let now = h.clock.now();
    let store = h.root.store();
    let record_task = BridgeRecordTask::new(&store);
    let preview_task = BridgePreviewTask::new(&store);
    let (_, record1) = match record_task.load(&transfer_id, now, LegacyCleanupPermission::Permitted)
    {
        uniclaviger_data::contracts::ProcessResult::Completed(value) => value,
        other => panic!("record load failed: {other:?}"),
    };
    assert_eq!(record1.burn().current_preview_digest(), Some(digest1));
    assert!(record1.burn().preview_history().is_empty());
    let preview1 = match preview_task.load(digest1, now) {
        uniclaviger_data::contracts::ProcessResult::Completed(value) => value,
        other => panic!("preview1 load failed: {other:?}"),
    };
    let old_payload = preview1.canonical_payload().to_vec();
    let old_issued = preview1.issued_at();
    let old_expires = preview1.expires_at();
    let old_nonce = preview1.nonce().to_string();
    assert!(matches!(preview1.state(), BridgePreviewState::Available));
    assert_eq!(preview_file_count(&h), 1);

    h.clock.set(now.as_millis() + 1_000);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let second: Value = serde_json::from_str(&output).unwrap();
    let digest2 = BridgeDigest::parse_hex(second["confirmationDigest"].as_str().unwrap()).unwrap();
    assert_ne!(digest1, digest2);
    let later = h.clock.now();
    let (_, record2) =
        match record_task.load(&transfer_id, later, LegacyCleanupPermission::Permitted) {
            uniclaviger_data::contracts::ProcessResult::Completed(value) => value,
            other => panic!("record load failed: {other:?}"),
        };
    assert_eq!(record2.burn().current_preview_digest(), Some(digest2));
    assert_eq!(record2.burn().preview_revision(), Revision::INITIAL);
    assert_eq!(record2.burn().record_revision(), Revision(3));
    assert_eq!(record2.burn().preview_history().len(), 1);
    assert_eq!(record2.burn().preview_history()[0].digest(), digest1);
    assert_eq!(preview_file_count(&h), 2);

    // The old preview keeps its digest, payload, binding and expiry; only its
    // lifecycle state moves to immutable superseded history.
    let preview1_after = match preview_task.load(digest1, later) {
        uniclaviger_data::contracts::ProcessResult::Completed(value) => value,
        other => panic!("old preview must stay as history: {other:?}"),
    };
    assert_eq!(preview1_after.digest(), digest1);
    assert_eq!(preview1_after.canonical_payload(), old_payload.as_slice());
    assert_eq!(preview1_after.issued_at(), old_issued);
    assert_eq!(preview1_after.expires_at(), old_expires);
    assert_eq!(preview1_after.nonce(), old_nonce);
    assert_eq!(preview1_after.transfer_id(), &transfer_id);
    assert!(matches!(
        preview1_after.state(),
        BridgePreviewState::Superseded { superseded_at } if *superseded_at == later
    ));
    let preview2 = match preview_task.load(digest2, later) {
        uniclaviger_data::contracts::ProcessResult::Completed(value) => value,
        other => panic!("preview2 load failed: {other:?}"),
    };
    assert!(matches!(preview2.state(), BridgePreviewState::Available));
    assert_eq!(preview2.digest(), digest2);
    assert_ne!(preview2.canonical_payload(), old_payload.as_slice());
}

#[test]
fn stale_digest_execute_resimulates_to_needs_preview_with_zero_sign_or_send() {
    let mut h = BridgeHarness::new("pointer-stale-exec");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let argv = burn_argv(&h, &recipient);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let first: Value = serde_json::from_str(&output).unwrap();
    let digest1 = first["confirmationDigest"].as_str().unwrap().to_string();
    let transfer_id = BridgeTransferId::parse(first["transferId"].as_str().unwrap()).unwrap();
    let now = h.clock.now();
    h.clock.set(now.as_millis() + 1_000);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let second: Value = serde_json::from_str(&output).unwrap();
    let digest2 = second["confirmationDigest"].as_str().unwrap().to_string();
    assert_ne!(digest1, digest2);

    h.evm.clear_trace();
    h.solana.clear_trace();
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    let exec = execute_with_digest(argv.clone(), &digest1);
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 1, "{output}");
    let report: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(report["stepResult"], "needs_preview");
    assert_eq!(report["submitted"], "false");
    assert_eq!(report["error"]["code"], "confirmation_digest_mismatch");
    let fresh_digest = report["confirmationDigest"].as_str().unwrap().to_string();
    assert_ne!(fresh_digest, digest1);
    assert_ne!(fresh_digest, digest2);
    assert!(report["expiresAt"].is_number());
    // The same invocation never signs or broadcasts, even though it persisted
    // a fresh preview and moved the current pointer inside the record CAS.
    assert_eq!(h.signer.stats().sign_calls, 0);
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
    assert_eq!(h.solana.count_method("sendTransaction"), 0);
    assert_eq!(preview_file_count(&h), 3);
    let later = h.clock.now();
    let (_, record) = match BridgeRecordTask::new(&h.root.store()).load(
        &transfer_id,
        later,
        LegacyCleanupPermission::Permitted,
    ) {
        uniclaviger_data::contracts::ProcessResult::Completed(value) => value,
        other => panic!("record load failed: {other:?}"),
    };
    assert_eq!(
        record.burn().current_preview_digest(),
        Some(BridgeDigest::parse_hex(&fresh_digest).unwrap())
    );
    let history: Vec<String> = record
        .burn()
        .preview_history()
        .iter()
        .map(|reference| reference.digest().to_hex())
        .collect();
    assert_eq!(history, vec![digest1.clone(), digest2.clone()]);
    let store = h.root.store();
    let preview_task = BridgePreviewTask::new(&store);
    for old in [&digest1, &digest2] {
        let digest = BridgeDigest::parse_hex(old).unwrap();
        let record = match preview_task.load(digest, later) {
            uniclaviger_data::contracts::ProcessResult::Completed(value) => value,
            other => panic!("old preview {old} missing: {other:?}"),
        };
        assert!(matches!(
            record.state(),
            BridgePreviewState::Superseded { .. }
        ));
    }
}

#[test]
fn claimed_and_unknown_previews_cannot_be_replaced_by_resimulation() {
    let mut h = BridgeHarness::new("pointer-claimed");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let argv = burn_argv(&h, &recipient);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let first: Value = serde_json::from_str(&output).unwrap();
    let digest = BridgeDigest::parse_hex(first["confirmationDigest"].as_str().unwrap()).unwrap();
    let transfer_id = BridgeTransferId::parse(first["transferId"].as_str().unwrap()).unwrap();
    let now = h.clock.now();
    let (_, stored_record) = match BridgeRecordTask::new(&h.root.store()).load(
        &transfer_id,
        now,
        LegacyCleanupPermission::Permitted,
    ) {
        uniclaviger_data::contracts::ProcessResult::Completed(value) => value,
        other => panic!("record load failed: {other:?}"),
    };
    assert!(matches!(
        ClaimStepPreviewTask::new(&h.root.store()).claim(
            &stored_record,
            BridgeWriteStep::Burn,
            digest,
            Revision::INITIAL,
            now,
        ),
        ClaimStepPreviewOutcome::Claimed(_)
    ));
    h.evm.clear_trace();
    h.solana.clear_trace();
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["error"]["code"], "execution_disabled");
    assert_eq!(h.evm.count_method("eth_estimateGas"), 0);
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
    assert_eq!(h.signer.stats().sign_calls, 0);
    assert_eq!(preview_file_count(&h), 1);
    let (_, record) = match BridgeRecordTask::new(&h.root.store()).load(
        &transfer_id,
        now,
        LegacyCleanupPermission::Permitted,
    ) {
        uniclaviger_data::contracts::ProcessResult::Completed(value) => value,
        other => panic!("record load failed: {other:?}"),
    };
    assert_eq!(record.burn().current_preview_digest(), Some(digest));

    // Broadcast-unknown retains its original preview and never creates a
    // second burn preview.
    let mut unknown = BridgeHarness::new("pointer-unknown");
    let recipient2 = unknown.signer.solana_wallet();
    seed_solana_accounts(&unknown, &recipient2);
    let argv2 = burn_argv(&unknown, &recipient2);
    let (code, output) = run_argv(&mut unknown, &argv2);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let digest_unknown = sim["confirmationDigest"].as_str().unwrap().to_string();
    let transfer_unknown = BridgeTransferId::parse(sim["transferId"].as_str().unwrap()).unwrap();
    unknown
        .evm
        .push_on(ETH_URL, "eth_sendRawTransaction", rpc::ScriptReply::Timeout);
    let exec = execute_with_digest(argv2.clone(), &digest_unknown);
    let (code, output) = run_argv(&mut unknown, &exec);
    assert_eq!(code, 1, "{output}");
    let unknown_report: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(unknown_report["transferStatus"], "burn_unknown");
    let previews_before = preview_file_count(&unknown);
    unknown.evm.clear_trace();
    unknown.solana.clear_trace();
    let (code, output) = run_argv(&mut unknown, &argv2);
    assert_eq!(code, 1, "{output}");
    assert_eq!(unknown.evm.count_method("eth_estimateGas"), 0);
    assert_eq!(unknown.evm.count_method("eth_sendRawTransaction"), 0);
    assert_eq!(unknown.signer.stats().evm_sign_calls, 1);
    assert_eq!(preview_file_count(&unknown), previews_before);
    let now_unknown = unknown.clock.now();
    let (_, record_unknown) = match BridgeRecordTask::new(&unknown.root.store()).load(
        &transfer_unknown,
        now_unknown,
        LegacyCleanupPermission::Permitted,
    ) {
        uniclaviger_data::contracts::ProcessResult::Completed(value) => value,
        other => panic!("record load failed: {other:?}"),
    };
    assert_eq!(
        record_unknown
            .burn()
            .current_preview_digest()
            .map(|d| d.to_hex()),
        Some(digest_unknown)
    );
}

#[test]
fn evm_pending_nonce_is_read_once_per_round_and_configured_unchanged() {
    let mut h = BridgeHarness::new("evm-nonce-config");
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
    h.evm
        .set_auto_receipt_success(vec![evm_message_sent_log(&raw)]);
    h.evm.push_on(
        ETH_URL,
        "eth_getTransactionCount",
        rpc::ScriptReply::Result(Value::String("0x1a".to_string())),
    );
    h.evm.push_on(
        ETH_URL,
        "eth_getTransactionCount",
        rpc::ScriptReply::Result(Value::String("0x2b".to_string())),
    );
    let argv = burn_argv(&h, &recipient);
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    assert_eq!(h.evm.count_method("eth_getTransactionCount"), 1);
    assert_eq!(h.signer.stats().sign_calls, 0);
    assert!(h.evm.sent_transactions().is_empty());

    let exec = execute_with_digest(argv, &digest);
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 0, "{output}");
    let done: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(done["stepResult"], "confirmed");
    assert_eq!(h.evm.count_method("eth_getTransactionCount"), 2);
    let nonce_reads: Vec<_> = h
        .evm
        .trace()
        .into_iter()
        .filter(|entry| entry.method == "eth_getTransactionCount")
        .collect();
    assert_eq!(nonce_reads.len(), 2);
    for entry in &nonce_reads {
        assert_eq!(entry.url, ETH_URL);
        assert_eq!(
            entry.params,
            json!([h.signer.evm_address().as_str(), "pending"])
        );
    }
    let sent = h.evm.sent_transactions();
    assert_eq!(sent.len(), 1);
    match DecodeTransactionTask::new()
        .run(DecodeTransactionInput { bytes: &sent[0] })
        .into_result()
        .unwrap()
    {
        DecodedEvmTransaction::Signed { transaction, .. } => {
            assert_eq!(transaction.nonce(), 0x2b);
        }
        other => panic!("expected signed EVM transaction, got {other:?}"),
    }
}
