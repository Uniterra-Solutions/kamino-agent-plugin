mod bridge_support;

#[path = "../src/bridge_cli.rs"]
mod bridge_cli;

use bridge_support::rpc::evm_receipt_value;
use bridge_support::*;
use serde_json::Value;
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

struct RecordSpec<'a> {
    transfer_id: &'a str,
    route: BridgeRoute,
    payer: ChainAccountAddress,
    recipient: BridgeRecipient,
    amount: UsdcAmount,
    mode: BridgeMode,
    fee_bound: UsdcFee,
    status: BridgeTransferStatus,
    next_step: BridgeNextStep,
    burn_tx: Option<BridgeTransactionIdentity>,
    burn_state: BridgeStepState,
    message_id: Option<MessageId>,
    verified: Option<VerifiedTransferFacts>,
    receive_state: BridgeStepState,
    receive_tx: Option<BridgeTransactionIdentity>,
    last_known: Vec<LastKnownFact>,
}

fn insert_record(h: &BridgeHarness, spec: RecordSpec<'_>, now: Timestamp) -> BridgeTransferId {
    let transfer_id = BridgeTransferId::parse(spec.transfer_id).unwrap();
    let approve = BridgeStepRecord::new(
        BridgeWriteStep::Approve,
        if spec.route.source() == BridgeChain::SolanaMainnetBeta {
            BridgeStepState::Skipped
        } else {
            BridgeStepState::Skipped
        },
        None,
        None,
    )
    .unwrap();
    let burn = BridgeStepRecord::new(
        BridgeWriteStep::Burn,
        spec.burn_state,
        spec.burn_tx.clone(),
        None,
    )
    .unwrap();
    let receive = BridgeStepRecord::new(
        BridgeWriteStep::Receive,
        spec.receive_state,
        spec.receive_tx.clone(),
        None,
    )
    .unwrap();
    let record = BridgeTransferRecord::new(
        transfer_id,
        spec.route,
        RequestId(format!("req-{}", spec.transfer_id)),
        spec.payer,
        spec.recipient,
        spec.amount,
        spec.mode,
        spec.fee_bound,
        spec.status,
        spec.next_step,
        spec.burn_tx,
        spec.message_id,
        spec.verified,
        approve,
        burn,
        receive,
        spec.last_known,
        now,
    )
    .unwrap();
    let stored = BridgeRecordTask::new(&h.root.store()).run(record, Revision::INITIAL, now);
    assert!(matches!(
        stored,
        uniclaviger_data::contracts::ProcessResult::Completed(_)
    ));
    let _ = transfer_id;
    BridgeTransferId::parse(spec.transfer_id).unwrap()
}

fn evm_hash(seed: u8) -> String {
    format!("0x{}", format!("{seed:02x}").repeat(32))
}

fn sol_signature(seed: u8) -> SignatureBytes {
    SignatureBytes::from_bytes([seed; 64])
}

fn base_spec<'a>(transfer_id: &'a str) -> RecordSpec<'a> {
    let route =
        BridgeRoute::new(BridgeChain::EthereumMainnet, BridgeChain::SolanaMainnetBeta).unwrap();
    let payer = ChainAccountAddress::evm(
        BridgeChain::EthereumMainnet,
        EvmAddress::parse("0x1111111111111111111111111111111111111111").unwrap(),
    )
    .unwrap();
    let owner = WalletAddress::parse("Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r").unwrap();
    let mint = MintId(USDC_MINT.to_string());
    let ata = derive_ata(&owner);
    let recipient = BridgeRecipient::solana(
        SolanaUsdcRecipient::new(owner.clone(), mint.clone(), ata, mint, owner).unwrap(),
    )
    .unwrap();
    RecordSpec {
        transfer_id,
        route,
        payer,
        recipient,
        amount: UsdcAmount::parse_decimal("100").unwrap(),
        mode: BridgeMode::Standard,
        fee_bound: UsdcFee::parse_decimal("0.5").unwrap(),
        status: BridgeTransferStatus::BurnConfirmed,
        next_step: BridgeNextStep::WaitForAttestation,
        burn_tx: Some(
            BridgeTransactionIdentity::evm(
                BridgeChain::EthereumMainnet,
                EvmTransactionHash::parse(&evm_hash(0x21)).unwrap(),
            )
            .unwrap(),
        ),
        burn_state: BridgeStepState::Confirmed,
        message_id: None,
        verified: None,
        receive_state: BridgeStepState::NotStarted,
        receive_tx: None,
        last_known: Vec::new(),
    }
}

fn seed_recipient_ata(h: &BridgeHarness, spec: &RecordSpec<'_>) {
    let mint = WalletAddress::parse(USDC_MINT).unwrap();
    h.solana.set_account(&mint, Some(mint_account_value()));
    if let BridgeRecipientAddress::Solana(recipient) = spec.recipient.address() {
        h.solana.set_account(
            recipient.ata(),
            Some(ata_account_value(recipient.owner(), 1_000_000_000)),
        );
    }
}

fn burn_raw_for(
    spec: &RecordSpec<'_>,
    seed: u8,
    mode: BridgeMode,
    expiration: u64,
) -> (Vec<u8>, MessageId) {
    let recipient_ata = match spec.recipient.address() {
        BridgeRecipientAddress::Solana(r) => r.ata().bytes(),
        _ => panic!("solana recipient"),
    };
    let payer_word = match spec.payer.address() {
        ChainAddress::Evm(a) => evm_word(a.as_str()),
        _ => panic!("evm payer"),
    };
    let threshold = if mode == BridgeMode::Fast { 1000 } else { 2000 };
    let raw = build_burn_message(
        spec.route.source(),
        spec.route.destination(),
        spec.amount.base_units(),
        recipient_ata,
        payer_word,
        [seed; 32],
        threshold,
        threshold,
        0,
        spec.fee_bound.base_units(),
        expiration,
    );
    (raw.clone(), message_id_of(&raw))
}

fn push_evm_receipt(h: &BridgeHarness, tx_hash: &str, raw: &[u8]) {
    h.evm.push_on(
        ETH_URL,
        "eth_getTransactionReceipt",
        rpc::ScriptReply::Result(evm_receipt_value(
            tx_hash,
            "0x1",
            256,
            vec![evm_message_sent_log(raw)],
        )),
    );
}

#[test]
fn status_distinguishes_source_pending_failed_unknown_with_locked_signer() {
    let mut h = BridgeHarness::new("status-source");
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    let now = h.clock.now();
    let hash = evm_hash(0x21);
    let pending = insert_record(&h, base_spec("status-source-pending"), now);
    h.evm.push_on(
        ETH_URL,
        "eth_getTransactionReceipt",
        rpc::ScriptReply::Result(Value::Null),
    );
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", pending.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "pending");
    assert_eq!(value["transferStatus"], "burn_confirmed");
    assert_eq!(value["submitted"], "true");
    assert_eq!(value["nextStep"], "check_status");
    assert_eq!(value["sourceTx"]["kind"]["value"], hash);

    let failed = insert_record(&h, base_spec("status-source-failed"), now);
    h.evm.push_on(
        ETH_URL,
        "eth_getTransactionReceipt",
        rpc::ScriptReply::Result(evm_receipt_value(&hash, "0x0", 100, Vec::new())),
    );
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", failed.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "failed");
    assert_eq!(value["transferStatus"], "burn_failed");
    assert_eq!(value["error"]["code"], "simulation_failed");

    let unknown = insert_record(&h, base_spec("status-source-unknown"), now);
    h.evm.push_on(
        ETH_URL,
        "eth_getTransactionReceipt",
        rpc::ScriptReply::Timeout,
    );
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", unknown.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "unknown");
    assert_eq!(value["transferStatus"], "burn_unknown");
    assert_eq!(value["nextStep"], "check_status");
    h.signer.assert_zero_contact();
}

#[test]
fn status_load_triggers_legacy_record_migration_without_losing_facts_or_revision() {
    let mut h = BridgeHarness::new("status-legacy-migration");
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    let now = h.clock.now();
    let mut spec = base_spec("status-legacy-migration");
    spec.last_known = vec![
        LastKnownFact::new("sourceRequest", "request-legacy", now).unwrap(),
        LastKnownFact::new("eventAccount", "event-account-public-key", now).unwrap(),
        LastKnownFact::new("eventSignature", "event-signature-public", now).unwrap(),
        LastKnownFact::new(
            "eventAccountDigest",
            "5dddc147f89721daf507f2bb53b5039528a7c45f2afa91398d2b278fa66c2255",
            now,
        )
        .unwrap(),
        LastKnownFact::new(
            "attestedMessageId",
            "13e52cb24603a6849166b6bc24b611a0069cd5b22ae9b1d71a77b6077a8aec6d",
            now,
        )
        .unwrap(),
    ];
    let transfer_id = insert_record(&h, spec, now);
    let path = h
        .root
        .path()
        .join("store")
        .join("bridge-transfers")
        .join("v1")
        .join(format!("{transfer_id}.json"));
    let mut document: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let legacy_value = "bGVnYWN5LXNpZ25lZC10cmFuc2FjdGlvbi1zZW50aW5lbA==";
    document["record"]["lastKnown"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "key": "eventFrozenSignedBytes",
            "value": legacy_value,
            "observedAt": now.as_millis(),
        }));
    std::fs::write(&path, serde_json::to_vec_pretty(&document).unwrap()).unwrap();
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("eventFrozenSignedBytes")
    );

    h.evm.push_on(
        ETH_URL,
        "eth_getTransactionReceipt",
        rpc::ScriptReply::Result(Value::Null),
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
    assert_eq!(value["stepResult"], "pending");
    h.signer.assert_zero_contact();

    let persisted = std::fs::read_to_string(&path).unwrap();
    assert!(!persisted.contains("eventFrozenSignedBytes"));
    assert!(!persisted.contains(legacy_value));
    for key in [
        "sourceRequest",
        "eventAccount",
        "eventSignature",
        "eventAccountDigest",
        "attestedMessageId",
    ] {
        assert!(persisted.contains(key), "migration dropped fact {key}");
    }
    let migrated: Value = serde_json::from_str(&persisted).unwrap();
    assert_eq!(migrated["revision"], 1);
    assert_eq!(
        migrated["storageVersion"],
        "bridge-transfer-record-store/v1"
    );
    assert_eq!(migrated["record"]["schemaVersion"], "bridge-transfer/v1");
    assert_eq!(migrated["record"]["lastKnown"].as_array().unwrap().len(), 5);
}

#[test]
#[allow(clippy::too_many_lines)]
fn status_distinguishes_attestation_pending_expired_ready() {
    let mut h = BridgeHarness::new("status-attestation");
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    let now = h.clock.now();

    // Pending.
    let mut spec = base_spec("status-attestation-pending");
    spec.message_id = Some(message_id_of(&build_burn_message(
        BridgeChain::EthereumMainnet,
        BridgeChain::SolanaMainnetBeta,
        100_000_000,
        [1u8; 32],
        [2u8; 32],
        [1u8; 32],
        2000,
        2000,
        0,
        500_000,
        400_000_000,
    )));
    seed_recipient_ata(&h, &spec);
    let mut raw = build_burn_message(
        BridgeChain::EthereumMainnet,
        BridgeChain::SolanaMainnetBeta,
        100_000_000,
        match spec.recipient.address() {
            BridgeRecipientAddress::Solana(r) => r.ata().bytes(),
            _ => unreachable!(),
        },
        evm_word("0x1111111111111111111111111111111111111111"),
        [1u8; 32],
        2000,
        2000,
        0,
        500_000,
        400_000_000,
    );
    let mut message_id = message_id_of(&raw);
    spec.message_id = Some(message_id);
    spec.verified = Some(
        VerifiedTransferFacts::new(
            spec.route.source_domain(),
            spec.route.destination_domain(),
            NativeUsdcAsset::evm(
                BridgeChain::EthereumMainnet,
                EvmAddress::parse("0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48").unwrap(),
            )
            .unwrap(),
            spec.amount,
            spec.recipient.clone(),
        )
        .unwrap(),
    );
    let id = insert_record(&h, spec, now);
    let hash = evm_hash(0x21);
    push_evm_receipt(&h, &hash, &raw);
    h.iris
        .push_message(iris::IrisReply::ok(iris_pending_body(&raw)));
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "pending");
    assert_eq!(value["transferStatus"], "attestation_pending");
    assert_eq!(value["attestation"]["status"], "pending");
    assert_eq!(value["nextStep"], "wait_for_attestation");

    // Fast expired: expiry block already passed.
    let mut fast_spec = base_spec("status-attestation-fast-expired");
    fast_spec.mode = BridgeMode::Fast;
    fast_spec.amount = UsdcAmount::parse_decimal("100").unwrap();
    fast_spec.fee_bound = UsdcFee::parse_decimal("0.5").unwrap();
    let (raw_expired, id_expired) = burn_raw_for(&fast_spec, 3, BridgeMode::Fast, 100);
    fast_spec.message_id = Some(id_expired);
    fast_spec.verified = Some(
        VerifiedTransferFacts::new(
            fast_spec.route.source_domain(),
            fast_spec.route.destination_domain(),
            NativeUsdcAsset::evm(
                BridgeChain::EthereumMainnet,
                EvmAddress::parse("0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48").unwrap(),
            )
            .unwrap(),
            fast_spec.amount,
            fast_spec.recipient.clone(),
        )
        .unwrap(),
    );
    seed_recipient_ata(&h, &fast_spec);
    let id = insert_record(&h, fast_spec, now);
    let hash = evm_hash(0x22);
    let fast_spec_ref = base_spec("status-attestation-fast-expired");
    // Build the same receipt hash on this record: adjust by using its actual hash below.
    let _ = fast_spec_ref;
    h.evm.clear_trace();
    // Retrieve record tx hash by using the deterministic record's actual burn tx (evm_hash 0x21 in base spec).
    let receipt_hash = evm_hash(0x21);
    push_evm_receipt(&h, &receipt_hash, &raw_expired);
    let _ = hash;
    h.iris.push_message(iris::IrisReply::ok(iris_ready_body(
        &raw_expired,
        &[0xAB; 65],
    )));
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "pending");
    assert_eq!(value["transferStatus"], "attestation_expired");
    assert_eq!(value["nextStep"], "request_reattestation");
    assert_eq!(value["attestation"]["status"], "fast_expired");

    // Ready.
    let mut ready_spec = base_spec("status-attestation-ready");
    let (raw_ready, id_ready) = burn_raw_for(&ready_spec, 4, BridgeMode::Standard, 400_000_000);
    ready_spec.message_id = Some(id_ready);
    ready_spec.verified = Some(
        VerifiedTransferFacts::new(
            ready_spec.route.source_domain(),
            ready_spec.route.destination_domain(),
            NativeUsdcAsset::evm(
                BridgeChain::EthereumMainnet,
                EvmAddress::parse("0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48").unwrap(),
            )
            .unwrap(),
            ready_spec.amount,
            ready_spec.recipient.clone(),
        )
        .unwrap(),
    );
    seed_recipient_ata(&h, &ready_spec);
    let id = insert_record(&h, ready_spec, now);
    let receipt_hash = evm_hash(0x21);
    push_evm_receipt(&h, &receipt_hash, &raw_ready);
    h.iris.push_message(iris::IrisReply::ok(iris_ready_body(
        &raw_ready,
        &[0xCD; 65],
    )));
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "pending");
    assert_eq!(value["transferStatus"], "attestation_ready");
    assert_eq!(value["attestation"]["status"], "ready");
    assert_eq!(value["nextStep"], "receive");
    h.signer.assert_zero_contact();
    let _ = raw;
    let _ = message_id;
    let _ = fast_spec_ref;
}

#[test]
#[allow(clippy::too_many_lines)]
fn status_handles_completed_receive_failed_third_party_and_manual_intervention() {
    let mut h = BridgeHarness::new("status-terminal");
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    let now = h.clock.now();
    let mut spec = base_spec("status-completed");
    let (raw, message_id) = burn_raw_for(&spec, 5, BridgeMode::Standard, 400_000_000);
    spec.message_id = Some(message_id);
    spec.verified = Some(
        VerifiedTransferFacts::new(
            spec.route.source_domain(),
            spec.route.destination_domain(),
            NativeUsdcAsset::evm(
                BridgeChain::EthereumMainnet,
                EvmAddress::parse("0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48").unwrap(),
            )
            .unwrap(),
            spec.amount,
            spec.recipient.clone(),
        )
        .unwrap(),
    );
    seed_recipient_ata(&h, &spec);
    let receive_tx = BridgeTransactionIdentity::solana(sol_signature(0x51));
    spec.status = BridgeTransferStatus::Completed;
    spec.next_step = BridgeNextStep::Complete;
    spec.receive_state = BridgeStepState::Confirmed;
    spec.receive_tx = Some(receive_tx.clone());
    let verified_for_reuse = spec.verified.clone();
    let completed_id = insert_record(&h, spec, now);
    let receipt_hash = evm_hash(0x21);
    push_evm_receipt(&h, &receipt_hash, &raw);
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", completed_id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "completed");
    assert_eq!(value["transferStatus"], "completed");
    assert_eq!(value["submitted"], "true");
    assert_eq!(value["nextStep"], "complete");
    assert_eq!(
        value["destinationTx"]["kind"]["value"],
        sol_signature(0x51).to_base58()
    );

    // Receive failed.
    let mut failed_spec = base_spec("status-receive-failed");
    failed_spec.message_id = Some(message_id);
    failed_spec.verified = verified_for_reuse.clone();
    failed_spec.status = BridgeTransferStatus::ReceiveFailed;
    failed_spec.next_step = BridgeNextStep::Receive;
    failed_spec.receive_state = BridgeStepState::Failed;
    let failed_id = insert_record(&h, failed_spec, now);
    push_evm_receipt(&h, &receipt_hash, &raw);
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", failed_id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "failed");
    assert_eq!(value["transferStatus"], "receive_failed");
    assert_eq!(value["nextStep"], "receive");

    // Third party completed with credit evidence: never resend.
    let mut third_spec = base_spec("status-third-party");
    third_spec.message_id = Some(message_id);
    third_spec.verified = verified_for_reuse.clone();
    third_spec.last_known = vec![
        LastKnownFact::new("destinationConsumed", "true", now).unwrap(),
        LastKnownFact::new("destinationCreditEvidence", "true", now).unwrap(),
        LastKnownFact::new(
            "destinationThirdPartyTx",
            sol_signature(0x52).to_base58(),
            now,
        )
        .unwrap(),
    ];
    let third_id = insert_record(&h, third_spec, now);
    push_evm_receipt(&h, &receipt_hash, &raw);
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", third_id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "completed");
    assert_eq!(value["transferStatus"], "completed");
    assert_eq!(
        value["destinationTx"]["kind"]["value"],
        sol_signature(0x52).to_base58()
    );
    assert_eq!(h.solana.count_method("sendTransaction"), 0);

    // Consumed signal without credit evidence: manual verification, never resend.
    let mut missing_spec = base_spec("status-consumed-missing");
    missing_spec.message_id = Some(message_id);
    missing_spec.verified = verified_for_reuse.clone();
    missing_spec.last_known = vec![LastKnownFact::new("destinationConsumed", "true", now).unwrap()];
    let missing_id = insert_record(&h, missing_spec, now);
    push_evm_receipt(&h, &receipt_hash, &raw);
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", missing_id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "pending");
    assert_eq!(value["nextStep"], "manual_intervention");
    assert_eq!(value["error"]["code"], "manual_intervention");

    // Manual intervention status itself.
    let mut manual = base_spec("status-manual");
    manual.status = BridgeTransferStatus::ManualIntervention;
    manual.next_step = BridgeNextStep::ManualIntervention;
    let manual_id = insert_record(&h, manual, now);
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", manual_id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["transferStatus"], "manual_intervention");
    assert_eq!(value["nextStep"], "manual_intervention");
    h.signer.assert_zero_contact();
    assert_eq!(h.solana.count_method("sendTransaction"), 0);
}

#[test]
fn status_by_source_transaction_hash_works_without_local_record() {
    let mut h = BridgeHarness::new("status-source-tx");
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    let spec = base_spec("unused");
    let (raw, message_id) = burn_raw_for(&spec, 9, BridgeMode::Standard, 400_000_000);
    seed_recipient_ata(&h, &spec);
    let tx_hash = evm_hash(0x31);
    // One receipt for candidate resolution and one for latest source observation.
    for _ in 0..2 {
        h.evm.push_on(
            ETH_URL,
            "eth_getTransactionReceipt",
            rpc::ScriptReply::Result(evm_receipt_value(
                &tx_hash,
                "0x1",
                256,
                vec![evm_message_sent_log(&raw)],
            )),
        );
    }
    h.iris
        .push_message(iris::IrisReply::ok(iris_pending_body(&raw)));
    let argv = vec![
        "status".to_string(),
        "--source".to_string(),
        "ethereum-mainnet".to_string(),
        "--tx-hash".to_string(),
        tx_hash.clone(),
        "--json".to_string(),
    ];
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["sourceTx"]["kind"]["value"], tx_hash);
    assert_eq!(value["messageId"], message_id.to_hex());
    assert_eq!(value["stepResult"], "pending");
    assert_eq!(value["transferStatus"], "attestation_pending");
    h.signer.assert_zero_contact();
}

#[test]
#[allow(clippy::too_many_lines)]
fn status_maps_iris_403_cloudflare_html_and_shape_errors_to_diagnostics_not_unsupported_http() {
    let mut h = BridgeHarness::new("status-iris-http-errors");
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    let now = h.clock.now();
    let raw403 = std::fs::read_to_string(
        bridge_support::workspace_root().join("fixtures/iris-http/raw/cloudflare-403-1010.txt"),
    )
    .expect("real 403 capture");
    let cases = [
        (
            "status-iris-403",
            iris::IrisReply::status(403, raw403),
            "iris_http_error",
            403,
            "source_unavailable",
            true,
        ),
        (
            "status-iris-html",
            iris::IrisReply::ok("<html><body>maintenance</body></html>"),
            "iris_non_json_response",
            200,
            "unsupported_format",
            false,
        ),
        (
            "status-iris-shape",
            iris::IrisReply::ok(r#"{"unexpected":true}"#),
            "iris_shape_mismatch",
            200,
            "insufficient_data",
            false,
        ),
    ];
    for (transfer_id, reply, category, http_status, reason_code, reason_has_1010) in cases {
        let mut spec = base_spec(transfer_id);
        let (raw, message_id) = burn_raw_for(&spec, 4, BridgeMode::Standard, 400_000_000);
        spec.message_id = Some(message_id);
        spec.verified = Some(
            VerifiedTransferFacts::new(
                spec.route.source_domain(),
                spec.route.destination_domain(),
                NativeUsdcAsset::evm(
                    BridgeChain::EthereumMainnet,
                    EvmAddress::parse("0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48").unwrap(),
                )
                .unwrap(),
                spec.amount,
                spec.recipient.clone(),
            )
            .unwrap(),
        );
        seed_recipient_ata(&h, &spec);
        let id = insert_record(&h, spec, now);
        push_evm_receipt(&h, &evm_hash(0x21), &raw);
        h.iris.push_message(reply);
        let (code, output) = run_argv(
            &mut h,
            &["status", "--transfer-id", id.as_str(), "--json"]
                .iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>(),
        );
        assert_eq!(code, 1, "{transfer_id}: {output}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(
            value["transferStatus"], "manual_intervention",
            "{transfer_id}"
        );
        assert_eq!(value["nextStep"], "manual_intervention", "{transfer_id}");
        assert_eq!(
            value["error"]["code"], "manual_intervention",
            "{transfer_id}"
        );
        assert_eq!(value["error"]["retryable"], true, "{transfer_id}");
        assert_eq!(
            value["attestation"]["status"], "unavailable",
            "{transfer_id}"
        );
        assert_eq!(
            value["attestation"]["reason"]["code"], reason_code,
            "{transfer_id}: {output}"
        );
        let reason_message = value["attestation"]["reason"]["message"].as_str().unwrap();
        if reason_has_1010 {
            assert!(
                reason_message.contains("403"),
                "{transfer_id}: {reason_message}"
            );
            assert!(
                reason_message.contains("1010"),
                "{transfer_id}: {reason_message}"
            );
            assert!(
                !output.contains("unsupported_format"),
                "{transfer_id}: HTTP error must not be swallowed into unsupported_format"
            );
        }
        assert_eq!(
            value["diagnostics"]["category"], category,
            "{transfer_id}: {output}"
        );
        assert_eq!(
            value["diagnostics"]["httpStatus"], http_status,
            "{transfer_id}: {output}"
        );
        assert!(
            value["diagnostics"]["message"].as_str().is_some(),
            "{transfer_id}: diagnostics message required"
        );
        if reason_has_1010 {
            assert!(
                value["diagnostics"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("1010"),
                "{transfer_id}: {output}"
            );
        }
        h.iris.clear_trace();
    }
    h.signer.assert_zero_contact();
    assert_eq!(h.solana.count_method("sendTransaction"), 0);
}
