//! Independent decoding of KLend v1.28.1 obligation and reserve account layouts.
//!
//! Only the facts needed for ownership verification, reserve conversion and
//! borrow accrual are decoded. Byte slices are length-checked and every field
//! read is bounded before use; malformed data is returned as an explicit error.

use std::fmt;

use kamino_agent_data::shapes::{AccountFilter, AccountId, WalletAddress};

use super::fixed::ScaledFactor;

/// Anchor discriminator for `account:Obligation`.
pub(crate) const OBLIGATION_DISCRIMINATOR: [u8; 8] = [168, 206, 141, 106, 88, 76, 172, 167];
/// Anchor discriminator for `account:Reserve`.
pub(crate) const RESERVE_DISCRIMINATOR: [u8; 8] = [43, 242, 204, 202, 26, 247, 59, 127];
/// Anchor discriminator for `account:UserMetadata`.
pub(crate) const USER_METADATA_DISCRIMINATOR: [u8; 8] = [157, 214, 220, 235, 98, 135, 171, 28];
/// Minimum data length of a KLend UserMetadata account.
pub(crate) const USER_METADATA_DATA_LEN: usize = 1_032;

/// Minimum data length including the 8-byte discriminator.
pub(crate) const OBLIGATION_DATA_LEN: usize = 8 + 3336;
/// Minimum data length including the 8-byte discriminator.
pub(crate) const RESERVE_DATA_LEN: usize = 8 + 8616;
/// Raw KLend obligation account size in bytes (`OBLIGATION_SIZE + 8`).
pub(crate) const OBLIGATION_ACCOUNT_BYTES: u32 = 3_344;
/// Raw KLend UserMetadata account size in bytes (`USER_METADATA_SIZE + 8`).
pub(crate) const USER_METADATA_ACCOUNT_BYTES: u32 = 1_032;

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
const OBL_LAST_UPDATE_STALE: usize = 24;
const OBL_LAST_UPDATE_PRICE_STATUS: usize = 25;
const OBL_LAST_UPDATE_TIMESTAMP: usize = 28;
const OBL_LENDING_MARKET: usize = 32;
const OBL_OWNER: usize = 64;
const OBL_DEPOSITS: usize = 96;
const OBL_DEPOSIT_STRIDE: usize = 136;
const OBL_DEPOSIT_RESERVE: usize = 0;
const OBL_DEPOSIT_AMOUNT: usize = 32;
const OBL_DEPOSIT_MARKET_VALUE: usize = 40;
const OBL_DEPOSITED_VALUE_SF: usize = 1192;
const OBL_BORROWS: usize = 1208;
const OBL_BORROW_STRIDE: usize = 200;
const OBL_BORROW_RESERVE: usize = 0;
const OBL_BORROW_FACTOR: usize = 32;
const OBL_BORROW_AMOUNT_SF: usize = 88;
const OBL_BORROW_FACTOR_ADJUSTED_DEBT_SF: usize = 2208;
const OBL_BORROWED_ASSETS_MARKET_VALUE_SF: usize = 2224;
const OBL_ALLOWED_BORROW_VALUE_SF: usize = 2240;
const OBL_UNHEALTHY_BORROW_VALUE_SF: usize = 2256;
const OBL_ELEVATION_GROUP: usize = 2285;
const OBL_NUM_OBSOLETE_DEPOSIT_RESERVES: usize = 2286;
const OBL_HAS_DEBT: usize = 2287;
const OBL_REFERRER: usize = 2288;
const OBL_NUM_OBSOLETE_BORROW_RESERVES: usize = 2323;
const OBL_PENDING_OWNER: usize = 2760;

// Reserve field offsets (data slice offsets, including discriminator).
const RES_VERSION: usize = 8;
const RES_LAST_UPDATE_SLOT: usize = 16;
const RES_LAST_UPDATE_STALE: usize = 24;
const RES_LAST_UPDATE_PRICE_STATUS: usize = 25;
const RES_LAST_UPDATE_TIMESTAMP: usize = 28;
const RES_LENDING_MARKET: usize = 32;
const RES_FARM_COLLATERAL: usize = 64;
const RES_FARM_DEBT: usize = 96;
const RES_MINT: usize = 128;
const RES_SUPPLY_VAULT: usize = 160;
const RES_FEE_VAULT: usize = 192;
const RES_TOTAL_AVAILABLE: usize = 224;
const RES_BORROWED_SF: usize = 232;
const RES_MARKET_PRICE_SF: usize = 248;
const RES_MARKET_PRICE_LAST_UPDATED_TS: usize = 264;
const RES_MINT_DECIMALS: usize = 272;
const RES_CUMULATIVE_FACTOR: usize = 296;
const RES_PROTOCOL_FEES_SF: usize = 344;
const RES_REFERRER_FEES_SF: usize = 360;
const RES_PENDING_REFERRER_FEES_SF: usize = 376;
const RES_TOKEN_PROGRAM: usize = 408;
const RES_COLLATERAL_MINT: usize = 2560;
const RES_COLLATERAL_SUPPLY: usize = 2592;
const RES_COLLATERAL_SUPPLY_VAULT: usize = 2600;
const RES_CONFIG_STATUS: usize = 4856;
const RES_CONFIG_BLOCK_CTOKEN_USAGE: usize = 4862;
const RES_CONFIG_EMERGENCY_MODE: usize = 4864;
const RES_CONFIG_PROTOCOL_TAKE_RATE_PCT: usize = 4870;
const RES_CONFIG_LOAN_TO_VALUE_PCT: usize = 4872;
const RES_CONFIG_LIQUIDATION_THRESHOLD_PCT: usize = 4873;
const RES_CONFIG_DEPOSIT_LIMIT: usize = 5016;
const RES_CONFIG_SCOPE_PRICE_FEED: usize = 5112;
const RES_CONFIG_SWITCHBOARD_PRICE: usize = 5160;
const RES_CONFIG_SWITCHBOARD_TWAP: usize = 5192;
const RES_CONFIG_PYTH_PRICE: usize = 5224;
const RES_CONFIG_DEPOSIT_WITHDRAWAL_CAP: usize = 5416;
const RES_CONFIG_ELEVATION_GROUPS: usize = 5480;
const RES_CONFIG_DISABLE_COLL_OUTSIDE_EMODE: usize = 5500;
const RES_WITHDRAW_QUEUE_QUEUED_COLLATERAL: usize = 6968;

const NULL_PUBKEY_BYTES: [u8; 32] = [
    11, 193, 238, 216, 208, 116, 241, 195, 55, 212, 76, 22, 75, 202, 40, 216, 76, 206, 27, 169,
    138, 64, 177, 28, 19, 90, 156, 0, 0, 0, 0, 0,
];

/// Build the provider-side owner memcmp filter from the private layout offset.
pub(crate) fn obligation_owner_filter(owner: &WalletAddress) -> AccountFilter {
    AccountFilter {
        offset: OBL_OWNER as u64,
        value: owner.bytes().to_vec(),
    }
}

/// Build the provider-side lending-market memcmp filter from the private layout
/// offset.
pub(crate) fn obligation_market_filter(market: &AccountId) -> AccountFilter {
    let bytes = market
        .as_str()
        .parse::<solana_pubkey::Pubkey>()
        .map(|key| key.to_bytes().to_vec())
        .unwrap_or_default();
    AccountFilter {
        offset: OBL_LENDING_MARKET as u64,
        value: bytes,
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
    pub(crate) market_value_sf: u128,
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
    pub(crate) stale: bool,
    pub(crate) price_status: u8,
    pub(crate) lending_market: String,
    pub(crate) owner: String,
    pub(crate) pending_owner: String,
    pub(crate) deposits: Vec<DecodedDeposit>,
    pub(crate) deposited_value_sf: u128,
    pub(crate) borrows: Vec<DecodedBorrow>,
    pub(crate) borrow_factor_adjusted_debt_value_sf: u128,
    pub(crate) borrowed_assets_market_value_sf: u128,
    pub(crate) allowed_borrow_value_sf: u128,
    pub(crate) unhealthy_borrow_value_sf: u128,
    pub(crate) elevation_group: u8,
    pub(crate) num_obsolete_deposit_reserves: u8,
    pub(crate) has_debt: u8,
    pub(crate) referrer: String,
    pub(crate) num_obsolete_borrow_reserves: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DecodedWithdrawalCaps {
    pub(crate) config_capacity: i64,
    pub(crate) current_total: i64,
    pub(crate) last_interval_start_timestamp: u64,
    pub(crate) config_interval_length_seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedReserve {
    pub(crate) version: u64,
    pub(crate) last_update_slot: u64,
    pub(crate) last_update_timestamp: u32,
    pub(crate) stale: bool,
    pub(crate) price_status: u8,
    pub(crate) lending_market: String,
    pub(crate) farm_collateral: Option<String>,
    pub(crate) farm_debt: Option<String>,
    pub(crate) mint: String,
    pub(crate) supply_vault: String,
    pub(crate) fee_vault: String,
    pub(crate) mint_decimals: u8,
    pub(crate) total_available_amount: u64,
    pub(crate) borrowed_amount_sf: u128,
    pub(crate) market_price_sf: u128,
    pub(crate) market_price_last_updated_ts: u64,
    pub(crate) cumulative_borrow_rate_sf: ScaledFactor,
    pub(crate) accumulated_protocol_fees_sf: u128,
    pub(crate) accumulated_referrer_fees_sf: u128,
    pub(crate) pending_referrer_fees_sf: u128,
    pub(crate) token_program: Option<String>,
    pub(crate) collateral_mint: Option<String>,
    pub(crate) collateral_mint_total_supply: u64,
    pub(crate) collateral_supply_vault: Option<String>,
    pub(crate) status: u8,
    pub(crate) block_ctoken_usage: bool,
    pub(crate) emergency_mode: bool,
    pub(crate) protocol_take_rate_pct: u8,
    pub(crate) loan_to_value_pct: u8,
    pub(crate) liquidation_threshold_pct: u8,
    pub(crate) deposit_limit: u64,
    pub(crate) scope_prices: Option<String>,
    pub(crate) switchboard_price_oracle: Option<String>,
    pub(crate) switchboard_twap_oracle: Option<String>,
    pub(crate) pyth_oracle: Option<String>,
    pub(crate) deposit_withdrawal_cap: DecodedWithdrawalCaps,
    pub(crate) elevation_groups: [u8; 20],
    pub(crate) disable_usage_as_coll_outside_emode: bool,
    pub(crate) queued_collateral_amount: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedUserMetadata {
    pub(crate) referrer: String,
    pub(crate) bump: u64,
    pub(crate) user_lookup_table: String,
    pub(crate) owner: String,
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
    let stale = data[OBL_LAST_UPDATE_STALE] != 0;
    let price_status = data[OBL_LAST_UPDATE_PRICE_STATUS];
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
            market_value_sf: read_u128(data, base + OBL_DEPOSIT_MARKET_VALUE),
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
        stale,
        price_status,
        lending_market,
        owner,
        pending_owner,
        deposits,
        deposited_value_sf: read_u128(data, OBL_DEPOSITED_VALUE_SF),
        borrows,
        borrow_factor_adjusted_debt_value_sf: read_u128(data, OBL_BORROW_FACTOR_ADJUSTED_DEBT_SF),
        borrowed_assets_market_value_sf: read_u128(data, OBL_BORROWED_ASSETS_MARKET_VALUE_SF),
        allowed_borrow_value_sf: read_u128(data, OBL_ALLOWED_BORROW_VALUE_SF),
        unhealthy_borrow_value_sf: read_u128(data, OBL_UNHEALTHY_BORROW_VALUE_SF),
        elevation_group: data[OBL_ELEVATION_GROUP],
        num_obsolete_deposit_reserves: data[OBL_NUM_OBSOLETE_DEPOSIT_RESERVES],
        has_debt: data[OBL_HAS_DEBT],
        referrer: read_pubkey(data, OBL_REFERRER),
        num_obsolete_borrow_reserves: data[OBL_NUM_OBSOLETE_BORROW_RESERVES],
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
    let stale = data[RES_LAST_UPDATE_STALE] != 0;
    let price_status = data[RES_LAST_UPDATE_PRICE_STATUS];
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

    let deposit_cap_base = RES_CONFIG_DEPOSIT_WITHDRAWAL_CAP;
    Ok(DecodedReserve {
        version,
        last_update_slot,
        last_update_timestamp,
        stale,
        price_status,
        lending_market,
        farm_collateral: read_optional_pubkey(data, RES_FARM_COLLATERAL),
        farm_debt: read_optional_pubkey(data, RES_FARM_DEBT),
        mint,
        supply_vault: read_pubkey(data, RES_SUPPLY_VAULT),
        fee_vault: read_pubkey(data, RES_FEE_VAULT),
        mint_decimals,
        total_available_amount: read_u64(data, RES_TOTAL_AVAILABLE),
        borrowed_amount_sf: read_u128(data, RES_BORROWED_SF),
        market_price_sf: read_u128(data, RES_MARKET_PRICE_SF),
        market_price_last_updated_ts: read_u64(data, RES_MARKET_PRICE_LAST_UPDATED_TS),
        cumulative_borrow_rate_sf: ScaledFactor::from_limbs(factor_limbs),
        accumulated_protocol_fees_sf: read_u128(data, RES_PROTOCOL_FEES_SF),
        accumulated_referrer_fees_sf: read_u128(data, RES_REFERRER_FEES_SF),
        pending_referrer_fees_sf: read_u128(data, RES_PENDING_REFERRER_FEES_SF),
        token_program: read_optional_pubkey(data, RES_TOKEN_PROGRAM),
        collateral_mint: read_optional_pubkey(data, RES_COLLATERAL_MINT),
        collateral_mint_total_supply: read_u64(data, RES_COLLATERAL_SUPPLY),
        collateral_supply_vault: read_optional_pubkey(data, RES_COLLATERAL_SUPPLY_VAULT),
        status: data[RES_CONFIG_STATUS],
        block_ctoken_usage: data[RES_CONFIG_BLOCK_CTOKEN_USAGE] != 0,
        emergency_mode: data[RES_CONFIG_EMERGENCY_MODE] != 0,
        protocol_take_rate_pct: data[RES_CONFIG_PROTOCOL_TAKE_RATE_PCT],
        loan_to_value_pct: data[RES_CONFIG_LOAN_TO_VALUE_PCT],
        liquidation_threshold_pct: data[RES_CONFIG_LIQUIDATION_THRESHOLD_PCT],
        deposit_limit: read_u64(data, RES_CONFIG_DEPOSIT_LIMIT),
        scope_prices: read_optional_pubkey(data, RES_CONFIG_SCOPE_PRICE_FEED),
        switchboard_price_oracle: read_optional_pubkey(data, RES_CONFIG_SWITCHBOARD_PRICE),
        switchboard_twap_oracle: read_optional_pubkey(data, RES_CONFIG_SWITCHBOARD_TWAP),
        pyth_oracle: read_optional_pubkey(data, RES_CONFIG_PYTH_PRICE),
        deposit_withdrawal_cap: DecodedWithdrawalCaps {
            config_capacity: read_i64(data, deposit_cap_base),
            current_total: read_i64(data, deposit_cap_base + 8),
            last_interval_start_timestamp: read_u64(data, deposit_cap_base + 16),
            config_interval_length_seconds: read_u64(data, deposit_cap_base + 24),
        },
        elevation_groups: {
            let mut groups = [0u8; 20];
            groups.copy_from_slice(
                &data[RES_CONFIG_ELEVATION_GROUPS..RES_CONFIG_ELEVATION_GROUPS + 20],
            );
            groups
        },
        disable_usage_as_coll_outside_emode: data[RES_CONFIG_DISABLE_COLL_OUTSIDE_EMODE] != 0,
        queued_collateral_amount: read_u64(data, RES_WITHDRAW_QUEUE_QUEUED_COLLATERAL),
    })
}

/// Decode a UserMetadata account payload, validating owner field and shape.
pub(crate) fn decode_user_metadata(data: &[u8]) -> Result<DecodedUserMetadata, DecodeError> {
    check_header(data, USER_METADATA_DATA_LEN, &USER_METADATA_DISCRIMINATOR)?;
    let owner = read_nonzero_pubkey(data, 80, "user metadata owner")?;
    Ok(DecodedUserMetadata {
        referrer: read_pubkey(data, 8),
        bump: read_u64(data, 40),
        user_lookup_table: read_pubkey(data, 48),
        owner,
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

fn read_optional_pubkey(data: &[u8], offset: usize) -> Option<String> {
    let bytes = &data[offset..offset + 32];
    if bytes.iter().all(|&byte| byte == 0) || bytes == NULL_PUBKEY_BYTES {
        return None;
    }
    Some(read_pubkey(data, offset))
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

fn read_i64(data: &[u8], offset: usize) -> i64 {
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&data[offset..offset + 8]);
    i64::from_le_bytes(bytes)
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
