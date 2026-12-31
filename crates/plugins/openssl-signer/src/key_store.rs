//! Encrypted PKCS#8 Ed25519 key validation, EVP decryption, signing and
//! key-file permission checks. Only the Signer Host links this module.

use std::cmp::Ordering;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::Path;

use openssl::bn::{BigNum, BigNumContext};
use openssl::ec::{EcGroup, EcKey, EcPoint, PointConversionForm};
use openssl::ecdsa::EcdsaSig;
use openssl::error::ErrorStack;
use openssl::nid::Nid;
use openssl::pkey::{Id, PKey, Private};
use openssl::sign::{Signer, Verifier};

use uniclaviger_data::signer::{EvmAddress, EvmPublicKey, EvmSignature};
use uniclaviger_data::write::{
    MAX_TRANSACTION_BYTES, MessageDigest, SignatureBytes, SignerPublicKey, WriteErrorCode,
};
use zeroize::Zeroize;

/// Maximum encrypted key file size accepted from disk.
pub const MAX_KEY_FILE_BYTES: u64 = 64 * 1024;

const PEM_BEGIN: &str = "-----BEGIN ENCRYPTED PRIVATE KEY-----";
const PEM_END: &str = "-----END ENCRYPTED PRIVATE KEY-----";

#[cfg(any(target_os = "macos", target_os = "ios"))]
const O_NOFOLLOW: i32 = 0x0100;
#[cfg(target_os = "linux")]
const O_NOFOLLOW: i32 = 0o400000;
#[cfg(all(
    unix,
    not(any(target_os = "macos", target_os = "ios", target_os = "linux"))
))]
const O_NOFOLLOW: i32 = 0;

#[cfg(unix)]
unsafe extern "C" {
    fn geteuid() -> u32;
}

#[cfg(unix)]
fn effective_uid() -> u32 {
    unsafe { geteuid() }
}

/// Metadata snapshot of the encrypted key file used to detect replacement or
/// modification while unlocked. Contains no key material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyFileSnapshot {
    dev: u64,
    ino: u64,
    size: u64,
    mtime_sec: i64,
    mtime_nsec: i64,
    ctime_sec: i64,
    ctime_nsec: i64,
    mode: u32,
    uid: u32,
    nlink: u64,
}

/// Best-effort key file permission and type inspection. Never reads key bytes.
pub(crate) fn inspect_key_file(path: &Path) -> Result<KeyFileSnapshot, WriteErrorCode> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;

        let metadata = fs::symlink_metadata(path).map_err(|_| WriteErrorCode::KeyUnreadable)?;
        let file_type = metadata.file_type();
        if file_type.is_symlink() || !file_type.is_file() {
            return Err(WriteErrorCode::KeyPermissionRejected);
        }
        let uid = effective_uid();
        if metadata.uid() != uid || metadata.mode() & 0o077 != 0 {
            return Err(WriteErrorCode::KeyPermissionRejected);
        }
        let parent = path.parent().ok_or(WriteErrorCode::KeyPermissionRejected)?;
        if parent.as_os_str().is_empty() {
            return Err(WriteErrorCode::KeyPermissionRejected);
        }
        let parent_metadata =
            fs::symlink_metadata(parent).map_err(|_| WriteErrorCode::KeyPermissionRejected)?;
        if parent_metadata.file_type().is_symlink()
            || !parent_metadata.file_type().is_dir()
            || parent_metadata.uid() != uid
            || parent_metadata.mode() & 0o077 != 0
        {
            return Err(WriteErrorCode::KeyPermissionRejected);
        }
        Ok(KeyFileSnapshot {
            dev: metadata.dev(),
            ino: metadata.ino(),
            size: metadata.size(),
            mtime_sec: metadata.mtime(),
            mtime_nsec: metadata.mtime_nsec(),
            ctime_sec: metadata.ctime(),
            ctime_nsec: metadata.ctime_nsec(),
            mode: metadata.mode(),
            uid: metadata.uid(),
            nlink: metadata.nlink(),
        })
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Err(WriteErrorCode::OpenSslUnavailable)
    }
}

/// Read the encrypted key file after checking it is a regular, owner-only file
/// in an owner-only directory. Refuses symlinks and oversized files.
pub(crate) fn read_key_file(path: &Path) -> Result<(Vec<u8>, KeyFileSnapshot), WriteErrorCode> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};

        let snapshot = inspect_key_file(path)?;
        let mut options = OpenOptions::new();
        options.read(true).custom_flags(O_NOFOLLOW);
        let mut file: File = options.open(path).map_err(|error| match error.kind() {
            std::io::ErrorKind::PermissionDenied => WriteErrorCode::KeyPermissionRejected,
            _ => WriteErrorCode::KeyUnreadable,
        })?;
        let metadata = file.metadata().map_err(|_| WriteErrorCode::KeyUnreadable)?;
        let uid = effective_uid();
        if !metadata.file_type().is_file() || metadata.uid() != uid || metadata.mode() & 0o077 != 0
        {
            return Err(WriteErrorCode::KeyPermissionRejected);
        }
        if metadata.len() == 0 || metadata.len() > MAX_KEY_FILE_BYTES {
            return Err(WriteErrorCode::KeyUnreadable);
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        let mut limited = (&mut file).take(MAX_KEY_FILE_BYTES + 1);
        limited
            .read_to_end(&mut bytes)
            .map_err(|_| WriteErrorCode::KeyUnreadable)?;
        if bytes.is_empty() || bytes.len() as u64 > MAX_KEY_FILE_BYTES {
            bytes.zeroize();
            return Err(WriteErrorCode::KeyUnreadable);
        }
        Ok((bytes, snapshot))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Err(WriteErrorCode::OpenSslUnavailable)
    }
}

/// Reject anything except exactly one PEM `ENCRYPTED PRIVATE KEY` block.
pub(crate) fn validate_encrypted_pkcs8_pem(pem: &[u8]) -> Result<(), WriteErrorCode> {
    if pem.is_empty() || pem.len() as u64 > MAX_KEY_FILE_BYTES {
        return Err(WriteErrorCode::KeyUnreadable);
    }
    let text = std::str::from_utf8(pem).map_err(|_| WriteErrorCode::KeyUnreadable)?;
    let mut saw_begin = false;
    let mut saw_end = false;
    let mut body_len = 0usize;
    let mut last_body_line_empty = true;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            if saw_begin && saw_end {
                // Trailing whitespace/blank lines are allowed.
                continue;
            }
            if saw_begin && !saw_end {
                last_body_line_empty = true;
            }
            continue;
        }
        if line == PEM_BEGIN {
            if saw_begin || saw_end {
                return Err(WriteErrorCode::KeyUnreadable);
            }
            saw_begin = true;
            continue;
        }
        if line == PEM_END {
            if !saw_begin || saw_end {
                return Err(WriteErrorCode::KeyUnreadable);
            }
            saw_end = true;
            continue;
        }
        if line.contains("-----BEGIN")
            || line.contains("-----END")
            || line.starts_with("Proc-Type:")
            || line.starts_with("DEK-Info:")
        {
            return Err(WriteErrorCode::KeyUnreadable);
        }
        if !saw_begin || saw_end {
            return Err(WriteErrorCode::KeyUnreadable);
        }
        if line.bytes().any(
            |byte| !matches!(byte, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'+' | b'/' | b'='),
        ) {
            return Err(WriteErrorCode::KeyUnreadable);
        }
        body_len += line.len();
        last_body_line_empty = false;
    }
    if !saw_begin
        || !saw_end
        || body_len == 0
        || !body_len.is_multiple_of(4)
        || last_body_line_empty
    {
        return Err(WriteErrorCode::KeyUnreadable);
    }
    Ok(())
}

fn classify_decrypt_error(stack: &ErrorStack) -> WriteErrorCode {
    let mut combined = String::new();
    for error in stack.errors() {
        if let Some(reason) = error.reason() {
            combined.push_str(&reason.to_ascii_lowercase());
            combined.push(' ');
        }
    }
    let looks_structural = combined.contains("wrong tag")
        || combined.contains("asn1")
        || combined.contains("decode")
        || combined.contains("header")
        || combined.contains("no start line")
        || combined.contains("not enough data")
        || combined.contains("bad base64");
    if looks_structural {
        WriteErrorCode::KeyUnreadable
    } else {
        WriteErrorCode::WrongPassphrase
    }
}

fn decrypt_private_key(pem: &[u8], passphrase: &[u8]) -> Result<PKey<Private>, WriteErrorCode> {
    validate_encrypted_pkcs8_pem(pem)?;
    if passphrase.is_empty() || passphrase.contains(&0) {
        // Never pass a NUL to the OpenSSL passphrase helper, which would panic.
        return Err(WriteErrorCode::WrongPassphrase);
    }
    PKey::private_key_from_pem_passphrase(pem, passphrase)
        .map_err(|stack| classify_decrypt_error(&stack))
}

fn derive_public_key(key: &PKey<Private>) -> Result<SignerPublicKey, WriteErrorCode> {
    if key.id() != Id::ED25519 {
        return Err(WriteErrorCode::KeyUnreadable);
    }
    let raw = key
        .raw_public_key()
        .map_err(|_| WriteErrorCode::KeyUnreadable)?;
    let bytes: [u8; 32] = raw.try_into().map_err(|_| WriteErrorCode::KeyUnreadable)?;
    Ok(SignerPublicKey::from_bytes(bytes))
}

/// Opaque unlocked Ed25519 key cached only in Signer Host memory. It never
/// exposes private key bytes or a serialization API.
pub struct UnlockedKey {
    key: PKey<Private>,
    public_key: SignerPublicKey,
    snapshot: KeyFileSnapshot,
}

impl UnlockedKey {
    pub fn public_key(&self) -> &SignerPublicKey {
        &self.public_key
    }

    pub fn snapshot(&self) -> &KeyFileSnapshot {
        &self.snapshot
    }

    /// Consume and drop the cached key so OpenSSL frees its private material.
    pub fn wipe(self) {
        drop(self);
    }
}

/// One-shot Ed25519 provider call over the complete unsigned message bytes.
/// Only the closed `SignMessage` operation in `task.rs` invokes this.
pub(crate) fn sign_ed25519_bytes(
    key: &UnlockedKey,
    message: &[u8],
) -> Result<SignatureBytes, WriteErrorCode> {
    if message.is_empty() || message.len() > MAX_TRANSACTION_BYTES {
        return Err(WriteErrorCode::SignerDenied);
    }
    let mut signer =
        Signer::new_without_digest(&key.key).map_err(|_| WriteErrorCode::SignerUnavailable)?;
    let signature = signer
        .sign_oneshot_to_vec(message)
        .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    let bytes: [u8; 64] = signature
        .as_slice()
        .try_into()
        .map_err(|_| WriteErrorCode::SignerDenied)?;
    Ok(SignatureBytes::from_bytes(bytes))
}

impl fmt::Debug for UnlockedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnlockedKey")
            .field("public_key", &self.public_key)
            .field("snapshot", &self.snapshot)
            .finish_non_exhaustive()
    }
}

pub(crate) fn decrypt_ed25519_key(
    pem: &[u8],
    passphrase: &[u8],
) -> Result<(PKey<Private>, SignerPublicKey), WriteErrorCode> {
    let key = decrypt_private_key(pem, passphrase)?;
    let public_key = derive_public_key(&key)?;
    Ok((key, public_key))
}

pub(crate) fn install_unlocked_key(
    key: PKey<Private>,
    public_key: SignerPublicKey,
    snapshot: KeyFileSnapshot,
) -> UnlockedKey {
    UnlockedKey {
        key,
        public_key,
        snapshot,
    }
}

/// Verify one Ed25519 signature over the complete message bytes.
pub(crate) fn verify_message_bytes(
    public_key: &SignerPublicKey,
    message: &[u8],
    signature: &SignatureBytes,
) -> Result<(), WriteErrorCode> {
    if message.is_empty() || message.len() > MAX_TRANSACTION_BYTES {
        return Err(WriteErrorCode::SignerDenied);
    }
    let key = PKey::public_key_from_raw_bytes(&public_key.bytes(), Id::ED25519)
        .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    let mut verifier =
        Verifier::new_without_digest(&key).map_err(|_| WriteErrorCode::SignerUnavailable)?;
    let valid = verifier
        .verify_oneshot(&signature.bytes(), message)
        .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    if valid {
        Ok(())
    } else {
        Err(WriteErrorCode::SignerDenied)
    }
}

// ---------------------------------------------------------------------------
// EVM (secp256k1) key handling and ECDSA signing
// ---------------------------------------------------------------------------

const SECP256K1_PRIME_HEX: &str =
    "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEFFFFFC2F";

const KECCAK_ROUND_CONSTANTS: [u64; 24] = [
    0x0000_0000_0000_0001,
    0x0000_0000_0000_8082,
    0x8000_0000_0000_808a,
    0x8000_0000_8000_8000,
    0x0000_0000_0000_808b,
    0x0000_0000_8000_0001,
    0x8000_0000_8000_8081,
    0x8000_0000_0000_8009,
    0x0000_0000_0000_008a,
    0x0000_0000_0000_0088,
    0x0000_0000_8000_8009,
    0x0000_0000_8000_000a,
    0x0000_0000_8000_808b,
    0x8000_0000_0000_008b,
    0x8000_0000_0000_8089,
    0x8000_0000_0000_8003,
    0x8000_0000_0000_8002,
    0x8000_0000_0000_0080,
    0x0000_0000_0000_800a,
    0x8000_0000_8000_000a,
    0x8000_0000_8000_8081,
    0x8000_0000_0000_8080,
    0x0000_0000_8000_0001,
    0x8000_0000_8000_8008,
];

const KECCAK_ROTATION_OFFSETS: [u32; 25] = [
    0, 1, 62, 28, 27, //
    36, 44, 6, 55, 20, //
    3, 10, 43, 25, 39, //
    41, 45, 15, 21, 8, //
    18, 2, 61, 56, 14,
];

fn keccak_f1600(state: &mut [u64; 25]) {
    for &round_constant in &KECCAK_ROUND_CONSTANTS {
        let mut c = [0u64; 5];
        for x in 0..5 {
            c[x] = state[x] ^ state[x + 5] ^ state[x + 10] ^ state[x + 15] ^ state[x + 20];
        }
        let mut d = [0u64; 5];
        for x in 0..5 {
            d[x] = c[(x + 4) % 5] ^ c[(x + 1) % 5].rotate_left(1);
        }
        for x in 0..5 {
            for y in 0..5 {
                state[x + 5 * y] ^= d[x];
            }
        }
        let mut b = [0u64; 25];
        for x in 0..5 {
            for y in 0..5 {
                let index = x + 5 * y;
                let new_x = y;
                let new_y = (2 * x + 3 * y) % 5;
                b[new_x + 5 * new_y] = state[index].rotate_left(KECCAK_ROTATION_OFFSETS[index]);
            }
        }
        for x in 0..5 {
            for y in 0..5 {
                let index = x + 5 * y;
                state[index] = b[index] ^ ((!b[(x + 1) % 5 + 5 * y]) & b[(x + 2) % 5 + 5 * y]);
            }
        }
        state[0] ^= round_constant;
    }
}

/// Ethereum Keccak-256 (original Keccak padding `0x01`, not NIST SHA3-256).
fn keccak256(data: &[u8]) -> [u8; 32] {
    const RATE_BYTES: usize = 136;
    let mut state = [0u64; 25];
    let mut chunks = data.chunks_exact(RATE_BYTES);
    for chunk in &mut chunks {
        for (index, byte) in chunk.iter().enumerate() {
            state[index / 8] ^= (*byte as u64) << (8 * (index % 8));
        }
        keccak_f1600(&mut state);
    }
    let remainder = chunks.remainder();
    let mut block = [0u8; RATE_BYTES];
    block[..remainder.len()].copy_from_slice(remainder);
    block[remainder.len()] ^= 0x01;
    block[RATE_BYTES - 1] ^= 0x80;
    for (index, byte) in block.iter().enumerate() {
        state[index / 8] ^= (*byte as u64) << (8 * (index % 8));
    }
    keccak_f1600(&mut state);
    let mut output = [0u8; 32];
    for (index, byte) in output.iter_mut().enumerate() {
        *byte = ((state[index / 8] >> (8 * (index % 8))) & 0xff) as u8;
    }
    output
}

fn secp256k1_group() -> Result<EcGroup, WriteErrorCode> {
    EcGroup::from_curve_name(Nid::SECP256K1).map_err(|_| WriteErrorCode::OpenSslUnsupported)
}

/// Derive the canonical EVM address (last 20 bytes of Keccak-256 of the
/// uncompressed public key coordinates) for a public key.
pub(crate) fn evm_address_from_public_key_bytes(
    public_key: &EvmPublicKey,
) -> Result<EvmAddress, WriteErrorCode> {
    let digest = keccak256(&public_key.bytes());
    let mut address_bytes = [0u8; 20];
    address_bytes.copy_from_slice(&digest[12..]);
    EvmAddress::from_bytes(address_bytes).map_err(|_| WriteErrorCode::SignerDenied)
}

/// Capability probe for OpenSSL secp256k1 key generation and ECDSA sign/verify.
pub(crate) fn probe_secp256k1() -> bool {
    let Ok(group) = secp256k1_group() else {
        return false;
    };
    let Ok(key) = EcKey::generate(&group) else {
        return false;
    };
    if key.check_key().is_err() {
        return false;
    }
    let Ok(mut ctx) = BigNumContext::new() else {
        return false;
    };
    let Ok(public_bytes) =
        key.public_key()
            .to_bytes(&group, PointConversionForm::UNCOMPRESSED, &mut ctx)
    else {
        return false;
    };
    if public_bytes.len() != 65 || public_bytes[0] != 0x04 {
        return false;
    }
    let digest = [0x42u8; 32];
    let Ok(signature) = EcdsaSig::sign(&digest, &key) else {
        return false;
    };
    matches!(signature.verify(&digest, &key), Ok(true))
}

fn derive_evm_identity(key: &EcKey<Private>) -> Result<(EvmPublicKey, EvmAddress), WriteErrorCode> {
    if key.group().curve_name() != Some(Nid::SECP256K1) {
        return Err(WriteErrorCode::KeyUnreadable);
    }
    let mut ctx = BigNumContext::new().map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let public_bytes = key
        .public_key()
        .to_bytes(key.group(), PointConversionForm::UNCOMPRESSED, &mut ctx)
        .map_err(|_| WriteErrorCode::KeyUnreadable)?;
    if public_bytes.len() != 65 || public_bytes[0] != 0x04 {
        return Err(WriteErrorCode::KeyUnreadable);
    }
    let coordinates: [u8; 64] = public_bytes[1..]
        .try_into()
        .map_err(|_| WriteErrorCode::KeyUnreadable)?;
    let public_key =
        EvmPublicKey::from_bytes(coordinates).map_err(|_| WriteErrorCode::KeyUnreadable)?;
    let address = evm_address_from_public_key_bytes(&public_key)?;
    Ok((public_key, address))
}

fn bn_new() -> Result<BigNum, WriteErrorCode> {
    BigNum::new().map_err(|_| WriteErrorCode::OpenSslUnavailable)
}

fn bn_from_slice(bytes: &[u8]) -> Result<BigNum, WriteErrorCode> {
    BigNum::from_slice(bytes).map_err(|_| WriteErrorCode::OpenSslUnavailable)
}

fn recover_secp256k1_public_key(
    group: &EcGroup,
    digest: &[u8; 32],
    r: &[u8; 32],
    s: &[u8; 32],
    recid: u8,
) -> Result<EcPoint, WriteErrorCode> {
    if recid > 1 {
        return Err(WriteErrorCode::SignerDenied);
    }
    let mut ctx = BigNumContext::new().map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let mut n = bn_new()?;
    group
        .order(&mut n, &mut ctx)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let p = BigNum::from_hex_str(SECP256K1_PRIME_HEX)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let r_bn = bn_from_slice(r)?;
    let s_bn = bn_from_slice(s)?;
    let zero = BigNum::from_u32(0).map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let one = BigNum::from_u32(1).map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    if r_bn.num_bits() == 0
        || s_bn.num_bits() == 0
        || r_bn.ucmp(&n) != Ordering::Less
        || s_bn.ucmp(&n) != Ordering::Less
    {
        return Err(WriteErrorCode::SignerDenied);
    }

    // Ethereum `v` encodes only the y parity of R with x = r. The
    // astronomically rare x = r + n case has no v in {27, 28} and fails closed.
    let mut x = bn_new()?;
    x.checked_add(&r_bn, &zero)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    if x.ucmp(&p) != Ordering::Less {
        return Err(WriteErrorCode::SignerDenied);
    }

    // Curve y^2 = x^3 + 7 (mod p); p == 3 (mod 4) so sqrt = rhs^((p+1)/4).
    let mut x_squared = bn_new()?;
    x_squared
        .mod_sqr(&x, &p, &mut ctx)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let mut x_cubed = bn_new()?;
    x_cubed
        .mod_mul(&x_squared, &x, &p, &mut ctx)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let seven = BigNum::from_u32(7).map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let mut rhs = bn_new()?;
    rhs.mod_add(&x_cubed, &seven, &p, &mut ctx)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let mut p_plus_one = bn_new()?;
    p_plus_one
        .checked_add(&p, &one)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let mut exponent = bn_new()?;
    exponent
        .rshift(&p_plus_one, 2)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let mut y = bn_new()?;
    y.mod_exp(&rhs, &exponent, &p, &mut ctx)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let mut y_squared = bn_new()?;
    y_squared
        .mod_sqr(&y, &p, &mut ctx)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    if y_squared.ucmp(&rhs) != Ordering::Equal {
        return Err(WriteErrorCode::SignerDenied);
    }
    let want_odd = recid & 1 == 1;
    if y.is_odd() != want_odd {
        let mut flipped = bn_new()?;
        flipped
            .checked_sub(&p, &y)
            .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
        y = flipped;
    }

    let mut point = EcPoint::new(group).map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    point
        .set_affine_coordinates_gfp(group, &x, &y, &mut ctx)
        .map_err(|_| WriteErrorCode::SignerDenied)?;

    // Q = r^-1 * (s*R - z*G) = (r^-1*s)R + (r^-1*(-z))G.
    let digest_bn = bn_from_slice(digest)?;
    let mut z_mod = bn_new()?;
    z_mod
        .nnmod(&digest_bn, &n, &mut ctx)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let mut neg_z = bn_new()?;
    neg_z
        .mod_sub(&zero, &z_mod, &n, &mut ctx)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let mut r_inverse = bn_new()?;
    r_inverse
        .mod_inverse(&r_bn, &n, &mut ctx)
        .map_err(|_| WriteErrorCode::SignerDenied)?;
    let mut point_coefficient = bn_new()?;
    point_coefficient
        .mod_mul(&s_bn, &r_inverse, &n, &mut ctx)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let mut generator_coefficient = bn_new()?;
    generator_coefficient
        .mod_mul(&neg_z, &r_inverse, &n, &mut ctx)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let mut recovered = EcPoint::new(group).map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    recovered
        .mul_full(
            group,
            &generator_coefficient,
            &point,
            &point_coefficient,
            &mut ctx,
        )
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    if recovered.is_infinity(group) {
        return Err(WriteErrorCode::SignerDenied);
    }
    Ok(recovered)
}

fn sign_secp256k1_digest(
    key: &EcKey<Private>,
    public_key: &EvmPublicKey,
    digest: &[u8; 32],
) -> Result<EvmSignature, WriteErrorCode> {
    let group = secp256k1_group()?;
    if key.group().curve_name() != Some(Nid::SECP256K1) {
        return Err(WriteErrorCode::SignerDenied);
    }
    let signature = EcdsaSig::sign(digest, key).map_err(|_| WriteErrorCode::SignerUnavailable)?;
    let mut ctx = BigNumContext::new().map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let mut order = bn_new()?;
    group
        .order(&mut order, &mut ctx)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let r_bn = signature
        .r()
        .to_owned()
        .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    let mut s_bn = signature
        .s()
        .to_owned()
        .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    if r_bn.num_bits() == 0
        || s_bn.num_bits() == 0
        || r_bn.ucmp(&order) != Ordering::Less
        || s_bn.ucmp(&order) != Ordering::Less
    {
        return Err(WriteErrorCode::SignerDenied);
    }
    // Ethereum requires canonical low-S signatures (EIP-2).
    let mut half_order = bn_new()?;
    half_order
        .rshift1(&order)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    if s_bn.ucmp(&half_order) == Ordering::Greater {
        let mut flipped = bn_new()?;
        flipped
            .checked_sub(&order, &s_bn)
            .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
        s_bn = flipped;
    }
    let r_vec = r_bn
        .to_vec_padded(32)
        .map_err(|_| WriteErrorCode::SignerDenied)?;
    let s_vec = s_bn
        .to_vec_padded(32)
        .map_err(|_| WriteErrorCode::SignerDenied)?;
    let r: [u8; 32] = r_vec.try_into().map_err(|_| WriteErrorCode::SignerDenied)?;
    let s: [u8; 32] = s_vec.try_into().map_err(|_| WriteErrorCode::SignerDenied)?;
    for recid in 0u8..=1 {
        let Ok(recovered) = recover_secp256k1_public_key(&group, digest, &r, &s, recid) else {
            continue;
        };
        let Ok(encoded) = recovered.to_bytes(&group, PointConversionForm::UNCOMPRESSED, &mut ctx)
        else {
            continue;
        };
        if encoded.len() == 65 && encoded[0] == 0x04 && encoded[1..] == public_key.bytes()[..] {
            return EvmSignature::new(r, s, 27 + recid).map_err(|_| WriteErrorCode::SignerDenied);
        }
    }
    Err(WriteErrorCode::SignerDenied)
}

fn verify_secp256k1_digest(
    public_key: &EvmPublicKey,
    address: &EvmAddress,
    digest: &[u8; 32],
    signature: &EvmSignature,
) -> Result<(), WriteErrorCode> {
    let group = secp256k1_group()?;
    let derived_address = evm_address_from_public_key_bytes(public_key)?;
    if derived_address != *address {
        return Err(WriteErrorCode::SignerIdentityMismatch);
    }
    let mut ctx = BigNumContext::new().map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let mut uncompressed = Vec::with_capacity(65);
    uncompressed.push(0x04);
    uncompressed.extend_from_slice(&public_key.bytes());
    let point = EcPoint::from_bytes(&group, &uncompressed, &mut ctx)
        .map_err(|_| WriteErrorCode::SignerDenied)?;
    let ec_key =
        EcKey::from_public_key(&group, &point).map_err(|_| WriteErrorCode::SignerDenied)?;
    ec_key
        .check_key()
        .map_err(|_| WriteErrorCode::SignerDenied)?;

    let mut order = bn_new()?;
    group
        .order(&mut order, &mut ctx)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let r = signature.r();
    let s = signature.s();
    let r_bn = bn_from_slice(&r)?;
    let s_bn = bn_from_slice(&s)?;
    if r_bn.num_bits() == 0
        || s_bn.num_bits() == 0
        || r_bn.ucmp(&order) != Ordering::Less
        || s_bn.ucmp(&order) != Ordering::Less
    {
        return Err(WriteErrorCode::SignerDenied);
    }
    let mut half_order = bn_new()?;
    half_order
        .rshift1(&order)
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    if s_bn.ucmp(&half_order) == Ordering::Greater {
        return Err(WriteErrorCode::SignerDenied);
    }
    let s_for_recovery = s_bn
        .to_owned()
        .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    let ecdsa_signature =
        EcdsaSig::from_private_components(r_bn, s_bn).map_err(|_| WriteErrorCode::SignerDenied)?;
    let valid = ecdsa_signature
        .verify(digest, &ec_key)
        .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    if !valid {
        return Err(WriteErrorCode::SignerDenied);
    }
    let s_bytes = s_for_recovery
        .to_vec_padded(32)
        .map_err(|_| WriteErrorCode::SignerDenied)?;
    let s_arr: [u8; 32] = s_bytes
        .try_into()
        .map_err(|_| WriteErrorCode::SignerDenied)?;
    let recid = signature
        .v()
        .checked_sub(27)
        .filter(|value| *value <= 1)
        .ok_or(WriteErrorCode::SignerDenied)?;
    let recovered = recover_secp256k1_public_key(&group, digest, &r, &s_arr, recid)?;
    let encoded = recovered
        .to_bytes(&group, PointConversionForm::UNCOMPRESSED, &mut ctx)
        .map_err(|_| WriteErrorCode::SignerDenied)?;
    if encoded.len() != 65 || encoded[0] != 0x04 || encoded[1..] != public_key.bytes()[..] {
        return Err(WriteErrorCode::SignerDenied);
    }
    Ok(())
}

/// Opaque one-time Ed25519 key pair generated inside Signer Host memory for
/// one controlled ephemeral Solana CCTP event account. It exists only in
/// process memory, has no serialization or file path, never exposes key bytes
/// and is simply dropped/wiped by its owner after the single use. It is
/// deliberately distinct from [`UnlockedKey`] and is not an unlockable slot.
pub struct EphemeralEventKey {
    key: PKey<Private>,
    public_key: SignerPublicKey,
}

impl EphemeralEventKey {
    pub fn public_key(&self) -> &SignerPublicKey {
        &self.public_key
    }

    /// Consume and drop the key so OpenSSL frees its private material at the
    /// call site.
    pub fn wipe(self) {
        drop(self);
    }
}

/// One-shot ephemeral Ed25519 provider call over the complete unsigned Solana
/// transaction message bytes. Only the task helper in `task.rs` invokes this.
pub(crate) fn sign_ephemeral_event_bytes(
    key: &EphemeralEventKey,
    message: &[u8],
) -> Result<SignatureBytes, WriteErrorCode> {
    if message.is_empty() || message.len() > MAX_TRANSACTION_BYTES {
        return Err(WriteErrorCode::SignerDenied);
    }
    let mut signer =
        Signer::new_without_digest(&key.key).map_err(|_| WriteErrorCode::SignerUnavailable)?;
    let signature = signer
        .sign_oneshot_to_vec(message)
        .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    let bytes: [u8; 64] = signature
        .as_slice()
        .try_into()
        .map_err(|_| WriteErrorCode::SignerDenied)?;
    Ok(SignatureBytes::from_bytes(bytes))
}

impl fmt::Debug for EphemeralEventKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EphemeralEventKey")
            .field("public_key", &self.public_key)
            .finish_non_exhaustive()
    }
}

pub(crate) fn generate_ephemeral_event_key() -> Result<EphemeralEventKey, WriteErrorCode> {
    // OpenSSL PKey::generate_ed25519 uses the library CSPRNG.
    let key = PKey::generate_ed25519().map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    if key.id() != Id::ED25519 {
        return Err(WriteErrorCode::OpenSslUnavailable);
    }
    let raw = key
        .raw_public_key()
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let bytes: [u8; 32] = raw
        .try_into()
        .map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let public_key = SignerPublicKey::from_bytes(bytes);
    Ok(EphemeralEventKey { key, public_key })
}

pub(crate) fn random_event_account_handle() -> Result<String, WriteErrorCode> {
    let mut bytes = [0u8; 16];
    openssl::rand::rand_bytes(&mut bytes).map_err(|_| WriteErrorCode::OpenSslUnavailable)?;
    let mut out = String::with_capacity(6 + 32);
    out.push_str("event-");
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    Ok(out)
}

/// Opaque unlocked secp256k1 key cached only in Signer Host memory. It is
/// deliberately distinct from [`UnlockedKey`] so one slot's key can never be
/// used to sign for the other slot. It never exposes private key bytes or a
/// serialization API.
pub struct UnlockedEvmKey {
    key: EcKey<Private>,
    public_key: EvmPublicKey,
    address: EvmAddress,
    snapshot: KeyFileSnapshot,
}

impl UnlockedEvmKey {
    pub fn public_key(&self) -> &EvmPublicKey {
        &self.public_key
    }

    pub fn address(&self) -> &EvmAddress {
        &self.address
    }

    pub fn snapshot(&self) -> &KeyFileSnapshot {
        &self.snapshot
    }

    /// Consume and drop the cached key so OpenSSL frees its private material.
    pub fn wipe(self) {
        drop(self);
    }
}

/// One-shot ECDSA provider call over a 32-byte digest, encoded as Ethereum
/// canonical low-S `r||s||v` with `v` in {27, 28}. Only the closed
/// `SignDigest` operation in `task.rs` invokes this.
pub(crate) fn sign_evm_digest_bytes(
    key: &UnlockedEvmKey,
    digest: &MessageDigest,
) -> Result<EvmSignature, WriteErrorCode> {
    sign_secp256k1_digest(&key.key, &key.public_key, &digest.bytes())
}

impl fmt::Debug for UnlockedEvmKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnlockedEvmKey")
            .field("public_key", &self.public_key)
            .field("address", &self.address)
            .field("snapshot", &self.snapshot)
            .finish_non_exhaustive()
    }
}

pub(crate) fn decrypt_evm_key(
    pem: &[u8],
    passphrase: &[u8],
) -> Result<(EcKey<Private>, EvmPublicKey, EvmAddress), WriteErrorCode> {
    let pkey = decrypt_private_key(pem, passphrase)?;
    if pkey.id() != Id::EC {
        drop(pkey);
        return Err(WriteErrorCode::KeyUnreadable);
    }
    let ec_key: EcKey<Private> = pkey.ec_key().map_err(|_| WriteErrorCode::KeyUnreadable)?;
    drop(pkey);
    let (public_key, address) = derive_evm_identity(&ec_key)?;
    Ok((ec_key, public_key, address))
}

pub(crate) fn install_unlocked_evm_key(
    key: EcKey<Private>,
    public_key: EvmPublicKey,
    address: EvmAddress,
    snapshot: KeyFileSnapshot,
) -> UnlockedEvmKey {
    UnlockedEvmKey {
        key,
        public_key,
        address,
        snapshot,
    }
}

pub(crate) fn verify_evm_digest_bytes(
    public_key: &EvmPublicKey,
    address: &EvmAddress,
    digest: &MessageDigest,
    signature: &EvmSignature,
) -> Result<(), WriteErrorCode> {
    verify_secp256k1_digest(public_key, address, &digest.bytes(), signature)
}
