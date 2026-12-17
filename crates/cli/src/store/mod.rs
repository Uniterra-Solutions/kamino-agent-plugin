//! Host-exclusive local setting store for wallet bindings.
//!
//! Each scope (config identity plus network) lives in a versioned JSON file
//! outside the repository, readable and writable only by the current user.
//! Conditional writes take a cross-process lock on the scope, re-read the
//! current file, verify the expected revision, write a same-directory temporary
//! file, fsync it, atomically replace the target, fsync the directory and then
//! re-read to confirm the replacement. Deletes write an address-free cleared
//! tombstone carrying the next revision rather than removing the file.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kamino_agent_components::binding::binding_is_bound;
use kamino_agent_components::binding::{
    ConfigDecodeError, decode_binding_config, encode_binding_config,
};
use kamino_agent_data::contracts::{
    BindingChange, ConditionalWriteProposal, StoreWriteResult, WriteConflict,
};
use kamino_agent_data::shapes::*;

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
#[cfg(unix)]
use std::os::unix::io::AsRawFd;

const SETTING_UNREADABLE: &str = "local binding setting could not be read";
const SETTING_INVALID_VERSION: &str = "local binding setting version is not supported";
const SETTING_CORRUPT: &str = "local binding setting is corrupt";
const WRITE_NOT_SUBMITTED: &str =
    "local binding write was not submitted; existing setting preserved";
const WRITE_UNCERTAIN: &str = "local binding write result could not be verified";
const LOCATION_UNKNOWN: &str = "local binding setting location could not be determined";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Local settings store anchored at one user-only configuration directory.
#[derive(Debug, Clone)]
pub struct LocalStore {
    root: PathBuf,
}

impl LocalStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// Default store outside any repository, derived from the user's
    /// configuration directory.
    pub fn at_default_location() -> Result<Self, SafeError> {
        Ok(Self::new(default_config_root()?))
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn scope_dir(&self, scope: &Scope) -> PathBuf {
        self.root.join(encode_path_component(&scope.config_id.0))
    }

    /// Versioned setting file for a scope. Exposed so callers and tests can
    /// locate the setting without guessing a path.
    pub fn binding_file_path(&self, scope: &Scope) -> PathBuf {
        self.scope_dir(scope)
            .join(format!("{}.json", scope.network.as_str()))
    }

    fn lock_file_path(&self, scope: &Scope) -> PathBuf {
        self.scope_dir(scope)
            .join(format!("{}.lock", scope.network.as_str()))
    }

    /// Read the single binding for a scope. A missing file is the initial
    /// unbound state; unreadable, corrupt or unknown-version files are errors.
    pub fn read_binding(&self, scope: &Scope) -> Result<Binding, SafeError> {
        let path = self.binding_file_path(scope);
        match fs::read(&path) {
            Ok(bytes) => decode_setting(scope, &bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Ok(Binding::unbound(Revision::INITIAL))
            }
            Err(_) => Err(SafeError::new(
                SafeErrorCode::SettingUnreadable,
                SETTING_UNREADABLE,
            )),
        }
    }

    /// Apply a revision-guarded change while holding the cross-process lock.
    pub fn apply_conditional(&self, proposal: &ConditionalWriteProposal) -> StoreWriteResult {
        let scope = &proposal.scope;
        let dir = self.scope_dir(scope);
        if create_private_dir(&dir).is_err() {
            return StoreWriteResult::NotSubmitted(SafeError::new(
                SafeErrorCode::WriteNotSubmitted,
                WRITE_NOT_SUBMITTED,
            ));
        }
        let lock = match acquire_lock(&self.lock_file_path(scope)) {
            Ok(lock) => lock,
            Err(_) => {
                return StoreWriteResult::NotSubmitted(SafeError::new(
                    SafeErrorCode::WriteNotSubmitted,
                    WRITE_NOT_SUBMITTED,
                ));
            }
        };

        let current = match self.read_binding(scope) {
            Ok(binding) => binding,
            Err(error) => return StoreWriteResult::NotSubmitted(error),
        };
        if proposal.expected_revision != current.revision {
            return StoreWriteResult::Conflict(WriteConflict {
                expected: proposal.expected_revision,
                actual: current.revision,
            });
        }

        let next = match &proposal.change {
            BindingChange::Set(wallet) if current.wallet() == Some(wallet) => {
                return StoreWriteResult::Applied(current.revision);
            }
            BindingChange::Clear if !binding_is_bound(&current) => {
                return StoreWriteResult::Applied(current.revision);
            }
            BindingChange::Set(wallet) => Binding::bound(current.revision.next(), wallet.clone()),
            BindingChange::Clear => Binding::cleared(current.revision.next()),
        };

        let bytes = match encode_binding_config(scope, &next) {
            Ok(bytes) => bytes,
            Err(error) => return StoreWriteResult::NotSubmitted(error),
        };
        let result = self.commit_locked(scope, &bytes, &next);
        drop(lock);
        result
    }

    fn commit_locked(
        &self,
        scope: &Scope,
        bytes: &[u8],
        expected_new: &Binding,
    ) -> StoreWriteResult {
        let dir = self.scope_dir(scope);
        let target = self.binding_file_path(scope);
        let temp_name = format!(
            ".{}.tmp-{}-{}",
            scope.network.as_str(),
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let temp_path = dir.join(temp_name);

        if write_temp_file(&temp_path, bytes).is_err() {
            let _ = fs::remove_file(&temp_path);
            return StoreWriteResult::NotSubmitted(SafeError::new(
                SafeErrorCode::WriteNotSubmitted,
                WRITE_NOT_SUBMITTED,
            ));
        }
        if fs::rename(&temp_path, &target).is_err() {
            let _ = fs::remove_file(&temp_path);
            return StoreWriteResult::NotSubmitted(SafeError::new(
                SafeErrorCode::WriteNotSubmitted,
                WRITE_NOT_SUBMITTED,
            ));
        }

        let directory_synced = sync_directory(&dir).is_ok();
        match self.read_binding(scope) {
            Ok(actual) if actual == *expected_new && directory_synced => {
                StoreWriteResult::Applied(expected_new.revision)
            }
            _ => StoreWriteResult::Uncertain(SafeError::new(
                SafeErrorCode::WriteUncertain,
                WRITE_UNCERTAIN,
            )),
        }
    }
}

fn decode_setting(scope: &Scope, bytes: &[u8]) -> Result<Binding, SafeError> {
    decode_binding_config(scope, bytes).map_err(|error| match error {
        ConfigDecodeError::InvalidVersion => SafeError::new(
            SafeErrorCode::SettingInvalidVersion,
            SETTING_INVALID_VERSION,
        ),
        ConfigDecodeError::Corrupt => {
            SafeError::new(SafeErrorCode::SettingCorrupt, SETTING_CORRUPT)
        }
    })
}

/// Resolve the default user configuration root. Relative candidates are
/// ignored so the setting never depends on the repository working directory.
pub fn default_config_root() -> Result<PathBuf, SafeError> {
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    resolve_config_root(xdg.as_deref(), home.as_deref())
}

/// Pure path resolution helper for the default store location.
pub fn resolve_config_root(
    xdg_config_home: Option<&Path>,
    home: Option<&Path>,
) -> Result<PathBuf, SafeError> {
    if let Some(path) = xdg_config_home.filter(|path| path.is_absolute()) {
        return Ok(path.join("kamino-agent-plugin"));
    }
    if let Some(path) = home.filter(|path| path.is_absolute()) {
        return Ok(path.join(".config").join("kamino-agent-plugin"));
    }
    Err(SafeError::new(
        SafeErrorCode::SettingUnreadable,
        LOCATION_UNKNOWN,
    ))
}

fn encode_path_component(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' => {
                encoded.push(char::from(*byte));
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    if encoded.is_empty() {
        encoded.push_str("%00");
    }
    encoded
}

fn create_private_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        let existed = path.exists();
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder.create(path)?;
        if !existed {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let existed = path.exists();
        fs::create_dir_all(path)?;
        let _ = existed;
        Ok(())
    }
}

fn write_temp_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

fn sync_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        File::open(path)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

struct SettingLock {
    file: File,
}

impl Drop for SettingLock {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            // Closing the descriptor releases the advisory lock as well; the
            // explicit unlock keeps the release point obvious.
            unsafe {
                flock(self.file.as_raw_fd(), LOCK_UN);
            }
        }
        let _ = &self.file;
    }
}

fn acquire_lock(path: &Path) -> io::Result<SettingLock> {
    let mut options = OpenOptions::new();
    options.create(true).read(true).write(true);
    #[cfg(unix)]
    {
        options.mode(0o600);
    }
    let file = options.open(path)?;
    #[cfg(unix)]
    {
        lock_exclusive(&file)?;
    }
    Ok(SettingLock { file })
}

#[cfg(unix)]
const LOCK_EX: i32 = 2;
#[cfg(unix)]
const LOCK_UN: i32 = 8;

#[cfg(unix)]
unsafe extern "C" {
    fn flock(fd: i32, operation: i32) -> i32;
}

#[cfg(unix)]
fn lock_exclusive(file: &File) -> io::Result<()> {
    loop {
        let result = unsafe { flock(file.as_raw_fd(), LOCK_EX) };
        if result == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return Err(error);
    }
}
