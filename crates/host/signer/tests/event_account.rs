//! Signer Host controlled ephemeral event-account capability tests: allocation,
//! one-time exact burn digest signing, wipe-after-sign, retirement, expiry,
//! binding failure, audit separation and both unlock-separation directions.

mod support;

use sha2::{Digest, Sha256};
use support::{DynamicKey, TempDir, config, write_key_file};
use uniclaviger_data::bridge::{BridgeTransferId, BridgeWriteStep};
use uniclaviger_data::shapes::RequestId;
use uniclaviger_data::signer::{
    SIGNER_PROTOCOL_VERSION_V2, SignMessageRequestV2, SignatureScheme,
    SignerGetIdentityRequestV2,
    SignerAllocateEventAccountRequest, SignerCapability, SignerChain, SignerEventAccountCapability,
    SignerEventAccountHandle, SignerEventAccountSignature, SignerKeySlot, SignerProtocolError,
    SignerResponseV2, SignerRetireEventAccountRequest, SignerSignEventAccountRequest,
    SignerSlotPublicIdentity, SignerState,
};
use uniclaviger_data::write::{MessageDigest, SignerPublicKey};
use uniclaviger_host_signer::{
    AllocateEventInput, AllocateEventOutcome, AllocateEventTask, GetIdentityV1Input,
    GetIdentityV1Outcome, GetIdentityV1Task, GetIdentityV2Input, GetIdentityV2Outcome,
    GetIdentityV2Task, LockInput, LockOutcome, LockReason, LockTarget, LockTask, SignChannel,
    RetireEventInput, RetireEventOutcome, RetireEventTask, SignEventInput, SignEventOutcome,
    SignEventTask, SignMessageV2Input, SignMessageV2Outcome, SignMessageV2Task, SignerEngine,
    StatusInput, StatusOutcome, StatusTarget, StatusTask, UnlockInput, UnlockOutcome, UnlockTask,
    allocate_event_flow, lock_flow, retire_event_flow, sign_event_flow, signer_unlock_flow,
};
use uniclaviger_openssl_signer::{PassphraseBytes, verify_message};

fn pass(value: &[u8]) -> PassphraseBytes {
    PassphraseBytes::from_bytes(value).unwrap()
}

fn legacy_locked(engine: &SignerEngine) -> bool {
    match StatusTask::new().status(
        engine,
        StatusInput {
            target: StatusTarget::Legacy,
        },
    ) {
        StatusOutcome::Status(identity) => identity.unlock_state() == SignerState::Locked,
        other => panic!("unexpected legacy status outcome {other:?}"),
    }
}

fn v1_identity(engine: &SignerEngine) -> Result<uniclaviger_data::signer::SignerIdentity, uniclaviger_data::write::WriteErrorCode> {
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
) -> Result<uniclaviger_data::signer::SignerSlotIdentity, SignerProtocolError> {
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

fn digest(message: &[u8]) -> MessageDigest {
    let hash = Sha256::digest(message);
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&hash);
    MessageDigest::from_bytes(bytes)
}

fn transfer(id: &str) -> BridgeTransferId {
    BridgeTransferId::parse(id).unwrap()
}

fn allocate_request(id: &str) -> SignerAllocateEventAccountRequest {
    SignerAllocateEventAccountRequest::new(
        SIGNER_PROTOCOL_VERSION_V2,
        transfer(id),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
    )
    .unwrap()
}

fn allocate(
    engine: &mut SignerEngine,
    id: &str,
    now_ms: u64,
) -> uniclaviger_data::signer::SignerEventAccountAllocation {
    match AllocateEventTask::new().allocate(
        engine,
        AllocateEventInput {
            channel: SignChannel::SignSocket,
            frame_version: SIGNER_PROTOCOL_VERSION_V2,
            request: allocate_request(id),
            now_ms,
        },
    ) {
        AllocateEventOutcome::Allocated(allocation) => allocation,
        other => panic!("unexpected allocate response {other:?}"),
    }
}

fn sign_event(
    engine: &mut SignerEngine,
    request: &SignerSignEventAccountRequest,
    now_ms: u64,
) -> SignerResponseV2 {
    match SignEventTask::new().sign(
        engine,
        SignEventInput {
            channel: SignChannel::SignSocket,
            frame_version: SIGNER_PROTOCOL_VERSION_V2,
            request: request.clone(),
            now_ms,
        },
    ) {
        SignEventOutcome::Signed(signed) => SignerResponseV2::EventAccountSigned(signed),
        SignEventOutcome::Rejected(error) => SignerResponseV2::Error(error),
    }
}

fn retire_event(
    engine: &mut SignerEngine,
    request: &SignerRetireEventAccountRequest,
    now_ms: u64,
) -> SignerResponseV2 {
    match RetireEventTask::new().retire(
        engine,
        RetireEventInput::Request {
            channel: SignChannel::SignSocket,
            frame_version: SIGNER_PROTOCOL_VERSION_V2,
            request: request.clone(),
            now_ms,
        },
    ) {
        RetireEventOutcome::Retired(retired) => SignerResponseV2::EventAccountRetired(retired),
        RetireEventOutcome::Rejected(error) => SignerResponseV2::Error(error),
        other => panic!("unexpected retire outcome {other:?}"),
    }
}

fn sign_request(
    allocation: &uniclaviger_data::signer::SignerEventAccountAllocation,
    request_id: &str,
    transfer_id: &str,
    message: &[u8],
) -> SignerSignEventAccountRequest {
    SignerSignEventAccountRequest::new(
        SIGNER_PROTOCOL_VERSION_V2,
        RequestId(request_id.to_string()),
        allocation.handle().clone(),
        self::transfer(transfer_id),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        allocation.event_public_key().clone(),
        message.to_vec(),
        digest(message),
    )
    .unwrap()
}

fn main_solana_request(key: &SignerPublicKey, message: &[u8]) -> SignMessageRequestV2 {
    SignMessageRequestV2::new(
        SIGNER_PROTOCOL_VERSION_V2,
        RequestId("req-main-solana".to_string()),
        message.to_vec(),
        digest(message),
        SignerChain::SolanaMainnetBeta,
        SignerKeySlot::SolanaEd25519,
        SignatureScheme::Ed25519,
        SignerCapability::SolanaEd25519,
        SignerSlotPublicIdentity::solana_ed25519(key.clone()),
        "main-slot",
    )
    .unwrap()
}

fn engine_with_key(passphrase: &[u8], dir: &TempDir) -> (SignerEngine, SignerPublicKey) {
    let key = DynamicKey::generate();
    let key_path = dir.path().join("key.pem");
    write_key_file(&key_path, &key.pem(passphrase), 0o600);
    let cfg = config(dir.path(), &key_path, key.public_key.clone(), 300);
    (SignerEngine::new(cfg, 0).unwrap(), key.public_key)
}

#[test]
fn allocate_event_machine_declares_every_cell_and_rejects_illegal_events() {
    assert_eq!(
        uniclaviger_kernel::validate_machine(&allocate_event_flow::SPEC),
        Ok(())
    );
    assert!(allocate_event_flow::SPEC.open.is_empty());
    assert_eq!(
        allocate_event_flow::State::Requested.step(allocate_event_flow::Event::Start),
        Some(allocate_event_flow::State::Validating)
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
        allocate_event_flow::State::Allocated.step(allocate_event_flow::Event::Start),
        None
    );
    assert_eq!(
        uniclaviger_kernel::validate_machine(&sign_event_flow::SPEC),
        Ok(())
    );
    assert!(sign_event_flow::SPEC.open.is_empty());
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
        sign_event_flow::State::Authorizing
            .step(sign_event_flow::Event::Rejected),
        Some(sign_event_flow::State::Rejected)
    );
    assert_eq!(
        sign_event_flow::State::Signing.step(sign_event_flow::Event::Signed),
        Some(sign_event_flow::State::Signed)
    );
    assert_eq!(
        sign_event_flow::State::Signing.step(sign_event_flow::Event::Rejected),
        Some(sign_event_flow::State::Rejected)
    );
    assert_eq!(
        sign_event_flow::State::Requested.step(sign_event_flow::Event::Validated),
        None
    );
    assert_eq!(
        sign_event_flow::State::Signing.step(sign_event_flow::Event::Start),
        None
    );
    assert_eq!(
        sign_event_flow::State::Signed.step(sign_event_flow::Event::Start),
        None
    );
    assert_eq!(
        uniclaviger_kernel::validate_machine(&retire_event_flow::SPEC),
        Ok(())
    );
    assert!(retire_event_flow::SPEC.open.is_empty());
    assert_eq!(
        retire_event_flow::State::Requested.step(retire_event_flow::Event::Start),
        Some(retire_event_flow::State::Validating)
    );
    assert_eq!(
        retire_event_flow::State::Requested.step(retire_event_flow::Event::Expire),
        Some(retire_event_flow::State::Expiring)
    );
    assert_eq!(
        retire_event_flow::State::Requested
            .step(retire_event_flow::Event::ServiceEnd),
        Some(retire_event_flow::State::Sweeping)
    );
    assert_eq!(
        retire_event_flow::State::Requested
            .step(retire_event_flow::Event::InvalidChannel),
        Some(retire_event_flow::State::Rejected)
    );
    assert_eq!(
        retire_event_flow::State::Requested
            .step(retire_event_flow::Event::InvalidVersion),
        Some(retire_event_flow::State::Rejected)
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
        retire_event_flow::State::Validating
            .step(retire_event_flow::Event::Start),
        None
    );
    assert_eq!(
        retire_event_flow::State::Retired.step(retire_event_flow::Event::Start),
        None
    );
}

#[test]
fn allocate_sign_wipe_binding_and_secret_free_audit() {
    let dir = TempDir::new("event-sign");
    let (mut engine, main_key) = engine_with_key(b"event account passphrase", &dir);
    assert_eq!(engine.state(), signer_unlock_flow::State::Locked);

    // Main slot is locked; allocating and signing the event capability is
    // independent of main-slot unlock state and never unlocks it.
    let allocation = allocate(&mut engine, "bridge-event-1", 1_000);
    assert_eq!(allocation.transfer_id(), &transfer("bridge-event-1"));
    assert_eq!(allocation.step(), BridgeWriteStep::Burn);
    assert_eq!(allocation.chain(), SignerChain::SolanaMainnetBeta);
    assert_eq!(
        allocation.capability(),
        SignerEventAccountCapability::SolanaBurnEventEd25519
    );
    assert_eq!(allocation.capability_expires_at_ms(), 301_000);
    assert!(
        allocation
            .event_public_key()
            .bytes()
            .iter()
            .any(|b| *b != 0)
    );
    assert!(legacy_locked(&engine));

    let message = b"complete frozen burn transaction message bytes";
    let request = sign_request(&allocation, "req-event-1", "bridge-event-1", message);
    let signed = match sign_event(&mut engine, &request, 2_000) {
        SignerResponseV2::EventAccountSigned(signed) => signed,
        other => panic!("unexpected event sign response {other:?}"),
    };
    assert_eq!(signed.validate_against_request(&request), Ok(()));
    verify_message(allocation.event_public_key(), message, &signed.signature()).unwrap();

    // Single use: the key is wiped immediately after signing delivery.
    assert_eq!(
        sign_event(&mut engine, &request, 2_100),
        SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable)
    );
    assert!(legacy_locked(&engine));
    assert_eq!(
        v2_sign(&mut engine, &main_solana_request(&main_key, b"main"), 2_200),
        SignerResponseV2::Error(SignerProtocolError::SignerLocked)
    );

    // Wrong transfer id, public key, digest and foreign handle all fail closed.
    let second = allocate(&mut engine, "bridge-event-2", 3_000);
    let wrong_transfer = sign_request(&second, "req-wrong-transfer", "bridge-event-other", message);
    assert_eq!(
        sign_event(&mut engine, &wrong_transfer, 3_100),
        SignerResponseV2::Error(SignerProtocolError::EventAccountBindingMismatch)
    );
    let wrong_key = SignerSignEventAccountRequest::new(
        SIGNER_PROTOCOL_VERSION_V2,
        RequestId("req-wrong-key".to_string()),
        second.handle().clone(),
        transfer("bridge-event-2"),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        main_key.clone(),
        message.to_vec(),
        digest(message),
    )
    .unwrap();
    assert_eq!(
        sign_event(&mut engine, &wrong_key, 3_200),
        SignerResponseV2::Error(SignerProtocolError::EventAccountBindingMismatch)
    );
    let wrong_digest = SignerSignEventAccountRequest::new(
        SIGNER_PROTOCOL_VERSION_V2,
        RequestId("req-wrong-digest".to_string()),
        second.handle().clone(),
        transfer("bridge-event-2"),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        second.event_public_key().clone(),
        message.to_vec(),
        MessageDigest::from_bytes([0u8; 32]),
    )
    .unwrap();
    assert_eq!(
        sign_event(&mut engine, &wrong_digest, 3_300),
        SignerResponseV2::Error(SignerProtocolError::InvalidRequest)
    );
    let forged_handle = SignerSignEventAccountRequest::new(
        SIGNER_PROTOCOL_VERSION_V2,
        RequestId("req-forged".to_string()),
        SignerEventAccountHandle::parse("event-forged").unwrap(),
        transfer("bridge-event-2"),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        second.event_public_key().clone(),
        message.to_vec(),
        digest(message),
    )
    .unwrap();
    assert_eq!(
        sign_event(&mut engine, &forged_handle, 3_400),
        SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable)
    );
    // The failed attempts did not consume or corrupt the still-active handle.
    let good = sign_request(&second, "req-good", "bridge-event-2", message);
    assert!(matches!(
        sign_event(&mut engine, &good, 3_500),
        SignerResponseV2::EventAccountSigned(_)
    ));

    // Every allocate/sign/wipe writes a secret-free audit event carrying
    // transfer id, step, public key, digest, result and time.
    let event_audits: Vec<_> = engine
        .audit_events()
        .iter()
        .filter(|event| event.is_event_account())
        .collect();
    assert!(event_audits.iter().any(|event| {
        event.event() == "event_account_allocate"
            && event.detail().contains("transfer_id=bridge-event-1")
            && event.detail().contains("step=burn")
            && event.detail().contains("public_key=")
            && event.detail().contains("digest=")
            && event.detail().contains("result=allocated")
            && event.time_ms() == 1_000
    }));
    assert!(event_audits.iter().any(|event| {
        event.event() == "event_account_sign"
            && event.detail().contains("transfer_id=bridge-event-1")
            && event.detail().contains("public_key=")
            && event
                .detail()
                .contains(&format!("digest={}", digest(message).to_hex()))
            && event.detail().contains("result=signed")
            && event.time_ms() == 2_000
    }));
    assert!(event_audits.iter().any(|event| {
        event.event() == "event_account_wipe"
            && event.detail().contains("result=wiped_after_sign")
            && event.time_ms() == 2_000
    }));
    assert!(event_audits.iter().any(|event| {
        event.event() == "event_account_sign" && event.detail().contains("result=already_used")
    }));
    assert!(event_audits.iter().any(|event| {
        event.event() == "event_account_sign" && event.detail().contains("result=binding_mismatch")
    }));
    let audit_text = format!("{:?}", engine.audit_events());
    for forbidden in [
        "event account passphrase",
        "PRIVATE KEY",
        "event_public_key_secret",
    ] {
        assert!(!audit_text.contains(forbidden));
    }
}

#[test]
fn unlock_separation_both_directions_with_main_slot_and_event_capability() {
    let dir = TempDir::new("event-unlock");
    let passphrase = b"main separate passphrase";
    let (mut engine, main_key) = engine_with_key(passphrase, &dir);

    // Direction 1: event capability signs while main slot stays locked; the
    // event sign is not main-slot authorization and does not refresh main idle.
    let allocation = allocate(&mut engine, "bridge-event-sep-1", 0);
    let message = b"frozen burn bytes for unlock separation";
    let request = sign_request(&allocation, "req-sep-1", "bridge-event-sep-1", message);
    assert!(matches!(
        sign_event(&mut engine, &request, 10),
        SignerResponseV2::EventAccountSigned(_)
    ));
    assert!(legacy_locked(&engine));
    assert_eq!(
        engine.slot_last_successful_sign_ms(SignerKeySlot::SolanaEd25519),
        None
    );
    assert_eq!(
        v2_sign(&mut engine, &main_solana_request(&main_key, b"main"), 20),
        SignerResponseV2::Error(SignerProtocolError::SignerLocked)
    );

    // Unlocking main slot does not create or authorize event capability.
    assert!(matches!(
        UnlockTask::new().unlock(
            &mut engine,
            UnlockInput {
                slot: SignerKeySlot::SolanaEd25519,
                passphrase: pass(passphrase),
                now_ms: 30,
            },
        ),
        UnlockOutcome::Unlocked(_)
    ));
    assert_eq!(
        slot_identity(&engine, SignerKeySlot::SolanaEd25519)
            .unwrap()
            .unlock_state(),
        SignerState::Unlocked
    );
    // A main-slot request cannot substitute the event public identity.
    let event_key = SignerPublicKey::from_bytes(allocation.event_public_key().bytes());
    let spoofed_main = main_solana_request(&event_key, b"main");
    assert_eq!(
        v2_sign(&mut engine, &spoofed_main, 40),
        SignerResponseV2::Error(SignerProtocolError::ExpectedIdentityMismatch)
    );
    // The previously used event handle remains unavailable; only an explicit
    // new allocation creates a fresh independent capability.
    assert_eq!(
        sign_event(&mut engine, &request, 50),
        SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable)
    );
    let fresh = allocate(&mut engine, "bridge-event-sep-2", 60);
    let fresh_request = sign_request(&fresh, "req-sep-2", "bridge-event-sep-2", message);
    assert!(matches!(
        sign_event(&mut engine, &fresh_request, 70),
        SignerResponseV2::EventAccountSigned(_)
    ));
    // Event signing leaves main-slot successful-sign time untouched.
    assert_eq!(
        engine.slot_last_successful_sign_ms(SignerKeySlot::SolanaEd25519),
        None
    );

    // Main slot can sign only its own bound v2 request after unlock.
    let main_signed = v2_sign(&mut engine, &main_solana_request(&main_key, b"main"), 80);
    assert!(matches!(main_signed, SignerResponseV2::Signed(_)));
    assert_eq!(
        engine.slot_last_successful_sign_ms(SignerKeySlot::SolanaEd25519),
        Some(80)
    );

    // Direction 2: locking main slot does not revoke/authorize event capability.
    assert!(matches!(
        LockTask::new().lock(
            &mut engine,
            LockInput {
                target: LockTarget::Slot(SignerKeySlot::SolanaEd25519),
                now_ms: 90,
                reason: LockReason::Explicit,
            },
        ),
        LockOutcome::Locked(_)
    ));
    let third = allocate(&mut engine, "bridge-event-sep-3", 100);
    let third_request = sign_request(&third, "req-sep-3", "bridge-event-sep-3", message);
    assert!(matches!(
        sign_event(&mut engine, &third_request, 110),
        SignerResponseV2::EventAccountSigned(_)
    ));
    assert!(legacy_locked(&engine));
    assert_eq!(
        v2_sign(&mut engine, &main_solana_request(&main_key, b"main"), 120),
        SignerResponseV2::Error(SignerProtocolError::SignerLocked)
    );
}

#[test]
fn retire_expiry_and_process_end_block_signing_and_wipe_key() {
    let dir = TempDir::new("event-retire");
    let (mut engine, _) = engine_with_key(b"retire passphrase", &dir);
    let message = b"burn bytes for retirement";

    // Retire before signing blocks further signing.
    let first = allocate(&mut engine, "bridge-event-retire-1", 0);
    let retire_request = SignerRetireEventAccountRequest::new(
        SIGNER_PROTOCOL_VERSION_V2,
        first.handle().clone(),
        transfer("bridge-event-retire-1"),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        first.event_public_key().clone(),
    )
    .unwrap();
    match retire_event(&mut engine, &retire_request, 100) {
        SignerResponseV2::EventAccountRetired(retired) => assert!(retired.retired()),
        other => panic!("unexpected retire response {other:?}"),
    }
    let request = sign_request(&first, "req-retire-1", "bridge-event-retire-1", message);
    assert_eq!(
        sign_event(&mut engine, &request, 150),
        SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable)
    );
    assert!(engine.audit_events().iter().any(|event| {
        event.is_event_account()
            && event.event() == "event_account_wipe"
            && event.detail().contains("result=wiped_on_retire")
    }));
    assert!(engine.audit_events().iter().any(|event| {
        event.is_event_account()
            && event.event() == "event_account_retire"
            && event.detail().contains("result=retired")
    }));
    // Wrong binding on retirement is refused.
    let wrong_retire = SignerRetireEventAccountRequest::new(
        SIGNER_PROTOCOL_VERSION_V2,
        first.handle().clone(),
        transfer("bridge-event-other"),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        first.event_public_key().clone(),
    )
    .unwrap();
    assert_eq!(
        retire_event(&mut engine, &wrong_retire, 160),
        SignerResponseV2::Error(SignerProtocolError::EventAccountBindingMismatch)
    );
    // Retire after signing is also accepted and still forbids signing.
    let second = allocate(&mut engine, "bridge-event-retire-2", 1_000);
    let second_request = sign_request(&second, "req-retire-2", "bridge-event-retire-2", message);
    let signed: SignerEventAccountSignature =
        match sign_event(&mut engine, &second_request, 1_100) {
            SignerResponseV2::EventAccountSigned(signed) => signed,
            other => panic!("unexpected sign {other:?}"),
        };
    verify_message(second.event_public_key(), message, &signed.signature()).unwrap();
    let second_retire = SignerRetireEventAccountRequest::new(
        SIGNER_PROTOCOL_VERSION_V2,
        second.handle().clone(),
        transfer("bridge-event-retire-2"),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        second.event_public_key().clone(),
    )
    .unwrap();
    assert!(matches!(
        retire_event(&mut engine, &second_retire, 1_200),
        SignerResponseV2::EventAccountRetired(_)
    ));
    assert_eq!(
        sign_event(&mut engine, &second_request, 1_300),
        SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable)
    );

    // Capability expiry wipes any remaining key at the fixed TTL.
    let third = allocate(&mut engine, "bridge-event-retire-3", 2_000);
    let third_request = sign_request(&third, "req-retire-3", "bridge-event-retire-3", message);
    engine.tick(2_000 + 299_999);
    engine.tick(2_000 + 300_000);
    assert_eq!(
        sign_event(&mut engine, &third_request, 2_300_001),
        SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable)
    );
    assert!(engine.audit_events().iter().any(|event| {
        event.is_event_account()
            && event.event() == "event_account_wipe"
            && event.detail().contains("result=expired")
    }));
    let expired_retire = SignerRetireEventAccountRequest::new(
        SIGNER_PROTOCOL_VERSION_V2,
        third.handle().clone(),
        transfer("bridge-event-retire-3"),
        BridgeWriteStep::Burn,
        SignerChain::SolanaMainnetBeta,
        SignerEventAccountCapability::SolanaBurnEventEd25519,
        third.event_public_key().clone(),
    )
    .unwrap();
    assert_eq!(
        retire_event(&mut engine, &expired_retire, 2_300_100),
        SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable)
    );

    // Process end wipes any unspent capability key too.
    let fourth = allocate(&mut engine, "bridge-event-retire-4", 3_000);
    let fourth_request = sign_request(&fourth, "req-retire-4", "bridge-event-retire-4", message);
    assert_eq!(
        LockTask::new()
            .lock(
                &mut engine,
                LockInput {
                    target: LockTarget::AllConfigured,
                    now_ms: 3_500,
                    reason: LockReason::ProcessEnd,
                },
            )
            .terminal_state(),
        lock_flow::State::Locked
    );
    assert!(engine.audit_events().iter().any(|event| {
        event.is_event_account()
            && event.event() == "event_account_wipe"
            && event.detail().contains("result=process_end")
    }));
    assert_eq!(
        sign_event(&mut engine, &fourth_request, 3_600),
        SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable)
    );

    // Legacy v1 flow is unaffected and still reports only the Solana slot.
    let identity = v1_identity(&engine).unwrap();
    assert_eq!(identity.protocol_version(), 1);
    assert_eq!(identity.scheme(), SignatureScheme::Ed25519);
    assert_eq!(identity.state(), SignerState::Locked);
}

#[test]
fn event_capability_expiry_boundary_is_monotonic_elapsed_ttl() {
    let dir = TempDir::new("event-boundary");
    let (mut engine, _) = engine_with_key(b"boundary passphrase", &dir);
    let message = b"burn bytes for exact capability boundary";

    let before = allocate(&mut engine, "bridge-event-299999", 1_000);
    let before_request = sign_request(&before, "req-before", "bridge-event-299999", message);
    assert!(matches!(
        sign_event(&mut engine, &before_request, 1_000 + 299_999),
        SignerResponseV2::EventAccountSigned(_)
    ));

    let at = allocate(&mut engine, "bridge-event-300000", 1_000);
    let at_request = sign_request(&at, "req-at", "bridge-event-300000", message);
    assert_eq!(
        sign_event(&mut engine, &at_request, 1_000 + 300_000),
        SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable)
    );
    assert!(engine.audit_events().iter().any(|event| {
        event.is_event_account()
            && event.event() == "event_account_sign"
            && event.detail().contains("result=expired")
    }));
}

#[test]
fn event_account_handle_is_runtime_issued_and_restart_is_fail_closed() {
    let dir = TempDir::new("event-handle-runtime");
    let key = DynamicKey::generate();
    let key_path = dir.path().join("key.pem");
    write_key_file(&key_path, &key.pem(b"handle passphrase"), 0o600);
    let cfg = config(dir.path(), &key_path, key.public_key.clone(), 300);
    let mut first = SignerEngine::new(cfg.clone(), 0).unwrap();
    let first_allocation = allocate(&mut first, "bridge-handle-1", 0);
    let first_handle = first_allocation.handle().as_str().to_string();
    assert!(first_handle.starts_with("event-"));
    assert_eq!(first_handle.len(), 6 + 32);
    assert!(
        first_handle[6..]
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    );
    let second = allocate(&mut first, "bridge-handle-2", 0);
    assert_ne!(second.handle().as_str(), first_handle.as_str());
    let second_handle = second.handle().as_str().to_string();

    // Restart forgets all in-memory event handles: the old handle is
    // unavailable and a fresh allocation yields a new runtime-issued handle.
    let mut restarted = SignerEngine::new(cfg, 0).unwrap();
    let old_request = sign_request(&first_allocation, "req-old", "bridge-handle-1", b"old");
    assert_eq!(
        sign_event(&mut restarted, &old_request, 10),
        SignerResponseV2::Error(SignerProtocolError::EventAccountUnavailable)
    );
    let fresh = allocate(&mut restarted, "bridge-handle-3", 0);
    assert_ne!(fresh.handle().as_str(), first_handle.as_str());
    assert_ne!(fresh.handle().as_str(), second_handle.as_str());
    let fresh_request = sign_request(&fresh, "req-fresh", "bridge-handle-3", b"fresh");
    assert!(matches!(
        sign_event(&mut restarted, &fresh_request, 10),
        SignerResponseV2::EventAccountSigned(_)
    ));
}

#[test]
fn signer_runtime_owns_single_event_account_handle_issuer() {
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
                out.push((name, std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    let source_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect(&source_root, &mut files);
    let mut handle_calls = Vec::new();
    let mut handle_parses = Vec::new();
    for (name, text) in &files {
        let calls = text.matches("GenerateHandleTask::new().generate()").count();
        if calls > 0 {
            handle_calls.push((name.clone(), calls));
        }
        if text.contains("SignerEventAccountHandle::parse") {
            handle_parses.push(name.clone());
        }
    }
    assert_eq!(handle_calls, vec![("host_internal.rs".to_string(), 1)]);
    assert_eq!(handle_parses, vec!["host_internal.rs".to_string()]);
    let runtime = files
        .iter()
        .find(|(name, _)| name == "host_internal.rs")
        .map(|(_, text)| text)
        .expect("signer runtime helper source present");
    assert!(runtime.contains("pub(crate) struct RuntimeHandles;"));
    assert!(runtime.contains("fn allocate_event_account_handle("));
    assert!(runtime.contains("if is_reserved(&handle)"));
    let engine = files
        .iter()
        .find(|(name, _)| name == "engine.rs")
        .map(|(_, text)| text)
        .expect("engine source present");
    assert!(!engine.contains("random_event_account_handle"));
    assert!(!engine.contains("generate_event_account_key"));
    assert!(!engine.contains("GenerateHandleTask"));
    assert!(!engine.contains("SignerEventAccountHandle::parse"));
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
    assert!(engine.contains("engine.event_accounts.contains_key(candidate)"));
    assert!(!engine.contains("pub fn allocate_event_account("));
    assert!(!engine.contains("pub fn sign_event_account("));
    assert!(engine.contains("pub sign_event_flow {"));
    assert!(engine.contains("pub struct SignEventTask;"));
    assert!(engine.contains("AuthorizeEventUseTask::new().authorize_event_use("));
    assert!(engine.contains("OpenSslSignEventTask::new().sign("));
    assert!(engine.contains("pub retire_event_flow {"));
    assert!(engine.contains("pub struct RetireEventTask;"));
    assert!(engine.contains("RetireEventTask::new().retire("));
    assert!(!engine.contains("pub fn retire_event_account("));
    assert!(!engine.contains("fn tick_event_accounts"));
    assert!(!engine.contains("fn wipe_event_accounts_for_process_end"));
    assert!(!engine.contains("pub fn sign_event_account("));
    let server = files
        .iter()
        .find(|(name, _)| name == "server.rs")
        .map(|(_, text)| text)
        .expect("server source present");
    assert!(server.contains("RetireEventTask::new().retire("));
    assert!(!server.contains("engine.retire_event_account("));
}
