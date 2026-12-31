//! Deterministic Signer Host unlock-cache lifecycle tests with injected time.

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;

use support::{DynamicEvmKey, DynamicKey, TempDir, config, config_with_evm, write_key_file};
use uniclaviger_data::shapes::{Network, RequestId};
use uniclaviger_data::signer::{
    EvmAddress, EvmPublicKey, SignMessageRequest, SignMessageRequestV2, SignatureScheme,
    SignerCapability, SignerChain, SignerGetIdentityRequestV2, SignerIdentity, SignerKeySlot,
    SignerProtocolError, SignerProvider, SignerResponse, SignerResponseV2, SignerSignature,
    SignerSlotIdentity, SignerSlotPublicIdentity, SignerState,
};
use uniclaviger_data::write::{MessageDigest, WriteErrorCode};
use uniclaviger_host_signer::{
    GetIdentityV1Input, GetIdentityV1Outcome, GetIdentityV1Task, GetIdentityV2Input,
    GetIdentityV2Outcome, GetIdentityV2Task, LockInput, LockOutcome, LockReason, LockTarget,
    LockTask, SignChannel, SignMessageV1Input, SignMessageV1Outcome, SignMessageV1Task,
    SignMessageV2Input, SignMessageV2Outcome, SignMessageV2Task, SignerEngine, SignerHostConfig,
    StatusInput, StatusOutcome, StatusTarget, StatusTask, UnlockInput, UnlockOutcome, UnlockTask,
    allocate_event_flow, get_identity_v1_flow, get_identity_v2_flow, lock_flow, retire_event_flow,
    serve_flow, sign_event_flow, sign_message_v1_flow, sign_message_v2_flow, signer_unlock_flow,
    status_flow, unlock_flow,
};
use uniclaviger_kernel::validate_machine;
use uniclaviger_openssl_signer::{PassphraseBytes, verify_evm_digest, verify_message};

fn request(message: &[u8]) -> SignMessageRequest {
    let digest = {
        use sha2::{Digest, Sha256};
        let result = Sha256::digest(message);
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(&result);
        bytes
    };
    SignMessageRequest::new(
        RequestId("req-1".to_string()),
        message.to_vec(),
        MessageDigest::from_bytes(digest),
        Network::MainnetBeta,
        "deposit-collateral",
    )
    .unwrap()
}

fn pass(value: &[u8]) -> PassphraseBytes {
    PassphraseBytes::from_bytes(value).unwrap()
}

fn v1_identity(engine: &SignerEngine) -> Result<SignerIdentity, WriteErrorCode> {
    match GetIdentityV1Task::new().get_identity(
        engine,
        GetIdentityV1Input {
            channel: SignChannel::SignSocket,
            frame_version: 1,
        },
    ) {
        GetIdentityV1Outcome::Identity(identity) => Ok(identity),
        GetIdentityV1Outcome::Rejected(code) => Err(code),
    }
}

fn slot_identity(
    engine: &SignerEngine,
    slot: SignerKeySlot,
) -> Result<SignerSlotIdentity, SignerProtocolError> {
    let request =
        SignerGetIdentityRequestV2::new(2, slot, slot.capability()).expect("valid slot request");
    match GetIdentityV2Task::new().get_identity(
        engine,
        GetIdentityV2Input {
            channel: SignChannel::SignSocket,
            frame_version: 2,
            request,
        },
    ) {
        GetIdentityV2Outcome::Identity(identity) => Ok(identity),
        GetIdentityV2Outcome::Rejected(error) => Err(error),
    }
}

fn v1_sign(
    engine: &mut SignerEngine,
    request: &SignMessageRequest,
    now_ms: u64,
) -> SignerResponse {
    match SignMessageV1Task::new().sign(
        engine,
        SignMessageV1Input {
            channel: SignChannel::SignSocket,
            frame_version: 1,
            request: request.clone(),
            now_ms,
        },
    ) {
        SignMessageV1Outcome::Signed(signed) => SignerResponse::Signed(signed),
        SignMessageV1Outcome::Rejected(code) => SignerResponse::Error(code),
    }
}

fn v2_sign(
    engine: &mut SignerEngine,
    request: &SignMessageRequestV2,
    now_ms: u64,
) -> SignerResponseV2 {
    match SignMessageV2Task::new().sign(
        engine,
        SignMessageV2Input {
            channel: SignChannel::SignSocket,
            frame_version: 2,
            request: request.clone(),
            now_ms,
        },
    ) {
        SignMessageV2Outcome::Signed(signed) => SignerResponseV2::Signed(signed),
        SignMessageV2Outcome::Rejected(error) => SignerResponseV2::Error(error),
    }
}

fn legacy_status(engine: &SignerEngine) -> StatusOutcome {
    StatusTask::new().status(
        engine,
        StatusInput {
            target: StatusTarget::Legacy,
        },
    )
}

fn slot_status(engine: &SignerEngine, slot: SignerKeySlot) -> StatusOutcome {
    StatusTask::new().status(
        engine,
        StatusInput {
            target: StatusTarget::Slot(slot),
        },
    )
}

fn status_locked(engine: &SignerEngine) -> bool {
    match legacy_status(engine) {
        StatusOutcome::Status(identity) => identity.unlock_state() == SignerState::Locked,
        other => panic!("unexpected legacy status outcome {other:?}"),
    }
}

fn unlock_legacy(
    engine: &mut SignerEngine,
    passphrase: PassphraseBytes,
    now_ms: u64,
) -> uniclaviger_openssl_signer::ControlResponse {
    match UnlockTask::new().unlock(
        engine,
        UnlockInput {
            slot: SignerKeySlot::SolanaEd25519,
            passphrase,
            now_ms,
        },
    ) {
        UnlockOutcome::Unlocked(_) => uniclaviger_openssl_signer::ControlResponse::Unlocked,
        UnlockOutcome::Rejected(code) => {
            uniclaviger_openssl_signer::ControlResponse::Error(code)
        }
        UnlockOutcome::Unavailable => panic!("legacy Solana slot is always available"),
    }
}

fn unlock_for_slot(
    engine: &mut SignerEngine,
    slot: SignerKeySlot,
    passphrase: PassphraseBytes,
    now_ms: u64,
) -> Result<uniclaviger_openssl_signer::ControlResponse, SignerProtocolError> {
    match UnlockTask::new().unlock(
        engine,
        UnlockInput {
            slot,
            passphrase,
            now_ms,
        },
    ) {
        UnlockOutcome::Unlocked(_) => {
            Ok(uniclaviger_openssl_signer::ControlResponse::Unlocked)
        }
        UnlockOutcome::Rejected(code) => {
            Ok(uniclaviger_openssl_signer::ControlResponse::Error(code))
        }
        UnlockOutcome::Unavailable => Err(SignerProtocolError::UnsupportedCapability),
    }
}

fn lock_legacy(
    engine: &mut SignerEngine,
    now_ms: u64,
    reason: LockReason,
) -> uniclaviger_openssl_signer::ControlResponse {
    lock_for_slot(engine, SignerKeySlot::SolanaEd25519, now_ms, reason)
        .expect("legacy Solana slot is always available")
}

fn lock_for_slot(
    engine: &mut SignerEngine,
    slot: SignerKeySlot,
    now_ms: u64,
    reason: LockReason,
) -> Result<uniclaviger_openssl_signer::ControlResponse, SignerProtocolError> {
    match LockTask::new().lock(
        engine,
        LockInput {
            target: LockTarget::Slot(slot),
            now_ms,
            reason,
        },
    ) {
        LockOutcome::Locked(_) => Ok(uniclaviger_openssl_signer::ControlResponse::Locked),
        LockOutcome::AllLocked => Ok(uniclaviger_openssl_signer::ControlResponse::Locked),
        LockOutcome::Unavailable => Err(SignerProtocolError::UnsupportedCapability),
    }
}

#[test]
fn unlock_machine_declares_every_cell() {
    assert_eq!(validate_machine(&signer_unlock_flow::SPEC), Ok(()));
    for state in signer_unlock_flow::State::ALL {
        for event in signer_unlock_flow::Event::ALL {
            assert!(
                state.step(*event).is_some(),
                "missing cell ({state:?}, {event:?})"
            );
        }
    }
    assert_eq!(
        signer_unlock_flow::State::Locked.step(signer_unlock_flow::Event::SignMessage),
        Some(signer_unlock_flow::State::Locked)
    );
    assert_eq!(
        signer_unlock_flow::State::Unlocked.step(signer_unlock_flow::Event::SignMessage),
        Some(signer_unlock_flow::State::Unlocked)
    );
    for event in [
        signer_unlock_flow::Event::Lock,
        signer_unlock_flow::Event::IdleTimeout,
        signer_unlock_flow::Event::ProcessEnd,
        signer_unlock_flow::Event::KeyFileChanged,
    ] {
        assert_eq!(
            signer_unlock_flow::State::Unlocked.step(event),
            Some(signer_unlock_flow::State::Locked)
        );
    }
    assert_eq!(validate_machine(&serve_flow::SPEC), Ok(()));
    assert!(serve_flow::SPEC.open.is_empty());
    assert_eq!(
        serve_flow::State::Serving.step(serve_flow::Event::Shutdown),
        Some(serve_flow::State::ReleasingStopped)
    );
    assert_eq!(
        serve_flow::State::ReleasingStopped.step(serve_flow::Event::ResourceReleased),
        Some(serve_flow::State::ReleasingStopped)
    );
    assert_eq!(
        serve_flow::State::ReleasingStopped.step(serve_flow::Event::ReleasedAll),
        Some(serve_flow::State::Stopped)
    );
    assert_eq!(
        serve_flow::State::BindingControlSocket.step(serve_flow::Event::ControlFailed),
        Some(serve_flow::State::ReleasingFailed)
    );
    assert_eq!(
        serve_flow::State::ReleasingFailed.step(serve_flow::Event::ReleasedAll),
        Some(serve_flow::State::Failed)
    );
    assert_eq!(validate_machine(&unlock_flow::SPEC), Ok(()));
    assert!(unlock_flow::SPEC.open.is_empty());
    assert_eq!(
        unlock_flow::State::Requested.step(unlock_flow::Event::Start),
        Some(unlock_flow::State::VerifyingKey)
    );
    assert_eq!(
        unlock_flow::State::Requested.step(unlock_flow::Event::CooldownEffective),
        Some(unlock_flow::State::Rejected)
    );
    assert_eq!(
        unlock_flow::State::Requested.step(unlock_flow::Event::SlotUnavailable),
        Some(unlock_flow::State::Unavailable)
    );
    assert_eq!(
        unlock_flow::State::Requested.step(unlock_flow::Event::KeyVerified),
        None
    );
    assert_eq!(
        unlock_flow::State::VerifyingKey.step(unlock_flow::Event::KeyVerified),
        Some(unlock_flow::State::Installing)
    );
    assert_eq!(
        unlock_flow::State::VerifyingKey.step(unlock_flow::Event::KeyRejected),
        Some(unlock_flow::State::Rejected)
    );
    assert_eq!(
        unlock_flow::State::Installing.step(unlock_flow::Event::Installed),
        Some(unlock_flow::State::Unlocked)
    );
    assert_eq!(
        unlock_flow::State::Unlocked.step(unlock_flow::Event::Installed),
        None
    );
    assert_eq!(validate_machine(&lock_flow::SPEC), Ok(()));
    assert!(lock_flow::SPEC.open.is_empty());
    assert_eq!(
        lock_flow::State::Requested.step(lock_flow::Event::Start),
        Some(lock_flow::State::Clearing)
    );
    assert_eq!(
        lock_flow::State::Requested.step(lock_flow::Event::SlotUnavailable),
        Some(lock_flow::State::Unavailable)
    );
    assert_eq!(
        lock_flow::State::Requested.step(lock_flow::Event::KeysDestroyed),
        None
    );
    assert_eq!(
        lock_flow::State::Clearing.step(lock_flow::Event::KeysDestroyed),
        Some(lock_flow::State::Updating)
    );
    assert_eq!(
        lock_flow::State::Clearing.step(lock_flow::Event::Start),
        None
    );
    assert_eq!(
        lock_flow::State::Updating.step(lock_flow::Event::StatesUpdated),
        Some(lock_flow::State::Locked)
    );
    assert_eq!(
        lock_flow::State::Locked.step(lock_flow::Event::StatesUpdated),
        None
    );
    assert_eq!(validate_machine(&status_flow::SPEC), Ok(()));
    assert!(status_flow::SPEC.open.is_empty());
    assert_eq!(
        status_flow::State::Requested.step(status_flow::Event::Start),
        Some(status_flow::State::Resolving)
    );
    assert_eq!(
        status_flow::State::Requested.step(status_flow::Event::ProviderUnsupported),
        Some(status_flow::State::Rejected)
    );
    assert_eq!(
        status_flow::State::Requested.step(status_flow::Event::Resolved),
        None
    );
    assert_eq!(
        status_flow::State::Resolving.step(status_flow::Event::Resolved),
        Some(status_flow::State::Status)
    );
    assert_eq!(
        status_flow::State::Resolving.step(status_flow::Event::SlotUnavailable),
        Some(status_flow::State::Unavailable)
    );
    assert_eq!(
        status_flow::State::Resolving.step(status_flow::Event::Start),
        None
    );
    assert_eq!(
        status_flow::State::Status.step(status_flow::Event::Resolved),
        None
    );
    for (name, spec) in [
        ("get_identity_v1_flow", &get_identity_v1_flow::SPEC),
        ("get_identity_v2_flow", &get_identity_v2_flow::SPEC),
        ("sign_message_v1_flow", &sign_message_v1_flow::SPEC),
        ("sign_message_v2_flow", &sign_message_v2_flow::SPEC),
        ("allocate_event_flow", &allocate_event_flow::SPEC),
        ("sign_event_flow", &sign_event_flow::SPEC),
        ("retire_event_flow", &retire_event_flow::SPEC),
    ] {
        assert_eq!(validate_machine(spec), Ok(()), "{name} invalid");
        assert!(spec.open.is_empty(), "{name} uses open states");
    }
    assert_eq!(
        allocate_event_flow::State::Requested.step(allocate_event_flow::Event::Start),
        Some(allocate_event_flow::State::Validating)
    );
    assert_eq!(
        allocate_event_flow::State::Requested
            .step(allocate_event_flow::Event::InvalidChannel),
        Some(allocate_event_flow::State::Rejected)
    );
    assert_eq!(
        allocate_event_flow::State::Requested
            .step(allocate_event_flow::Event::InvalidVersion),
        Some(allocate_event_flow::State::Rejected)
    );
    assert_eq!(
        allocate_event_flow::State::Requested
            .step(allocate_event_flow::Event::InvalidPurpose),
        Some(allocate_event_flow::State::Rejected)
    );
    assert_eq!(
        allocate_event_flow::State::Requested
            .step(allocate_event_flow::Event::SlotUnavailable),
        Some(allocate_event_flow::State::Rejected)
    );
    assert_eq!(
        allocate_event_flow::State::Validating
            .step(allocate_event_flow::Event::Validated),
        Some(allocate_event_flow::State::Allocating)
    );
    assert_eq!(
        allocate_event_flow::State::Allocating
            .step(allocate_event_flow::Event::KeyGenerated),
        Some(allocate_event_flow::State::IssuingHandle)
    );
    assert_eq!(
        allocate_event_flow::State::IssuingHandle
            .step(allocate_event_flow::Event::HandleIssued),
        Some(allocate_event_flow::State::Registering)
    );
    assert_eq!(
        allocate_event_flow::State::Registering
            .step(allocate_event_flow::Event::Registered),
        Some(allocate_event_flow::State::Allocated)
    );
    assert_eq!(
        allocate_event_flow::State::Registering.step(allocate_event_flow::Event::Start),
        None
    );
    assert_eq!(
        sign_event_flow::State::Requested.step(sign_event_flow::Event::Start),
        Some(sign_event_flow::State::Validating)
    );
    assert_eq!(
        sign_event_flow::State::Requested
            .step(sign_event_flow::Event::InvalidChannel),
        Some(sign_event_flow::State::Rejected)
    );
    assert_eq!(
        sign_event_flow::State::Requested
            .step(sign_event_flow::Event::InvalidVersion),
        Some(sign_event_flow::State::Rejected)
    );
    assert_eq!(
        sign_event_flow::State::Validating
            .step(sign_event_flow::Event::Validated),
        Some(sign_event_flow::State::Authorizing)
    );
    assert_eq!(
        sign_event_flow::State::Validating
            .step(sign_event_flow::Event::Rejected),
        Some(sign_event_flow::State::Rejected)
    );
    assert_eq!(
        sign_event_flow::State::Authorizing
            .step(sign_event_flow::Event::Authorized),
        Some(sign_event_flow::State::Signing)
    );
    assert_eq!(
        sign_event_flow::State::Signing.step(sign_event_flow::Event::Signed),
        Some(sign_event_flow::State::Signed)
    );
    assert_eq!(
        sign_event_flow::State::Signing
            .step(sign_event_flow::Event::Authorized),
        None
    );
    assert_eq!(
        sign_event_flow::State::Requested.step(sign_event_flow::Event::Validated),
        None
    );
    assert_eq!(
        retire_event_flow::State::Requested.step(retire_event_flow::Event::Start),
        Some(retire_event_flow::State::Validating)
    );
    assert_eq!(
        retire_event_flow::State::Requested.step(retire_event_flow::Event::Expire),
        Some(retire_event_flow::State::Expiring)
    );
    assert_eq!(
        retire_event_flow::State::Requested.step(retire_event_flow::Event::ServiceEnd),
        Some(retire_event_flow::State::Sweeping)
    );
    assert_eq!(
        retire_event_flow::State::Validating
            .step(retire_event_flow::Event::Validated),
        Some(retire_event_flow::State::Retiring)
    );
    assert_eq!(
        retire_event_flow::State::Validating
            .step(retire_event_flow::Event::AlreadyRetired),
        Some(retire_event_flow::State::Retired)
    );
    assert_eq!(
        retire_event_flow::State::Retiring.step(retire_event_flow::Event::Retired),
        Some(retire_event_flow::State::Retired)
    );
    assert_eq!(
        retire_event_flow::State::Expiring.step(retire_event_flow::Event::Cleaned),
        Some(retire_event_flow::State::Expired)
    );
    assert_eq!(
        retire_event_flow::State::Sweeping.step(retire_event_flow::Event::Cleaned),
        Some(retire_event_flow::State::ServiceEnded)
    );
    assert_eq!(
        retire_event_flow::State::Requested
            .step(retire_event_flow::Event::Validated),
        None
    );
    assert_eq!(
        retire_event_flow::State::Retired.step(retire_event_flow::Event::Start),
        None
    );
    assert_eq!(
        get_identity_v1_flow::State::Requested.step(get_identity_v1_flow::Event::Start),
        Some(get_identity_v1_flow::State::Resolving)
    );
    assert_eq!(
        get_identity_v1_flow::State::Requested
            .step(get_identity_v1_flow::Event::InvalidChannel),
        Some(get_identity_v1_flow::State::Rejected)
    );
    assert_eq!(
        get_identity_v1_flow::State::Resolving.step(get_identity_v1_flow::Event::Resolved),
        Some(get_identity_v1_flow::State::Identity)
    );
    assert_eq!(
        get_identity_v1_flow::State::Resolving.step(get_identity_v1_flow::Event::Start),
        None
    );
    assert_eq!(
        get_identity_v2_flow::State::Requested.step(get_identity_v2_flow::Event::Start),
        Some(get_identity_v2_flow::State::Resolving)
    );
    assert_eq!(
        get_identity_v2_flow::State::Requested
            .step(get_identity_v2_flow::Event::InvalidVersion),
        Some(get_identity_v2_flow::State::Rejected)
    );
    assert_eq!(
        get_identity_v2_flow::State::Requested
            .step(get_identity_v2_flow::Event::InvalidCapability),
        Some(get_identity_v2_flow::State::Rejected)
    );
    assert_eq!(
        get_identity_v2_flow::State::Resolving.step(get_identity_v2_flow::Event::Unavailable),
        Some(get_identity_v2_flow::State::Rejected)
    );
    assert_eq!(
        sign_message_v1_flow::State::Requested.step(sign_message_v1_flow::Event::Start),
        Some(sign_message_v1_flow::State::Validating)
    );
    assert_eq!(
        sign_message_v1_flow::State::Validating
            .step(sign_message_v1_flow::Event::Validated),
        Some(sign_message_v1_flow::State::Authorizing)
    );
    assert_eq!(
        sign_message_v1_flow::State::Authorizing
            .step(sign_message_v1_flow::Event::Authorized),
        Some(sign_message_v1_flow::State::Signing)
    );
    assert_eq!(
        sign_message_v1_flow::State::Signing.step(sign_message_v1_flow::Event::Signed),
        Some(sign_message_v1_flow::State::Signed)
    );
    assert_eq!(
        sign_message_v1_flow::State::Signing
            .step(sign_message_v1_flow::Event::Authorized),
        None
    );
    assert_eq!(
        sign_message_v2_flow::State::Requested.step(sign_message_v2_flow::Event::Start),
        Some(sign_message_v2_flow::State::Validating)
    );
    assert_eq!(
        sign_message_v2_flow::State::Validating
            .step(sign_message_v2_flow::Event::Rejected),
        Some(sign_message_v2_flow::State::Rejected)
    );
    assert_eq!(
        sign_message_v2_flow::State::Authorizing
            .step(sign_message_v2_flow::Event::Authorized),
        Some(sign_message_v2_flow::State::Signing)
    );
    assert_eq!(
        sign_message_v2_flow::State::Signing.step(sign_message_v2_flow::Event::Signed),
        Some(sign_message_v2_flow::State::Signed)
    );
    assert_eq!(
        sign_message_v2_flow::State::Signing.step(sign_message_v2_flow::Event::Start),
        None
    );
}

#[test]
fn unlock_sign_idle_timeout_and_explicit_lock() {
    let dir = TempDir::new("khe");
    let key = DynamicKey::generate();
    let key_path = dir.path().join("key.pem");
    let passphrase = b"deterministic passphrase";
    write_key_file(&key_path, &key.pem(passphrase), 0o600);
    let cfg = config(dir.path(), &key_path, key.public_key.clone(), 300);
    let mut engine = SignerEngine::new(cfg, 0).unwrap();

    assert!(status_locked(&engine));
    assert_eq!(engine.state(), signer_unlock_flow::State::Locked);
    let identity = v1_identity(&engine).unwrap();
    assert_eq!(identity.state(), SignerState::Locked);
    assert_eq!(identity.provider(), SignerProvider::OpenSsl);
    assert_eq!(identity.network_supported(), &[Network::MainnetBeta]);
    assert_eq!(identity.protocol_version(), 1);

    // Locked signer returns SignerLocked without signing.
    let signed = v1_sign(&mut engine, &request(b"message"), 0);
    assert_eq!(signed, SignerResponse::Error(WriteErrorCode::SignerLocked));

    // Wrong passphrase keeps the signer locked and counts the failure.
    assert_eq!(
        unlock_legacy(&mut engine, pass(b"wrong"), 10),
        uniclaviger_openssl_signer::ControlResponse::Error(WriteErrorCode::WrongPassphrase)
    );
    assert!(status_locked(&engine));
    assert_eq!(engine.failed_unlock_attempts(), 1);
    assert_eq!(engine.unlocked_at_ms(), None);

    // Correct unlock at t=10s; idle deadline starts at unlock.
    assert_eq!(
        unlock_legacy(&mut engine, pass(passphrase), 10_000),
        uniclaviger_openssl_signer::ControlResponse::Unlocked
    );
    assert_eq!(engine.state(), signer_unlock_flow::State::Unlocked);
    assert_eq!(engine.unlocked_at_ms(), Some(10_000));
    assert_eq!(engine.idle_deadline_ms(), Some(310_000));
    assert_eq!(v1_identity(&engine).unwrap().state(), SignerState::Unlocked);

    // Successful sign at t=100s resets the idle deadline.
    let signed = v1_sign(&mut engine, &request(b"message"), 100_000);
    let signature = match signed {
        SignerResponse::Signed(signed) => {
            assert_eq!(signed.request_id(), &RequestId("req-1".to_string()));
            assert_eq!(signed.signer_public_key(), &key.public_key);
            assert!(engine.audit_events().iter().any(|event| {
                event.event() == "sign_ok"
                    && event.detail().contains("request_id=req-1 ")
                    && event.detail().ends_with("result=signed")
            }));
            signed.signature()
        }
        other => panic!("unexpected response {other:?}"),
    };
    verify_message(&key.public_key, b"message", &signature).unwrap();
    assert_eq!(engine.last_successful_sign_ms(), Some(100_000));
    assert_eq!(engine.idle_deadline_ms(), Some(400_000));

    // Failed requests and identity reads do not extend the idle deadline.
    let bad_request = SignMessageRequest::new(
        RequestId("req-bad".to_string()),
        b"message".to_vec(),
        MessageDigest::from_bytes([0u8; 32]),
        Network::MainnetBeta,
        "context",
    )
    .unwrap();
    assert_eq!(
        v1_sign(&mut engine, &bad_request, 350_000),
        SignerResponse::Error(WriteErrorCode::ContractViolation)
    );
    assert!(engine.audit_events().iter().any(|event| {
        event.event() == "sign_failed"
            && event.detail().contains("request_id=req-bad ")
            && event.detail().ends_with("result=ContractViolation")
    }));
    assert_eq!(engine.idle_deadline_ms(), Some(400_000));
    let _ = v1_identity(&engine).unwrap();
    let status = legacy_status(&engine);
    assert!(matches!(status, StatusOutcome::Status(_)));
    assert_eq!(engine.idle_deadline_ms(), Some(400_000));
    assert!(!engine.tick(399_999));
    assert!(engine.tick(400_000));
    assert!(status_locked(&engine));
    assert_eq!(
        v1_sign(&mut engine, &request(b"message"), 400_001),
        SignerResponse::Error(WriteErrorCode::SignerLocked)
    );

    // Unlock without a successful sign times out from unlock time.
    assert_eq!(
        unlock_legacy(&mut engine, pass(passphrase), 500_000),
        uniclaviger_openssl_signer::ControlResponse::Unlocked
    );
    assert_eq!(engine.idle_deadline_ms(), Some(800_000));
    assert!(engine.tick(800_000));
    assert!(status_locked(&engine));

    // Explicit lock clears cache immediately.
    assert_eq!(
        unlock_legacy(&mut engine, pass(passphrase), 900_000),
        uniclaviger_openssl_signer::ControlResponse::Unlocked
    );
    assert_eq!(
        lock_legacy(&mut engine, 901_000, LockReason::Explicit),
        uniclaviger_openssl_signer::ControlResponse::Locked
    );
    assert!(status_locked(&engine));
    assert_eq!(engine.idle_deadline_ms(), None);
    assert_eq!(
        v1_sign(&mut engine, &request(b"message"), 902_000),
        SignerResponse::Error(WriteErrorCode::SignerLocked)
    );
    // Audit details never contain the passphrase.
    let audit = format!("{:?}", engine.audit_events());
    assert!(audit.contains("unlocked"));
    assert!(audit.contains("locked"));
    assert!(audit.contains("idle_timeout"));
    assert!(audit.contains("explicit"));
    assert!(!audit.contains("deterministic passphrase"));
}

#[test]
fn failed_unlock_count_cooldown_and_no_reunlock_bypass() {
    let dir = TempDir::new("khf");
    let key = DynamicKey::generate();
    let key_path = dir.path().join("key.pem");
    let passphrase = b"cooldown passphrase";
    write_key_file(&key_path, &key.pem(passphrase), 0o600);
    let cfg = config(dir.path(), &key_path, key.public_key.clone(), 300)
        .with_max_unlock_attempts(3)
        .unwrap()
        .with_cooldown_secs(30)
        .unwrap();
    let mut engine = SignerEngine::new(cfg, 0).unwrap();

    for attempt in 0u32..3 {
        let now = u64::from(attempt) * 1_000;
        assert_eq!(
            unlock_legacy(&mut engine, pass(b"wrong"), now),
            uniclaviger_openssl_signer::ControlResponse::Error(WriteErrorCode::WrongPassphrase)
        );
        assert_eq!(engine.failed_unlock_attempts(), attempt + 1);
    }
    assert_eq!(engine.cooldown_until_ms(), Some(32_000));
    // Even the correct passphrase is rejected during cooldown without decrypting.
    assert_eq!(
        unlock_legacy(&mut engine, pass(passphrase), 31_999),
        uniclaviger_openssl_signer::ControlResponse::Error(WriteErrorCode::TooManyUnlockAttempts)
    );
    assert!(status_locked(&engine));
    // After cooldown expires a correct unlock succeeds and resets counters.
    assert_eq!(
        unlock_legacy(&mut engine, pass(passphrase), 32_000),
        uniclaviger_openssl_signer::ControlResponse::Unlocked
    );
    assert_eq!(engine.failed_unlock_attempts(), 0);
    assert_eq!(engine.cooldown_until_ms(), None);
    let deadline = engine.idle_deadline_ms();
    let unlocked_at = engine.unlocked_at_ms();
    // Unlock while already unlocked has no key-replacement or timer-reset side effect.
    assert_eq!(
        unlock_legacy(&mut engine, pass(b"anything-else"), 40_000),
        uniclaviger_openssl_signer::ControlResponse::Unlocked
    );
    assert_eq!(engine.idle_deadline_ms(), deadline);
    assert_eq!(engine.unlocked_at_ms(), unlocked_at);
    let audit = format!("{:?}", engine.audit_events());
    assert!(!audit.contains("cooldown passphrase"));
    assert!(!audit.contains("anything-else"));
}

#[test]
fn key_file_change_and_public_key_mismatch_lock_the_cache() {
    let dir = TempDir::new("khk");
    let key = DynamicKey::generate();
    let other = DynamicKey::generate();
    let key_path = dir.path().join("key.pem");
    let original = b"old passphrase";
    let rotated = b"new passphrase";
    write_key_file(&key_path, &key.pem(original), 0o600);
    let cfg = config(dir.path(), &key_path, key.public_key.clone(), 300);
    let mut engine = SignerEngine::new(cfg, 0).unwrap();
    assert_eq!(
        unlock_legacy(&mut engine, pass(original), 0),
        uniclaviger_openssl_signer::ControlResponse::Unlocked
    );

    // Re-encrypt the same key with a new passphrase: snapshot changes.
    write_key_file(&key_path, &key.pem(rotated), 0o600);
    assert!(engine.tick(1_000));
    assert!(status_locked(&engine));
    assert_eq!(
        v1_sign(&mut engine, &request(b"message"), 2_000),
        SignerResponse::Error(WriteErrorCode::SignerLocked)
    );
    assert_eq!(
        unlock_legacy(&mut engine, pass(original), 3_000),
        uniclaviger_openssl_signer::ControlResponse::Error(WriteErrorCode::WrongPassphrase)
    );
    assert_eq!(
        unlock_legacy(&mut engine, pass(rotated), 4_000),
        uniclaviger_openssl_signer::ControlResponse::Unlocked
    );

    // Permission drift while unlocked also locks the cache.
    fs::set_permissions(&key_path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(engine.tick(5_000));
    assert!(status_locked(&engine));

    // Expected public key mismatch keeps the signer locked.
    fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600)).unwrap();
    let mismatch_cfg = config(dir.path(), &key_path, other.public_key.clone(), 300);
    let mut mismatch_engine = SignerEngine::new(mismatch_cfg, 0).unwrap();
    assert_eq!(
        unlock_legacy(&mut mismatch_engine, pass(rotated), 0),
        uniclaviger_openssl_signer::ControlResponse::Error(WriteErrorCode::SignerIdentityMismatch)
    );
    assert!(status_locked(&mismatch_engine));
}

#[test]
fn config_validation_key_permissions_and_provider_reserve() {
    let dir = TempDir::new("khc");
    let key = DynamicKey::generate();
    let key_path = dir.path().join("key.pem");
    write_key_file(&key_path, &key.pem(b"pass"), 0o600);

    let cfg = config(dir.path(), &key_path, key.public_key.clone(), 300);
    assert_eq!(cfg.max_frame_bytes(), 65_536);
    assert_eq!(cfg.max_unlock_attempts(), 5);
    assert_eq!(cfg.cooldown_secs(), 30);
    assert_eq!(cfg.socket_timeout_secs(), 5);

    let bad = config(dir.path(), &key_path, key.public_key.clone(), 300);
    assert_eq!(
        bad.with_provider(SignerProvider::Hardware).err(),
        Some(WriteErrorCode::HardwareSignerUnavailable)
    );
    assert!(cfg.clone().with_idle_timeout_secs(0).is_err());
    assert!(cfg.clone().with_idle_timeout_secs(86_401).is_err());
    assert!(cfg.clone().with_max_frame_bytes(0).is_err());
    assert!(cfg.clone().with_max_unlock_attempts(0).is_err());
    assert!(cfg.clone().with_cooldown_secs(0).is_err());
    assert!(cfg.clone().with_socket_timeout_secs(0).is_err());
    assert!(
        cfg.clone()
            .with_openssl_path(Some(std::path::PathBuf::from("")))
            .is_err()
    );

    // Same sign and control socket paths are rejected.
    let sign = uniclaviger_data::write::SignerSocketPath::parse(
        dir.path().join("same.sock").to_str().unwrap(),
    )
    .unwrap();
    let same = SignerHostConfig::new(sign.clone(), sign, key_path.clone(), key.public_key.clone());
    assert_eq!(same.validate(), Err(WriteErrorCode::ContractViolation));

    // Relative key path is rejected.
    let rel_sign = uniclaviger_data::write::SignerSocketPath::parse(
        dir.path().join("s.sock").to_str().unwrap(),
    )
    .unwrap();
    let rel_control = uniclaviger_data::write::SignerSocketPath::parse(
        dir.path().join("c.sock").to_str().unwrap(),
    )
    .unwrap();
    let relative = SignerHostConfig::new(
        rel_sign,
        rel_control,
        std::path::PathBuf::from("relative/key.pem"),
        key.public_key.clone(),
    );
    assert_eq!(relative.validate(), Err(WriteErrorCode::ContractViolation));

    // Overly permissive key file fails closed at engine construction.
    fs::set_permissions(&key_path, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(
        SignerEngine::new(cfg, 0).err(),
        Some(WriteErrorCode::KeyPermissionRejected)
    );
}

fn solana_v2_request(
    public_key: &uniclaviger_data::write::SignerPublicKey,
    message: &[u8],
) -> SignMessageRequestV2 {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(message);
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&digest);
    SignMessageRequestV2::new(
        2,
        RequestId("req-v2-sol".to_string()),
        message.to_vec(),
        MessageDigest::from_bytes(bytes),
        SignerChain::SolanaMainnetBeta,
        SignerKeySlot::SolanaEd25519,
        SignatureScheme::Ed25519,
        SignerCapability::SolanaEd25519,
        SignerSlotPublicIdentity::solana_ed25519(public_key.clone()),
        "bridge-burn",
    )
    .unwrap()
}

fn evm_v2_request(
    public_key: EvmPublicKey,
    address: EvmAddress,
    chain: SignerChain,
    message: &[u8],
    digest: [u8; 32],
) -> SignMessageRequestV2 {
    SignMessageRequestV2::new(
        2,
        RequestId("req-v2-evm".to_string()),
        message.to_vec(),
        MessageDigest::from_bytes(digest),
        chain,
        SignerKeySlot::EvmEcdsa,
        SignatureScheme::EvmEcdsa,
        SignerCapability::EvmEcdsa,
        SignerSlotPublicIdentity::evm_ecdsa(public_key, address),
        "bridge-burn",
    )
    .unwrap()
}

#[test]
fn dual_slot_separation_unlock_signing_binding_and_audit() {
    let dir = TempDir::new("i07a");
    let sol_key = DynamicKey::generate();
    let evm_key = DynamicEvmKey::generate();
    let other_evm = DynamicEvmKey::generate();
    let sol_path = dir.path().join("sol.pem");
    let evm_path = dir.path().join("evm.pem");
    let sol_pass = b"solana separate passphrase";
    let evm_pass = b"evm separate passphrase";
    write_key_file(&sol_path, &sol_key.pem(sol_pass), 0o600);
    write_key_file(&evm_path, &evm_key.pem(evm_pass), 0o600);
    let cfg = config_with_evm(
        dir.path(),
        &sol_path,
        sol_key.public_key.clone(),
        &evm_path,
        &evm_key,
        300,
    );
    let mut engine = SignerEngine::new(cfg, 0).unwrap();

    // Legacy single-slot identity is still the Solana v1 identity; v2 reports
    // both configured slots independently and initially locked.
    let legacy = v1_identity(&engine).unwrap();
    assert_eq!(legacy.protocol_version(), 1);
    assert_eq!(legacy.signer_public_key(), &sol_key.public_key);
    assert!(slot_identity(&engine, SignerKeySlot::SolanaEd25519).is_ok());
    assert!(slot_identity(&engine, SignerKeySlot::EvmEcdsa).is_ok());
    assert_eq!(
        slot_identity(&engine, SignerKeySlot::SolanaEd25519)
            .unwrap()
            .unlock_state(),
        SignerState::Locked
    );
    let evm_slot = slot_identity(&engine, SignerKeySlot::EvmEcdsa).unwrap();
    assert_eq!(evm_slot.unlock_state(), SignerState::Locked);
    assert_eq!(evm_slot.capability(), SignerCapability::EvmEcdsa);
    assert_eq!(
        evm_slot.chains(),
        &[SignerChain::EthereumMainnet, SignerChain::ArbitrumOne]
    );
    assert_eq!(
        evm_slot.public_identity(),
        &SignerSlotPublicIdentity::evm_ecdsa(evm_key.public_key.clone(), evm_key.address.clone())
    );
    // Status operation returns only public identity/state; legacy defaults to
    // the single Solana slot while explicit slots never guess.
    assert_eq!(
        legacy_status(&engine),
        StatusOutcome::Status(SignerSlotIdentity::solana_ed25519(
            sol_key.public_key.clone(),
            SignerState::Locked,
        ))
    );
    assert_eq!(
        slot_status(&engine, SignerKeySlot::EvmEcdsa),
        StatusOutcome::Status(evm_slot.clone())
    );
    assert_eq!(
        slot_status(&engine, SignerKeySlot::SolanaEd25519),
        StatusOutcome::Status(SignerSlotIdentity::solana_ed25519(
            sol_key.public_key.clone(),
            SignerState::Locked,
        ))
    );

    // Unlock only Solana; an EVM sign request is refused as SignerLocked even
    // with the correct expected identity.
    let evm_request = evm_v2_request(
        evm_key.public_key.clone(),
        evm_key.address.clone(),
        SignerChain::EthereumMainnet,
        b"evm unsigned transaction",
        [0x42u8; 32],
    );
    assert_eq!(
        v2_sign(&mut engine, &evm_request, 5_000),
        SignerResponseV2::Error(SignerProtocolError::SignerLocked)
    );
    assert_eq!(
        unlock_legacy(&mut engine, pass(sol_pass), 10_000),
        uniclaviger_openssl_signer::ControlResponse::Unlocked
    );
    assert_eq!(
        v2_sign(&mut engine, &evm_request, 20_000),
        SignerResponseV2::Error(SignerProtocolError::SignerLocked)
    );

    // Wrong EVM passphrase only increments the EVM failure counter.
    assert_eq!(
        unlock_for_slot(&mut engine, SignerKeySlot::EvmEcdsa, pass(b"wrong evm pass"), 30_000),
        Ok(uniclaviger_openssl_signer::ControlResponse::Error(
            WriteErrorCode::WrongPassphrase
        ))
    );
    assert_eq!(
        engine.slot_failed_unlock_attempts(SignerKeySlot::EvmEcdsa),
        Some(1)
    );
    assert_eq!(
        engine.slot_failed_unlock_attempts(SignerKeySlot::SolanaEd25519),
        Some(0)
    );
    assert_eq!(
        unlock_for_slot(&mut engine, SignerKeySlot::EvmEcdsa, pass(evm_pass), 40_000),
        Ok(uniclaviger_openssl_signer::ControlResponse::Unlocked)
    );

    // EVM signing succeeds with its own key and binds scheme/chain/slot/identity.
    let evm_digest = MessageDigest::from_bytes([0x42u8; 32]);
    let signed_evm = match v2_sign(&mut engine, &evm_request, 50_000) {
        SignerResponseV2::Signed(signed) => signed,
        other => panic!("unexpected EVM sign response {other:?}"),
    };
    assert_eq!(signed_evm.validate_against_request(&evm_request), Ok(()));
    assert_eq!(signed_evm.request_id(), evm_request.request_id());
    assert_eq!(signed_evm.chain(), SignerChain::EthereumMainnet);
    assert_eq!(signed_evm.slot(), SignerKeySlot::EvmEcdsa);
    assert_eq!(signed_evm.scheme(), SignatureScheme::EvmEcdsa);
    let SignerSignature::EvmEcdsa(signature) = signed_evm.signature() else {
        panic!("expected EVM ECDSA signature");
    };
    verify_evm_digest(
        &evm_key.public_key,
        &evm_key.address,
        &evm_digest,
        signature,
    )
    .unwrap();
    assert_eq!(
        engine.slot_last_successful_sign_ms(SignerKeySlot::EvmEcdsa),
        Some(50_000)
    );
    assert_eq!(
        engine.slot_idle_deadline_ms(SignerKeySlot::EvmEcdsa),
        Some(350_000)
    );
    assert_eq!(
        engine.slot_last_successful_sign_ms(SignerKeySlot::SolanaEd25519),
        None
    );
    assert_eq!(
        engine.slot_idle_deadline_ms(SignerKeySlot::SolanaEd25519),
        Some(310_000)
    );

    // Arbitrum uses the same EVM slot identity with the different chain bound.
    let arb_request = evm_v2_request(
        evm_key.public_key.clone(),
        evm_key.address.clone(),
        SignerChain::ArbitrumOne,
        b"arbitrum unsigned transaction",
        [0x43u8; 32],
    );
    let signed_arb = match v2_sign(&mut engine, &arb_request, 55_000) {
        SignerResponseV2::Signed(signed) => signed,
        other => panic!("unexpected Arbitrum sign response {other:?}"),
    };
    assert_eq!(signed_arb.request_id(), arb_request.request_id());
    assert_eq!(signed_arb.chain(), SignerChain::ArbitrumOne);
    verify_evm_digest(
        &evm_key.public_key,
        &evm_key.address,
        &MessageDigest::from_bytes([0x43u8; 32]),
        match signed_arb.signature() {
            SignerSignature::EvmEcdsa(signature) => signature,
            _ => panic!("expected EVM ECDSA signature"),
        },
    )
    .unwrap();

    // Solana v2 signing remains bound to the Solana slot and Ed25519 scheme.
    let sol_request = solana_v2_request(&sol_key.public_key, b"solana v2 message");
    let signed_sol = match v2_sign(&mut engine, &sol_request, 60_000) {
        SignerResponseV2::Signed(signed) => signed,
        other => panic!("unexpected Solana sign response {other:?}"),
    };
    assert_eq!(signed_sol.validate_against_request(&sol_request), Ok(()));
    assert_eq!(signed_sol.request_id(), sol_request.request_id());
    let SignerSignature::Ed25519(sol_signature) = signed_sol.signature() else {
        panic!("expected Ed25519 signature");
    };
    verify_message(&sol_key.public_key, b"solana v2 message", sol_signature).unwrap();
    assert_eq!(
        engine.slot_last_successful_sign_ms(SignerKeySlot::SolanaEd25519),
        Some(60_000)
    );
    assert_eq!(
        engine.slot_last_successful_sign_ms(SignerKeySlot::EvmEcdsa),
        Some(55_000)
    );

    // Wrong expected identity and wrong Solana digest are rejected.
    let wrong_identity = evm_v2_request(
        other_evm.public_key.clone(),
        other_evm.address.clone(),
        SignerChain::EthereumMainnet,
        b"wrong identity",
        [0x44u8; 32],
    );
    assert_eq!(
        v2_sign(&mut engine, &wrong_identity, 70_000),
        SignerResponseV2::Error(SignerProtocolError::ExpectedIdentityMismatch)
    );
    let bad_digest = SignMessageRequestV2::new(
        2,
        RequestId("req-v2-bad-digest".to_string()),
        b"solana v2 message".to_vec(),
        MessageDigest::from_bytes([0u8; 32]),
        SignerChain::SolanaMainnetBeta,
        SignerKeySlot::SolanaEd25519,
        SignatureScheme::Ed25519,
        SignerCapability::SolanaEd25519,
        SignerSlotPublicIdentity::solana_ed25519(sol_key.public_key.clone()),
        "bridge-burn",
    )
    .unwrap();
    assert_eq!(
        v2_sign(&mut engine, &bad_digest, 70_000),
        SignerResponseV2::Error(SignerProtocolError::InvalidRequest)
    );

    // Explicit lock is per slot: locking EVM keeps Solana unlocked and vice versa.
    assert_eq!(
        lock_for_slot(
            &mut engine,
            SignerKeySlot::EvmEcdsa,
            80_000,
            LockReason::Explicit
        ),
        Ok(uniclaviger_openssl_signer::ControlResponse::Locked)
    );
    assert_eq!(
        slot_identity(&engine, SignerKeySlot::EvmEcdsa)
            .unwrap()
            .unlock_state(),
        SignerState::Locked
    );
    assert_eq!(
        slot_identity(&engine, SignerKeySlot::SolanaEd25519)
            .unwrap()
            .unlock_state(),
        SignerState::Unlocked
    );
    assert_eq!(
        v2_sign(&mut engine, &evm_request, 81_000),
        SignerResponseV2::Error(SignerProtocolError::SignerLocked)
    );
    assert!(matches!(
        v1_sign(&mut engine, &request(b"legacy v1 message"), 82_000),
        SignerResponse::Signed(_)
    ));
    assert!(matches!(
        v2_sign(&mut engine, &sol_request, 82_000),
        SignerResponseV2::Signed(_)
    ));
    let _ = lock_legacy(&mut engine, 83_000, LockReason::Explicit);
    assert!(status_locked(&engine));

    let audit_text = format!("{:?}", engine.audit_events());
    assert!(!audit_text.contains("solana separate passphrase"));
    assert!(!audit_text.contains("evm separate passphrase"));
    assert!(
        engine
            .audit_events()
            .iter()
            .any(|event| { event.slot() == SignerKeySlot::EvmEcdsa && event.event() == "sign_ok" })
    );
    assert!(engine.audit_events().iter().any(|event| {
        event.slot() == SignerKeySlot::SolanaEd25519 && event.event() == "sign_ok"
    }));
    assert!(engine.audit_events().iter().any(|event| {
        event.slot() == SignerKeySlot::EvmEcdsa
            && event.event() == "unlocked"
            && event.detail() == "openssl"
    }));
    assert!(engine.audit_events().iter().any(|event| {
        event.slot() == SignerKeySlot::EvmEcdsa
            && event.event() == "sign_ok"
            && event.detail().contains("request_id=req-v2-evm ")
    }));
    assert!(engine.audit_events().iter().any(|event| {
        event.slot() == SignerKeySlot::SolanaEd25519
            && event.event() == "sign_ok"
            && event.detail().contains("request_id=req-v2-sol ")
    }));
}

#[test]
fn dual_slot_independent_timeout_keychange_cooldown_and_missing_slot() {
    let dir = TempDir::new("i07b");
    let sol_key = DynamicKey::generate();
    let evm_key = DynamicEvmKey::generate();
    let other_evm = DynamicEvmKey::generate();
    let sol_path = dir.path().join("sol.pem");
    let evm_path = dir.path().join("evm.pem");
    let sol_pass = b"timeout sol passphrase";
    let evm_pass = b"timeout evm passphrase";
    let rotated_evm_pass = b"rotated evm passphrase";
    write_key_file(&sol_path, &sol_key.pem(sol_pass), 0o600);
    write_key_file(&evm_path, &evm_key.pem(evm_pass), 0o600);
    let cfg = config_with_evm(
        dir.path(),
        &sol_path,
        sol_key.public_key.clone(),
        &evm_path,
        &evm_key,
        100,
    )
    .with_max_unlock_attempts(2)
    .unwrap()
    .with_cooldown_secs(30)
    .unwrap();
    let mut engine = SignerEngine::new(cfg, 0).unwrap();

    // Two wrong EVM passphrases trigger only the EVM cooldown.
    for now in [0u64, 1_000] {
        assert_eq!(
            unlock_for_slot(&mut engine, SignerKeySlot::EvmEcdsa, pass(b"wrong"), now),
            Ok(uniclaviger_openssl_signer::ControlResponse::Error(
                WriteErrorCode::WrongPassphrase
            ))
        );
    }
    assert_eq!(
        engine.slot_failed_unlock_attempts(SignerKeySlot::EvmEcdsa),
        Some(2)
    );
    assert_eq!(
        engine.slot_cooldown_until_ms(SignerKeySlot::EvmEcdsa),
        Some(31_000)
    );
    assert_eq!(
        unlock_legacy(&mut engine, pass(sol_pass), 1_000),
        uniclaviger_openssl_signer::ControlResponse::Unlocked
    );
    assert_eq!(
        engine.slot_failed_unlock_attempts(SignerKeySlot::SolanaEd25519),
        Some(0)
    );
    assert_eq!(
        engine.slot_cooldown_until_ms(SignerKeySlot::SolanaEd25519),
        None
    );
    // Even the correct EVM passphrase is refused during EVM cooldown.
    assert_eq!(
        unlock_for_slot(&mut engine, SignerKeySlot::EvmEcdsa, pass(evm_pass), 2_000),
        Ok(uniclaviger_openssl_signer::ControlResponse::Error(
            WriteErrorCode::TooManyUnlockAttempts
        ))
    );
    assert_eq!(
        slot_identity(&engine, SignerKeySlot::SolanaEd25519)
            .unwrap()
            .unlock_state(),
        SignerState::Unlocked
    );
    assert_eq!(
        unlock_for_slot(&mut engine, SignerKeySlot::EvmEcdsa, pass(evm_pass), 31_000),
        Ok(uniclaviger_openssl_signer::ControlResponse::Unlocked)
    );
    assert_eq!(
        engine.slot_idle_deadline_ms(SignerKeySlot::SolanaEd25519),
        Some(101_000)
    );
    assert_eq!(
        engine.slot_idle_deadline_ms(SignerKeySlot::EvmEcdsa),
        Some(131_000)
    );

    // EVM key file replacement locks only the EVM slot.
    write_key_file(&evm_path, &evm_key.pem(rotated_evm_pass), 0o600);
    assert!(engine.tick(31_500));
    assert_eq!(
        slot_identity(&engine, SignerKeySlot::EvmEcdsa)
            .unwrap()
            .unlock_state(),
        SignerState::Locked
    );
    assert_eq!(
        slot_identity(&engine, SignerKeySlot::SolanaEd25519)
            .unwrap()
            .unlock_state(),
        SignerState::Unlocked
    );
    assert!(engine.audit_events().iter().any(|event| {
        event.slot() == SignerKeySlot::EvmEcdsa
            && event.event() == "locked"
            && event.detail() == "key_file_changed"
    }));
    assert_eq!(
        unlock_for_slot(&mut engine, SignerKeySlot::EvmEcdsa, pass(rotated_evm_pass), 32_000),
        Ok(uniclaviger_openssl_signer::ControlResponse::Unlocked)
    );
    assert_eq!(
        engine.slot_idle_deadline_ms(SignerKeySlot::EvmEcdsa),
        Some(132_000)
    );

    // Each slot times out independently at its own deadline.
    assert!(engine.tick(101_000));
    assert_eq!(
        slot_identity(&engine, SignerKeySlot::SolanaEd25519)
            .unwrap()
            .unlock_state(),
        SignerState::Locked
    );
    assert_eq!(
        slot_identity(&engine, SignerKeySlot::EvmEcdsa)
            .unwrap()
            .unlock_state(),
        SignerState::Unlocked
    );
    assert!(engine.tick(132_000));
    assert!(engine.all_locked());
    assert!(engine.audit_events().iter().any(|event| {
        event.slot() == SignerKeySlot::SolanaEd25519
            && event.event() == "locked"
            && event.detail() == "idle_timeout"
    }));
    assert!(engine.audit_events().iter().any(|event| {
        event.slot() == SignerKeySlot::EvmEcdsa
            && event.event() == "locked"
            && event.detail() == "idle_timeout"
    }));

    // A legacy single-key startup has no EVM slot; missing slot is rejected
    // and never guessed as the Solana slot.
    // EVM slot config must be a distinct absolute key path.
    assert!(
        config(dir.path(), &sol_path, sol_key.public_key.clone(), 300)
            .with_evm_slot(
                sol_path.clone(),
                other_evm.public_key.clone(),
                other_evm.address.clone(),
            )
            .is_err()
    );
    assert!(
        config(dir.path(), &sol_path, sol_key.public_key.clone(), 300)
            .with_evm_slot(
                std::path::PathBuf::from("relative/evm.pem"),
                other_evm.public_key.clone(),
                other_evm.address.clone(),
            )
            .is_err()
    );
    let legacy_cfg = config(dir.path(), &sol_path, sol_key.public_key.clone(), 300);
    let mut legacy_engine = SignerEngine::new(legacy_cfg, 0).unwrap();
    assert!(v1_identity(&legacy_engine).is_ok());
    assert_eq!(
        slot_identity(&legacy_engine, SignerKeySlot::SolanaEd25519)
            .map(|identity| identity.unlock_state()),
        Ok(SignerState::Locked)
    );
    assert_eq!(
        slot_identity(&legacy_engine, SignerKeySlot::EvmEcdsa),
        Err(SignerProtocolError::UnsupportedCapability)
    );
    assert_eq!(
        slot_status(&legacy_engine, SignerKeySlot::EvmEcdsa),
        StatusOutcome::Unavailable
    );
    assert_eq!(
        legacy_status(&legacy_engine),
        StatusOutcome::Status(SignerSlotIdentity::solana_ed25519(
            sol_key.public_key.clone(),
            SignerState::Locked,
        ))
    );
    assert_eq!(
        lock_for_slot(
            &mut legacy_engine,
            SignerKeySlot::EvmEcdsa,
            0,
            LockReason::Explicit
        ),
        Err(SignerProtocolError::UnsupportedCapability)
    );
    assert_eq!(
        unlock_for_slot(&mut legacy_engine, SignerKeySlot::EvmEcdsa, pass(b"anything"), 0),
        Err(SignerProtocolError::UnsupportedCapability)
    );
    assert!(status_locked(&legacy_engine));
    let missing_evm_request = evm_v2_request(
        other_evm.public_key.clone(),
        other_evm.address.clone(),
        SignerChain::EthereumMainnet,
        b"no evm slot",
        [0x45u8; 32],
    );
    assert_eq!(
        v2_sign(&mut legacy_engine, &missing_evm_request, 0),
        SignerResponseV2::Error(SignerProtocolError::UnsupportedCapability)
    );
    assert_eq!(
        unlock_for_slot(&mut legacy_engine, SignerKeySlot::SolanaEd25519, pass(sol_pass), 10_000),
        Ok(uniclaviger_openssl_signer::ControlResponse::Unlocked)
    );
    assert_eq!(
        slot_identity(&legacy_engine, SignerKeySlot::SolanaEd25519)
            .unwrap()
            .unlock_state(),
        SignerState::Unlocked
    );
}

#[test]
fn signer_runtime_now_has_a_single_monotonic_entry() {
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
                let name = path
                    .strip_prefix(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let text = std::fs::read_to_string(&path).unwrap();
                out.push((name, text));
            }
        }
    }
    let source_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect(&source_root, &mut files);
    let mut instant_starts = Vec::new();
    let mut elapsed_reads = Vec::new();
    let mut wall_clock_tokens = Vec::new();
    for (name, text) in &files {
        let starts = text.matches("Instant::now").count();
        if starts > 0 {
            instant_starts.push((name.clone(), starts));
        }
        let elapsed = text.matches(".elapsed()").count();
        if elapsed > 0 {
            elapsed_reads.push((name.clone(), elapsed));
        }
        if text.contains("SystemTime") || text.contains("UNIX_EPOCH") {
            wall_clock_tokens.push(name.clone());
        }
    }
    assert_eq!(instant_starts, vec![("server.rs".to_string(), 1)]);
    assert_eq!(elapsed_reads, vec![("server.rs".to_string(), 1)]);
    assert!(wall_clock_tokens.is_empty());
    let server = files
        .iter()
        .find(|(name, _)| name == "server.rs")
        .map(|(_, text)| text)
        .expect("server source present");
    assert!(server.contains("struct RuntimeNow {"));
    assert!(server.contains("fn now_ms(&self) -> u64 {"));
    assert!(server.contains("pub serve_flow {"));
    assert!(server.contains("struct SignerServeSession {"));
    assert!(server.contains("struct ServiceResourceStack {"));
    assert!(!server.contains("struct SocketCleanup"));
    assert!(server.contains("pub fn unlock_command("));
    assert!(!server.contains("pub fn unlock_slot_command("));
    assert!(!server.contains("fn unlock_slot_command("));
    assert!(!server.contains("engine.unlock("));
    assert!(server.contains("pub fn lock_command("));
    assert!(!server.contains("pub fn lock_slot_command("));
    assert!(!server.contains("fn lock_slot_command("));
    assert!(!server.contains("engine.lock("));
    assert!(!server.contains("engine.lock_slot("));
    assert!(!server.contains("engine.lock_all("));
    assert!(server.contains("LockTask::new().lock("));
    assert!(server.contains("pub fn status_command("));
    assert!(!server.contains("pub fn status_slot_command("));
    assert!(!server.contains("fn status_slot_command("));
    assert!(!server.contains("SlotControlResponse"));
    assert!(!server.contains("engine.is_locked("));
    assert!(server.contains("StatusTask::new().status("));
    assert!(server.contains("GetIdentityV1Task::new().get_identity("));
    assert!(server.contains("GetIdentityV2Task::new().get_identity("));
    assert!(server.contains("SignMessageV1Task::new().sign("));
    assert!(server.contains("SignMessageV2Task::new().sign("));
    assert!(server.contains("SignEventTask::new().sign("));
    assert!(server.contains("RetireEventTask::new().retire("));
    assert!(!server.contains("engine.sign_event_account("));
    assert!(!server.contains("engine.retire_event_account("));
    assert!(!server.contains("engine.identity()"));
    assert!(!server.contains("engine.sign("));
    assert!(!server.contains("engine.slot_identity("));
    assert!(!server.contains("engine.sign_v2("));
    assert!(!server.contains("read_passphrase_from_fd"));
    let engine = files
        .iter()
        .find(|(name, _)| name == "engine.rs")
        .map(|(_, text)| text)
        .expect("engine source present");
    assert!(!engine.contains("Instant::"));
    assert!(!engine.contains("SystemTime"));
    assert!(engine.contains("pub unlock_flow {"));
    assert!(engine.contains("pub struct UnlockTask;"));
    assert!(!engine.contains("pub fn unlock(&mut self"));
    assert!(!engine.contains("pub fn unlock_slot("));
    assert!(engine.contains("pub lock_flow {"));
    assert!(engine.contains("pub struct LockTask;"));
    assert!(!engine.contains("pub fn lock(&mut self"));
    assert!(!engine.contains("pub fn lock_slot("));
    assert!(!engine.contains("pub fn lock_all("));
    assert!(!engine.contains("fn lock_runtime"));
    assert!(!engine.contains("fn tick_runtime"));
    assert!(engine.contains("DestroyKeyTask::new().destroy("));
    assert!(engine.contains("pub status_flow {"));
    assert!(engine.contains("pub struct StatusTask;"));
    assert!(engine.contains(
        "pub fn status(&self, engine: &SignerEngine, input: StatusInput) -> StatusOutcome"
    ));
    assert!(!engine.contains("pub fn is_locked(&self)"));
    assert!(!engine.contains("pub fn slot_state("));
    assert!(engine.contains("pub get_identity_v1_flow {"));
    assert!(engine.contains("pub get_identity_v2_flow {"));
    assert!(engine.contains("pub sign_message_v1_flow {"));
    assert!(engine.contains("pub sign_message_v2_flow {"));
    assert!(engine.contains("pub sign_event_flow {"));
    assert!(engine.contains("pub struct SignEventTask;"));
    assert!(engine.contains("AuthorizeEventUseTask::new().authorize_event_use("));
    assert!(engine.contains("OpenSslSignEventTask::new().sign("));
    assert!(!engine.contains("pub fn sign_event_account("));
    assert!(engine.contains("pub retire_event_flow {"));
    assert!(engine.contains("pub struct RetireEventTask;"));
    assert!(engine.contains("RetireEventTask::new().retire("));
    assert!(!engine.contains("pub fn retire_event_account("));
    assert!(!engine.contains("fn tick_event_accounts"));
    assert!(!engine.contains("fn wipe_event_accounts_for_process_end"));
    assert!(engine.contains("pub struct GetIdentityV1Task;"));
    assert!(engine.contains("pub struct GetIdentityV2Task;"));
    assert!(engine.contains("pub struct SignMessageV1Task;"));
    assert!(engine.contains("pub struct SignMessageV2Task;"));
    assert!(engine.contains("AuthorizeSignatureTask::new().authorize_signature("));
    assert!(engine.contains("MatchIdentityTask::new().match_identity("));
    assert!(engine.contains("SignMessageTask::new().sign("));
    assert!(engine.contains("SignDigestTask::new().sign("));
    assert!(!engine.contains("pub fn identity(&self)"));
    assert!(!engine.contains("pub fn identity_v2(&self)"));
    assert!(!engine.contains("pub fn slot_identity("));
    assert!(!engine.contains("pub fn identity_for_request("));
    assert!(!engine.contains("pub fn sign(&mut self"));
    assert!(!engine.contains("pub fn sign_v2("));
    assert!(!engine.contains("sign_evm_digest("));
    assert!(!engine.contains("sign_message(key"));
    let host_internal = files
        .iter()
        .find(|(name, _)| name == "host_internal.rs")
        .map(|(_, text)| text)
        .expect("host_internal source present");
    assert!(!host_internal.contains("read_passphrase_from_fd"));
    assert!(!host_internal.contains("read_passphrase_from_tty"));
    let workspace_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let openssl_src = workspace_root.join("crates/plugins/openssl-signer/src");
    let openssl_lib = std::fs::read_to_string(openssl_src.join("lib.rs")).unwrap();
    assert!(!openssl_lib.contains("pub fn unlock_key("));
    assert!(!openssl_lib.contains("pub fn unlock_evm_key("));
    assert!(!openssl_lib.contains("pub fn sign_message("));
    assert!(!openssl_lib.contains("pub fn sign_evm_digest("));
    assert!(!openssl_lib.contains("pub fn sign_event_account_message("));
    let openssl_task = std::fs::read_to_string(openssl_src.join("task.rs")).unwrap();
    assert!(openssl_task.contains("pub unlock_primary_flow {"));
    assert!(openssl_task.contains("pub unlock_secondary_flow {"));
    assert!(openssl_task.contains("pub struct UnlockPrimaryTask;"));
    assert!(openssl_task.contains("pub struct UnlockSecondaryTask;"));
    assert!(openssl_task.contains("pub destroy_key_flow {"));
    assert!(openssl_task.contains("pub struct DestroyKeyTask;"));
    assert!(openssl_task.contains("pub sign_message_flow {"));
    assert!(openssl_task.contains("pub struct SignMessageTask;"));
    assert!(openssl_task.contains("pub sign_digest_flow {"));
    assert!(openssl_task.contains("pub struct SignDigestTask;"));
    assert!(openssl_task.contains("pub sign_event_flow {"));
    assert!(openssl_task.contains("pub struct SignEventTask;"));
    assert!(!openssl_task.contains("unlock_key_task"));
    assert!(!openssl_task.contains("unlock_evm_key_task"));
    let openssl_key_store = std::fs::read_to_string(openssl_src.join("key_store.rs")).unwrap();
    assert!(!openssl_key_store.contains("pub fn sign_message(&self"));
    assert!(!openssl_key_store.contains("pub fn sign_digest(&self"));
    let openssl_control = std::fs::read_to_string(openssl_src.join("control.rs")).unwrap();
    assert!(openssl_control.contains("pub request_unlock_flow {"));
    assert!(openssl_control.contains("pub struct RequestUnlockTask;"));
    assert!(openssl_control.contains("fn read_passphrase_from_fd("));
    assert!(openssl_control.contains("fn read_passphrase_from_tty("));
    assert!(!openssl_control.contains("Status { locked: bool }"));
}

#[test]
fn signer_never_constructs_or_concatenates_request_ids() {
    fn collect(dir: &std::path::Path, out: &mut Vec<(std::path::PathBuf, String)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                collect(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                out.push((path, text));
            }
        }
    }
    let source_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect(&source_root, &mut files);
    let mut engine_source = String::new();
    for (path, text) in files {
        assert!(
            !text.contains("RequestId(format!(") && !text.contains("RequestId::new("),
            "Signer Host must not mint request ids: {}",
            path.display()
        );
        if path.file_name().is_some_and(|name| name == "engine.rs") {
            engine_source = text;
        }
    }
    assert_eq!(engine_source.matches("request.request_id()").count(), 3);
    assert!(!engine_source.contains(".request_id().0.clone()"));
}

#[test]
fn signer_engine_delegates_event_account_handle_issuance_to_runtime() {
    let engine =
        fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/engine.rs"))
            .unwrap();
    let runtime = fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/host_internal.rs"),
    )
    .unwrap();
    assert!(!engine.contains("random_event_account_handle"));
    assert!(!engine.contains("generate_event_account_key"));
    assert!(!engine.contains("GenerateHandleTask"));
    assert!(!engine.contains("SignerEventAccountHandle::parse"));
    assert!(!engine.contains("pub fn allocate_event_account("));
    assert_eq!(
        engine
            .matches("RuntimeHandles::allocate_event_account_handle")
            .count(),
        1
    );
    assert_eq!(
        engine
            .matches("GenerateEventKeyTask::new().generate()")
            .count(),
        1
    );
    assert!(runtime.contains("pub(crate) struct RuntimeHandles;"));
    assert!(runtime.contains("if is_reserved(&handle)"));
    assert_eq!(
        runtime
            .matches("GenerateHandleTask::new().generate()")
            .count(),
        1
    );
}
