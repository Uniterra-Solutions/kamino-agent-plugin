//! OpenSSL signer plugin: encrypted PKCS#8 Ed25519 and secp256k1 (EVM ECDSA)
//! key handling, EVP decryption/signing, key-file permission checks and
//! zeroization. The two key slots use distinct opaque unlocked types
//! ([`UnlockedKey`] vs [`UnlockedEvmKey`]) and never sign for each other.
//!
//! Only the Signer Host links this crate. It is the sole crate allowed to
//! depend on the OpenSSL binding; CLI-facing crates never depend on it.
//! Control-protocol data lives in [`control`] (not in the CLI-facing data
//! crate) so CLI crates cannot import unlock/passphrase shapes. Internal key
//! parsing and task helpers stay crate-private:
//!
//! ```compile_fail
//! use uniclaviger_openssl_signer::key_store::decrypt_key;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_openssl_signer::task::open_private_key;
//! ```
//!
//! Startup operations are single closed task machines; the old bare function
//! -> task wrapper -> raw helper chain is withdrawn:
//!
//! ```compile_fail
//! use uniclaviger_openssl_signer::probe_openssl;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_openssl_signer::harden_process;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_openssl_signer::key_file_snapshot;
//! ```
use std::path::Path;

use uniclaviger_data::signer::{EvmAddress, EvmPublicKey, EvmSignature};
use uniclaviger_data::write::{MessageDigest, SignatureBytes, SignerPublicKey, WriteErrorCode};

mod key_store;
mod task;

/// Pure data shapes for the signer-host control protocol (unlock/lock/status).
pub mod control;

pub use control::{ControlRequest, ControlResponse, PassphraseBytes};
pub use key_store::{EphemeralEventKey, KeyFileSnapshot, UnlockedEvmKey, UnlockedKey};
pub use task::{
    HardenOutcome, HardenTask, InspectKeyOutcome, InspectKeyTask, MIN_OPENSSL_NUMBER,
    OpenSslCapabilities, ProbeInput, ProbeOutcome, ProbeTask, harden_flow, inspect_key_flow,
    probe_flow,
};

/// Decrypt the encrypted PKCS#8 Ed25519 PEM at `path` with the supplied
/// passphrase, verify the derived public key equals `expected_public_key`, and
/// return an opaque unlocked key cached in memory. The passphrase buffer is
/// zeroized immediately on every path.
pub fn unlock_key(
    path: &Path,
    expected_public_key: &SignerPublicKey,
    passphrase: &mut PassphraseBytes,
) -> Result<UnlockedKey, WriteErrorCode> {
    task::unlock_key_task(path, expected_public_key, passphrase)
}

/// Sign the complete unsigned message bytes with a cached unlocked key.
pub fn sign_message(key: &UnlockedKey, message: &[u8]) -> Result<SignatureBytes, WriteErrorCode> {
    task::sign_message_task(key, message)
}

/// Verify one Ed25519 signature over the complete message bytes.
pub fn verify_message(
    public_key: &SignerPublicKey,
    message: &[u8],
    signature: &SignatureBytes,
) -> Result<(), WriteErrorCode> {
    task::verify_message_task(public_key, message, signature)
}

/// Derive the canonical EVM address for an uncompressed secp256k1 public key.
pub fn evm_address_from_public_key(
    public_key: &EvmPublicKey,
) -> Result<EvmAddress, WriteErrorCode> {
    key_store::evm_address_from_public_key_bytes(public_key)
}

/// Decrypt the encrypted PKCS#8 secp256k1 PEM at `path` with the supplied
/// passphrase, verify the derived public key and address equal the expected
/// identity, and return an opaque unlocked EVM key cached in memory. The
/// passphrase buffer is zeroized immediately on every path. Wrong key types,
/// plaintext/unencrypted keys, malformed PEM and a missing secp256k1
/// capability fail closed.
pub fn unlock_evm_key(
    path: &Path,
    expected_public_key: &EvmPublicKey,
    expected_address: &EvmAddress,
    passphrase: &mut PassphraseBytes,
) -> Result<UnlockedEvmKey, WriteErrorCode> {
    task::unlock_evm_key_task(path, expected_public_key, expected_address, passphrase)
}

/// Sign a 32-byte digest with a cached unlocked EVM key, returning canonical
/// Ethereum low-S `r||s||v` with `v` in {27, 28}.
pub fn sign_evm_digest(
    key: &UnlockedEvmKey,
    digest: &MessageDigest,
) -> Result<EvmSignature, WriteErrorCode> {
    task::sign_evm_digest_task(key, digest)
}

/// Verify one EVM ECDSA signature over `digest` against the expected public
/// key and address. Wrong digest, wrong expected public key/address, bad
/// recovery id or high-S signatures reject.
pub fn verify_evm_digest(
    public_key: &EvmPublicKey,
    address: &EvmAddress,
    digest: &MessageDigest,
    signature: &EvmSignature,
) -> Result<(), WriteErrorCode> {
    task::verify_evm_digest_task(public_key, address, digest, signature)
}

/// Generate one one-time Ed25519 key pair in memory using the OpenSSL CSPRNG
/// for a controlled ephemeral Solana CCTP event account. It is not a slot and
/// has no file or serialization representation.
pub fn generate_event_account_key() -> Result<EphemeralEventKey, WriteErrorCode> {
    task::generate_ephemeral_event_key_task()
}

/// Sign one complete unsigned Solana transaction message with the ephemeral
/// event-account key.
pub fn sign_event_account_message(
    key: &EphemeralEventKey,
    message: &[u8],
) -> Result<SignatureBytes, WriteErrorCode> {
    task::sign_ephemeral_event_message_task(key, message)
}

/// Generate an opaque CSPRNG-backed one-time event-account handle. The handle
/// is public metadata and carries no key material.
pub fn random_event_account_handle() -> Result<String, WriteErrorCode> {
    task::random_event_account_handle_task()
}
