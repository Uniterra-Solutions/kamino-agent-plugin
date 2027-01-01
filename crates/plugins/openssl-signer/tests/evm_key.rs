//! Dynamic-key tests for encrypted PKCS#8 secp256k1 (EVM ECDSA) handling and
//! independent public vectors. All keys are generated at test time in private
//! temporary directories and removed after.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use openssl::bn::{BigNum, BigNumContext};
use openssl::ec::{EcGroup, EcKey, EcPoint, PointConversionForm};
use openssl::ecdsa::EcdsaSig;
use openssl::nid::Nid;
use openssl::pkey::{PKey, Private};
use openssl::symm::Cipher;
use uniclaviger_data::signer::{EvmAddress, EvmPublicKey, EvmSignature};
use uniclaviger_data::write::{MessageDigest, SignerPublicKey, WriteErrorCode};
use uniclaviger_kernel::validate_machine;
use uniclaviger_openssl_signer::{
    InspectKeyTask, KeyFileSnapshot, MIN_OPENSSL_NUMBER, PassphraseBytes, ProbeInput, ProbeTask,
    SignDigestOutcome, SignDigestTask, UnlockPrimaryTask, UnlockSecondaryTask, UnlockedEvmKey,
    UnlockedKey, evm_address_from_public_key, sign_digest_flow, verify_evm_digest,
};

fn unlock_primary(
    path: &Path,
    expected_public_key: &SignerPublicKey,
    passphrase: &mut PassphraseBytes,
) -> Result<UnlockedKey, WriteErrorCode> {
    UnlockPrimaryTask::new()
        .unlock(path, expected_public_key, passphrase)
        .into_result()
}

fn unlock_secondary(
    path: &Path,
    expected_public_key: &EvmPublicKey,
    expected_address: &EvmAddress,
    passphrase: &mut PassphraseBytes,
) -> Result<UnlockedEvmKey, WriteErrorCode> {
    UnlockSecondaryTask::new()
        .unlock(path, expected_public_key, expected_address, passphrase)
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

const SECP256K1_ORDER_HEX: &str =
    "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEBAAEDCE6AF48A03BBFD25E8CD0364141";

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "uniclaviger-openssl-signer-evm-{}-{}",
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

struct DynamicEvmKey {
    pem: Vec<u8>,
    public_key: EvmPublicKey,
    address: EvmAddress,
}

fn secp256k1_group() -> EcGroup {
    EcGroup::from_curve_name(Nid::SECP256K1).unwrap()
}

fn evm_identity_from_ec_key(key: &EcKey<Private>) -> (EvmPublicKey, EvmAddress) {
    let group = secp256k1_group();
    let mut ctx = BigNumContext::new().unwrap();
    let raw = key
        .public_key()
        .to_bytes(&group, PointConversionForm::UNCOMPRESSED, &mut ctx)
        .unwrap();
    assert_eq!(raw.len(), 65);
    assert_eq!(raw[0], 0x04);
    let public_key = EvmPublicKey::from_bytes(raw[1..].try_into().unwrap()).unwrap();
    let address = evm_address_from_public_key(&public_key).unwrap();
    (public_key, address)
}

fn encrypted_pem(key: &EcKey<Private>, passphrase: &[u8]) -> Vec<u8> {
    let pkey = PKey::from_ec_key(key.clone()).unwrap();
    let pem = pkey
        .private_key_to_pem_pkcs8_passphrase(Cipher::aes_256_cbc(), passphrase)
        .unwrap();
    assert!(
        pem.windows(32)
            .any(|window| window == b"-----BEGIN ENCRYPTED PRIVATE KEY"),
        "test key must be encrypted PKCS#8 PEM"
    );
    pem
}

fn generate_evm_key(passphrase: &[u8]) -> DynamicEvmKey {
    let group = secp256k1_group();
    let key = EcKey::generate(&group).unwrap();
    let (public_key, address) = evm_identity_from_ec_key(&key);
    let pem = encrypted_pem(&key, passphrase);
    DynamicEvmKey {
        pem,
        public_key,
        address,
    }
}

fn deterministic_private_one_key() -> EcKey<Private> {
    let group = secp256k1_group();
    let private = BigNum::from_u32(1).unwrap();
    EcKey::from_private_components(&group, &private, group.generator_opt().unwrap()).unwrap()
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

fn verify_with_independent_openssl(
    public_key: &EvmPublicKey,
    digest: &MessageDigest,
    signature: &EvmSignature,
) {
    let group = secp256k1_group();
    let mut ctx = BigNumContext::new().unwrap();
    let mut raw = Vec::with_capacity(65);
    raw.push(0x04);
    raw.extend_from_slice(&public_key.bytes());
    let point = EcPoint::from_bytes(&group, &raw, &mut ctx).unwrap();
    let ec_key = EcKey::from_public_key(&group, &point).unwrap();
    ec_key.check_key().unwrap();
    let r = BigNum::from_slice(&signature.r()).unwrap();
    let s = BigNum::from_slice(&signature.s()).unwrap();
    let ecdsa = EcdsaSig::from_private_components(r, s).unwrap();
    assert!(ecdsa.verify(&digest.bytes(), &ec_key).unwrap());
}

#[test]
fn known_public_vector_address_and_signature_verify() {
    // Well-known secp256k1 private key 1 public key and Ethereum address.
    let public_key = EvmPublicKey::parse(
        "0x79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798\
         483ada7726a3c4655da4fbfc0e1108a8fd17b448a68554199c47d08ffb10d4b8",
    )
    .unwrap();
    let address = EvmAddress::parse("0x7e5f4552091a69125d5dfcb7b8c2659029395bdf").unwrap();
    assert_eq!(evm_address_from_public_key(&public_key).unwrap(), address);

    // Independent vector computed outside this crate (pure integer secp256k1
    // arithmetic) over SHA-256("uniclaviger-evm-signer-vector").
    let digest = MessageDigest::parse_hex(
        "26356f41223693092dcca4f8f5711042e105b9c50500976b57f1a57ed239dd8e",
    )
    .unwrap();
    let signature = EvmSignature::parse_hex(
        "0x72588cf4bc7fb52a68d5c81b83643a96a881acfd9359d268bf675c0173b46920\
         6746d4143aba859e2d3c78f1a131c50cdd067f0c9507aedbc3e78ba069352dcd1b",
    )
    .unwrap();
    verify_evm_digest(&public_key, &address, &digest, &signature).unwrap();
    verify_with_independent_openssl(&public_key, &digest, &signature);

    // Wrong digest is rejected.
    let wrong_digest = MessageDigest::from_bytes([0x11; 32]);
    assert_eq!(
        verify_evm_digest(&public_key, &address, &wrong_digest, &signature),
        Err(WriteErrorCode::SignerDenied)
    );

    // Wrong expected address is rejected as identity mismatch.
    let other_address = EvmAddress::parse("0x2b5ad5c4795c026514f8317c7a215e218dccd6cf").unwrap();
    assert_eq!(
        verify_evm_digest(&public_key, &other_address, &digest, &signature),
        Err(WriteErrorCode::SignerIdentityMismatch)
    );

    // A different public key with the original expected address is rejected.
    let other_public_key = EvmPublicKey::parse(
        "0x79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798\
         483ada7726a3c4655da4fbfc0e1108a8fd17b448a68554199c47d08ffb10d4b9",
    );
    if let Ok(other_public_key) = other_public_key {
        assert_eq!(
            verify_evm_digest(&other_public_key, &address, &digest, &signature),
            Err(WriteErrorCode::SignerIdentityMismatch)
        );
    }

    // Tampered signature bytes are rejected.
    let mut tampered = signature.bytes();
    tampered[0] ^= 0x01;
    assert_eq!(
        verify_evm_digest(
            &public_key,
            &address,
            &digest,
            &EvmSignature::from_bytes(tampered).unwrap()
        ),
        Err(WriteErrorCode::SignerDenied)
    );

    // High-S equivalent signature is rejected (Ethereum requires low-S).
    let order = BigNum::from_hex_str(SECP256K1_ORDER_HEX).unwrap();
    let s = BigNum::from_slice(&signature.s()).unwrap();
    let high_s = &order - &s;
    let high_s_bytes: [u8; 32] = high_s.to_vec_padded(32).unwrap().try_into().unwrap();
    let high_signature = EvmSignature::new(signature.r(), high_s_bytes, signature.v()).unwrap();
    assert_eq!(
        verify_evm_digest(&public_key, &address, &digest, &high_signature),
        Err(WriteErrorCode::SignerDenied)
    );

    // Deterministic private key 1 unlocks with the expected identity only.
    let dir = TempDir::new();
    let key = deterministic_private_one_key();
    let pem = encrypted_pem(&key, b"vector passphrase");
    let path = write_file(dir.path(), "evm.pem", &pem, 0o600);
    let mut pass = PassphraseBytes::from_bytes(b"vector passphrase").unwrap();
    let unlocked = unlock_secondary(&path, &public_key, &address, &mut pass).unwrap();
    assert!(pass.is_empty());
    assert_eq!(unlocked.public_key(), &public_key);
    assert_eq!(unlocked.address(), &address);

    let signed = SignDigestTask::new()
        .sign(&unlocked, &digest)
        .into_result()
        .unwrap();
    verify_evm_digest(&public_key, &address, &digest, &signed).unwrap();
    verify_with_independent_openssl(&public_key, &digest, &signed);

    let mut wrong_address_pass = PassphraseBytes::from_bytes(b"vector passphrase").unwrap();
    assert_eq!(
        unlock_secondary(&path, &public_key, &other_address, &mut wrong_address_pass).err(),
        Some(WriteErrorCode::SignerIdentityMismatch)
    );
    assert!(wrong_address_pass.is_empty());
}

#[test]
fn correct_passphrase_unlocks_evm_signs_verifies_and_zeroizes() {
    let dir = TempDir::new();
    let passphrase = b"correct evm dynamic passphrase 42";
    let key = generate_evm_key(passphrase);
    let path = write_file(dir.path(), "evm.pem", &key.pem, 0o600);

    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    let unlocked = unlock_secondary(&path, &key.public_key, &key.address, &mut pass).unwrap();
    assert!(pass.is_empty());
    assert_eq!(pass.len(), 0);
    assert_eq!(unlocked.public_key(), &key.public_key);
    assert_eq!(unlocked.address(), &key.address);
    assert_eq!(unlocked.snapshot(), &inspect_snapshot(&path).unwrap());
    assert!(!format!("{unlocked:?}").contains("PRIVATE KEY"));

    let digest = MessageDigest::from_bytes([0x5a; 32]);
    let signature = SignDigestTask::new()
        .sign(&unlocked, &digest)
        .into_result()
        .unwrap();
    assert!(matches!(signature.v(), 27 | 28));
    assert_eq!(signature.bytes().len(), 65);
    verify_evm_digest(&key.public_key, &key.address, &digest, &signature).unwrap();
    verify_with_independent_openssl(&key.public_key, &digest, &signature);

    // A second independent signature over the same digest is also valid and
    // canonical low-S.
    let second = SignDigestTask::new()
        .sign(&unlocked, &digest)
        .into_result()
        .unwrap();
    verify_evm_digest(&key.public_key, &key.address, &digest, &second).unwrap();
    verify_with_independent_openssl(&key.public_key, &digest, &second);

    // Wrong digest, wrong expected identity and tampered signature all reject.
    let other_digest = MessageDigest::from_bytes([0x5b; 32]);
    assert_eq!(
        verify_evm_digest(&key.public_key, &key.address, &other_digest, &signature),
        Err(WriteErrorCode::SignerDenied)
    );
    let other = generate_evm_key(b"other key passphrase");
    assert_eq!(
        verify_evm_digest(&key.public_key, &other.address, &digest, &signature),
        Err(WriteErrorCode::SignerIdentityMismatch)
    );
    assert_eq!(
        verify_evm_digest(&other.public_key, &key.address, &digest, &signature),
        Err(WriteErrorCode::SignerIdentityMismatch)
    );
    let mut tampered = signature.bytes();
    tampered[64] = if signature.v() == 27 { 28 } else { 27 };
    assert_eq!(
        verify_evm_digest(
            &key.public_key,
            &key.address,
            &digest,
            &EvmSignature::from_bytes(tampered).unwrap()
        ),
        Err(WriteErrorCode::SignerDenied)
    );

    // Wrong expected public key or address at unlock stays locked and zeroizes.
    let mut wrong_key_pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_secondary(&path, &other.public_key, &key.address, &mut wrong_key_pass).err(),
        Some(WriteErrorCode::SignerIdentityMismatch)
    );
    assert!(wrong_key_pass.is_empty());

    let mut wrong_addr_pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_secondary(&path, &key.public_key, &other.address, &mut wrong_addr_pass).err(),
        Some(WriteErrorCode::SignerIdentityMismatch)
    );
    assert!(wrong_addr_pass.is_empty());
}

#[test]
fn plaintext_unencrypted_and_wrong_type_keys_rejected() {
    let dir = TempDir::new();
    let passphrase = b"evm type passphrase";
    let key = generate_evm_key(passphrase);
    let evm_path = write_file(dir.path(), "evm.pem", &key.pem, 0o600);

    // Plaintext/unencrypted PKCS#8 EC key is rejected before decryption.
    let plain_ec = PKey::from_ec_key(deterministic_private_one_key()).unwrap();
    let plain_pem = plain_ec.private_key_to_pem_pkcs8().unwrap();
    let plain_path = write_file(dir.path(), "plain.pem", &plain_pem, 0o600);
    let mut pass = PassphraseBytes::from_bytes(b"any").unwrap();
    assert_eq!(
        unlock_secondary(&plain_path, &key.public_key, &key.address, &mut pass).err(),
        Some(WriteErrorCode::KeyUnreadable)
    );
    assert!(pass.is_empty());

    // Ed25519 encrypted key is rejected by the EVM unlock path.
    let ed = PKey::generate_ed25519().unwrap();
    let ed_pem = ed
        .private_key_to_pem_pkcs8_passphrase(Cipher::aes_256_cbc(), passphrase)
        .unwrap();
    let ed_raw: [u8; 32] = ed.raw_public_key().unwrap().try_into().unwrap();
    let ed_path = write_file(dir.path(), "ed25519.pem", &ed_pem, 0o600);
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_secondary(&ed_path, &key.public_key, &key.address, &mut pass).err(),
        Some(WriteErrorCode::KeyUnreadable)
    );
    assert!(pass.is_empty());

    // The legacy Ed25519 unlock path rejects the secp256k1 key file.
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_primary(&evm_path, &SignerPublicKey::from_bytes(ed_raw), &mut pass).err(),
        Some(WriteErrorCode::KeyUnreadable)
    );
    assert!(pass.is_empty());

    // Wrong curve (P-256) is rejected by the EVM unlock path.
    let p256_group = EcGroup::from_curve_name(Nid::X9_62_PRIME256V1).unwrap();
    let p256 = EcKey::generate(&p256_group).unwrap();
    let p256_pem = encrypted_pem(&p256, passphrase);
    let p256_path = write_file(dir.path(), "p256.pem", &p256_pem, 0o600);
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_secondary(&p256_path, &key.public_key, &key.address, &mut pass).err(),
        Some(WriteErrorCode::KeyUnreadable)
    );
    assert!(pass.is_empty());

    // X25519 encrypted key is rejected as a non-EC key type.
    let x = PKey::generate_x25519().unwrap();
    let x_pem = x
        .private_key_to_pem_pkcs8_passphrase(Cipher::aes_256_cbc(), passphrase)
        .unwrap();
    let x_path = write_file(dir.path(), "x25519.pem", &x_pem, 0o600);
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_secondary(&x_path, &key.public_key, &key.address, &mut pass).err(),
        Some(WriteErrorCode::KeyUnreadable)
    );
    assert!(pass.is_empty());

    // Wrong passphrase, malformed PEM, multiple blocks and truncated files.
    let mut wrong = PassphraseBytes::from_bytes(b"wrong passphrase").unwrap();
    assert_eq!(
        unlock_secondary(&evm_path, &key.public_key, &key.address, &mut wrong).err(),
        Some(WriteErrorCode::WrongPassphrase)
    );
    assert!(wrong.is_empty());

    let mut doubled = key.pem.clone();
    doubled.extend_from_slice(&key.pem);
    let doubled_path = write_file(dir.path(), "double.pem", &doubled, 0o600);
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_secondary(&doubled_path, &key.public_key, &key.address, &mut pass).err(),
        Some(WriteErrorCode::KeyUnreadable)
    );
    assert!(pass.is_empty());

    let mut truncated = key.pem.clone();
    truncated.truncate(truncated.len() - 40);
    let truncated_path = write_file(dir.path(), "truncated.pem", &truncated, 0o600);
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_secondary(&truncated_path, &key.public_key, &key.address, &mut pass).err(),
        Some(WriteErrorCode::KeyUnreadable)
    );
    assert!(pass.is_empty());

    // Garbage and non-UTF-8 data.
    let garbage_path = write_file(dir.path(), "garbage.pem", b"not a pem file", 0o600);
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_secondary(&garbage_path, &key.public_key, &key.address, &mut pass).err(),
        Some(WriteErrorCode::KeyUnreadable)
    );
    assert!(pass.is_empty());
}

#[test]
fn permissions_symlinks_owner_parent_size_and_snapshots() {
    let dir = TempDir::new();
    let passphrase = b"snapshot passphrase";
    let key = generate_evm_key(passphrase);
    let path = write_file(dir.path(), "evm.pem", &key.pem, 0o600);

    // Group/other readable key is rejected.
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_secondary(&path, &key.public_key, &key.address, &mut pass).err(),
        Some(WriteErrorCode::KeyPermissionRejected)
    );
    assert!(pass.is_empty());
    assert_eq!(
        inspect_snapshot(&path).err(),
        Some(WriteErrorCode::KeyPermissionRejected)
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();

    // Symlink is rejected even targeting a valid key.
    let link = dir.path().join("link.pem");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_secondary(&link, &key.public_key, &key.address, &mut pass).err(),
        Some(WriteErrorCode::KeyPermissionRejected)
    );
    assert!(pass.is_empty());

    // Parent directory with group/other permissions is rejected.
    let loose_dir = dir.path().join("loose");
    let mut builder = fs::DirBuilder::new();
    builder.mode(0o755);
    builder.create(&loose_dir).unwrap();
    fs::set_permissions(&loose_dir, fs::Permissions::from_mode(0o755)).unwrap();
    let loose_key = write_file(&loose_dir, "evm.pem", &key.pem, 0o600);
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_secondary(&loose_key, &key.public_key, &key.address, &mut pass).err(),
        Some(WriteErrorCode::KeyPermissionRejected)
    );
    assert!(pass.is_empty());

    // Directory passed as key path and missing file are rejected.
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_secondary(dir.path(), &key.public_key, &key.address, &mut pass).err(),
        Some(WriteErrorCode::KeyPermissionRejected)
    );
    assert!(pass.is_empty());
    let missing = dir.path().join("missing.pem");
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_secondary(&missing, &key.public_key, &key.address, &mut pass).err(),
        Some(WriteErrorCode::KeyUnreadable)
    );
    assert!(pass.is_empty());

    // Zero-length and oversized files are rejected.
    let empty_path = write_file(dir.path(), "empty.pem", b"", 0o600);
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_secondary(&empty_path, &key.public_key, &key.address, &mut pass).err(),
        Some(WriteErrorCode::KeyUnreadable)
    );
    assert!(pass.is_empty());
    let oversized = vec![b'A'; 64 * 1024 + 1];
    let oversized_path = write_file(dir.path(), "big.pem", &oversized, 0o600);
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    assert_eq!(
        unlock_secondary(&oversized_path, &key.public_key, &key.address, &mut pass).err(),
        Some(WriteErrorCode::KeyUnreadable)
    );
    assert!(pass.is_empty());

    // Snapshot changes detect permission, inode, size and mtime changes.
    let mut pass = PassphraseBytes::from_bytes(passphrase).unwrap();
    let unlocked = unlock_secondary(&path, &key.public_key, &key.address, &mut pass).unwrap();
    let baseline = unlocked.snapshot().clone();
    assert_eq!(inspect_snapshot(&path).unwrap(), baseline);

    // mtime-only change.
    let original_modified = fs::metadata(&path).unwrap().modified().unwrap();
    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(original_modified + Duration::from_secs(60))
        .unwrap();
    drop(file);
    let after_mtime = inspect_snapshot(&path).unwrap();
    assert_ne!(baseline, after_mtime);

    // Size change with a valid trailing newline.
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    file.write_all(b"\n").unwrap();
    file.sync_all().unwrap();
    drop(file);
    let after_size = inspect_snapshot(&path).unwrap();
    assert_ne!(after_mtime, after_size);

    // Inode change via atomic replacement.
    let replacement = generate_evm_key(b"replacement passphrase");
    let replacement_path = write_file(dir.path(), "replacement.pem", &replacement.pem, 0o600);
    let old_ino = fs::metadata(&path).unwrap().ino();
    fs::rename(&replacement_path, &path).unwrap();
    let new_ino = fs::metadata(&path).unwrap().ino();
    assert_ne!(old_ino, new_ino);
    let after_inode = inspect_snapshot(&path).unwrap();
    assert_ne!(after_size, after_inode);
    assert_ne!(baseline, after_inode);

    // Permission change is an inspection failure (caller clears the key).
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    assert_eq!(
        inspect_snapshot(&path).err(),
        Some(WriteErrorCode::KeyPermissionRejected)
    );
    drop(unlocked);
}

#[test]
fn probe_reports_secp256k1_and_ed25519_behaviour_is_unchanged() {
    let capabilities = probe(ProbeInput::Actual).unwrap();
    assert_eq!(
        capabilities.provider(),
        uniclaviger_data::signer::SignerProvider::OpenSsl
    );
    assert!(capabilities.version_number() >= MIN_OPENSSL_NUMBER);
    assert!(capabilities.secp256k1_supported());

    // Legacy probe keeps its old signature; it does not claim secp256k1.
    let legacy = probe(ProbeInput::with_ed25519(MIN_OPENSSL_NUMBER, true)).unwrap();
    assert!(!legacy.secp256k1_supported());
    assert_eq!(
        probe(ProbeInput::with_ed25519(MIN_OPENSSL_NUMBER - 1, true)).err(),
        Some(WriteErrorCode::OpenSslUnsupported)
    );
    assert_eq!(
        probe(ProbeInput::with_ed25519(MIN_OPENSSL_NUMBER, false)).err(),
        Some(WriteErrorCode::OpenSslUnsupported)
    );

    // Additive capability probe: missing Ed25519 fails closed; missing
    // secp256k1 is reported and leaves Ed25519 available.
    assert!(
        probe(ProbeInput::with_algorithms(MIN_OPENSSL_NUMBER, true, true))
            .unwrap()
            .secp256k1_supported()
    );
    let evm_unavailable =
        probe(ProbeInput::with_algorithms(MIN_OPENSSL_NUMBER, true, false)).unwrap();
    assert!(!evm_unavailable.secp256k1_supported());
    assert_eq!(
        probe(ProbeInput::with_algorithms(
            MIN_OPENSSL_NUMBER - 1,
            true,
            true
        ))
        .err(),
        Some(WriteErrorCode::OpenSslUnsupported)
    );
    assert_eq!(
        probe(ProbeInput::with_algorithms(MIN_OPENSSL_NUMBER, false, true)).err(),
        Some(WriteErrorCode::OpenSslUnsupported)
    );
    assert_eq!(validate_machine(&sign_digest_flow::SPEC), Ok(()));
    assert!(sign_digest_flow::SPEC.open.is_empty());
    assert_eq!(
        sign_digest_flow::State::Requested.step(sign_digest_flow::Event::Signed),
        None
    );
    assert_eq!(
        sign_digest_flow::State::Signing.step(sign_digest_flow::Event::Start),
        None
    );
    assert_eq!(
        SignDigestOutcome::Rejected(WriteErrorCode::SignerDenied).terminal_state(),
        sign_digest_flow::State::Rejected
    );
}
