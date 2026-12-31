//! Pure data shapes for the signer-host control protocol (unlock/lock/status).
//!
//! These shapes are deliberately kept out of the CLI-facing data crate. Only
//! the independent Signer Host links this crate. `PassphraseBytes` redacts its
//! debug/display output, never implements serialization, zeroizes on explicit
//! lock/drop and attempts a best-effort `mlock` for its lifetime.

use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};

use uniclaviger_data::shapes::{SafeError, SafeErrorCode};
use uniclaviger_data::signer::SignerKeySlot;
use uniclaviger_data::write::WriteErrorCode;
use uniclaviger_kernel::machine;
use zeroize::{Zeroize, Zeroizing};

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

machine! {
    /// Protected-input RequestUnlock operation: obtain the passphrase from
    /// `/dev/tty` or one inherited numeric fd and prepare the typed control
    /// request for the selected v1 legacy or v2 explicit slot. Every other
    /// cell is an explicit reject returning `None`.
    pub request_unlock_flow {
        initial: Requested;
        states { Requested, Reading }
        terminal { Ready, Rejected }
        events { Start, Read, ReadFailed }
        open {}
        transitions {
            Requested { Start => Reading }
            Reading {
                Read => Ready,
                ReadFailed => Rejected,
            }
        }
        reject {
            Requested { Read, ReadFailed }
            Reading { Start }
        }
    }
}

/// Control channel selected by the CLI: omitted `--slot` keeps legacy v1
/// single-slot control, explicit `--slot` selects the v2 slot-tagged frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlockChannel {
    Legacy,
    ExplicitSlot(SignerKeySlot),
}

/// Typed protected passphrase request ready to be sent over the control socket.
#[derive(Debug)]
pub struct UnlockControlRequest {
    channel: UnlockChannel,
    passphrase: PassphraseBytes,
}

impl UnlockControlRequest {
    pub fn channel(&self) -> UnlockChannel {
        self.channel
    }

    pub fn into_parts(self) -> (UnlockChannel, PassphraseBytes) {
        (self.channel, self.passphrase)
    }
}

/// Input to the single `RequestUnlock` operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestUnlockInput {
    pub channel: UnlockChannel,
    pub passphrase_fd: Option<i32>,
}

/// Typed answer of the single `RequestUnlock` operation.
#[derive(Debug)]
pub enum RequestUnlockOutcome {
    Request(UnlockControlRequest),
    Rejected(WriteErrorCode),
}

impl RequestUnlockOutcome {
    pub fn terminal_state(&self) -> request_unlock_flow::State {
        match self {
            Self::Request(_) => request_unlock_flow::State::Ready,
            Self::Rejected(_) => request_unlock_flow::State::Rejected,
        }
    }
}

/// The single public `RequestUnlock` operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RequestUnlockTask;

impl RequestUnlockTask {
    pub fn new() -> Self {
        Self
    }

    pub fn request_unlock(&self, input: RequestUnlockInput) -> RequestUnlockOutcome {
        let mut state = request_unlock_flow::State::Requested;
        state = state
            .step(request_unlock_flow::Event::Start)
            .expect("request_unlock_flow accepts Start from Requested");
        let read = match input.passphrase_fd {
            Some(fd) => read_passphrase_from_fd(fd),
            None => read_passphrase_from_tty(),
        };
        let passphrase = match read {
            Ok(mut raw) => {
                let passphrase = PassphraseBytes::from_bytes(&raw)
                    .map_err(|_| WriteErrorCode::UnlockFailed);
                raw.clear();
                drop(raw);
                passphrase
            }
            Err(code) => Err(code),
        };
        match passphrase {
            Ok(passphrase) => {
                let terminal = state
                    .step(request_unlock_flow::Event::Read)
                    .expect("request_unlock_flow declares Ready");
                debug_assert_eq!(terminal, request_unlock_flow::State::Ready);
                RequestUnlockOutcome::Request(UnlockControlRequest {
                    channel: input.channel,
                    passphrase,
                })
            }
            Err(code) => {
                let terminal = state
                    .step(request_unlock_flow::Event::ReadFailed)
                    .expect("request_unlock_flow declares Rejected");
                debug_assert_eq!(terminal, request_unlock_flow::State::Rejected);
                RequestUnlockOutcome::Rejected(code)
            }
        }
    }
}

#[cfg(unix)]
unsafe extern "C" {
    #[link_name = "read"]
    fn raw_read(fd: RawFd, buf: *mut core::ffi::c_void, count: usize) -> isize;
}

/// Read one passphrase line (max 1024 bytes) from an inherited numeric fd.
/// Trailing CR/LF is stripped; the raw buffer is zeroized on drop.
fn read_passphrase_from_fd(fd: RawFd) -> Result<Zeroizing<Vec<u8>>, WriteErrorCode> {
    #[cfg(unix)]
    {
        let mut bytes = Zeroizing::new(Vec::new());
        let mut single = [0u8; 1];
        loop {
            let count = unsafe { raw_read(fd, single.as_mut_ptr() as *mut core::ffi::c_void, 1) };
            if count < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(WriteErrorCode::UnlockFailed);
            }
            if count == 0 {
                break;
            }
            if single[0] == b'\n' {
                break;
            }
            if bytes.len() >= 1_024 {
                return Err(WriteErrorCode::UnlockFailed);
            }
            bytes.push(single[0]);
        }
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
        if bytes.is_empty() {
            return Err(WriteErrorCode::UnlockFailed);
        }
        Ok(bytes)
    }
    #[cfg(not(unix))]
    {
        let _ = fd;
        Err(WriteErrorCode::UnlockFailed)
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod tty {
    use super::*;

    #[cfg(target_os = "macos")]
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Termios {
        c_iflag: u64,
        c_oflag: u64,
        c_cflag: u64,
        c_lflag: u64,
        c_cc: [u8; 20],
        c_ispeed: u64,
        c_ospeed: u64,
    }

    #[cfg(target_os = "linux")]
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Termios {
        c_iflag: u32,
        c_oflag: u32,
        c_cflag: u32,
        c_lflag: u32,
        c_line: u8,
        c_cc: [u8; 32],
        c_ispeed: u32,
        c_ospeed: u32,
    }

    const TCSANOW: i32 = 0;

    unsafe extern "C" {
        fn tcgetattr(fd: i32, termios: *mut Termios) -> i32;
        fn tcsetattr(fd: i32, optional_actions: i32, termios: *const Termios) -> i32;
    }

    struct EchoGuard {
        fd: i32,
        original: Termios,
    }

    impl Drop for EchoGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = tcsetattr(self.fd, TCSANOW, &self.original);
            }
        }
    }

    pub(crate) fn read_passphrase_from_tty() -> Result<Zeroizing<Vec<u8>>, WriteErrorCode> {
        let mut file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
            .map_err(|_| WriteErrorCode::UnlockFailed)?;
        let fd = file.as_raw_fd();
        let mut original: Termios = unsafe { core::mem::zeroed() };
        // SAFETY: original is a valid writable Termios buffer on this platform.
        let get_result = unsafe { tcgetattr(fd, &mut original as *mut Termios) };
        if get_result != 0 {
            return Err(WriteErrorCode::UnlockFailed);
        }
        let mut quiet = original;
        quiet.c_lflag &= !0x8;
        let set_result = unsafe { tcsetattr(fd, TCSANOW, &quiet) };
        if set_result != 0 {
            return Err(WriteErrorCode::UnlockFailed);
        }
        let _guard = EchoGuard { fd, original };
        let _ = file.write_all(b"Passphrase: ");
        let _ = file.flush();
        let mut bytes = Zeroizing::new(Vec::new());
        let mut single = [0u8; 1];
        loop {
            match file.read(&mut single) {
                Ok(0) => break,
                Ok(_) => {
                    if single[0] == b'\n' {
                        break;
                    }
                    if bytes.len() >= 1_024 {
                        return Err(WriteErrorCode::UnlockFailed);
                    }
                    bytes.push(single[0]);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(WriteErrorCode::UnlockFailed),
            }
        }
        let _ = file.write_all(b"\n");
        let _ = file.flush();
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
        if bytes.is_empty() {
            return Err(WriteErrorCode::UnlockFailed);
        }
        Ok(bytes)
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn read_passphrase_from_tty() -> Result<Zeroizing<Vec<u8>>, WriteErrorCode> {
    tty::read_passphrase_from_tty()
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn read_passphrase_from_tty() -> Result<Zeroizing<Vec<u8>>, WriteErrorCode> {
    Err(WriteErrorCode::UnlockFailed)
}
