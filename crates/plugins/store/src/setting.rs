//! Private local-setting file encoding and decoding for the store plugin.
//!
//! Unknown versions, corrupt content and mismatched scopes are reported
//! explicitly and never fall back to an unbound binding.

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use uniclaviger_data::positions::CONFIG_VERSION;
use uniclaviger_data::shapes::{Binding, SafeError, SafeErrorCode, Scope};

use crate::task::ReadBindingOutcome;
use crate::{SETTING_CORRUPT, SETTING_INSECURE, SETTING_INVALID_VERSION, SETTING_UNREADABLE};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct StoredBindingSetting {
    config_version: String,
    scope: Scope,
    binding: Binding,
}

/// Why stored binding bytes could not be adopted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfigDecodeError {
    /// A version other than the supported config version was present.
    InvalidVersion,
    /// Bytes were not a valid setting for this scope.
    Corrupt,
}

/// Decode a versioned local setting for one scope.
pub(crate) fn decode_binding_config(
    scope: &Scope,
    bytes: &[u8],
) -> Result<Binding, ConfigDecodeError> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| ConfigDecodeError::Corrupt)?;
    let version = value
        .get("config_version")
        .and_then(|value| value.as_str())
        .ok_or(ConfigDecodeError::Corrupt)?;
    if version != CONFIG_VERSION {
        return Err(ConfigDecodeError::InvalidVersion);
    }
    let stored: StoredBindingSetting =
        serde_json::from_value(value).map_err(|_| ConfigDecodeError::Corrupt)?;
    if stored.config_version != CONFIG_VERSION {
        return Err(ConfigDecodeError::InvalidVersion);
    }
    if stored.scope != *scope {
        return Err(ConfigDecodeError::Corrupt);
    }
    Ok(stored.binding)
}

/// Read and classify one scope setting. Missing files are Absent; valid
/// version-decoded content is a Binding; unreadable files, corrupt bytes,
/// unsupported versions and symlink/non-regular or non-private files are
/// answered here so the store task machine has a single owner for absent,
/// corrupt and insecure outcomes.
pub(crate) fn read_binding_setting(scope: &Scope, path: &Path) -> ReadBindingOutcome {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return ReadBindingOutcome::Absent,
        Err(_) => {
            return ReadBindingOutcome::Unavailable(SafeError::new(
                SafeErrorCode::SettingUnreadable,
                SETTING_UNREADABLE,
            ));
        }
    };
    if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
        return ReadBindingOutcome::Insecure(SafeError::new(
            SafeErrorCode::SettingUnreadable,
            SETTING_UNREADABLE,
        ));
    }
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return ReadBindingOutcome::Absent,
        Err(_) => {
            return ReadBindingOutcome::Unavailable(SafeError::new(
                SafeErrorCode::SettingUnreadable,
                SETTING_UNREADABLE,
            ));
        }
    };
    match decode_binding_config(scope, &bytes) {
        Ok(binding) => {
            if !private_binding_file(&metadata) {
                return ReadBindingOutcome::Insecure(SafeError::new(
                    SafeErrorCode::SettingCorrupt,
                    SETTING_INSECURE,
                ));
            }
            ReadBindingOutcome::Binding(binding)
        }
        Err(ConfigDecodeError::InvalidVersion) => {
            ReadBindingOutcome::InvalidVersion(SafeError::new(
                SafeErrorCode::SettingInvalidVersion,
                SETTING_INVALID_VERSION,
            ))
        }
        Err(ConfigDecodeError::Corrupt) => ReadBindingOutcome::Corrupt(SafeError::new(
            SafeErrorCode::SettingCorrupt,
            SETTING_CORRUPT,
        )),
    }
}

#[cfg(unix)]
fn private_binding_file(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;

    unsafe extern "C" {
        fn geteuid() -> u32;
    }

    let euid = unsafe { geteuid() };
    metadata.uid() == euid && (metadata.mode() & 0o777) == 0o600
}

#[cfg(not(unix))]
fn private_binding_file(_metadata: &fs::Metadata) -> bool {
    true
}

/// Encode a versioned local setting for one scope.
pub(crate) fn encode_binding_config(
    scope: &Scope,
    binding: &Binding,
) -> Result<Vec<u8>, SafeError> {
    let stored = StoredBindingSetting {
        config_version: CONFIG_VERSION.to_string(),
        scope: scope.clone(),
        binding: binding.clone(),
    };
    let mut bytes = serde_json::to_vec_pretty(&stored).map_err(|_| {
        SafeError::new(
            SafeErrorCode::ContractViolation,
            "local binding setting could not be encoded",
        )
    })?;
    bytes.push(b'\n');
    Ok(bytes)
}
