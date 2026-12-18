//! Deterministic Signer Host unlock-cache lifecycle tests with injected time.

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;

use kamino_agent_data::shapes::{Network, RequestId};
use kamino_agent_data::signer::{SignMessageRequest, SignerProvider, SignerResponse, SignerState};
use kamino_agent_data::write::{MessageDigest, WriteErrorCode};
use kamino_agent_host_signer::{LockReason, SignerEngine, SignerHostConfig, signer_unlock_flow};
use kamino_agent_kernel::validate_machine;
use kamino_agent_plugin_openssl_signer::{PassphraseBytes, verify_message};
use support::{DynamicKey, TempDir, config, write_key_file};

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

    assert!(engine.is_locked());
    assert_eq!(engine.state(), signer_unlock_flow::State::Locked);
    let identity = engine.identity().unwrap();
    assert_eq!(identity.state(), SignerState::Locked);
    assert_eq!(identity.provider(), SignerProvider::OpenSsl);
    assert_eq!(identity.network_supported(), &[Network::MainnetBeta]);
    assert_eq!(identity.protocol_version(), 1);

    // Locked signer returns SignerLocked without signing.
    let signed = engine.sign(&request(b"message"), 0);
    assert_eq!(signed, SignerResponse::Error(WriteErrorCode::SignerLocked));

    // Wrong passphrase keeps the signer locked and counts the failure.
    assert_eq!(
        engine.unlock(pass(b"wrong"), 10),
        kamino_agent_plugin_openssl_signer::ControlResponse::Error(WriteErrorCode::WrongPassphrase)
    );
    assert!(engine.is_locked());
    assert_eq!(engine.failed_unlock_attempts(), 1);
    assert_eq!(engine.unlocked_at_ms(), None);

    // Correct unlock at t=10s; idle deadline starts at unlock.
    assert_eq!(
        engine.unlock(pass(passphrase), 10_000),
        kamino_agent_plugin_openssl_signer::ControlResponse::Unlocked
    );
    assert_eq!(engine.state(), signer_unlock_flow::State::Unlocked);
    assert_eq!(engine.unlocked_at_ms(), Some(10_000));
    assert_eq!(engine.idle_deadline_ms(), Some(310_000));
    assert_eq!(engine.identity().unwrap().state(), SignerState::Unlocked);

    // Successful sign at t=100s resets the idle deadline.
    let signed = engine.sign(&request(b"message"), 100_000);
    let signature = match signed {
        SignerResponse::Signed(signed) => {
            assert_eq!(signed.request_id(), &RequestId("req-1".to_string()));
            assert_eq!(signed.signer_public_key(), &key.public_key);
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
        engine.sign(&bad_request, 350_000),
        SignerResponse::Error(WriteErrorCode::ContractViolation)
    );
    assert_eq!(engine.idle_deadline_ms(), Some(400_000));
    let _ = engine.identity().unwrap();
    assert_eq!(engine.idle_deadline_ms(), Some(400_000));
    assert!(!engine.tick(399_999));
    assert!(engine.tick(400_000));
    assert!(engine.is_locked());
    assert_eq!(
        engine.sign(&request(b"message"), 400_001),
        SignerResponse::Error(WriteErrorCode::SignerLocked)
    );

    // Unlock without a successful sign times out from unlock time.
    assert_eq!(
        engine.unlock(pass(passphrase), 500_000),
        kamino_agent_plugin_openssl_signer::ControlResponse::Unlocked
    );
    assert_eq!(engine.idle_deadline_ms(), Some(800_000));
    assert!(engine.tick(800_000));
    assert!(engine.is_locked());

    // Explicit lock clears cache immediately.
    assert_eq!(
        engine.unlock(pass(passphrase), 900_000),
        kamino_agent_plugin_openssl_signer::ControlResponse::Unlocked
    );
    assert_eq!(
        engine.lock(901_000, LockReason::Explicit),
        kamino_agent_plugin_openssl_signer::ControlResponse::Locked
    );
    assert!(engine.is_locked());
    assert_eq!(engine.idle_deadline_ms(), None);
    assert_eq!(
        engine.sign(&request(b"message"), 902_000),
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
            engine.unlock(pass(b"wrong"), now),
            kamino_agent_plugin_openssl_signer::ControlResponse::Error(
                WriteErrorCode::WrongPassphrase
            )
        );
        assert_eq!(engine.failed_unlock_attempts(), attempt + 1);
    }
    assert_eq!(engine.cooldown_until_ms(), Some(32_000));
    // Even the correct passphrase is rejected during cooldown without decrypting.
    assert_eq!(
        engine.unlock(pass(passphrase), 31_999),
        kamino_agent_plugin_openssl_signer::ControlResponse::Error(
            WriteErrorCode::TooManyUnlockAttempts
        )
    );
    assert!(engine.is_locked());
    // After cooldown expires a correct unlock succeeds and resets counters.
    assert_eq!(
        engine.unlock(pass(passphrase), 32_000),
        kamino_agent_plugin_openssl_signer::ControlResponse::Unlocked
    );
    assert_eq!(engine.failed_unlock_attempts(), 0);
    assert_eq!(engine.cooldown_until_ms(), None);
    let deadline = engine.idle_deadline_ms();
    let unlocked_at = engine.unlocked_at_ms();
    // Unlock while already unlocked has no key-replacement or timer-reset side effect.
    assert_eq!(
        engine.unlock(pass(b"anything-else"), 40_000),
        kamino_agent_plugin_openssl_signer::ControlResponse::Unlocked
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
        engine.unlock(pass(original), 0),
        kamino_agent_plugin_openssl_signer::ControlResponse::Unlocked
    );

    // Re-encrypt the same key with a new passphrase: snapshot changes.
    write_key_file(&key_path, &key.pem(rotated), 0o600);
    assert!(engine.tick(1_000));
    assert!(engine.is_locked());
    assert_eq!(
        engine.sign(&request(b"message"), 2_000),
        SignerResponse::Error(WriteErrorCode::SignerLocked)
    );
    assert_eq!(
        engine.unlock(pass(original), 3_000),
        kamino_agent_plugin_openssl_signer::ControlResponse::Error(WriteErrorCode::WrongPassphrase)
    );
    assert_eq!(
        engine.unlock(pass(rotated), 4_000),
        kamino_agent_plugin_openssl_signer::ControlResponse::Unlocked
    );

    // Permission drift while unlocked also locks the cache.
    fs::set_permissions(&key_path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(engine.tick(5_000));
    assert!(engine.is_locked());

    // Expected public key mismatch keeps the signer locked.
    fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600)).unwrap();
    let mismatch_cfg = config(dir.path(), &key_path, other.public_key.clone(), 300);
    let mut mismatch_engine = SignerEngine::new(mismatch_cfg, 0).unwrap();
    assert_eq!(
        mismatch_engine.unlock(pass(rotated), 0),
        kamino_agent_plugin_openssl_signer::ControlResponse::Error(
            WriteErrorCode::SignerIdentityMismatch
        )
    );
    assert!(mismatch_engine.is_locked());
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
    let sign = kamino_agent_data::write::SignerSocketPath::parse(
        dir.path().join("same.sock").to_str().unwrap(),
    )
    .unwrap();
    let same = SignerHostConfig::new(sign.clone(), sign, key_path.clone(), key.public_key.clone());
    assert_eq!(same.validate(), Err(WriteErrorCode::ContractViolation));

    // Relative key path is rejected.
    let rel_sign = kamino_agent_data::write::SignerSocketPath::parse(
        dir.path().join("s.sock").to_str().unwrap(),
    )
    .unwrap();
    let rel_control = kamino_agent_data::write::SignerSocketPath::parse(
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
