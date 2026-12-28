//! Profile-specific EVM RPC endpoint policy.
//!
//! Resolution order is the network-specific flag, then that network's own
//! environment value, then that profile's public default. Blank candidates are
//! skipped; the first non-blank candidate must be a valid `http(s)` URL with a
//! host and no credentials or fragment. An invalid first non-blank candidate
//! is rejected immediately and never falls back to a lower layer or the other
//! EVM network.
//!
//! This module takes candidate strings explicitly. It never reads process
//! environment variables, config files or Solana endpoint settings.

use uniclaviger_data::bridge::BridgeChain;

use crate::{EvmError, EvmProfile};

/// Which layer selected the resolved EVM endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EndpointSource {
    Flag,
    Env,
    PublicDefault,
}

/// One resolved, profile-bound EVM RPC endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedEndpoint {
    profile: BridgeChain,
    url: String,
    source: EndpointSource,
}

impl ResolvedEndpoint {
    pub fn profile(&self) -> BridgeChain {
        self.profile
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn source(&self) -> EndpointSource {
        self.source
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

/// Resolve one profile's endpoint from its explicit flag and environment
/// candidates or its public default.
pub fn resolve_endpoint(
    profile: &EvmProfile,
    flag: Option<&str>,
    env: Option<&str>,
) -> Result<ResolvedEndpoint, EvmError> {
    for (candidate, source) in [(flag, EndpointSource::Flag), (env, EndpointSource::Env)] {
        let Some(raw) = candidate else {
            continue;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !valid_endpoint_url(trimmed) {
            return Err(EvmError::EndpointRejected);
        }
        return Ok(ResolvedEndpoint {
            profile: profile.chain(),
            url: trimmed.to_string(),
            source,
        });
    }
    let default = profile.public_rpc_default();
    if !valid_endpoint_url(default) {
        return Err(EvmError::EndpointRejected);
    }
    Ok(ResolvedEndpoint {
        profile: profile.chain(),
        url: default.to_string(),
        source: EndpointSource::PublicDefault,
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
