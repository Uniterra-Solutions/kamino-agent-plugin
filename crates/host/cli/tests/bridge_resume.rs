mod bridge_support;

#[path = "../src/bridge_cli.rs"]
mod bridge_cli;

use bridge_support::rpc::evm_receipt_value;
use bridge_support::*;
use serde_json::Value;
use uniclaviger_data::bridge::*;
use uniclaviger_data::shapes::{MintId, RequestId, Revision, Timestamp, WalletAddress};
use uniclaviger_store::{BridgeRecordTask, LegacyCleanupPermission};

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

fn insert_confirmed_record(
    h: &BridgeHarness,
    transfer_id: &str,
    raw: &[u8],
    message_id: MessageId,
    recipient_wallet: &WalletAddress,
    now: Timestamp,
) -> BridgeTransferId {
    let route = BridgeRoute::new(BridgeChain::EthereumMainnet, BridgeChain::SolanaMainnetBeta);
    let payer = ChainAccountAddress::evm(
        BridgeChain::EthereumMainnet,
        EvmAddress::parse("0x1111111111111111111111111111111111111111").unwrap(),
    )
    .unwrap();
    let mint = MintId(USDC_MINT.to_string());
    let recipient = BridgeRecipient::solana(
        SolanaUsdcRecipient::new(
            recipient_wallet.clone(),
            mint.clone(),
            derive_ata(recipient_wallet),
            mint,
            recipient_wallet.clone(),
        )
        .unwrap(),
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
    let tx = BridgeTransactionIdentity::evm(
        BridgeChain::EthereumMainnet,
        EvmTransactionHash::parse(&format!("0x{}", "21".repeat(32))).unwrap(),
    )
    .unwrap();
    let burn = BridgeStepRecord::new(
        BridgeWriteStep::Burn,
        BridgeStepState::Confirmed,
        Some(tx.clone()),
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
        route.source_domain(),
        route.destination_domain(),
        NativeUsdcAsset::evm(
            BridgeChain::EthereumMainnet,
            EvmAddress::parse("0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48").unwrap(),
        )
        .unwrap(),
        amount,
        recipient.clone(),
    )
    .unwrap();
    let id = BridgeTransferId::parse(transfer_id).unwrap();
    let record = BridgeTransferRecord::new(
        id.clone(),
        route,
        RequestId(format!("req-{transfer_id}")),
        payer,
        recipient,
        amount,
        BridgeMode::Standard,
        fee_bound,
        BridgeTransferStatus::BurnConfirmed,
        BridgeNextStep::WaitForAttestation,
        Some(tx),
        Some(message_id),
        Some(verified),
        approve,
        burn,
        receive,
        Vec::new(),
        now,
    )
    .unwrap();
    let stored = BridgeRecordTask::new(&h.root.store()).run(record, Revision::INITIAL, now);
    assert!(matches!(
        stored,
        uniclaviger_data::contracts::ProcessResult::Completed(_)
    ));
    let _ = raw;
    id
}

#[test]
fn status_and_resume_work_without_signer_session_or_local_preview_and_never_reburn() {
    let mut h = BridgeHarness::new("resume-no-session");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let payer = h.signer.evm_address();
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
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let transfer_id = sim["transferId"].as_str().unwrap().to_string();
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();

    // New session: remove local previews, lock signer and clear any transport state.
    std::fs::remove_dir_all(h.root.path().join("store/bridge-previews")).ok();
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    h.evm.clear_trace();
    h.solana.clear_trace();
    h.iris.clear_trace();
    let previews_before = std::fs::read_dir(h.root.path().join("store"))
        .map(|entries| entries.count())
        .unwrap_or(0);

    for command in ["status", "resume"] {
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
        assert_eq!(value["stepResult"], "pending");
        assert_eq!(value["confirmationDigest"], Value::Null);
        assert_eq!(h.signer.stats().identity_calls, 0);
        assert_eq!(h.signer.stats().sign_calls, 0);
        assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
        assert_eq!(h.solana.count_method("sendTransaction"), 0);
        // Resume never creates a new burn simulation or preview.
        assert_eq!(h.evm.count_method("eth_estimateGas"), 0);
    }
    let previews_after = std::fs::read_dir(h.root.path().join("store"))
        .map(|entries| entries.count())
        .unwrap_or(0);
    assert_eq!(previews_before, previews_after);
    assert_eq!(h.signer.stats().sign_calls, 0);
    let _ = digest;
}

#[test]
fn resume_and_reattest_expired_proof_queries_iris_only() {
    let mut h = BridgeHarness::new("resume-reattest");
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let raw = build_burn_message(
        BridgeChain::EthereumMainnet,
        BridgeChain::SolanaMainnetBeta,
        100_000_000,
        derive_ata(&recipient).bytes(),
        evm_word("0x1111111111111111111111111111111111111111"),
        [0x44u8; 32],
        1000,
        1000,
        0,
        500_000,
        100,
    );
    let message_id = message_id_of(&raw);
    let now = h.clock.now();
    let id = insert_confirmed_record(&h, "resume-expired", &raw, message_id, &recipient, now);
    let hash = format!("0x{}", "21".repeat(32));
    for _ in 0..8 {
        h.evm.push_on(
            ETH_URL,
            "eth_getTransactionReceipt",
            rpc::ScriptReply::Result(evm_receipt_value(
                &hash,
                "0x1",
                256,
                vec![evm_message_sent_log(&raw)],
            )),
        );
    }
    let expired_body = iris_ready_body(&raw, &[0xAB; 65]);
    h.iris
        .push_message(iris::IrisReply::ok(expired_body.clone()));
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["transferStatus"], "attestation_expired");
    assert_eq!(value["nextStep"], "request_reattestation");
    assert_eq!(value["attestation"]["status"], "fast_expired");
    let iris_calls = h.iris.count_messages();
    assert_eq!(iris_calls, 1);

    // Resume/reattest queries Iris again but never signs, sends, burns or simulates a chain step.
    h.iris.push_message(iris::IrisReply::ok(expired_body));
    let (code, output) = run_argv(
        &mut h,
        &["reattest", "--transfer-id", id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["command"], "reattest");
    assert_eq!(value["transferStatus"], "attestation_expired");
    assert_eq!(value["nextStep"], "request_reattestation");
    assert_eq!(h.iris.count_messages(), iris_calls + 1);
    assert_eq!(h.signer.stats().identity_calls, 0);
    assert_eq!(h.signer.stats().sign_calls, 0);
    assert_eq!(h.evm.count_method("eth_estimateGas"), 0);
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
    assert_eq!(h.solana.count_method("simulateTransaction"), 0);
    assert_eq!(h.solana.count_method("sendTransaction"), 0);
}

#[test]
fn multiple_source_message_candidates_require_explicit_selection() {
    let mut h = BridgeHarness::new("resume-multi-candidate");
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    let spec_recipient =
        WalletAddress::parse("Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r").unwrap();
    seed_solana_accounts(&h, &spec_recipient);
    let recipient_ata = derive_ata(&spec_recipient).bytes();
    let raw1 = build_burn_message(
        BridgeChain::EthereumMainnet,
        BridgeChain::SolanaMainnetBeta,
        100_000_000,
        recipient_ata,
        evm_word("0x1111111111111111111111111111111111111111"),
        [1u8; 32],
        2000,
        2000,
        0,
        500_000,
        400_000_000,
    );
    let raw2 = build_burn_message(
        BridgeChain::EthereumMainnet,
        BridgeChain::SolanaMainnetBeta,
        100_000_000,
        recipient_ata,
        evm_word("0x1111111111111111111111111111111111111111"),
        [2u8; 32],
        2000,
        2000,
        0,
        500_000,
        400_000_000,
    );
    let id1 = message_id_of(&raw1);
    let id2 = message_id_of(&raw2);
    assert_ne!(id1, id2);
    let hash = format!("0x{}", "31".repeat(32));
    let receipt = evm_receipt_value(
        &hash,
        "0x1",
        256,
        vec![evm_message_sent_log(&raw1), evm_message_sent_log(&raw2)],
    );
    h.evm.push_on(
        ETH_URL,
        "eth_getTransactionReceipt",
        rpc::ScriptReply::Result(receipt.clone()),
    );
    let base = vec![
        "status".to_string(),
        "--source".to_string(),
        "ethereum-mainnet".to_string(),
        "--tx-hash".to_string(),
        hash.clone(),
        "--json".to_string(),
    ];
    let (code, output) = run_argv(&mut h, &base);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["error"]["code"], "multiple_candidates");
    assert_eq!(h.signer.stats().sign_calls, 0);

    // Explicit selection is honoured; subsequent source observation reuses the selected message.
    for _ in 0..2 {
        h.evm.push_on(
            ETH_URL,
            "eth_getTransactionReceipt",
            rpc::ScriptReply::Result(receipt.clone()),
        );
    }
    h.iris
        .push_message(iris::IrisReply::ok(iris_pending_body(&raw2)));
    let mut selected = base;
    selected.push("--message-id".into());
    selected.push(id2.to_hex());
    let (code, output) = run_argv(&mut h, &selected);
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["messageId"], id2.to_hex());
    assert_eq!(value["transferStatus"], "attestation_pending");
    assert_eq!(h.signer.stats().sign_calls, 0);
}

#[test]
fn status_resume_after_preview_expiry_keep_record_pointer_and_never_resimulate() {
    let mut h = BridgeHarness::new("resume-expired-preview");
    let recipient = h.signer.solana_wallet();
    seed_solana_accounts(&h, &recipient);
    let payer = h.signer.evm_address();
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
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let transfer_id = sim["transferId"].as_str().unwrap().to_string();
    let old_digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    let now = h.clock.now();
    let old_pointer = {
        let (_, record) = match BridgeRecordTask::new(&h.root.store()).load(
            &BridgeTransferId::parse(&transfer_id).unwrap(),
            now,
            LegacyCleanupPermission::Permitted,
        ) {
            uniclaviger_data::contracts::ProcessResult::Completed(value) => value,
            other => panic!("record load failed: {other:?}"),
        };
        assert_eq!(
            record.burn().current_preview_digest().map(|d| d.to_hex()),
            Some(old_digest.clone())
        );
        record.burn().current_preview_digest()
    };
    let previews_dir = h
        .root
        .path()
        .join("store")
        .join("bridge-previews")
        .join("v1");
    let count_previews = |dir: &std::path::Path| {
        std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter(|entry| entry.path().extension().is_some_and(|x| x == "json"))
                    .count()
            })
            .unwrap_or(0)
    };
    let previews_before = count_previews(&previews_dir);
    // Move past the 300s preview execution window. Only execution authority
    // expires; the durable record, pointer and query/resume eligibility stay.
    h.clock
        .set(now.as_millis() + uniclaviger_data::bridge::BRIDGE_PREVIEW_TTL_MILLIS + 1);
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    h.evm.clear_trace();
    h.solana.clear_trace();
    for command in ["status", "resume"] {
        let query = vec![
            command.to_string(),
            "--transfer-id".to_string(),
            transfer_id.clone(),
            "--json".to_string(),
        ];
        let (code, output) = run_argv(&mut h, &query);
        assert_eq!(code, 0, "{command}: {output}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["transferId"], transfer_id.as_str());
    }
    assert_eq!(h.signer.stats().sign_calls, 0);
    assert_eq!(h.evm.count_method("eth_estimateGas"), 0);
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
    assert_eq!(count_previews(&previews_dir), previews_before);
    let later = h.clock.now();
    let (_, record_after) = match BridgeRecordTask::new(&h.root.store()).load(
        &BridgeTransferId::parse(&transfer_id).unwrap(),
        later,
        LegacyCleanupPermission::Permitted,
    ) {
        uniclaviger_data::contracts::ProcessResult::Completed(value) => value,
        other => panic!("record load failed: {other:?}"),
    };
    assert_eq!(record_after.burn().current_preview_digest(), old_pointer);

    // An explicit new simulation for the still-incomplete step creates a new
    // immutable preview and keeps the expired digest in history.
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let fresh: Value = serde_json::from_str(&output).unwrap();
    let new_digest = fresh["confirmationDigest"].as_str().unwrap().to_string();
    assert_ne!(new_digest, old_digest);
    let (_, record_new) = match BridgeRecordTask::new(&h.root.store()).load(
        &BridgeTransferId::parse(&transfer_id).unwrap(),
        h.clock.now(),
        LegacyCleanupPermission::Permitted,
    ) {
        uniclaviger_data::contracts::ProcessResult::Completed(value) => value,
        other => panic!("record load failed: {other:?}"),
    };
    assert_eq!(
        record_new
            .burn()
            .current_preview_digest()
            .map(|d| d.to_hex()),
        Some(new_digest)
    );
    assert!(
        record_new
            .burn()
            .preview_history()
            .iter()
            .any(|reference| reference.digest().to_hex() == old_digest)
    );
}
