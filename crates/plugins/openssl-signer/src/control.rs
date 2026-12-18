//! Pure data shapes for the signer-host control protocol (unlock/lock/status).
//!
//! These shapes are deliberately kept out of the CLI-facing data crate. Only
//! the independent Signer Host links this crate. `PassphraseBytes` redacts its
//! debug/display output, never implements serialization, zeroizes on explicit
//! lock/drop and attempts a best-effort `mlock` for its lifetime.

use std::fmt;

use kamino_agent_data::shapes::{SafeError, SafeErrorCode};
use kamino_agent_data::write::WriteErrorCode;
use zeroize::Zeroize;

/// Maximum passphrase length accepted by the signer host.
pub const MAX_PASSPHRASE_BYTES: usize = 1_024;

#[cfg(unix)]
unsafe extern "C" {
    fn mlock(addr: *const core::ffi::c_void, len: usize) -> i32;
    fn munlock(addr: *const core::ffi::c_void, len: usize) -> i32;
}

/// Passphrase bytes held only by the Signer Host control path. Debug output is
/// always redacted and drop zeroes the buffer; no serialization is provided.
pub struct PassphraseBytes {
    bytes: Vec<u8>,
    mlocked: bool,
}

impl PassphraseBytes {
    /// Copy a passphrase into the zeroizing buffer; rejects empty, oversized or
    /// NUL-containing input without echoing any content.
    pub fn from_bytes(input: &[u8]) -> Result<Self, SafeError> {
        if input.is_empty() || input.len() > MAX_PASSPHRASE_BYTES || input.contains(&0) {
            return Err(SafeError::new(
                SafeErrorCode::InvalidInput,
                "invalid passphrase input",
            ));
        }
        let mut value = Self {
            bytes: input.to_vec(),
            mlocked: false,
        };
        value.try_mlock();
        Ok(value)
    }

    fn try_mlock(&mut self) {
        #[cfg(unix)]
        {
            if !self.bytes.is_empty() {
                // Best effort only: a platform without mlock support still
                // keeps the zeroizing buffer and fails closed elsewhere.
                let result = unsafe {
                    mlock(
                        self.bytes.as_ptr() as *const core::ffi::c_void,
                        self.bytes.len(),
                    )
                };
                self.mlocked = result == 0;
            }
        }
    }

    fn release_mlock(&mut self) {
        #[cfg(unix)]
        {
            if self.mlocked && !self.bytes.is_empty() {
                unsafe {
                    let _ = munlock(
                        self.bytes.as_ptr() as *const core::ffi::c_void,
                        self.bytes.len(),
                    );
                }
            }
        }
        self.mlocked = false;
    }

    /// Overwrite and clear the underlying buffer immediately.
    pub fn zeroize_now(&mut self) {
        self.release_mlock();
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
        self.zeroize_now();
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
