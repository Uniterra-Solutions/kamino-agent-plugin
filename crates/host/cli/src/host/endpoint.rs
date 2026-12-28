//! Bridge endpoint assembly and independent profile verification.
//!
//! The frozen terminal grammar resolves `--ethereum-rpc-url`,
//! `--arbitrum-rpc-url` and `--iris-url` (flag, then network-specific env, then
//! public default). This module re-verifies each selected EVM endpoint against
//! its own immutable profile and binds the Solana mainnet endpoint separately.
//! Solana settings never participate in EVM or Iris resolution.

use uniclaviger_cctp::IrisConfig;
use uniclaviger_data::bridge::{BridgeChain, BridgeError, BridgeErrorCode, BridgeStage};
use uniclaviger_data::shapes::{Network, SafeError};
use uniclaviger_evm::{EvmError, EvmProfile, ResolvedEndpoint, resolve_endpoint};
use uniclaviger_tx_submit::{Commitment, TxSubmitConfig};

use super::bridge::{BridgeEndpointsError, bridge_error};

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
        let ethereum =
            resolve_endpoint(EvmProfile::ethereum_mainnet(), Some(ethereum_rpc_url), None)
                .map_err(BridgeEndpointsError::Evm)?;
        let arbitrum = resolve_endpoint(EvmProfile::arbitrum_one(), Some(arbitrum_rpc_url), None)
            .map_err(BridgeEndpointsError::Evm)?;
        let iris = IrisConfig::new(iris_url).map_err(|_: SafeError| {
            BridgeEndpointsError::Bridge(bridge_error(
                BridgeErrorCode::InvalidInput,
                BridgeStage::Resolve,
                false,
                "invalid Iris endpoint",
            ))
        })?;
        let solana = solana_rpc_url
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(crate::host::DEFAULT_MAINNET_RPC_URL);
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
