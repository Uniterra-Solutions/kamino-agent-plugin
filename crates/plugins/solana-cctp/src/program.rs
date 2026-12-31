//! Frozen Solana mainnet-beta CCTP V2 program and account identities.
//!
//! Every constant below matches `fixtures/bridge/profiles/solana-mainnet-beta.json`
//! (public Circle and Solana documentation). The plugin never resolves a program
//! from caller input: all instruction planning derives program IDs and PDAs
//! from these fixed identities only.

use std::str::FromStr;

use solana_pubkey::Pubkey;
use uniclaviger_data::bridge::{
    BridgeChain, BridgeError, BridgeErrorCode, BridgeStage, CctpDomain,
};
use uniclaviger_data::shapes::WalletAddress;

pub(crate) const NATIVE_USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
pub(crate) const TOKEN_MESSENGER_MINTER_V2_PROGRAM: &str =
    "CCTPV2vPZJS2u2BBsUoscuikbYjnpFmbFsvVuJdgUMQe";
pub(crate) const MESSAGE_TRANSMITTER_V2_PROGRAM: &str =
    "CCTPV2Sm4AdWt5296sk4P66VBZ7bEhcARwFaaS9YPbeC";
pub(crate) const SPL_TOKEN_PROGRAM: &str = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA";
pub(crate) const ASSOCIATED_TOKEN_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
pub(crate) const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";
/// Current mainnet-beta TokenMessenger configured fee-recipient wallet. The
/// deployed TokenMessenger account stores this wallet; the on-chain receive
/// handler requires the fee-recipient token account to be owned by it even for
/// zero-fee Standard transfers.
const TOKEN_MESSENGER_FEE_RECIPIENT: &str = "4BPnUzFDibVcWQ5zzixGodRUHwqDxHYpUPdPYus3Bn56";

/// Ethereum mainnet native USDC, left-padded to a 32-byte CCTP burn token.
const ETHEREUM_USDC: &str = "a0b86991c6218b36c1d19d4a2e9eb0ce3606eb48";
/// Arbitrum One native USDC, left-padded to a 32-byte CCTP burn token.
const ARBITRUM_USDC: &str = "af88d065e77c8cc2239327c5edb3a432268e5831";
/// Shared EVM TokenMessengerV2 deployment address, left-padded to bytes32.
const EVM_TOKEN_MESSENGER_V2: &str = "28b5a0e9c621a5badaa536219b3a228c8168cf5d";

/// Position of the source `MessageSent` event account inside the
/// `deposit_for_burn` instruction account list.
pub(crate) const MESSAGE_SENT_EVENT_ACCOUNT_INDEX: usize = 11;

pub(crate) const MESSAGE_VERSION: u32 = 1;
pub(crate) const MESSAGE_BODY_VERSION: u32 = 1;
pub(crate) const FAST_FINALITY_THRESHOLD: u32 = 1_000;
pub(crate) const STANDARD_FINALITY_THRESHOLD: u32 = 2_000;
pub(crate) const TOKEN_MESSENGER_MIN_FINALITY_THRESHOLD: u32 = 500;

pub(crate) fn fixed_pubkey(text: &'static str) -> Pubkey {
    Pubkey::from_str(text).expect("frozen Solana CCTP program identity is canonical")
}

pub(crate) fn native_usdc_mint() -> Pubkey {
    fixed_pubkey(NATIVE_USDC_MINT)
}

pub(crate) fn token_messenger_minter_v2_program() -> Pubkey {
    fixed_pubkey(TOKEN_MESSENGER_MINTER_V2_PROGRAM)
}

pub(crate) fn message_transmitter_v2_program() -> Pubkey {
    fixed_pubkey(MESSAGE_TRANSMITTER_V2_PROGRAM)
}

pub(crate) fn spl_token_program() -> Pubkey {
    fixed_pubkey(SPL_TOKEN_PROGRAM)
}

pub(crate) fn associated_token_program() -> Pubkey {
    fixed_pubkey(ASSOCIATED_TOKEN_PROGRAM)
}

pub(crate) fn system_program() -> Pubkey {
    fixed_pubkey(SYSTEM_PROGRAM)
}

pub(crate) fn wallet_to_pubkey(wallet: &WalletAddress) -> Pubkey {
    Pubkey::new_from_array(wallet.bytes())
}

pub(crate) fn pubkey_to_wallet(pubkey: Pubkey) -> WalletAddress {
    WalletAddress::from_bytes(pubkey.to_bytes())
}

pub(crate) fn is_native_usdc_mint_text(text: &str) -> bool {
    text == NATIVE_USDC_MINT
}

pub(crate) fn is_bridge_program(pubkey: &Pubkey) -> bool {
    *pubkey == token_messenger_minter_v2_program() || *pubkey == message_transmitter_v2_program()
}

pub(crate) fn finality_threshold_for_mode(mode: uniclaviger_data::bridge::BridgeMode) -> u32 {
    match mode {
        uniclaviger_data::bridge::BridgeMode::Standard => STANDARD_FINALITY_THRESHOLD,
        uniclaviger_data::bridge::BridgeMode::Fast => FAST_FINALITY_THRESHOLD,
    }
}

fn padded_evm_hex(hex_address: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    let raw = hex::decode(hex_address).expect("frozen EVM address is valid hex");
    debug_assert_eq!(raw.len(), 20);
    out[12..].copy_from_slice(&raw);
    out
}

pub(crate) fn evm_usdc_bytes(domain: CctpDomain) -> Option<[u8; 32]> {
    match domain.chain() {
        BridgeChain::EthereumMainnet => Some(padded_evm_hex(ETHEREUM_USDC)),
        BridgeChain::ArbitrumOne => Some(padded_evm_hex(ARBITRUM_USDC)),
        BridgeChain::SolanaMainnetBeta => None,
    }
}

pub(crate) fn evm_token_messenger_bytes(domain: CctpDomain) -> Option<[u8; 32]> {
    match domain.chain() {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            Some(padded_evm_hex(EVM_TOKEN_MESSENGER_V2))
        }
        BridgeChain::SolanaMainnetBeta => None,
    }
}

/// Strict lower-case hex decode for the frozen constant tables. Kept private
/// so the plugin never accepts caller hex as an address parser.
pub(crate) mod hex {
    pub(crate) fn decode(text: &str) -> Result<Vec<u8>, ()> {
        if text.len() % 2 != 0 {
            return Err(());
        }
        let mut out = Vec::with_capacity(text.len() / 2);
        let bytes = text.as_bytes();
        for pair in bytes.chunks_exact(2) {
            let high = digit(pair[0])?;
            let low = digit(pair[1])?;
            out.push((high << 4) | low);
        }
        Ok(out)
    }

    fn digit(byte: u8) -> Result<u8, ()> {
        match byte {
            b'0'..=b'9' => Ok(byte - b'0'),
            b'a'..=b'f' => Ok(byte - b'a' + 10),
            b'A'..=b'F' => Ok(byte - b'A' + 10),
            _ => Err(()),
        }
    }
}

pub(crate) fn bridge_error(
    code: BridgeErrorCode,
    stage: BridgeStage,
    retryable: bool,
    next_action: &'static str,
) -> BridgeError {
    BridgeError::new(code, stage, retryable, next_action)
        .unwrap_or_else(|_| BridgeError::new(code, stage, false, "stop").expect("fixed error"))
}

// PDA derivations mirror the deployed CCTP V2 programs exactly.
pub(crate) fn sender_authority_pda() -> Pubkey {
    let (pda, _) =
        Pubkey::find_program_address(&[b"sender_authority"], &token_messenger_minter_v2_program());
    pda
}

pub(crate) fn denylist_account_pda(owner: &Pubkey) -> Pubkey {
    let (pda, _) = Pubkey::find_program_address(
        &[b"denylist_account", owner.as_ref()],
        &token_messenger_minter_v2_program(),
    );
    pda
}

pub(crate) fn message_transmitter_pda() -> Pubkey {
    let (pda, _) =
        Pubkey::find_program_address(&[b"message_transmitter"], &message_transmitter_v2_program());
    pda
}

pub(crate) fn used_nonce_pda(nonce: &[u8; 32]) -> Pubkey {
    let (pda, _) = Pubkey::find_program_address(
        &[b"used_nonce", nonce.as_ref()],
        &message_transmitter_v2_program(),
    );
    pda
}

pub(crate) fn message_transmitter_authority_pda(receiver: &Pubkey) -> Pubkey {
    let (pda, _) = Pubkey::find_program_address(
        &[b"message_transmitter_authority", receiver.as_ref()],
        &message_transmitter_v2_program(),
    );
    pda
}

pub(crate) fn event_authority_pda(program: &Pubkey) -> Pubkey {
    let (pda, _) = Pubkey::find_program_address(&[b"__event_authority"], program);
    pda
}

pub(crate) fn token_messenger_fee_recipient() -> Pubkey {
    fixed_pubkey(TOKEN_MESSENGER_FEE_RECIPIENT)
}

pub(crate) fn token_messenger_pda() -> Pubkey {
    let (pda, _) =
        Pubkey::find_program_address(&[b"token_messenger"], &token_messenger_minter_v2_program());
    pda
}

pub(crate) fn token_minter_pda() -> Pubkey {
    let (pda, _) =
        Pubkey::find_program_address(&[b"token_minter"], &token_messenger_minter_v2_program());
    pda
}

pub(crate) fn remote_token_messenger_pda(domain: CctpDomain) -> Pubkey {
    let domain_text = domain.get().to_string();
    let (pda, _) = Pubkey::find_program_address(
        &[b"remote_token_messenger", domain_text.as_bytes()],
        &token_messenger_minter_v2_program(),
    );
    pda
}

pub(crate) fn local_token_pda(mint: &Pubkey) -> Pubkey {
    let (pda, _) = Pubkey::find_program_address(
        &[b"local_token", mint.as_ref()],
        &token_messenger_minter_v2_program(),
    );
    pda
}

pub(crate) fn custody_token_account_pda(mint: &Pubkey) -> Pubkey {
    let (pda, _) = Pubkey::find_program_address(
        &[b"custody", mint.as_ref()],
        &token_messenger_minter_v2_program(),
    );
    pda
}

pub(crate) fn token_pair_pda(domain: CctpDomain, remote_token: &[u8; 32]) -> Pubkey {
    let domain_text = domain.get().to_string();
    let (pda, _) = Pubkey::find_program_address(
        &[b"token_pair", domain_text.as_bytes(), remote_token.as_ref()],
        &token_messenger_minter_v2_program(),
    );
    pda
}
