//! Signer plugin task helpers: OpenSSL capability probe, process hardening and
//! passphrase-consuming unlock/sign orchestration.

use std::path::Path;

use uniclaviger_data::signer::{EvmAddress, EvmPublicKey, EvmSignature, SignerProvider};
use uniclaviger_data::write::{MessageDigest, SignatureBytes, SignerPublicKey, WriteErrorCode};

use crate::control::PassphraseBytes;
use crate::key_store::{
    EphemeralEventKey, KeyFileSnapshot, UnlockedEvmKey, UnlockedKey, generate_ephemeral_event_key,
    inspect_key_file, probe_secp256k1, random_event_account_handle, unlock_evm_key_file,
    unlock_key_file, verify_evm_digest_bytes, verify_message_bytes,
};

/// Minimum OpenSSL version number accepted for EVP Ed25519 one-shot signing
/// (OpenSSL 1.1.1).
pub const MIN_OPENSSL_NUMBER: i64 = 0x1010_1000;

/// OpenSSL capability report returned by the startup probe. Contains no key
/// material or environment details beyond the public library version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenSslCapabilities {
    pub version_number: i64,
    pub provider: SignerProvider,
    secp256k1_supported: bool,
}

impl OpenSslCapabilities {
    pub fn version_number(&self) -> i64 {
        self.version_number
    }

    pub fn provider(&self) -> SignerProvider {
        self.provider
    }

    /// Whether OpenSSL secp256k1 key generation and ECDSA sign/verify passed
    /// the startup probe. A false value fails the EVM slot closed without
    /// changing the legacy Ed25519 slot behaviour.
    pub fn secp256k1_supported(&self) -> bool {
        self.secp256k1_supported
    }
}

pub(crate) fn evaluate_version(version_number: i64) -> Result<(), WriteErrorCode> {
    if version_number < MIN_OPENSSL_NUMBER {
        return Err(WriteErrorCode::OpenSslUnsupported);
    }
    Ok(())
}

pub(crate) fn probe_with(
    version_number: i64,
    ed25519_generation_ok: bool,
) -> Result<OpenSslCapabilities, WriteErrorCode> {
    // Legacy Ed25519-only probe: does not claim secp256k1 support, so EVM
    // callers using this injection helper fail closed.
    probe_with_algorithms(version_number, ed25519_generation_ok, false)
}

pub(crate) fn probe_with_algorithms(
    version_number: i64,
    ed25519_generation_ok: bool,
    secp256k1_ok: bool,
) -> Result<OpenSslCapabilities, WriteErrorCode> {
    evaluate_version(version_number)?;
    if !ed25519_generation_ok {
        return Err(WriteErrorCode::OpenSslUnsupported);
    }
    Ok(OpenSslCapabilities {
        version_number,
        provider: SignerProvider::OpenSsl,
        secp256k1_supported: secp256k1_ok,
    })
}

pub(crate) fn probe_actual() -> Result<OpenSslCapabilities, WriteErrorCode> {
    let version_number = openssl::version::number();
    let ed25519_ok = match openssl::pkey::PKey::generate_ed25519() {
        Ok(key) => {
            key.id() == openssl::pkey::Id::ED25519
                && key
                    .raw_public_key()
                    .map(|raw| raw.len() == 32)
                    .unwrap_or(false)
        }
        Err(_) => false,
    };
    let secp256k1_ok = ed25519_ok && probe_secp256k1();
    probe_with_algorithms(version_number, ed25519_ok, secp256k1_ok)
}

#[cfg(unix)]
unsafe extern "C" {
    fn setrlimit(resource: i32, rlim: *const Rlimit) -> i32;
}

#[cfg(unix)]
#[repr(C)]
struct Rlimit {
    rlim_cur: u64,
    rlim_max: u64,
}

#[cfg(unix)]
pub(crate) fn harden_process_actual() -> Result<(), WriteErrorCode> {
    // RLIMIT_CORE is 4 on both Linux and macOS. Lowering both the soft and
    // hard limit to zero prevents core dumps from capturing the unlocked key.
    const RLIMIT_CORE: i32 = 4;
    let limit = Rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    let result = unsafe { setrlimit(RLIMIT_CORE, &limit) };
    if result == 0 {
        Ok(())
    } else {
        Err(WriteErrorCode::SignerUnavailable)
    }
}

#[cfg(not(unix))]
pub(crate) fn harden_process_actual() -> Result<(), WriteErrorCode> {
    Err(WriteErrorCode::SignerUnavailable)
}

pub(crate) fn unlock_key_task(
    path: &Path,
    expected_public_key: &SignerPublicKey,
    passphrase: &mut PassphraseBytes,
) -> Result<UnlockedKey, WriteErrorCode> {
    let result = unlock_key_file(path, expected_public_key, passphrase.as_bytes());
    // The passphrase is zeroized on every path immediately after OpenSSL decryption.
    passphrase.zeroize_now();
    result
}

pub(crate) fn sign_message_task(
    key: &UnlockedKey,
    message: &[u8],
) -> Result<SignatureBytes, WriteErrorCode> {
    key.sign_message(message)
}

pub(crate) fn verify_message_task(
    public_key: &SignerPublicKey,
    message: &[u8],
    signature: &SignatureBytes,
) -> Result<(), WriteErrorCode> {
    verify_message_bytes(public_key, message, signature)
}

pub(crate) fn key_file_snapshot_task(path: &Path) -> Result<KeyFileSnapshot, WriteErrorCode> {
    inspect_key_file(path)
}

pub(crate) fn unlock_evm_key_task(
    path: &Path,
    expected_public_key: &EvmPublicKey,
    expected_address: &EvmAddress,
    passphrase: &mut PassphraseBytes,
) -> Result<UnlockedEvmKey, WriteErrorCode> {
    let result = unlock_evm_key_file(
        path,
        expected_public_key,
        expected_address,
        passphrase.as_bytes(),
    );
    // The passphrase is zeroized on every path immediately after OpenSSL decryption.
    passphrase.zeroize_now();
    result
}

pub(crate) fn sign_evm_digest_task(
    key: &UnlockedEvmKey,
    digest: &MessageDigest,
) -> Result<EvmSignature, WriteErrorCode> {
    key.sign_digest(digest)
}

pub(crate) fn verify_evm_digest_task(
    public_key: &EvmPublicKey,
    address: &EvmAddress,
    digest: &MessageDigest,
    signature: &EvmSignature,
) -> Result<(), WriteErrorCode> {
    verify_evm_digest_bytes(public_key, address, digest, signature)
}

pub(crate) fn generate_ephemeral_event_key_task() -> Result<EphemeralEventKey, WriteErrorCode> {
    generate_ephemeral_event_key()
}

pub(crate) fn sign_ephemeral_event_message_task(
    key: &EphemeralEventKey,
    message: &[u8],
) -> Result<SignatureBytes, WriteErrorCode> {
    key.sign_message(message)
}

pub(crate) fn random_event_account_handle_task() -> Result<String, WriteErrorCode> {
    random_event_account_handle()
}
