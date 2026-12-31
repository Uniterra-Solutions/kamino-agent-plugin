//! Host runtime endpoint selection.
//!
//! This module is the single owner of built-in endpoint defaults and the
//! flag-then-environment-then-default candidate order for the read-only
//! query/position Solana RPC, Portfolio and Metrics endpoints. URL format
//! validation lives in the shared Host HTTP adapter (`host/http.rs`); plugins
//! only receive one already-validated URL and transport, with no plugin
//! default, fallback or alternate network setting participating.
//!
//! The terminal CLI grammar is the single owner of each bridge endpoint's
//! network-specific flag > environment > public-default candidate selection
//! and CLI URL-format gate, rejecting the first non-blank invalid candidate
//! without fallback. This Host runtime hands those selected endpoints to their
//! adapters: EVM endpoints only for received-endpoint validation and immutable
//! profile binding, the Iris endpoint to the CCTP Iris adapter (which owns Iris
//! HTTP request construction, HTTP/HTML/shape/transport classification and
//! bounded diagnostics), and resolves the bridge Solana mainnet candidate once
//! here. Solana settings never participate in EVM or Iris resolution.

use uniclaviger_cctp::{
    IrisConfig, ResolveEndpointInput, ResolveEndpointOutcome, ResolveEndpointTask,
};
use uniclaviger_data::bridge::{BridgeChain, BridgeError, BridgeErrorCode, BridgeStage};
use uniclaviger_data::contracts::StopReason;
use uniclaviger_data::shapes::Network;
use uniclaviger_evm::{EvmError, EvmProfile, ResolvedEndpoint, resolve_endpoint};
use uniclaviger_rpc::PositionReadEndpoint;
use uniclaviger_tx_submit::{Commitment, TxSubmitConfig};

use super::bridge::{BridgeEndpointsError, bridge_error};
use super::http::{EndpointError, HostEndpoint};

/// Host runtime built-in Portfolio API base endpoint on mainnet-beta.
pub(super) const DEFAULT_PORTFOLIO_URL: &str = "https://api.kamino.finance";
/// Host runtime built-in Metrics API base endpoint on mainnet-beta.
pub(super) const DEFAULT_METRICS_URL: &str = "https://api.kamino.finance";

/// Built-in Portfolio endpoint validated by the shared HTTP adapter.
pub(super) fn default_portfolio_endpoint() -> HostEndpoint {
    HostEndpoint::parse(DEFAULT_PORTFOLIO_URL).expect("built-in portfolio endpoint is valid")
}

/// Built-in Metrics endpoint validated by the shared HTTP adapter.
pub(super) fn default_metrics_endpoint() -> HostEndpoint {
    HostEndpoint::parse(DEFAULT_METRICS_URL).expect("built-in metrics endpoint is valid")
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
        let iris = match ResolveEndpointTask::new().run(ResolveEndpointInput {
            base_url: iris_url.to_string(),
        }) {
            ResolveEndpointOutcome::Endpoint(config) => config,
            ResolveEndpointOutcome::Rejected(error) => {
                return Err(BridgeEndpointsError::Iris(error));
            }
        };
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
    use super::choose_candidate;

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
}
