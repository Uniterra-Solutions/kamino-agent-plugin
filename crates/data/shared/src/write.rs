//! Pure data shapes for KLend collateral write intents, plans, previews and
//! reports.
//!
//! Every validated shape keeps its fields private and narrows construction
//! through a named constructor. Constructors reject invalid input with a fixed
//! safe error and never repeat the rejected text. This module contains only
//! shape and data; validation policy, hashing, rounding and state transitions
//! belong to the component layer.
//!
//! Control-protocol (signer-host unlock) shapes are intentionally absent from
//! this CLI-facing crate:
//!
//! ```compile_fail
//! use uniclaviger_data::write::control::ControlRequest;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::signer::control::UnlockRequest;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::write::FeeBound;
//! let _ = FeeBound { max_lamports: 0 };
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::write::WriteStatus;
//! let _ = WriteStatus::Confirmed.is_success();
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::write::WriteReport;
//! let _ = WriteReport {
//!     schema_version: unreachable!(),
//!     command: unreachable!(),
//!     operation: unreachable!(),
//!     network: unreachable!(),
//!     wallet: unreachable!(),
//!     signer_public_key: None,
//!     market: unreachable!(),
//!     obligation: None,
//!     reserve: unreachable!(),
//!     liquidity_mint: unreachable!(),
//!     liquidity_decimals: 0,
//!     collateral_decimals: 0,
//!     amount: unreachable!(),
//!     quote: None,
//!     obligation_action: unreachable!(),
//!     created_obligation: None,
//!     created_user_metadata: false,
//!     rent: Vec::new(),
//!     total_rent_lamports: 0,
//!     fee_lamports: None,
//!     preview_digest: None,
//!     attempt: 0,
//!     status: unreachable!(),
//!     signature: None,
//!     slot: None,
//!     confirmed_at: None,
//!     expires_at: None,
//!     warnings: Vec::new(),
//!     issues: Vec::new(),
//!     next_action: None,
//!     error_code: None,
//! };
//! ```

use std::fmt;
use std::str::FromStr;

use serde::de::Error as DeError;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uniclaviger_kernel::data;

use crate::shapes::*;

/// Schema version of the write report JSON document. Existing read-only
/// reports keep `cli-output/v1`; write reports use their own version.
pub const WRITE_OUTPUT_SCHEMA_VERSION: &str = "tx-output/v1";

/// Solana transaction size limit in bytes (including signatures).
pub const MAX_TRANSACTION_BYTES: usize = 1_232;

/// Maximum bytes accepted for one unsigned message serialization.
pub const MAX_UNSIGNED_MESSAGE_BYTES: usize = MAX_TRANSACTION_BYTES;

/// Maximum signer/control protocol frame size used by the host boundary.
pub const MAX_SIGNER_FRAME_BYTES: usize = 64 * 1_024;

fn invalid(message: &'static str) -> SafeError {
    SafeError::new(SafeErrorCode::InvalidInput, message)
}

data! {
    /// The two P0 write operations.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum WriteOperation {
        DepositCollateral,
        WithdrawCollateral,
    }
}

impl WriteOperation {
    pub const ALL: &'static [WriteOperation] = &[
        WriteOperation::DepositCollateral,
        WriteOperation::WithdrawCollateral,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            WriteOperation::DepositCollateral => "deposit-collateral",
            WriteOperation::WithdrawCollateral => "withdraw-collateral",
        }
    }
}

impl fmt::Display for WriteOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

data! {
    /// CLI command name carried by a write report.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum WriteCommand {
        DepositCollateral,
        WithdrawCollateral,
    }
}

impl WriteCommand {
    pub const fn as_str(self) -> &'static str {
        match self {
            WriteCommand::DepositCollateral => "deposit-collateral",
            WriteCommand::WithdrawCollateral => "withdraw-collateral",
        }
    }

    pub const fn for_operation(operation: WriteOperation) -> Self {
        match operation {
            WriteOperation::DepositCollateral => WriteCommand::DepositCollateral,
            WriteOperation::WithdrawCollateral => WriteCommand::WithdrawCollateral,
        }
    }
}

data! {
    /// Amount input semantics: deposit takes liquidity base units; withdraw
    /// takes collateral cToken base units or `--all`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case", try_from = "RawAmountSpec")]
    pub enum AmountSpec {
        LiquidityBaseUnits(u64),
        CollateralBaseUnits(u64),
        AllCollateral,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum RawAmountSpec {
    LiquidityBaseUnits(u64),
    CollateralBaseUnits(u64),
    AllCollateral,
}

impl TryFrom<RawAmountSpec> for AmountSpec {
    type Error = SafeError;

    fn try_from(raw: RawAmountSpec) -> Result<Self, Self::Error> {
        match raw {
            RawAmountSpec::LiquidityBaseUnits(value) => Self::liquidity_base_units(value),
            RawAmountSpec::CollateralBaseUnits(value) => Self::collateral_base_units(value),
            RawAmountSpec::AllCollateral => Ok(Self::all_collateral()),
        }
    }
}

impl AmountSpec {
    pub fn liquidity_base_units(value: u64) -> Result<Self, SafeError> {
        if value == 0 {
            return Err(invalid("amount must be non-zero"));
        }
        Ok(AmountSpec::LiquidityBaseUnits(value))
    }

    pub fn collateral_base_units(value: u64) -> Result<Self, SafeError> {
        if value == 0 {
            return Err(invalid("amount must be non-zero"));
        }
        Ok(AmountSpec::CollateralBaseUnits(value))
    }

    pub const fn all_collateral() -> Self {
        AmountSpec::AllCollateral
    }

    pub const fn base_units(self) -> Option<u64> {
        match self {
            AmountSpec::LiquidityBaseUnits(value) | AmountSpec::CollateralBaseUnits(value) => {
                Some(value)
            }
            AmountSpec::AllCollateral => None,
        }
    }
}

data! {
    /// Frozen target account binding. The target never includes a key or
    /// key-file path.
    #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case", try_from = "RawWriteTarget")]
    pub enum WriteTarget {
        KlendObligation {
            market: AccountId,
            obligation: AccountId,
        },
        KlendReserve {
            reserve: AccountId,
            liquidity_mint: MintId,
        },
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum RawWriteTarget {
    KlendObligation {
        market: AccountId,
        obligation: AccountId,
    },
    KlendReserve {
        reserve: AccountId,
        liquidity_mint: MintId,
    },
}

impl TryFrom<RawWriteTarget> for WriteTarget {
    type Error = SafeError;

    fn try_from(raw: RawWriteTarget) -> Result<Self, Self::Error> {
        match raw {
            RawWriteTarget::KlendObligation { market, obligation } => {
                Self::klend_obligation(market, obligation)
            }
            RawWriteTarget::KlendReserve {
                reserve,
                liquidity_mint,
            } => Self::klend_reserve(reserve, liquidity_mint),
        }
    }
}

impl WriteTarget {
    pub fn klend_obligation(market: AccountId, obligation: AccountId) -> Result<Self, SafeError> {
        if market.as_str().is_empty() || obligation.as_str().is_empty() {
            return Err(invalid("target account is required"));
        }
        Ok(WriteTarget::KlendObligation { market, obligation })
    }

    pub fn klend_reserve(reserve: AccountId, liquidity_mint: MintId) -> Result<Self, SafeError> {
        if reserve.as_str().is_empty() || liquidity_mint.0.is_empty() {
            return Err(invalid("target reserve is required"));
        }
        Ok(WriteTarget::KlendReserve {
            reserve,
            liquidity_mint,
        })
    }
}

data! {
    /// How the KLend obligation for a deposit is resolved. P0 only creates a
    /// Vanilla `tag = 0, id = 0` obligation; withdraw never creates one.
    #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case", try_from = "RawObligationResolution")]
    pub enum ObligationResolution {
        UseExisting {
            address: AccountId,
        },
        CreateNew {
            pda: AccountId,
            tag: u8,
            id: u8,
            create_user_metadata: bool,
        },
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum RawObligationResolution {
    UseExisting {
        address: AccountId,
    },
    CreateNew {
        pda: AccountId,
        tag: u8,
        id: u8,
        create_user_metadata: bool,
    },
}

impl TryFrom<RawObligationResolution> for ObligationResolution {
    type Error = SafeError;

    fn try_from(raw: RawObligationResolution) -> Result<Self, Self::Error> {
        match raw {
            RawObligationResolution::UseExisting { address } => Self::use_existing(address),
            RawObligationResolution::CreateNew {
                pda,
                tag,
                id,
                create_user_metadata,
            } => Self::create_new(pda, tag, id, create_user_metadata),
        }
    }
}

impl ObligationResolution {
    pub fn use_existing(address: AccountId) -> Result<Self, SafeError> {
        if address.as_str().is_empty() {
            return Err(invalid("existing obligation address is required"));
        }
        Ok(ObligationResolution::UseExisting { address })
    }

    pub fn create_new_vanilla(
        pda: AccountId,
        create_user_metadata: bool,
    ) -> Result<Self, SafeError> {
        if pda.as_str().is_empty() {
            return Err(invalid("new obligation PDA is required"));
        }
        Ok(ObligationResolution::CreateNew {
            pda,
            tag: 0,
            id: 0,
            create_user_metadata,
        })
    }

    /// General constructor for tests and future layouts; P0 refuses any
    /// non-Vanilla tag or id.
    pub fn create_new(
        pda: AccountId,
        tag: u8,
        id: u8,
        create_user_metadata: bool,
    ) -> Result<Self, SafeError> {
        if pda.as_str().is_empty() {
            return Err(invalid("new obligation PDA is required"));
        }
        if tag != 0 || id != 0 {
            return Err(invalid(
                "only the Vanilla tag 0 id 0 obligation is supported",
            ));
        }
        Ok(ObligationResolution::CreateNew {
            pda,
            tag,
            id,
            create_user_metadata,
        })
    }
}

data! {
    /// One deposited collateral position inside an obligation snapshot.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ObligationDepositSnapshot {
        reserve: AccountId,
        deposited_collateral: u64,
    }
}

impl ObligationDepositSnapshot {
    pub fn new(reserve: AccountId, deposited_collateral: u64) -> Self {
        Self {
            reserve,
            deposited_collateral,
        }
    }

    pub fn reserve(&self) -> &AccountId {
        &self.reserve
    }

    pub fn deposited_collateral(&self) -> u64 {
        self.deposited_collateral
    }
}

data! {
    /// One borrowed position inside an obligation snapshot.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ObligationBorrowSnapshot {
        reserve: AccountId,
        borrowed_amount: u64,
    }
}

impl ObligationBorrowSnapshot {
    pub fn new(reserve: AccountId, borrowed_amount: u64) -> Self {
        Self {
            reserve,
            borrowed_amount,
        }
    }

    pub fn reserve(&self) -> &AccountId {
        &self.reserve
    }

    pub fn borrowed_amount(&self) -> u64 {
        self.borrowed_amount
    }
}

data! {
    /// Snapshot of one wallet-owned KLend obligation at a slot.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ObligationSnapshot {
        address: AccountId,
        market: AccountId,
        owner: WalletAddress,
        slot: Slot,
        deposits: Vec<ObligationDepositSnapshot>,
        borrows: Vec<ObligationBorrowSnapshot>,
        referrer: Option<AccountId>,
        farm_stake_active: bool,
    }
}

impl ObligationSnapshot {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        address: AccountId,
        market: AccountId,
        owner: WalletAddress,
        slot: Slot,
        deposits: Vec<ObligationDepositSnapshot>,
        borrows: Vec<ObligationBorrowSnapshot>,
        referrer: Option<AccountId>,
        farm_stake_active: bool,
    ) -> Self {
        Self {
            address,
            market,
            owner,
            slot,
            deposits,
            borrows,
            referrer,
            farm_stake_active,
        }
    }

    pub fn address(&self) -> &AccountId {
        &self.address
    }

    pub fn market(&self) -> &AccountId {
        &self.market
    }

    pub fn owner(&self) -> &WalletAddress {
        &self.owner
    }

    pub fn slot(&self) -> Slot {
        self.slot
    }

    pub fn deposits(&self) -> &[ObligationDepositSnapshot] {
        &self.deposits
    }

    pub fn borrows(&self) -> &[ObligationBorrowSnapshot] {
        &self.borrows
    }

    pub fn referrer(&self) -> Option<&AccountId> {
        self.referrer.as_ref()
    }

    pub fn farm_stake_active(&self) -> bool {
        self.farm_stake_active
    }
}

data! {
    /// Snapshot of one KLend reserve at a slot. Unknown quantitative fields
    /// stay explicit options instead of defaulting to zero.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ReserveSnapshot {
        reserve: AccountId,
        market: AccountId,
        liquidity_mint: MintId,
        collateral_mint: MintId,
        liquidity_decimals: u8,
        collateral_decimals: u8,
        total_liquidity: u64,
        collateral_supply: u64,
        freely_available_liquidity: u64,
        queued_liquidity: u64,
        deposit_limit: Option<u64>,
        farm_collateral: Option<AccountId>,
        reserve_version: u8,
        obsolete: bool,
        emergency_mode: bool,
        stale: bool,
        slot: Slot,
    }
}

impl ReserveSnapshot {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        reserve: AccountId,
        market: AccountId,
        liquidity_mint: MintId,
        collateral_mint: MintId,
        liquidity_decimals: u8,
        collateral_decimals: u8,
        total_liquidity: u64,
        collateral_supply: u64,
        freely_available_liquidity: u64,
        queued_liquidity: u64,
        deposit_limit: Option<u64>,
        farm_collateral: Option<AccountId>,
        reserve_version: u8,
        obsolete: bool,
        emergency_mode: bool,
        stale: bool,
        slot: Slot,
    ) -> Self {
        Self {
            reserve,
            market,
            liquidity_mint,
            collateral_mint,
            liquidity_decimals,
            collateral_decimals,
            total_liquidity,
            collateral_supply,
            freely_available_liquidity,
            queued_liquidity,
            deposit_limit,
            farm_collateral,
            reserve_version,
            obsolete,
            emergency_mode,
            stale,
            slot,
        }
    }

    pub fn reserve(&self) -> &AccountId {
        &self.reserve
    }

    pub fn market(&self) -> &AccountId {
        &self.market
    }

    pub fn liquidity_mint(&self) -> &MintId {
        &self.liquidity_mint
    }

    pub fn collateral_mint(&self) -> &MintId {
        &self.collateral_mint
    }

    pub fn liquidity_decimals(&self) -> u8 {
        self.liquidity_decimals
    }

    pub fn collateral_decimals(&self) -> u8 {
        self.collateral_decimals
    }

    pub fn total_liquidity(&self) -> u64 {
        self.total_liquidity
    }

    pub fn collateral_supply(&self) -> u64 {
        self.collateral_supply
    }

    pub fn freely_available_liquidity(&self) -> u64 {
        self.freely_available_liquidity
    }

    pub fn queued_liquidity(&self) -> u64 {
        self.queued_liquidity
    }

    pub fn deposit_limit(&self) -> Option<u64> {
        self.deposit_limit
    }

    pub fn farm_collateral(&self) -> Option<&AccountId> {
        self.farm_collateral.as_ref()
    }

    pub fn reserve_version(&self) -> u8 {
        self.reserve_version
    }

    pub fn obsolete(&self) -> bool {
        self.obsolete
    }

    pub fn emergency_mode(&self) -> bool {
        self.emergency_mode
    }

    pub fn stale(&self) -> bool {
        self.stale
    }

    pub fn slot(&self) -> Slot {
        self.slot
    }
}

data! {
    /// Inclusive bounds for an expected withdrawal liquidity quote.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(try_from = "RawQuoteBounds")]
    pub struct QuoteBounds {
        min_liquidity: u64,
        max_liquidity: u64,
    }
}

#[derive(Deserialize)]
struct RawQuoteBounds {
    min_liquidity: u64,
    max_liquidity: u64,
}

impl TryFrom<RawQuoteBounds> for QuoteBounds {
    type Error = SafeError;

    fn try_from(raw: RawQuoteBounds) -> Result<Self, Self::Error> {
        Self::new(raw.min_liquidity, raw.max_liquidity)
    }
}

impl QuoteBounds {
    pub fn new(min_liquidity: u64, max_liquidity: u64) -> Result<Self, SafeError> {
        if min_liquidity > max_liquidity {
            return Err(invalid("quote bounds are inverted"));
        }
        Ok(Self {
            min_liquidity,
            max_liquidity,
        })
    }

    pub fn min_liquidity(&self) -> u64 {
        self.min_liquidity
    }

    pub fn max_liquidity(&self) -> u64 {
        self.max_liquidity
    }
}

data! {
    /// Exact quote for one deposit or withdraw operation, using integer
    /// base units only (never floats).
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case", try_from = "RawCollateralQuote")]
    pub enum CollateralQuote {
        Deposit {
            requested_liquidity: u64,
            actual_liquidity: u64,
            minted_collateral: u64,
            liquidity_decimals: u8,
            collateral_decimals: u8,
            bounds: QuoteBounds,
        },
        Withdraw {
            collateral: u64,
            expected_liquidity: u64,
            liquidity_decimals: u8,
            collateral_decimals: u8,
            bounds: QuoteBounds,
            projected_ltv: Option<ExactDecimal>,
            projected_health: Option<ExactDecimal>,
            closes_obligation: bool,
        },
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum RawCollateralQuote {
    Deposit {
        requested_liquidity: u64,
        actual_liquidity: u64,
        minted_collateral: u64,
        liquidity_decimals: u8,
        collateral_decimals: u8,
        bounds: QuoteBounds,
    },
    Withdraw {
        collateral: u64,
        expected_liquidity: u64,
        liquidity_decimals: u8,
        collateral_decimals: u8,
        bounds: QuoteBounds,
        projected_ltv: Option<ExactDecimal>,
        projected_health: Option<ExactDecimal>,
        closes_obligation: bool,
    },
}

impl TryFrom<RawCollateralQuote> for CollateralQuote {
    type Error = SafeError;

    fn try_from(raw: RawCollateralQuote) -> Result<Self, Self::Error> {
        match raw {
            RawCollateralQuote::Deposit {
                requested_liquidity,
                actual_liquidity,
                minted_collateral,
                liquidity_decimals,
                collateral_decimals,
                bounds,
            } => Self::deposit(
                requested_liquidity,
                actual_liquidity,
                minted_collateral,
                liquidity_decimals,
                collateral_decimals,
                bounds.min_liquidity(),
                bounds.max_liquidity(),
            ),
            RawCollateralQuote::Withdraw {
                collateral,
                expected_liquidity,
                liquidity_decimals,
                collateral_decimals,
                bounds,
                projected_ltv,
                projected_health,
                closes_obligation,
            } => Self::withdraw(
                collateral,
                expected_liquidity,
                liquidity_decimals,
                collateral_decimals,
                bounds.min_liquidity(),
                bounds.max_liquidity(),
                projected_ltv,
                projected_health,
                closes_obligation,
            ),
        }
    }
}

impl CollateralQuote {
    #[allow(clippy::too_many_arguments)]
    pub fn deposit(
        requested_liquidity: u64,
        actual_liquidity: u64,
        minted_collateral: u64,
        liquidity_decimals: u8,
        collateral_decimals: u8,
        min_expected: u64,
        max_expected: u64,
    ) -> Result<Self, SafeError> {
        if requested_liquidity == 0 || actual_liquidity == 0 {
            return Err(invalid("deposit liquidity amount must be non-zero"));
        }
        if actual_liquidity > requested_liquidity {
            return Err(invalid("actual deposit liquidity exceeds requested"));
        }
        if minted_collateral == 0 {
            return Err(invalid("minted collateral must be non-zero"));
        }
        let bounds = QuoteBounds::new(min_expected, max_expected)?;
        Ok(CollateralQuote::Deposit {
            requested_liquidity,
            actual_liquidity,
            minted_collateral,
            liquidity_decimals,
            collateral_decimals,
            bounds,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn withdraw(
        collateral: u64,
        expected_liquidity: u64,
        liquidity_decimals: u8,
        collateral_decimals: u8,
        min_liquidity: u64,
        max_liquidity: u64,
        projected_ltv: Option<ExactDecimal>,
        projected_health: Option<ExactDecimal>,
        closes_obligation: bool,
    ) -> Result<Self, SafeError> {
        if collateral == 0 {
            return Err(invalid("collateral amount must be non-zero"));
        }
        let bounds = QuoteBounds::new(min_liquidity, max_liquidity)?;
        Ok(CollateralQuote::Withdraw {
            collateral,
            expected_liquidity,
            liquidity_decimals,
            collateral_decimals,
            bounds,
            projected_ltv,
            projected_health,
            closes_obligation,
        })
    }
}

data! {
    /// Rent estimate for one account size at a recorded source slot.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(try_from = "RawRentEstimate")]
    pub struct RentEstimate {
        lamports: u64,
        bytes: u32,
        slot: Slot,
    }
}

#[derive(Deserialize)]
struct RawRentEstimate {
    lamports: u64,
    bytes: u32,
    slot: Slot,
}

impl TryFrom<RawRentEstimate> for RentEstimate {
    type Error = SafeError;

    fn try_from(raw: RawRentEstimate) -> Result<Self, Self::Error> {
        Self::new(raw.lamports, raw.bytes, raw.slot)
    }
}

impl RentEstimate {
    pub fn new(lamports: u64, bytes: u32, slot: Slot) -> Result<Self, SafeError> {
        if bytes == 0 {
            return Err(invalid("rent account size must be non-zero"));
        }
        Ok(Self {
            lamports,
            bytes,
            slot,
        })
    }

    pub fn lamports(&self) -> u64 {
        self.lamports
    }

    pub fn bytes(&self) -> u32 {
        self.bytes
    }

    pub fn slot(&self) -> Slot {
        self.slot
    }
}

data! {
    /// Maximum transaction fee accepted by a confirmation.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(try_from = "RawFeeBound")]
    pub struct FeeBound {
        max_lamports: u64,
    }
}

#[derive(Deserialize)]
struct RawFeeBound {
    max_lamports: u64,
}

impl TryFrom<RawFeeBound> for FeeBound {
    type Error = SafeError;

    fn try_from(raw: RawFeeBound) -> Result<Self, Self::Error> {
        Self::new(raw.max_lamports)
    }
}

impl FeeBound {
    pub fn new(max_lamports: u64) -> Result<Self, SafeError> {
        if max_lamports == 0 {
            return Err(invalid("fee bound must be non-zero"));
        }
        Ok(Self { max_lamports })
    }

    pub fn max_lamports(&self) -> u64 {
        self.max_lamports
    }
}

data! {
    /// Maximum total rent accepted by a confirmation.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(try_from = "RawRentBound")]
    pub struct RentBound {
        max_lamports: u64,
    }
}

#[derive(Deserialize)]
struct RawRentBound {
    max_lamports: u64,
}

impl TryFrom<RawRentBound> for RentBound {
    type Error = SafeError;

    fn try_from(raw: RawRentBound) -> Result<Self, Self::Error> {
        Self::new(raw.max_lamports)
    }
}

impl RentBound {
    pub fn new(max_lamports: u64) -> Result<Self, SafeError> {
        if max_lamports == 0 {
            return Err(invalid("rent bound must be non-zero"));
        }
        Ok(Self { max_lamports })
    }

    pub fn max_lamports(&self) -> u64 {
        self.max_lamports
    }
}

data! {
    /// Policy version bound into every confirmation digest.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(transparent)]
    pub struct PolicyVersion(pub u16);
}

data! {
    /// Public signer Ed25519 key (32 bytes, canonical Base58).
    #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct SignerPublicKey {
        bytes: [u8; 32],
        canonical: String,
    }
}

impl SignerPublicKey {
    pub fn parse(input: &str) -> Result<Self, SafeError> {
        if input.is_empty()
            || input.chars().any(|c| !matches!(c, '1'..='9' | 'A'..='H' | 'J'..='N' | 'P'..='Z' | 'a'..='k' | 'm'..='z'))
        {
            return Err(invalid("invalid signer public key"));
        }
        let decoded = bs58::decode(input)
            .into_vec()
            .map_err(|_| invalid("invalid signer public key"))?;
        let bytes: [u8; 32] = decoded
            .try_into()
            .map_err(|_| invalid("invalid signer public key"))?;
        let canonical = bs58::encode(bytes).into_string();
        if canonical != input {
            return Err(invalid("invalid signer public key"));
        }
        Ok(Self { bytes, canonical })
    }

    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        let canonical = bs58::encode(bytes).into_string();
        Self { bytes, canonical }
    }

    pub fn bytes(&self) -> [u8; 32] {
        self.bytes
    }

    pub fn as_str(&self) -> &str {
        &self.canonical
    }
}

impl fmt::Debug for SignerPublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SignerPublicKey")
            .field(&self.canonical)
            .finish()
    }
}

impl fmt::Display for SignerPublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.canonical)
    }
}

impl FromStr for SignerPublicKey {
    type Err = SafeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for SignerPublicKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.canonical)
    }
}

impl<'de> Deserialize<'de> for SignerPublicKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// Unix domain socket path for the signer protocol. Never a key path.
    #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct SignerSocketPath {
        path: String,
    }
}

impl SignerSocketPath {
    pub fn parse(input: &str) -> Result<Self, SafeError> {
        if input.is_empty()
            || input.len() > 107
            || !input.starts_with('/')
            || input.contains('\0')
            || input.chars().any(char::is_whitespace)
        {
            return Err(invalid("invalid signer socket path"));
        }
        Ok(Self {
            path: input.to_string(),
        })
    }

    pub fn as_str(&self) -> &str {
        &self.path
    }
}

impl fmt::Debug for SignerSocketPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SignerSocketPath").field(&self.path).finish()
    }
}

impl fmt::Display for SignerSocketPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.path)
    }
}

impl FromStr for SignerSocketPath {
    type Err = SafeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for SignerSocketPath {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.path)
    }
}

impl<'de> Deserialize<'de> for SignerSocketPath {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// Frozen write intent. Every field here is bound into the confirmation
    /// digest; no private key, passphrase or key path can be represented.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawWriteIntent")]
    pub struct WriteIntent {
        operation: WriteOperation,
        network: Network,
        wallet: WalletAddress,
        market: AccountId,
        obligation: AccountId,
        obligation_resolution: ObligationResolution,
        reserve: AccountId,
        liquidity_mint: MintId,
        amount: AmountSpec,
        fee_bound: FeeBound,
        rent_bound: RentBound,
        quote_bounds: QuoteBounds,
        policy_version: PolicyVersion,
        confirmation_nonce: String,
    }
}

#[derive(Deserialize)]
struct RawWriteIntent {
    operation: WriteOperation,
    network: Network,
    wallet: WalletAddress,
    market: AccountId,
    obligation: AccountId,
    obligation_resolution: ObligationResolution,
    reserve: AccountId,
    liquidity_mint: MintId,
    amount: AmountSpec,
    fee_bound: FeeBound,
    rent_bound: RentBound,
    quote_bounds: QuoteBounds,
    policy_version: PolicyVersion,
    confirmation_nonce: String,
}

impl TryFrom<RawWriteIntent> for WriteIntent {
    type Error = SafeError;

    fn try_from(raw: RawWriteIntent) -> Result<Self, Self::Error> {
        Self::new(
            raw.operation,
            raw.network,
            raw.wallet,
            raw.market,
            raw.obligation,
            raw.obligation_resolution,
            raw.reserve,
            raw.liquidity_mint,
            raw.amount,
            raw.fee_bound,
            raw.rent_bound,
            raw.quote_bounds,
            raw.policy_version,
            raw.confirmation_nonce,
        )
    }
}

impl WriteIntent {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        operation: WriteOperation,
        network: Network,
        wallet: WalletAddress,
        market: AccountId,
        obligation: AccountId,
        obligation_resolution: ObligationResolution,
        reserve: AccountId,
        liquidity_mint: MintId,
        amount: AmountSpec,
        fee_bound: FeeBound,
        rent_bound: RentBound,
        quote_bounds: QuoteBounds,
        policy_version: PolicyVersion,
        confirmation_nonce: String,
    ) -> Result<Self, SafeError> {
        if network != Network::MainnetBeta {
            return Err(SafeError::new(
                SafeErrorCode::UnsupportedSource,
                "only mainnet-beta is supported",
            ));
        }
        if confirmation_nonce.is_empty() || confirmation_nonce.len() > 128 {
            return Err(invalid("confirmation nonce is required"));
        }
        if market.as_str().is_empty()
            || obligation.as_str().is_empty()
            || reserve.as_str().is_empty()
            || liquidity_mint.0.is_empty()
        {
            return Err(invalid("write target is incomplete"));
        }
        match &obligation_resolution {
            ObligationResolution::UseExisting { address } if address.as_str().is_empty() => {
                return Err(invalid("existing obligation address is required"));
            }
            ObligationResolution::CreateNew { pda, .. } if pda.as_str().is_empty() => {
                return Err(invalid("new obligation PDA is required"));
            }
            _ => {}
        }
        Ok(Self {
            operation,
            network,
            wallet,
            market,
            obligation,
            obligation_resolution,
            reserve,
            liquidity_mint,
            amount,
            fee_bound,
            rent_bound,
            quote_bounds,
            policy_version,
            confirmation_nonce,
        })
    }

    pub fn operation(&self) -> WriteOperation {
        self.operation
    }

    pub fn network(&self) -> Network {
        self.network
    }

    pub fn wallet(&self) -> &WalletAddress {
        &self.wallet
    }

    pub fn market(&self) -> &AccountId {
        &self.market
    }

    pub fn obligation(&self) -> &AccountId {
        &self.obligation
    }

    pub fn obligation_resolution(&self) -> &ObligationResolution {
        &self.obligation_resolution
    }

    pub fn reserve(&self) -> &AccountId {
        &self.reserve
    }

    pub fn liquidity_mint(&self) -> &MintId {
        &self.liquidity_mint
    }

    pub fn amount(&self) -> AmountSpec {
        self.amount
    }

    pub fn fee_bound(&self) -> FeeBound {
        self.fee_bound
    }

    pub fn rent_bound(&self) -> RentBound {
        self.rent_bound
    }

    pub fn quote_bounds(&self) -> QuoteBounds {
        self.quote_bounds
    }

    pub fn policy_version(&self) -> PolicyVersion {
        self.policy_version
    }

    pub fn confirmation_nonce(&self) -> &str {
        &self.confirmation_nonce
    }
}

data! {
    /// SHA-256 digest of the unsigned message (hex-serialized).
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct MessageDigest {
        bytes: [u8; 32],
    }
}

impl MessageDigest {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self { bytes }
    }

    pub fn parse_hex(input: &str) -> Result<Self, SafeError> {
        let bytes = decode_hex_32(input).ok_or_else(|| invalid("invalid message digest"))?;
        Ok(Self { bytes })
    }

    pub fn bytes(&self) -> [u8; 32] {
        self.bytes
    }

    pub fn to_hex(&self) -> String {
        encode_hex(&self.bytes)
    }
}

impl fmt::Debug for MessageDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("MessageDigest")
            .field(&self.to_hex())
            .finish()
    }
}

impl fmt::Display for MessageDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl FromStr for MessageDigest {
    type Err = SafeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_hex(s)
    }
}

impl Serialize for MessageDigest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for MessageDigest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_hex(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// SHA-256 confirmation digest binding immutable intent fields and bounds
    /// (hex-serialized). Never carries key material.
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct ConfirmationDigest {
        bytes: [u8; 32],
    }
}

impl ConfirmationDigest {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self { bytes }
    }

    pub fn parse_hex(input: &str) -> Result<Self, SafeError> {
        let bytes = decode_hex_32(input).ok_or_else(|| invalid("invalid confirmation digest"))?;
        Ok(Self { bytes })
    }

    pub fn bytes(&self) -> [u8; 32] {
        self.bytes
    }

    pub fn to_hex(&self) -> String {
        encode_hex(&self.bytes)
    }
}

impl fmt::Debug for ConfirmationDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ConfirmationDigest")
            .field(&self.to_hex())
            .finish()
    }
}

impl fmt::Display for ConfirmationDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl FromStr for ConfirmationDigest {
    type Err = SafeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_hex(s)
    }
}

impl Serialize for ConfirmationDigest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for ConfirmationDigest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_hex(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// Complete serialized unsigned message bytes. Never a signed blob or a
    /// key container; bounded by the Solana transaction limit.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawUnsignedMessage")]
    pub struct UnsignedMessage {
        bytes: Vec<u8>,
    }
}

#[derive(Deserialize)]
struct RawUnsignedMessage {
    bytes: Vec<u8>,
}

impl TryFrom<RawUnsignedMessage> for UnsignedMessage {
    type Error = SafeError;

    fn try_from(raw: RawUnsignedMessage) -> Result<Self, Self::Error> {
        Self::new(raw.bytes)
    }
}

impl UnsignedMessage {
    pub fn new(bytes: Vec<u8>) -> Result<Self, SafeError> {
        if bytes.is_empty() || bytes.len() > MAX_UNSIGNED_MESSAGE_BYTES {
            return Err(invalid("unsigned message size is out of range"));
        }
        Ok(Self { bytes })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

data! {
    /// 64-byte Ed25519 signature (serialized as Base58).
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct SignatureBytes {
        bytes: [u8; 64],
    }
}

impl SignatureBytes {
    pub fn from_bytes(bytes: [u8; 64]) -> Self {
        Self { bytes }
    }

    pub fn parse_base58(input: &str) -> Result<Self, SafeError> {
        if input.is_empty() {
            return Err(invalid("invalid signature bytes"));
        }
        let decoded = bs58::decode(input)
            .into_vec()
            .map_err(|_| invalid("invalid signature bytes"))?;
        let bytes: [u8; 64] = decoded
            .try_into()
            .map_err(|_| invalid("invalid signature bytes"))?;
        Ok(Self { bytes })
    }

    pub fn parse_hex(input: &str) -> Result<Self, SafeError> {
        let bytes = decode_hex_64(input).ok_or_else(|| invalid("invalid signature bytes"))?;
        Ok(Self { bytes })
    }

    pub fn bytes(&self) -> [u8; 64] {
        self.bytes
    }

    pub fn to_base58(&self) -> String {
        bs58::encode(self.bytes).into_string()
    }

    pub fn to_hex(&self) -> String {
        encode_hex(&self.bytes)
    }
}

impl fmt::Debug for SignatureBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SignatureBytes")
            .field(&self.to_base58())
            .finish()
    }
}

impl fmt::Display for SignatureBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_base58())
    }
}

impl FromStr for SignatureBytes {
    type Err = SafeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_base58(s)
    }
}

impl Serialize for SignatureBytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_base58())
    }
}

impl<'de> Deserialize<'de> for SignatureBytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_base58(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// Frozen signed transaction bytes together with their signature and
    /// message digest. It is never rebuilt or re-signed after construction.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawSignedTransaction")]
    pub struct SignedTransaction {
        bytes: Vec<u8>,
        signature: SignatureBytes,
        message_digest: MessageDigest,
    }
}

#[derive(Deserialize)]
struct RawSignedTransaction {
    bytes: Vec<u8>,
    signature: SignatureBytes,
    message_digest: MessageDigest,
}

impl TryFrom<RawSignedTransaction> for SignedTransaction {
    type Error = SafeError;

    fn try_from(raw: RawSignedTransaction) -> Result<Self, Self::Error> {
        Self::new(raw.bytes, raw.signature, raw.message_digest)
    }
}

impl SignedTransaction {
    pub fn new(
        bytes: Vec<u8>,
        signature: SignatureBytes,
        message_digest: MessageDigest,
    ) -> Result<Self, SafeError> {
        if bytes.is_empty() || bytes.len() > MAX_TRANSACTION_BYTES {
            return Err(invalid("signed transaction size is out of range"));
        }
        Ok(Self {
            bytes,
            signature,
            message_digest,
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn signature(&self) -> SignatureBytes {
        self.signature
    }

    pub fn message_digest(&self) -> MessageDigest {
        self.message_digest
    }
}

data! {
    /// Stable classification of a transaction simulation result.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SimulationOutcome {
        Passed { units_consumed: Option<u64> },
        Failed { error: WriteErrorCode, units_consumed: Option<u64> },
    }
}

impl SimulationOutcome {
    pub fn passed(units_consumed: Option<u64>) -> Self {
        SimulationOutcome::Passed { units_consumed }
    }

    pub fn failed(error: WriteErrorCode, units_consumed: Option<u64>) -> Self {
        SimulationOutcome::Failed {
            error,
            units_consumed,
        }
    }
}

data! {
    /// One planned instruction in a canonical transaction plan.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum InstructionKind {
        ComputeBudget,
        InitUserMetadata,
        InitObligation,
        CreateAssociatedTokenAccount,
        RefreshReserve,
        RefreshObligation,
        DepositCollateralV2,
        WithdrawCollateralV2,
        RepayV2,
        BorrowV2,
    }
}

impl InstructionKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            InstructionKind::ComputeBudget => "ComputeBudget",
            InstructionKind::InitUserMetadata => "InitUserMetadata",
            InstructionKind::InitObligation => "InitObligation",
            InstructionKind::CreateAssociatedTokenAccount => "CreateAssociatedTokenAccount",
            InstructionKind::RefreshReserve => "RefreshReserve",
            InstructionKind::RefreshObligation => "RefreshObligation",
            InstructionKind::DepositCollateralV2 => "DepositCollateralV2",
            InstructionKind::WithdrawCollateralV2 => "WithdrawCollateralV2",
            InstructionKind::RepayV2 => "RepayV2",
            InstructionKind::BorrowV2 => "BorrowV2",
        }
    }
}

data! {
    /// One account meta in a planned instruction.
    #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(try_from = "RawAccountMetaPlan")]
    pub struct AccountMetaPlan {
        address: AccountId,
        is_signer: bool,
        is_writable: bool,
    }
}

#[derive(Deserialize)]
struct RawAccountMetaPlan {
    address: AccountId,
    is_signer: bool,
    is_writable: bool,
}

impl TryFrom<RawAccountMetaPlan> for AccountMetaPlan {
    type Error = SafeError;

    fn try_from(raw: RawAccountMetaPlan) -> Result<Self, Self::Error> {
        Self::new(raw.address, raw.is_signer, raw.is_writable)
    }
}

impl AccountMetaPlan {
    pub fn new(address: AccountId, is_signer: bool, is_writable: bool) -> Result<Self, SafeError> {
        if address.as_str().is_empty() {
            return Err(invalid("account meta address is required"));
        }
        Ok(Self {
            address,
            is_signer,
            is_writable,
        })
    }

    pub fn address(&self) -> &AccountId {
        &self.address
    }

    pub fn is_signer(&self) -> bool {
        self.is_signer
    }

    pub fn is_writable(&self) -> bool {
        self.is_writable
    }
}

data! {
    /// Canonical planned instruction: program, accounts and exact data bytes.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawInstructionPlan")]
    pub struct InstructionPlan {
        kind: InstructionKind,
        program_id: AccountId,
        accounts: Vec<AccountMetaPlan>,
        data: Vec<u8>,
    }
}

#[derive(Deserialize)]
struct RawInstructionPlan {
    kind: InstructionKind,
    program_id: AccountId,
    accounts: Vec<AccountMetaPlan>,
    data: Vec<u8>,
}

impl TryFrom<RawInstructionPlan> for InstructionPlan {
    type Error = SafeError;

    fn try_from(raw: RawInstructionPlan) -> Result<Self, Self::Error> {
        Self::new(raw.kind, raw.program_id, raw.accounts, raw.data)
    }
}

impl InstructionPlan {
    pub fn new(
        kind: InstructionKind,
        program_id: AccountId,
        accounts: Vec<AccountMetaPlan>,
        data: Vec<u8>,
    ) -> Result<Self, SafeError> {
        if program_id.as_str().is_empty() {
            return Err(invalid("instruction program id is required"));
        }
        Ok(Self {
            kind,
            program_id,
            accounts,
            data,
        })
    }

    pub fn kind(&self) -> InstructionKind {
        self.kind
    }

    pub fn program_id(&self) -> &AccountId {
        &self.program_id
    }

    pub fn accounts(&self) -> &[AccountMetaPlan] {
        &self.accounts
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }
}

data! {
    /// Complete canonical transaction plan; never an opaque base64 blob.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawTransactionPlan")]
    pub struct TransactionPlan {
        instructions: Vec<InstructionPlan>,
        compute_unit_limit: u32,
        lookup_table_addresses: Vec<AccountId>,
        quote: CollateralQuote,
        obligation_resolution: ObligationResolution,
        fee_bound: FeeBound,
        rent_estimates: Vec<RentEstimate>,
        requires_ata_creation: bool,
    }
}

#[derive(Deserialize)]
struct RawTransactionPlan {
    instructions: Vec<InstructionPlan>,
    compute_unit_limit: u32,
    lookup_table_addresses: Vec<AccountId>,
    quote: CollateralQuote,
    obligation_resolution: ObligationResolution,
    fee_bound: FeeBound,
    rent_estimates: Vec<RentEstimate>,
    requires_ata_creation: bool,
}

impl TryFrom<RawTransactionPlan> for TransactionPlan {
    type Error = SafeError;

    fn try_from(raw: RawTransactionPlan) -> Result<Self, Self::Error> {
        Self::new(
            raw.instructions,
            raw.compute_unit_limit,
            raw.lookup_table_addresses,
            raw.quote,
            raw.obligation_resolution,
            raw.fee_bound,
            raw.rent_estimates,
            raw.requires_ata_creation,
        )
    }
}

impl TransactionPlan {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        instructions: Vec<InstructionPlan>,
        compute_unit_limit: u32,
        lookup_table_addresses: Vec<AccountId>,
        quote: CollateralQuote,
        obligation_resolution: ObligationResolution,
        fee_bound: FeeBound,
        rent_estimates: Vec<RentEstimate>,
        requires_ata_creation: bool,
    ) -> Result<Self, SafeError> {
        if instructions.is_empty() || compute_unit_limit == 0 {
            return Err(invalid("transaction plan is incomplete"));
        }
        Ok(Self {
            instructions,
            compute_unit_limit,
            lookup_table_addresses,
            quote,
            obligation_resolution,
            fee_bound,
            rent_estimates,
            requires_ata_creation,
        })
    }

    pub fn instructions(&self) -> &[InstructionPlan] {
        &self.instructions
    }

    pub fn compute_unit_limit(&self) -> u32 {
        self.compute_unit_limit
    }

    pub fn lookup_table_addresses(&self) -> &[AccountId] {
        &self.lookup_table_addresses
    }

    pub fn quote(&self) -> &CollateralQuote {
        &self.quote
    }

    pub fn obligation_resolution(&self) -> &ObligationResolution {
        &self.obligation_resolution
    }

    pub fn fee_bound(&self) -> FeeBound {
        self.fee_bound
    }

    pub fn rent_estimates(&self) -> &[RentEstimate] {
        &self.rent_estimates
    }

    pub fn requires_ata_creation(&self) -> bool {
        self.requires_ata_creation
    }
}

data! {
    /// Stable write error codes. No variant carries raw input or secrets.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum WriteErrorCode {
        UnsupportedOperation,
        UnsupportedNetwork,
        InvalidAmount,
        AmountOutOfBounds,
        InsufficientAmount,
        ObligationNotFound,
        ObligationOwnerMismatch,
        ObligationMarketMismatch,
        ReserveNotFound,
        ReserveMarketMismatch,
        ObligationInitUnsupported,
        ObligationInitUnsupportedForWithdraw,
        MultipleObligationsInMarket,
        ObligationDiscoveryIncomplete,
        ObligationPdaOccupied,
        UserMetadataInvalid,
        RentEstimateUnavailable,
        InsufficientRentBalance,
        ObligationStale,
        ReserveStale,
        ReserveObsolete,
        ReserveVersionMismatch,
        ReserveEmergencyMode,
        SourceTokenAccountMissing,
        DestinationTokenAccountUnavailable,
        DepositLimitExceeded,
        DepositDisabledOutsideElevationGroup,
        SameElevationGroupMismatch,
        MaxReservesAsCollateral,
        WorseLtvBlocked,
        NetValueRemainingTooSmall,
        LiabilitiesBiggerThanAssets,
        WorseLtvThanUnhealthyLtv,
        ObligationCollateralEmpty,
        ObligationInObsoleteReserve,
        InconsistentElevationGroup,
        WithdrawWouldViolateHealth,
        InsufficientLiquidity,
        WithdrawQueueRequired,
        WithdrawalCapReached,
        CollateralStakedInFarm,
        SimulationFailed,
        TransactionTooLarge,
        BlockhashExpired,
        ExpiredBeforeBroadcast,
        BoundsExceeded,
        SignerUnavailable,
        SignerIdentityMismatch,
        SignerDenied,
        SignerLocked,
        SignerProviderUnsupported,
        HardwareSignerUnavailable,
        UnlockFailed,
        TooManyUnlockAttempts,
        WrongPassphrase,
        KeyUnreadable,
        KeyPermissionRejected,
        OpenSslUnavailable,
        OpenSslUnsupported,
        ConfirmationRequired,
        ConfirmationDigestMismatch,
        ConfirmationExpired,
        SubmitRejected,
        SubmitUnknown,
        NotConfirmed,
        ObligationClosed,
        ContractViolation,
    }
}

impl WriteErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            WriteErrorCode::UnsupportedOperation => "UnsupportedOperation",
            WriteErrorCode::UnsupportedNetwork => "UnsupportedNetwork",
            WriteErrorCode::InvalidAmount => "InvalidAmount",
            WriteErrorCode::AmountOutOfBounds => "AmountOutOfBounds",
            WriteErrorCode::InsufficientAmount => "InsufficientAmount",
            WriteErrorCode::ObligationNotFound => "ObligationNotFound",
            WriteErrorCode::ObligationOwnerMismatch => "ObligationOwnerMismatch",
            WriteErrorCode::ObligationMarketMismatch => "ObligationMarketMismatch",
            WriteErrorCode::ReserveNotFound => "ReserveNotFound",
            WriteErrorCode::ReserveMarketMismatch => "ReserveMarketMismatch",
            WriteErrorCode::ObligationInitUnsupported => "ObligationInitUnsupported",
            WriteErrorCode::ObligationInitUnsupportedForWithdraw => {
                "ObligationInitUnsupportedForWithdraw"
            }
            WriteErrorCode::MultipleObligationsInMarket => "MultipleObligationsInMarket",
            WriteErrorCode::ObligationDiscoveryIncomplete => "ObligationDiscoveryIncomplete",
            WriteErrorCode::ObligationPdaOccupied => "ObligationPdaOccupied",
            WriteErrorCode::UserMetadataInvalid => "UserMetadataInvalid",
            WriteErrorCode::RentEstimateUnavailable => "RentEstimateUnavailable",
            WriteErrorCode::InsufficientRentBalance => "InsufficientRentBalance",
            WriteErrorCode::ObligationStale => "ObligationStale",
            WriteErrorCode::ReserveStale => "ReserveStale",
            WriteErrorCode::ReserveObsolete => "ReserveObsolete",
            WriteErrorCode::ReserveVersionMismatch => "ReserveVersionMismatch",
            WriteErrorCode::ReserveEmergencyMode => "ReserveEmergencyMode",
            WriteErrorCode::SourceTokenAccountMissing => "SourceTokenAccountMissing",
            WriteErrorCode::DestinationTokenAccountUnavailable => {
                "DestinationTokenAccountUnavailable"
            }
            WriteErrorCode::DepositLimitExceeded => "DepositLimitExceeded",
            WriteErrorCode::DepositDisabledOutsideElevationGroup => {
                "DepositDisabledOutsideElevationGroup"
            }
            WriteErrorCode::SameElevationGroupMismatch => "SameElevationGroupMismatch",
            WriteErrorCode::MaxReservesAsCollateral => "MaxReservesAsCollateral",
            WriteErrorCode::WorseLtvBlocked => "WorseLtvBlocked",
            WriteErrorCode::NetValueRemainingTooSmall => "NetValueRemainingTooSmall",
            WriteErrorCode::LiabilitiesBiggerThanAssets => "LiabilitiesBiggerThanAssets",
            WriteErrorCode::WorseLtvThanUnhealthyLtv => "WorseLtvThanUnhealthyLtv",
            WriteErrorCode::ObligationCollateralEmpty => "ObligationCollateralEmpty",
            WriteErrorCode::ObligationInObsoleteReserve => "ObligationInObsoleteReserve",
            WriteErrorCode::InconsistentElevationGroup => "InconsistentElevationGroup",
            WriteErrorCode::WithdrawWouldViolateHealth => "WithdrawWouldViolateHealth",
            WriteErrorCode::InsufficientLiquidity => "InsufficientLiquidity",
            WriteErrorCode::WithdrawQueueRequired => "WithdrawQueueRequired",
            WriteErrorCode::WithdrawalCapReached => "WithdrawalCapReached",
            WriteErrorCode::CollateralStakedInFarm => "CollateralStakedInFarm",
            WriteErrorCode::SimulationFailed => "SimulationFailed",
            WriteErrorCode::TransactionTooLarge => "TransactionTooLarge",
            WriteErrorCode::BlockhashExpired => "BlockhashExpired",
            WriteErrorCode::ExpiredBeforeBroadcast => "ExpiredBeforeBroadcast",
            WriteErrorCode::BoundsExceeded => "BoundsExceeded",
            WriteErrorCode::SignerUnavailable => "SignerUnavailable",
            WriteErrorCode::SignerIdentityMismatch => "SignerIdentityMismatch",
            WriteErrorCode::SignerDenied => "SignerDenied",
            WriteErrorCode::SignerLocked => "SignerLocked",
            WriteErrorCode::SignerProviderUnsupported => "SignerProviderUnsupported",
            WriteErrorCode::HardwareSignerUnavailable => "HardwareSignerUnavailable",
            WriteErrorCode::UnlockFailed => "UnlockFailed",
            WriteErrorCode::TooManyUnlockAttempts => "TooManyUnlockAttempts",
            WriteErrorCode::WrongPassphrase => "WrongPassphrase",
            WriteErrorCode::KeyUnreadable => "KeyUnreadable",
            WriteErrorCode::KeyPermissionRejected => "KeyPermissionRejected",
            WriteErrorCode::OpenSslUnavailable => "OpenSslUnavailable",
            WriteErrorCode::OpenSslUnsupported => "OpenSslUnsupported",
            WriteErrorCode::ConfirmationRequired => "ConfirmationRequired",
            WriteErrorCode::ConfirmationDigestMismatch => "ConfirmationDigestMismatch",
            WriteErrorCode::ConfirmationExpired => "ConfirmationExpired",
            WriteErrorCode::SubmitRejected => "SubmitRejected",
            WriteErrorCode::SubmitUnknown => "SubmitUnknown",
            WriteErrorCode::NotConfirmed => "NotConfirmed",
            WriteErrorCode::ObligationClosed => "ObligationClosed",
            WriteErrorCode::ContractViolation => "ContractViolation",
        }
    }
}

impl WriteErrorCode {
    /// Parse the canonical fixed error code name produced by [`Self::as_str`].
    pub fn from_code_str(name: &str) -> Option<Self> {
        let code = match name {
            "UnsupportedOperation" => WriteErrorCode::UnsupportedOperation,
            "UnsupportedNetwork" => WriteErrorCode::UnsupportedNetwork,
            "InvalidAmount" => WriteErrorCode::InvalidAmount,
            "AmountOutOfBounds" => WriteErrorCode::AmountOutOfBounds,
            "InsufficientAmount" => WriteErrorCode::InsufficientAmount,
            "ObligationNotFound" => WriteErrorCode::ObligationNotFound,
            "ObligationOwnerMismatch" => WriteErrorCode::ObligationOwnerMismatch,
            "ObligationMarketMismatch" => WriteErrorCode::ObligationMarketMismatch,
            "ReserveNotFound" => WriteErrorCode::ReserveNotFound,
            "ReserveMarketMismatch" => WriteErrorCode::ReserveMarketMismatch,
            "ObligationInitUnsupported" => WriteErrorCode::ObligationInitUnsupported,
            "ObligationInitUnsupportedForWithdraw" => {
                WriteErrorCode::ObligationInitUnsupportedForWithdraw
            }
            "MultipleObligationsInMarket" => WriteErrorCode::MultipleObligationsInMarket,
            "ObligationDiscoveryIncomplete" => WriteErrorCode::ObligationDiscoveryIncomplete,
            "ObligationPdaOccupied" => WriteErrorCode::ObligationPdaOccupied,
            "UserMetadataInvalid" => WriteErrorCode::UserMetadataInvalid,
            "RentEstimateUnavailable" => WriteErrorCode::RentEstimateUnavailable,
            "InsufficientRentBalance" => WriteErrorCode::InsufficientRentBalance,
            "ObligationStale" => WriteErrorCode::ObligationStale,
            "ReserveStale" => WriteErrorCode::ReserveStale,
            "ReserveObsolete" => WriteErrorCode::ReserveObsolete,
            "ReserveVersionMismatch" => WriteErrorCode::ReserveVersionMismatch,
            "ReserveEmergencyMode" => WriteErrorCode::ReserveEmergencyMode,
            "SourceTokenAccountMissing" => WriteErrorCode::SourceTokenAccountMissing,
            "DestinationTokenAccountUnavailable" => {
                WriteErrorCode::DestinationTokenAccountUnavailable
            }
            "DepositLimitExceeded" => WriteErrorCode::DepositLimitExceeded,
            "DepositDisabledOutsideElevationGroup" => {
                WriteErrorCode::DepositDisabledOutsideElevationGroup
            }
            "SameElevationGroupMismatch" => WriteErrorCode::SameElevationGroupMismatch,
            "MaxReservesAsCollateral" => WriteErrorCode::MaxReservesAsCollateral,
            "WorseLtvBlocked" => WriteErrorCode::WorseLtvBlocked,
            "NetValueRemainingTooSmall" => WriteErrorCode::NetValueRemainingTooSmall,
            "LiabilitiesBiggerThanAssets" => WriteErrorCode::LiabilitiesBiggerThanAssets,
            "WorseLtvThanUnhealthyLtv" => WriteErrorCode::WorseLtvThanUnhealthyLtv,
            "ObligationCollateralEmpty" => WriteErrorCode::ObligationCollateralEmpty,
            "ObligationInObsoleteReserve" => WriteErrorCode::ObligationInObsoleteReserve,
            "InconsistentElevationGroup" => WriteErrorCode::InconsistentElevationGroup,
            "WithdrawWouldViolateHealth" => WriteErrorCode::WithdrawWouldViolateHealth,
            "InsufficientLiquidity" => WriteErrorCode::InsufficientLiquidity,
            "WithdrawQueueRequired" => WriteErrorCode::WithdrawQueueRequired,
            "WithdrawalCapReached" => WriteErrorCode::WithdrawalCapReached,
            "CollateralStakedInFarm" => WriteErrorCode::CollateralStakedInFarm,
            "SimulationFailed" => WriteErrorCode::SimulationFailed,
            "TransactionTooLarge" => WriteErrorCode::TransactionTooLarge,
            "BlockhashExpired" => WriteErrorCode::BlockhashExpired,
            "ExpiredBeforeBroadcast" => WriteErrorCode::ExpiredBeforeBroadcast,
            "BoundsExceeded" => WriteErrorCode::BoundsExceeded,
            "SignerUnavailable" => WriteErrorCode::SignerUnavailable,
            "SignerIdentityMismatch" => WriteErrorCode::SignerIdentityMismatch,
            "SignerDenied" => WriteErrorCode::SignerDenied,
            "SignerLocked" => WriteErrorCode::SignerLocked,
            "SignerProviderUnsupported" => WriteErrorCode::SignerProviderUnsupported,
            "HardwareSignerUnavailable" => WriteErrorCode::HardwareSignerUnavailable,
            "UnlockFailed" => WriteErrorCode::UnlockFailed,
            "TooManyUnlockAttempts" => WriteErrorCode::TooManyUnlockAttempts,
            "WrongPassphrase" => WriteErrorCode::WrongPassphrase,
            "KeyUnreadable" => WriteErrorCode::KeyUnreadable,
            "KeyPermissionRejected" => WriteErrorCode::KeyPermissionRejected,
            "OpenSslUnavailable" => WriteErrorCode::OpenSslUnavailable,
            "OpenSslUnsupported" => WriteErrorCode::OpenSslUnsupported,
            "ConfirmationRequired" => WriteErrorCode::ConfirmationRequired,
            "ConfirmationDigestMismatch" => WriteErrorCode::ConfirmationDigestMismatch,
            "ConfirmationExpired" => WriteErrorCode::ConfirmationExpired,
            "SubmitRejected" => WriteErrorCode::SubmitRejected,
            "SubmitUnknown" => WriteErrorCode::SubmitUnknown,
            "NotConfirmed" => WriteErrorCode::NotConfirmed,
            "ObligationClosed" => WriteErrorCode::ObligationClosed,
            "ContractViolation" => WriteErrorCode::ContractViolation,
            _ => return None,
        };
        Some(code)
    }
}

impl fmt::Display for WriteErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

data! {
    /// One report issue with a fixed error code and safe next action.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct WriteIssue {
        code: WriteErrorCode,
        message: String,
        next_action: String,
    }
}

impl WriteIssue {
    pub fn new(
        code: WriteErrorCode,
        message: impl Into<String>,
        next_action: impl Into<String>,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            next_action: next_action.into(),
        }
    }

    pub fn code(&self) -> WriteErrorCode {
        self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn next_action(&self) -> &str {
        &self.next_action
    }
}

data! {
    /// Report-level obligation action: existing or created by this attempt.
    #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case", try_from = "RawWriteObligationAction")]
    pub enum WriteObligationAction {
        Existing {
            address: AccountId,
        },
        Created {
            pda: AccountId,
            tag: u8,
            id: u8,
            created_user_metadata: bool,
            rent_lamports: u64,
        },
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum RawWriteObligationAction {
    Existing {
        address: AccountId,
    },
    Created {
        pda: AccountId,
        tag: u8,
        id: u8,
        created_user_metadata: bool,
        rent_lamports: u64,
    },
}

impl TryFrom<RawWriteObligationAction> for WriteObligationAction {
    type Error = SafeError;

    fn try_from(raw: RawWriteObligationAction) -> Result<Self, Self::Error> {
        match raw {
            RawWriteObligationAction::Existing { address } => Self::existing(address),
            RawWriteObligationAction::Created {
                pda,
                tag,
                id,
                created_user_metadata,
                rent_lamports,
            } => Self::created(pda, tag, id, created_user_metadata, rent_lamports),
        }
    }
}

impl WriteObligationAction {
    pub fn existing(address: AccountId) -> Result<Self, SafeError> {
        if address.as_str().is_empty() {
            return Err(invalid("existing obligation address is required"));
        }
        Ok(WriteObligationAction::Existing { address })
    }

    pub fn created(
        pda: AccountId,
        tag: u8,
        id: u8,
        created_user_metadata: bool,
        rent_lamports: u64,
    ) -> Result<Self, SafeError> {
        if pda.as_str().is_empty() {
            return Err(invalid("created obligation PDA is required"));
        }
        if tag != 0 || id != 0 {
            return Err(invalid(
                "only the Vanilla tag 0 id 0 obligation is supported",
            ));
        }
        Ok(WriteObligationAction::Created {
            pda,
            tag,
            id,
            created_user_metadata,
            rent_lamports,
        })
    }
}

data! {
    /// Stable write report status enum.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum WriteStatus {
        Preview,
        Submitted,
        SubmittedUnknown,
        Confirmed,
        Failed,
        FailedBeforeSignature,
        FailedBeforeBroadcast,
        NotConfirmed,
        Unknown,
        Refused,
        NeedsPreview,
        SimulationFailed,
        Cancelled,
    }
}

data! {
    /// Complete write report; the single source for text and JSON projections.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawWriteReport")]
    pub struct WriteReport {
        schema_version: FormatVersion,
        command: WriteCommand,
        operation: WriteOperation,
        network: Network,
        wallet: WalletAddress,
        signer_public_key: Option<SignerPublicKey>,
        market: AccountId,
        obligation: Option<AccountId>,
        reserve: AccountId,
        liquidity_mint: MintId,
        liquidity_decimals: u8,
        collateral_decimals: u8,
        amount: AmountSpec,
        quote: Option<CollateralQuote>,
        obligation_action: WriteObligationAction,
        created_obligation: Option<AccountId>,
        created_user_metadata: bool,
        rent: Vec<RentEstimate>,
        total_rent_lamports: u64,
        fee_lamports: Option<u64>,
        preview_digest: Option<ConfirmationDigest>,
        attempt: u32,
        status: WriteStatus,
        signature: Option<SignatureBytes>,
        slot: Option<Slot>,
        confirmed_at: Option<Timestamp>,
        expires_at: Option<Timestamp>,
        warnings: Vec<String>,
        issues: Vec<WriteIssue>,
        next_action: Option<String>,
        error_code: Option<WriteErrorCode>,
    }
}

#[derive(Deserialize)]
struct RawWriteReport {
    schema_version: FormatVersion,
    command: WriteCommand,
    operation: WriteOperation,
    network: Network,
    wallet: WalletAddress,
    signer_public_key: Option<SignerPublicKey>,
    market: AccountId,
    obligation: Option<AccountId>,
    reserve: AccountId,
    liquidity_mint: MintId,
    liquidity_decimals: u8,
    collateral_decimals: u8,
    amount: AmountSpec,
    quote: Option<CollateralQuote>,
    obligation_action: WriteObligationAction,
    created_obligation: Option<AccountId>,
    created_user_metadata: bool,
    rent: Vec<RentEstimate>,
    total_rent_lamports: u64,
    fee_lamports: Option<u64>,
    preview_digest: Option<ConfirmationDigest>,
    attempt: u32,
    status: WriteStatus,
    signature: Option<SignatureBytes>,
    slot: Option<Slot>,
    confirmed_at: Option<Timestamp>,
    expires_at: Option<Timestamp>,
    warnings: Vec<String>,
    issues: Vec<WriteIssue>,
    next_action: Option<String>,
    error_code: Option<WriteErrorCode>,
}

impl TryFrom<RawWriteReport> for WriteReport {
    type Error = SafeError;

    fn try_from(raw: RawWriteReport) -> Result<Self, Self::Error> {
        if raw.schema_version != FormatVersion::new(WRITE_OUTPUT_SCHEMA_VERSION) {
            return Err(invalid("unsupported write report version"));
        }
        Ok(Self::new(
            raw.command,
            raw.operation,
            raw.network,
            raw.wallet,
            raw.signer_public_key,
            raw.market,
            raw.obligation,
            raw.reserve,
            raw.liquidity_mint,
            raw.liquidity_decimals,
            raw.collateral_decimals,
            raw.amount,
            raw.quote,
            raw.obligation_action,
            raw.created_obligation,
            raw.created_user_metadata,
            raw.rent,
            raw.total_rent_lamports,
            raw.fee_lamports,
            raw.preview_digest,
            raw.attempt,
            raw.status,
            raw.signature,
            raw.slot,
            raw.confirmed_at,
            raw.expires_at,
            raw.warnings,
            raw.issues,
            raw.next_action,
            raw.error_code,
        ))
    }
}

impl WriteReport {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        command: WriteCommand,
        operation: WriteOperation,
        network: Network,
        wallet: WalletAddress,
        signer_public_key: Option<SignerPublicKey>,
        market: AccountId,
        obligation: Option<AccountId>,
        reserve: AccountId,
        liquidity_mint: MintId,
        liquidity_decimals: u8,
        collateral_decimals: u8,
        amount: AmountSpec,
        quote: Option<CollateralQuote>,
        obligation_action: WriteObligationAction,
        created_obligation: Option<AccountId>,
        created_user_metadata: bool,
        rent: Vec<RentEstimate>,
        total_rent_lamports: u64,
        fee_lamports: Option<u64>,
        preview_digest: Option<ConfirmationDigest>,
        attempt: u32,
        status: WriteStatus,
        signature: Option<SignatureBytes>,
        slot: Option<Slot>,
        confirmed_at: Option<Timestamp>,
        expires_at: Option<Timestamp>,
        warnings: Vec<String>,
        issues: Vec<WriteIssue>,
        next_action: Option<String>,
        error_code: Option<WriteErrorCode>,
    ) -> Self {
        Self {
            schema_version: FormatVersion::new(WRITE_OUTPUT_SCHEMA_VERSION),
            command,
            operation,
            network,
            wallet,
            signer_public_key,
            market,
            obligation,
            reserve,
            liquidity_mint,
            liquidity_decimals,
            collateral_decimals,
            amount,
            quote,
            obligation_action,
            created_obligation,
            created_user_metadata,
            rent,
            total_rent_lamports,
            fee_lamports,
            preview_digest,
            attempt,
            status,
            signature,
            slot,
            confirmed_at,
            expires_at,
            warnings,
            issues,
            next_action,
            error_code,
        }
    }

    pub fn schema_version(&self) -> &FormatVersion {
        &self.schema_version
    }

    pub fn command(&self) -> WriteCommand {
        self.command
    }

    pub fn operation(&self) -> WriteOperation {
        self.operation
    }

    pub fn network(&self) -> Network {
        self.network
    }

    pub fn wallet(&self) -> &WalletAddress {
        &self.wallet
    }

    pub fn signer_public_key(&self) -> Option<&SignerPublicKey> {
        self.signer_public_key.as_ref()
    }

    pub fn market(&self) -> &AccountId {
        &self.market
    }

    pub fn obligation(&self) -> Option<&AccountId> {
        self.obligation.as_ref()
    }

    pub fn reserve(&self) -> &AccountId {
        &self.reserve
    }

    pub fn liquidity_mint(&self) -> &MintId {
        &self.liquidity_mint
    }

    pub fn liquidity_decimals(&self) -> u8 {
        self.liquidity_decimals
    }

    pub fn collateral_decimals(&self) -> u8 {
        self.collateral_decimals
    }

    pub fn amount(&self) -> AmountSpec {
        self.amount
    }

    pub fn quote(&self) -> Option<&CollateralQuote> {
        self.quote.as_ref()
    }

    pub fn obligation_action(&self) -> &WriteObligationAction {
        &self.obligation_action
    }

    pub fn created_obligation(&self) -> Option<&AccountId> {
        self.created_obligation.as_ref()
    }

    pub fn created_user_metadata(&self) -> bool {
        self.created_user_metadata
    }

    pub fn rent(&self) -> &[RentEstimate] {
        &self.rent
    }

    pub fn total_rent_lamports(&self) -> u64 {
        self.total_rent_lamports
    }

    pub fn fee_lamports(&self) -> Option<u64> {
        self.fee_lamports
    }

    pub fn preview_digest(&self) -> Option<&ConfirmationDigest> {
        self.preview_digest.as_ref()
    }

    pub fn attempt(&self) -> u32 {
        self.attempt
    }

    pub fn status(&self) -> WriteStatus {
        self.status
    }

    pub fn signature(&self) -> Option<SignatureBytes> {
        self.signature
    }

    pub fn slot(&self) -> Option<Slot> {
        self.slot
    }

    pub fn confirmed_at(&self) -> Option<Timestamp> {
        self.confirmed_at
    }

    pub fn expires_at(&self) -> Option<Timestamp> {
        self.expires_at
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn issues(&self) -> &[WriteIssue] {
        &self.issues
    }

    pub fn next_action(&self) -> Option<&str> {
        self.next_action.as_deref()
    }

    pub fn error_code(&self) -> Option<WriteErrorCode> {
        self.error_code
    }
}

data! {
    /// Preview shown before explicit confirmation. All fields come from the
    /// frozen intent, quote, rent estimates and signer identity.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawPreview")]
    pub struct Preview {
        intent: WriteIntent,
        quote: CollateralQuote,
        obligation_resolution: ObligationResolution,
        rent: Vec<RentEstimate>,
        total_rent_lamports: u64,
        wallet_sol_balance: Option<u64>,
        instruction_summary: Vec<InstructionKind>,
        warnings: Vec<String>,
        confirmation_digest: ConfirmationDigest,
        signer_public_key: SignerPublicKey,
        snapshot_slot: Option<Slot>,
    }
}

#[derive(Deserialize)]
struct RawPreview {
    intent: WriteIntent,
    quote: CollateralQuote,
    obligation_resolution: ObligationResolution,
    rent: Vec<RentEstimate>,
    total_rent_lamports: u64,
    wallet_sol_balance: Option<u64>,
    instruction_summary: Vec<InstructionKind>,
    warnings: Vec<String>,
    confirmation_digest: ConfirmationDigest,
    signer_public_key: SignerPublicKey,
    snapshot_slot: Option<Slot>,
}

impl TryFrom<RawPreview> for Preview {
    type Error = SafeError;

    fn try_from(raw: RawPreview) -> Result<Self, Self::Error> {
        let obligation_resolution = raw.intent.obligation_resolution().clone();
        if raw.obligation_resolution != obligation_resolution {
            return Err(invalid(
                "preview obligation resolution disagrees with the intent",
            ));
        }
        let total_rent_lamports = rent_total(&raw.rent)?;
        if raw.total_rent_lamports != total_rent_lamports {
            return Err(invalid("preview rent total disagrees with the rent list"));
        }
        Self::new(
            raw.intent,
            raw.quote,
            raw.rent,
            raw.wallet_sol_balance,
            raw.instruction_summary,
            raw.warnings,
            raw.confirmation_digest,
            raw.signer_public_key,
            raw.snapshot_slot,
        )
    }
}

fn rent_total(rent: &[RentEstimate]) -> Result<u64, SafeError> {
    rent.iter().try_fold(0u64, |total, estimate| {
        total
            .checked_add(estimate.lamports())
            .ok_or_else(|| invalid("preview rent total overflows"))
    })
}

impl Preview {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        intent: WriteIntent,
        quote: CollateralQuote,
        rent: Vec<RentEstimate>,
        wallet_sol_balance: Option<u64>,
        instruction_summary: Vec<InstructionKind>,
        warnings: Vec<String>,
        confirmation_digest: ConfirmationDigest,
        signer_public_key: SignerPublicKey,
        snapshot_slot: Option<Slot>,
    ) -> Result<Self, SafeError> {
        if intent.confirmation_nonce().is_empty() {
            return Err(invalid("preview is incomplete"));
        }
        let obligation_resolution = intent.obligation_resolution().clone();
        let total_rent_lamports = rent_total(&rent)?;
        Ok(Self {
            intent,
            quote,
            obligation_resolution,
            rent,
            total_rent_lamports,
            wallet_sol_balance,
            instruction_summary,
            warnings,
            confirmation_digest,
            signer_public_key,
            snapshot_slot,
        })
    }

    pub fn intent(&self) -> &WriteIntent {
        &self.intent
    }

    pub fn quote(&self) -> &CollateralQuote {
        &self.quote
    }

    pub fn obligation_resolution(&self) -> &ObligationResolution {
        &self.obligation_resolution
    }

    pub fn rent(&self) -> &[RentEstimate] {
        &self.rent
    }

    pub fn total_rent_lamports(&self) -> u64 {
        self.total_rent_lamports
    }

    pub fn wallet_sol_balance(&self) -> Option<u64> {
        self.wallet_sol_balance
    }

    pub fn instruction_summary(&self) -> &[InstructionKind] {
        &self.instruction_summary
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn confirmation_digest(&self) -> &ConfirmationDigest {
        &self.confirmation_digest
    }

    pub fn signer_public_key(&self) -> &SignerPublicKey {
        &self.signer_public_key
    }

    pub fn snapshot_slot(&self) -> Option<Slot> {
        self.snapshot_slot
    }
}

fn encode_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(DIGITS[(byte >> 4) as usize] as char);
        output.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    output
}

fn decode_hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn decode_hex_32(input: &str) -> Option<[u8; 32]> {
    let raw = input.as_bytes();
    if raw.len() != 64 {
        return None;
    }
    let mut output = [0u8; 32];
    let mut index = 0;
    while index < 32 {
        let high = decode_hex_digit(raw[index * 2])?;
        let low = decode_hex_digit(raw[index * 2 + 1])?;
        output[index] = (high << 4) | low;
        index += 1;
    }
    Some(output)
}

fn decode_hex_64(input: &str) -> Option<[u8; 64]> {
    let raw = input.as_bytes();
    if raw.len() != 128 {
        return None;
    }
    let mut output = [0u8; 64];
    let mut index = 0;
    while index < 64 {
        let high = decode_hex_digit(raw[index * 2])?;
        let low = decode_hex_digit(raw[index * 2 + 1])?;
        output[index] = (high << 4) | low;
        index += 1;
    }
    Some(output)
}
