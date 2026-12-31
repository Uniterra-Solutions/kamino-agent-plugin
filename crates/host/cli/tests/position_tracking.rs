//! T18/I19a/I19b v2 PositionDelivery table, same-bytes resend and pre-sign rebuild budgets and classification tests.
//!
//! These tests mount the production execution module by path and assemble it
//! with a runtime signer key, temp root preview store and a scripted single
//! endpoint. Every case checks the exact RPC method order, sendTransaction
//! byte counts and identical frozen bytes, plus signer identity/sign counts.

mod position_support;

#[path = "../src/host/tasks/execution.rs"]
mod execution;

use std::fs;
use std::str::FromStr;

use serde_json::json;
use uniclaviger_component_task_contract::contracts::{
    CheckPositionSignatureStatusTask, PrepareSignRequestTask, PreviewStoreTask, SignMessageTask,
    SubmitTransactionTask, TaskContract,
};
use uniclaviger_data::contracts::ProcessResult;
use uniclaviger_data::position::{PositionStatus, PreviewState};
use uniclaviger_data::shapes::{RequestId, Revision, Timestamp};
use uniclaviger_data::write::{
    ConfirmationDigest, SignatureBytes, SignedTransaction, UnsignedMessage,
};
use uniclaviger_store::{CreatePositionPreviewTask, LoadPositionPreviewTask};
use uniclaviger_tx_submit::{SendOutcome, TxSubmitError};

use position_support::wire::{WireHeader, WireInstruction, WireMessage, WireVersion};
use position_support::*;

const ENDPOINT: &str = "https://rpc.position-tracking.invalid/rpc";
const PREVIEW_NONCE: &str = "nonce_tracking-1";

struct TrackingFixture {
    root: TempRoot,
    key: RuntimeKey,
    signer: FakeSignerServer,
    store: uniclaviger_store::LocalStore,
    state: execution::PositionExecutionState,
    signed: SignedTransaction,
    digest: ConfirmationDigest,
}

fn signed_message_for(key: &RuntimeKey) -> UnsignedMessage {
    let message = WireMessage {
        version: WireVersion::V0,
        header: WireHeader {
            num_required_signatures: 1,
            num_readonly_signed_accounts: 0,
            num_readonly_unsigned_accounts: 0,
        },
        account_keys: vec![
            key.public_key_bytes(),
            solana_pubkey::Pubkey::from_str(KLEND_PROGRAM_ID)
                .unwrap()
                .to_bytes(),
        ],
        recent_blockhash: [0x11u8; 32],
        instructions: vec![WireInstruction {
            program_id_index: 1,
            accounts: vec![],
            data: vec![2, 64, 66, 15, 0],
        }],
        lookups: vec![],
    };
    UnsignedMessage::new(message.encode().expect("encode v0 message")).unwrap()
}

fn build_fixture(prefix: &str) -> TrackingFixture {
    let root = TempRoot::new(prefix);
    let key = RuntimeKey::generate();
    let signer = FakeSignerServer::start(root.path(), key.clone(), SignerMode::Normal);
    let store = root.store();
    let now = Timestamp::from_millis(FIXED_NOW_MILLIS);
    let expires = Timestamp::from_millis(FIXED_NOW_MILLIS + PREVIEW_TTL_MILLIS);
    let digest = ConfirmationDigest::from_bytes([0x55; 32]);
    let record = uniclaviger_data::position::PreviewRecord::new(
        digest,
        b"canonical-position-payload".to_vec(),
        PREVIEW_NONCE,
        now,
        expires,
        Revision::INITIAL,
        PreviewState::Available,
    )
    .unwrap();
    let record = match CreatePositionPreviewTask::new(&store)
        .create(&record, Revision::INITIAL, now)
        .process_result()
    {
        ProcessResult::Completed(record) => record,
        other => panic!("preview create failed: {other:?}"),
    };
    let mut state = execution::PositionExecutionState::new();
    let loaded = execution::load_preview(
        &store,
        PreviewStoreTask::descriptor(),
        digest,
        now,
        &mut state,
    )
    .unwrap();
    assert_eq!(loaded.revision(), record.revision());
    let claimed = execution::claim_preview(
        &store,
        PreviewStoreTask::descriptor(),
        digest,
        loaded.revision(),
        now,
        &mut state,
    )
    .unwrap();
    assert!(matches!(claimed.state(), PreviewState::Claimed { .. }));

    let identity =
        execution::signer_identity(SignMessageTask::descriptor(), Some(&signer.socket_path()))
            .unwrap();
    assert_eq!(identity, key.signer_public_key());

    let message = signed_message_for(&key);
    let request = execution::prepare_signer_request(
        PrepareSignRequestTask::descriptor(),
        (
            message.clone(),
            RequestId(FIXED_REQUEST_ID.to_string()),
            "kamino-position-v2".to_string(),
        ),
    )
    .unwrap();
    let signed_message = execution::sign_message(
        SignMessageTask::descriptor(),
        Some(&signer.socket_path()),
        request,
        &key.signer_public_key(),
    )
    .unwrap();
    let signed = execution::assemble_signed(
        SignMessageTask::descriptor(),
        &message,
        &signed_message,
        &mut state,
    )
    .unwrap();
    let verified = execution::record_signature(
        &store,
        PreviewStoreTask::descriptor(),
        digest,
        claimed.revision(),
        signed.signature(),
        uniclaviger_store::PreviewSignatureStage::SignedVerified,
        now,
        &mut state,
    )
    .unwrap();
    let frozen = execution::record_signature(
        &store,
        PreviewStoreTask::descriptor(),
        digest,
        verified.revision(),
        signed.signature(),
        uniclaviger_store::PreviewSignatureStage::Frozen,
        now,
        &mut state,
    )
    .unwrap();
    assert!(matches!(frozen.state(), PreviewState::Frozen { .. }));
    assert_eq!(signer.identity_calls(), 1);
    assert_eq!(signer.sign_calls(), 1);
    TrackingFixture {
        root,
        key,
        signer,
        store,
        state,
        signed,
        digest,
    }
}

fn push_send_echo(rpc: &ScriptedRpc) {
    rpc.push_response(
        "sendTransaction",
        ScriptResponse::EchoSubmittedSignature { status: 200 },
    );
}

fn push_send_timeout(rpc: &ScriptedRpc) {
    rpc.push_transport_error("sendTransaction", ScriptResponse::TransportTimeout);
}

fn push_send_duplicate(rpc: &ScriptedRpc) {
    rpc.push_http_body(
        "sendTransaction",
        200,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "error": {"code": -32002, "message": "Transaction already processed"}
        })
        .to_string(),
    );
}

fn push_send_preflight_reject(rpc: &ScriptedRpc) {
    rpc.push_http_body(
        "sendTransaction",
        200,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "error": {
                "code": -32002,
                "message": "Transaction simulation failed: custom program error",
                "data": {"err": {"InstructionError": [0, "Custom"]}}
            }
        })
        .to_string(),
    );
}

fn push_send_wrong_signature(rpc: &ScriptedRpc) {
    let other = SignatureBytes::from_bytes([0xAAu8; 64]).to_base58();
    rpc.push_http_json("sendTransaction", 200, json!(other));
}

fn push_status(rpc: &ScriptedRpc, entry: serde_json::Value) {
    rpc.push_http_json(
        "getSignatureStatuses",
        200,
        json!({"context": {"slot": FIXED_SLOT}, "value": [entry]}),
    );
}

fn status_not_found() -> serde_json::Value {
    serde_json::Value::Null
}

fn status_processed() -> serde_json::Value {
    json!({"slot": FIXED_SLOT, "confirmations": 0, "err": null, "confirmationStatus": "processed"})
}

fn status_confirmed() -> serde_json::Value {
    json!({"slot": FIXED_SLOT, "confirmations": 1, "err": null, "confirmationStatus": "confirmed"})
}

fn status_finalized() -> serde_json::Value {
    json!({"slot": FIXED_SLOT, "confirmations": null, "err": null, "confirmationStatus": "finalized"})
}

fn status_failed() -> serde_json::Value {
    json!({
        "slot": FIXED_SLOT,
        "err": {"InstructionError": [0, "Custom"]},
        "confirmationStatus": "confirmed"
    })
}

fn run_tracking(
    fixture: &mut TrackingFixture,
    rpc: &ScriptedRpc,
) -> (
    Result<SendOutcome, uniclaviger_data::position::PositionError>,
    Result<PositionStatus, uniclaviger_data::position::PositionError>,
) {
    let transport = rpc.tx_transport();
    let broadcast = execution::broadcast(
        &mut fixture.state,
        &fixture.store,
        SubmitTransactionTask::descriptor(),
        &fixture.signed,
        &transport,
        Some(ENDPOINT),
    );
    let status = execution::position_delivery(
        &mut fixture.state,
        &fixture.store,
        CheckPositionSignatureStatusTask::descriptor(),
        &fixture.signed.signature(),
        &transport,
        Some(ENDPOINT),
    );
    (broadcast, status)
}

fn assert_sent_bytes_identical(
    rpc: &ScriptedRpc,
    expected_count: usize,
    expected: &SignedTransaction,
) {
    let sent = rpc.sent_transaction_bytes();
    assert_eq!(sent.len(), expected_count);
    for bytes in &sent {
        assert_eq!(bytes.as_slice(), expected.bytes());
    }
}

fn signer_unchanged(fixture: &TrackingFixture) {
    assert_eq!(fixture.signer.identity_calls(), 1);
    assert_eq!(fixture.signer.sign_calls(), 1);
    assert_eq!(fixture.signer.requests().len(), 1);
    let _ = &fixture.key;
}

fn stored_record(fixture: &TrackingFixture) -> uniclaviger_data::position::PreviewRecord {
    match LoadPositionPreviewTask::new(&fixture.store)
        .load(
            fixture.digest,
            Timestamp::from_millis(FIXED_NOW_MILLIS + 10),
        )
        .process_result()
    {
        ProcessResult::Completed(record) => record,
        other => panic!("stored record must load: {other:?}"),
    }
}

// ------------------------------ negative and edge cases first ----------------

#[test]
fn tracking_source_uses_no_runtime_environment_or_test_switch() {
    let source =
        fs::read_to_string(workspace_root().join("crates/host/cli/src/host/tasks/execution.rs"))
            .unwrap();
    let code: String = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    for forbidden in ["std::env", "env::var", "cfg(", "UNICLAVIGER_"] {
        assert!(
            !code.contains(forbidden),
            "execution module must not consult {forbidden}"
        );
    }
}

#[test]
fn pre_sign_rebuild_counter_lives_only_in_host_runtime() {
    let host_source =
        fs::read_to_string(workspace_root().join("crates/host/cli/src/host/tasks/execution.rs"))
            .unwrap();
    assert!(host_source.contains("pub(super) const MAX_PRE_SIGN_REBUILDS: u8 = 2;"));
    assert!(host_source.contains("fn has_pre_sign_rebuild_budget(&self) -> bool"));
    assert!(host_source.contains("fn take_pre_sign_rebuild_sequence(&mut self)"));
    assert_eq!(host_source.matches("self.pre_sign_rebuilds += 1").count(), 1);
    let component_source = fs::read_to_string(
        workspace_root().join("crates/components/write-transaction/src/position_task.rs"),
    )
    .unwrap();
    assert!(!component_source.contains("pre_sign_rebuilds"));
    assert!(!component_source.contains("MAX_PRE_SIGN_REBUILDS"));
}

#[test]
fn preflight_rejection_is_rejected_with_one_send_and_zero_status_queries() {
    let mut fixture = build_fixture("track-reject");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_send_preflight_reject(&rpc);
    let transport = rpc.tx_transport();
    let outcome = execution::broadcast(
        &mut fixture.state,
        &fixture.store,
        SubmitTransactionTask::descriptor(),
        &fixture.signed,
        &transport,
        Some(ENDPOINT),
    )
    .unwrap();
    assert!(matches!(outcome, SendOutcome::Rejected { .. }));
    rpc.assert_methods(&["sendTransaction"]);
    assert_sent_bytes_identical(&rpc, 1, &fixture.signed);
    signer_unchanged(&fixture);
    assert!(matches!(
        stored_record(&fixture).state(),
        PreviewState::Failed { .. }
    ));
}

#[test]
fn wrong_returned_signature_is_contradictory_and_never_resends() {
    let mut fixture = build_fixture("track-wrong-sig");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_send_wrong_signature(&rpc);
    push_status(&rpc, status_not_found());
    let transport = rpc.tx_transport();
    let broadcast = execution::broadcast(
        &mut fixture.state,
        &fixture.store,
        SubmitTransactionTask::descriptor(),
        &fixture.signed,
        &transport,
        Some(ENDPOINT),
    );
    assert_eq!(
        broadcast.unwrap_err(),
        uniclaviger_data::position::PositionError::Write {
            code: uniclaviger_data::write::WriteErrorCode::SubmitUnknown
        }
    );
    let status = execution::position_delivery(
        &mut fixture.state,
        &fixture.store,
        CheckPositionSignatureStatusTask::descriptor(),
        &fixture.signed.signature(),
        &transport,
        Some(ENDPOINT),
    )
    .unwrap();
    assert_eq!(status, PositionStatus::Unknown);
    rpc.assert_methods(&["sendTransaction", "getSignatureStatuses"]);
    assert_sent_bytes_identical(&rpc, 1, &fixture.signed);
    signer_unchanged(&fixture);
    let stored = stored_record(&fixture);
    assert!(matches!(
        stored.state(),
        PreviewState::Unknown { signature: Some(sig), .. } if *sig == fixture.signed.signature()
    ));
}

#[test]
fn status_timeout_is_unknown_with_signature_and_zero_resend() {
    let mut fixture = build_fixture("track-status-timeout");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_send_echo(&rpc);
    rpc.push_transport_error("getSignatureStatuses", ScriptResponse::TransportTimeout);
    let (broadcast, status) = run_tracking(&mut fixture, &rpc);
    assert!(matches!(broadcast, Ok(SendOutcome::Accepted { .. })));
    assert_eq!(status.unwrap(), PositionStatus::Unknown);
    rpc.assert_methods(&["sendTransaction", "getSignatureStatuses"]);
    assert_sent_bytes_identical(&rpc, 1, &fixture.signed);
    signer_unchanged(&fixture);
    let stored = stored_record(&fixture);
    assert!(matches!(
        stored.state(),
        PreviewState::Unknown { signature: Some(sig), .. } if *sig == fixture.signed.signature()
    ));
}

#[test]
fn chain_error_is_failed_with_one_send_and_no_resend() {
    let mut fixture = build_fixture("track-chain-error");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_send_echo(&rpc);
    push_status(&rpc, status_failed());
    let (broadcast, status) = run_tracking(&mut fixture, &rpc);
    assert!(matches!(broadcast, Ok(SendOutcome::Accepted { .. })));
    assert_eq!(status.unwrap(), PositionStatus::Failed);
    rpc.assert_methods(&["sendTransaction", "getSignatureStatuses"]);
    assert_sent_bytes_identical(&rpc, 1, &fixture.signed);
    signer_unchanged(&fixture);
    let stored = stored_record(&fixture);
    assert!(matches!(
        stored.state(),
        PreviewState::Failed { signature: Some(sig), .. } if *sig == fixture.signed.signature()
    ));
}

#[test]
fn processed_is_queried_without_resend_and_never_confirms() {
    let mut fixture = build_fixture("track-processed");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_send_echo(&rpc);
    for _ in 0..execution::MAX_STATUS_ATTEMPTS {
        push_status(&rpc, status_processed());
    }
    let (broadcast, status) = run_tracking(&mut fixture, &rpc);
    assert!(matches!(broadcast, Ok(SendOutcome::Accepted { .. })));
    assert_eq!(status.unwrap(), PositionStatus::Unknown);
    rpc.assert_methods(&[
        "sendTransaction",
        "getSignatureStatuses",
        "getSignatureStatuses",
        "getSignatureStatuses",
    ]);
    assert_sent_bytes_identical(&rpc, 1, &fixture.signed);
    signer_unchanged(&fixture);
}

#[test]
fn processed_then_finalized_confirms_without_resend() {
    let mut fixture = build_fixture("track-processed-final");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_send_echo(&rpc);
    push_status(&rpc, status_processed());
    push_status(&rpc, status_finalized());
    let (broadcast, status) = run_tracking(&mut fixture, &rpc);
    assert!(matches!(broadcast, Ok(SendOutcome::Accepted { .. })));
    assert_eq!(status.unwrap(), PositionStatus::Confirmed);
    rpc.assert_methods(&[
        "sendTransaction",
        "getSignatureStatuses",
        "getSignatureStatuses",
    ]);
    assert_sent_bytes_identical(&rpc, 1, &fixture.signed);
    signer_unchanged(&fixture);
    let stored = stored_record(&fixture);
    assert!(matches!(
        stored.state(),
        PreviewState::Confirmed { signature: sig, .. } if *sig == fixture.signed.signature()
    ));
}

// ------------------------------ positive tracking paths ---------------------

#[test]
fn confirmed_and_finalized_are_the_only_success_and_duplicate_does_not_resend() {
    for status_entry in [status_confirmed(), status_finalized()] {
        let mut fixture = build_fixture("track-success");
        let rpc = ScriptedRpc::empty(ENDPOINT);
        push_send_echo(&rpc);
        push_status(&rpc, status_entry);
        let (broadcast, status) = run_tracking(&mut fixture, &rpc);
        assert!(matches!(broadcast, Ok(SendOutcome::Accepted { .. })));
        assert_eq!(status.unwrap(), PositionStatus::Confirmed);
        rpc.assert_methods(&["sendTransaction", "getSignatureStatuses"]);
        assert_sent_bytes_identical(&rpc, 1, &fixture.signed);
        signer_unchanged(&fixture);
        // Repeated status on a terminal handle performs no new RPC or effects.
        let transport = rpc.tx_transport();
        let replay = execution::position_delivery(
            &mut fixture.state,
            &fixture.store,
            CheckPositionSignatureStatusTask::descriptor(),
            &fixture.signed.signature(),
            &transport,
            Some(ENDPOINT),
        )
        .unwrap();
        assert_eq!(replay, PositionStatus::Confirmed);
        assert_eq!(rpc.sent_transaction_bytes().len(), 1);
    }

    let mut duplicate = build_fixture("track-duplicate");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_send_duplicate(&rpc);
    push_status(&rpc, status_confirmed());
    let (broadcast, status) = run_tracking(&mut duplicate, &rpc);
    assert!(matches!(
        broadcast,
        Ok(SendOutcome::DuplicateAccepted { signature }) if signature == duplicate.signed.signature()
    ));
    assert_eq!(status.unwrap(), PositionStatus::Confirmed);
    rpc.assert_methods(&["sendTransaction", "getSignatureStatuses"]);
    assert_sent_bytes_identical(&rpc, 1, &duplicate.signed);
    signer_unchanged(&duplicate);
}

#[test]
fn timeout_then_status_resend_budget_is_exactly_zero_one_and_two_same_byte_resends() {
    // Zero resends: timeout send followed by confirmed status.
    let mut fixture = build_fixture("track-timeout-zero");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_send_timeout(&rpc);
    push_status(&rpc, status_confirmed());
    let (broadcast, status) = run_tracking(&mut fixture, &rpc);
    assert_eq!(
        broadcast.unwrap_err(),
        uniclaviger_data::position::PositionError::Write {
            code: uniclaviger_data::write::WriteErrorCode::SubmitUnknown
        }
    );
    assert_eq!(status.unwrap(), PositionStatus::Confirmed);
    rpc.assert_methods(&["sendTransaction", "getSignatureStatuses"]);
    assert_sent_bytes_identical(&rpc, 1, &fixture.signed);
    signer_unchanged(&fixture);

    // One resend: not found once then confirmed.
    let mut fixture = build_fixture("track-resend-one");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_send_echo(&rpc);
    push_send_echo(&rpc);
    push_status(&rpc, status_not_found());
    push_status(&rpc, status_confirmed());
    let (broadcast, status) = run_tracking(&mut fixture, &rpc);
    assert!(matches!(broadcast, Ok(SendOutcome::Accepted { .. })));
    assert_eq!(status.unwrap(), PositionStatus::Confirmed);
    rpc.assert_methods(&[
        "sendTransaction",
        "getSignatureStatuses",
        "sendTransaction",
        "getSignatureStatuses",
    ]);
    assert_sent_bytes_identical(&rpc, 2, &fixture.signed);
    signer_unchanged(&fixture);

    // Two resends: not found twice then confirmed.
    let mut fixture = build_fixture("track-resend-two");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_send_echo(&rpc);
    push_send_echo(&rpc);
    push_send_echo(&rpc);
    push_status(&rpc, status_not_found());
    push_status(&rpc, status_not_found());
    push_status(&rpc, status_confirmed());
    let (broadcast, status) = run_tracking(&mut fixture, &rpc);
    assert!(matches!(broadcast, Ok(SendOutcome::Accepted { .. })));
    assert_eq!(status.unwrap(), PositionStatus::Confirmed);
    rpc.assert_methods(&[
        "sendTransaction",
        "getSignatureStatuses",
        "sendTransaction",
        "getSignatureStatuses",
        "sendTransaction",
        "getSignatureStatuses",
    ]);
    assert_sent_bytes_identical(&rpc, 3, &fixture.signed);
    signer_unchanged(&fixture);

    // Exhausted: not found three times -> unknown after exactly two resends.
    let mut fixture = build_fixture("track-resend-exhausted");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    for _ in 0..3 {
        push_send_echo(&rpc);
    }
    for _ in 0..3 {
        push_status(&rpc, status_not_found());
    }
    let (broadcast, status) = run_tracking(&mut fixture, &rpc);
    assert!(matches!(broadcast, Ok(SendOutcome::Accepted { .. })));
    assert_eq!(status.unwrap(), PositionStatus::Unknown);
    rpc.assert_methods(&[
        "sendTransaction",
        "getSignatureStatuses",
        "sendTransaction",
        "getSignatureStatuses",
        "sendTransaction",
        "getSignatureStatuses",
    ]);
    assert_sent_bytes_identical(&rpc, 3, &fixture.signed);
    signer_unchanged(&fixture);
    let stored = stored_record(&fixture);
    assert!(matches!(
        stored.state(),
        PreviewState::Unknown { signature: Some(sig), .. } if *sig == fixture.signed.signature()
    ));
}

#[test]
fn position_delivery_rejects_different_bytes_and_stops_after_two_sequences() {
    // A resend before the initial broadcast is refused locally with zero
    // transport requests and does not consume any budget.
    let mut early = build_fixture("track-resend-early");
    let early_rpc = ScriptedRpc::empty(ENDPOINT);
    let early_transport = early_rpc.tx_transport();
    assert_eq!(
        early
            .state
            .resend_authorized(
                SubmitTransactionTask::descriptor(),
                &early.signed,
                &early_transport,
                Some(ENDPOINT),
            )
            .unwrap_err(),
        uniclaviger_data::position::PositionError::Write {
            code: uniclaviger_data::write::WriteErrorCode::ContractViolation
        }
    );
    assert!(early_rpc.sent_transaction_bytes().is_empty());
    assert_eq!(early_rpc.methods().len(), 0);

    let mut fixture = build_fixture("track-resend-port");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_send_echo(&rpc);
    let transport = rpc.tx_transport();
    let broadcast = execution::broadcast(
        &mut fixture.state,
        &fixture.store,
        SubmitTransactionTask::descriptor(),
        &fixture.signed,
        &transport,
        Some(ENDPOINT),
    );
    assert!(matches!(broadcast, Ok(SendOutcome::Accepted { .. })));

    let other = SignedTransaction::new(
        vec![9u8; fixture.signed.bytes().len()],
        SignatureBytes::from_bytes([0x33; 64]),
        uniclaviger_data::write::MessageDigest::from_bytes([0x44; 32]),
    )
    .unwrap();
    assert_eq!(
        fixture
            .state
            .resend_authorized(
                SubmitTransactionTask::descriptor(),
                &other,
                &transport,
                Some(ENDPOINT),
            )
            .unwrap_err(),
        uniclaviger_data::position::PositionError::Write {
            code: uniclaviger_data::write::WriteErrorCode::ContractViolation
        }
    );
    assert_eq!(rpc.sent_transaction_bytes().len(), 1);

    for sequence in 0..2 {
        rpc.push_response(
            "sendTransaction",
            ScriptResponse::EchoSubmittedSignature { status: 200 },
        );
        let outcome = fixture
            .state
            .resend_authorized(
                SubmitTransactionTask::descriptor(),
                &fixture.signed,
                &transport,
                Some(ENDPOINT),
            )
            .unwrap();
        assert!(
            matches!(outcome, SendOutcome::Accepted { .. }),
            "sequence {sequence}"
        );
    }
    assert_eq!(rpc.sent_transaction_bytes().len(), 3);
    assert_eq!(
        fixture
            .state
            .resend_authorized(
                SubmitTransactionTask::descriptor(),
                &fixture.signed,
                &transport,
                Some(ENDPOINT),
            )
            .unwrap_err(),
        uniclaviger_data::position::PositionError::Write {
            code: uniclaviger_data::write::WriteErrorCode::SubmitUnknown
        }
    );
    assert_sent_bytes_identical(&rpc, 3, &fixture.signed);
    signer_unchanged(&fixture);
}

#[test]
fn position_delivery_resend_timeout_consumes_one_sequence_attempt() {
    let mut fixture = build_fixture("track-resend-timeout");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_send_echo(&rpc);
    push_status(&rpc, status_not_found());
    push_send_timeout(&rpc);
    push_status(&rpc, status_not_found());
    push_send_echo(&rpc);
    push_status(&rpc, status_not_found());
    let (broadcast, status) = run_tracking(&mut fixture, &rpc);
    assert!(matches!(broadcast, Ok(SendOutcome::Accepted { .. })));
    assert_eq!(status.unwrap(), PositionStatus::Unknown);
    rpc.assert_methods(&[
        "sendTransaction",
        "getSignatureStatuses",
        "sendTransaction",
        "getSignatureStatuses",
        "sendTransaction",
        "getSignatureStatuses",
    ]);
    assert_sent_bytes_identical(&rpc, 3, &fixture.signed);
    signer_unchanged(&fixture);
    let stored = stored_record(&fixture);
    assert!(matches!(
        stored.state(),
        PreviewState::Unknown { signature: Some(sig), .. } if *sig == fixture.signed.signature()
    ));
}

#[test]
fn position_delivery_pre_sign_rebuild_budget_is_bounded_and_shrinkable() {
    let mut state = execution::PositionExecutionState::new();
    for sequence in 0..execution::MAX_PRE_SIGN_REBUILDS {
        assert!(
            state.pre_sign_rebuild_authorized().is_ok(),
            "rebuild {sequence}"
        );
    }
    assert_eq!(
        state.pre_sign_rebuild_authorized().unwrap_err(),
        uniclaviger_data::position::PositionError::Write {
            code: uniclaviger_data::write::WriteErrorCode::BoundsExceeded
        }
    );

    // The runtime limit may shrink below the original two-rebuild cap.
    let mut shrunk = execution::PositionExecutionState::new().with_pre_sign_rebuild_limit(1);
    assert!(shrunk.pre_sign_rebuild_authorized().is_ok());
    assert_eq!(
        shrunk.pre_sign_rebuild_authorized().unwrap_err(),
        uniclaviger_data::position::PositionError::Write {
            code: uniclaviger_data::write::WriteErrorCode::BoundsExceeded
        }
    );

    // A configured limit above the original cap is clamped to the runtime cap.
    let mut clamped = execution::PositionExecutionState::new().with_pre_sign_rebuild_limit(9);
    for _ in 0..execution::MAX_PRE_SIGN_REBUILDS {
        assert!(clamped.pre_sign_rebuild_authorized().is_ok());
    }
    assert!(clamped.pre_sign_rebuild_authorized().is_err());
}

#[test]
fn unknown_signature_status_is_unknown_without_resend() {
    let mut fixture = build_fixture("track-status-unknown");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_send_echo(&rpc);
    push_status(
        &rpc,
        json!({
            "slot": FIXED_SLOT,
            "confirmations": null,
            "err": null,
            "confirmationStatus": "mystery"
        }),
    );
    let (broadcast, status) = run_tracking(&mut fixture, &rpc);
    assert!(matches!(broadcast, Ok(SendOutcome::Accepted { .. })));
    assert_eq!(status.unwrap(), PositionStatus::Unknown);
    rpc.assert_methods(&["sendTransaction", "getSignatureStatuses"]);
    assert_sent_bytes_identical(&rpc, 1, &fixture.signed);
    signer_unchanged(&fixture);
}

#[test]
fn send_timeout_maps_to_submit_unknown_without_extra_send() {
    let mut fixture = build_fixture("track-timeout-map");
    let rpc = ScriptedRpc::empty(ENDPOINT);
    push_send_timeout(&rpc);
    let transport = rpc.tx_transport();
    let error = execution::broadcast(
        &mut fixture.state,
        &fixture.store,
        SubmitTransactionTask::descriptor(),
        &fixture.signed,
        &transport,
        Some(ENDPOINT),
    )
    .unwrap_err();
    assert_eq!(
        error,
        uniclaviger_data::position::PositionError::Write {
            code: uniclaviger_data::write::WriteErrorCode::SubmitUnknown
        }
    );
    assert_eq!(
        TxSubmitError::Timeout.write_error_code(),
        uniclaviger_data::write::WriteErrorCode::SubmitUnknown
    );
    rpc.assert_methods(&["sendTransaction"]);
    assert_sent_bytes_identical(&rpc, 1, &fixture.signed);
    signer_unchanged(&fixture);
    let _ = (&fixture.root, &fixture.store);
}
