//! OpenSSL signer plugin: encrypted PKCS#8 Ed25519 key handling, EVP
//! decryption/signing, key-file permission checks and zeroization.
//!
//! Only the Signer Host links this crate. It is the sole crate allowed to
//! depend on the OpenSSL binding; CLI-facing crates never depend on it.
//! Control-protocol data lives in [`control`] (not in the CLI-facing data
//! crate) so CLI crates cannot import unlock/passphrase shapes. Internal key
//! parsing and task helpers stay crate-private:
//!
//! ```compile_fail
//! use kamino_agent_plugin_openssl_signer::key_store::decrypt_key;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_openssl_signer::task::open_private_key;
//! ```
use std::path::Path;

use kamino_agent_data::write::{SignatureBytes, SignerPublicKey, WriteErrorCode};

mod key_store;
mod task;

/// Pure data shapes for the signer-host control protocol (unlock/lock/status).
pub mod control;

pub use control::{ControlRequest, ControlResponse, PassphraseBytes};
pub use key_store::{KeyFileSnapshot, UnlockedKey};
pub use task::{MIN_OPENSSL_NUMBER, OpenSslCapabilities};

/// Probe the linked OpenSSL library for version and Ed25519 capability support.
pub fn probe_openssl() -> Result<OpenSslCapabilities, WriteErrorCode> {
    task::probe_actual()
}

/// Pure version/capability evaluation used by the probe and injectable tests.
pub fn probe_openssl_with(
    version_number: i64,
    ed25519_generation_ok: bool,
) -> Result<OpenSslCapabilities, WriteErrorCode> {
    task::probe_with(version_number, ed25519_generation_ok)
}

/// Harden the Signer Host process: set `RLIMIT_CORE` to zero.
pub fn harden_process() -> Result<(), WriteErrorCode> {
    task::harden_process_actual()
}

/// Inspect the encrypted key file metadata without reading key bytes.
pub fn key_file_snapshot(path: &Path) -> Result<KeyFileSnapshot, WriteErrorCode> {
    task::key_file_snapshot_task(path)
}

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
