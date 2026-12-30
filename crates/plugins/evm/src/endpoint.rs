//! Profile-bound EVM RPC endpoint validation.
//!
//! The CLI grammar resolves each EVM network's endpoint from its own
//! network-specific flag, then that network's environment value, then the
//! immutable profile's public default; blank candidates are skipped and the
//! first non-blank invalid candidate is rejected without any fallback, and
//! Solana settings never participate. The Host runtime hands one already
//! selected endpoint per profile to this adapter.
//!
//! This module only validates that received endpoint string, binds it to the
//! immutable profile and rejects interchange between Ethereum Mainnet,
//! Arbitrum One and Solana. It never selects defaults, reads flags, process
//! environment variables, config files or Solana endpoint settings, and never
//! falls back to a lower layer or the other EVM network.

use uniclaviger_data::bridge::BridgeChain;

use crate::{EvmError, EvmProfile};

/// One profile-bound EVM RPC endpoint received from the Host runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedEndpoint {
    profile: BridgeChain,
    url: String,
}

impl ResolvedEndpoint {
    pub fn profile(&self) -> BridgeChain {
        self.profile
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// Reject an endpoint resolved for a different EVM profile.
    pub fn verify_profile(&self, profile: &EvmProfile) -> Result<(), EvmError> {
        if self.profile == profile.chain() {
            Ok(())
        } else {
            Err(EvmError::EndpointProfileMismatch)
        }
    }
}

/// The endpoint policy identity of one EVM profile. Comparing all four fields
/// makes a cross-wired flag, environment variable or public default explicit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointPolicyMetadata {
    profile_id: String,
    flag: String,
    env: String,
    public_rpc_default: String,
}

impl EndpointPolicyMetadata {
    pub fn new(
        profile_id: impl Into<String>,
        flag: impl Into<String>,
        env: impl Into<String>,
        public_rpc_default: impl Into<String>,
    ) -> Self {
        Self {
            profile_id: profile_id.into(),
            flag: flag.into(),
            env: env.into(),
            public_rpc_default: public_rpc_default.into(),
        }
    }

    pub fn profile_id(&self) -> &str {
        &self.profile_id
    }

    pub fn flag(&self) -> &str {
        &self.flag
    }

    pub fn env(&self) -> &str {
        &self.env
    }

    pub fn public_rpc_default(&self) -> &str {
        &self.public_rpc_default
    }
}

/// Verify that an observed endpoint policy uses only this profile's flag,
/// environment variable, public default and profile id.
pub fn verify_endpoint_policy(
    profile: &EvmProfile,
    metadata: &EndpointPolicyMetadata,
) -> Result<(), EvmError> {
    if metadata.profile_id() == profile.profile_id()
        && metadata.flag() == profile.endpoint_flag()
        && metadata.env() == profile.endpoint_env()
        && metadata.public_rpc_default() == profile.public_rpc_default()
    {
        Ok(())
    } else {
        Err(EvmError::EndpointProfileMismatch)
    }
}

/// Validate one already-selected endpoint and bind it to `profile`.
///
/// Blank or malformed values are rejected with `EndpointRejected`; there is no
/// default, environment candidate or alternate network fallback in this
/// adapter.
pub fn resolve_endpoint(
    profile: &EvmProfile,
    received: &str,
) -> Result<ResolvedEndpoint, EvmError> {
    let trimmed = received.trim();
    if !valid_endpoint_url(trimmed) {
        return Err(EvmError::EndpointRejected);
    }
    Ok(ResolvedEndpoint {
        profile: profile.chain(),
        url: trimmed.to_string(),
    })
}

fn valid_port(port: &str) -> bool {
    !port.is_empty()
        && port.bytes().all(|byte| byte.is_ascii_digit())
        && port.parse::<u16>().map(|value| value > 0).unwrap_or(false)
}

fn valid_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    if host
        .bytes()
        .any(|byte| !(byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'.'))
    {
        return false;
    }
    if host.bytes().all(|byte| byte == b'.' || byte == b'-') {
        return false;
    }
    true
}

fn valid_endpoint_url(raw: &str) -> bool {
    if raw.is_empty()
        || raw.len() > 2048
        || raw.chars().any(|ch| ch.is_whitespace() || ch.is_control())
        || raw.contains('#')
        || raw.contains('\\')
    {
        return false;
    }
    let Some((scheme, rest)) = raw.split_once("://") else {
        return false;
    };
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) {
        return false;
    }
    if rest.is_empty() || rest.contains("://") {
        return false;
    }
    let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    if let Some(bracketed) = authority.strip_prefix('[') {
        let Some((host, after)) = bracketed.split_once(']') else {
            return false;
        };
        if host.is_empty()
            || !host
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b':' || byte == b'.')
            || !host.bytes().any(|byte| byte.is_ascii_hexdigit())
        {
            return false;
        }
        if !after.is_empty() {
            let Some(port) = after.strip_prefix(':') else {
                return false;
            };
            if !valid_port(port) {
                return false;
            }
        }
    } else {
        let mut parts = authority.split(':');
        let host = parts.next().unwrap_or("");
        let port = parts.next();
        if parts.next().is_some() || !valid_host(host) {
            return false;
        }
        if let Some(port) = port
            && !valid_port(port)
        {
            return false;
        }
    }
    let tail = &rest[authority_end..];
    if tail.bytes().any(|byte| {
        byte < 0x21
            || byte > 0x7e
            || matches!(byte, b'<' | b'>' | b'"' | b'`' | b'{' | b'}' | b'|' | b'^')
    }) {
        return false;
    }
    true
}
