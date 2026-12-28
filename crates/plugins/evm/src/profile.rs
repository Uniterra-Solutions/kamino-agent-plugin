//! Two immutable, non-interchangeable EVM profiles.
//!
//! Ethereum Mainnet and Arbitrum One are separate static values. Their chain
//! id, CCTP domain, native USDC address, TokenMessengerV2 and
//! MessageTransmitterV2 bindings, spender allowlist, public RPC default and
//! network-specific endpoint names cannot be edited after construction, and
//! any observed value from the other profile is rejected.

use uniclaviger_data::bridge::{
    BridgeChain, BridgeMode, CCTP_DOMAIN_ARBITRUM, CCTP_DOMAIN_ETHEREUM, EVM_CHAIN_ID_ARBITRUM,
    EVM_CHAIN_ID_ETHEREUM, EvmAddress, NativeUsdcAsset,
};

use crate::EvmError;

const ETHEREUM_NATIVE_USDC: &str = "0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48";
const ARBITRUM_NATIVE_USDC: &str = "0xaf88d065e77c8cc2239327c5edb3a432268e5831";
const TOKEN_MESSENGER_V2: &str = "0x28b5a0e9c621a5badaa536219b3a228c8168cf5d";
const MESSAGE_TRANSMITTER_V2: &str = "0x81d40f21f12a8f0e3252bccb954d722d4c464b64";

const ETHEREUM_PUBLIC_RPC: &str = "https://ethereum-rpc.publicnode.com";
const ARBITRUM_PUBLIC_RPC: &str = "https://arb1.arbitrum.io/rpc";

/// Fixed contract roles bound by one EVM profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContractRole {
    NativeUsdc,
    TokenMessengerV2,
    MessageTransmitterV2,
}

/// Immutable EVM chain profile. Fields are private; instances are reached only
/// through the two profile constructors or [`EvmProfile::select`].
#[derive(Debug)]
pub struct EvmProfile {
    chain: BridgeChain,
    profile_id: &'static str,
    display_name: &'static str,
    chain_id: u64,
    cctp_domain: u32,
    native_usdc: &'static str,
    token_messenger_v2: &'static str,
    message_transmitter_v2: &'static str,
    spender_allowlist: &'static [&'static str],
    public_rpc_default: &'static str,
    endpoint_flag: &'static str,
    endpoint_env: &'static str,
    explorer_base_url: &'static str,
    native_gas_symbol: &'static str,
    standard_finality_threshold: u32,
    fast_finality_threshold: u32,
}

static ETHEREUM_MAINNET: EvmProfile = EvmProfile {
    chain: BridgeChain::EthereumMainnet,
    profile_id: "ethereum-mainnet",
    display_name: "Ethereum Mainnet",
    chain_id: EVM_CHAIN_ID_ETHEREUM,
    cctp_domain: CCTP_DOMAIN_ETHEREUM,
    native_usdc: ETHEREUM_NATIVE_USDC,
    token_messenger_v2: TOKEN_MESSENGER_V2,
    message_transmitter_v2: MESSAGE_TRANSMITTER_V2,
    spender_allowlist: &[TOKEN_MESSENGER_V2],
    public_rpc_default: ETHEREUM_PUBLIC_RPC,
    endpoint_flag: "--ethereum-rpc-url",
    endpoint_env: "UNICLAVIGER_ETHEREUM_RPC_URL",
    explorer_base_url: "https://etherscan.io",
    native_gas_symbol: "ETH",
    standard_finality_threshold: 2000,
    fast_finality_threshold: 1000,
};

static ARBITRUM_ONE: EvmProfile = EvmProfile {
    chain: BridgeChain::ArbitrumOne,
    profile_id: "arbitrum-one",
    display_name: "Arbitrum One",
    chain_id: EVM_CHAIN_ID_ARBITRUM,
    cctp_domain: CCTP_DOMAIN_ARBITRUM,
    native_usdc: ARBITRUM_NATIVE_USDC,
    token_messenger_v2: TOKEN_MESSENGER_V2,
    message_transmitter_v2: MESSAGE_TRANSMITTER_V2,
    spender_allowlist: &[TOKEN_MESSENGER_V2],
    public_rpc_default: ARBITRUM_PUBLIC_RPC,
    endpoint_flag: "--arbitrum-rpc-url",
    endpoint_env: "UNICLAVIGER_ARBITRUM_RPC_URL",
    explorer_base_url: "https://arbiscan.io",
    native_gas_symbol: "ETH",
    standard_finality_threshold: 2000,
    fast_finality_threshold: 1000,
};

fn profile_address(text: &'static str) -> EvmAddress {
    EvmAddress::parse(text).expect("frozen EVM profile address is canonical")
}

impl EvmProfile {
    pub fn ethereum_mainnet() -> &'static Self {
        &ETHEREUM_MAINNET
    }

    pub fn arbitrum_one() -> &'static Self {
        &ARBITRUM_ONE
    }

    /// Select the profile for one approved EVM chain; Solana and unknown
    /// chains are rejected before any endpoint or RPC work.
    pub fn select(chain: BridgeChain) -> Result<&'static Self, EvmError> {
        match chain {
            BridgeChain::EthereumMainnet => Ok(&ETHEREUM_MAINNET),
            BridgeChain::ArbitrumOne => Ok(&ARBITRUM_ONE),
            BridgeChain::SolanaMainnetBeta => Err(EvmError::UnsupportedNetwork),
        }
    }

    pub fn chain(&self) -> BridgeChain {
        self.chain
    }

    pub fn profile_id(&self) -> &'static str {
        self.profile_id
    }

    pub fn display_name(&self) -> &'static str {
        self.display_name
    }

    pub fn chain_id(&self) -> u64 {
        self.chain_id
    }

    pub fn cctp_domain(&self) -> u32 {
        self.cctp_domain
    }

    pub fn native_usdc(&self) -> EvmAddress {
        profile_address(self.native_usdc)
    }

    pub fn token_messenger_v2(&self) -> EvmAddress {
        profile_address(self.token_messenger_v2)
    }

    pub fn message_transmitter_v2(&self) -> EvmAddress {
        profile_address(self.message_transmitter_v2)
    }

    pub fn spender_allowlist(&self) -> Vec<EvmAddress> {
        self.spender_allowlist
            .iter()
            .map(|address| profile_address(address))
            .collect()
    }

    pub fn is_allowed_spender(&self, spender: &EvmAddress) -> bool {
        self.spender_allowlist
            .iter()
            .any(|address| *address == spender.as_str())
    }

    pub fn public_rpc_default(&self) -> &'static str {
        self.public_rpc_default
    }

    pub fn endpoint_flag(&self) -> &'static str {
        self.endpoint_flag
    }

    pub fn endpoint_env(&self) -> &'static str {
        self.endpoint_env
    }

    pub fn explorer_base_url(&self) -> &'static str {
        self.explorer_base_url
    }

    pub fn native_gas_symbol(&self) -> &'static str {
        self.native_gas_symbol
    }

    pub fn min_finality_threshold(&self, mode: BridgeMode) -> u32 {
        match mode {
            BridgeMode::Standard => self.standard_finality_threshold,
            BridgeMode::Fast => self.fast_finality_threshold,
        }
    }

    pub fn verify_chain_id(&self, observed_chain_id: u64) -> Result<(), EvmError> {
        if observed_chain_id == self.chain_id {
            Ok(())
        } else {
            Err(EvmError::ProfileMismatch)
        }
    }

    pub fn verify_cctp_domain(&self, observed_domain: u32) -> Result<(), EvmError> {
        if observed_domain == self.cctp_domain {
            Ok(())
        } else {
            Err(EvmError::ProfileMismatch)
        }
    }

    pub fn verify_source_chain(&self, source: BridgeChain) -> Result<(), EvmError> {
        if source == self.chain {
            Ok(())
        } else {
            Err(EvmError::ProfileMismatch)
        }
    }

    pub fn verify_native_usdc_address(&self, address: &EvmAddress) -> Result<(), EvmError> {
        if address.as_str() == self.native_usdc {
            Ok(())
        } else {
            Err(EvmError::WrongAsset)
        }
    }

    pub fn verify_native_usdc(&self, asset: &NativeUsdcAsset) -> Result<(), EvmError> {
        if asset.chain() != self.chain {
            return Err(EvmError::ProfileMismatch);
        }
        match asset.address() {
            uniclaviger_data::bridge::ChainAddress::Evm(address) => {
                self.verify_native_usdc_address(address)
            }
            uniclaviger_data::bridge::ChainAddress::Solana(_) => Err(EvmError::WrongAsset),
        }
    }

    pub fn verify_contract(
        &self,
        role: ContractRole,
        address: &EvmAddress,
    ) -> Result<(), EvmError> {
        match role {
            ContractRole::NativeUsdc => self.verify_native_usdc_address(address),
            ContractRole::TokenMessengerV2 => {
                if address.as_str() == self.token_messenger_v2 {
                    Ok(())
                } else {
                    Err(EvmError::ProfileMismatch)
                }
            }
            ContractRole::MessageTransmitterV2 => {
                if address.as_str() == self.message_transmitter_v2 {
                    Ok(())
                } else {
                    Err(EvmError::ProfileMismatch)
                }
            }
        }
    }

    pub fn verify_spender(&self, spender: &EvmAddress) -> Result<(), EvmError> {
        if self.is_allowed_spender(spender) {
            Ok(())
        } else {
            Err(EvmError::SpenderNotAllowed)
        }
    }
}
