//! Encrypted PKCS#8 Ed25519 key validation, EVP decryption, signing and
//! key-file permission checks. Only the Signer Host links this module.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::Path;

use openssl::error::ErrorStack;
use openssl::pkey::{Id, PKey, Private};
use openssl::sign::{Signer, Verifier};

use kamino_agent_data::write::{
    MAX_TRANSACTION_BYTES, SignatureBytes, SignerPublicKey, WriteErrorCode,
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

    /// One-shot Ed25519 raw sign over the complete unsigned message bytes.
    pub fn sign_message(&self, message: &[u8]) -> Result<SignatureBytes, WriteErrorCode> {
        if message.is_empty() || message.len() > MAX_TRANSACTION_BYTES {
            return Err(WriteErrorCode::SignerDenied);
        }
        let mut signer =
            Signer::new_without_digest(&self.key).map_err(|_| WriteErrorCode::SignerUnavailable)?;
        let signature = signer
            .sign_oneshot_to_vec(message)
            .map_err(|_| WriteErrorCode::SignerUnavailable)?;
        let bytes: [u8; 64] = signature
            .as_slice()
            .try_into()
            .map_err(|_| WriteErrorCode::SignerDenied)?;
        Ok(SignatureBytes::from_bytes(bytes))
    }
}

impl fmt::Debug for UnlockedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnlockedKey")
            .field("public_key", &self.public_key)
            .field("snapshot", &self.snapshot)
            .finish_non_exhaustive()
    }
}

pub(crate) fn unlock_key_file(
    path: &Path,
    expected_public_key: &SignerPublicKey,
    passphrase: &[u8],
) -> Result<UnlockedKey, WriteErrorCode> {
    let (pem, snapshot) = read_key_file(path)?;
    let key = decrypt_private_key(&pem, passphrase)?;
    let public_key = derive_public_key(&key)?;
    if public_key != *expected_public_key {
        // Drop the decrypted key immediately and stay locked.
        drop(key);
        return Err(WriteErrorCode::SignerIdentityMismatch);
    }
    Ok(UnlockedKey {
        key,
        public_key,
        snapshot,
    })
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
