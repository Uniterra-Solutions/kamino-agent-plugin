//! Private Signer Host runtime helpers: private socket directories, permissions,
//! peer UID checks, poll/signal handling and the single runtime event-account
//! handle issuer.

use std::fs;
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use uniclaviger_data::signer::SignerEventAccountHandle;
use uniclaviger_data::write::WriteErrorCode;
use uniclaviger_openssl_signer::GenerateHandleTask;

#[cfg(any(target_os = "macos", target_os = "ios"))]
unsafe extern "C" {
    fn getpeereid(fd: RawFd, euid: *mut u32, egid: *mut u32) -> i32;
    fn geteuid() -> u32;
}

#[cfg(target_os = "linux")]
unsafe extern "C" {
    fn geteuid() -> u32;
    fn getsockopt(
        sockfd: RawFd,
        level: i32,
        optname: i32,
        optval: *mut core::ffi::c_void,
        optlen: *mut u32,
    ) -> i32;
}

#[cfg(unix)]
unsafe extern "C" {
    fn poll(fds: *mut PollFd, nfds: Nfds, timeout: i32) -> i32;
    fn signal(signum: i32, handler: usize) -> usize;
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
type Nfds = u32;
#[cfg(target_os = "linux")]
type Nfds = u64;

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

const POLLIN: i16 = 1;
const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;

/// Signer Host runtime issuer for opaque public one-time event-account
/// handles. Generation, parsing and collision rejection live only here; the
/// engine keeps the key-generation and failure-wipe order unchanged.
pub(crate) struct RuntimeHandles;

impl RuntimeHandles {
    pub(crate) fn allocate_event_account_handle(
        is_reserved: impl Fn(&SignerEventAccountHandle) -> bool,
    ) -> Result<SignerEventAccountHandle, WriteErrorCode> {
        let handle = GenerateHandleTask::new().generate().into_result()?;
        let handle = SignerEventAccountHandle::parse(&handle)
            .map_err(|_| WriteErrorCode::SignerUnavailable)?;
        if is_reserved(&handle) {
            return Err(WriteErrorCode::SignerUnavailable);
        }
        Ok(handle)
    }
}

static SIGNAL_RECEIVED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_signal(_signal: i32) {
    SIGNAL_RECEIVED.store(true, Ordering::SeqCst);
}

pub(crate) fn install_signal_handlers() {
    SIGNAL_RECEIVED.store(false, Ordering::SeqCst);
    unsafe {
        signal(SIGINT, handle_signal as *const () as usize);
        signal(SIGTERM, handle_signal as *const () as usize);
    }
}

pub(crate) fn signal_received() -> bool {
    SIGNAL_RECEIVED.load(Ordering::SeqCst)
}

pub(crate) fn effective_uid() -> u32 {
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux"))]
    unsafe {
        geteuid()
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "linux")))]
    {
        0
    }
}

/// Ensure the parent directory of a socket is owner-only (0700).
pub(crate) fn ensure_private_dir(path: &Path) -> Result<(), WriteErrorCode> {
    let parent = path.parent().ok_or(WriteErrorCode::ContractViolation)?;
    if parent.as_os_str().is_empty() {
        return Err(WriteErrorCode::ContractViolation);
    }
    if !parent.exists() {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder
            .create(parent)
            .map_err(|_| WriteErrorCode::SignerUnavailable)?;
        fs::set_permissions(parent, fs::Permissions::from_mode(0o700))
            .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    }
    let metadata = fs::symlink_metadata(parent).map_err(|_| WriteErrorCode::SignerUnavailable)?;
    if metadata.file_type().is_symlink()
        || !metadata.file_type().is_dir()
        || metadata.uid() != effective_uid()
        || metadata.mode() & 0o077 != 0
    {
        return Err(WriteErrorCode::KeyPermissionRejected);
    }
    Ok(())
}

/// Bind one 0600 Unix socket in a private directory without overwriting any
/// existing path.
pub(crate) fn bind_private_socket(path: &Path) -> Result<UnixListener, WriteErrorCode> {
    ensure_private_dir(path)?;
    if fs::symlink_metadata(path).is_ok() {
        return Err(WriteErrorCode::SignerUnavailable);
    }
    let listener = UnixListener::bind(path).map_err(|_| WriteErrorCode::SignerUnavailable)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    let metadata = fs::symlink_metadata(path).map_err(|_| WriteErrorCode::SignerUnavailable)?;
    if !metadata.file_type().is_socket() || metadata.mode() & 0o077 != 0 {
        return Err(WriteErrorCode::KeyPermissionRejected);
    }
    listener
        .set_nonblocking(true)
        .map_err(|_| WriteErrorCode::SignerUnavailable)?;
    Ok(listener)
}

pub(crate) fn remove_socket(path: &Path) {
    if let Ok(metadata) = fs::symlink_metadata(path)
        && metadata.file_type().is_socket()
    {
        let _ = fs::remove_file(path);
    }
}

/// Best-effort peer credential lookup. Returns `None` when unavailable.
pub(crate) fn peer_uid(stream: &UnixStream) -> Option<u32> {
    let fd = stream.as_raw_fd();
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        let mut euid = 0u32;
        let mut egid = 0u32;
        let result = unsafe { getpeereid(fd, &mut euid, &mut egid) };
        if result == 0 { Some(euid) } else { None }
    }
    #[cfg(target_os = "linux")]
    {
        #[repr(C)]
        struct Ucred {
            pid: i32,
            uid: u32,
            gid: u32,
        }
        const SOL_SOCKET: i32 = 1;
        const SO_PEERCRED: i32 = 17;
        let mut cred = Ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = core::mem::size_of::<Ucred>() as u32;
        let result = unsafe {
            getsockopt(
                fd,
                SOL_SOCKET,
                SO_PEERCRED,
                &mut cred as *mut Ucred as *mut core::ffi::c_void,
                &mut len,
            )
        };
        if result == 0 && len as usize >= core::mem::size_of::<Ucred>() {
            Some(cred.uid)
        } else {
            None
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "linux")))]
    {
        let _ = fd;
        None
    }
}

pub(crate) struct PollSet;

impl PollSet {
    /// Poll up to two listener descriptors and one optional timeout. Returns
    /// the release flags for the two descriptors.
    pub(crate) fn wait(
        first: RawFd,
        second: RawFd,
        timeout_ms: i32,
    ) -> Result<(bool, bool), WriteErrorCode> {
        let mut fds = [
            PollFd {
                fd: first,
                events: POLLIN,
                revents: 0,
            },
            PollFd {
                fd: second,
                events: POLLIN,
                revents: 0,
            },
        ];
        let result = unsafe { poll(fds.as_mut_ptr(), 2, timeout_ms) };
        if result < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                return Ok((false, false));
            }
            return Err(WriteErrorCode::SignerUnavailable);
        }
        Ok((fds[0].revents & POLLIN != 0, fds[1].revents & POLLIN != 0))
    }
}
