//! Independent decoding of KLend v1.28.1 obligation and reserve account layouts.
//!
//! Only the facts needed for ownership verification, reserve conversion and
//! borrow accrual are decoded. Byte slices are length-checked and every field
//! read is bounded before use; malformed data is returned as an explicit error.

use std::fmt;

use kamino_agent_data::shapes::{AccountFilter, WalletAddress};

use super::fixed::ScaledFactor;

/// Anchor discriminator for `account:Obligation`.
pub(crate) const OBLIGATION_DISCRIMINATOR: [u8; 8] = [168, 206, 141, 106, 88, 76, 172, 167];
/// Anchor discriminator for `account:Reserve`.
pub(crate) const RESERVE_DISCRIMINATOR: [u8; 8] = [43, 242, 204, 202, 26, 247, 59, 127];

/// Minimum data length including the 8-byte discriminator.
pub(crate) const OBLIGATION_DATA_LEN: usize = 8 + 3336;
/// Minimum data length including the 8-byte discriminator.
pub(crate) const RESERVE_DATA_LEN: usize = 8 + 8616;

/// Layout identifier reported on verified obligation evidence.
pub(crate) const OBLIGATION_LAYOUT: &str = "klend-obligation-v1.28.1";
/// Layout identifier supported for reserves.
#[allow(dead_code)]
pub(crate) const RESERVE_LAYOUT: &str = "klend-reserve-v1.28.1";

const OBLIGATION_SUPPORTED_MAX_TAG: u64 = u8::MAX as u64;
const RESERVE_SUPPORTED_VERSION: u64 = 1;

// Obligation field offsets (data slice offsets, including discriminator).
const OBL_TAG: usize = 8;
const OBL_LAST_UPDATE_SLOT: usize = 16;
const OBL_LAST_UPDATE_TIMESTAMP: usize = 28;
const OBL_LENDING_MARKET: usize = 32;
const OBL_OWNER: usize = 64;
const OBL_DEPOSITS: usize = 96;
const OBL_DEPOSIT_STRIDE: usize = 136;
const OBL_DEPOSIT_RESERVE: usize = 0;
const OBL_DEPOSIT_AMOUNT: usize = 32;
const OBL_BORROWS: usize = 1208;
const OBL_BORROW_STRIDE: usize = 200;
const OBL_BORROW_RESERVE: usize = 0;
const OBL_BORROW_FACTOR: usize = 32;
const OBL_BORROW_AMOUNT_SF: usize = 88;
const OBL_PENDING_OWNER: usize = 2760;

// Reserve field offsets (data slice offsets, including discriminator).
const RES_VERSION: usize = 8;
const RES_LAST_UPDATE_SLOT: usize = 16;
const RES_LAST_UPDATE_TIMESTAMP: usize = 28;
const RES_LENDING_MARKET: usize = 32;
const RES_MINT: usize = 128;
const RES_TOTAL_AVAILABLE: usize = 224;
const RES_BORROWED_SF: usize = 232;
const RES_MINT_DECIMALS: usize = 272;
const RES_CUMULATIVE_FACTOR: usize = 296;
const RES_PROTOCOL_FEES_SF: usize = 344;
const RES_REFERRER_FEES_SF: usize = 360;
const RES_PENDING_REFERRER_FEES_SF: usize = 376;
const RES_COLLATERAL_SUPPLY: usize = 2592;

/// Build the provider-side owner memcmp filter from the private layout offset.
pub(crate) fn obligation_owner_filter(owner: &WalletAddress) -> AccountFilter {
    AccountFilter {
        offset: OBL_OWNER as u64,
        value: owner.bytes().to_vec(),
    }
}

/// Why a raw account could not be decoded as the expected layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DecodeError {
    TooShort { expected: usize, actual: usize },
    InvalidDiscriminator,
    UnsupportedLayout { detail: String },
    InvalidField { detail: &'static str },
}

impl DecodeError {
    /// True when the account is recognizably a KLend account whose layout or
    /// version is not supported, rather than random/truncated bytes.
    pub(crate) fn is_unsupported_layout(&self) -> bool {
        matches!(self, DecodeError::UnsupportedLayout { .. })
    }

    pub(crate) fn description(&self) -> String {
        match self {
            DecodeError::TooShort { expected, actual } => {
                format!("account data too short: expected at least {expected} bytes, got {actual}")
            }
            DecodeError::InvalidDiscriminator => {
                "account discriminator does not match the expected KLend layout".to_string()
            }
            DecodeError::UnsupportedLayout { detail } => {
                format!("unsupported KLend account layout: {detail}")
            }
            DecodeError::InvalidField { detail } => {
                format!("invalid KLend account field: {detail}")
            }
        }
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.description())
    }
}

impl std::error::Error for DecodeError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedDeposit {
    pub(crate) reserve: String,
    pub(crate) deposited_certificate_atoms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedBorrow {
    pub(crate) reserve: String,
    pub(crate) cumulative_borrow_rate_sf: ScaledFactor,
    pub(crate) borrowed_amount_sf: u128,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedObligation {
    pub(crate) tag: u64,
    pub(crate) last_update_slot: u64,
    pub(crate) last_update_timestamp: u32,
    pub(crate) lending_market: String,
    pub(crate) owner: String,
    pub(crate) pending_owner: String,
    pub(crate) deposits: Vec<DecodedDeposit>,
    pub(crate) borrows: Vec<DecodedBorrow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedReserve {
    pub(crate) version: u64,
    pub(crate) last_update_slot: u64,
    pub(crate) last_update_timestamp: u32,
    pub(crate) lending_market: String,
    pub(crate) mint: String,
    pub(crate) mint_decimals: u8,
    pub(crate) total_available_amount: u64,
    pub(crate) borrowed_amount_sf: u128,
    pub(crate) cumulative_borrow_rate_sf: ScaledFactor,
    pub(crate) accumulated_protocol_fees_sf: u128,
    pub(crate) accumulated_referrer_fees_sf: u128,
    pub(crate) pending_referrer_fees_sf: u128,
    pub(crate) collateral_mint_total_supply: u64,
}

/// Decode an obligation account payload. Pending ownership transfer is
/// returned separately and never treated as the current owner.
pub(crate) fn decode_obligation(data: &[u8]) -> Result<DecodedObligation, DecodeError> {
    check_header(data, OBLIGATION_DATA_LEN, &OBLIGATION_DISCRIMINATOR)?;
    let tag = read_u64(data, OBL_TAG);
    if tag > OBLIGATION_SUPPORTED_MAX_TAG {
        return Err(DecodeError::UnsupportedLayout {
            detail: format!("obligation tag {tag} is not a single-byte tag"),
        });
    }
    let last_update_slot = read_u64(data, OBL_LAST_UPDATE_SLOT);
    let last_update_timestamp = read_u32(data, OBL_LAST_UPDATE_TIMESTAMP);
    let lending_market = read_nonzero_pubkey(data, OBL_LENDING_MARKET, "obligation market")?;
    let owner = read_nonzero_pubkey(data, OBL_OWNER, "obligation owner")?;
    let pending_owner = read_pubkey(data, OBL_PENDING_OWNER);

    let mut deposits = Vec::new();
    for index in 0..8 {
        let base = OBL_DEPOSITS + index * OBL_DEPOSIT_STRIDE;
        if is_zero_pubkey(data, base + OBL_DEPOSIT_RESERVE) {
            continue;
        }
        deposits.push(DecodedDeposit {
            reserve: read_pubkey(data, base + OBL_DEPOSIT_RESERVE),
            deposited_certificate_atoms: read_u64(data, base + OBL_DEPOSIT_AMOUNT),
        });
    }

    let mut borrows = Vec::new();
    for index in 0..5 {
        let base = OBL_BORROWS + index * OBL_BORROW_STRIDE;
        if is_zero_pubkey(data, base + OBL_BORROW_RESERVE) {
            continue;
        }
        let factor_base = base + OBL_BORROW_FACTOR;
        let factor_limbs = [
            read_u64(data, factor_base),
            read_u64(data, factor_base + 8),
            read_u64(data, factor_base + 16),
            read_u64(data, factor_base + 24),
        ];
        borrows.push(DecodedBorrow {
            reserve: read_pubkey(data, base + OBL_BORROW_RESERVE),
            cumulative_borrow_rate_sf: ScaledFactor::from_limbs(factor_limbs),
            borrowed_amount_sf: read_u128(data, base + OBL_BORROW_AMOUNT_SF),
        });
    }

    Ok(DecodedObligation {
        tag,
        last_update_slot,
        last_update_timestamp,
        lending_market,
        owner,
        pending_owner,
        deposits,
        borrows,
    })
}

/// Decode a reserve account payload used for conversion and accrual facts.
pub(crate) fn decode_reserve(data: &[u8]) -> Result<DecodedReserve, DecodeError> {
    check_header(data, RESERVE_DATA_LEN, &RESERVE_DISCRIMINATOR)?;
    let version = read_u64(data, RES_VERSION);
    if version != RESERVE_SUPPORTED_VERSION {
        return Err(DecodeError::UnsupportedLayout {
            detail: format!("reserve version {version} is not supported"),
        });
    }
    let last_update_slot = read_u64(data, RES_LAST_UPDATE_SLOT);
    let last_update_timestamp = read_u32(data, RES_LAST_UPDATE_TIMESTAMP);
    let lending_market = read_nonzero_pubkey(data, RES_LENDING_MARKET, "reserve market")?;
    let mint = read_nonzero_pubkey(data, RES_MINT, "reserve mint")?;
    let decimals = read_u64(data, RES_MINT_DECIMALS);
    let mint_decimals = u8::try_from(decimals).map_err(|_| DecodeError::InvalidField {
        detail: "reserve mint decimals do not fit in u8",
    })?;
    let factor_base = RES_CUMULATIVE_FACTOR;
    let factor_limbs = [
        read_u64(data, factor_base),
        read_u64(data, factor_base + 8),
        read_u64(data, factor_base + 16),
        read_u64(data, factor_base + 24),
    ];

    Ok(DecodedReserve {
        version,
        last_update_slot,
        last_update_timestamp,
        lending_market,
        mint,
        mint_decimals,
        total_available_amount: read_u64(data, RES_TOTAL_AVAILABLE),
        borrowed_amount_sf: read_u128(data, RES_BORROWED_SF),
        cumulative_borrow_rate_sf: ScaledFactor::from_limbs(factor_limbs),
        accumulated_protocol_fees_sf: read_u128(data, RES_PROTOCOL_FEES_SF),
        accumulated_referrer_fees_sf: read_u128(data, RES_REFERRER_FEES_SF),
        pending_referrer_fees_sf: read_u128(data, RES_PENDING_REFERRER_FEES_SF),
        collateral_mint_total_supply: read_u64(data, RES_COLLATERAL_SUPPLY),
    })
}

fn check_header(data: &[u8], expected: usize, discriminator: &[u8; 8]) -> Result<(), DecodeError> {
    if data.len() < expected {
        return Err(DecodeError::TooShort {
            expected,
            actual: data.len(),
        });
    }
    if &data[..8] != discriminator {
        return Err(DecodeError::InvalidDiscriminator);
    }
    Ok(())
}

fn read_pubkey(data: &[u8], offset: usize) -> String {
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&data[offset..offset + 32]);
    WalletAddress::from_bytes(bytes).as_str().to_string()
}

fn is_zero_pubkey(data: &[u8], offset: usize) -> bool {
    data[offset..offset + 32].iter().all(|&byte| byte == 0)
}

fn read_nonzero_pubkey(
    data: &[u8],
    offset: usize,
    field: &'static str,
) -> Result<String, DecodeError> {
    if is_zero_pubkey(data, offset) {
        return Err(DecodeError::InvalidField { detail: field });
    }
    Ok(read_pubkey(data, offset))
}

fn read_u64(data: &[u8], offset: usize) -> u64 {
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&data[offset..offset + 8]);
    u64::from_le_bytes(bytes)
}

fn read_u32(data: &[u8], offset: usize) -> u32 {
    let mut bytes = [0u8; 4];
    bytes.copy_from_slice(&data[offset..offset + 4]);
    u32::from_le_bytes(bytes)
}

fn read_u128(data: &[u8], offset: usize) -> u128 {
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&data[offset..offset + 16]);
    u128::from_le_bytes(bytes)
}
