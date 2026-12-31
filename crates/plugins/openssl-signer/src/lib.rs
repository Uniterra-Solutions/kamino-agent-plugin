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
//!
//! Unlock key operations are single closed task machines; the old bare unlock
//! function -> task wrapper -> raw key helper chain is withdrawn:
//!
//! ```compile_fail
//! use uniclaviger_openssl_signer::unlock_key;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_openssl_signer::unlock_evm_key;
//! ```
//!
//! Cached key destruction is the closed `destroy_key_flow`/`DestroyKeyTask`
//! operation. Primary and secondary signing are the closed
//! `sign_message_flow`/`SignMessageTask` and `sign_digest_flow`/`SignDigestTask`
//! operations; the old bare `sign_message`/`sign_evm_digest` functions and raw
//! key methods are withdrawn:
//!
//! ```compile_fail
//! use uniclaviger_openssl_signer::sign_message;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_openssl_signer::sign_evm_digest;
//! ```
//!
//! Event-key generation and handle issuance are closed provider operations;
//! the old bare helpers and public key-object methods are withdrawn:
//!
//! ```compile_fail
//! use uniclaviger_openssl_signer::generate_event_account_key;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_openssl_signer::random_event_account_handle;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_openssl_signer::EphemeralEventKey;
//! fn withdrawn(key: EphemeralEventKey) { let _ = key.public_key(); }
//! ```
use uniclaviger_data::signer::{EvmAddress, EvmPublicKey, EvmSignature};
use uniclaviger_data::write::{MessageDigest, SignatureBytes, SignerPublicKey, WriteErrorCode};

mod key_store;
mod task;

/// Pure data shapes for the signer-host control protocol (unlock/lock/status).
pub mod control;

pub use control::{
    ControlRequest, ControlResponse, PassphraseBytes, RequestUnlockInput, RequestUnlockOutcome,
    RequestUnlockTask, UnlockChannel, UnlockControlRequest, request_unlock_flow,
};
pub use key_store::{EphemeralEventKey, KeyFileSnapshot, UnlockedEvmKey, UnlockedKey};
pub use task::{
    DestroyKeyInput, DestroyKeyOutcome, DestroyKeyTask, GenerateEventKeyOutcome,
    GenerateEventKeyTask, GenerateHandleOutcome, GenerateHandleTask, HardenOutcome, HardenTask,
    InspectKeyOutcome, InspectKeyTask, MIN_OPENSSL_NUMBER, OpenSslCapabilities, ProbeInput,
    ProbeOutcome, ProbeTask, SignDigestOutcome, SignDigestTask, SignMessageOutcome,
    SignMessageTask, UnlockPrimaryOutcome, UnlockPrimaryTask, UnlockSecondaryOutcome,
    UnlockSecondaryTask, destroy_key_flow, generate_event_key_flow, generate_handle_flow,
    harden_flow, inspect_key_flow, probe_flow, sign_digest_flow, sign_message_flow,
    unlock_primary_flow, unlock_secondary_flow,
};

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

/// Sign one complete unsigned Solana transaction message with the ephemeral
/// event-account key.
pub fn sign_event_account_message(
    key: &EphemeralEventKey,
    message: &[u8],
) -> Result<SignatureBytes, WriteErrorCode> {
    task::sign_ephemeral_event_message_task(key, message)
}
