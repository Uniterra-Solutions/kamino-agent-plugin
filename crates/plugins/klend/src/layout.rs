//! Independent decoding of KLend v1.28.1 obligation and reserve account layouts.
//!
//! Only the facts needed for ownership verification, reserve conversion and
//! borrow accrual are decoded. Byte slices are length-checked and every field
//! read is bounded before use; malformed data is returned as an explicit error.

/// Private T42 Farms account layout helpers (shared source file with
/// `position_farm::layout`; kept private to the KLend crate).
#[path = "position_farm/layout.rs"]
pub(crate) mod farm_layout;

use std::fmt;

use kamino_agent_data::shapes::{AccountFilter, AccountId, WalletAddress};

use super::fixed::ScaledFactor;

/// Anchor discriminator for `account:Obligation`.
pub(crate) const OBLIGATION_DISCRIMINATOR: [u8; 8] = [168, 206, 141, 106, 88, 76, 172, 167];
/// Anchor discriminator for `account:Reserve`.
pub(crate) const RESERVE_DISCRIMINATOR: [u8; 8] = [43, 242, 204, 202, 26, 247, 59, 127];
/// Anchor discriminator for `account:LendingMarket`.
pub(crate) const MARKET_DISCRIMINATOR: [u8; 8] = [246, 114, 50, 98, 72, 157, 28, 120];
/// Anchor discriminator for `account:UserMetadata`.
pub(crate) const USER_METADATA_DISCRIMINATOR: [u8; 8] = [157, 214, 220, 235, 98, 135, 171, 28];
/// Minimum data length of a KLend UserMetadata account.
pub(crate) const USER_METADATA_DATA_LEN: usize = 1_032;

/// Minimum data length including the 8-byte discriminator.
pub(crate) const OBLIGATION_DATA_LEN: usize = 8 + 3336;
/// Minimum data length including the 8-byte discriminator.
pub(crate) const RESERVE_DATA_LEN: usize = 8 + 8616;
/// Data length including the 8-byte discriminator for a KLend LendingMarket.
pub(crate) const MARKET_DATA_LEN: usize = 8 + 4656;
/// Raw KLend obligation account size in bytes (`OBLIGATION_SIZE + 8`).
pub(crate) const OBLIGATION_ACCOUNT_BYTES: u32 = 3_344;
/// Raw KLend UserMetadata account size in bytes (`USER_METADATA_SIZE + 8`).
pub(crate) const USER_METADATA_ACCOUNT_BYTES: u32 = 1_032;

/// Layout identifier reported on verified obligation evidence.
pub(crate) const OBLIGATION_LAYOUT: &str = "klend-obligation-v1.28.1";
/// Layout identifier supported for reserves.
#[allow(dead_code)]
pub(crate) const RESERVE_LAYOUT: &str = "klend-reserve-v1.28.1";
/// Layout identifier supported for lending markets.
#[allow(dead_code)]
pub(crate) const MARKET_LAYOUT: &str = "klend-market-v1.28.1";

const OBLIGATION_SUPPORTED_MAX_TAG: u64 = u8::MAX as u64;
const RESERVE_SUPPORTED_VERSION: u64 = 1;
const MARKET_SUPPORTED_VERSION: u64 = 1;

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

// Additional vendor offsets (data slice offsets, including discriminator).
const MARKET_VERSION: usize = 8;
const MARKET_BUMP_SEED: usize = 16;
const MARKET_OWNER: usize = 24;
const MARKET_OWNER_CACHED: usize = 56;
const MARKET_QUOTE_CURRENCY: usize = 88;
const MARKET_REFERRAL_FEE_BPS: usize = 120;
const MARKET_EMERGENCY_MODE: usize = 122;
const MARKET_AUTODELEVERAGE_ENABLED: usize = 123;
const MARKET_BORROW_DISABLED: usize = 124;
const MARKET_LIQUIDATION_MAX_DEBT_CLOSE_FACTOR_PCT: usize = 126;
const MARKET_INSOLVENCY_RISK_UNHEALTHY_LTV_PCT: usize = 127;
const MARKET_MIN_FULL_LIQUIDATION_VALUE_THRESHOLD: usize = 128;
const MARKET_MAX_LIQUIDATABLE_DEBT_MARKET_VALUE_AT_ONCE: usize = 136;
const MARKET_GLOBAL_ALLOWED_BORROW_VALUE: usize = 152;
const MARKET_EMERGENCY_COUNCIL: usize = 160;
const MARKET_ELEVATION_GROUPS: usize = 200;
const MARKET_ELEVATION_GROUP_STRIDE: usize = 72;
const MARKET_ELEVATION_GROUP_MAX_BONUS_BPS: usize = 0;
const MARKET_ELEVATION_GROUP_ID: usize = 2;
const MARKET_ELEVATION_GROUP_LTV_PCT: usize = 3;
const MARKET_ELEVATION_GROUP_LIQUIDATION_THRESHOLD_PCT: usize = 4;
const MARKET_ELEVATION_GROUP_ALLOW_NEW_LOANS: usize = 5;
const MARKET_ELEVATION_GROUP_MAX_RESERVES_AS_COLLATERAL: usize = 6;
const MARKET_ELEVATION_GROUP_DEBT_RESERVE: usize = 8;
const MARKET_MIN_NET_VALUE_IN_OBLIGATION_SF: usize = 3224;
const MARKET_MIN_VALUE_SKIP_LIQUIDATION_LTV_CHECKS: usize = 3240;
const MARKET_NAME: usize = 3248;
const MARKET_MIN_VALUE_SKIP_LIQUIDATION_BF_CHECKS: usize = 3280;
const MARKET_INDIVIDUAL_AUTODELEVERAGE_MARGIN_CALL_PERIOD_SECS: usize = 3288;
const MARKET_MIN_INITIAL_DEPOSIT_AMOUNT: usize = 3296;
const MARKET_OBLIGATION_ORDER_EXECUTION_ENABLED: usize = 3304;
const MARKET_IMMUTABLE: usize = 3305;
const MARKET_OBLIGATION_ORDER_CREATION_ENABLED: usize = 3306;
const MARKET_PRICE_TRIGGERED_LIQUIDATION_DISABLED: usize = 3307;
const MARKET_MATURE_RESERVE_DEBT_LIQUIDATION_ENABLED: usize = 3308;
const MARKET_OBLIGATION_BORROW_DEBT_TERM_LIQUIDATION_ENABLED: usize = 3309;
const MARKET_BORROW_ORDER_CREATION_ENABLED: usize = 3310;
const MARKET_BORROW_ORDER_EXECUTION_ENABLED: usize = 3311;
const MARKET_PROPOSER_AUTHORITY: usize = 3312;
const MARKET_MIN_BORROW_ORDER_FILL_VALUE: usize = 3344;
const MARKET_WITHDRAW_TICKET_ISSUANCE_ENABLED: usize = 3352;
const MARKET_WITHDRAW_TICKET_REDEMPTION_ENABLED: usize = 3353;
const MARKET_OBLIGATION_BORROW_ROLLOVER_CONFIGURATION_ENABLED: usize = 3354;
const MARKET_OBLIGATION_BORROW_MIGRATION_TO_FIXED_EXECUTION_ENABLED: usize = 3355;
const MARKET_WITHDRAW_TICKET_CANCELLATION_ENABLED: usize = 3356;
const MARKET_DISABLE_NONCE_BLOCK: usize = 3357;
const MARKET_RESERVE_REWARDS_MAX_APR_BPS: usize = 3358;
const MARKET_MIN_WITHDRAW_QUEUED_LIQUIDITY_VALUE: usize = 3360;
const MARKET_FIXED_TERM_ROLLOVER_WINDOW_DURATION_SECONDS: usize = 3368;
const MARKET_OPEN_TERM_ROLLOVER_WINDOW_DURATION_SECONDS: usize = 3376;
const MARKET_MIN_PARTIAL_ROLLOVER_VALUE: usize = 3384;
const MARKET_TERM_BASED_FULL_LIQUIDATION_DURATION_SECS: usize = 3392;
const MARKET_PERMISSIONING_AUTHORITY: usize = 3400;
const MARKET_PERMISSIONED_OPS: usize = 3432;
const MARKET_MIN_OBLIGATION_ORDER_EXECUTION_VALUE: usize = 3440;

const RES_DEPOSIT_LIMIT_CROSSED_TIMESTAMP: usize = 280;
const RES_BORROW_LIMIT_CROSSED_TIMESTAMP: usize = 288;
const RES_ABSOLUTE_REFERRAL_RATE_SF: usize = 392;
const RES_REWARDS_AMOUNT_AVAILABLE: usize = 440;
const RES_CONFIG_HOST_FIXED_INTEREST_RATE_BPS: usize = 4858;
const RES_CONFIG_MIN_DELEVERAGING_BONUS_BPS: usize = 4860;
const RES_CONFIG_EARLY_REPAY_REMAINING_INTEREST_PCT: usize = 4863;
const RES_CONFIG_INTEREST_RATE_BASIS: usize = 4865;
const RES_CONFIG_PROTOCOL_ORDER_EXECUTION_FEE_PCT: usize = 4869;
const RES_CONFIG_PROTOCOL_LIQUIDATION_FEE_PCT: usize = 4871;
const RES_CONFIG_MIN_LIQUIDATION_BONUS_BPS: usize = 4874;
const RES_CONFIG_MAX_LIQUIDATION_BONUS_BPS: usize = 4876;
const RES_CONFIG_BAD_DEBT_LIQUIDATION_BONUS_BPS: usize = 4878;
const RES_CONFIG_DELEVERAGING_MARGIN_CALL_PERIOD_SECS: usize = 4880;
const RES_CONFIG_DELEVERAGING_THRESHOLD_DECREASE_BPS_PER_DAY: usize = 4888;
const RES_FEES_ORIGINATION_SF: usize = 4896;
const RES_FEES_FLASH_LOAN_SF: usize = 4904;
const RES_BORROW_RATE_CURVE: usize = 4920;
const RES_BORROW_RATE_CURVE_POINT_STRIDE: usize = 8;
const RES_CONFIG_BORROW_FACTOR_PCT: usize = 5008;
const RES_CONFIG_BORROW_LIMIT: usize = 5024;
const RES_TOKEN_INFO_NAME: usize = 5032;
const RES_TOKEN_INFO_HEURISTIC_LOWER: usize = 5064;
const RES_TOKEN_INFO_HEURISTIC_UPPER: usize = 5072;
const RES_TOKEN_INFO_HEURISTIC_EXP: usize = 5080;
const RES_TOKEN_INFO_MAX_TWAP_DIVERGENCE_BPS: usize = 5088;
const RES_TOKEN_INFO_MAX_AGE_PRICE_SECONDS: usize = 5096;
const RES_TOKEN_INFO_MAX_AGE_TWAP_SECONDS: usize = 5104;
const RES_SCOPE_PRICE_CHAIN: usize = 5144;
const RES_SCOPE_TWAP_CHAIN: usize = 5152;
const RES_TOKEN_INFO_BLOCK_PRICE_USAGE: usize = 5256;
const RES_DEBT_WITHDRAWAL_CAP: usize = 5448;
const RES_CONFIG_UTILIZATION_LIMIT_BLOCK_BORROWING_ABOVE_PCT: usize = 5501;
const RES_CONFIG_AUTODELEVERAGE_ENABLED: usize = 5502;
const RES_CONFIG_PROPOSER_AUTHORITY_LOCKED: usize = 5503;
const RES_CONFIG_BORROW_LIMIT_OUTSIDE_ELEVATION_GROUP: usize = 5504;
const RES_CONFIG_BORROW_LIMIT_AGAINST_COLLATERAL_IN_ELEVATION_GROUP: usize = 5512;
const RES_CONFIG_DELEVERAGING_BONUS_INCREASE_BPS_PER_DAY: usize = 5768;
const RES_CONFIG_DEBT_MATURITY_TIMESTAMP: usize = 5776;
const RES_CONFIG_DEBT_TERM_SECONDS: usize = 5784;
const RES_CONFIG_REWARDS_AMOUNT_PER_ACCRUAL_UNIT: usize = 5792;
const RES_CONFIG_PERMISSIONED_OPS: usize = 5800;
const RES_BORROWED_OUTSIDE_ELEVATION_GROUP: usize = 6704;
const RES_BORROWED_AGAINST_IN_ELEVATION_GROUPS: usize = 6712;
const RES_WITHDRAW_QUEUE_NEXT_ISSUED: usize = 6976;
const RES_WITHDRAW_QUEUE_NEXT_WITHDRAWABLE: usize = 6984;

const OBL_DEPOSIT_BORROWED_AGAINST_ELEVATION_GROUP: usize = 56;
const OBL_LOWEST_DEPOSIT_LIQUIDATION_LTV: usize = 1184;
const OBL_BORROW_LAST_BORROWED_AT_TIMESTAMP: usize = 80;
const OBL_BORROW_MARKET_VALUE_SF: usize = 104;
const OBL_BORROW_FACTOR_ADJUSTED_MARKET_VALUE_SF: usize = 120;
const OBL_BORROW_AMOUNT_OUTSIDE_ELEVATION_GROUPS: usize = 136;
const OBL_BORROW_ROLLOVER_AUTO: usize = 144;
const OBL_BORROW_ROLLOVER_OPEN_TERM_ALLOWED: usize = 145;
const OBL_BORROW_ROLLOVER_MIGRATION_TO_FIXED: usize = 146;
const OBL_BORROW_ROLLOVER_WINDOW_DAYS: usize = 147;
const OBL_BORROW_ROLLOVER_MAX_RATE_BPS: usize = 148;
const OBL_BORROW_ROLLOVER_MIN_TERM_SECONDS: usize = 152;
const OBL_BORROW_AMOUNT_AT_EXPIRATION: usize = 160;
const OBL_BORROWING_DISABLED: usize = 2320;
const OBL_AUTODELEVERAGE_TARGET_LTV_PCT: usize = 2321;
const OBL_LOWEST_DEPOSIT_MAX_LTV_PCT: usize = 2322;
const OBL_OWNERSHIP_TRANSFER_STATE: usize = 2324;
const OBL_HIGHEST_BORROW_FACTOR_PCT: usize = 2328;
const OBL_AUTODELEVERAGE_MARGIN_CALL_STARTED_TS: usize = 2336;
const OBL_ORDERS: usize = 2344;
const OBL_ORDER_STRIDE: usize = 128;
const OBL_ORDER_MIN_BONUS_BPS: usize = 32;
const OBL_ORDER_MAX_BONUS_BPS: usize = 34;
const OBL_ORDER_CONDITION_TYPE: usize = 36;
const OBL_ORDER_OPPORTUNITY_TYPE: usize = 37;
const OBL_ORDER_MAX_BORROW_RATE_BPS: usize = 40;
const OBL_ORDER_MIN_DEBT_TERM_SECONDS: usize = 44;
const OBL_ORDER_DEBT_MINT: usize = 48;
const OBL_ORDER_COLLATERAL_MINT: usize = 80;
const OBL_HEAD_BORROW_ORDER: usize = 2600;
const OBL_TAIL_BORROW_ORDERS: usize = 2792;
const OBL_BORROW_ORDER_STRIDE: usize = 160;
const OBL_BORROW_ORDER_REMAINING_DEBT: usize = 32;
const OBL_BORROW_ORDER_FILLED_DESTINATION: usize = 40;
const OBL_BORROW_ORDER_MIN_DEBT_TERM_SECONDS: usize = 72;
const OBL_BORROW_ORDER_FILLABLE_UNTIL: usize = 80;
const OBL_BORROW_ORDER_PLACED_AT: usize = 88;
const OBL_BORROW_ORDER_LAST_UPDATED_AT: usize = 96;
const OBL_BORROW_ORDER_REQUESTED_DEBT: usize = 104;
const OBL_BORROW_ORDER_MAX_BORROW_RATE_BPS: usize = 112;
const OBL_BORROW_ORDER_ACTIVE: usize = 116;
const OBL_BORROW_ORDER_AUTO_ROLLOVER: usize = 117;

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
    pub(crate) borrowed_amount_against_this_collateral_in_elevation_group: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DecodedFixedTermRollover {
    pub(crate) auto_rollover_enabled: bool,
    pub(crate) open_term_allowed: bool,
    pub(crate) migration_to_fixed_enabled: bool,
    pub(crate) fixed_term_rollover_window_duration_days: u8,
    pub(crate) max_borrow_rate_bps: u32,
    pub(crate) min_debt_term_seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedBorrow {
    pub(crate) reserve: String,
    pub(crate) cumulative_borrow_rate_sf: ScaledFactor,
    pub(crate) last_borrowed_at_timestamp: u64,
    pub(crate) borrowed_amount_sf: u128,
    pub(crate) market_value_sf: u128,
    pub(crate) borrow_factor_adjusted_market_value_sf: u128,
    pub(crate) borrowed_amount_outside_elevation_groups: u64,
    pub(crate) fixed_term_borrow_rollover_config: DecodedFixedTermRollover,
    pub(crate) borrowed_amount_at_expiration: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedObligationOrder {
    pub(crate) condition_threshold_sf: u128,
    pub(crate) opportunity_parameter_sf: u128,
    pub(crate) min_execution_bonus_bps: u16,
    pub(crate) max_execution_bonus_bps: u16,
    pub(crate) condition_type: u8,
    pub(crate) opportunity_type: u8,
    pub(crate) max_borrow_rate_bps: u32,
    pub(crate) min_debt_term_seconds: u32,
    pub(crate) debt_mint_address: Option<String>,
    pub(crate) collateral_mint_address: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedBorrowOrder {
    pub(crate) debt_liquidity_mint: Option<String>,
    pub(crate) remaining_debt_amount: u64,
    pub(crate) filled_debt_destination: Option<String>,
    pub(crate) min_debt_term_seconds: u64,
    pub(crate) fillable_until_timestamp: u64,
    pub(crate) placed_at_timestamp: u64,
    pub(crate) last_updated_at_timestamp: u64,
    pub(crate) requested_debt_amount: u64,
    pub(crate) max_borrow_rate_bps: u32,
    pub(crate) active: bool,
    pub(crate) enable_auto_rollover_on_filled_borrows: bool,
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
    pub(crate) lowest_reserve_deposit_liquidation_ltv: u64,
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
    pub(crate) borrowing_disabled: bool,
    pub(crate) autodeleverage_target_ltv_pct: u8,
    pub(crate) lowest_reserve_deposit_max_ltv_pct: u8,
    pub(crate) num_obsolete_borrow_reserves: u8,
    pub(crate) ownership_transfer_state: u8,
    pub(crate) highest_borrow_factor_pct: u64,
    pub(crate) autodeleverage_margin_call_started_timestamp: u64,
    pub(crate) obligation_orders: [DecodedObligationOrder; 2],
    pub(crate) head_borrow_order: DecodedBorrowOrder,
    pub(crate) tail_borrow_orders: [DecodedBorrowOrder; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DecodedWithdrawalCaps {
    pub(crate) config_capacity: i64,
    pub(crate) current_total: i64,
    pub(crate) last_interval_start_timestamp: u64,
    pub(crate) config_interval_length_seconds: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DecodedCurvePoint {
    pub(crate) utilization_rate_bps: u32,
    pub(crate) borrow_rate_bps: u32,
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
    pub(crate) deposit_limit_crossed_timestamp: u64,
    pub(crate) borrow_limit_crossed_timestamp: u64,
    pub(crate) cumulative_borrow_rate_sf: ScaledFactor,
    pub(crate) accumulated_protocol_fees_sf: u128,
    pub(crate) accumulated_referrer_fees_sf: u128,
    pub(crate) pending_referrer_fees_sf: u128,
    pub(crate) absolute_referral_rate_sf: u128,
    pub(crate) token_program: Option<String>,
    pub(crate) rewards_amount_available: u64,
    pub(crate) collateral_mint: Option<String>,
    pub(crate) collateral_mint_total_supply: u64,
    pub(crate) collateral_supply_vault: Option<String>,
    pub(crate) status: u8,
    pub(crate) block_ctoken_usage: bool,
    pub(crate) emergency_mode: bool,
    pub(crate) host_fixed_interest_rate_bps: u16,
    pub(crate) min_deleveraging_bonus_bps: u16,
    pub(crate) early_repay_remaining_interest_pct: u8,
    pub(crate) interest_rate_basis: u8,
    pub(crate) protocol_order_execution_fee_pct: u8,
    pub(crate) protocol_take_rate_pct: u8,
    pub(crate) protocol_liquidation_fee_pct: u8,
    pub(crate) loan_to_value_pct: u8,
    pub(crate) liquidation_threshold_pct: u8,
    pub(crate) min_liquidation_bonus_bps: u16,
    pub(crate) max_liquidation_bonus_bps: u16,
    pub(crate) bad_debt_liquidation_bonus_bps: u16,
    pub(crate) deleveraging_margin_call_period_secs: u64,
    pub(crate) deleveraging_threshold_decrease_bps_per_day: u64,
    pub(crate) origination_fee_sf: u64,
    pub(crate) flash_loan_fee_sf: u64,
    pub(crate) borrow_rate_curve: [DecodedCurvePoint; 11],
    pub(crate) borrow_factor_pct: u64,
    pub(crate) deposit_limit: u64,
    pub(crate) borrow_limit: u64,
    pub(crate) token_name: String,
    pub(crate) price_heuristic_lower: u64,
    pub(crate) price_heuristic_upper: u64,
    pub(crate) price_heuristic_exp: u64,
    pub(crate) max_twap_divergence_bps: u64,
    pub(crate) max_age_price_seconds: u64,
    pub(crate) max_age_twap_seconds: u64,
    pub(crate) scope_prices: Option<String>,
    pub(crate) scope_price_chain: [u16; 4],
    pub(crate) scope_twap_chain: [u16; 4],
    pub(crate) switchboard_price_oracle: Option<String>,
    pub(crate) switchboard_twap_oracle: Option<String>,
    pub(crate) pyth_oracle: Option<String>,
    pub(crate) block_price_usage: bool,
    pub(crate) deposit_withdrawal_cap: DecodedWithdrawalCaps,
    pub(crate) debt_withdrawal_cap: DecodedWithdrawalCaps,
    pub(crate) elevation_groups: [u8; 20],
    pub(crate) disable_usage_as_coll_outside_emode: bool,
    pub(crate) utilization_limit_block_borrowing_above_pct: u8,
    pub(crate) autodeleverage_enabled: bool,
    pub(crate) proposer_authority_locked: bool,
    pub(crate) borrow_limit_outside_elevation_group: u64,
    pub(crate) borrow_limit_against_this_collateral_in_elevation_group: [u64; 32],
    pub(crate) deleveraging_bonus_increase_bps_per_day: u64,
    pub(crate) debt_maturity_timestamp: u64,
    pub(crate) debt_term_seconds: u64,
    pub(crate) rewards_amount_per_accrual_unit: u64,
    pub(crate) permissioned_ops: u64,
    pub(crate) borrowed_amount_outside_elevation_group: u64,
    pub(crate) borrowed_amounts_against_this_reserve_in_elevation_groups: [u64; 32],
    pub(crate) queued_collateral_amount: u64,
    pub(crate) next_issued_ticket_sequence_number: u64,
    pub(crate) next_withdrawable_ticket_sequence_number: u64,
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedElevationGroup {
    pub(crate) max_liquidation_bonus_bps: u16,
    pub(crate) id: u8,
    pub(crate) ltv_pct: u8,
    pub(crate) liquidation_threshold_pct: u8,
    pub(crate) allow_new_loans: bool,
    pub(crate) max_reserves_as_collateral: u8,
    pub(crate) debt_reserve: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedMarket {
    pub(crate) version: u64,
    pub(crate) bump_seed: u64,
    pub(crate) lending_market_owner: String,
    pub(crate) lending_market_owner_cached: String,
    pub(crate) quote_currency: String,
    pub(crate) referral_fee_bps: u16,
    pub(crate) emergency_mode: bool,
    pub(crate) autodeleverage_enabled: bool,
    pub(crate) borrow_disabled: bool,
    pub(crate) liquidation_max_debt_close_factor_pct: u8,
    pub(crate) insolvency_risk_unhealthy_ltv_pct: u8,
    pub(crate) min_full_liquidation_value_threshold: u64,
    pub(crate) max_liquidatable_debt_market_value_at_once: u64,
    pub(crate) global_allowed_borrow_value: u64,
    pub(crate) emergency_council: Option<String>,
    pub(crate) elevation_groups: [DecodedElevationGroup; 32],
    pub(crate) min_net_value_in_obligation_sf: u128,
    pub(crate) min_value_skip_liquidation_ltv_checks: u64,
    pub(crate) name: String,
    pub(crate) min_value_skip_liquidation_bf_checks: u64,
    pub(crate) individual_autodeleverage_margin_call_period_secs: u64,
    pub(crate) min_initial_deposit_amount: u64,
    pub(crate) obligation_order_execution_enabled: bool,
    pub(crate) immutable: bool,
    pub(crate) obligation_order_creation_enabled: bool,
    pub(crate) price_triggered_liquidation_disabled: bool,
    pub(crate) mature_reserve_debt_liquidation_enabled: bool,
    pub(crate) obligation_borrow_debt_term_liquidation_enabled: bool,
    pub(crate) borrow_order_creation_enabled: bool,
    pub(crate) borrow_order_execution_enabled: bool,
    pub(crate) proposer_authority: Option<String>,
    pub(crate) min_borrow_order_fill_value: u64,
    pub(crate) withdraw_ticket_issuance_enabled: bool,
    pub(crate) withdraw_ticket_redemption_enabled: bool,
    pub(crate) obligation_borrow_rollover_configuration_enabled: bool,
    pub(crate) obligation_borrow_migration_to_fixed_execution_enabled: bool,
    pub(crate) withdraw_ticket_cancellation_enabled: bool,
    pub(crate) disable_nonce_block: bool,
    pub(crate) reserve_rewards_max_apr_bps: u16,
    pub(crate) min_withdraw_queued_liquidity_value: u64,
    pub(crate) fixed_term_rollover_window_duration_seconds: u64,
    pub(crate) open_term_rollover_window_duration_seconds: u64,
    pub(crate) min_partial_rollover_value: u64,
    pub(crate) term_based_full_liquidation_duration_secs: u64,
    pub(crate) permissioning_authority: Option<String>,
    pub(crate) permissioned_ops: u64,
    pub(crate) min_obligation_order_execution_value: u64,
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
            borrowed_amount_against_this_collateral_in_elevation_group: read_u64(
                data,
                base + OBL_DEPOSIT_BORROWED_AGAINST_ELEVATION_GROUP,
            ),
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
            last_borrowed_at_timestamp: read_u64(
                data,
                base + OBL_BORROW_LAST_BORROWED_AT_TIMESTAMP,
            ),
            borrowed_amount_sf: read_u128(data, base + OBL_BORROW_AMOUNT_SF),
            market_value_sf: read_u128(data, base + OBL_BORROW_MARKET_VALUE_SF),
            borrow_factor_adjusted_market_value_sf: read_u128(
                data,
                base + OBL_BORROW_FACTOR_ADJUSTED_MARKET_VALUE_SF,
            ),
            borrowed_amount_outside_elevation_groups: read_u64(
                data,
                base + OBL_BORROW_AMOUNT_OUTSIDE_ELEVATION_GROUPS,
            ),
            fixed_term_borrow_rollover_config: decode_fixed_term_rollover(data, base),
            borrowed_amount_at_expiration: read_u64(data, base + OBL_BORROW_AMOUNT_AT_EXPIRATION),
        });
    }

    let obligation_orders = core::array::from_fn(|index| {
        decode_obligation_order(data, OBL_ORDERS + index * OBL_ORDER_STRIDE)
    });
    let head_borrow_order = decode_borrow_order(data, OBL_HEAD_BORROW_ORDER);
    let tail_borrow_orders = core::array::from_fn(|index| {
        decode_borrow_order(
            data,
            OBL_TAIL_BORROW_ORDERS + index * OBL_BORROW_ORDER_STRIDE,
        )
    });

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
        lowest_reserve_deposit_liquidation_ltv: read_u64(data, OBL_LOWEST_DEPOSIT_LIQUIDATION_LTV),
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
        borrowing_disabled: data[OBL_BORROWING_DISABLED] != 0,
        autodeleverage_target_ltv_pct: data[OBL_AUTODELEVERAGE_TARGET_LTV_PCT],
        lowest_reserve_deposit_max_ltv_pct: data[OBL_LOWEST_DEPOSIT_MAX_LTV_PCT],
        num_obsolete_borrow_reserves: data[OBL_NUM_OBSOLETE_BORROW_RESERVES],
        ownership_transfer_state: data[OBL_OWNERSHIP_TRANSFER_STATE],
        highest_borrow_factor_pct: read_u64(data, OBL_HIGHEST_BORROW_FACTOR_PCT),
        autodeleverage_margin_call_started_timestamp: read_u64(
            data,
            OBL_AUTODELEVERAGE_MARGIN_CALL_STARTED_TS,
        ),
        obligation_orders,
        head_borrow_order,
        tail_borrow_orders,
    })
}

fn decode_fixed_term_rollover(data: &[u8], base: usize) -> DecodedFixedTermRollover {
    DecodedFixedTermRollover {
        auto_rollover_enabled: data[base + OBL_BORROW_ROLLOVER_AUTO] != 0,
        open_term_allowed: data[base + OBL_BORROW_ROLLOVER_OPEN_TERM_ALLOWED] != 0,
        migration_to_fixed_enabled: data[base + OBL_BORROW_ROLLOVER_MIGRATION_TO_FIXED] != 0,
        fixed_term_rollover_window_duration_days: data[base + OBL_BORROW_ROLLOVER_WINDOW_DAYS],
        max_borrow_rate_bps: read_u32(data, base + OBL_BORROW_ROLLOVER_MAX_RATE_BPS),
        min_debt_term_seconds: read_u64(data, base + OBL_BORROW_ROLLOVER_MIN_TERM_SECONDS),
    }
}

fn decode_obligation_order(data: &[u8], base: usize) -> DecodedObligationOrder {
    DecodedObligationOrder {
        condition_threshold_sf: read_u128(data, base),
        opportunity_parameter_sf: read_u128(data, base + 16),
        min_execution_bonus_bps: read_u16(data, base + OBL_ORDER_MIN_BONUS_BPS),
        max_execution_bonus_bps: read_u16(data, base + OBL_ORDER_MAX_BONUS_BPS),
        condition_type: data[base + OBL_ORDER_CONDITION_TYPE],
        opportunity_type: data[base + OBL_ORDER_OPPORTUNITY_TYPE],
        max_borrow_rate_bps: read_u32(data, base + OBL_ORDER_MAX_BORROW_RATE_BPS),
        min_debt_term_seconds: read_u32(data, base + OBL_ORDER_MIN_DEBT_TERM_SECONDS),
        debt_mint_address: read_optional_pubkey(data, base + OBL_ORDER_DEBT_MINT),
        collateral_mint_address: read_optional_pubkey(data, base + OBL_ORDER_COLLATERAL_MINT),
    }
}

fn decode_borrow_order(data: &[u8], base: usize) -> DecodedBorrowOrder {
    DecodedBorrowOrder {
        debt_liquidity_mint: read_optional_pubkey(data, base),
        remaining_debt_amount: read_u64(data, base + OBL_BORROW_ORDER_REMAINING_DEBT),
        filled_debt_destination: read_optional_pubkey(
            data,
            base + OBL_BORROW_ORDER_FILLED_DESTINATION,
        ),
        min_debt_term_seconds: read_u64(data, base + OBL_BORROW_ORDER_MIN_DEBT_TERM_SECONDS),
        fillable_until_timestamp: read_u64(data, base + OBL_BORROW_ORDER_FILLABLE_UNTIL),
        placed_at_timestamp: read_u64(data, base + OBL_BORROW_ORDER_PLACED_AT),
        last_updated_at_timestamp: read_u64(data, base + OBL_BORROW_ORDER_LAST_UPDATED_AT),
        requested_debt_amount: read_u64(data, base + OBL_BORROW_ORDER_REQUESTED_DEBT),
        max_borrow_rate_bps: read_u32(data, base + OBL_BORROW_ORDER_MAX_BORROW_RATE_BPS),
        active: data[base + OBL_BORROW_ORDER_ACTIVE] != 0,
        enable_auto_rollover_on_filled_borrows: data[base + OBL_BORROW_ORDER_AUTO_ROLLOVER] != 0,
    }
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
    let borrow_rate_curve = core::array::from_fn(|index| {
        let base = RES_BORROW_RATE_CURVE + index * RES_BORROW_RATE_CURVE_POINT_STRIDE;
        DecodedCurvePoint {
            utilization_rate_bps: read_u32(data, base),
            borrow_rate_bps: read_u32(data, base + 4),
        }
    });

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
        deposit_limit_crossed_timestamp: read_u64(data, RES_DEPOSIT_LIMIT_CROSSED_TIMESTAMP),
        borrow_limit_crossed_timestamp: read_u64(data, RES_BORROW_LIMIT_CROSSED_TIMESTAMP),
        cumulative_borrow_rate_sf: ScaledFactor::from_limbs(factor_limbs),
        accumulated_protocol_fees_sf: read_u128(data, RES_PROTOCOL_FEES_SF),
        accumulated_referrer_fees_sf: read_u128(data, RES_REFERRER_FEES_SF),
        pending_referrer_fees_sf: read_u128(data, RES_PENDING_REFERRER_FEES_SF),
        absolute_referral_rate_sf: read_u128(data, RES_ABSOLUTE_REFERRAL_RATE_SF),
        token_program: read_optional_pubkey(data, RES_TOKEN_PROGRAM),
        rewards_amount_available: read_u64(data, RES_REWARDS_AMOUNT_AVAILABLE),
        collateral_mint: read_optional_pubkey(data, RES_COLLATERAL_MINT),
        collateral_mint_total_supply: read_u64(data, RES_COLLATERAL_SUPPLY),
        collateral_supply_vault: read_optional_pubkey(data, RES_COLLATERAL_SUPPLY_VAULT),
        status: data[RES_CONFIG_STATUS],
        block_ctoken_usage: data[RES_CONFIG_BLOCK_CTOKEN_USAGE] != 0,
        emergency_mode: data[RES_CONFIG_EMERGENCY_MODE] != 0,
        host_fixed_interest_rate_bps: read_u16(data, RES_CONFIG_HOST_FIXED_INTEREST_RATE_BPS),
        min_deleveraging_bonus_bps: read_u16(data, RES_CONFIG_MIN_DELEVERAGING_BONUS_BPS),
        early_repay_remaining_interest_pct: data[RES_CONFIG_EARLY_REPAY_REMAINING_INTEREST_PCT],
        interest_rate_basis: data[RES_CONFIG_INTEREST_RATE_BASIS],
        protocol_order_execution_fee_pct: data[RES_CONFIG_PROTOCOL_ORDER_EXECUTION_FEE_PCT],
        protocol_take_rate_pct: data[RES_CONFIG_PROTOCOL_TAKE_RATE_PCT],
        protocol_liquidation_fee_pct: data[RES_CONFIG_PROTOCOL_LIQUIDATION_FEE_PCT],
        loan_to_value_pct: data[RES_CONFIG_LOAN_TO_VALUE_PCT],
        liquidation_threshold_pct: data[RES_CONFIG_LIQUIDATION_THRESHOLD_PCT],
        min_liquidation_bonus_bps: read_u16(data, RES_CONFIG_MIN_LIQUIDATION_BONUS_BPS),
        max_liquidation_bonus_bps: read_u16(data, RES_CONFIG_MAX_LIQUIDATION_BONUS_BPS),
        bad_debt_liquidation_bonus_bps: read_u16(data, RES_CONFIG_BAD_DEBT_LIQUIDATION_BONUS_BPS),
        deleveraging_margin_call_period_secs: read_u64(
            data,
            RES_CONFIG_DELEVERAGING_MARGIN_CALL_PERIOD_SECS,
        ),
        deleveraging_threshold_decrease_bps_per_day: read_u64(
            data,
            RES_CONFIG_DELEVERAGING_THRESHOLD_DECREASE_BPS_PER_DAY,
        ),
        origination_fee_sf: read_u64(data, RES_FEES_ORIGINATION_SF),
        flash_loan_fee_sf: read_u64(data, RES_FEES_FLASH_LOAN_SF),
        borrow_rate_curve,
        borrow_factor_pct: read_u64(data, RES_CONFIG_BORROW_FACTOR_PCT),
        deposit_limit: read_u64(data, RES_CONFIG_DEPOSIT_LIMIT),
        borrow_limit: read_u64(data, RES_CONFIG_BORROW_LIMIT),
        token_name: read_fixed_text_lossy(data, RES_TOKEN_INFO_NAME, 32),
        price_heuristic_lower: read_u64(data, RES_TOKEN_INFO_HEURISTIC_LOWER),
        price_heuristic_upper: read_u64(data, RES_TOKEN_INFO_HEURISTIC_UPPER),
        price_heuristic_exp: read_u64(data, RES_TOKEN_INFO_HEURISTIC_EXP),
        max_twap_divergence_bps: read_u64(data, RES_TOKEN_INFO_MAX_TWAP_DIVERGENCE_BPS),
        max_age_price_seconds: read_u64(data, RES_TOKEN_INFO_MAX_AGE_PRICE_SECONDS),
        max_age_twap_seconds: read_u64(data, RES_TOKEN_INFO_MAX_AGE_TWAP_SECONDS),
        scope_prices: read_optional_pubkey(data, RES_CONFIG_SCOPE_PRICE_FEED),
        scope_price_chain: read_u16x4(data, RES_SCOPE_PRICE_CHAIN),
        scope_twap_chain: read_u16x4(data, RES_SCOPE_TWAP_CHAIN),
        switchboard_price_oracle: read_optional_pubkey(data, RES_CONFIG_SWITCHBOARD_PRICE),
        switchboard_twap_oracle: read_optional_pubkey(data, RES_CONFIG_SWITCHBOARD_TWAP),
        pyth_oracle: read_optional_pubkey(data, RES_CONFIG_PYTH_PRICE),
        block_price_usage: data[RES_TOKEN_INFO_BLOCK_PRICE_USAGE] != 0,
        deposit_withdrawal_cap: decode_withdrawal_caps(data, RES_CONFIG_DEPOSIT_WITHDRAWAL_CAP),
        debt_withdrawal_cap: decode_withdrawal_caps(data, RES_DEBT_WITHDRAWAL_CAP),
        elevation_groups: {
            let mut groups = [0u8; 20];
            groups.copy_from_slice(
                &data[RES_CONFIG_ELEVATION_GROUPS..RES_CONFIG_ELEVATION_GROUPS + 20],
            );
            groups
        },
        disable_usage_as_coll_outside_emode: data[RES_CONFIG_DISABLE_COLL_OUTSIDE_EMODE] != 0,
        utilization_limit_block_borrowing_above_pct: data
            [RES_CONFIG_UTILIZATION_LIMIT_BLOCK_BORROWING_ABOVE_PCT],
        autodeleverage_enabled: data[RES_CONFIG_AUTODELEVERAGE_ENABLED] != 0,
        proposer_authority_locked: data[RES_CONFIG_PROPOSER_AUTHORITY_LOCKED] != 0,
        borrow_limit_outside_elevation_group: read_u64(
            data,
            RES_CONFIG_BORROW_LIMIT_OUTSIDE_ELEVATION_GROUP,
        ),
        borrow_limit_against_this_collateral_in_elevation_group: read_u64x32(
            data,
            RES_CONFIG_BORROW_LIMIT_AGAINST_COLLATERAL_IN_ELEVATION_GROUP,
        ),
        deleveraging_bonus_increase_bps_per_day: read_u64(
            data,
            RES_CONFIG_DELEVERAGING_BONUS_INCREASE_BPS_PER_DAY,
        ),
        debt_maturity_timestamp: read_u64(data, RES_CONFIG_DEBT_MATURITY_TIMESTAMP),
        debt_term_seconds: read_u64(data, RES_CONFIG_DEBT_TERM_SECONDS),
        rewards_amount_per_accrual_unit: read_u64(data, RES_CONFIG_REWARDS_AMOUNT_PER_ACCRUAL_UNIT),
        permissioned_ops: read_u64(data, RES_CONFIG_PERMISSIONED_OPS),
        borrowed_amount_outside_elevation_group: read_u64(
            data,
            RES_BORROWED_OUTSIDE_ELEVATION_GROUP,
        ),
        borrowed_amounts_against_this_reserve_in_elevation_groups: read_u64x32(
            data,
            RES_BORROWED_AGAINST_IN_ELEVATION_GROUPS,
        ),
        queued_collateral_amount: read_u64(data, RES_WITHDRAW_QUEUE_QUEUED_COLLATERAL),
        next_issued_ticket_sequence_number: read_u64(data, RES_WITHDRAW_QUEUE_NEXT_ISSUED),
        next_withdrawable_ticket_sequence_number: read_u64(
            data,
            RES_WITHDRAW_QUEUE_NEXT_WITHDRAWABLE,
        ),
    })
}

fn decode_withdrawal_caps(data: &[u8], base: usize) -> DecodedWithdrawalCaps {
    DecodedWithdrawalCaps {
        config_capacity: read_i64(data, base),
        current_total: read_i64(data, base + 8),
        last_interval_start_timestamp: read_u64(data, base + 16),
        config_interval_length_seconds: read_u64(data, base + 24),
    }
}

/// Decode a lending market account payload used for config/group/oracle facts.
#[allow(dead_code)]
pub(crate) fn decode_market(data: &[u8]) -> Result<DecodedMarket, DecodeError> {
    check_header(data, MARKET_DATA_LEN, &MARKET_DISCRIMINATOR)?;
    let version = read_u64(data, MARKET_VERSION);
    if version != MARKET_SUPPORTED_VERSION {
        return Err(DecodeError::UnsupportedLayout {
            detail: format!("lending market version {version} is not supported"),
        });
    }
    let elevation_groups = core::array::from_fn(|index| {
        decode_elevation_group(
            data,
            MARKET_ELEVATION_GROUPS + index * MARKET_ELEVATION_GROUP_STRIDE,
        )
    });
    Ok(DecodedMarket {
        version,
        bump_seed: read_u64(data, MARKET_BUMP_SEED),
        lending_market_owner: read_nonzero_pubkey(data, MARKET_OWNER, "lending market owner")?,
        lending_market_owner_cached: read_pubkey(data, MARKET_OWNER_CACHED),
        quote_currency: read_fixed_text(data, MARKET_QUOTE_CURRENCY, 32, "quote currency")?,
        referral_fee_bps: read_u16(data, MARKET_REFERRAL_FEE_BPS),
        emergency_mode: data[MARKET_EMERGENCY_MODE] != 0,
        autodeleverage_enabled: data[MARKET_AUTODELEVERAGE_ENABLED] != 0,
        borrow_disabled: data[MARKET_BORROW_DISABLED] != 0,
        liquidation_max_debt_close_factor_pct: data[MARKET_LIQUIDATION_MAX_DEBT_CLOSE_FACTOR_PCT],
        insolvency_risk_unhealthy_ltv_pct: data[MARKET_INSOLVENCY_RISK_UNHEALTHY_LTV_PCT],
        min_full_liquidation_value_threshold: read_u64(
            data,
            MARKET_MIN_FULL_LIQUIDATION_VALUE_THRESHOLD,
        ),
        max_liquidatable_debt_market_value_at_once: read_u64(
            data,
            MARKET_MAX_LIQUIDATABLE_DEBT_MARKET_VALUE_AT_ONCE,
        ),
        global_allowed_borrow_value: read_u64(data, MARKET_GLOBAL_ALLOWED_BORROW_VALUE),
        emergency_council: read_optional_pubkey(data, MARKET_EMERGENCY_COUNCIL),
        elevation_groups,
        min_net_value_in_obligation_sf: read_u128(data, MARKET_MIN_NET_VALUE_IN_OBLIGATION_SF),
        min_value_skip_liquidation_ltv_checks: read_u64(
            data,
            MARKET_MIN_VALUE_SKIP_LIQUIDATION_LTV_CHECKS,
        ),
        name: read_fixed_text(data, MARKET_NAME, 32, "lending market name")?,
        min_value_skip_liquidation_bf_checks: read_u64(
            data,
            MARKET_MIN_VALUE_SKIP_LIQUIDATION_BF_CHECKS,
        ),
        individual_autodeleverage_margin_call_period_secs: read_u64(
            data,
            MARKET_INDIVIDUAL_AUTODELEVERAGE_MARGIN_CALL_PERIOD_SECS,
        ),
        min_initial_deposit_amount: read_u64(data, MARKET_MIN_INITIAL_DEPOSIT_AMOUNT),
        obligation_order_execution_enabled: data[MARKET_OBLIGATION_ORDER_EXECUTION_ENABLED] != 0,
        immutable: data[MARKET_IMMUTABLE] != 0,
        obligation_order_creation_enabled: data[MARKET_OBLIGATION_ORDER_CREATION_ENABLED] != 0,
        price_triggered_liquidation_disabled: data[MARKET_PRICE_TRIGGERED_LIQUIDATION_DISABLED]
            != 0,
        mature_reserve_debt_liquidation_enabled: data
            [MARKET_MATURE_RESERVE_DEBT_LIQUIDATION_ENABLED]
            != 0,
        obligation_borrow_debt_term_liquidation_enabled: data
            [MARKET_OBLIGATION_BORROW_DEBT_TERM_LIQUIDATION_ENABLED]
            != 0,
        borrow_order_creation_enabled: data[MARKET_BORROW_ORDER_CREATION_ENABLED] != 0,
        borrow_order_execution_enabled: data[MARKET_BORROW_ORDER_EXECUTION_ENABLED] != 0,
        proposer_authority: read_optional_pubkey(data, MARKET_PROPOSER_AUTHORITY),
        min_borrow_order_fill_value: read_u64(data, MARKET_MIN_BORROW_ORDER_FILL_VALUE),
        withdraw_ticket_issuance_enabled: data[MARKET_WITHDRAW_TICKET_ISSUANCE_ENABLED] != 0,
        withdraw_ticket_redemption_enabled: data[MARKET_WITHDRAW_TICKET_REDEMPTION_ENABLED] != 0,
        obligation_borrow_rollover_configuration_enabled: data
            [MARKET_OBLIGATION_BORROW_ROLLOVER_CONFIGURATION_ENABLED]
            != 0,
        obligation_borrow_migration_to_fixed_execution_enabled: data
            [MARKET_OBLIGATION_BORROW_MIGRATION_TO_FIXED_EXECUTION_ENABLED]
            != 0,
        withdraw_ticket_cancellation_enabled: data[MARKET_WITHDRAW_TICKET_CANCELLATION_ENABLED]
            != 0,
        disable_nonce_block: data[MARKET_DISABLE_NONCE_BLOCK] != 0,
        reserve_rewards_max_apr_bps: read_u16(data, MARKET_RESERVE_REWARDS_MAX_APR_BPS),
        min_withdraw_queued_liquidity_value: read_u64(
            data,
            MARKET_MIN_WITHDRAW_QUEUED_LIQUIDITY_VALUE,
        ),
        fixed_term_rollover_window_duration_seconds: read_u64(
            data,
            MARKET_FIXED_TERM_ROLLOVER_WINDOW_DURATION_SECONDS,
        ),
        open_term_rollover_window_duration_seconds: read_u64(
            data,
            MARKET_OPEN_TERM_ROLLOVER_WINDOW_DURATION_SECONDS,
        ),
        min_partial_rollover_value: read_u64(data, MARKET_MIN_PARTIAL_ROLLOVER_VALUE),
        term_based_full_liquidation_duration_secs: read_u64(
            data,
            MARKET_TERM_BASED_FULL_LIQUIDATION_DURATION_SECS,
        ),
        permissioning_authority: read_optional_pubkey(data, MARKET_PERMISSIONING_AUTHORITY),
        permissioned_ops: read_u64(data, MARKET_PERMISSIONED_OPS),
        min_obligation_order_execution_value: read_u64(
            data,
            MARKET_MIN_OBLIGATION_ORDER_EXECUTION_VALUE,
        ),
    })
}

#[allow(dead_code)]
fn decode_elevation_group(data: &[u8], base: usize) -> DecodedElevationGroup {
    DecodedElevationGroup {
        max_liquidation_bonus_bps: read_u16(data, base + MARKET_ELEVATION_GROUP_MAX_BONUS_BPS),
        id: data[base + MARKET_ELEVATION_GROUP_ID],
        ltv_pct: data[base + MARKET_ELEVATION_GROUP_LTV_PCT],
        liquidation_threshold_pct: data[base + MARKET_ELEVATION_GROUP_LIQUIDATION_THRESHOLD_PCT],
        allow_new_loans: data[base + MARKET_ELEVATION_GROUP_ALLOW_NEW_LOANS] != 0,
        max_reserves_as_collateral: data[base + MARKET_ELEVATION_GROUP_MAX_RESERVES_AS_COLLATERAL],
        debt_reserve: read_optional_pubkey(data, base + MARKET_ELEVATION_GROUP_DEBT_RESERVE),
    }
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

/// Anchor discriminator for Pyth Receiver `account:PriceUpdateV2`.
pub(crate) const PYTH_PRICE_UPDATE_V2_DISCRIMINATOR: [u8; 8] =
    [34, 241, 35, 99, 157, 126, 244, 205];
/// Minimum serialized size of a Pyth Receiver `PriceUpdateV2` account.
pub(crate) const PYTH_PRICE_UPDATE_V2_DATA_LEN: usize = 133;

/// Decoded facts from a Pyth Receiver `PriceUpdateV2` account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedPythPriceUpdate {
    pub(crate) price: i64,
    pub(crate) confidence: u64,
    pub(crate) exponent: i32,
    pub(crate) publish_time: i64,
    pub(crate) ema_price: i64,
    pub(crate) ema_confidence: u64,
    pub(crate) full_verification: bool,
}

/// Decode a Pyth Receiver `PriceUpdateV2` account payload. Only full
/// verification is accepted; partial verification is surfaced as false so the
/// caller can reject it as an invalid price. The Borsh layout matches the
/// vendored KLend mock in `vendor/klend/libs/klend-interface/tests/integration/pyth.rs`.
pub(crate) fn decode_pyth_price_update(data: &[u8]) -> Result<DecodedPythPriceUpdate, DecodeError> {
    check_header(
        data,
        PYTH_PRICE_UPDATE_V2_DATA_LEN,
        &PYTH_PRICE_UPDATE_V2_DISCRIMINATOR,
    )?;
    let verification = data[40];
    let full_verification = match verification {
        0 => false,
        1 => true,
        _ => {
            return Err(DecodeError::InvalidField {
                detail: "pyth verification level",
            });
        }
    };
    // Layout after discriminator:
    // write_authority 32 bytes, verification_level u8, feed_id [u8;32],
    // price i64, conf u64, exponent i32, publish_time i64, prev_publish_time i64,
    // ema_price i64, ema_conf u64, posted_slot u64.
    let price = read_i64(data, 73);
    let confidence = read_u64(data, 81);
    let exponent = read_i32(data, 89);
    let publish_time = read_i64(data, 93);
    let ema_price = read_i64(data, 109);
    let ema_confidence = read_u64(data, 117);
    if price < 0 || ema_price < 0 || publish_time < 0 {
        return Err(DecodeError::InvalidField {
            detail: "negative pyth price or publish time",
        });
    }
    Ok(DecodedPythPriceUpdate {
        price,
        confidence,
        exponent,
        publish_time,
        ema_price,
        ema_confidence,
        full_verification,
    })
}

fn read_i32(data: &[u8], offset: usize) -> i32 {
    let mut bytes = [0u8; 4];
    bytes.copy_from_slice(&data[offset..offset + 4]);
    i32::from_le_bytes(bytes)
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

fn read_u16(data: &[u8], offset: usize) -> u16 {
    let mut bytes = [0u8; 2];
    bytes.copy_from_slice(&data[offset..offset + 2]);
    u16::from_le_bytes(bytes)
}

fn read_u32(data: &[u8], offset: usize) -> u32 {
    let mut bytes = [0u8; 4];
    bytes.copy_from_slice(&data[offset..offset + 4]);
    u32::from_le_bytes(bytes)
}

fn read_u16x4(data: &[u8], offset: usize) -> [u16; 4] {
    core::array::from_fn(|index| read_u16(data, offset + index * 2))
}

fn read_u64x32(data: &[u8], offset: usize) -> [u64; 32] {
    core::array::from_fn(|index| read_u64(data, offset + index * 8))
}

fn read_fixed_text(
    data: &[u8],
    offset: usize,
    length: usize,
    field: &'static str,
) -> Result<String, DecodeError> {
    let bytes = &data[offset..offset + length];
    let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(length);
    let text = std::str::from_utf8(&bytes[..end])
        .map_err(|_| DecodeError::InvalidField { detail: field })?;
    Ok(text.to_string())
}

/// Best-effort text decode for fields that existing read paths already accept.
fn read_fixed_text_lossy(data: &[u8], offset: usize, length: usize) -> String {
    let bytes = &data[offset..offset + length];
    let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(length);
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn read_u128(data: &[u8], offset: usize) -> u128 {
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&data[offset..offset + 16]);
    u128::from_le_bytes(bytes)
}
