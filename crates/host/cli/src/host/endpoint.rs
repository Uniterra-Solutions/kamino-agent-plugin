//! Host runtime endpoint selection and validation.
//!
//! This module is the single owner of built-in endpoint defaults, the
//! flag-then-environment-then-default candidate order for the read-only
//! query/position Solana RPC, Portfolio and Metrics endpoints, and their URL
//! format validation. Plugins only receive one already-validated endpoint;
//! no plugin default, fallback or alternate network setting participates.
//!
//! The terminal CLI grammar resolves each bridge EVM endpoint from its own
//! network-specific flag, environment value and public default and rejects the
//! first non-blank invalid candidate without fallback. This Host runtime hands
//! those selected endpoints to the EVM adapter only for validation and
//! immutable profile binding, resolves the bridge Solana mainnet candidate once
//! here, and never lets Solana settings participate in EVM or Iris resolution.

use std::fmt;

use uniclaviger_cctp::IrisConfig;
use uniclaviger_data::bridge::{BridgeChain, BridgeError, BridgeErrorCode, BridgeStage};
use uniclaviger_data::contracts::StopReason;
use uniclaviger_data::shapes::{Network, SafeError};
use uniclaviger_evm::{EvmError, EvmProfile, ResolvedEndpoint, resolve_endpoint};
use uniclaviger_rpc::PositionReadEndpoint;
use uniclaviger_tx_submit::{Commitment, TxSubmitConfig};

use super::bridge::{BridgeEndpointsError, bridge_error};

/// Host runtime built-in Portfolio API base endpoint on mainnet-beta.
pub(super) const DEFAULT_PORTFOLIO_URL: &str = "https://api.kamino.finance";
/// Host runtime built-in Metrics API base endpoint on mainnet-beta.
pub(super) const DEFAULT_METRICS_URL: &str = "https://api.kamino.finance";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EndpointError {
    Blank,
    Unsupported,
    Malformed,
}

impl EndpointError {
    pub(super) fn stop_reason(self) -> StopReason {
        match self {
            EndpointError::Blank | EndpointError::Unsupported => StopReason::Unsupported,
            EndpointError::Malformed => StopReason::SourceFailed,
        }
    }
}

/// One validated Host endpoint. `Debug` never prints the URL because provider
/// URLs may contain credentials in their path or query.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct HostEndpoint {
    url: String,
}

impl HostEndpoint {
    pub(super) fn parse(raw: &str) -> Result<Self, EndpointError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(EndpointError::Blank);
        }
        let lower = trimmed.to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://")) {
            return Err(EndpointError::Unsupported);
        }
        if lower.contains("devnet") || lower.contains("testnet") {
            return Err(EndpointError::Unsupported);
        }
        match PositionReadEndpoint::parse(trimmed) {
            Ok(endpoint) => Ok(Self {
                url: endpoint.as_str().to_string(),
            }),
            Err(_) => Err(EndpointError::Malformed),
        }
    }

    pub(super) fn as_str(&self) -> &str {
        &self.url
    }
}

impl fmt::Debug for HostEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HostEndpoint(<redacted>)")
    }
}

/// Validated endpoint or a pre-classified Host rejection reason. The raw
/// rejected candidate is never retained so credentials cannot leak.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum EndpointSetting {
    Endpoint(HostEndpoint),
    Rejected(StopReason),
}

impl EndpointSetting {
    pub(super) fn parse_rpc(raw: &str) -> Self {
        match rpc_endpoint_state(raw) {
            Ok(endpoint) => Self::Endpoint(endpoint),
            Err(reason) => Self::Rejected(reason),
        }
    }

    pub(super) fn parse_service(raw: &str) -> Self {
        match HostEndpoint::parse(raw) {
            Ok(endpoint) => Self::Endpoint(endpoint),
            Err(_) => Self::Rejected(StopReason::SourceFailed),
        }
    }

    pub(super) fn into_rpc_state(self) -> Result<HostEndpoint, StopReason> {
        match self {
            Self::Endpoint(endpoint) => Ok(endpoint),
            Self::Rejected(reason) => Err(reason),
        }
    }

    pub(super) fn into_option_string(self) -> Option<String> {
        match self {
            Self::Endpoint(endpoint) => Some(endpoint.as_str().to_string()),
            Self::Rejected(_) => None,
        }
    }
}

/// First trimmed non-blank candidate in flag-then-environment order.
pub(super) fn choose_candidate<'a>(flag: Option<&'a str>, env: Option<&'a str>) -> Option<&'a str> {
    for raw in [flag, env] {
        let Some(raw) = raw else {
            continue;
        };
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Some(trimmed);
        }
    }
    None
}

/// Host outbound URL guard used by the HTTP/RPC adapters before touching the
/// network. Unvalidated values fail closed without a connection attempt.
pub(super) fn is_valid_outbound_url(url: &str) -> bool {
    HostEndpoint::parse(url).is_ok()
}

/// Validate and construct the single immutable position RPC endpoint.
pub(super) fn parse_position_endpoint(raw: &str) -> Result<PositionReadEndpoint, EndpointError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(EndpointError::Blank);
    }
    PositionReadEndpoint::parse(trimmed).map_err(|_| EndpointError::Malformed)
}

pub(super) fn rpc_endpoint_state(raw: &str) -> Result<HostEndpoint, StopReason> {
    HostEndpoint::parse(raw).map_err(EndpointError::stop_reason)
}

/// Resolved bridge endpoints for one invocation. EVM endpoints are typed by
/// their immutable profile and cannot be interchanged.
#[derive(Debug, Clone)]
pub struct BridgeEndpoints {
    ethereum: ResolvedEndpoint,
    arbitrum: ResolvedEndpoint,
    iris: IrisConfig,
    solana_rpc_url: String,
}

impl BridgeEndpoints {
    /// Build independently verified endpoints from the parsed bridge command
    /// values and the existing Solana mainnet RPC setting.
    pub fn from_parsed(
        ethereum_rpc_url: &str,
        arbitrum_rpc_url: &str,
        iris_url: &str,
        solana_rpc_url: Option<&str>,
    ) -> Result<Self, BridgeEndpointsError> {
        let ethereum = resolve_endpoint(EvmProfile::ethereum_mainnet(), ethereum_rpc_url)
            .map_err(BridgeEndpointsError::Evm)?;
        let arbitrum = resolve_endpoint(EvmProfile::arbitrum_one(), arbitrum_rpc_url)
            .map_err(BridgeEndpointsError::Evm)?;
        let iris = IrisConfig::new(iris_url).map_err(|_: SafeError| {
            BridgeEndpointsError::Bridge(bridge_error(
                BridgeErrorCode::InvalidInput,
                BridgeStage::Resolve,
                false,
                "invalid Iris endpoint",
            ))
        })?;
        let solana =
            choose_candidate(solana_rpc_url, None).unwrap_or(crate::host::DEFAULT_MAINNET_RPC_URL);
        TxSubmitConfig::new(Network::MainnetBeta, solana, Commitment::Confirmed).map_err(|_| {
            BridgeEndpointsError::Bridge(bridge_error(
                BridgeErrorCode::InvalidInput,
                BridgeStage::Resolve,
                false,
                "invalid Solana mainnet RPC endpoint",
            ))
        })?;
        Ok(Self {
            ethereum,
            arbitrum,
            iris,
            solana_rpc_url: solana.to_string(),
        })
    }

    pub fn evm(&self, chain: BridgeChain) -> Result<&ResolvedEndpoint, BridgeError> {
        match chain {
            BridgeChain::EthereumMainnet => Ok(&self.ethereum),
            BridgeChain::ArbitrumOne => Ok(&self.arbitrum),
            BridgeChain::SolanaMainnetBeta => Err(bridge_error(
                BridgeErrorCode::UnsupportedRoute,
                BridgeStage::Resolve,
                false,
                "select an approved EVM chain profile",
            )),
        }
    }

    pub fn iris(&self) -> &IrisConfig {
        &self.iris
    }

    pub fn solana_rpc_url(&self) -> &str {
        &self.solana_rpc_url
    }
}

impl From<EvmError> for BridgeEndpointsError {
    fn from(error: EvmError) -> Self {
        Self::Evm(error)
    }
}

#[cfg(test)]
mod tests {
    use super::{EndpointError, HostEndpoint, choose_candidate};

    #[test]
    fn endpoint_candidate_uses_nonblank_flag_then_nonblank_env_then_none() {
        assert_eq!(
            choose_candidate(
                Some("  https://flag.example/rpc  "),
                Some("https://env.example/rpc"),
            ),
            Some("https://flag.example/rpc")
        );
        assert_eq!(
            choose_candidate(None, Some("  https://env.example/rpc  ")),
            Some("https://env.example/rpc")
        );
        assert_eq!(
            choose_candidate(Some("   "), Some("https://env.example/rpc")),
            Some("https://env.example/rpc")
        );
        assert_eq!(choose_candidate(Some(""), Some("   ")), None);
        assert_eq!(choose_candidate(None, None), None);
    }

    #[test]
    fn host_endpoint_validates_format_and_rejects_other_networks() {
        let valid = HostEndpoint::parse("  https://rpc.example:8443/rpc?key=secret  ").unwrap();
        assert_eq!(valid.as_str(), "https://rpc.example:8443/rpc?key=secret");
        let debug = format!("{valid:?}");
        assert!(debug.contains("<redacted>"));
        assert!(!debug.contains("secret"));
        for raw in [
            "",
            "   ",
            "ftp://rpc.example/rpc",
            "https://user:pass@rpc.example/rpc",
            "https://rpc.example/rpc#fragment",
            "https://api.devnet.solana.com",
            "https://api.testnet.solana.com",
            "https://rpc.example/r pc",
            "not-a-url",
        ] {
            assert!(HostEndpoint::parse(raw).is_err(), "raw={raw:?}");
        }
        assert_eq!(HostEndpoint::parse(""), Err(EndpointError::Blank));
        assert_eq!(
            HostEndpoint::parse("ftp://rpc.example/rpc"),
            Err(EndpointError::Unsupported)
        );
        assert_eq!(
            HostEndpoint::parse("https://user:pass@rpc.example/rpc"),
            Err(EndpointError::Malformed)
        );
    }
}
