//! OpenSSL signer plugin skeleton (T3 fills EVP decryption, unlocked key cache,
//! zeroization and Ed25519 signing).
//!
//! Only the Signer Host links this crate. It is the sole crate allowed to
//! depend on the OpenSSL binding; CLI-facing crates never depend on it.
//! Control-protocol data lives here (not in the CLI-facing data crate) so CLI
//! crates cannot import unlock/passphrase shapes:
//!
//! ```compile_fail
//! use kamino_agent_plugin_openssl_signer::key_store::decrypt_key;
//! ```
//!
//! ```compile_fail
//! use kamino_agent_plugin_openssl_signer::task::open_private_key;
//! ```
use openssl as _;

mod key_store;
mod task;

/// Pure data shapes for the signer-host control protocol (unlock/lock/status).
pub mod control;

use std::fmt;

use zeroize::Zeroize;

use kamino_agent_data::shapes::{SafeError, SafeErrorCode};
use kamino_agent_data::write::WriteErrorCode;

/// Passphrase bytes held only by the Signer Host control path. Debug output is
/// always redacted and drop zeroes the buffer; no serialization is provided.
pub struct PassphraseBytes {
    bytes: Vec<u8>,
}

impl PassphraseBytes {
    /// Copy a passphrase into the zeroizing buffer; rejects empty or oversized
    /// input without echoing any content.
    pub fn from_bytes(input: &[u8]) -> Result<Self, SafeError> {
        if input.is_empty() || input.len() > 1_024 {
            return Err(SafeError::new(
                SafeErrorCode::InvalidInput,
                "invalid passphrase input",
            ));
        }
        Ok(Self {
            bytes: input.to_vec(),
        })
    }

    pub fn zeroize_now(&mut self) {
        self.bytes.zeroize();
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl Drop for PassphraseBytes {
    fn drop(&mut self) {
        self.bytes.zeroize();
    }
}

impl fmt::Debug for PassphraseBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PassphraseBytes(<redacted>)")
    }
}

impl fmt::Display for PassphraseBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Control-socket request accepted only by the independent Signer Host.
#[derive(Debug)]
pub enum ControlRequest {
    Unlock { passphrase: PassphraseBytes },
    Lock,
    Status,
}

/// Control-socket response; carries only public state and fixed error codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlResponse {
    Unlocked,
    Locked,
    Status { locked: bool },
    Error(WriteErrorCode),
}
