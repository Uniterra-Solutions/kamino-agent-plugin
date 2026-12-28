//! CCTP V2 protocol constants and the frozen route/domain/native-USDC
//! allowlist. Everything here is crate-private; the public surface only
//! exposes task shapes and declared result types.

use uniclaviger_data::bridge::{BridgeChain, BridgeMode, BridgeRoute, EvmAddress, NativeUsdcAsset};
use uniclaviger_data::shapes::{MintId, WalletAddress};

/// CCTP V2 message header version.
pub(crate) const MESSAGE_VERSION: u32 = 1;
/// CCTP V2 burn message body version.
pub(crate) const BURN_MESSAGE_VERSION: u32 = 1;
/// Fixed CCTP V2 message header length in bytes.
pub(crate) const HEADER_LEN: usize = 148;
/// Fixed CCTP V2 burn body fields excluding variable hook data (4 + 7*32).
pub(crate) const BURN_BODY_FIXED_LEN: usize = 228;
/// Minimum USDC burn message length: 148-byte header plus 228-byte fixed body.
pub(crate) const MIN_MESSAGE_LEN: usize = HEADER_LEN + BURN_BODY_FIXED_LEN;

/// Finality threshold for Fast transfers.
pub(crate) const FINALITY_FAST: u32 = 1_000;
/// Finality threshold for Standard transfers.
pub(crate) const FINALITY_STANDARD: u32 = 2_000;

/// Native USDC on Ethereum Mainnet (never USDC.e or a same-named fake).
pub(crate) const NATIVE_USDC_ETHEREUM: &str = "0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48";
/// Native USDC on Arbitrum One (never bridged USDC.e).
pub(crate) const NATIVE_USDC_ARBITRUM: &str = "0xaf88d065e77c8cc2239327c5edb3a432268e5831";
/// Native USDC mint on Solana mainnet-beta.
pub(crate) const NATIVE_USDC_SOLANA: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";

/// Circle TokenMessengerV2 deployment on Ethereum Mainnet and Arbitrum One.
pub(crate) const TOKEN_MESSENGER_V2_EVM: &str = "0x28b5a0e9c621a5badaa536219b3a228c8168cf5d";
/// Circle TokenMessengerMinterV2 program on Solana mainnet-beta.
pub(crate) const TOKEN_MESSENGER_V2_SOLANA: &str = "CCTPV2vPZJS2u2BBsUoscuikbYjnpFmbFsvVuJdgUMQe";

pub(crate) const ZERO_WORD: [u8; 32] = [0u8; 32];

/// Native USDC asset on one supported chain, derived from frozen constants.
pub(crate) fn native_usdc(chain: BridgeChain) -> NativeUsdcAsset {
    match chain {
        BridgeChain::EthereumMainnet => NativeUsdcAsset::evm(
            chain,
            EvmAddress::parse(NATIVE_USDC_ETHEREUM).expect("frozen Ethereum USDC address"),
        )
        .expect("frozen Ethereum USDC asset"),
        BridgeChain::ArbitrumOne => NativeUsdcAsset::evm(
            chain,
            EvmAddress::parse(NATIVE_USDC_ARBITRUM).expect("frozen Arbitrum USDC address"),
        )
        .expect("frozen Arbitrum USDC asset"),
        BridgeChain::SolanaMainnetBeta => {
            NativeUsdcAsset::solana(MintId(NATIVE_USDC_SOLANA.to_string()))
                .expect("frozen Solana USDC mint")
        }
    }
}

/// Padded 32-byte CCTP word for an EVM address.
pub(crate) fn evm_address_word(address: &str) -> [u8; 32] {
    let bytes = EvmAddress::parse(address)
        .expect("frozen EVM address")
        .bytes();
    let mut word = ZERO_WORD;
    word[12..].copy_from_slice(&bytes);
    word
}

/// Padded 32-byte CCTP word for a Solana address (raw 32-byte key).
pub(crate) fn solana_address_word(address: &str) -> [u8; 32] {
    WalletAddress::parse(address)
        .expect("frozen Solana address")
        .bytes()
}

/// Raw 32-byte burn token word for native USDC on the source chain.
pub(crate) fn native_usdc_word(chain: BridgeChain) -> [u8; 32] {
    match chain {
        BridgeChain::EthereumMainnet => evm_address_word(NATIVE_USDC_ETHEREUM),
        BridgeChain::ArbitrumOne => evm_address_word(NATIVE_USDC_ARBITRUM),
        BridgeChain::SolanaMainnetBeta => solana_address_word(NATIVE_USDC_SOLANA),
    }
}

/// Raw 32-byte TokenMessenger word for the chain.
pub(crate) fn token_messenger_word(chain: BridgeChain) -> [u8; 32] {
    match chain {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            evm_address_word(TOKEN_MESSENGER_V2_EVM)
        }
        BridgeChain::SolanaMainnetBeta => solana_address_word(TOKEN_MESSENGER_V2_SOLANA),
    }
}

/// Expected finality threshold for one mode.
pub(crate) const fn finality_threshold(mode: BridgeMode) -> u32 {
    match mode {
        BridgeMode::Standard => FINALITY_STANDARD,
        BridgeMode::Fast => FINALITY_FAST,
    }
}

/// Mode represented by a CCTP V2 finality threshold.
pub(crate) const fn mode_for_threshold(threshold: u32) -> Option<BridgeMode> {
    match threshold {
        FINALITY_FAST => Some(BridgeMode::Fast),
        FINALITY_STANDARD => Some(BridgeMode::Standard),
        _ => None,
    }
}

/// Only the four approved bidirectional native USDC routes exist.
pub(crate) fn route_result(source: BridgeChain, destination: BridgeChain) -> Option<BridgeRoute> {
    BridgeRoute::new(source, destination).ok()
}
