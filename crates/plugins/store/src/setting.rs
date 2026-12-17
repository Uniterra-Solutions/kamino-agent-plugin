//! Private local-setting file encoding and decoding for the store plugin.
//!
//! Unknown versions, corrupt content and mismatched scopes are reported
//! explicitly and never fall back to an unbound binding.

use kamino_agent_data::positions::CONFIG_VERSION;
use kamino_agent_data::shapes::{Binding, SafeError, SafeErrorCode, Scope};
use serde::{Deserialize, Serialize};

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
