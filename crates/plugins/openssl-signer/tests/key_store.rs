//! Dynamic-key tests for encrypted PKCS#8 Ed25519 handling. All keys are
//! generated at test time in private temporary directories and removed after.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use openssl::pkey::{Id, PKey};
use openssl::sign::Verifier;
use openssl::symm::Cipher;
use uniclaviger_data::signer::SignerProvider;
use uniclaviger_data::write::{SignatureBytes, SignerPublicKey, WriteErrorCode};
use uniclaviger_kernel::validate_machine;
use uniclaviger_openssl_signer::{
    DestroyKeyInput, DestroyKeyTask, HardenTask, InspectKeyTask, KeyFileSnapshot,
    MIN_OPENSSL_NUMBER, PassphraseBytes, ProbeInput, ProbeTask, SignMessageOutcome,
    SignMessageTask, UnlockPrimaryTask, destroy_key_flow, harden_flow, inspect_key_flow,
    probe_flow, sign_message_flow, unlock_primary_flow, unlock_secondary_flow, verify_message,
};

fn unlock_primary(
    path: &Path,
    expected_public_key: &SignerPublicKey,
    passphrase: &mut PassphraseBytes,
) -> Result<uniclaviger_openssl_signer::UnlockedKey, WriteErrorCode> {
    UnlockPrimaryTask::new()
        .unlock(path, expected_public_key, passphrase)
        .into_result()
}

fn inspect_snapshot(path: &Path) -> Result<KeyFileSnapshot, WriteErrorCode> {
    InspectKeyTask::new().inspect(path).into_result()
}

fn probe(
    input: ProbeInput,
) -> Result<uniclaviger_openssl_signer::OpenSslCapabilities, WriteErrorCode> {
    ProbeTask::new().probe(input).into_result()
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "uniclaviger-openssl-signer-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        let mut builder = fs::DirBuilder::new();
        builder.mode(0o700);
        builder.create(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

struct DynamicKey {
    pem: Vec<u8>,
    public_key: SignerPublicKey,
}

fn generate_key(passphrase: &[u8]) -> DynamicKey {
    let key = PKey::generate_ed25519().unwrap();
    let pem = key
        .private_key_to_pem_pkcs8_passphrase(Cipher::aes_256_cbc(), passphrase)
        .unwrap();
    assert!(
        pem.windows(32)
            .any(|window| window == b"-----BEGIN ENCRYPTED PRIVATE KEY"),
        "test key must be encrypted PKCS#8 PEM"
    );
    let raw: [u8; 32] = key.raw_public_key().unwrap().try_into().unwrap();
    DynamicKey {
        pem,
        public_key: SignerPublicKey::from_bytes(raw),
    }
}

fn write_file(dir: &Path, name: &str, bytes: &[u8], mode: u32) -> PathBuf {
    let path = dir.join(name);
    let mut file = fs::File::create(&path).unwrap();
    file.write_all(bytes).unwrap();
    file.sync_all().unwrap();
    drop(file);
    fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
    path
}

#[test]
fn correct_passphrase_unlocks_signs_and_zeroizes_passphrase() {
    let dir = TempDir::new();
    let passphrase = b"correct dynamic passphrase 42";
    let key = generate_key(passphrase);
    let path = write_file(dir.path(), "key.pem", &key.pem, 0o600);

    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    let unlocked = unlock_primary(&path, &key.public_key, &mut pass).unwrap();
    assert!(pass.is_empty());
    assert_eq!(pass.len(), 0);
    assert_eq!(unlocked.public_key(), &key.public_key);
    assert_eq!(unlocked.snapshot(), &inspect_snapshot(&path).unwrap());

    let message = b"unsigned solana message bytes";
    let signature = SignMessageTask::new()
        .sign(&unlocked, message)
        .into_result()
        .unwrap();
    assert_eq!(signature.bytes().len(), 64);
    verify_message(&key.public_key, message, &signature).unwrap();
    assert_eq!(
        verify_message(&key.public_key, b"other message", &signature),
        Err(WriteErrorCode::SignerDenied)
    );
    let mut tampered = signature.bytes();
    tampered[0] ^= 0x55;
    assert_eq!(
        verify_message(
            &key.public_key,
            message,
            &SignatureBytes::from_bytes(tampered)
        ),
        Err(WriteErrorCode::SignerDenied)
    );

    // Independent OpenSSL verification of the same raw signature.
    let public = PKey::public_key_from_raw_bytes(&key.public_key.bytes(), Id::ED25519).unwrap();
    let mut verifier = Verifier::new_without_digest(&public).unwrap();
    assert!(
        verifier
            .verify_oneshot(&signature.bytes(), message)
            .unwrap()
    );

    // Oversized or empty message input fails closed through the SignMessage operation.
    let empty = SignMessageTask::new().sign(&unlocked, &[]);
    assert_eq!(
        empty,
        SignMessageOutcome::Rejected(WriteErrorCode::SignerDenied)
    );
    assert_eq!(empty.terminal_state(), sign_message_flow::State::Rejected);
    let oversized = SignMessageTask::new().sign(&unlocked, &vec![1u8; 2_000]);
    assert_eq!(
        oversized,
        SignMessageOutcome::Rejected(WriteErrorCode::SignerDenied)
    );
    assert_eq!(sign_message_flow::SPEC.open.len(), 0);
    assert_eq!(validate_machine(&sign_message_flow::SPEC), Ok(()));
    assert_eq!(
        sign_message_flow::State::Requested.step(sign_message_flow::Event::Signed),
        None
    );
    assert_eq!(
        sign_message_flow::State::Signing.step(sign_message_flow::Event::Start),
        None
    );

    // Locking destroys the cached key through the single operation machine.
    assert_eq!(
        DestroyKeyTask::new()
            .destroy(DestroyKeyInput::Primary(unlocked))
            .terminal_state(),
        destroy_key_flow::State::Destroyed
    );
}

#[test]
fn wrong_passphrase_and_malformed_pem_fail_closed() {
    let dir = TempDir::new();
    let passphrase = b"right passphrase";
    let key = generate_key(passphrase);
    let path = write_file(dir.path(), "key.pem", &key.pem, 0o600);

    let mut wrong = PassphraseBytes::from_bytes(b"wrong passphrase").unwrap();
    assert_eq!(
        unlock_primary(&path, &key.public_key, &mut wrong).err(),
        Some(WriteErrorCode::WrongPassphrase)
    );
    assert!(wrong.is_empty());

    // Unencrypted PKCS#8 private key is rejected before decryption.
    let plain = PKey::generate_ed25519().unwrap();
    let plain_pem = plain.private_key_to_pem_pkcs8().unwrap();
    let plain_path = write_file(dir.path(), "plain.pem", &plain_pem, 0o600);
    let mut pass = PassphraseBytes::from_bytes(b"any").unwrap();
    assert_eq!(
        unlock_primary(&plain_path, &key.public_key, &mut pass).err(),
        Some(WriteErrorCode::KeyUnreadable)
    );
    assert!(pass.is_empty());

    // Non-Ed25519 keys are rejected.
    let x25519 = PKey::generate_x25519().unwrap();
    let x_pem = x25519
        .private_key_to_pem_pkcs8_passphrase(Cipher::aes_256_cbc(), passphrase)
        .unwrap();
    let x_raw: [u8; 32] = x25519.raw_public_key().unwrap().try_into().unwrap();
    let x_pub = SignerPublicKey::from_bytes(x_raw);
    let x_path = write_file(dir.path(), "x25519.pem", &x_pem, 0o600);
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_primary(&x_path, &x_pub, &mut pass).err(),
        Some(WriteErrorCode::KeyUnreadable)
    );

    // Multiple PEM blocks.
    let mut doubled = key.pem.clone();
    doubled.extend_from_slice(&key.pem);
    let doubled_path = write_file(dir.path(), "double.pem", &doubled, 0o600);
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_primary(&doubled_path, &key.public_key, &mut pass).err(),
        Some(WriteErrorCode::KeyUnreadable)
    );

    // Garbage, truncated and corrupt base64.
    let corrupt_paths = [
        write_file(dir.path(), "garbage.pem", b"not a pem file", 0o600),
        write_file(
            dir.path(),
            "truncated.pem",
            &key.pem[..key.pem.len() - 40],
            0o600,
        ),
        write_file(
            dir.path(),
            "bad64.pem",
            b"-----BEGIN ENCRYPTED PRIVATE KEY-----\n!!!!\n-----END ENCRYPTED PRIVATE KEY-----\n",
            0o600,
        ),
    ];
    for corrupt in &corrupt_paths {
        let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
        assert_eq!(
            unlock_primary(corrupt, &key.public_key, &mut pass).err(),
            Some(WriteErrorCode::KeyUnreadable)
        );
        assert!(pass.is_empty());
    }
}

#[test]
fn wrong_expected_public_key_keeps_key_locked() {
    let dir = TempDir::new();
    let key = generate_key(b"passphrase one");
    let other = generate_key(b"passphrase two");
    let path = write_file(dir.path(), "key.pem", &key.pem, 0o600);
    let mut pass = PassphraseBytes::from_bytes(b"passphrase one").unwrap();
    assert_eq!(
        unlock_primary(&path, &other.public_key, &mut pass).err(),
        Some(WriteErrorCode::SignerIdentityMismatch)
    );
    assert!(pass.is_empty());
    // Public key mismatch must not yield a signing key even if retried.
    assert!(unlock_primary(&path, &other.public_key, &mut pass).is_err());
}

#[test]
fn file_permissions_symlink_and_missing_files_are_rejected() {
    let dir = TempDir::new();
    let key = generate_key(b"passphrase");
    let path = write_file(dir.path(), "key.pem", &key.pem, 0o600);

    // Group/other readable key is rejected.
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    let mut pass = PassphraseBytes::from_bytes(b"passphrase").unwrap();
    assert_eq!(
        unlock_primary(&path, &key.public_key, &mut pass).err(),
        Some(WriteErrorCode::KeyPermissionRejected)
    );
    assert_eq!(
        inspect_snapshot(&path).err(),
        Some(WriteErrorCode::KeyPermissionRejected)
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();

    // Symlink is rejected even when targeting a valid key.
    let link = dir.path().join("link.pem");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    let mut pass = PassphraseBytes::from_bytes(b"passphrase").unwrap();
    assert_eq!(
        unlock_primary(&link, &key.public_key, &mut pass).err(),
        Some(WriteErrorCode::KeyPermissionRejected)
    );

    // Parent directory with group/other permissions is rejected.
    let loose_dir = dir.path().join("loose");
    let mut builder = fs::DirBuilder::new();
    builder.mode(0o755);
    builder.create(&loose_dir).unwrap();
    fs::set_permissions(&loose_dir, fs::Permissions::from_mode(0o755)).unwrap();
    let loose_key = write_file(&loose_dir, "key.pem", &key.pem, 0o600);
    let mut pass = PassphraseBytes::from_bytes(b"passphrase").unwrap();
    assert_eq!(
        unlock_primary(&loose_key, &key.public_key, &mut pass).err(),
        Some(WriteErrorCode::KeyPermissionRejected)
    );

    // Directory passed as key path is rejected.
    let mut pass = PassphraseBytes::from_bytes(b"passphrase").unwrap();
    assert_eq!(
        unlock_primary(dir.path(), &key.public_key, &mut pass).err(),
        Some(WriteErrorCode::KeyPermissionRejected)
    );

    // Missing key file is unreadable.
    let missing = dir.path().join("missing.pem");
    let mut pass = PassphraseBytes::from_bytes(b"passphrase").unwrap();
    assert_eq!(
        unlock_primary(&missing, &key.public_key, &mut pass).err(),
        Some(WriteErrorCode::KeyUnreadable)
    );
}

#[test]
fn key_file_snapshot_changes_when_file_is_replaced_or_modified() {
    let dir = TempDir::new();
    let key = generate_key(b"old passphrase");
    let path = write_file(dir.path(), "key.pem", &key.pem, 0o600);
    let before = inspect_snapshot(&path).unwrap();

    let replacement = generate_key(b"new passphrase longer");
    fs::write(&path, &replacement.pem).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    let after = inspect_snapshot(&path).unwrap();
    assert_ne!(before, after);

    // Permission changes are also visible as an inspection failure.
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    assert_eq!(
        inspect_snapshot(&path).err(),
        Some(WriteErrorCode::KeyPermissionRejected)
    );
}

#[test]
fn passphrase_buffer_redacts_and_zeroizes() {
    assert!(PassphraseBytes::from_bytes(b"").is_err());
    assert!(PassphraseBytes::from_bytes(&vec![b'a'; 1_025]).is_err());
    assert!(PassphraseBytes::from_bytes(b"has\0nul").is_err());

    let mut pass = PassphraseBytes::from_bytes(b"super-secret-passphrase").unwrap();
    let debug = format!("{pass:?}");
    let display = format!("{pass}");
    assert!(!debug.contains("super-secret-passphrase"));
    assert!(debug.contains("redacted"));
    assert!(!display.contains("super-secret-passphrase"));
    pass.zeroize_now();
    assert!(pass.is_empty());
    assert!(pass.as_bytes().is_empty());
}

#[test]
fn openssl_probe_and_provider_pre_reserve_fail_closed() {
    let capabilities = probe(ProbeInput::Actual).unwrap();
    assert_eq!(capabilities.provider(), SignerProvider::OpenSsl);
    assert!(capabilities.version_number() >= MIN_OPENSSL_NUMBER);

    assert_eq!(
        probe(ProbeInput::with_ed25519(MIN_OPENSSL_NUMBER - 1, true)).err(),
        Some(WriteErrorCode::OpenSslUnsupported)
    );
    assert_eq!(
        probe(ProbeInput::with_ed25519(MIN_OPENSSL_NUMBER, false)).err(),
        Some(WriteErrorCode::OpenSslUnsupported)
    );
    assert!(probe(ProbeInput::with_ed25519(MIN_OPENSSL_NUMBER, true)).is_ok());
    assert_eq!(validate_machine(&probe_flow::SPEC), Ok(()));
    assert!(probe_flow::SPEC.open.is_empty());
    assert_eq!(validate_machine(&harden_flow::SPEC), Ok(()));
    assert!(harden_flow::SPEC.open.is_empty());
    assert_eq!(validate_machine(&inspect_key_flow::SPEC), Ok(()));
    assert!(inspect_key_flow::SPEC.open.is_empty());
    assert_eq!(validate_machine(&unlock_primary_flow::SPEC), Ok(()));
    assert!(unlock_primary_flow::SPEC.open.is_empty());
    assert_eq!(validate_machine(&unlock_secondary_flow::SPEC), Ok(()));
    assert!(unlock_secondary_flow::SPEC.open.is_empty());
    assert_eq!(validate_machine(&destroy_key_flow::SPEC), Ok(()));
    assert!(destroy_key_flow::SPEC.open.is_empty());

    HardenTask::new().harden().into_result().unwrap();

    // Reserved hardware provider round-trip remains representable in data.
    assert_eq!(SignerProvider::Hardware.as_str(), "hardware");
}
