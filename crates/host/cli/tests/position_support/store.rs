//! Filesystem-backed temporary store and cross-process shared temp root.
//!
//! Nothing here lives in process memory only: every record, marker, binding
//! and snapshot is a real file under an owner-only temporary directory. A
//! child process can open the same root with [`TempRoot::open_shared`].
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use kamino_agent_data::contracts::{
    BindingChange, ConditionalWriteProposal, ProcessResult, StoreWriteResult,
};
use kamino_agent_data::shapes::{Binding, Network, Revision, Scope, WalletAddress};
use kamino_agent_plugin_store::{LocalStore, StoreReadTask, StoreWriteTask};

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// One regular file captured from a temp root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSnapshot {
    pub relative_path: String,
    pub bytes: Vec<u8>,
}

/// Owner-only temporary directory backed by the real filesystem.
#[derive(Debug)]
pub struct TempRoot {
    path: PathBuf,
    owned: bool,
}

impl TempRoot {
    /// Create a fresh unique temp root owned by this handle. It is removed on
    /// drop.
    pub fn new(prefix: &str) -> Self {
        let safe: String = prefix
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(8)
            .collect();
        let suffix = if safe.is_empty() {
            String::new()
        } else {
            format!("-{safe}")
        };
        let path = std::env::temp_dir().join(format!(
            "kp-{}-{}{suffix}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        create_private_dir(&path).expect("create temp root");
        Self { path, owned: true }
    }

    /// Open an existing temp root created by another process. The opener does
    /// not remove it on drop.
    pub fn open_shared(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        assert!(
            path.is_dir(),
            "shared temp root must already exist: {}",
            path.display()
        );
        Self { path, owned: false }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn join(&self, relative: impl AsRef<Path>) -> PathBuf {
        self.path.join(relative)
    }

    pub fn store(&self) -> LocalStore {
        LocalStore::new(&self.path)
    }

    /// Create an owner-only subdirectory under this root.
    pub fn directory(&self, relative: impl AsRef<Path>) -> PathBuf {
        let path = self.path.join(relative);
        create_private_dir(&path).expect("create temp subdirectory");
        path
    }

    /// Write one file below the root, creating parent directories.
    pub fn write_file(&self, relative: impl AsRef<Path>, bytes: &[u8]) -> PathBuf {
        let relative = relative.as_ref();
        let path = self.path.join(relative);
        if let Some(parent) = path.parent() {
            create_private_dir(parent).expect("create temp file parent");
        }
        fs::write(&path, bytes).expect("write temp file");
        path
    }

    pub fn read_file(&self, relative: impl AsRef<Path>) -> Vec<u8> {
        fs::read(self.path.join(relative)).expect("read temp file")
    }

    /// Path for one temporary Unix socket inside the root. Unix socket paths
    /// are length-bounded; the short root prefix keeps this under the limit.
    pub fn socket_path(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    /// Owner-only HOME/XDG directory for a sandboxed CLI subprocess.
    pub fn isolated_home(&self) -> PathBuf {
        self.directory("xdg")
    }

    /// Snapshot every regular file under the root (sockets are skipped).
    pub fn snapshot_files(&self) -> Vec<FileSnapshot> {
        fn collect(root: &Path, dir: &Path, out: &mut Vec<FileSnapshot>) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(metadata) = fs::symlink_metadata(&path) else {
                    continue;
                };
                if metadata.file_type().is_symlink() {
                    let relative = path.strip_prefix(root).unwrap_or(&path);
                    out.push(FileSnapshot {
                        relative_path: relative.to_string_lossy().to_string(),
                        bytes: b"<symlink>".to_vec(),
                    });
                } else if metadata.is_dir() {
                    collect(root, &path, out);
                } else if metadata.is_file() {
                    let relative = path.strip_prefix(root).unwrap_or(&path);
                    out.push(FileSnapshot {
                        relative_path: relative.to_string_lossy().to_string(),
                        bytes: fs::read(&path).unwrap_or_default(),
                    });
                }
            }
        }
        let mut out = Vec::new();
        collect(&self.path, &self.path, &mut out);
        out.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
        out
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        if self.owned {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

fn create_private_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        if path.exists() {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
            return Ok(());
        }
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        let result = builder.create(path);
        if result.is_ok() {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
        }
        result
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(path)
    }
}

/// Default scope used by offline harness bindings.
pub fn test_scope() -> Scope {
    Scope::new("default", Network::MainnetBeta)
}

/// Bind a wallet into the temp root through the real `StoreWriteTask`.
pub fn bind_wallet(
    root: &TempRoot,
    scope: &Scope,
    expected_revision: Revision,
    wallet: &WalletAddress,
) -> StoreWriteResult {
    let store = root.store();
    let proposal = ConditionalWriteProposal {
        scope: scope.clone(),
        expected_revision,
        change: BindingChange::Set(wallet.clone()),
    };
    StoreWriteTask::new(&store).run(&proposal).result
}

/// Read the binding from the temp root through the real `StoreReadTask`.
pub fn read_binding(root: &TempRoot, scope: &Scope) -> Binding {
    let store = root.store();
    match StoreReadTask::new(&store).run(scope).result {
        ProcessResult::Completed(binding) => binding,
        ProcessResult::Refused(error)
        | ProcessResult::Unavailable(error)
        | ProcessResult::Failed(error) => panic!("store read failed: {error:?}"),
    }
}
