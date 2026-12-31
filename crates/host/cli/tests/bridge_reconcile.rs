//! EVM submit-unknown reconciliation regressions for durable approve/burn
//! records, status/resume lookup matrix, idempotency and read-only captures.

mod bridge_support;

#[path = "../src/bridge_cli.rs"]
mod bridge_cli;

use std::fs;
use std::os::unix::fs::PermissionsExt;

use bridge_support::rpc::ScriptReply;
use bridge_support::*;
use serde_json::Value;
use sha2::{Digest, Sha256};
use uniclaviger_data::bridge::*;
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::shapes::WalletAddress;
use uniclaviger_evm::{
    EvmProfile, ExtractBurnInput, ExtractBurnTask, ParseReceiptInput, ParseReceiptTask,
};
use uniclaviger_store::{BridgePreviewTask, BridgeRecordTask, LegacyCleanupPermission};

const RECONCILE_DIR: &str = "fixtures/rpc/evm-bridge-reconcile";
const ARB_TOKEN: &str = "0xaf88d065e77c8cc2239327c5edb3a432268e5831";

fn run_argv(h: &mut BridgeHarness, argv: &[String]) -> (u8, String) {
    let refs: Vec<&str> = argv.iter().map(String::as_str).collect();
    outcome_parts(h.run(&refs))
}

fn fixture_text(relative: &str) -> String {
    fs::read_to_string(workspace_root().join(RECONCILE_DIR).join(relative)).unwrap()
}

fn fixture_json(relative: &str) -> Value {
    serde_json::from_str(&fixture_text(relative)).unwrap()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn copy_fixture_record(h: &mut BridgeHarness, relative: &str) -> BridgeTransferId {
    let document = fixture_json(relative);
    let transfer_id = BridgeTransferId::parse(
        document["record"]["transferId"]
            .as_str()
            .expect("fixture transferId"),
    )
    .unwrap();
    let updated_at = document["record"]["updatedAt"].as_i64().unwrap();
    let store_root = h.root.path().join("store");
    let transfers = store_root.join("bridge-transfers");
    let v1 = transfers.join("v1");
    fs::create_dir_all(&v1).unwrap();
    for directory in [&store_root, &transfers, &v1] {
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let path = v1.join(format!("{transfer_id}.json"));
    fs::copy(workspace_root().join(RECONCILE_DIR).join(relative), &path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    h.clock.set(updated_at + 1_000);
    transfer_id
}

fn write_record_document(h: &mut BridgeHarness, document: &Value) -> BridgeTransferId {
    let transfer_id = BridgeTransferId::parse(
        document["record"]["transferId"]
            .as_str()
            .expect("fixture transferId"),
    )
    .unwrap();
    let updated_at = document["record"]["updatedAt"].as_i64().unwrap();
    let store_root = h.root.path().join("store");
    let transfers = store_root.join("bridge-transfers");
    let v1 = transfers.join("v1");
    fs::create_dir_all(&v1).unwrap();
    for directory in [&store_root, &transfers, &v1] {
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let path = v1.join(format!("{transfer_id}.json"));
    fs::write(&path, serde_json::to_vec_pretty(document).unwrap()).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    h.clock.set(updated_at + 1_000);
    transfer_id
}

fn fixture_record_document(relative: &str) -> Value {
    fixture_json(relative)
}

fn record_path(h: &BridgeHarness, id: &BridgeTransferId) -> std::path::PathBuf {
    h.root
        .path()
        .join("store")
        .join("bridge-transfers")
        .join("v1")
        .join(format!("{id}.json"))
}

fn load_record(h: &BridgeHarness, id: &BridgeTransferId) -> BridgeTransferRecord {
    let now = h.clock.now();
    match BridgeRecordTask::new(&h.root.store()).load(id, now, LegacyCleanupPermission::Permitted) {
        ProcessResult::Completed((_, record)) => record,
        other => panic!("record load failed: {other:?}"),
    }
}

fn seed_recipient(h: &BridgeHarness, record: &BridgeTransferRecord) {
    let mint = WalletAddress::parse(USDC_MINT).unwrap();
    h.solana.set_account(&mint, Some(mint_account_value()));
    if let BridgeRecipientAddress::Solana(recipient) = record.recipient().address() {
        h.solana.set_account(
            recipient.ata(),
            Some(ata_account_value(recipient.owner(), 1_000_000_000)),
        );
    }
}

fn real_receipt_result(relative: &str) -> Value {
    fixture_json(relative)["result"].clone()
}

fn push_receipt(h: &BridgeHarness, result: Value) {
    h.evm.push_on(
        ARB_URL,
        "eth_getTransactionReceipt",
        ScriptReply::Result(result),
    );
}

fn push_real_receipts(h: &BridgeHarness, result: &Value, count: usize) {
    for _ in 0..count {
        push_receipt(h, result.clone());
    }
}

fn burn_tx_hash() -> String {
    "0x41427be31e15d2e66ebd3bfd67f709804b952799a63b03aa33620e4d69588038".to_string()
}

fn approve_tx_hash() -> String {
    "0x554da83016a8f0959be45c8fb9cebdba3c97a65f4599e8eafa135ba3962f0198".to_string()
}

fn real_burn_message_id() -> MessageId {
    let result = real_receipt_result("raw/arbitrum-receipt-burn.json");
    let receipt = ParseReceiptTask::new()
        .run(ParseReceiptInput { value: &result })
        .into_result()
        .unwrap();
    let event = ExtractBurnTask::new()
        .run(ExtractBurnInput {
            profile: EvmProfile::arbitrum_one(),
            receipt: &receipt,
        })
        .into_result()
        .unwrap();
    MessageId::from_bytes(uniclaviger_evm::keccak256(event.message())).unwrap()
}

fn real_ready_capture_message_id() -> MessageId {
    let ready = fixture_json("raw/iris-messages-3-burn-ready.json");
    let hex = ready["messages"][0]["message"]
        .as_str()
        .unwrap()
        .strip_prefix("0x")
        .unwrap();
    let raw = wire::hex_decode(hex);
    MessageId::from_bytes(uniclaviger_evm::keccak256(&raw)).unwrap()
}

fn assert_zero_signer_and_broadcast(h: &BridgeHarness) {
    assert_eq!(h.signer.stats().identity_calls, 0);
    assert_eq!(h.signer.stats().sign_calls, 0);
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 0);
    assert_eq!(h.evm.count_method("eth_estimateGas"), 0);
    assert_eq!(h.solana.count_method("sendTransaction"), 0);
}

fn burn_status_argv(command: &str, transfer_id: &BridgeTransferId) -> Vec<String> {
    vec![
        command.to_string(),
        "--transfer-id".to_string(),
        transfer_id.as_str().to_string(),
        "--json".to_string(),
    ]
}

fn burn_source_argv(command: &str) -> Vec<String> {
    vec![
        command.to_string(),
        "--source".to_string(),
        "arbitrum-one".to_string(),
        "--tx-hash".to_string(),
        burn_tx_hash(),
        "--json".to_string(),
    ]
}

fn approve_status_argv(command: &str, transfer_id: &BridgeTransferId) -> Vec<String> {
    vec![
        command.to_string(),
        "--transfer-id".to_string(),
        transfer_id.as_str().to_string(),
        "--json".to_string(),
    ]
}

fn approve_source_argv(command: &str) -> Vec<String> {
    vec![
        command.to_string(),
        "--source".to_string(),
        "arbitrum-one".to_string(),
        "--tx-hash".to_string(),
        approve_tx_hash(),
        "--json".to_string(),
    ]
}

#[test]
fn real_reconcile_fixture_hashes_provenance_and_secret_policy() {
    let manifest = fixture_json("manifest.json");
    assert_eq!(manifest["secretMaterial"], false);
    assert_eq!(manifest["fixtureSet"], "evm-bridge-reconcile");
    assert_eq!(manifest["capture"]["network"], "arbitrum-one");
    assert_eq!(manifest["capture"]["chainId"], 42161);
    let files = manifest["files"].as_array().unwrap();
    assert_eq!(files.len(), 7);
    for entry in files {
        let relative = entry["path"].as_str().unwrap();
        let bytes = fs::read(workspace_root().join(RECONCILE_DIR).join(relative)).unwrap();
        assert_eq!(sha256_hex(&bytes), entry["sha256"].as_str().unwrap());
        let text = String::from_utf8(bytes).unwrap();
        for forbidden in [
            "://",
            "Authorization:",
            "Bearer ",
            "PRIVATE KEY",
            "signedTransaction",
            "eventFrozenSignedBytes",
        ] {
            assert!(!text.contains(forbidden), "{relative} leaked {forbidden:?}");
        }
    }
    let vectors_path = workspace_root().join(RECONCILE_DIR).join("vectors.json");
    assert_eq!(
        manifest["vectorFile"]["sha256"].as_str().unwrap(),
        sha256_hex(&fs::read(&vectors_path).unwrap())
    );
    let vectors: Value = serde_json::from_slice(&fs::read(&vectors_path).unwrap()).unwrap();
    assert_eq!(vectors["vectors"].as_array().unwrap().len(), 4);
    for vector in vectors["vectors"].as_array().unwrap() {
        assert_eq!(vector["label"], "synthetic");
        assert_eq!(vector["origin"]["kind"], "synthetic-generated");
        assert!(vector["origin"].get("captureFile").is_none());
    }
    assert_eq!(real_burn_message_id().to_hex().len(), 64);
}

#[test]
#[allow(clippy::too_many_lines)]
fn real_burn_unknown_reconciles_across_status_resume_and_both_lookups() {
    let expected_message_id = real_burn_message_id();
    let receipt = real_receipt_result("raw/arbitrum-receipt-burn.json");
    let iris_pending = fixture_text("raw/iris-messages-3-burn-pending.json");
    for (command, by_hash) in [
        ("status", false),
        ("status", true),
        ("resume", false),
        ("resume", true),
    ] {
        let mut h = BridgeHarness::new(&format!("reconcile-burn-{command}-{by_hash}"));
        h.signer.set_mode(signer::FakeSignerMode::Locked);
        let transfer_id = copy_fixture_record(&mut h, "records/burn-unknown.json");
        let record = load_record(&h, &transfer_id);
        seed_recipient(&h, &record);
        let receipt_calls = if by_hash { 2 } else { 1 };
        push_real_receipts(&h, &receipt, receipt_calls);
        h.iris
            .push_message(iris::IrisReply::ok(iris_pending.clone()));
        let argv = if by_hash {
            burn_source_argv(command)
        } else {
            burn_status_argv(command, &transfer_id)
        };
        let (code, output) = run_argv(&mut h, &argv);
        assert_eq!(code, 0, "{command} by_hash={by_hash}: {output}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["sourceTx"]["kind"]["value"], burn_tx_hash());
        assert_eq!(value["messageId"], expected_message_id.to_hex());
        assert_eq!(value["transferStatus"], "attestation_pending");
        assert_eq!(value["stepResult"], "pending");
        assert_eq!(value["submitted"], "false");
        assert_eq!(value["nextStep"], "wait_for_attestation");
        assert_eq!(value["attestation"]["status"], "pending");
        assert!(value["error"].is_null(), "{output}");
        if command == "resume" {
            assert!(value["warnings"].as_array().unwrap().iter().any(|warning| {
                warning.as_str().is_some_and(|text| {
                    text.contains("restored completed steps:") && text.contains("burn")
                })
            }));
        }
        assert_zero_signer_and_broadcast(&h);
        let stored = load_record(&h, &transfer_id);
        assert_eq!(stored.status(), BridgeTransferStatus::AttestationPending);
        assert_eq!(stored.next_step(), BridgeNextStep::WaitForAttestation);
        assert_eq!(
            stored.burn_tx().and_then(|tx| match tx.kind() {
                BridgeTransactionKind::EvmHash(hash) => Some(hash.as_str().to_string()),
                _ => None,
            }),
            Some(burn_tx_hash())
        );
        assert_eq!(stored.message_id(), Some(expected_message_id));
        assert!(stored.verified().is_some());
        assert_eq!(stored.burn().state(), BridgeStepState::Confirmed);
        assert_eq!(stored.receive().state(), BridgeStepState::NotStarted);
        let after_first = fs::read(record_path(&h, &transfer_id)).unwrap();
        // A repeated status/resume with the same chain answers is idempotent:
        // no new CAS write, revision or error-state change.
        push_real_receipts(&h, &receipt, 1);
        h.iris
            .push_message(iris::IrisReply::ok(iris_pending.clone()));
        let (code, output) = run_argv(&mut h, &burn_status_argv("status", &transfer_id));
        assert_eq!(code, 0, "{output}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["transferStatus"], "attestation_pending");
        assert_eq!(
            fs::read(record_path(&h, &transfer_id)).unwrap(),
            after_first
        );
        assert_zero_signer_and_broadcast(&h);
    }
}

#[test]
fn real_burn_unknown_reconciles_ready_attestation_and_resume_moves_to_receive() {
    let expected_message_id = real_ready_capture_message_id();
    let template_message_id = real_burn_message_id();
    assert_ne!(expected_message_id, template_message_id);
    assert_eq!(
        expected_message_id.to_hex(),
        "ae3f85fc9b30e5c8fb03d320af0c6e2b2191d6728a0de3961fb870a8bb0afbc7"
    );
    let receipt = real_receipt_result("raw/arbitrum-receipt-burn.json");
    let ready_body = fixture_text("raw/iris-messages-3-burn-ready.json");
    let mut h = BridgeHarness::new("reconcile-burn-ready");
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    let transfer_id = copy_fixture_record(&mut h, "records/burn-unknown.json");
    let record = load_record(&h, &transfer_id);
    seed_recipient(&h, &record);
    push_real_receipts(&h, &receipt, 1);
    // First query is bound to the event-template id; the canonical attested
    // message id differs in the placeholder nonce/finality bytes, so the
    // shared source-template fallback queries Iris once more by source tx hash.
    h.iris.push_message(iris::IrisReply::ok(ready_body.clone()));
    h.iris.push_message(iris::IrisReply::ok(ready_body.clone()));
    let (code, output) = run_argv(&mut h, &burn_status_argv("status", &transfer_id));
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["sourceTx"]["kind"]["value"], burn_tx_hash());
    assert_eq!(value["messageId"], expected_message_id.to_hex());
    assert_eq!(value["transferStatus"], "attestation_ready");
    assert_eq!(value["nextStep"], "receive");
    assert_eq!(value["attestation"]["status"], "ready");
    assert!(value["error"].is_null(), "{output}");
    assert_zero_signer_and_broadcast(&h);
    let stored = load_record(&h, &transfer_id);
    assert_eq!(stored.status(), BridgeTransferStatus::AttestationReady);
    assert_eq!(stored.next_step(), BridgeNextStep::Receive);
    assert_eq!(stored.burn().state(), BridgeStepState::Confirmed);
    assert_eq!(stored.message_id(), Some(template_message_id));
    assert_eq!(
        stored
            .last_known()
            .iter()
            .find(|fact| fact.key() == "attestedMessageId")
            .and_then(|fact| MessageId::parse_hex(fact.value()).ok()),
        Some(expected_message_id)
    );

    // Resume on an already-reconciled record advances safely to the next
    // executable/simulatable receive stage without re-burning or re-signing.
    push_real_receipts(&h, &receipt, 1);
    h.iris.push_message(iris::IrisReply::ok(ready_body));
    let (code, output) = run_argv(&mut h, &burn_status_argv("resume", &transfer_id));
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["transferStatus"], "attestation_ready");
    assert_eq!(value["nextStep"], "receive");
    assert_eq!(value["sourceTx"]["kind"]["value"], burn_tx_hash());
    assert_zero_signer_and_broadcast(&h);
}

#[test]
fn real_burn_unknown_receipt_failed_pending_not_found_and_iris_error_stay_fail_closed() {
    let receipt = real_receipt_result("raw/arbitrum-receipt-burn.json");
    let reverted = fixture_json("vectors.json")["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|vector| vector["id"] == "evm.reconcile.receipt.reverted")
        .unwrap()["value"]["result"]
        .clone();
    let not_found = Value::Null;
    for (label, reply, expected_status, expected_error) in [
        (
            "reverted",
            ScriptReply::Result(reverted),
            "burn_failed",
            "simulation_failed",
        ),
        (
            "not_found",
            ScriptReply::Result(not_found),
            "burn_unknown",
            "submit_unknown",
        ),
        (
            "timeout",
            ScriptReply::Timeout,
            "burn_unknown",
            "source_unavailable",
        ),
    ] {
        let mut h = BridgeHarness::new(&format!("reconcile-burn-{label}"));
        h.signer.set_mode(signer::FakeSignerMode::Locked);
        let transfer_id = copy_fixture_record(&mut h, "records/burn-unknown.json");
        let before = fs::read(record_path(&h, &transfer_id)).unwrap();
        h.evm.push_on(ARB_URL, "eth_getTransactionReceipt", reply);
        let (code, output) = run_argv(&mut h, &burn_status_argv("status", &transfer_id));
        assert_eq!(code, 1, "{label}: {output}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["transferStatus"], expected_status, "{label}");
        assert_eq!(value["error"]["code"], expected_error, "{label}");
        assert_eq!(
            value["stepResult"],
            if label == "reverted" {
                "failed"
            } else {
                "unknown"
            }
        );
        assert_eq!(value["sourceTx"]["kind"]["value"], burn_tx_hash());
        assert_eq!(
            fs::read(record_path(&h, &transfer_id)).unwrap(),
            before,
            "{label}: fail-closed status must not rewrite unknown record"
        );
        assert_zero_signer_and_broadcast(&h);
        // Repeating the same fail-closed query does not change bytes/state.
        h.evm.push_on(
            ARB_URL,
            "eth_getTransactionReceipt",
            ScriptReply::Result(Value::Null),
        );
        let _ = run_argv(&mut h, &burn_status_argv("status", &transfer_id));
    }

    // Receipt success but Iris HTTP error keeps manual intervention, no fake success.
    let mut h = BridgeHarness::new("reconcile-iris-error");
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    let transfer_id = copy_fixture_record(&mut h, "records/burn-unknown.json");
    seed_recipient(&h, &load_record(&h, &transfer_id));
    let iris_error = fixture_json("vectors.json")["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|vector| vector["id"] == "iris.reconcile.http_403")
        .unwrap()["value"]
        .clone();
    push_receipt(&h, receipt.clone());
    h.iris.push_message(iris::IrisReply::status(
        iris_error["status"].as_u64().unwrap() as u16,
        iris_error["body"].as_str().unwrap(),
    ));
    let (code, output) = run_argv(&mut h, &burn_status_argv("status", &transfer_id));
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["transferStatus"], "manual_intervention");
    assert_eq!(value["nextStep"], "manual_intervention");
    assert_eq!(value["error"]["code"], "manual_intervention");
    assert_eq!(value["sourceTx"]["kind"]["value"], burn_tx_hash());
    assert_eq!(value["messageId"], real_burn_message_id().to_hex());
    assert_eq!(value["diagnostics"]["category"], "iris_http_error");
    assert_eq!(value["diagnostics"]["httpStatus"], 403);
    assert_ne!(value["transferStatus"], "attestation_ready");
    assert_zero_signer_and_broadcast(&h);
    let after_first = fs::read(record_path(&h, &transfer_id)).unwrap();
    let stored = load_record(&h, &transfer_id);
    assert_eq!(stored.burn().state(), BridgeStepState::Confirmed);
    assert_ne!(stored.status(), BridgeTransferStatus::Completed);
    // Idempotent repeat: same Iris failure does not rewrite the record.
    push_receipt(&h, receipt);
    h.iris.push_message(iris::IrisReply::status(
        iris_error["status"].as_u64().unwrap() as u16,
        iris_error["body"].as_str().unwrap(),
    ));
    let (code, output) = run_argv(&mut h, &burn_status_argv("status", &transfer_id));
    assert_eq!(code, 1, "{output}");
    assert_eq!(
        fs::read(record_path(&h, &transfer_id)).unwrap(),
        after_first
    );
}

#[test]
fn approve_unknown_reconciles_status_resume_and_source_hash_lookup() {
    let receipt = real_receipt_result("raw/arbitrum-receipt-approve.json");
    for (command, by_hash) in [
        ("status", false),
        ("resume", false),
        ("status", true),
        ("resume", true),
    ] {
        let mut h = BridgeHarness::new(&format!("reconcile-approve-{command}-{by_hash}"));
        h.signer.set_mode(signer::FakeSignerMode::Locked);
        let transfer_id = copy_fixture_record(&mut h, "records/approve-unknown.json");
        let receipt_calls = if by_hash { 2 } else { 1 };
        push_real_receipts(&h, &receipt, receipt_calls);
        let argv = if by_hash {
            approve_source_argv(command)
        } else {
            approve_status_argv(command, &transfer_id)
        };
        let (code, output) = run_argv(&mut h, &argv);
        assert_eq!(code, 0, "{command} by_hash={by_hash}: {output}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["sourceTx"]["kind"]["value"], approve_tx_hash());
        assert_eq!(value["transferStatus"], "approve_confirmed");
        assert_eq!(value["stepResult"], "confirmed");
        assert_eq!(value["submitted"], "true");
        assert_eq!(value["nextStep"], "burn");
        assert!(value["error"].is_null(), "{output}");
        assert!(value["messageId"].is_null());
        assert!(value["attestation"].is_null());
        if command == "resume" {
            assert!(value["warnings"].as_array().unwrap().iter().any(|warning| {
                warning
                    .as_str()
                    .is_some_and(|text| text.contains("restored completed steps: approve"))
            }));
        }
        assert_zero_signer_and_broadcast(&h);
        let stored = load_record(&h, &transfer_id);
        assert_eq!(stored.status(), BridgeTransferStatus::ApproveConfirmed);
        assert_eq!(stored.next_step(), BridgeNextStep::Burn);
        assert_eq!(stored.approve().state(), BridgeStepState::Confirmed);
        assert_eq!(
            stored.approve().tx().and_then(|tx| match tx.kind() {
                BridgeTransactionKind::EvmHash(hash) => Some(hash.as_str().to_string()),
                _ => None,
            }),
            Some(approve_tx_hash())
        );
        assert!(stored.burn_tx().is_none());
        assert_eq!(stored.burn().state(), BridgeStepState::NotStarted);
        let after_first = fs::read(record_path(&h, &transfer_id)).unwrap();
        push_receipt(&h, receipt.clone());
        let (code, output) = run_argv(&mut h, &approve_status_argv("status", &transfer_id));
        assert_eq!(code, 0, "{output}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["transferStatus"], "approve_confirmed");
        assert_eq!(value["nextStep"], "burn");
        assert_eq!(
            fs::read(record_path(&h, &transfer_id)).unwrap(),
            after_first
        );
    }
}

#[test]
fn approve_unknown_receipt_failed_and_pending_stay_fail_closed() {
    let approve_receipt = real_receipt_result("raw/arbitrum-receipt-approve.json");
    let mut reverted = approve_receipt.clone();
    reverted["status"] = Value::String("0x0".to_string());
    reverted["logs"] = Value::Array(Vec::new());
    for (label, reply, expected_step, expected_status, expected_error) in [
        (
            "failed",
            ScriptReply::Result(reverted),
            "failed",
            "failed",
            "simulation_failed",
        ),
        (
            "pending",
            ScriptReply::Result(Value::Null),
            "unknown",
            "manual_intervention",
            "submit_unknown",
        ),
        (
            "timeout",
            ScriptReply::Timeout,
            "unknown",
            "manual_intervention",
            "source_unavailable",
        ),
    ] {
        let mut h = BridgeHarness::new(&format!("reconcile-approve-{label}"));
        h.signer.set_mode(signer::FakeSignerMode::Locked);
        let transfer_id = copy_fixture_record(&mut h, "records/approve-unknown.json");
        let before = fs::read(record_path(&h, &transfer_id)).unwrap();
        h.evm.push_on(ARB_URL, "eth_getTransactionReceipt", reply);
        let (code, output) = run_argv(&mut h, &approve_status_argv("status", &transfer_id));
        assert_eq!(code, 1, "{label}: {output}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["stepResult"], expected_step, "{label}");
        assert_eq!(value["transferStatus"], expected_status, "{label}");
        assert_eq!(value["error"]["code"], expected_error, "{label}");
        assert_eq!(value["sourceTx"]["kind"]["value"], approve_tx_hash());
        assert_ne!(value["transferStatus"], "approve_confirmed");
        assert_eq!(
            fs::read(record_path(&h, &transfer_id)).unwrap(),
            before,
            "{label}: fail-closed status must not rewrite unknown record"
        );
        let stored = load_record(&h, &transfer_id);
        assert_eq!(stored.approve().state(), BridgeStepState::SubmitUnknown);
        assert_zero_signer_and_broadcast(&h);
    }
}

#[test]
fn evm_submit_accepted_then_pending_receipt_keeps_top_level_source_tx_consistent() {
    let mut h = BridgeHarness::new("evm-submit-top-level-burn");
    let payer = h.signer.evm_address();
    let recipient = h.signer.solana_wallet();
    seed_recipient_for_wallet(&h, &recipient);
    let argv = vec![
        "burn".to_string(),
        "--source".to_string(),
        "arbitrum-one".to_string(),
        "--destination".to_string(),
        "solana-mainnet-beta".to_string(),
        "--payer".to_string(),
        payer.as_str().to_string(),
        "--recipient".to_string(),
        recipient.as_str().to_string(),
        "--amount".to_string(),
        "0.000001".to_string(),
        "--fee-bound".to_string(),
        "0.000000".to_string(),
        "--json".to_string(),
    ];
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    let transfer_id = BridgeTransferId::parse(sim["transferId"].as_str().unwrap()).unwrap();
    let mut exec = argv;
    exec.push("--execute".into());
    exec.push("--confirm-digest".into());
    exec.push(digest);
    // sendRawTransaction is accepted with the local signed hash, then the
    // immediate receipt poll returns null so the step ends submit_unknown.
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "unknown");
    assert_eq!(value["transferStatus"], "burn_unknown");
    assert_eq!(value["error"]["code"], "submit_unknown");
    let report_hash = value["sourceTx"]["kind"]["value"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(report_hash.starts_with("0x") && report_hash.len() == 66);
    let stored = load_record(&h, &transfer_id);
    assert_eq!(stored.status(), BridgeTransferStatus::BurnUnknown);
    assert_eq!(stored.burn().state(), BridgeStepState::SubmitUnknown);
    assert_eq!(value["sourceTx"]["kind"]["kind"], "evm_hash");
    assert_eq!(
        stored.burn_tx().and_then(|tx| match tx.kind() {
            BridgeTransactionKind::EvmHash(hash) => Some(hash.as_str().to_string()),
            _ => None,
        }),
        Some(report_hash.clone())
    );
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 1);
}

#[test]
fn evm_submit_ambiguous_approve_keeps_tx_identity_and_status_reconciles() {
    let mut h = BridgeHarness::new("evm-submit-approve-ambiguous");
    let payer = h.signer.evm_address();
    h.evm.push_on(
        ARB_URL,
        "eth_call",
        ScriptReply::Result(Value::String(format!("0x{:064x}", 0u64))),
    );
    let argv = vec![
        "approve".into(),
        "--source".into(),
        "arbitrum-one".into(),
        "--destination".into(),
        "solana-mainnet-beta".into(),
        "--payer".into(),
        payer.as_str().into(),
        "--token".into(),
        ARB_TOKEN.into(),
        "--spender".into(),
        TOKEN_MESSENGER_EVM.into(),
        "--amount".into(),
        "0.000001".into(),
        "--json".into(),
    ];
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let sim: Value = serde_json::from_str(&output).unwrap();
    let digest = sim["confirmationDigest"].as_str().unwrap().to_string();
    let transfer_id = BridgeTransferId::parse(sim["transferId"].as_str().unwrap()).unwrap();
    h.evm
        .push_on(ARB_URL, "eth_sendRawTransaction", ScriptReply::Timeout);
    let mut exec = argv;
    exec.push("--execute".into());
    exec.push("--confirm-digest".into());
    exec.push(digest);
    let (code, output) = run_argv(&mut h, &exec);
    assert_eq!(code, 1, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "unknown");
    assert_eq!(value["error"]["code"], "submit_unknown");
    let tx_hash = value["sourceTx"]["kind"]["value"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(tx_hash.starts_with("0x") && tx_hash.len() == 66);
    let stored = load_record(&h, &transfer_id);
    assert_eq!(stored.approve().state(), BridgeStepState::SubmitUnknown);
    assert_eq!(
        stored.approve().tx().and_then(|tx| match tx.kind() {
            BridgeTransactionKind::EvmHash(hash) => Some(hash.as_str().to_string()),
            _ => None,
        }),
        Some(tx_hash.clone())
    );
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 1);
    // The ambiguous broadcast is reconciled from the retained approve tx hash.
    push_receipt(
        &h,
        serde_json::json!({
            "transactionHash": tx_hash,
            "blockNumber": "0x100",
            "blockHash": format!("0x{:064x}", 256),
            "status": "0x1",
            "gasUsed": "0x5208",
            "logs": []
        }),
    );
    let (code, output) = run_argv(&mut h, &approve_status_argv("status", &transfer_id));
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["transferStatus"], "approve_confirmed");
    assert_eq!(value["nextStep"], "burn");
    assert_eq!(value["sourceTx"]["kind"]["value"], tx_hash);
    assert_eq!(h.evm.count_method("eth_sendRawTransaction"), 1);
}

#[test]
fn source_tx_hash_fail_closed_receipts_still_use_persisted_step_identities() {
    let reverted = fixture_json("vectors.json")["vectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|vector| vector["id"] == "evm.reconcile.receipt.reverted")
        .unwrap()["value"]["result"]
        .clone();
    let approve_receipt = real_receipt_result("raw/arbitrum-receipt-approve.json");
    let mut approve_reverted = approve_receipt;
    approve_reverted["status"] = Value::String("0x0".to_string());
    approve_reverted["logs"] = Value::Array(Vec::new());
    for (
        label,
        relative,
        argv,
        reply,
        expected_status,
        expected_step,
        expected_error,
        expected_hash,
    ) in [
        (
            "burn-not-found",
            "records/burn-unknown.json",
            burn_source_argv("status"),
            ScriptReply::Result(Value::Null),
            "burn_unknown",
            "unknown",
            "submit_unknown",
            burn_tx_hash(),
        ),
        (
            "burn-reverted",
            "records/burn-unknown.json",
            burn_source_argv("status"),
            ScriptReply::Result(reverted),
            "burn_failed",
            "failed",
            "simulation_failed",
            burn_tx_hash(),
        ),
        (
            "approve-reverted",
            "records/approve-unknown.json",
            approve_source_argv("status"),
            ScriptReply::Result(approve_reverted),
            "failed",
            "failed",
            "simulation_failed",
            approve_tx_hash(),
        ),
    ] {
        let mut h = BridgeHarness::new(&format!("reconcile-source-fail-{label}"));
        h.signer.set_mode(signer::FakeSignerMode::Locked);
        let transfer_id = copy_fixture_record(&mut h, relative);
        let before = fs::read(record_path(&h, &transfer_id)).unwrap();
        if label == "burn-not-found" {
            seed_recipient(&h, &load_record(&h, &transfer_id));
        }
        // Resolve lookup and source observation may each issue one receipt query.
        for _ in 0..2 {
            h.evm
                .push_on(ARB_URL, "eth_getTransactionReceipt", reply.clone());
        }
        let (code, output) = run_argv(&mut h, &argv);
        assert_eq!(code, 1, "{label}: {output}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["transferStatus"], expected_status, "{label}");
        assert_eq!(value["stepResult"], expected_step, "{label}");
        assert_eq!(value["error"]["code"], expected_error, "{label}");
        assert_eq!(value["sourceTx"]["kind"]["value"], expected_hash, "{label}");
        assert_eq!(
            fs::read(record_path(&h, &transfer_id)).unwrap(),
            before,
            "{label}: fail-closed source lookup must not rewrite record"
        );
        assert_zero_signer_and_broadcast(&h);
    }
}

fn seed_recipient_for_wallet(h: &BridgeHarness, wallet: &WalletAddress) {
    let mint = WalletAddress::parse(USDC_MINT).unwrap();
    h.solana.set_account(&mint, Some(mint_account_value()));
    h.solana.set_account(
        &derive_ata(wallet),
        Some(ata_account_value(wallet, 1_000_000_000)),
    );
}

const REAL_TEMPLATE_MESSAGE_ID: &str =
    "da7968b5107c1afc6389f904fe036fe4815dfcc6f0287db96c196742358e054c";
const REAL_CANONICAL_MESSAGE_ID: &str =
    "ae3f85fc9b30e5c8fb03d320af0c6e2b2191d6728a0de3961fb870a8bb0afbc7";
const REAL_RECEIVE_PAYER: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";

fn real_ready_body_with_mutation(index: usize) -> String {
    let mut ready: Value =
        serde_json::from_str(&fixture_text("raw/iris-messages-3-burn-ready.json")).unwrap();
    let hex = ready["messages"][0]["message"]
        .as_str()
        .unwrap()
        .strip_prefix("0x")
        .unwrap();
    let mut raw = wire::hex_decode(hex);
    raw[index] ^= 0xff;
    ready["messages"][0]["message"] = Value::String(format!("0x{}", hex_string(&raw)));
    ready.to_string()
}

fn receive_argv(transfer_id: &BridgeTransferId, message_id: Option<&str>) -> Vec<String> {
    let mut argv = vec![
        "receive".to_string(),
        "--transfer-id".to_string(),
        transfer_id.as_str().to_string(),
        "--destination".to_string(),
        "solana-mainnet-beta".to_string(),
        "--payer".to_string(),
        REAL_RECEIVE_PAYER.to_string(),
    ];
    if let Some(message_id) = message_id {
        argv.push("--message-id".to_string());
        argv.push(message_id.to_string());
    }
    argv.push("--json".to_string());
    argv
}

fn prepare_real_receive_fixture(
    label: &str,
    relative: &str,
    mutate: impl FnOnce(&mut Value),
) -> (BridgeHarness, BridgeTransferId, BridgeTransferRecord) {
    let mut h = BridgeHarness::new(label);
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    let mut document = fixture_record_document(relative);
    mutate(&mut document);
    let transfer_id = write_record_document(&mut h, &document);
    let record = load_record(&h, &transfer_id);
    seed_recipient(&h, &record);
    (h, transfer_id, record)
}

fn push_receive_script(h: &mut BridgeHarness, ready_body: &str) {
    push_receipt(h, real_receipt_result("raw/arbitrum-receipt-burn.json"));
    h.iris
        .push_message(iris::IrisReply::ok(ready_body.to_string()));
}

fn preview_count(h: &BridgeHarness) -> usize {
    let dir = h
        .root
        .path()
        .join("store")
        .join("bridge-previews")
        .join("v1");
    fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|entry| entry.path().extension().is_some_and(|x| x == "json"))
                .count()
        })
        .unwrap_or(0)
}

#[test]
#[allow(clippy::too_many_lines)]
fn real_reconciled_record_receive_simulation_uses_canonical_attested_message() {
    let ready_body = fixture_text("raw/iris-messages-3-burn-ready.json");
    for requested in [
        None,
        Some(REAL_CANONICAL_MESSAGE_ID),
        Some(REAL_TEMPLATE_MESSAGE_ID),
    ] {
        let (mut h, transfer_id, original) = prepare_real_receive_fixture(
            &format!("receive-canonical-{requested:?}"),
            "records/receive-failed-attested.json",
            |_| {},
        );
        assert_eq!(
            original.message_id(),
            Some(MessageId::parse_hex(REAL_TEMPLATE_MESSAGE_ID).unwrap())
        );
        push_receive_script(&mut h, &ready_body);
        let (code, output) = run_argv(&mut h, &receive_argv(&transfer_id, requested));
        assert_eq!(code, 0, "{requested:?}: {output}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["command"], "receive");
        assert_eq!(value["stepResult"], "simulated");
        assert_eq!(value["transferStatus"], "receive_simulated");
        assert_eq!(value["submitted"], "false");
        assert_eq!(value["messageId"], REAL_CANONICAL_MESSAGE_ID);
        let digest = value["confirmationDigest"].as_str().expect("digest");
        assert_eq!(digest.len(), 64);
        assert!(value["expiresAt"].is_number(), "{output}");
        assert!(value["error"].is_null(), "{output}");
        assert_zero_signer_and_broadcast(&h);
        assert_eq!(h.solana.count_method("simulateTransaction"), 1);
        assert_eq!(h.solana.count_method("getSignatureStatuses"), 0);
        assert_eq!(h.iris.count_messages(), 1);
        let stored = load_record(&h, &transfer_id);
        assert_eq!(
            stored.message_id(),
            Some(MessageId::parse_hex(REAL_TEMPLATE_MESSAGE_ID).unwrap())
        );
        assert_eq!(
            stored
                .last_known()
                .iter()
                .find(|fact| fact.key() == "attestedMessageId")
                .and_then(|fact| MessageId::parse_hex(fact.value()).ok()),
            Some(MessageId::parse_hex(REAL_CANONICAL_MESSAGE_ID).unwrap())
        );
        assert_eq!(stored.burn().state(), BridgeStepState::Confirmed);
        assert_eq!(stored.receive().state(), BridgeStepState::Simulated);
        let stored_digest = BridgeDigest::parse_hex(digest).unwrap();
        assert_eq!(stored.receive().step_digest(), Some(stored_digest));
        let now = h.clock.now();
        let preview = match BridgePreviewTask::new(&h.root.store()).load(stored_digest, now) {
            ProcessResult::Completed(preview) => preview,
            other => panic!("preview load failed: {other:?}"),
        };
        assert_eq!(preview.step(), BridgeWriteStep::Receive);
        assert_eq!(
            preview.message_id(),
            Some(MessageId::parse_hex(REAL_CANONICAL_MESSAGE_ID).unwrap())
        );
        assert_eq!(preview_count(&h), 1);
    }
}

#[test]
fn real_reconciled_legacy_record_null_top_level_burn_tx_receives_with_canonical_message() {
    let ready_body = fixture_text("raw/iris-messages-3-burn-ready.json");
    let (mut h, transfer_id, _) = prepare_real_receive_fixture(
        "receive-legacy-burn-tx-null",
        "records/receive-failed-attested.json",
        |document| {
            document["record"]["burnTx"] = Value::Null;
        },
    );
    push_receive_script(&mut h, &ready_body);
    let (code, output) = run_argv(&mut h, &receive_argv(&transfer_id, None));
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "simulated");
    assert_eq!(value["messageId"], REAL_CANONICAL_MESSAGE_ID);
    assert!(value["confirmationDigest"].is_string());
    assert_zero_signer_and_broadcast(&h);
    let stored = load_record(&h, &transfer_id);
    assert!(
        stored.burn_tx().is_none(),
        "legacy top-level burnTx must remain null"
    );
    assert_eq!(
        stored.burn().tx().and_then(|tx| match tx.kind() {
            BridgeTransactionKind::EvmHash(hash) => Some(hash.as_str().to_string()),
            _ => None,
        }),
        Some(burn_tx_hash())
    );
    assert_eq!(stored.burn().state(), BridgeStepState::Confirmed);
    assert_eq!(
        stored.message_id(),
        Some(MessageId::parse_hex(REAL_TEMPLATE_MESSAGE_ID).unwrap())
    );
    assert_eq!(stored.receive().state(), BridgeStepState::Simulated);
}

#[test]
#[allow(clippy::too_many_lines)]
fn reconciled_ready_attestation_receive_simulation_keeps_record_identity_and_legacy_lookup() {
    let receipt = real_receipt_result("raw/arbitrum-receipt-burn.json");
    let ready_body = fixture_text("raw/iris-messages-3-burn-ready.json");
    let (mut h, transfer_id, _) = prepare_real_receive_fixture(
        "reconcile-then-receive",
        "records/burn-unknown.json",
        |_| {},
    );
    push_receipt(&mut h, receipt.clone());
    h.iris.push_message(iris::IrisReply::ok(ready_body.clone()));
    h.iris.push_message(iris::IrisReply::ok(ready_body.clone()));
    let (code, output) = run_argv(&mut h, &burn_status_argv("status", &transfer_id));
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["messageId"], REAL_CANONICAL_MESSAGE_ID);
    assert_eq!(value["transferStatus"], "attestation_ready");
    assert_eq!(value["nextStep"], "receive");
    assert_zero_signer_and_broadcast(&h);
    let reconciled = load_record(&h, &transfer_id);
    assert_eq!(
        reconciled.message_id(),
        Some(MessageId::parse_hex(REAL_TEMPLATE_MESSAGE_ID).unwrap())
    );
    assert_eq!(reconciled.burn_tx().is_some(), true);
    assert_eq!(
        reconciled
            .last_known()
            .iter()
            .find(|fact| fact.key() == "attestedMessageId")
            .and_then(|fact| MessageId::parse_hex(fact.value()).ok()),
        Some(MessageId::parse_hex(REAL_CANONICAL_MESSAGE_ID).unwrap())
    );
    h.evm.clear_trace();
    h.iris.clear_trace();
    h.solana.clear_trace();
    push_receive_script(&mut h, &ready_body);
    let (code, output) = run_argv(&mut h, &receive_argv(&transfer_id, None));
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["stepResult"], "simulated");
    assert_eq!(value["messageId"], REAL_CANONICAL_MESSAGE_ID);
    assert!(value["confirmationDigest"].is_string());
    assert_zero_signer_and_broadcast(&h);
    let stored = load_record(&h, &transfer_id);
    assert_eq!(
        stored.message_id(),
        Some(MessageId::parse_hex(REAL_TEMPLATE_MESSAGE_ID).unwrap())
    );
    assert_eq!(stored.receive().state(), BridgeStepState::Simulated);
}

#[test]
#[allow(clippy::too_many_lines)]
fn tampered_record_message_id_or_attestation_stays_invalid_attestation_fail_closed() {
    let ready_body = fixture_text("raw/iris-messages-3-burn-ready.json");
    let mut wrong_fact = fixture_record_document("records/receive-failed-attested.json");
    for fact in wrong_fact["record"]["lastKnown"].as_array_mut().unwrap() {
        if fact["key"] == "attestedMessageId" {
            fact["value"] = Value::String("11".repeat(32));
        }
    }
    let cases: Vec<(&str, Value, Option<String>)> = vec![
        ("tampered-fact", wrong_fact, Some(ready_body.clone())),
        (
            "tampered-iris-message",
            fixture_record_document("records/receive-failed-attested.json"),
            Some(real_ready_body_with_mutation(12)),
        ),
        (
            "legacy-no-fact-mutated-ready-body",
            {
                let mut doc = fixture_record_document("records/receive-failed-attested.json");
                let facts = doc["record"]["lastKnown"].as_array_mut().unwrap();
                facts.retain(|fact| fact["key"] != "attestedMessageId");
                doc
            },
            Some(real_ready_body_with_mutation(375)),
        ),
    ];
    for (label, document, ready) in cases {
        let mut h = BridgeHarness::new(&format!("receive-mismatch-{label}"));
        h.signer.set_mode(signer::FakeSignerMode::Locked);
        let transfer_id = write_record_document(&mut h, &document);
        let record = load_record(&h, &transfer_id);
        seed_recipient(&h, &record);
        push_receipt(
            &mut h,
            real_receipt_result("raw/arbitrum-receipt-burn.json"),
        );
        let ready = ready.unwrap_or_else(|| ready_body.clone());
        // A record without the attested fact first binds the template id and
        // falls back to a second unbounded Iris query; push the same reply for
        // both queries so the malicious substitution is tested deterministically.
        h.iris.push_message(iris::IrisReply::ok(ready.clone()));
        h.iris.push_message(iris::IrisReply::ok(ready));
        let before_preview_count = preview_count(&h);
        let (code, output) = run_argv(&mut h, &receive_argv(&transfer_id, None));
        assert_eq!(code, 1, "{label}: {output}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["stepResult"], "simulation_failed", "{label}");
        assert_eq!(value["transferStatus"], "receive_failed", "{label}");
        assert_eq!(value["submitted"], "false", "{label}");
        assert_eq!(
            value["error"]["code"], "invalid_attestation",
            "{label}: {output}"
        );
        assert_eq!(value["error"]["stage"], "receive", "{label}");
        assert_eq!(value["error"]["retryable"], false, "{label}");
        assert!(value["confirmationDigest"].is_null(), "{label}");
        assert!(value["expiresAt"].is_null(), "{label}");
        assert_eq!(preview_count(&h), before_preview_count, "{label}");
        assert_zero_signer_and_broadcast(&h);
        assert_eq!(h.solana.count_method("simulateTransaction"), 0, "{label}");
        let stored = load_record(&h, &transfer_id);
        assert_eq!(
            stored.message_id(),
            Some(MessageId::parse_hex(REAL_TEMPLATE_MESSAGE_ID).unwrap()),
            "{label}: top-level messageId must stay immutable"
        );
        assert_eq!(stored.receive().state(), BridgeStepState::Failed, "{label}");
    }
}

#[test]
fn status_resume_reattest_and_canonical_source_lookup_agree_on_canonical_message_id() {
    let receipt = real_receipt_result("raw/arbitrum-receipt-burn.json");
    let ready_body = fixture_text("raw/iris-messages-3-burn-ready.json");
    let make_ready = |document: &mut Value| {
        document["record"]["status"] = Value::String("attestation_ready".to_string());
        document["record"]["nextStep"] = Value::String("receive".to_string());
        document["record"]["receive"]["state"] = Value::String("not_started".to_string());
    };
    for command in ["status", "resume", "reattest"] {
        let (mut h, transfer_id, _) = prepare_real_receive_fixture(
            &format!("receive-around-{command}"),
            "records/receive-failed-attested.json",
            make_ready,
        );
        push_receipt(&mut h, receipt.clone());
        h.iris.push_message(iris::IrisReply::ok(ready_body.clone()));
        let (code, output) = run_argv(&mut h, &burn_status_argv(command, &transfer_id));
        assert_eq!(code, 0, "{command}: {output}");
        let value: Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["messageId"], REAL_CANONICAL_MESSAGE_ID, "{command}");
        assert_eq!(
            value["sourceTx"]["kind"]["value"],
            burn_tx_hash(),
            "{command}"
        );
        assert_eq!(value["nextStep"], "receive", "{command}");
        assert_zero_signer_and_broadcast(&h);
    }

    let mut h = BridgeHarness::new("status-canonical-source-lookup");
    h.signer.set_mode(signer::FakeSignerMode::Locked);
    let mut document = fixture_record_document("records/receive-failed-attested.json");
    make_ready(&mut document);
    let transfer_id = write_record_document(&mut h, &document);
    seed_recipient(&h, &load_record(&h, &transfer_id));
    // One receipt in resolve_lookup plus one in the shared source observation.
    push_real_receipts(&h, &receipt, 2);
    h.iris.push_message(iris::IrisReply::ok(ready_body));
    let argv = vec![
        "status".to_string(),
        "--source".to_string(),
        "arbitrum-one".to_string(),
        "--tx-hash".to_string(),
        burn_tx_hash(),
        "--message-id".to_string(),
        REAL_CANONICAL_MESSAGE_ID.to_string(),
        "--json".to_string(),
    ];
    let (code, output) = run_argv(&mut h, &argv);
    assert_eq!(code, 0, "{output}");
    let value: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["messageId"], REAL_CANONICAL_MESSAGE_ID);
    assert_eq!(value["sourceTx"]["kind"]["value"], burn_tx_hash());
    assert_zero_signer_and_broadcast(&h);
}
