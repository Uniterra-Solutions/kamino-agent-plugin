//! Host-exclusive local setting store for wallet bindings.
//!
//! Each scope (config identity plus network) lives in a versioned JSON file
//! outside the repository, readable and writable only by the current user.
//! Conditional writes take a cross-process lock on the scope, re-read the
//! current file, verify the expected revision, write a same-directory temporary
//! file, fsync it, atomically replace the target, fsync the directory and then
//! re-read to confirm the replacement. Deletes write an address-free cleared
//! tombstone carrying the next revision rather than removing the file.
//!
//! Only the read/write task machines, their task handles and declared
//! input/answer types are public; file encoding, locking, atomic replacement
//! and path helpers stay private:
//!
//! ```compile_fail
//! use uniclaviger_store::plan_conditional_write;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::encode_path_component;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::LocalStore::apply_conditional;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::resolve_config_root;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::default_config_root;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::decode_setting;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::setting::decode_binding_config;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::setting::encode_binding_config;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::setting::ConfigDecodeError;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::task::plan_conditional_write;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::task::ConditionalWritePlan;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::LocalStore::binding_file_path;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::LocalStore::read_binding;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::LocalStore::apply_conditional_task;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::acquire_lock;
//! ```
//!
//! Preview records live in their own namespace and are reachable only through
//! the declared preview task; path, encoding, lock and CAS helpers stay private:
//!
//! ```compile_fail
//! use uniclaviger_store::preview::preview_file_path;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::preview::encode_preview_record;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::preview::acquire_preview_lock;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::PreviewStoreTask::apply_proposed;
//! ```
//!
//! Durable bridge transfer records and one-step bridge previews live in two
//! further independent namespaces. Each is reachable only through its own
//! declared task; file paths, encoding, locking and CAS helpers stay private:
//!
//! ```compile_fail
//! use uniclaviger_store::bridge::record_file_path;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::bridge::encode_record;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::bridge::decode_record;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::bridge::validate_record_change;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::bridge_preview::preview_file_path;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::bridge_preview::encode_preview;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::bridge_preview::decode_preview;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::BridgePreviewTask::apply_proposed;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_store::bridge_fs::acquire_lock;
//! ```

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use task::{ConditionalWritePlan, plan_conditional_write};
use uniclaviger_data::contracts::{ConditionalWriteProposal, StoreWriteResult};
use uniclaviger_data::shapes::*;

mod bridge;
mod bridge_preview;
mod preview;
mod setting;

#[cfg(test)]
mod tests;

use setting::{ConfigDecodeError, decode_binding_config, encode_binding_config};

/// Store read/write task state machines and result classes.
pub mod task;

pub use bridge::BridgeRecordTask;
pub use bridge_preview::{BridgePreviewOutcome, BridgePreviewSignatureStage, BridgePreviewTask};
pub use preview::{PreviewOutcome, PreviewSignatureStage, PreviewStoreTask};
pub use task::{
    StoreReadOutcome, StoreResultClass, StoreTaskOutcome, store_read_flow, store_write_flow,
};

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

    fn scope_dir(&self, scope: &Scope) -> PathBuf {
        self.root.join(encode_path_component(&scope.config_id.0))
    }

    /// Versioned setting file for a scope. Kept private so callers locate
    /// settings only through the declared task machines.
    fn binding_file_path(&self, scope: &Scope) -> PathBuf {
        self.scope_dir(scope)
            .join(format!("{}.json", scope.network.as_str()))
    }

    fn lock_file_path(&self, scope: &Scope) -> PathBuf {
        self.scope_dir(scope)
            .join(format!("{}.lock", scope.network.as_str()))
    }

    /// Read the single binding for a scope. A missing file is the initial
    /// unbound state; unreadable, corrupt or unknown-version files are errors.
    fn read_binding(&self, scope: &Scope) -> Result<Binding, SafeError> {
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

    /// Run the conditional write task through its declared state machine.
    fn apply_conditional_task(&self, proposal: &ConditionalWriteProposal) -> StoreTaskOutcome {
        let scope = &proposal.scope;
        let dir = self.scope_dir(scope);
        let mut flow = store_write_flow::State::Accepted;
        if create_private_dir(&dir).is_err() {
            flow = advance_state(flow, store_write_flow::Event::DirectoryFailed);
            return StoreTaskOutcome::new(
                flow,
                StoreWriteResult::NotSubmitted(SafeError::new(
                    SafeErrorCode::WriteNotSubmitted,
                    WRITE_NOT_SUBMITTED,
                )),
            );
        }
        flow = advance_state(flow, store_write_flow::Event::Begin);
        let lock = match acquire_lock(&self.lock_file_path(scope)) {
            Ok(lock) => {
                flow = advance_state(flow, store_write_flow::Event::LockAcquired);
                lock
            }
            Err(_) => {
                flow = advance_state(flow, store_write_flow::Event::LockFailed);
                return StoreTaskOutcome::new(
                    flow,
                    StoreWriteResult::NotSubmitted(SafeError::new(
                        SafeErrorCode::WriteNotSubmitted,
                        WRITE_NOT_SUBMITTED,
                    )),
                );
            }
        };

        let current = match self.read_binding(scope) {
            Ok(binding) => {
                flow = advance_state(flow, store_write_flow::Event::VersionRead);
                binding
            }
            Err(error) => {
                flow = advance_state(flow, store_write_flow::Event::VersionReadFailed);
                return StoreTaskOutcome::new(flow, StoreWriteResult::NotSubmitted(error));
            }
        };
        let next = match plan_conditional_write(&current, proposal) {
            ConditionalWritePlan::NoOp(revision) => {
                flow = advance_state(flow, store_write_flow::Event::UnchangedNoop);
                return StoreTaskOutcome::new(flow, StoreWriteResult::Applied(revision));
            }
            ConditionalWritePlan::Conflict(conflict) => {
                flow = advance_state(flow, store_write_flow::Event::RevisionConflict);
                return StoreTaskOutcome::new(flow, StoreWriteResult::Conflict(conflict));
            }
            ConditionalWritePlan::Write(next) => {
                flow = advance_state(flow, store_write_flow::Event::RevisionCurrent);
                next
            }
        };
        let placement_event = match &proposal.change {
            uniclaviger_data::contracts::BindingChange::Set(_) => store_write_flow::Event::Replaced,
            uniclaviger_data::contracts::BindingChange::Clear => {
                store_write_flow::Event::ClearedMarkerWritten
            }
        };

        let bytes = match encode_binding_config(scope, &next) {
            Ok(bytes) => {
                flow = advance_state(flow, store_write_flow::Event::Encoded);
                bytes
            }
            Err(error) => {
                flow = advance_state(flow, store_write_flow::Event::EncodeFailed);
                return StoreTaskOutcome::new(flow, StoreWriteResult::NotSubmitted(error));
            }
        };
        let (result, final_flow) = self.commit_locked(scope, &bytes, &next, flow, placement_event);
        drop(lock);
        StoreTaskOutcome::new(final_flow, result)
    }

    fn commit_locked(
        &self,
        scope: &Scope,
        bytes: &[u8],
        expected_new: &Binding,
        mut flow: store_write_flow::State,
        placement_event: store_write_flow::Event,
    ) -> (StoreWriteResult, store_write_flow::State) {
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
            flow = advance_state(flow, store_write_flow::Event::TempWriteFailed);
            return (
                StoreWriteResult::NotSubmitted(SafeError::new(
                    SafeErrorCode::WriteNotSubmitted,
                    WRITE_NOT_SUBMITTED,
                )),
                flow,
            );
        }
        flow = advance_state(flow, store_write_flow::Event::TempWritten);
        if fs::rename(&temp_path, &target).is_err() {
            let _ = fs::remove_file(&temp_path);
            flow = advance_state(flow, store_write_flow::Event::ReplaceFailed);
            return (
                StoreWriteResult::NotSubmitted(SafeError::new(
                    SafeErrorCode::WriteNotSubmitted,
                    WRITE_NOT_SUBMITTED,
                )),
                flow,
            );
        }
        flow = advance_state(flow, placement_event);

        let directory_synced = sync_directory(&dir).is_ok();
        let verified = matches!(
            self.read_binding(scope),
            Ok(actual) if actual == *expected_new
        );
        if verified && directory_synced {
            flow = advance_state(flow, store_write_flow::Event::Verified);
            (StoreWriteResult::Applied(expected_new.revision), flow)
        } else if !directory_synced {
            flow = advance_state(flow, store_write_flow::Event::DirectorySyncFailed);
            (
                StoreWriteResult::Uncertain(SafeError::new(
                    SafeErrorCode::WriteUncertain,
                    WRITE_UNCERTAIN,
                )),
                flow,
            )
        } else {
            flow = advance_state(flow, store_write_flow::Event::VerifyFailed);
            (
                StoreWriteResult::Uncertain(SafeError::new(
                    SafeErrorCode::WriteUncertain,
                    WRITE_UNCERTAIN,
                )),
                flow,
            )
        }
    }
}

fn advance_state(
    state: store_write_flow::State,
    event: store_write_flow::Event,
) -> store_write_flow::State {
    state.step(event).unwrap_or_else(|| {
        panic!(
            "store_write_flow has no cell from {:?} on {:?}",
            state, event
        )
    })
}

/// Store read-binding task wrapper used by the host adapter.
pub struct StoreReadTask<'a> {
    store: &'a LocalStore,
}

impl<'a> StoreReadTask<'a> {
    pub fn new(store: &'a LocalStore) -> Self {
        Self { store }
    }

    pub fn run(&self, scope: &Scope) -> StoreReadOutcome {
        let mut flow = store_read_flow::State::Accepted;
        flow = match flow.step(store_read_flow::Event::Begin) {
            Some(next) => next,
            None => unreachable!("store_read_flow declares the begin cell"),
        };
        let result = match self.store.read_binding(scope) {
            Ok(binding) => {
                flow = flow
                    .step(store_read_flow::Event::ReadOk)
                    .expect("store_read_flow declares read ok");
                uniclaviger_data::contracts::ProcessResult::Completed(binding)
            }
            Err(error) => {
                flow = flow
                    .step(store_read_flow::Event::ReadFailed)
                    .expect("store_read_flow declares read failed");
                uniclaviger_data::contracts::ProcessResult::Failed(error)
            }
        };
        StoreReadOutcome::new(flow, result)
    }
}

/// Store conditional write task wrapper used by the host adapter.
pub struct StoreWriteTask<'a> {
    store: &'a LocalStore,
}

impl<'a> StoreWriteTask<'a> {
    pub fn new(store: &'a LocalStore) -> Self {
        Self { store }
    }

    pub fn run(&self, proposal: &ConditionalWriteProposal) -> StoreTaskOutcome {
        self.store.apply_conditional_task(proposal)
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
fn default_config_root() -> Result<PathBuf, SafeError> {
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    resolve_config_root(xdg.as_deref(), home.as_deref())
}

/// Pure path resolution helper for the default store location.
fn resolve_config_root(
    xdg_config_home: Option<&Path>,
    home: Option<&Path>,
) -> Result<PathBuf, SafeError> {
    if let Some(path) = xdg_config_home.filter(|path| path.is_absolute()) {
        return Ok(path.join("uniclaviger"));
    }
    if let Some(path) = home.filter(|path| path.is_absolute()) {
        return Ok(path.join(".config").join("uniclaviger"));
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

/// Private filesystem, lock and atomic-write primitives shared by the two
/// bridge store tasks. Namespaces stay separate; these helpers only enforce
/// private directories, owner-only regular files, symlink rejection, bounded
/// reads, cross-process locking and verified atomic replacement.
mod bridge_fs {
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Read, Write};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::LocalStore;

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    pub(crate) enum FileFault {
        Unreadable,
        Corrupt,
        InvalidVersion,
        Insecure,
    }

    pub(crate) enum WriteFault {
        Exists,
        NotPersisted,
        Uncertain,
    }

    pub(crate) struct PrivateLock {
        file: File,
    }

    impl Drop for PrivateLock {
        fn drop(&mut self) {
            #[cfg(unix)]
            unsafe {
                flock(self.file.as_raw_fd(), LOCK_UN);
            }
            let _ = &self.file;
        }
    }

    pub(crate) fn ensure_namespace(
        store: &LocalStore,
        namespace: &str,
    ) -> Result<PathBuf, FileFault> {
        let root = &store.root;
        match fs::symlink_metadata(root) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                    return Err(FileFault::Insecure);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let mut builder = fs::DirBuilder::new();
                builder.recursive(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                builder.create(root).map_err(|_| FileFault::Unreadable)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(root, fs::Permissions::from_mode(0o700))
                        .map_err(|_| FileFault::Unreadable)?;
                }
            }
            Err(_) => return Err(FileFault::Unreadable),
        }
        let mut dir = root.to_path_buf();
        for component in namespace.split('/') {
            if component.is_empty() || component == "." || component == ".." {
                return Err(FileFault::Insecure);
            }
            dir.push(component);
            ensure_private_dir(&dir)?;
        }
        Ok(dir)
    }

    pub(crate) fn existing_namespace(
        store: &LocalStore,
        namespace: &str,
    ) -> Result<Option<PathBuf>, FileFault> {
        let root = &store.root;
        match fs::symlink_metadata(root) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                    return Err(FileFault::Insecure);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(FileFault::Unreadable),
        }
        let mut dir = root.to_path_buf();
        for component in namespace.split('/') {
            if component.is_empty() || component == "." || component == ".." {
                return Err(FileFault::Insecure);
            }
            dir.push(component);
            match fs::symlink_metadata(&dir) {
                Ok(meta) => validate_private_dir(&meta)?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(_) => return Err(FileFault::Unreadable),
            }
        }
        Ok(Some(dir))
    }

    fn ensure_private_dir(path: &Path) -> Result<(), FileFault> {
        match fs::symlink_metadata(path) {
            Ok(meta) => validate_private_dir(&meta),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let mut builder = fs::DirBuilder::new();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    builder.mode(0o700);
                }
                match builder.create(path) {
                    Ok(()) => {
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::PermissionsExt;
                            fs::set_permissions(path, fs::Permissions::from_mode(0o700))
                                .map_err(|_| FileFault::Unreadable)?;
                        }
                        let meta = fs::symlink_metadata(path).map_err(|_| FileFault::Unreadable)?;
                        validate_private_dir(&meta)
                    }
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                        let meta = fs::symlink_metadata(path).map_err(|_| FileFault::Unreadable)?;
                        validate_private_dir(&meta)
                    }
                    Err(_) => Err(FileFault::Unreadable),
                }
            }
            Err(_) => Err(FileFault::Unreadable),
        }
    }

    #[cfg(unix)]
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    #[cfg(unix)]
    use std::os::unix::io::AsRawFd;

    #[cfg(unix)]
    const O_NOFOLLOW: i32 = if cfg!(target_os = "macos") {
        0x0100
    } else {
        0o400000
    };

    #[cfg(unix)]
    const LOCK_EX: i32 = 2;
    #[cfg(unix)]
    const LOCK_UN: i32 = 8;

    #[cfg(unix)]
    unsafe extern "C" {
        fn flock(fd: i32, operation: i32) -> i32;
        fn geteuid() -> u32;
    }

    #[cfg(unix)]
    fn current_euid() -> u32 {
        unsafe { geteuid() }
    }

    #[cfg(unix)]
    fn owner_matches(meta: &fs::Metadata, expected_uid: u32) -> bool {
        meta.uid() == expected_uid
    }

    fn validate_private_dir(meta: &fs::Metadata) -> Result<(), FileFault> {
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            return Err(FileFault::Insecure);
        }
        #[cfg(unix)]
        {
            if !owner_matches(meta, current_euid()) || (meta.mode() & 0o777) != 0o700 {
                return Err(FileFault::Insecure);
            }
        }
        Ok(())
    }

    fn validate_private_file(meta: &fs::Metadata, max_bytes: usize) -> Result<(), FileFault> {
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(FileFault::Insecure);
        }
        if meta.len() > max_bytes as u64 {
            return Err(FileFault::Insecure);
        }
        #[cfg(unix)]
        {
            if !owner_matches(meta, current_euid()) || (meta.mode() & 0o777) != 0o600 {
                return Err(FileFault::Insecure);
            }
        }
        Ok(())
    }

    fn validate_lock_file(meta: &fs::Metadata) -> Result<(), FileFault> {
        validate_private_file(meta, 4096)?;
        if meta.len() > 4096 {
            return Err(FileFault::Insecure);
        }
        Ok(())
    }

    pub(crate) fn acquire_lock(dir: &Path) -> Result<PrivateLock, FileFault> {
        let path = dir.join(".lock");
        for _ in 0..2 {
            match fs::symlink_metadata(&path) {
                Ok(meta) => validate_lock_file(&meta)?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    let mut options = OpenOptions::new();
                    options.create_new(true).read(true).write(true);
                    #[cfg(unix)]
                    {
                        options.mode(0o600);
                        options.custom_flags(O_NOFOLLOW);
                    }
                    match options.open(&path) {
                        Ok(file) => {
                            #[cfg(unix)]
                            file.set_permissions(fs::Permissions::from_mode(0o600))
                                .map_err(|_| FileFault::Unreadable)?;
                            let meta = file.metadata().map_err(|_| FileFault::Unreadable)?;
                            validate_lock_file(&meta)?;
                            lock_exclusive(&file)?;
                            return Ok(PrivateLock { file });
                        }
                        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                        Err(_) => return Err(FileFault::Unreadable),
                    }
                }
                Err(_) => return Err(FileFault::Unreadable),
            }
            let mut options = OpenOptions::new();
            options.read(true).write(true);
            #[cfg(unix)]
            options.custom_flags(O_NOFOLLOW);
            let file = options.open(&path).map_err(|_| FileFault::Insecure)?;
            let meta = file.metadata().map_err(|_| FileFault::Unreadable)?;
            validate_lock_file(&meta)?;
            lock_exclusive(&file)?;
            return Ok(PrivateLock { file });
        }
        Err(FileFault::Unreadable)
    }

    #[cfg(unix)]
    fn lock_exclusive(file: &File) -> Result<(), FileFault> {
        loop {
            let result = unsafe { flock(file.as_raw_fd(), LOCK_EX) };
            if result == 0 {
                return Ok(());
            }
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(FileFault::Unreadable);
        }
    }

    #[cfg(not(unix))]
    fn lock_exclusive(_file: &File) -> Result<(), FileFault> {
        Ok(())
    }

    pub(crate) fn read_file(
        dir: &Path,
        file_name: &str,
        max_bytes: usize,
    ) -> Result<Option<Vec<u8>>, FileFault> {
        let path = dir.join(file_name);
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(FileFault::Unreadable),
        };
        validate_private_file(&meta, max_bytes)?;
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(O_NOFOLLOW);
        let file = options.open(&path).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                FileFault::Unreadable
            } else {
                FileFault::Insecure
            }
        })?;
        let meta = file.metadata().map_err(|_| FileFault::Unreadable)?;
        validate_private_file(&meta, max_bytes)?;
        let mut limited = file.take((max_bytes as u64) + 1);
        let mut bytes = Vec::new();
        limited
            .read_to_end(&mut bytes)
            .map_err(|_| FileFault::Unreadable)?;
        if bytes.len() > max_bytes {
            return Err(FileFault::Insecure);
        }
        Ok(Some(bytes))
    }

    pub(crate) fn write_atomic(
        dir: &Path,
        file_name: &str,
        temp_prefix: &str,
        bytes: &[u8],
        create_only: bool,
        max_bytes: usize,
    ) -> Result<(), WriteFault> {
        let target = dir.join(file_name);
        let temp_name = format!(
            ".{}.tmp-{}-{}",
            temp_prefix,
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        );
        let temp_path = dir.join(temp_name);
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            options.mode(0o600);
            options.custom_flags(O_NOFOLLOW);
        }
        let mut file = match options.open(&temp_path) {
            Ok(file) => file,
            Err(_) => return Err(WriteFault::NotPersisted),
        };
        if file
            .set_permissions(fs::Permissions::from_mode(0o600))
            .is_err()
        {
            let _ = fs::remove_file(&temp_path);
            return Err(WriteFault::NotPersisted);
        }
        if file.write_all(bytes).is_err() {
            let _ = fs::remove_file(&temp_path);
            return Err(WriteFault::NotPersisted);
        }
        if file.sync_all().is_err() {
            let _ = fs::remove_file(&temp_path);
            return Err(WriteFault::NotPersisted);
        }
        drop(file);
        if create_only {
            match fs::symlink_metadata(&target) {
                Ok(_) => {
                    let _ = fs::remove_file(&temp_path);
                    return Err(WriteFault::Exists);
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(_) => {
                    let _ = fs::remove_file(&temp_path);
                    return Err(WriteFault::NotPersisted);
                }
            }
        }
        if fs::rename(&temp_path, &target).is_err() {
            let _ = fs::remove_file(&temp_path);
            return Err(WriteFault::NotPersisted);
        }
        if sync_directory(dir).is_err() {
            return Err(WriteFault::Uncertain);
        }
        match read_file(dir, file_name, max_bytes) {
            Ok(Some(actual)) if actual == bytes => Ok(()),
            _ => Err(WriteFault::Uncertain),
        }
    }

    pub(crate) fn remove_file(dir: &Path, file_name: &str) {
        let _ = fs::remove_file(dir.join(file_name));
        let _ = sync_directory(dir);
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
}
