mod bridge_support;

#[path = "../src/bridge_cli.rs"]
mod bridge_cli;

use std::fs;

use bridge_support::*;
use serde_json::Value;
use uniclaviger_data::bridge::*;
use uniclaviger_data::shapes::{MintId, RequestId, Revision, Timestamp, WalletAddress};
use uniclaviger_data::write::SignatureBytes;
use uniclaviger_store::{BridgeRecordTask, LegacyCleanupPermission};

fn run_argv(h: &mut BridgeHarness, argv: &[String]) -> (u8, String) {
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    outcome_parts(h.run(&refs))
}

fn capture(id: &str) -> (Value, Vec<u8>, String) {
    let manifest: Value = serde_json::from_str(
        &fs::read_to_string(
            bridge_support::workspace_root().join("fixtures/iris-http/manifest.json"),
        )
        .expect("manifest"),
    )
    .expect("parse manifest");
    let entry = manifest["captures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|capture| capture["id"].as_str() == Some(id))
        .expect("capture entry")
        .clone();
    let body = fs::read(
        bridge_support::workspace_root()
            .join("fixtures/iris-http")
            .join(entry["path"].as_str().unwrap()),
    )
    .expect("raw capture");
    let sha = {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(&body);
        digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    assert_eq!(entry["sha256"].as_str().unwrap(), sha);
    (entry, body, sha)
}

fn insert_solana_burn_record(
    h: &BridgeHarness,
    transfer_id: &str,
    tx_signature: &str,
    message_id: MessageId,
    payer: &WalletAddress,
    event_account: &WalletAddress,
    now: Timestamp,
) -> BridgeTransferId {
    let route = BridgeRoute::new(BridgeChain::SolanaMainnetBeta, BridgeChain::ArbitrumOne);
    let transfer_id = BridgeTransferId::parse(transfer_id).unwrap();
    let payer_account = ChainAccountAddress::solana(payer.clone());
    let recipient = BridgeRecipient::evm(
        BridgeChain::ArbitrumOne,
        EvmAddress::parse("0x8d35ec74150cede525ef32f98a8476148d170f53").unwrap(),
    )
    .unwrap();
    let amount = UsdcAmount::parse_decimal("0.000001").unwrap();
    let fee_bound = UsdcFee::parse_decimal("0.000000").unwrap();
    let approve = BridgeStepRecord::new(
        BridgeWriteStep::Approve,
        BridgeStepState::Skipped,
        None,
        None,
    )
    .unwrap();
    let burn_tx = BridgeTransactionIdentity::solana(
        SignatureBytes::parse_base58(tx_signature).expect("valid tx signature"),
    );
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
        CctpDomain::new(3).unwrap(),
        NativeUsdcAsset::solana(MintId(USDC_MINT.to_string())).unwrap(),
        amount,
        recipient.clone(),
    )
    .unwrap();
    let record = BridgeTransferRecord::new(
        transfer_id.clone(),
        route,
        RequestId(format!("req-{transfer_id}")),
        payer_account,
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
#[allow(clippy::too_many_lines)]
fn real_ready_capture_rebinds_solana_event_template_message_id_and_reports_ready() {
    let (entry, body, _) = capture("iris.attestation.ready-real");
    let manifest_message_id =
        MessageId::parse_hex(entry["expected"]["messageId"].as_str().unwrap()).unwrap();
    let template_message_id = MessageId::parse_hex(
        entry["expected"]["eventTemplateMessageId"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let tx_signature = entry["query"]["transactionHash"]
        .as_str()
        .unwrap()
        .to_string();
    let canonical_message = extract_ready_message(&body);
    let mut template = canonical_message.clone();
    template[12..44].fill(0);
    template[144..148].fill(0);
    assert_eq!(message_id_of(&template), template_message_id);

    let mut h = BridgeHarness::new("iris-ready-real-rebind");
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    let now = h.clock.now();
    let payer = WalletAddress::parse("Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r").unwrap();
    let event_account =
        WalletAddress::parse("23m7wmahsRveGXqzy2c3pUiAVKC232oJaNvKRivb2AJM").unwrap();
    h.solana.set_account(
        &event_account,
        Some(message_sent_account_value(&template, &payer)),
    );
    let transfer_id = insert_solana_burn_record(
        &h,
        "bridge-1f78a9ef13feda94673f23e1c0c9fa04497f0403",
        &tx_signature,
        template_message_id,
        &payer,
        &event_account,
        now,
    );
    let ready_body = String::from_utf8(body).unwrap();
    h.iris.push_message(iris::IrisReply::ok(ready_body.clone()));
    h.iris.push_message(iris::IrisReply::ok(ready_body));
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", transfer_id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["transferStatus"], "attestation_ready", "{output}");
    assert_eq!(value["stepResult"], "pending");
    assert_eq!(value["nextStep"], "receive");
    assert_eq!(value["messageId"], manifest_message_id.to_hex());
    assert_eq!(value["attestation"]["status"], "ready");
    assert!(value["error"].is_null(), "{output}");
    assert!(value.get("diagnostics").is_none());
    assert_eq!(h.signer.stats().sign_calls, 0);
    assert_eq!(h.solana.count_method("sendTransaction"), 0);
    // The rebound canonical message id is persisted for later receive steps.
    let stored = BridgeRecordTask::new(&h.root.store()).load(
        &transfer_id,
        now,
        LegacyCleanupPermission::Permitted,
    );
    let record = match stored {
        uniclaviger_data::contracts::ProcessResult::Completed((_, record)) => record,
        other => panic!("unexpected load result: {other:?}"),
    };
    let attested = record
        .last_known()
        .iter()
        .find(|fact| fact.key() == "attestedMessageId")
        .and_then(|fact| MessageId::parse_hex(fact.value()).ok());
    assert_eq!(attested, Some(manifest_message_id));
}

#[test]
fn real_pending_capture_replays_as_pending_without_manual_intervention() {
    let (entry, body, _) = capture("iris.attestation.pending-real");
    let tx_signature = entry["query"]["transactionHash"]
        .as_str()
        .unwrap()
        .to_string();
    let mut h = BridgeHarness::new("iris-pending-real");
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    let now = h.clock.now();
    let payer = WalletAddress::parse("Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r").unwrap();
    let event_account =
        WalletAddress::parse("23m7wmahsRveGXqzy2c3pUiAVKC232oJaNvKRivb2AJM").unwrap();
    let template_message_id =
        MessageId::parse_hex("1026d38e703aff90454d0a74bb803a21fefe139eae97a6a950d3b05248207e05")
            .unwrap();
    let transfer_id = insert_solana_burn_record(
        &h,
        "bridge-pending-capture",
        &tx_signature,
        template_message_id,
        &payer,
        &event_account,
        now,
    );
    h.iris
        .push_message(iris::IrisReply::ok(String::from_utf8(body).unwrap()));
    let (code, output) = run_argv(
        &mut h,
        &["status", "--transfer-id", transfer_id.as_str(), "--json"]
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>(),
    );
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["transferStatus"], "attestation_pending");
    assert_eq!(value["nextStep"], "wait_for_attestation");
    assert_eq!(value["attestation"]["status"], "pending");
    assert!(value["error"].is_null(), "{output}");
    assert!(!output.contains("unsupported_format"));
}

fn extract_ready_message(body: &[u8]) -> Vec<u8> {
    let value: Value = serde_json::from_slice(body).expect("ready JSON");
    let hex = value["messages"][0]["message"].as_str().unwrap();
    let hex = hex.strip_prefix("0x").unwrap();
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}
