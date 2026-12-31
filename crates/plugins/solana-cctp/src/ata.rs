//! SPL native USDC mint and associated token account checks.
//!
//! The plugin only validates observed account snapshots supplied by the Host.
//! It never derives, creates or funds an associated token account, and it stops
//! before planning any burn instruction when the recipient/payer ATA is missing
//! or has the wrong owner, mint, token program or state.

use solana_pubkey::Pubkey;
use uniclaviger_data::bridge::{
    BridgeError, BridgeErrorCode, BridgeStage, SolanaUsdcRecipient,
};
use uniclaviger_data::shapes::{MintId, WalletAddress};

use crate::program::{self, bridge_error};
use crate::task::ObservedSolanaAccount;

pub(crate) const SPL_TOKEN_ACCOUNT_LEN: usize = 165;
pub(crate) const SPL_MINT_LEN: usize = 82;
const TOKEN_ACCOUNT_STATE_INITIALIZED: u8 = 1;
const TOKEN_ACCOUNT_STATE_FROZEN: u8 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TokenAccountInfo {
    pub(crate) mint: [u8; 32],
    pub(crate) owner: [u8; 32],
    pub(crate) amount: u64,
    pub(crate) state: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MintAccountInfo {
    pub(crate) decimals: u8,
    pub(crate) is_initialized: bool,
}

/// Derive the canonical SPL associated token account address for one wallet
/// and mint under the fixed Associated Token Account program.
pub(crate) fn derive_associated_token_address(
    owner: &WalletAddress,
    mint: &WalletAddress,
) -> Pubkey {
    let owner = program::wallet_to_pubkey(owner);
    let mint = program::wallet_to_pubkey(mint);
    let (ata, _) = Pubkey::find_program_address(
        &[
            owner.as_ref(),
            program::spl_token_program().as_ref(),
            mint.as_ref(),
        ],
        &program::associated_token_program(),
    );
    ata
}

fn parse_token_account(data: &[u8]) -> Result<TokenAccountInfo, BridgeError> {
    if data.len() != SPL_TOKEN_ACCOUNT_LEN {
        return Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "provide a complete SPL token account snapshot",
        ));
    }
    let mut mint = [0u8; 32];
    mint.copy_from_slice(&data[0..32]);
    let mut owner = [0u8; 32];
    owner.copy_from_slice(&data[32..64]);
    let mut amount_bytes = [0u8; 8];
    amount_bytes.copy_from_slice(&data[64..72]);
    let amount = u64::from_le_bytes(amount_bytes);
    let state = data[108];
    Ok(TokenAccountInfo {
        mint,
        owner,
        amount,
        state,
    })
}

fn parse_mint(data: &[u8]) -> Result<MintAccountInfo, BridgeError> {
    if data.len() != SPL_MINT_LEN {
        return Err(bridge_error(
            BridgeErrorCode::WrongMint,
            BridgeStage::Precheck,
            false,
            "provide the observed native USDC mint account",
        ));
    }
    let decimals = data[44];
    let initialized = data[45];
    if initialized > 1 {
        return Err(bridge_error(
            BridgeErrorCode::WrongMint,
            BridgeStage::Precheck,
            false,
            "native USDC mint account is malformed",
        ));
    }
    Ok(MintAccountInfo {
        decimals,
        is_initialized: initialized == 1,
    })
}

fn account_data(account: &ObservedSolanaAccount) -> Result<&[u8], BridgeError> {
    if !account.exists {
        return Err(bridge_error(
            BridgeErrorCode::SourceUnavailable,
            BridgeStage::Precheck,
            true,
            "re-read the observed Solana account before planning",
        ));
    }
    account.data.as_deref().ok_or_else(|| {
        bridge_error(
            BridgeErrorCode::SourceUnavailable,
            BridgeStage::Precheck,
            true,
            "re-read the observed Solana account data before planning",
        )
    })
}

/// Check an observed native USDC mint snapshot. Any fake or wrapped USDC mint
/// (even with the same symbol or decimals) is rejected before planning.
pub(crate) fn validate_native_usdc_mint_account(
    mint_address: &WalletAddress,
    account: &ObservedSolanaAccount,
) -> Result<MintAccountInfo, BridgeError> {
    if mint_address.as_str() != program::NATIVE_USDC_MINT
        || account.address != *mint_address
        || !program::is_native_usdc_mint_text(account.address.as_str())
    {
        return Err(bridge_error(
            BridgeErrorCode::WrongMint,
            BridgeStage::Precheck,
            false,
            "use the canonical Solana mainnet-beta native USDC mint",
        ));
    }
    if !account.exists {
        return Err(bridge_error(
            BridgeErrorCode::SourceUnavailable,
            BridgeStage::Precheck,
            true,
            "re-read the native USDC mint account",
        ));
    }
    let owner = account.owner_program.as_ref().ok_or_else(|| {
        bridge_error(
            BridgeErrorCode::WrongMint,
            BridgeStage::Precheck,
            false,
            "native USDC mint must be owned by the SPL Token program",
        )
    })?;
    if owner.as_str() != program::SPL_TOKEN_PROGRAM {
        return Err(bridge_error(
            BridgeErrorCode::WrongMint,
            BridgeStage::Precheck,
            false,
            "native USDC mint must be owned by the SPL Token program",
        ));
    }
    let info = parse_mint(account_data(account)?)?;
    if !info.is_initialized || info.decimals != 6 {
        return Err(bridge_error(
            BridgeErrorCode::WrongMint,
            BridgeStage::Precheck,
            false,
            "native USDC mint must be initialized with six decimals",
        ));
    }
    Ok(info)
}

/// Validate one observed associated token account against the expected wallet
/// owner, canonical USDC mint and derived ATA address. Missing accounts never
/// reach burn instruction planning.
pub(crate) fn validate_usdc_ata_account(
    expected_ata: &WalletAddress,
    expected_owner: &WalletAddress,
    expected_mint: &WalletAddress,
    account: &ObservedSolanaAccount,
) -> Result<TokenAccountInfo, BridgeError> {
    if account.address != *expected_ata {
        return Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "supply the canonical associated token account address",
        ));
    }
    if !account.exists {
        return Err(bridge_error(
            BridgeErrorCode::MissingAta,
            BridgeStage::Precheck,
            true,
            "create the USDC associated token account outside this tool, then re-run",
        ));
    }
    let derived = derive_associated_token_address(expected_owner, expected_mint);
    if derived.to_bytes() != expected_ata.bytes() {
        return Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "associated token account address is not derived from the owner and USDC mint",
        ));
    }
    let owner_program = account.owner_program.as_ref().ok_or_else(|| {
        bridge_error(
            BridgeErrorCode::WrongOwner,
            BridgeStage::Precheck,
            false,
            "USDC token account must be owned by the SPL Token program",
        )
    })?;
    if owner_program.as_str() != program::SPL_TOKEN_PROGRAM {
        return Err(bridge_error(
            BridgeErrorCode::WrongOwner,
            BridgeStage::Precheck,
            false,
            "USDC token account must be owned by the SPL Token program",
        ));
    }
    let info = parse_token_account(account_data(account)?)?;
    if info.state == TOKEN_ACCOUNT_STATE_FROZEN {
        return Err(bridge_error(
            BridgeErrorCode::Frozen,
            BridgeStage::Precheck,
            false,
            "USDC token account is frozen; stop before burn",
        ));
    }
    if info.state != TOKEN_ACCOUNT_STATE_INITIALIZED {
        return Err(bridge_error(
            BridgeErrorCode::MissingAta,
            BridgeStage::Precheck,
            true,
            "USDC token account is not initialized",
        ));
    }
    if info.mint != expected_mint.bytes() {
        return Err(bridge_error(
            BridgeErrorCode::WrongMint,
            BridgeStage::Precheck,
            false,
            "USDC token account mint does not match native USDC",
        ));
    }
    if info.owner != expected_owner.bytes() {
        return Err(bridge_error(
            BridgeErrorCode::WrongOwner,
            BridgeStage::Precheck,
            false,
            "USDC token account owner does not match the declared wallet",
        ));
    }
    Ok(info)
}

/// Resolve the canonical native-USDC mint and derived associated token account
/// address for one wallet before the Host reads the observed account snapshot.
pub(crate) fn resolve_recipient_address(owner: &WalletAddress) -> (WalletAddress, WalletAddress) {
    let usdc_mint = program::pubkey_to_wallet(program::native_usdc_mint());
    let ata = program::pubkey_to_wallet(derive_associated_token_address(owner, &usdc_mint));
    (usdc_mint, ata)
}

fn validate_ownerless_usdc_ata_account(
    usdc_mint: &WalletAddress,
    account: &ObservedSolanaAccount,
) -> Result<WalletAddress, BridgeError> {
    if !account.exists {
        return Err(bridge_error(
            BridgeErrorCode::MissingAta,
            BridgeStage::Precheck,
            true,
            "create the USDC associated token account outside this tool, then re-run",
        ));
    }
    let owner_program = account.owner_program.as_ref().ok_or_else(|| {
        bridge_error(
            BridgeErrorCode::WrongOwner,
            BridgeStage::Precheck,
            false,
            "USDC token account must be owned by the SPL Token program",
        )
    })?;
    if owner_program.as_str() != program::SPL_TOKEN_PROGRAM {
        return Err(bridge_error(
            BridgeErrorCode::WrongOwner,
            BridgeStage::Precheck,
            false,
            "USDC token account must be owned by the SPL Token program",
        ));
    }
    let info = parse_token_account(account_data(account)?)?;
    if info.state == TOKEN_ACCOUNT_STATE_FROZEN {
        return Err(bridge_error(
            BridgeErrorCode::Frozen,
            BridgeStage::Precheck,
            false,
            "USDC token account is frozen; stop before burn",
        ));
    }
    if info.state != TOKEN_ACCOUNT_STATE_INITIALIZED {
        return Err(bridge_error(
            BridgeErrorCode::MissingAta,
            BridgeStage::Precheck,
            true,
            "USDC token account is not initialized",
        ));
    }
    if info.mint != usdc_mint.bytes() {
        return Err(bridge_error(
            BridgeErrorCode::WrongMint,
            BridgeStage::Precheck,
            false,
            "USDC token account mint does not match native USDC",
        ));
    }
    let owner = WalletAddress::from_bytes(info.owner);
    let derived = derive_associated_token_address(&owner, usdc_mint);
    if derived.to_bytes() != account.address.bytes() {
        return Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "associated token account address is not derived from the owner and USDC mint",
        ));
    }
    Ok(owner)
}

/// Resolve one observed native-USDC recipient from its observed token account
/// (and optional observed native USDC mint account). The plugin only validates
/// observed snapshots: a missing account is refused and never created or
/// funded by this tool.
pub(crate) fn resolve_observed_recipient(
    expected_owner: Option<&WalletAddress>,
    recipient_token_account: &ObservedSolanaAccount,
    usdc_mint_account: Option<&ObservedSolanaAccount>,
) -> Result<SolanaUsdcRecipient, BridgeError> {
    let usdc_mint = program::pubkey_to_wallet(program::native_usdc_mint());
    if let Some(mint_account) = usdc_mint_account {
        validate_native_usdc_mint_account(&usdc_mint, mint_account)?;
    }
    let owner = match expected_owner {
        Some(owner) => {
            let expected_ata =
                program::pubkey_to_wallet(derive_associated_token_address(owner, &usdc_mint));
            validate_usdc_ata_account(
                &expected_ata,
                owner,
                &usdc_mint,
                recipient_token_account,
            )?;
            owner.clone()
        }
        None => validate_ownerless_usdc_ata_account(&usdc_mint, recipient_token_account)?,
    };
    let mint_id = MintId(program::NATIVE_USDC_MINT.to_string());
    SolanaUsdcRecipient::new(
        owner.clone(),
        mint_id.clone(),
        recipient_token_account.address.clone(),
        mint_id,
        owner,
    )
    .map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidAddress,
            BridgeStage::Precheck,
            false,
            "Solana USDC recipient token account binding is invalid",
        )
    })
}
