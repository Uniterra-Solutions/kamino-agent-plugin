//! Frozen cross-boundary shapes for the v2 KLend position-management flow.
//!
//! Every shape carries private fields and narrows construction through a
//! checked constructor. Deserialization goes through the same constructors,
//! so zero or `u64::MAX` amounts, wrong units, inverted bounds, incomplete
//! snapshots and illegal report states cannot re-enter from JSON. Judgement,
//! hashing, rounding, I/O and state transitions live in the component layer;
//! this module contains only frozen shape and invariants.
//!
//! ```compile_fail
//! use uniclaviger_data::position::LiquidityN;
//! let _ = LiquidityN(1);
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::position::PositionPlanUsage;
//! let _ = PositionPlanUsage::SimulationOnly.is_execution_eligible();
//! ```

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uniclaviger_kernel::data;

use crate::oracle::*;
use crate::shapes::*;
use crate::write::*;

/// v2 report schema version. Existing write reports keep `tx-output/v1`.
pub const POSITION_OUTPUT_SCHEMA_VERSION: &str = "tx-output/v2";

/// v2 request shape version.
pub const POSITION_REQUEST_VERSION: &str = "position-request/v2";

/// v2 snapshot shape version.
pub const POSITION_SNAPSHOT_VERSION: &str = "position-snapshot/v2";

/// v2 plan shape version.
pub const POSITION_PLAN_VERSION: &str = "position-plan/v2";

/// v2 locally persisted preview record version.
pub const POSITION_PREVIEW_SCHEMA_VERSION: &str = "position-preview/v2";

/// v2 confirmation digest domain tag.
pub const POSITION_CONFIRMATION_DOMAIN: &str = "kamino-write-confirmation/v2";

/// V2 policy version bound into every confirmation digest.
pub const POSITION_POLICY_VERSION: u16 = 2;

/// Largest explicit base-unit amount accepted: `u64::MAX - 1`.
pub const MAX_POSITION_AMOUNT: u64 = 18_446_744_073_709_551_614;

/// Maximum network fee bound in lamports.
pub const MAX_NETWORK_FEE_LAMPORTS: u64 = 5_000;

/// Maximum total rent bound in lamports.
pub const MAX_RENT_LAMPORTS: u64 = 10_000_000;

/// Fixed preview lifetime in milliseconds (300 seconds).
pub const PREVIEW_TTL_MILLIS: i64 = 300_000;

/// Maximum canonical preview payload bytes persisted locally.
pub const MAX_PREVIEW_PAYLOAD_BYTES: usize = 64 * 1_024;

/// Maximum account data bytes represented in a snapshot or simulation diff.
pub const MAX_ACCOUNT_DATA_BYTES: usize = 10 * 1_024 * 1_024;

data! {
    /// Maximum effect allowed for one planning round. A proven absence of any
    /// external Scope dependency is required before execution is permitted;
    /// scope-derived facts are always strictly `SimulationOnly`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum PositionPlanUsage {
        SimulationOnly,
        ExecuteAllowed,
    }
}

fn invalid(message: &'static str) -> SafeError {
    SafeError::new(SafeErrorCode::InvalidInput, message)
}

/// Distinguishes a present JSON `null` from a missing required field.
#[derive(Deserialize)]
#[serde(untagged)]
enum NullableField<T> {
    Null,
    Value(T),
}

impl<T> NullableField<T> {
    fn into_option(self) -> Option<T> {
        match self {
            NullableField::Null => None,
            NullableField::Value(value) => Some(value),
        }
    }
}

fn require_canonical_address(address: &AccountId) -> Result<(), SafeError> {
    if WalletAddress::parse(address.as_str()).is_err() {
        return Err(invalid("invalid account address"));
    }
    Ok(())
}

fn require_canonical_mint(mint: &MintId) -> Result<(), SafeError> {
    if WalletAddress::parse(&mint.0).is_err() {
        return Err(invalid("invalid mint address"));
    }
    Ok(())
}

fn require_non_negative_decimal(value: &ExactDecimal) -> Result<(), SafeError> {
    if value.as_str().starts_with('-') {
        return Err(invalid("decimal value must not be negative"));
    }
    Ok(())
}

fn parse_decimal_u64(text: &str) -> Result<u64, SafeError> {
    if text.is_empty()
        || !text.bytes().all(|byte| byte.is_ascii_digit())
        || (text.len() > 1 && text.starts_with('0'))
    {
        return Err(invalid("amount must be a canonical unsigned decimal"));
    }
    text.parse::<u64>()
        .map_err(|_| invalid("amount is out of range"))
}

fn validate_explicit_amount(value: u64) -> Result<(), SafeError> {
    if value == 0 || value > MAX_POSITION_AMOUNT {
        return Err(invalid("amount must be between 1 and u64::MAX - 1"));
    }
    Ok(())
}

macro_rules! position_amount_newtype {
    ($name:ident) => {
        data! {
            /// Validated explicit base-unit quantity in the range `1..=u64::MAX-1`.
            #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
            pub struct $name(u64);
        }

        impl $name {
            pub fn new(value: u64) -> Result<Self, SafeError> {
                validate_explicit_amount(value)?;
                Ok(Self(value))
            }

            pub fn parse_decimal(text: &str) -> Result<Self, SafeError> {
                Self::new(parse_decimal_u64(text)?)
            }

            pub const fn get(self) -> u64 {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0)
            }
        }

        impl FromStr for $name {
            type Err = SafeError;

            fn from_str(text: &str) -> Result<Self, Self::Err> {
                Self::parse_decimal(text)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.0.to_string())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let raw = String::deserialize(deserializer)?;
                Self::parse_decimal(&raw).map_err(serde::de::Error::custom)
            }
        }
    };
}

position_amount_newtype!(LiquidityN);
position_amount_newtype!(CollateralN);
position_amount_newtype!(LiquidityCap);
position_amount_newtype!(NetLiquidityN);

data! {
    /// Withdraw amount: an explicit cToken quantity or the full position.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum WithdrawAmount {
        Collateral(CollateralN),
        All,
    }
}

data! {
    /// Frozen position-management action with unit-typed payloads.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum PositionAction {
        Deposit(LiquidityN),
        Withdraw(WithdrawAmount),
        Repay(LiquidityCap),
        Borrow(NetLiquidityN),
    }
}

impl PositionAction {
    pub fn deposit(value: u64) -> Result<Self, SafeError> {
        Ok(PositionAction::Deposit(LiquidityN::new(value)?))
    }

    pub fn withdraw_collateral(value: u64) -> Result<Self, SafeError> {
        Ok(PositionAction::Withdraw(WithdrawAmount::Collateral(
            CollateralN::new(value)?,
        )))
    }

    pub const fn withdraw_all() -> Self {
        PositionAction::Withdraw(WithdrawAmount::All)
    }

    pub fn repay(value: u64) -> Result<Self, SafeError> {
        Ok(PositionAction::Repay(LiquidityCap::new(value)?))
    }

    pub fn borrow(value: u64) -> Result<Self, SafeError> {
        Ok(PositionAction::Borrow(NetLiquidityN::new(value)?))
    }

    pub const fn command(self) -> PositionCommand {
        match self {
            PositionAction::Deposit(_) => PositionCommand::DepositCollateral,
            PositionAction::Withdraw(_) => PositionCommand::WithdrawCollateral,
            PositionAction::Repay(_) => PositionCommand::Repay,
            PositionAction::Borrow(_) => PositionCommand::Borrow,
        }
    }

    pub const fn to_amount_spec(self) -> AmountSpec {
        match self {
            PositionAction::Deposit(value) => AmountSpec::LiquidityBaseUnits(value.get()),
            PositionAction::Withdraw(WithdrawAmount::Collateral(value)) => {
                AmountSpec::CollateralBaseUnits(value.get())
            }
            PositionAction::Withdraw(WithdrawAmount::All) => AmountSpec::AllCollateral,
            PositionAction::Repay(value) => AmountSpec::LiquidityBaseUnits(value.get()),
            PositionAction::Borrow(value) => AmountSpec::LiquidityBaseUnits(value.get()),
        }
    }

    pub fn liquidity_base_units(self) -> Option<u64> {
        match self {
            PositionAction::Deposit(value) => Some(value.get()),
            PositionAction::Repay(value) => Some(value.get()),
            PositionAction::Borrow(value) => Some(value.get()),
            PositionAction::Withdraw(_) => None,
        }
    }

    pub fn collateral_base_units(self) -> Option<u64> {
        match self {
            PositionAction::Withdraw(WithdrawAmount::Collateral(value)) => Some(value.get()),
            _ => None,
        }
    }

    pub const fn is_withdraw_all(self) -> bool {
        matches!(self, PositionAction::Withdraw(WithdrawAmount::All))
    }
}

data! {
    /// Execution mode. Simulate is the default; Execute requires a 32-byte
    /// confirmation digest.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum PositionMode {
        Simulate,
        Execute(ConfirmationDigest),
    }
}

impl PositionMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            PositionMode::Simulate => "simulate",
            PositionMode::Execute(_) => "execute",
        }
    }

    pub const fn is_execute(self) -> bool {
        matches!(self, PositionMode::Execute(_))
    }

    pub const fn confirmation_digest(self) -> Option<ConfirmationDigest> {
        match self {
            PositionMode::Simulate => None,
            PositionMode::Execute(digest) => Some(digest),
        }
    }
}

data! {
    /// CLI command name carried by the v2 report.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum PositionCommand {
        DepositCollateral,
        WithdrawCollateral,
        Repay,
        Borrow,
    }
}

impl PositionCommand {
    pub const fn as_str(self) -> &'static str {
        match self {
            PositionCommand::DepositCollateral => "deposit-collateral",
            PositionCommand::WithdrawCollateral => "withdraw-collateral",
            PositionCommand::Repay => "repay",
            PositionCommand::Borrow => "borrow",
        }
    }

    pub const fn for_action(action: PositionAction) -> Self {
        action.command()
    }
}

impl fmt::Display for PositionCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

data! {
    /// Unit of a reported amount.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum PositionUnit {
        LiquidityBaseUnits,
        CollateralBaseUnits,
        AllCollateral,
    }
}

data! {
    /// Amount object in the v2 report: explicit unit and exact decimal string.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct PositionAmount {
        spec: AmountSpec,
    }
}

impl PositionAmount {
    pub fn from_spec(spec: AmountSpec) -> Result<Self, SafeError> {
        match spec {
            AmountSpec::LiquidityBaseUnits(value) | AmountSpec::CollateralBaseUnits(value) => {
                validate_explicit_amount(value)?;
            }
            AmountSpec::AllCollateral => {}
        }
        Ok(Self { spec })
    }

    pub fn from_action(action: PositionAction) -> Result<Self, SafeError> {
        Self::from_spec(action.to_amount_spec())
    }

    pub const fn spec(self) -> AmountSpec {
        self.spec
    }

    pub const fn unit(self) -> PositionUnit {
        match self.spec {
            AmountSpec::LiquidityBaseUnits(_) => PositionUnit::LiquidityBaseUnits,
            AmountSpec::CollateralBaseUnits(_) => PositionUnit::CollateralBaseUnits,
            AmountSpec::AllCollateral => PositionUnit::AllCollateral,
        }
    }

    pub const fn base_units(self) -> Option<u64> {
        self.spec.base_units()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PositionAmountOut {
    unit: PositionUnit,
    value: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionAmount {
    unit: PositionUnit,
    value: Option<String>,
}

impl Serialize for PositionAmount {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let out = PositionAmountOut {
            unit: self.unit(),
            value: self.base_units().map(|value| value.to_string()),
        };
        out.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PositionAmount {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = RawPositionAmount::deserialize(deserializer)?;
        let spec = match (raw.unit, raw.value) {
            (PositionUnit::AllCollateral, None) => AmountSpec::AllCollateral,
            (PositionUnit::AllCollateral, Some(_)) => {
                return Err(serde::de::Error::custom(
                    "all collateral amount must not carry a value",
                ));
            }
            (PositionUnit::LiquidityBaseUnits, Some(value)) => {
                AmountSpec::LiquidityBaseUnits(parse_decimal_u64(&value).map_err(|_| {
                    serde::de::Error::custom("amount must be a canonical unsigned decimal")
                })?)
            }
            (PositionUnit::CollateralBaseUnits, Some(value)) => {
                AmountSpec::CollateralBaseUnits(parse_decimal_u64(&value).map_err(|_| {
                    serde::de::Error::custom("amount must be a canonical unsigned decimal")
                })?)
            }
            _ => {
                return Err(serde::de::Error::custom(
                    "amount value does not match its unit",
                ));
            }
        };
        PositionAmount::from_spec(spec).map_err(serde::de::Error::custom)
    }
}

data! {
    /// Frozen position request. `wallet` is optional so callers may fall back
    /// to the scope binding; `obligation` is optional so a complete scan may
    /// resolve or create the Vanilla obligation.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionRequest")]
    pub struct PositionRequest {
        schema_version: FormatVersion,
        scope: Scope,
        wallet: Option<WalletAddress>,
        market: AccountId,
        obligation: Option<AccountId>,
        reserve: AccountId,
        action: PositionAction,
        mode: PositionMode,
    }
}

impl PositionRequest {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        scope: Scope,
        wallet: Option<WalletAddress>,
        market: AccountId,
        obligation: Option<AccountId>,
        reserve: AccountId,
        action: PositionAction,
        mode: PositionMode,
    ) -> Result<Self, SafeError> {
        if scope.config_id.0.is_empty() {
            return Err(invalid("scope config id is required"));
        }
        if scope.network != Network::MainnetBeta {
            return Err(SafeError::new(
                SafeErrorCode::UnsupportedSource,
                "only mainnet-beta is supported",
            ));
        }
        require_canonical_address(&market)?;
        require_canonical_address(&reserve)?;
        if let Some(obligation) = &obligation {
            require_canonical_address(obligation)?;
        }
        Ok(Self {
            schema_version: FormatVersion::new(POSITION_REQUEST_VERSION),
            scope,
            wallet,
            market,
            obligation,
            reserve,
            action,
            mode,
        })
    }

    pub fn schema_version(&self) -> &FormatVersion {
        &self.schema_version
    }

    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    pub fn wallet(&self) -> Option<&WalletAddress> {
        self.wallet.as_ref()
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

    pub fn action(&self) -> PositionAction {
        self.action
    }

    pub fn mode(&self) -> PositionMode {
        self.mode
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionRequest {
    schema_version: FormatVersion,
    scope: Scope,
    wallet: Option<WalletAddress>,
    market: AccountId,
    obligation: Option<AccountId>,
    reserve: AccountId,
    action: PositionAction,
    mode: PositionMode,
}

impl TryFrom<RawPositionRequest> for PositionRequest {
    type Error = SafeError;

    fn try_from(raw: RawPositionRequest) -> Result<Self, Self::Error> {
        if raw.schema_version != FormatVersion::new(POSITION_REQUEST_VERSION) {
            return Err(invalid("unsupported position request version"));
        }
        Self::new(
            raw.scope,
            raw.wallet,
            raw.market,
            raw.obligation,
            raw.reserve,
            raw.action,
            raw.mode,
        )
    }
}

data! {
    /// Bound read request for one position snapshot round: the checked request
    /// plus the caller's explicit minimum context floor. Endpoint, clock and
    /// transport are injected by the Host execution context, not here.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionReadInput")]
    pub struct PositionReadInput {
        request: PositionRequest,
        caller_floor: Option<Slot>,
    }
}

impl PositionReadInput {
    pub fn new(request: PositionRequest, caller_floor: Option<Slot>) -> Result<Self, SafeError> {
        if caller_floor.is_some_and(|floor| floor.get() == 0) {
            return Err(invalid("caller floor slot must be non-zero when present"));
        }
        Ok(Self {
            request,
            caller_floor,
        })
    }

    pub fn request(&self) -> &PositionRequest {
        &self.request
    }

    pub fn caller_floor(&self) -> Option<Slot> {
        self.caller_floor
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionReadInput {
    request: PositionRequest,
    caller_floor: Option<Slot>,
}

impl TryFrom<RawPositionReadInput> for PositionReadInput {
    type Error = SafeError;

    fn try_from(raw: RawPositionReadInput) -> Result<Self, Self::Error> {
        Self::new(raw.request, raw.caller_floor)
    }
}

data! {
    /// Chain context of one complete position snapshot.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionChainContext")]
    pub struct PositionChainContext {
        network: Network,
        genesis_hash: AccountId,
        slot: Slot,
        block_height: Option<u64>,
        block_time: Option<Timestamp>,
        observed_at: Timestamp,
    }
}

impl PositionChainContext {
    pub fn new(
        network: Network,
        genesis_hash: AccountId,
        slot: Slot,
        block_height: Option<u64>,
        block_time: Option<Timestamp>,
        observed_at: Timestamp,
    ) -> Result<Self, SafeError> {
        if network != Network::MainnetBeta {
            return Err(SafeError::new(
                SafeErrorCode::UnsupportedSource,
                "only mainnet-beta is supported",
            ));
        }
        require_canonical_address(&genesis_hash)?;
        if slot.get() == 0 {
            return Err(invalid("chain context slot is required"));
        }
        if observed_at.as_millis() < 0 {
            return Err(invalid("observation time must not be negative"));
        }
        if let Some(time) = block_time {
            if time.as_millis() < 0 {
                return Err(invalid("chain time must not be negative"));
            }
        }
        Ok(Self {
            network,
            genesis_hash,
            slot,
            block_height,
            block_time,
            observed_at,
        })
    }

    pub fn network(&self) -> Network {
        self.network
    }

    pub fn genesis_hash(&self) -> &AccountId {
        &self.genesis_hash
    }

    pub fn slot(&self) -> Slot {
        self.slot
    }

    pub fn block_height(&self) -> Option<u64> {
        self.block_height
    }

    pub fn block_time(&self) -> Option<Timestamp> {
        self.block_time
    }

    pub fn observed_at(&self) -> Timestamp {
        self.observed_at
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionChainContext {
    network: Network,
    genesis_hash: AccountId,
    slot: Slot,
    block_height: Option<u64>,
    block_time: Option<Timestamp>,
    observed_at: Timestamp,
}

impl TryFrom<RawPositionChainContext> for PositionChainContext {
    type Error = SafeError;

    fn try_from(raw: RawPositionChainContext) -> Result<Self, Self::Error> {
        Self::new(
            raw.network,
            raw.genesis_hash,
            raw.slot,
            raw.block_height,
            raw.block_time,
            raw.observed_at,
        )
    }
}

data! {
    /// Completeness evidence attached to a snapshot. Only complete, consistent
    /// evidence can be represented; incomplete scans use SnapshotIncomplete.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionCompletenessEvidence")]
    pub struct PositionCompletenessEvidence {
        scanned_program: AccountId,
        min_context_slot: Slot,
        scan_slot: Slot,
        scan_pages: u32,
        accounts_read: u32,
        scan_complete: bool,
        accounts_consistent: bool,
    }
}

impl PositionCompletenessEvidence {
    /// Compatibility constructor: without a distinct scan slot the scan slot
    /// and the evidence floor are both the supplied context slot.
    pub fn new(
        scanned_program: AccountId,
        min_context_slot: Slot,
        scan_pages: u32,
        accounts_read: u32,
        scan_complete: bool,
        accounts_consistent: bool,
    ) -> Result<Self, SafeError> {
        Self::with_scan_slot(
            scanned_program,
            min_context_slot,
            min_context_slot,
            scan_pages,
            accounts_read,
            scan_complete,
            accounts_consistent,
        )
    }

    /// Full constructor retaining the real S (scan slot) and F (context floor)
    /// without merging them into one synthetic slot.
    #[allow(clippy::too_many_arguments)]
    pub fn with_scan_slot(
        scanned_program: AccountId,
        min_context_slot: Slot,
        scan_slot: Slot,
        scan_pages: u32,
        accounts_read: u32,
        scan_complete: bool,
        accounts_consistent: bool,
    ) -> Result<Self, SafeError> {
        require_canonical_address(&scanned_program)?;
        if min_context_slot.get() == 0 || scan_slot.get() == 0 {
            return Err(invalid("snapshot context slots are required"));
        }
        if min_context_slot.get() < scan_slot.get() {
            return Err(invalid("evidence floor is below the scan slot"));
        }
        if !scan_complete {
            return Err(invalid("snapshot scan must be complete"));
        }
        if !accounts_consistent {
            return Err(invalid("snapshot accounts must be consistent"));
        }
        if scan_pages == 0 {
            return Err(invalid("snapshot scan must include at least one page"));
        }
        if accounts_read == 0 {
            return Err(invalid("snapshot must include accounts"));
        }
        Ok(Self {
            scanned_program,
            min_context_slot,
            scan_slot,
            scan_pages,
            accounts_read,
            scan_complete,
            accounts_consistent,
        })
    }

    pub fn scanned_program(&self) -> &AccountId {
        &self.scanned_program
    }

    pub fn min_context_slot(&self) -> Slot {
        self.min_context_slot
    }

    pub fn scan_slot(&self) -> Slot {
        self.scan_slot
    }

    pub fn scan_pages(&self) -> u32 {
        self.scan_pages
    }

    pub fn accounts_read(&self) -> u32 {
        self.accounts_read
    }

    pub fn scan_complete(&self) -> bool {
        self.scan_complete
    }

    pub fn accounts_consistent(&self) -> bool {
        self.accounts_consistent
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionCompletenessEvidence {
    scanned_program: AccountId,
    min_context_slot: Slot,
    #[serde(default)]
    scan_slot: Option<Slot>,
    scan_pages: u32,
    accounts_read: u32,
    scan_complete: bool,
    accounts_consistent: bool,
}

impl TryFrom<RawPositionCompletenessEvidence> for PositionCompletenessEvidence {
    type Error = SafeError;

    fn try_from(raw: RawPositionCompletenessEvidence) -> Result<Self, Self::Error> {
        Self::with_scan_slot(
            raw.scanned_program,
            raw.min_context_slot,
            raw.scan_slot.unwrap_or(raw.min_context_slot),
            raw.scan_pages,
            raw.accounts_read,
            raw.scan_complete,
            raw.accounts_consistent,
        )
    }
}

data! {
    /// Complete paginated scan evidence at the real scan slot S. Page slots are
    /// retained individually so cross-page slot changes cannot be represented;
    /// complete=false, zero pages or a zero slot cannot be constructed.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawScanEvidence")]
    pub struct ScanEvidence {
        scanned_program: AccountId,
        scan_slot: Slot,
        scan_pages: u32,
        page_slots: Vec<Slot>,
        members: Vec<AccountId>,
        absent: Vec<AccountId>,
        complete: bool,
        consistent: bool,
    }
}

impl ScanEvidence {
    pub fn new(
        scanned_program: AccountId,
        scan_slot: Slot,
        page_slots: Vec<Slot>,
        members: Vec<AccountId>,
        absent: Vec<AccountId>,
        complete: bool,
        consistent: bool,
    ) -> Result<Self, SafeError> {
        require_canonical_address(&scanned_program)?;
        if scan_slot.get() == 0 {
            return Err(invalid("scan context slot is required"));
        }
        if !complete {
            return Err(invalid("scan evidence must be complete"));
        }
        if !consistent {
            return Err(invalid("scan evidence must be consistent"));
        }
        if page_slots.is_empty() {
            return Err(invalid("scan must include at least one page"));
        }
        for slot in &page_slots {
            if slot.get() == 0 {
                return Err(invalid("scan page context slot is required"));
            }
            if *slot != scan_slot {
                return Err(invalid("scan pages must all observe the scan slot"));
            }
        }
        let scan_pages =
            u32::try_from(page_slots.len()).map_err(|_| invalid("scan page count overflows"))?;
        let mut member_set = std::collections::BTreeSet::new();
        for member in &members {
            require_canonical_address(member)?;
            if !member_set.insert(member.clone()) {
                return Err(invalid("scan members must be unique"));
            }
        }
        let mut absent_set = std::collections::BTreeSet::new();
        for address in &absent {
            require_canonical_address(address)?;
            if !absent_set.insert(address.clone()) {
                return Err(invalid("scan absence evidence must be unique"));
            }
            if member_set.contains(address) {
                return Err(invalid("scan member cannot also be proven absent"));
            }
        }
        Ok(Self {
            scanned_program,
            scan_slot,
            scan_pages,
            page_slots,
            members,
            absent,
            complete,
            consistent,
        })
    }

    pub fn scanned_program(&self) -> &AccountId {
        &self.scanned_program
    }

    pub fn scan_slot(&self) -> Slot {
        self.scan_slot
    }

    pub fn scan_pages(&self) -> u32 {
        self.scan_pages
    }

    pub fn page_slots(&self) -> &[Slot] {
        &self.page_slots
    }

    pub fn members(&self) -> &[AccountId] {
        &self.members
    }

    pub fn absent(&self) -> &[AccountId] {
        &self.absent
    }

    pub fn complete(&self) -> bool {
        self.complete
    }

    pub fn consistent(&self) -> bool {
        self.consistent
    }

    /// A complete scan with no members is explicit absence evidence, never an
    /// unread page.
    pub fn zero_members_proven(&self) -> bool {
        self.complete && self.consistent && self.members.is_empty()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawScanEvidence {
    scanned_program: AccountId,
    scan_slot: Slot,
    scan_pages: u32,
    page_slots: Vec<Slot>,
    members: Vec<AccountId>,
    absent: Vec<AccountId>,
    complete: bool,
    consistent: bool,
}

impl TryFrom<RawScanEvidence> for ScanEvidence {
    type Error = SafeError;

    fn try_from(raw: RawScanEvidence) -> Result<Self, Self::Error> {
        let expected_pages = u32::try_from(raw.page_slots.len())
            .map_err(|_| invalid("scan page count overflows"))?;
        if raw.scan_pages != expected_pages {
            return Err(invalid("scan page count disagrees with page slots"));
        }
        Self::new(
            raw.scanned_program,
            raw.scan_slot,
            raw.page_slots,
            raw.members,
            raw.absent,
            raw.complete,
            raw.consistent,
        )
    }
}

data! {
    /// Account set demanded for the single final batch, with the caller's own
    /// minimum floor. Addresses are unique, canonical and non-empty.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawAccountDemand")]
    pub struct AccountDemand {
        caller_floor: Option<Slot>,
        addresses: Vec<AccountId>,
    }
}

impl AccountDemand {
    pub fn new(caller_floor: Option<Slot>, addresses: Vec<AccountId>) -> Result<Self, SafeError> {
        if addresses.is_empty() {
            return Err(invalid("account demand must include accounts"));
        }
        if let Some(floor) = caller_floor {
            if floor.get() == 0 {
                return Err(invalid("caller floor slot must be non-zero when present"));
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        for address in &addresses {
            require_canonical_address(address)?;
            if !seen.insert(address.clone()) {
                return Err(invalid("account demand contains duplicate addresses"));
            }
        }
        Ok(Self {
            caller_floor,
            addresses,
        })
    }

    pub fn caller_floor(&self) -> Option<Slot> {
        self.caller_floor
    }

    pub fn addresses(&self) -> &[AccountId] {
        &self.addresses
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawAccountDemand {
    caller_floor: Option<Slot>,
    addresses: Vec<AccountId>,
}

impl TryFrom<RawAccountDemand> for AccountDemand {
    type Error = SafeError;

    fn try_from(raw: RawAccountDemand) -> Result<Self, Self::Error> {
        Self::new(raw.caller_floor, raw.addresses)
    }
}

data! {
    /// Observation of one demanded address: an explicit present account or an
    /// explicit absence. Unread has no representation.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum ObservedAccount {
        Present(PositionAccountSnapshot),
        Absent,
    }
}

data! {
    /// One requested address paired with its observed state.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawObservedAccountEntry")]
    pub struct ObservedAccountEntry {
        address: AccountId,
        observation: ObservedAccount,
    }
}

impl ObservedAccountEntry {
    pub fn new(address: AccountId, observation: ObservedAccount) -> Result<Self, SafeError> {
        require_canonical_address(&address)?;
        if let ObservedAccount::Present(account) = &observation {
            if account.address() != &address {
                return Err(invalid("observed account address disagrees with demand"));
            }
        }
        Ok(Self {
            address,
            observation,
        })
    }

    pub fn present(account: PositionAccountSnapshot) -> Result<Self, SafeError> {
        let address = account.address().clone();
        Self::new(address, ObservedAccount::Present(account))
    }

    pub fn absent(address: AccountId) -> Result<Self, SafeError> {
        Self::new(address, ObservedAccount::Absent)
    }

    pub fn address(&self) -> &AccountId {
        &self.address
    }

    pub fn observation(&self) -> &ObservedAccount {
        &self.observation
    }

    pub fn account(&self) -> Option<&PositionAccountSnapshot> {
        match &self.observation {
            ObservedAccount::Present(account) => Some(account),
            ObservedAccount::Absent => None,
        }
    }

    pub fn is_absent(&self) -> bool {
        matches!(self.observation, ObservedAccount::Absent)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawObservedAccountEntry {
    address: AccountId,
    observation: ObservedAccount,
}

impl TryFrom<RawObservedAccountEntry> for ObservedAccountEntry {
    type Error = SafeError;

    fn try_from(raw: RawObservedAccountEntry) -> Result<Self, Self::Error> {
        Self::new(raw.address, raw.observation)
    }
}

data! {
    /// Complete single getMultipleAccounts batch observation. The batch slot B
    /// must be at least the recorded floor F, and F must equal
    /// max(callerFloor, scanSlot S, explorationHighSlot). Every demanded address
    /// has exactly one present or explicitly absent entry in request order.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawObservedBatch")]
    pub struct ObservedBatch {
        demand: AccountDemand,
        scan_slot: Slot,
        exploration_high_slot: Option<Slot>,
        slot: Slot,
        min_context_slot: Slot,
        entries: Vec<ObservedAccountEntry>,
    }
}

impl ObservedBatch {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        demand: AccountDemand,
        scan_slot: Slot,
        exploration_high_slot: Option<Slot>,
        slot: Slot,
        min_context_slot: Slot,
        entries: Vec<ObservedAccountEntry>,
    ) -> Result<Self, SafeError> {
        if scan_slot.get() == 0 || slot.get() == 0 || min_context_slot.get() == 0 {
            return Err(invalid("batch context slots are required"));
        }
        if let Some(exploration) = exploration_high_slot {
            if exploration.get() == 0 {
                return Err(invalid("exploration slot must be non-zero when present"));
            }
        }
        let caller_floor = demand.caller_floor().map_or(0, |floor| floor.get());
        let exploration = exploration_high_slot.map_or(0, |floor| floor.get());
        let expected_floor = caller_floor.max(scan_slot.get()).max(exploration);
        if min_context_slot.get() != expected_floor {
            return Err(invalid(
                "batch min context slot must equal max(callerFloor, scanSlot, explorationHighSlot)",
            ));
        }
        if slot.get() < min_context_slot.get() {
            return Err(invalid("batch slot is below the min context floor"));
        }
        if entries.len() != demand.addresses().len() {
            return Err(invalid(
                "batch entries must cover every demanded address exactly once",
            ));
        }
        for (entry, demanded) in entries.iter().zip(demand.addresses()) {
            if entry.address() != demanded {
                return Err(invalid(
                    "batch entries must match the demanded addresses in order",
                ));
            }
        }
        Ok(Self {
            demand,
            scan_slot,
            exploration_high_slot,
            slot,
            min_context_slot,
            entries,
        })
    }

    pub fn demand(&self) -> &AccountDemand {
        &self.demand
    }

    pub fn scan_slot(&self) -> Slot {
        self.scan_slot
    }

    pub fn exploration_high_slot(&self) -> Option<Slot> {
        self.exploration_high_slot
    }

    /// Real batch slot B.
    pub fn slot(&self) -> Slot {
        self.slot
    }

    /// Recorded floor F.
    pub fn min_context_slot(&self) -> Slot {
        self.min_context_slot
    }

    pub fn entries(&self) -> &[ObservedAccountEntry] {
        &self.entries
    }

    pub fn entry(&self, address: &AccountId) -> Option<&ObservedAccountEntry> {
        self.entries.iter().find(|entry| entry.address() == address)
    }

    pub fn absent_addresses(&self) -> Vec<&AccountId> {
        self.entries
            .iter()
            .filter(|entry| entry.is_absent())
            .map(ObservedAccountEntry::address)
            .collect()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawObservedBatch {
    demand: AccountDemand,
    scan_slot: Slot,
    exploration_high_slot: Option<Slot>,
    slot: Slot,
    min_context_slot: Slot,
    entries: Vec<ObservedAccountEntry>,
}

impl TryFrom<RawObservedBatch> for ObservedBatch {
    type Error = SafeError;

    fn try_from(raw: RawObservedBatch) -> Result<Self, Self::Error> {
        Self::new(
            raw.demand,
            raw.scan_slot,
            raw.exploration_high_slot,
            raw.slot,
            raw.min_context_slot,
            raw.entries,
        )
    }
}

data! {
    /// Input for the single final batch read: retained complete scan evidence
    /// S, the highest exploration slot, the caller floor and the unique ordered
    /// account demand. The floor equals max(callerFloor, S, explorationHighSlot)
    /// and is validated again when the observed batch is constructed.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionBatchInput")]
    pub struct PositionBatchInput {
        scan: ScanEvidence,
        exploration_high_slot: Option<Slot>,
        caller_floor: Option<Slot>,
        demand: AccountDemand,
    }
}

impl PositionBatchInput {
    pub fn new(
        scan: ScanEvidence,
        exploration_high_slot: Option<Slot>,
        caller_floor: Option<Slot>,
        demand: AccountDemand,
    ) -> Result<Self, SafeError> {
        if exploration_high_slot.is_some_and(|slot| slot.get() == 0) {
            return Err(invalid(
                "exploration high slot must be non-zero when present",
            ));
        }
        if caller_floor.is_some_and(|slot| slot.get() == 0) {
            return Err(invalid("caller floor slot must be non-zero when present"));
        }
        if demand.caller_floor() != caller_floor {
            return Err(invalid(
                "batch input caller floor disagrees with the account demand",
            ));
        }
        Ok(Self {
            scan,
            exploration_high_slot,
            caller_floor,
            demand,
        })
    }

    pub fn scan(&self) -> &ScanEvidence {
        &self.scan
    }

    pub fn exploration_high_slot(&self) -> Option<Slot> {
        self.exploration_high_slot
    }

    pub fn caller_floor(&self) -> Option<Slot> {
        self.caller_floor
    }

    pub fn demand(&self) -> &AccountDemand {
        &self.demand
    }

    /// Minimum context floor F = max(callerFloor, scan slot S, exploration high).
    pub fn min_context_slot(&self) -> Slot {
        let caller = self.caller_floor.map_or(0, Slot::get);
        let exploration = self.exploration_high_slot.map_or(0, Slot::get);
        Slot(caller.max(self.scan.scan_slot().get()).max(exploration))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionBatchInput {
    scan: ScanEvidence,
    exploration_high_slot: Option<Slot>,
    caller_floor: Option<Slot>,
    demand: AccountDemand,
}

impl TryFrom<RawPositionBatchInput> for PositionBatchInput {
    type Error = SafeError;

    fn try_from(raw: RawPositionBatchInput) -> Result<Self, Self::Error> {
        Self::new(
            raw.scan,
            raw.exploration_high_slot,
            raw.caller_floor,
            raw.demand,
        )
    }
}

data! {
    /// One raw on-chain account snapshot at the snapshot slot, retaining the
    /// account's executable flag alongside address, owner, lamports and bytes.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionAccountSnapshot")]
    pub struct PositionAccountSnapshot {
        address: AccountId,
        owner: AccountId,
        lamports: u64,
        executable: bool,
        data: Vec<u8>,
    }
}

impl PositionAccountSnapshot {
    /// Compatibility constructor for non-executable account snapshots; newer
    /// callers use [`PositionAccountSnapshot::with_executable`].
    pub fn new(
        address: AccountId,
        owner: AccountId,
        lamports: u64,
        data: Vec<u8>,
    ) -> Result<Self, SafeError> {
        Self::with_executable(address, owner, lamports, false, data)
    }

    /// Checked constructor retaining the observed executable flag.
    pub fn with_executable(
        address: AccountId,
        owner: AccountId,
        lamports: u64,
        executable: bool,
        data: Vec<u8>,
    ) -> Result<Self, SafeError> {
        require_canonical_address(&address)?;
        require_canonical_address(&owner)?;
        if data.len() > MAX_ACCOUNT_DATA_BYTES {
            return Err(invalid("account data exceeds supported size"));
        }
        Ok(Self {
            address,
            owner,
            lamports,
            executable,
            data,
        })
    }

    pub fn address(&self) -> &AccountId {
        &self.address
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    pub fn lamports(&self) -> u64 {
        self.lamports
    }

    pub fn executable(&self) -> bool {
        self.executable
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionAccountSnapshot {
    address: AccountId,
    owner: AccountId,
    lamports: u64,
    #[serde(default)]
    executable: bool,
    data: Vec<u8>,
}

impl TryFrom<RawPositionAccountSnapshot> for PositionAccountSnapshot {
    type Error = SafeError;

    fn try_from(raw: RawPositionAccountSnapshot) -> Result<Self, Self::Error> {
        Self::with_executable(
            raw.address,
            raw.owner,
            raw.lamports,
            raw.executable,
            raw.data,
        )
    }
}

data! {
    /// Complete position snapshot: chain context (slot = real batch slot B),
    /// evidence (min_context_slot = real floor F, scan_slot = real scan slot
    /// S), complete scan and batch observations, wallet/market/obligation/target
    /// reserve and all present verified accounts.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionSnapshot")]
    pub struct PositionSnapshot {
        schema_version: FormatVersion,
        scope: Scope,
        chain: PositionChainContext,
        evidence: PositionCompletenessEvidence,
        scan: ScanEvidence,
        batch: ObservedBatch,
        selection_review_slot: Option<Slot>,
        wallet: WalletAddress,
        market: AccountId,
        obligation: Option<AccountId>,
        target_reserve: AccountId,
        accounts: Vec<PositionAccountSnapshot>,
    }
}

impl PositionSnapshot {
    /// Compatibility constructor using the pre-T21 shape. It constructs real
    /// scan and batch evidence consistent with the supplied evidence; the
    /// scan slot defaults to the evidence floor because the old shape merged
    /// them. New callers use [`PositionSnapshot::with_observed`].
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        scope: Scope,
        chain: PositionChainContext,
        evidence: PositionCompletenessEvidence,
        wallet: WalletAddress,
        market: AccountId,
        obligation: Option<AccountId>,
        target_reserve: AccountId,
        accounts: Vec<PositionAccountSnapshot>,
    ) -> Result<Self, SafeError> {
        if accounts.is_empty() {
            return Err(invalid("snapshot accounts are required"));
        }
        if accounts.len() != evidence.accounts_read() as usize {
            return Err(invalid("snapshot account count disagrees with evidence"));
        }
        let scan_slot = evidence.scan_slot();
        let page_slots = vec![scan_slot; evidence.scan_pages() as usize];
        let members: Vec<AccountId> = obligation.iter().cloned().collect();
        let scan = ScanEvidence::new(
            evidence.scanned_program().clone(),
            scan_slot,
            page_slots,
            members,
            Vec::new(),
            evidence.scan_complete(),
            evidence.accounts_consistent(),
        )?;
        let addresses: Vec<AccountId> = accounts
            .iter()
            .map(|account| account.address().clone())
            .collect();
        let demand = AccountDemand::new(Some(evidence.min_context_slot()), addresses)?;
        let entries = accounts
            .iter()
            .cloned()
            .map(ObservedAccountEntry::present)
            .collect::<Result<Vec<_>, _>>()?;
        let batch = ObservedBatch::new(
            demand,
            scan_slot,
            None,
            chain.slot(),
            evidence.min_context_slot(),
            entries,
        )?;
        let snapshot = Self::with_observed(
            scope,
            chain,
            scan,
            batch,
            wallet,
            market,
            obligation,
            target_reserve,
        )?;
        if snapshot.evidence != evidence {
            return Err(invalid("snapshot evidence disagrees with observed batch"));
        }
        Ok(snapshot)
    }

    /// Full constructor retaining scan slot S, floor F and batch slot B as
    /// separate real values, without a selection review slot T.
    #[allow(clippy::too_many_arguments)]
    pub fn with_observed(
        scope: Scope,
        chain: PositionChainContext,
        scan: ScanEvidence,
        batch: ObservedBatch,
        wallet: WalletAddress,
        market: AccountId,
        obligation: Option<AccountId>,
        target_reserve: AccountId,
    ) -> Result<Self, SafeError> {
        Self::with_observed_review(
            scope,
            chain,
            scan,
            batch,
            wallet,
            market,
            obligation,
            target_reserve,
            None,
        )
    }

    /// Full constructor retaining S, F, B and the optional selection review
    /// slot T (`T >= B` when present; explicit selection omits T).
    #[allow(clippy::too_many_arguments)]
    pub fn with_observed_review(
        scope: Scope,
        chain: PositionChainContext,
        scan: ScanEvidence,
        batch: ObservedBatch,
        wallet: WalletAddress,
        market: AccountId,
        obligation: Option<AccountId>,
        target_reserve: AccountId,
        selection_review_slot: Option<Slot>,
    ) -> Result<Self, SafeError> {
        if scope.config_id.0.is_empty() {
            return Err(invalid("scope config id is required"));
        }
        if scope.network != chain.network() || chain.network() != Network::MainnetBeta {
            return Err(SafeError::new(
                SafeErrorCode::UnsupportedSource,
                "only mainnet-beta is supported",
            ));
        }
        if WalletAddress::parse(wallet.as_str()).is_err() {
            return Err(invalid("invalid snapshot wallet address"));
        }
        require_canonical_address(&market)?;
        require_canonical_address(&target_reserve)?;
        if let Some(obligation) = &obligation {
            require_canonical_address(obligation)?;
        }
        if batch.scan_slot() != scan.scan_slot() {
            return Err(invalid("observed batch disagrees with scan slot"));
        }
        if batch.slot() != chain.slot() {
            return Err(invalid("chain slot must equal the observed batch slot"));
        }
        if batch.min_context_slot().get() < scan.scan_slot().get() {
            return Err(invalid("batch floor is below the scan slot"));
        }
        if let Some(review) = selection_review_slot {
            if review.get() == 0 {
                return Err(invalid("selection review slot must be non-zero"));
            }
            if review.get() < batch.slot().get() {
                return Err(invalid(
                    "selection review slot must be at or after the batch slot",
                ));
            }
        }
        let mut accounts = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for entry in batch.entries() {
            if let Some(account) = entry.account() {
                if account.address() != entry.address() {
                    return Err(invalid("observed account address disagrees with entry"));
                }
                if !seen.insert(account.address().clone()) {
                    return Err(invalid("snapshot contains duplicate accounts"));
                }
                accounts.push(account.clone());
            }
        }
        if accounts.is_empty() {
            return Err(invalid("snapshot accounts are required"));
        }
        if !seen.contains(&target_reserve) {
            return Err(invalid("snapshot is missing the target reserve account"));
        }
        if let Some(obligation) = &obligation {
            if !seen.contains(obligation) {
                return Err(invalid("snapshot is missing the obligation account"));
            }
            if !scan.members().iter().any(|member| member == obligation) {
                return Err(invalid("obligation is not a member of the complete scan"));
            }
        }
        let accounts_read = u32::try_from(accounts.len())
            .map_err(|_| invalid("snapshot account count overflows"))?;
        let evidence = PositionCompletenessEvidence::with_scan_slot(
            scan.scanned_program().clone(),
            batch.min_context_slot(),
            scan.scan_slot(),
            scan.scan_pages(),
            accounts_read,
            scan.complete(),
            scan.consistent(),
        )?;
        Ok(Self {
            schema_version: FormatVersion::new(POSITION_SNAPSHOT_VERSION),
            scope,
            chain,
            evidence,
            scan,
            batch,
            selection_review_slot,
            wallet,
            market,
            obligation,
            target_reserve,
            accounts,
        })
    }

    pub fn schema_version(&self) -> &FormatVersion {
        &self.schema_version
    }

    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    pub fn chain(&self) -> &PositionChainContext {
        &self.chain
    }

    pub fn evidence(&self) -> &PositionCompletenessEvidence {
        &self.evidence
    }

    pub fn scan(&self) -> &ScanEvidence {
        &self.scan
    }

    pub fn batch(&self) -> &ObservedBatch {
        &self.batch
    }

    /// Selection review slot T when an automatic selection or creation review
    /// rescanned at or after B; explicit selection leaves this absent.
    pub fn selection_review_slot(&self) -> Option<Slot> {
        self.selection_review_slot
    }

    pub fn absent_accounts(&self) -> Vec<&AccountId> {
        self.batch.absent_addresses()
    }

    pub fn wallet(&self) -> &WalletAddress {
        &self.wallet
    }

    pub fn market(&self) -> &AccountId {
        &self.market
    }

    pub fn obligation(&self) -> Option<&AccountId> {
        self.obligation.as_ref()
    }

    pub fn target_reserve(&self) -> &AccountId {
        &self.target_reserve
    }

    pub fn accounts(&self) -> &[PositionAccountSnapshot] {
        &self.accounts
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionSnapshot {
    schema_version: FormatVersion,
    scope: Scope,
    chain: PositionChainContext,
    evidence: PositionCompletenessEvidence,
    #[serde(default)]
    scan: Option<ScanEvidence>,
    #[serde(default)]
    batch: Option<ObservedBatch>,
    #[serde(default)]
    selection_review_slot: Option<Slot>,
    wallet: WalletAddress,
    market: AccountId,
    obligation: Option<AccountId>,
    target_reserve: AccountId,
    accounts: Vec<PositionAccountSnapshot>,
}

impl TryFrom<RawPositionSnapshot> for PositionSnapshot {
    type Error = SafeError;

    fn try_from(raw: RawPositionSnapshot) -> Result<Self, Self::Error> {
        if raw.schema_version != FormatVersion::new(POSITION_SNAPSHOT_VERSION) {
            return Err(invalid("unsupported position snapshot version"));
        }
        match (raw.scan, raw.batch) {
            (Some(scan), Some(batch)) => {
                let snapshot = Self::with_observed_review(
                    raw.scope,
                    raw.chain,
                    scan,
                    batch,
                    raw.wallet,
                    raw.market,
                    raw.obligation,
                    raw.target_reserve,
                    raw.selection_review_slot,
                )?;
                if snapshot.evidence != raw.evidence {
                    return Err(invalid("snapshot evidence disagrees with scan and batch"));
                }
                if snapshot.accounts != raw.accounts {
                    return Err(invalid("snapshot accounts disagree with observed batch"));
                }
                Ok(snapshot)
            }
            (None, None) => {
                if raw.selection_review_slot.is_some() {
                    return Err(invalid(
                        "selection review slot requires observed scan and batch evidence",
                    ));
                }
                Self::new(
                    raw.scope,
                    raw.chain,
                    raw.evidence,
                    raw.wallet,
                    raw.market,
                    raw.obligation,
                    raw.target_reserve,
                    raw.accounts,
                )
            }
            _ => Err(invalid(
                "snapshot scan and batch evidence must both be present or both absent",
            )),
        }
    }
}

data! {
    /// Reason a risk ratio is not defined instead of reporting a fake value.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum RiskRatioReason {
        NoDebt,
        EmptyCollateral,
    }
}

data! {
    /// One side (before or after) of the full-obligation risk calculation.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionRiskValues")]
    pub struct PositionRiskValues {
        total_deposit_value: ExactDecimal,
        unweighted_debt: ExactDecimal,
        weighted_debt: ExactDecimal,
        allowed_borrow_value: ExactDecimal,
        liquidation_threshold: ExactDecimal,
        borrowable_value: ExactDecimal,
        ltv: Option<ExactDecimal>,
        ltv_reason: Option<RiskRatioReason>,
        raw_ltv: Option<ExactDecimal>,
        health: Option<ExactDecimal>,
        health_reason: Option<RiskRatioReason>,
    }
}

impl PositionRiskValues {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        total_deposit_value: ExactDecimal,
        unweighted_debt: ExactDecimal,
        weighted_debt: ExactDecimal,
        allowed_borrow_value: ExactDecimal,
        liquidation_threshold: ExactDecimal,
        borrowable_value: ExactDecimal,
        ltv: Option<ExactDecimal>,
        ltv_reason: Option<RiskRatioReason>,
        raw_ltv: Option<ExactDecimal>,
        health: Option<ExactDecimal>,
        health_reason: Option<RiskRatioReason>,
    ) -> Result<Self, SafeError> {
        for value in [
            &total_deposit_value,
            &unweighted_debt,
            &weighted_debt,
            &allowed_borrow_value,
            &liquidation_threshold,
            &borrowable_value,
        ] {
            require_non_negative_decimal(value)?;
        }
        if let Some(value) = &ltv {
            require_non_negative_decimal(value)?;
        }
        if let Some(value) = &raw_ltv {
            require_non_negative_decimal(value)?;
        }
        if let Some(value) = &health {
            require_non_negative_decimal(value)?;
        }
        if ltv.is_some() != raw_ltv.is_some() {
            return Err(invalid("ltv and raw ltv availability must agree"));
        }
        match (&ltv, ltv_reason) {
            (Some(_), None) | (None, Some(RiskRatioReason::EmptyCollateral)) => {}
            (None, Some(RiskRatioReason::NoDebt)) => {}
            _ => return Err(invalid("ltv availability and reason disagree")),
        }
        match (&health, health_reason) {
            (Some(_), None) | (None, Some(_)) => {}
            _ => return Err(invalid("health availability and reason disagree")),
        }
        Ok(Self {
            total_deposit_value,
            unweighted_debt,
            weighted_debt,
            allowed_borrow_value,
            liquidation_threshold,
            borrowable_value,
            ltv,
            ltv_reason,
            raw_ltv,
            health,
            health_reason,
        })
    }

    pub fn total_deposit_value(&self) -> &ExactDecimal {
        &self.total_deposit_value
    }

    pub fn unweighted_debt(&self) -> &ExactDecimal {
        &self.unweighted_debt
    }

    pub fn weighted_debt(&self) -> &ExactDecimal {
        &self.weighted_debt
    }

    pub fn allowed_borrow_value(&self) -> &ExactDecimal {
        &self.allowed_borrow_value
    }

    pub fn liquidation_threshold(&self) -> &ExactDecimal {
        &self.liquidation_threshold
    }

    pub fn borrowable_value(&self) -> &ExactDecimal {
        &self.borrowable_value
    }

    pub fn ltv(&self) -> Option<&ExactDecimal> {
        self.ltv.as_ref()
    }

    pub fn ltv_reason(&self) -> Option<RiskRatioReason> {
        self.ltv_reason
    }

    pub fn raw_ltv(&self) -> Option<&ExactDecimal> {
        self.raw_ltv.as_ref()
    }

    pub fn health(&self) -> Option<&ExactDecimal> {
        self.health.as_ref()
    }

    pub fn health_reason(&self) -> Option<RiskRatioReason> {
        self.health_reason
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionRiskValues {
    total_deposit_value: ExactDecimal,
    unweighted_debt: ExactDecimal,
    weighted_debt: ExactDecimal,
    allowed_borrow_value: ExactDecimal,
    liquidation_threshold: ExactDecimal,
    borrowable_value: ExactDecimal,
    ltv: Option<ExactDecimal>,
    ltv_reason: Option<RiskRatioReason>,
    raw_ltv: Option<ExactDecimal>,
    health: Option<ExactDecimal>,
    health_reason: Option<RiskRatioReason>,
}

impl TryFrom<RawPositionRiskValues> for PositionRiskValues {
    type Error = SafeError;

    fn try_from(raw: RawPositionRiskValues) -> Result<Self, Self::Error> {
        Self::new(
            raw.total_deposit_value,
            raw.unweighted_debt,
            raw.weighted_debt,
            raw.allowed_borrow_value,
            raw.liquidation_threshold,
            raw.borrowable_value,
            raw.ltv,
            raw.ltv_reason,
            raw.raw_ltv,
            raw.health,
            raw.health_reason,
        )
    }
}

data! {
    /// Full-obligation risk before and after the operation.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionRisk")]
    pub struct PositionRisk {
        before: PositionRiskValues,
        after: PositionRiskValues,
    }
}

impl PositionRisk {
    pub fn new(before: PositionRiskValues, after: PositionRiskValues) -> Self {
        Self { before, after }
    }

    pub fn before(&self) -> &PositionRiskValues {
        &self.before
    }

    pub fn after(&self) -> &PositionRiskValues {
        &self.after
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionRisk {
    before: PositionRiskValues,
    after: PositionRiskValues,
}

impl TryFrom<RawPositionRisk> for PositionRisk {
    type Error = SafeError;

    fn try_from(raw: RawPositionRisk) -> Result<Self, Self::Error> {
        Ok(Self::new(raw.before, raw.after))
    }
}

data! {
    /// Target reserve/wallet balance view before or after an operation.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionTargetView")]
    pub struct PositionTargetView {
        collateral: u64,
        debt: ExactDecimal,
        wallet_liquidity: Option<u64>,
    }
}

impl PositionTargetView {
    pub fn new(
        collateral: u64,
        debt: ExactDecimal,
        wallet_liquidity: Option<u64>,
    ) -> Result<Self, SafeError> {
        require_non_negative_decimal(&debt)?;
        Ok(Self {
            collateral,
            debt,
            wallet_liquidity,
        })
    }

    pub fn collateral(&self) -> u64 {
        self.collateral
    }

    pub fn debt(&self) -> &ExactDecimal {
        &self.debt
    }

    pub fn wallet_liquidity(&self) -> Option<u64> {
        self.wallet_liquidity
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionTargetView {
    collateral: u64,
    debt: ExactDecimal,
    wallet_liquidity: Option<u64>,
}

impl TryFrom<RawPositionTargetView> for PositionTargetView {
    type Error = SafeError;

    fn try_from(raw: RawPositionTargetView) -> Result<Self, Self::Error> {
        Self::new(raw.collateral, raw.debt, raw.wallet_liquidity)
    }
}

data! {
    /// Fee and rent breakdown shared by quotes and reports.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionFeeBreakdown")]
    pub struct PositionFeeBreakdown {
        network_fee_lamports: Option<u64>,
        rent_lamports: u64,
        origination_fee_liquidity: u64,
        protocol_fee_liquidity: u64,
        referral_fee_liquidity: u64,
        repayment_penalty_liquidity: u64,
    }
}

impl PositionFeeBreakdown {
    pub fn new(
        network_fee_lamports: Option<u64>,
        rent_lamports: u64,
        origination_fee_liquidity: u64,
        protocol_fee_liquidity: u64,
        referral_fee_liquidity: u64,
        repayment_penalty_liquidity: u64,
    ) -> Result<Self, SafeError> {
        let split = protocol_fee_liquidity
            .checked_add(referral_fee_liquidity)
            .ok_or_else(|| invalid("fee split overflows"))?;
        if split != origination_fee_liquidity {
            return Err(invalid(
                "origination fee must equal protocol plus referral fee",
            ));
        }
        Ok(Self {
            network_fee_lamports,
            rent_lamports,
            origination_fee_liquidity,
            protocol_fee_liquidity,
            referral_fee_liquidity,
            repayment_penalty_liquidity,
        })
    }

    pub fn network_fee_lamports(&self) -> Option<u64> {
        self.network_fee_lamports
    }

    pub fn rent_lamports(&self) -> u64 {
        self.rent_lamports
    }

    pub fn origination_fee_liquidity(&self) -> u64 {
        self.origination_fee_liquidity
    }

    pub fn protocol_fee_liquidity(&self) -> u64 {
        self.protocol_fee_liquidity
    }

    pub fn referral_fee_liquidity(&self) -> u64 {
        self.referral_fee_liquidity
    }

    pub fn repayment_penalty_liquidity(&self) -> u64 {
        self.repayment_penalty_liquidity
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionFeeBreakdown {
    network_fee_lamports: Option<u64>,
    rent_lamports: u64,
    origination_fee_liquidity: u64,
    protocol_fee_liquidity: u64,
    referral_fee_liquidity: u64,
    repayment_penalty_liquidity: u64,
}

impl TryFrom<RawPositionFeeBreakdown> for PositionFeeBreakdown {
    type Error = SafeError;

    fn try_from(raw: RawPositionFeeBreakdown) -> Result<Self, Self::Error> {
        Self::new(
            raw.network_fee_lamports,
            raw.rent_lamports,
            raw.origination_fee_liquidity,
            raw.protocol_fee_liquidity,
            raw.referral_fee_liquidity,
            raw.repayment_penalty_liquidity,
        )
    }
}

fn rebuild_bounds(bounds: QuoteBounds) -> Result<QuoteBounds, SafeError> {
    QuoteBounds::new(bounds.min_liquidity(), bounds.max_liquidity())
}

data! {
    /// Deposit quote with exact cToken minting, actual debit and bounds.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionDepositQuote")]
    pub struct PositionDepositQuote {
        requested_liquidity: u64,
        actual_liquidity: u64,
        minted_collateral: u64,
        liquidity_decimals: u8,
        collateral_decimals: u8,
        bounds: QuoteBounds,
        before: PositionTargetView,
        after: PositionTargetView,
        fees: PositionFeeBreakdown,
    }
}

impl PositionDepositQuote {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        requested_liquidity: u64,
        actual_liquidity: u64,
        minted_collateral: u64,
        liquidity_decimals: u8,
        collateral_decimals: u8,
        bounds: QuoteBounds,
        before: PositionTargetView,
        after: PositionTargetView,
        fees: PositionFeeBreakdown,
    ) -> Result<Self, SafeError> {
        validate_explicit_amount(requested_liquidity)?;
        validate_explicit_amount(actual_liquidity)?;
        if actual_liquidity > requested_liquidity {
            return Err(invalid("actual deposit exceeds requested liquidity"));
        }
        if minted_collateral == 0 {
            return Err(invalid("minted collateral must be non-zero"));
        }
        if fees.origination_fee_liquidity() != 0
            || fees.protocol_fee_liquidity() != 0
            || fees.referral_fee_liquidity() != 0
            || fees.repayment_penalty_liquidity() != 0
        {
            return Err(invalid("deposit quote must not carry borrow or repay fees"));
        }
        Ok(Self {
            requested_liquidity,
            actual_liquidity,
            minted_collateral,
            liquidity_decimals,
            collateral_decimals,
            bounds: rebuild_bounds(bounds)?,
            before,
            after,
            fees,
        })
    }

    pub fn requested_liquidity(&self) -> u64 {
        self.requested_liquidity
    }

    pub fn actual_liquidity(&self) -> u64 {
        self.actual_liquidity
    }

    pub fn minted_collateral(&self) -> u64 {
        self.minted_collateral
    }

    pub fn liquidity_decimals(&self) -> u8 {
        self.liquidity_decimals
    }

    pub fn collateral_decimals(&self) -> u8 {
        self.collateral_decimals
    }

    pub fn bounds(&self) -> QuoteBounds {
        self.bounds
    }

    pub fn before(&self) -> &PositionTargetView {
        &self.before
    }

    pub fn after(&self) -> &PositionTargetView {
        &self.after
    }

    pub fn fees(&self) -> PositionFeeBreakdown {
        self.fees
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionDepositQuote {
    requested_liquidity: u64,
    actual_liquidity: u64,
    minted_collateral: u64,
    liquidity_decimals: u8,
    collateral_decimals: u8,
    bounds: QuoteBounds,
    before: PositionTargetView,
    after: PositionTargetView,
    fees: PositionFeeBreakdown,
}

impl TryFrom<RawPositionDepositQuote> for PositionDepositQuote {
    type Error = SafeError;

    fn try_from(raw: RawPositionDepositQuote) -> Result<Self, Self::Error> {
        Self::new(
            raw.requested_liquidity,
            raw.actual_liquidity,
            raw.minted_collateral,
            raw.liquidity_decimals,
            raw.collateral_decimals,
            raw.bounds,
            raw.before,
            raw.after,
            raw.fees,
        )
    }
}

data! {
    /// Withdraw quote with fixed cToken quantity, expected liquidity and
    /// closing warning.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionWithdrawQuote")]
    pub struct PositionWithdrawQuote {
        requested: WithdrawAmount,
        actual_collateral: u64,
        expected_liquidity: u64,
        liquidity_decimals: u8,
        collateral_decimals: u8,
        bounds: QuoteBounds,
        before: PositionTargetView,
        after: PositionTargetView,
        fees: PositionFeeBreakdown,
        closes_obligation: bool,
    }
}

impl PositionWithdrawQuote {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        requested: WithdrawAmount,
        actual_collateral: u64,
        expected_liquidity: u64,
        liquidity_decimals: u8,
        collateral_decimals: u8,
        bounds: QuoteBounds,
        before: PositionTargetView,
        after: PositionTargetView,
        fees: PositionFeeBreakdown,
        closes_obligation: bool,
    ) -> Result<Self, SafeError> {
        if actual_collateral == 0 {
            return Err(invalid("withdraw collateral must be non-zero"));
        }
        if expected_liquidity == 0 {
            return Err(invalid("expected withdraw liquidity must be non-zero"));
        }
        if let WithdrawAmount::Collateral(requested_collateral) = requested {
            if requested_collateral.get() != actual_collateral {
                return Err(invalid("withdraw request must equal actual collateral"));
            }
        }
        if fees.origination_fee_liquidity() != 0
            || fees.protocol_fee_liquidity() != 0
            || fees.referral_fee_liquidity() != 0
            || fees.repayment_penalty_liquidity() != 0
        {
            return Err(invalid(
                "withdraw quote must not carry borrow or repay fees",
            ));
        }
        Ok(Self {
            requested,
            actual_collateral,
            expected_liquidity,
            liquidity_decimals,
            collateral_decimals,
            bounds: rebuild_bounds(bounds)?,
            before,
            after,
            fees,
            closes_obligation,
        })
    }

    pub fn requested(&self) -> WithdrawAmount {
        self.requested
    }

    pub fn actual_collateral(&self) -> u64 {
        self.actual_collateral
    }

    pub fn expected_liquidity(&self) -> u64 {
        self.expected_liquidity
    }

    pub fn liquidity_decimals(&self) -> u8 {
        self.liquidity_decimals
    }

    pub fn collateral_decimals(&self) -> u8 {
        self.collateral_decimals
    }

    pub fn bounds(&self) -> QuoteBounds {
        self.bounds
    }

    pub fn before(&self) -> &PositionTargetView {
        &self.before
    }

    pub fn after(&self) -> &PositionTargetView {
        &self.after
    }

    pub fn fees(&self) -> PositionFeeBreakdown {
        self.fees
    }

    pub fn closes_obligation(&self) -> bool {
        self.closes_obligation
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionWithdrawQuote {
    requested: WithdrawAmount,
    actual_collateral: u64,
    expected_liquidity: u64,
    liquidity_decimals: u8,
    collateral_decimals: u8,
    bounds: QuoteBounds,
    before: PositionTargetView,
    after: PositionTargetView,
    fees: PositionFeeBreakdown,
    closes_obligation: bool,
}

impl TryFrom<RawPositionWithdrawQuote> for PositionWithdrawQuote {
    type Error = SafeError;

    fn try_from(raw: RawPositionWithdrawQuote) -> Result<Self, Self::Error> {
        Self::new(
            raw.requested,
            raw.actual_collateral,
            raw.expected_liquidity,
            raw.liquidity_decimals,
            raw.collateral_decimals,
            raw.bounds,
            raw.before,
            raw.after,
            raw.fees,
            raw.closes_obligation,
        )
    }
}

data! {
    /// Repay quote with cap, settlement, penalty and actual debit.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionRepayQuote")]
    pub struct PositionRepayQuote {
        requested_cap: u64,
        settled_debt: ExactDecimal,
        actual_debit: u64,
        penalty_liquidity: u64,
        bounds: QuoteBounds,
        before: PositionTargetView,
        after: PositionTargetView,
        fees: PositionFeeBreakdown,
    }
}

impl PositionRepayQuote {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        requested_cap: u64,
        settled_debt: ExactDecimal,
        actual_debit: u64,
        penalty_liquidity: u64,
        bounds: QuoteBounds,
        before: PositionTargetView,
        after: PositionTargetView,
        fees: PositionFeeBreakdown,
    ) -> Result<Self, SafeError> {
        validate_explicit_amount(requested_cap)?;
        require_non_negative_decimal(&settled_debt)?;
        validate_explicit_amount(actual_debit)?;
        if actual_debit > requested_cap {
            return Err(invalid("actual repay debit exceeds the cap"));
        }
        if penalty_liquidity > actual_debit {
            return Err(invalid("repay penalty exceeds the actual debit"));
        }
        if fees.origination_fee_liquidity() != 0
            || fees.protocol_fee_liquidity() != 0
            || fees.referral_fee_liquidity() != 0
        {
            return Err(invalid("repay quote must not carry origination fees"));
        }
        if fees.repayment_penalty_liquidity() != penalty_liquidity {
            return Err(invalid("repay penalty must match the fee breakdown"));
        }
        Ok(Self {
            requested_cap,
            settled_debt,
            actual_debit,
            penalty_liquidity,
            bounds: rebuild_bounds(bounds)?,
            before,
            after,
            fees,
        })
    }

    pub fn requested_cap(&self) -> u64 {
        self.requested_cap
    }

    pub fn settled_debt(&self) -> &ExactDecimal {
        &self.settled_debt
    }

    pub fn actual_debit(&self) -> u64 {
        self.actual_debit
    }

    pub fn penalty_liquidity(&self) -> u64 {
        self.penalty_liquidity
    }

    pub fn bounds(&self) -> QuoteBounds {
        self.bounds
    }

    pub fn before(&self) -> &PositionTargetView {
        &self.before
    }

    pub fn after(&self) -> &PositionTargetView {
        &self.after
    }

    pub fn fees(&self) -> PositionFeeBreakdown {
        self.fees
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionRepayQuote {
    requested_cap: u64,
    settled_debt: ExactDecimal,
    actual_debit: u64,
    penalty_liquidity: u64,
    bounds: QuoteBounds,
    before: PositionTargetView,
    after: PositionTargetView,
    fees: PositionFeeBreakdown,
}

impl TryFrom<RawPositionRepayQuote> for PositionRepayQuote {
    type Error = SafeError;

    fn try_from(raw: RawPositionRepayQuote) -> Result<Self, Self::Error> {
        Self::new(
            raw.requested_cap,
            raw.settled_debt,
            raw.actual_debit,
            raw.penalty_liquidity,
            raw.bounds,
            raw.before,
            raw.after,
            raw.fees,
        )
    }
}

data! {
    /// Borrow quote with requested net credit, gross liquidity and fee split.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionBorrowQuote")]
    pub struct PositionBorrowQuote {
        requested_net_liquidity: u64,
        gross_liquidity: u64,
        bounds: QuoteBounds,
        before: PositionTargetView,
        after: PositionTargetView,
        fees: PositionFeeBreakdown,
    }
}

impl PositionBorrowQuote {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        requested_net_liquidity: u64,
        gross_liquidity: u64,
        bounds: QuoteBounds,
        before: PositionTargetView,
        after: PositionTargetView,
        fees: PositionFeeBreakdown,
    ) -> Result<Self, SafeError> {
        validate_explicit_amount(requested_net_liquidity)?;
        validate_explicit_amount(gross_liquidity)?;
        if fees.repayment_penalty_liquidity() != 0 {
            return Err(invalid("borrow quote must not carry repayment penalties"));
        }
        let expected_gross = requested_net_liquidity
            .checked_add(fees.origination_fee_liquidity())
            .ok_or_else(|| invalid("borrow gross liquidity overflows"))?;
        if gross_liquidity != expected_gross {
            return Err(invalid(
                "gross borrow must equal net liquidity plus origination fee",
            ));
        }
        Ok(Self {
            requested_net_liquidity,
            gross_liquidity,
            bounds: rebuild_bounds(bounds)?,
            before,
            after,
            fees,
        })
    }

    pub fn requested_net_liquidity(&self) -> u64 {
        self.requested_net_liquidity
    }

    pub fn gross_liquidity(&self) -> u64 {
        self.gross_liquidity
    }

    pub fn bounds(&self) -> QuoteBounds {
        self.bounds
    }

    pub fn before(&self) -> &PositionTargetView {
        &self.before
    }

    pub fn after(&self) -> &PositionTargetView {
        &self.after
    }

    pub fn fees(&self) -> PositionFeeBreakdown {
        self.fees
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionBorrowQuote {
    requested_net_liquidity: u64,
    gross_liquidity: u64,
    bounds: QuoteBounds,
    before: PositionTargetView,
    after: PositionTargetView,
    fees: PositionFeeBreakdown,
}

impl TryFrom<RawPositionBorrowQuote> for PositionBorrowQuote {
    type Error = SafeError;

    fn try_from(raw: RawPositionBorrowQuote) -> Result<Self, Self::Error> {
        Self::new(
            raw.requested_net_liquidity,
            raw.gross_liquidity,
            raw.bounds,
            raw.before,
            raw.after,
            raw.fees,
        )
    }
}

data! {
    /// Operation-specific quote; the variant must agree with the request action.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum PositionQuote {
        Deposit(PositionDepositQuote),
        Withdraw(PositionWithdrawQuote),
        Repay(PositionRepayQuote),
        Borrow(PositionBorrowQuote),
    }
}

impl PositionQuote {
    pub fn command(&self) -> PositionCommand {
        match self {
            PositionQuote::Deposit(_) => PositionCommand::DepositCollateral,
            PositionQuote::Withdraw(_) => PositionCommand::WithdrawCollateral,
            PositionQuote::Repay(_) => PositionCommand::Repay,
            PositionQuote::Borrow(_) => PositionCommand::Borrow,
        }
    }

    pub fn matches_action(&self, action: PositionAction) -> bool {
        self.command() == action.command()
    }

    pub fn before(&self) -> &PositionTargetView {
        match self {
            PositionQuote::Deposit(quote) => quote.before(),
            PositionQuote::Withdraw(quote) => quote.before(),
            PositionQuote::Repay(quote) => quote.before(),
            PositionQuote::Borrow(quote) => quote.before(),
        }
    }

    pub fn after(&self) -> &PositionTargetView {
        match self {
            PositionQuote::Deposit(quote) => quote.after(),
            PositionQuote::Withdraw(quote) => quote.after(),
            PositionQuote::Repay(quote) => quote.after(),
            PositionQuote::Borrow(quote) => quote.after(),
        }
    }

    pub fn fees(&self) -> PositionFeeBreakdown {
        match self {
            PositionQuote::Deposit(quote) => quote.fees(),
            PositionQuote::Withdraw(quote) => quote.fees(),
            PositionQuote::Repay(quote) => quote.fees(),
            PositionQuote::Borrow(quote) => quote.fees(),
        }
    }

    pub fn bounds(&self) -> QuoteBounds {
        match self {
            PositionQuote::Deposit(quote) => quote.bounds(),
            PositionQuote::Withdraw(quote) => quote.bounds(),
            PositionQuote::Repay(quote) => quote.bounds(),
            PositionQuote::Borrow(quote) => quote.bounds(),
        }
    }
}

data! {
    /// Versioned policy frozen into a position plan and confirmation digest.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionPolicy")]
    pub struct PositionPolicy {
        policy_version: PolicyVersion,
        fee_bound: FeeBound,
        rent_bound: RentBound,
        preview_ttl_millis: u32,
        max_transaction_bytes: u32,
    }
}

impl PositionPolicy {
    pub fn new(fee_bound: FeeBound, rent_bound: RentBound) -> Result<Self, SafeError> {
        let fee_bound = FeeBound::new(fee_bound.max_lamports())?;
        let rent_bound = RentBound::new(rent_bound.max_lamports())?;
        if fee_bound.max_lamports() > MAX_NETWORK_FEE_LAMPORTS {
            return Err(invalid("network fee bound exceeds the policy ceiling"));
        }
        if rent_bound.max_lamports() > MAX_RENT_LAMPORTS {
            return Err(invalid("rent bound exceeds the policy ceiling"));
        }
        Ok(Self {
            policy_version: PolicyVersion(POSITION_POLICY_VERSION),
            fee_bound,
            rent_bound,
            preview_ttl_millis: PREVIEW_TTL_MILLIS as u32,
            max_transaction_bytes: MAX_TRANSACTION_BYTES as u32,
        })
    }

    pub fn policy_version(&self) -> PolicyVersion {
        self.policy_version
    }

    pub fn fee_bound(&self) -> FeeBound {
        self.fee_bound
    }

    pub fn rent_bound(&self) -> RentBound {
        self.rent_bound
    }

    pub fn preview_ttl_millis(&self) -> u32 {
        self.preview_ttl_millis
    }

    pub fn max_transaction_bytes(&self) -> u32 {
        self.max_transaction_bytes
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionPolicy {
    policy_version: PolicyVersion,
    fee_bound: FeeBound,
    rent_bound: RentBound,
    preview_ttl_millis: u32,
    max_transaction_bytes: u32,
}

impl TryFrom<RawPositionPolicy> for PositionPolicy {
    type Error = SafeError;

    fn try_from(raw: RawPositionPolicy) -> Result<Self, Self::Error> {
        if raw.policy_version != PolicyVersion(POSITION_POLICY_VERSION)
            || raw.preview_ttl_millis != PREVIEW_TTL_MILLIS as u32
            || raw.max_transaction_bytes != MAX_TRANSACTION_BYTES as u32
        {
            return Err(invalid("unsupported position policy version or limits"));
        }
        Self::new(raw.fee_bound, raw.rent_bound)
    }
}

fn rebuild_instruction(instruction: InstructionPlan) -> Result<InstructionPlan, SafeError> {
    let kind = instruction.kind();
    let program_id = instruction.program_id().clone();
    require_canonical_address(&program_id)?;
    if instruction.data().len() > MAX_TRANSACTION_BYTES {
        return Err(invalid("instruction data is too large"));
    }
    let mut accounts = Vec::with_capacity(instruction.accounts().len());
    for account in instruction.accounts() {
        let rebuilt = AccountMetaPlan::new(
            account.address().clone(),
            account.is_signer(),
            account.is_writable(),
        )?;
        require_canonical_address(rebuilt.address())?;
        accounts.push(rebuilt);
    }
    InstructionPlan::new(kind, program_id, accounts, instruction.data().to_vec())
}

data! {
    /// Complete v2 position plan: resolution, payer/signer, ordered
    /// instructions, rent, payouts, quote, risk and policy.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionPlan")]
    pub struct PositionPlan {
        schema_version: FormatVersion,
        scope: Scope,
        wallet: WalletAddress,
        payer: WalletAddress,
        signer: WalletAddress,
        market: AccountId,
        obligation: Option<AccountId>,
        reserve: AccountId,
        liquidity_mint: MintId,
        action: PositionAction,
        obligation_resolution: ObligationResolution,
        instructions: Vec<InstructionPlan>,
        compute_unit_limit: u32,
        rent: Vec<RentEstimate>,
        total_rent_lamports: u64,
        requires_ata_creation: bool,
        quote: PositionQuote,
        risk: PositionRisk,
        policy: PositionPolicy,
    }
}

impl PositionPlan {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        scope: Scope,
        wallet: WalletAddress,
        payer: WalletAddress,
        signer: WalletAddress,
        market: AccountId,
        obligation: Option<AccountId>,
        reserve: AccountId,
        liquidity_mint: MintId,
        action: PositionAction,
        obligation_resolution: ObligationResolution,
        instructions: Vec<InstructionPlan>,
        compute_unit_limit: u32,
        rent: Vec<RentEstimate>,
        requires_ata_creation: bool,
        quote: PositionQuote,
        risk: PositionRisk,
        policy: PositionPolicy,
    ) -> Result<Self, SafeError> {
        if scope.config_id.0.is_empty() {
            return Err(invalid("scope config id is required"));
        }
        if scope.network != Network::MainnetBeta {
            return Err(SafeError::new(
                SafeErrorCode::UnsupportedSource,
                "only mainnet-beta is supported",
            ));
        }
        if wallet != payer || wallet != signer {
            return Err(invalid("payer and signer must both equal the wallet"));
        }
        require_canonical_address(&market)?;
        require_canonical_address(&reserve)?;
        require_canonical_mint(&liquidity_mint)?;
        if let Some(obligation) = &obligation {
            require_canonical_address(obligation)?;
        }
        if instructions.is_empty() || compute_unit_limit == 0 {
            return Err(invalid("position plan is incomplete"));
        }
        let mut rebuilt_instructions = Vec::with_capacity(instructions.len());
        for instruction in instructions {
            rebuilt_instructions.push(rebuild_instruction(instruction)?);
        }

        let resolution = match obligation_resolution {
            ObligationResolution::UseExisting { address } => {
                require_canonical_address(&address)?;
                if obligation.as_ref() != Some(&address) {
                    return Err(invalid("existing obligation must match plan obligation"));
                }
                ObligationResolution::use_existing(address)?
            }
            ObligationResolution::CreateNew {
                pda,
                tag,
                id,
                create_user_metadata,
            } => {
                require_canonical_address(&pda)?;
                if obligation.as_ref() != Some(&pda) {
                    return Err(invalid("created obligation must match plan obligation"));
                }
                if !matches!(action, PositionAction::Deposit(_)) {
                    return Err(invalid("only deposit may create a Vanilla obligation"));
                }
                ObligationResolution::create_new(pda, tag, id, create_user_metadata)?
            }
        };

        let mut main_count = 0u32;
        let mut has_init_obligation = false;
        let mut has_init_metadata = false;
        let mut has_ata = false;
        let mut compute_budgets = 0u32;
        for instruction in &rebuilt_instructions {
            match instruction.kind() {
                InstructionKind::ComputeBudget => compute_budgets += 1,
                InstructionKind::InitUserMetadata => has_init_metadata = true,
                InstructionKind::InitObligation => has_init_obligation = true,
                InstructionKind::CreateAssociatedTokenAccount => has_ata = true,
                InstructionKind::RefreshReserve
                | InstructionKind::RefreshObligation
                | InstructionKind::RepayV2
                | InstructionKind::BorrowV2
                | InstructionKind::DepositCollateralV2
                | InstructionKind::WithdrawCollateralV2 => {}
            }
            let matches_action = matches!(
                (action, instruction.kind()),
                (
                    PositionAction::Deposit(_),
                    InstructionKind::DepositCollateralV2
                ) | (
                    PositionAction::Withdraw(_),
                    InstructionKind::WithdrawCollateralV2
                ) | (PositionAction::Repay(_), InstructionKind::RepayV2)
                    | (PositionAction::Borrow(_), InstructionKind::BorrowV2)
            );
            if matches_action {
                main_count += 1;
            } else if matches!(
                instruction.kind(),
                InstructionKind::DepositCollateralV2
                    | InstructionKind::WithdrawCollateralV2
                    | InstructionKind::RepayV2
                    | InstructionKind::BorrowV2
            ) {
                return Err(invalid("plan contains a mismatched main instruction"));
            }
        }
        if main_count != 1 {
            return Err(invalid("plan must contain exactly one main instruction"));
        }
        if compute_budgets > 1 {
            return Err(invalid(
                "plan may contain at most one compute budget instruction",
            ));
        }
        if has_ata != requires_ata_creation {
            return Err(invalid("ATA creation flag disagrees with instructions"));
        }
        match &resolution {
            ObligationResolution::UseExisting { .. } => {
                if has_init_obligation || has_init_metadata {
                    return Err(invalid(
                        "existing obligation plan must not initialize accounts",
                    ));
                }
            }
            ObligationResolution::CreateNew {
                create_user_metadata,
                ..
            } => {
                if !has_init_obligation {
                    return Err(invalid(
                        "new obligation plan must initialize the obligation",
                    ));
                }
                if has_init_metadata != *create_user_metadata {
                    return Err(invalid(
                        "user metadata flag disagrees with initialization instructions",
                    ));
                }
            }
        }

        let mut rebuilt_rent = Vec::with_capacity(rent.len());
        let mut total_rent_lamports: u64 = 0;
        for estimate in rent {
            let rebuilt =
                RentEstimate::new(estimate.lamports(), estimate.bytes(), estimate.slot())?;
            total_rent_lamports = total_rent_lamports
                .checked_add(rebuilt.lamports())
                .ok_or_else(|| invalid("total rent overflows"))?;
            rebuilt_rent.push(rebuilt);
        }
        if total_rent_lamports > policy.rent_bound().max_lamports() {
            return Err(invalid("total rent exceeds the policy bound"));
        }
        if !quote.matches_action(action) {
            return Err(invalid("quote variant does not match the action"));
        }
        if quote.fees().rent_lamports() != total_rent_lamports {
            return Err(invalid("quote rent must match the plan rent"));
        }

        Ok(Self {
            schema_version: FormatVersion::new(POSITION_PLAN_VERSION),
            scope,
            wallet,
            payer,
            signer,
            market,
            obligation,
            reserve,
            liquidity_mint,
            action,
            obligation_resolution: resolution,
            instructions: rebuilt_instructions,
            compute_unit_limit,
            rent: rebuilt_rent,
            total_rent_lamports,
            requires_ata_creation: requires_ata_creation,
            quote,
            risk,
            policy,
        })
    }

    pub fn schema_version(&self) -> &FormatVersion {
        &self.schema_version
    }

    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    pub fn wallet(&self) -> &WalletAddress {
        &self.wallet
    }

    pub fn payer(&self) -> &WalletAddress {
        &self.payer
    }

    pub fn signer(&self) -> &WalletAddress {
        &self.signer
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

    pub fn action(&self) -> PositionAction {
        self.action
    }

    pub fn obligation_resolution(&self) -> &ObligationResolution {
        &self.obligation_resolution
    }

    pub fn instructions(&self) -> &[InstructionPlan] {
        &self.instructions
    }

    pub fn compute_unit_limit(&self) -> u32 {
        self.compute_unit_limit
    }

    pub fn rent(&self) -> &[RentEstimate] {
        &self.rent
    }

    pub fn total_rent_lamports(&self) -> u64 {
        self.total_rent_lamports
    }

    pub fn requires_ata_creation(&self) -> bool {
        self.requires_ata_creation
    }

    pub fn quote(&self) -> &PositionQuote {
        &self.quote
    }

    pub fn risk(&self) -> &PositionRisk {
        &self.risk
    }

    pub fn policy(&self) -> PositionPolicy {
        self.policy
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionPlan {
    schema_version: FormatVersion,
    scope: Scope,
    wallet: WalletAddress,
    payer: WalletAddress,
    signer: WalletAddress,
    market: AccountId,
    obligation: Option<AccountId>,
    reserve: AccountId,
    liquidity_mint: MintId,
    action: PositionAction,
    obligation_resolution: ObligationResolution,
    instructions: Vec<InstructionPlan>,
    compute_unit_limit: u32,
    rent: Vec<RentEstimate>,
    total_rent_lamports: u64,
    requires_ata_creation: bool,
    quote: PositionQuote,
    risk: PositionRisk,
    policy: PositionPolicy,
}

impl TryFrom<RawPositionPlan> for PositionPlan {
    type Error = SafeError;

    fn try_from(raw: RawPositionPlan) -> Result<Self, Self::Error> {
        if raw.schema_version != FormatVersion::new(POSITION_PLAN_VERSION) {
            return Err(invalid("unsupported position plan version"));
        }
        let plan = Self::new(
            raw.scope,
            raw.wallet,
            raw.payer,
            raw.signer,
            raw.market,
            raw.obligation,
            raw.reserve,
            raw.liquidity_mint,
            raw.action,
            raw.obligation_resolution,
            raw.instructions,
            raw.compute_unit_limit,
            raw.rent,
            raw.requires_ata_creation,
            raw.quote,
            raw.risk,
            raw.policy,
        )?;
        if raw.total_rent_lamports != plan.total_rent_lamports {
            return Err(invalid("plan rent total does not match rent entries"));
        }
        Ok(plan)
    }
}

data! {
    /// Protocol-computed deposit quantities passed from KLend PlanDeposit to
    /// the write-transaction DepositCollateral admission. In-memory only; the
    /// value carries no judgement and is not persisted by `PlannedPosition`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct DepositCollateralFacts {
        requested_liquidity: u64,
        actual_liquidity: u64,
        minted_collateral: u64,
        source_balance_before: u64,
        source_balance_after: u64,
        previous_collateral: u64,
        resulting_collateral: u64,
        asset_market_value_sf: u128,
        has_existing_obligation: bool,
        creates_new_obligation: bool,
        new_collateral_market_value_sf: u128,
        min_net_value_sf: u128,
        old_total_bf_debt_sf: u128,
        old_deposited_value_sf: u128,
        new_total_deposited_sf: u128,
    }
}

impl DepositCollateralFacts {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        requested_liquidity: u64,
        actual_liquidity: u64,
        minted_collateral: u64,
        source_balance_before: u64,
        source_balance_after: u64,
        previous_collateral: u64,
        resulting_collateral: u64,
        asset_market_value_sf: u128,
        has_existing_obligation: bool,
        creates_new_obligation: bool,
        new_collateral_market_value_sf: u128,
        min_net_value_sf: u128,
        old_total_bf_debt_sf: u128,
        old_deposited_value_sf: u128,
        new_total_deposited_sf: u128,
    ) -> Result<Self, SafeError> {
        if actual_liquidity > requested_liquidity {
            return Err(invalid("actual deposit exceeds requested liquidity"));
        }
        if source_balance_after > source_balance_before {
            return Err(invalid("deposit source balance must not increase"));
        }
        let expected_resulting = previous_collateral
            .checked_add(minted_collateral)
            .ok_or_else(|| invalid("deposit collateral increment overflows"))?;
        if resulting_collateral != expected_resulting {
            return Err(invalid(
                "resulting collateral must equal previous collateral plus minted collateral",
            ));
        }
        if creates_new_obligation && has_existing_obligation {
            return Err(invalid(
                "deposit facts cannot both create and update an existing obligation",
            ));
        }
        Ok(Self {
            requested_liquidity,
            actual_liquidity,
            minted_collateral,
            source_balance_before,
            source_balance_after,
            previous_collateral,
            resulting_collateral,
            asset_market_value_sf,
            has_existing_obligation,
            creates_new_obligation,
            new_collateral_market_value_sf,
            min_net_value_sf,
            old_total_bf_debt_sf,
            old_deposited_value_sf,
            new_total_deposited_sf,
        })
    }

    pub fn requested_liquidity(&self) -> u64 {
        self.requested_liquidity
    }

    pub fn actual_liquidity(&self) -> u64 {
        self.actual_liquidity
    }

    pub fn minted_collateral(&self) -> u64 {
        self.minted_collateral
    }

    pub fn source_balance_before(&self) -> u64 {
        self.source_balance_before
    }

    pub fn source_balance_after(&self) -> u64 {
        self.source_balance_after
    }

    pub fn previous_collateral(&self) -> u64 {
        self.previous_collateral
    }

    pub fn resulting_collateral(&self) -> u64 {
        self.resulting_collateral
    }

    pub fn asset_market_value_sf(&self) -> u128 {
        self.asset_market_value_sf
    }

    pub fn has_existing_obligation(&self) -> bool {
        self.has_existing_obligation
    }

    pub fn creates_new_obligation(&self) -> bool {
        self.creates_new_obligation
    }

    pub fn new_collateral_market_value_sf(&self) -> u128 {
        self.new_collateral_market_value_sf
    }

    pub fn min_net_value_sf(&self) -> u128 {
        self.min_net_value_sf
    }

    pub fn old_total_bf_debt_sf(&self) -> u128 {
        self.old_total_bf_debt_sf
    }

    pub fn old_deposited_value_sf(&self) -> u128 {
        self.old_deposited_value_sf
    }

    pub fn new_total_deposited_sf(&self) -> u128 {
        self.new_total_deposited_sf
    }
}

data! {
    /// Protocol-computed withdrawal quantities passed from KLend PlanWithdrawal
    /// to the write-transaction WithdrawCollateral admission. In-memory only;
    /// the value carries no judgement and is not persisted by `PlannedPosition`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct WithdrawCollateralFacts {
        deposited_collateral: u64,
        actual_collateral: u64,
        expected_liquidity: u64,
        has_borrows: bool,
        deposited_value_sf: u128,
        deposit_market_value_sf: u128,
        allowed_borrow_value_sf: u128,
        borrow_factor_adjusted_debt_value_sf: u128,
        max_ltv_pct: u8,
        asset_market_value_sf: u128,
        new_collateral_market_value_sf: u128,
        new_total_deposited_sf: u128,
        new_unhealthy_borrow_value_sf: u128,
        borrowed_assets_market_value_sf: u128,
        min_net_value_sf: u128,
    }
}

impl WithdrawCollateralFacts {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        deposited_collateral: u64,
        actual_collateral: u64,
        expected_liquidity: u64,
        has_borrows: bool,
        deposited_value_sf: u128,
        deposit_market_value_sf: u128,
        allowed_borrow_value_sf: u128,
        borrow_factor_adjusted_debt_value_sf: u128,
        max_ltv_pct: u8,
        asset_market_value_sf: u128,
        new_collateral_market_value_sf: u128,
        new_total_deposited_sf: u128,
        new_unhealthy_borrow_value_sf: u128,
        borrowed_assets_market_value_sf: u128,
        min_net_value_sf: u128,
    ) -> Result<Self, SafeError> {
        if actual_collateral > deposited_collateral {
            return Err(invalid("actual withdrawal exceeds deposited collateral"));
        }
        if new_collateral_market_value_sf > deposit_market_value_sf {
            return Err(invalid(
                "remaining collateral market value exceeds target deposit value",
            ));
        }
        if new_total_deposited_sf > deposited_value_sf {
            return Err(invalid(
                "remaining deposited value exceeds obligation deposited value",
            ));
        }
        Ok(Self {
            deposited_collateral,
            actual_collateral,
            expected_liquidity,
            has_borrows,
            deposited_value_sf,
            deposit_market_value_sf,
            allowed_borrow_value_sf,
            borrow_factor_adjusted_debt_value_sf,
            max_ltv_pct,
            asset_market_value_sf,
            new_collateral_market_value_sf,
            new_total_deposited_sf,
            new_unhealthy_borrow_value_sf,
            borrowed_assets_market_value_sf,
            min_net_value_sf,
        })
    }

    pub fn deposited_collateral(&self) -> u64 {
        self.deposited_collateral
    }

    pub fn actual_collateral(&self) -> u64 {
        self.actual_collateral
    }

    pub fn expected_liquidity(&self) -> u64 {
        self.expected_liquidity
    }

    pub fn has_borrows(&self) -> bool {
        self.has_borrows
    }

    pub fn deposited_value_sf(&self) -> u128 {
        self.deposited_value_sf
    }

    pub fn deposit_market_value_sf(&self) -> u128 {
        self.deposit_market_value_sf
    }

    pub fn allowed_borrow_value_sf(&self) -> u128 {
        self.allowed_borrow_value_sf
    }

    pub fn borrow_factor_adjusted_debt_value_sf(&self) -> u128 {
        self.borrow_factor_adjusted_debt_value_sf
    }

    pub fn max_ltv_pct(&self) -> u8 {
        self.max_ltv_pct
    }

    pub fn asset_market_value_sf(&self) -> u128 {
        self.asset_market_value_sf
    }

    pub fn new_collateral_market_value_sf(&self) -> u128 {
        self.new_collateral_market_value_sf
    }

    pub fn new_total_deposited_sf(&self) -> u128 {
        self.new_total_deposited_sf
    }

    pub fn new_unhealthy_borrow_value_sf(&self) -> u128 {
        self.new_unhealthy_borrow_value_sf
    }

    pub fn borrowed_assets_market_value_sf(&self) -> u128 {
        self.borrowed_assets_market_value_sf
    }

    pub fn min_net_value_sf(&self) -> u128 {
        self.min_net_value_sf
    }
}

data! {
    /// Protocol-computed repayment quantities passed from KLend PlanRepayment
    /// to the write-transaction Repay admission. In-memory only; the value
    /// carries no judgement and is not persisted by `PlannedPosition`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct RepayFacts {
        requested_cap: u64,
        debt_before_sf: u128,
        penalty: u64,
        source_balance_before: u64,
        total_deposited_sf: u128,
        previous_total_bf_debt_sf: u128,
        settled_asset_market_value_sf: u128,
        settled_asset_bf_debt_sf: u128,
        borrowed_assets_market_value_sf: u128,
        new_liquidity_asset_mv_sf: u128,
        min_net_value_sf: u128,
    }
}

impl RepayFacts {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        requested_cap: u64,
        debt_before_sf: u128,
        penalty: u64,
        source_balance_before: u64,
        total_deposited_sf: u128,
        previous_total_bf_debt_sf: u128,
        settled_asset_market_value_sf: u128,
        settled_asset_bf_debt_sf: u128,
        borrowed_assets_market_value_sf: u128,
        new_liquidity_asset_mv_sf: u128,
        min_net_value_sf: u128,
    ) -> Result<Self, SafeError> {
        validate_explicit_amount(requested_cap)?;
        if debt_before_sf == 0 && penalty != 0 {
            return Err(invalid("repay facts without debt must have zero penalty"));
        }
        if settled_asset_market_value_sf > borrowed_assets_market_value_sf {
            return Err(invalid(
                "settled debt market value exceeds borrowed assets market value",
            ));
        }
        Ok(Self {
            requested_cap,
            debt_before_sf,
            penalty,
            source_balance_before,
            total_deposited_sf,
            previous_total_bf_debt_sf,
            settled_asset_market_value_sf,
            settled_asset_bf_debt_sf,
            borrowed_assets_market_value_sf,
            new_liquidity_asset_mv_sf,
            min_net_value_sf,
        })
    }

    pub fn requested_cap(&self) -> u64 {
        self.requested_cap
    }

    pub fn debt_before_sf(&self) -> u128 {
        self.debt_before_sf
    }

    pub fn penalty(&self) -> u64 {
        self.penalty
    }

    pub fn source_balance_before(&self) -> u64 {
        self.source_balance_before
    }

    pub fn total_deposited_sf(&self) -> u128 {
        self.total_deposited_sf
    }

    pub fn previous_total_bf_debt_sf(&self) -> u128 {
        self.previous_total_bf_debt_sf
    }

    pub fn settled_asset_market_value_sf(&self) -> u128 {
        self.settled_asset_market_value_sf
    }

    pub fn settled_asset_bf_debt_sf(&self) -> u128 {
        self.settled_asset_bf_debt_sf
    }

    pub fn borrowed_assets_market_value_sf(&self) -> u128 {
        self.borrowed_assets_market_value_sf
    }

    pub fn new_liquidity_asset_mv_sf(&self) -> u128 {
        self.new_liquidity_asset_mv_sf
    }

    pub fn min_net_value_sf(&self) -> u128 {
        self.min_net_value_sf
    }
}

data! {
    /// Protocol-computed borrow quantities and configuration facts passed from
    /// KLend PlanBorrow to the write-transaction Borrow admission. In-memory
    /// only; the value carries no judgement and is not persisted by
    /// `PlannedPosition`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct BorrowFacts {
        requested_net_liquidity: u64,
        origination_fee_sf: u64,
        referral_fee_bps: u16,
        has_referrer: bool,
        min_liquidity: u64,
        max_liquidity: u64,
        has_existing_collateral: bool,
        new_borrow_target: bool,
        borrow_slot_available: bool,
        asset_market_value_sf: u128,
        borrow_factor_sf: u128,
        allowed_borrow_value_sf: u128,
        borrow_factor_adjusted_debt_value_sf: u128,
        deposited_value_sf: u128,
        unhealthy_borrow_value_sf: u128,
        new_total_bf_debt_sf: u128,
        new_total_no_bf_debt_sf: u128,
        new_liquidity_asset_mv_sf: u128,
        min_net_value_sf: u128,
    }
}

impl BorrowFacts {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        requested_net_liquidity: u64,
        origination_fee_sf: u64,
        referral_fee_bps: u16,
        has_referrer: bool,
        min_liquidity: u64,
        max_liquidity: u64,
        has_existing_collateral: bool,
        new_borrow_target: bool,
        borrow_slot_available: bool,
        asset_market_value_sf: u128,
        borrow_factor_sf: u128,
        allowed_borrow_value_sf: u128,
        borrow_factor_adjusted_debt_value_sf: u128,
        deposited_value_sf: u128,
        unhealthy_borrow_value_sf: u128,
        new_total_bf_debt_sf: u128,
        new_total_no_bf_debt_sf: u128,
        new_liquidity_asset_mv_sf: u128,
        min_net_value_sf: u128,
    ) -> Result<Self, SafeError> {
        validate_explicit_amount(requested_net_liquidity)?;
        if min_liquidity > max_liquidity {
            return Err(invalid("borrow facts quote bounds are inverted"));
        }
        Ok(Self {
            requested_net_liquidity,
            origination_fee_sf,
            referral_fee_bps,
            has_referrer,
            min_liquidity,
            max_liquidity,
            has_existing_collateral,
            new_borrow_target,
            borrow_slot_available,
            asset_market_value_sf,
            borrow_factor_sf,
            allowed_borrow_value_sf,
            borrow_factor_adjusted_debt_value_sf,
            deposited_value_sf,
            unhealthy_borrow_value_sf,
            new_total_bf_debt_sf,
            new_total_no_bf_debt_sf,
            new_liquidity_asset_mv_sf,
            min_net_value_sf,
        })
    }

    pub fn requested_net_liquidity(&self) -> u64 {
        self.requested_net_liquidity
    }

    pub fn origination_fee_sf(&self) -> u64 {
        self.origination_fee_sf
    }

    pub fn referral_fee_bps(&self) -> u16 {
        self.referral_fee_bps
    }

    pub fn has_referrer(&self) -> bool {
        self.has_referrer
    }

    pub fn min_liquidity(&self) -> u64 {
        self.min_liquidity
    }

    pub fn max_liquidity(&self) -> u64 {
        self.max_liquidity
    }

    pub fn has_existing_collateral(&self) -> bool {
        self.has_existing_collateral
    }

    pub fn new_borrow_target(&self) -> bool {
        self.new_borrow_target
    }

    pub fn borrow_slot_available(&self) -> bool {
        self.borrow_slot_available
    }

    pub fn asset_market_value_sf(&self) -> u128 {
        self.asset_market_value_sf
    }

    pub fn borrow_factor_sf(&self) -> u128 {
        self.borrow_factor_sf
    }

    pub fn allowed_borrow_value_sf(&self) -> u128 {
        self.allowed_borrow_value_sf
    }

    pub fn borrow_factor_adjusted_debt_value_sf(&self) -> u128 {
        self.borrow_factor_adjusted_debt_value_sf
    }

    pub fn deposited_value_sf(&self) -> u128 {
        self.deposited_value_sf
    }

    pub fn unhealthy_borrow_value_sf(&self) -> u128 {
        self.unhealthy_borrow_value_sf
    }

    pub fn new_total_bf_debt_sf(&self) -> u128 {
        self.new_total_bf_debt_sf
    }

    pub fn new_total_no_bf_debt_sf(&self) -> u128 {
        self.new_total_no_bf_debt_sf
    }

    pub fn new_liquidity_asset_mv_sf(&self) -> u128 {
        self.new_liquidity_asset_mv_sf
    }

    pub fn min_net_value_sf(&self) -> u128 {
        self.min_net_value_sf
    }
}

data! {
    /// Checked planning answer: the existing position plan plus the explicit
    /// per-round usage ceiling. A bare `PositionPlan` never upgrades itself to
    /// an authorized plan; the ceiling must be supplied and cannot be
    /// deserialized from JSON.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct PlannedPosition {
        plan: PositionPlan,
        usage: PositionPlanUsage,
        #[serde(skip)]
        deposit_facts: Option<DepositCollateralFacts>,
        #[serde(skip)]
        withdraw_facts: Option<WithdrawCollateralFacts>,
        #[serde(skip)]
        repay_facts: Option<RepayFacts>,
        #[serde(skip)]
        borrow_facts: Option<BorrowFacts>,
    }
}

impl PlannedPosition {
    pub fn new(plan: PositionPlan, usage: PositionPlanUsage) -> Self {
        Self {
            plan,
            usage,
            deposit_facts: None,
            withdraw_facts: None,
            repay_facts: None,
            borrow_facts: None,
        }
    }

    pub fn with_deposit_facts(
        plan: PositionPlan,
        usage: PositionPlanUsage,
        deposit_facts: DepositCollateralFacts,
    ) -> Self {
        Self {
            plan,
            usage,
            deposit_facts: Some(deposit_facts),
            withdraw_facts: None,
            repay_facts: None,
            borrow_facts: None,
        }
    }

    pub fn with_withdraw_facts(
        plan: PositionPlan,
        usage: PositionPlanUsage,
        withdraw_facts: WithdrawCollateralFacts,
    ) -> Self {
        Self {
            plan,
            usage,
            deposit_facts: None,
            withdraw_facts: Some(withdraw_facts),
            repay_facts: None,
            borrow_facts: None,
        }
    }

    pub fn with_repay_facts(
        plan: PositionPlan,
        usage: PositionPlanUsage,
        repay_facts: RepayFacts,
    ) -> Self {
        Self {
            plan,
            usage,
            deposit_facts: None,
            withdraw_facts: None,
            repay_facts: Some(repay_facts),
            borrow_facts: None,
        }
    }

    pub fn with_borrow_facts(
        plan: PositionPlan,
        usage: PositionPlanUsage,
        borrow_facts: BorrowFacts,
    ) -> Self {
        Self {
            plan,
            usage,
            deposit_facts: None,
            withdraw_facts: None,
            repay_facts: None,
            borrow_facts: Some(borrow_facts),
        }
    }

    pub fn plan(&self) -> &PositionPlan {
        &self.plan
    }

    pub fn usage(&self) -> PositionPlanUsage {
        self.usage
    }

    pub fn deposit_facts(&self) -> Option<&DepositCollateralFacts> {
        self.deposit_facts.as_ref()
    }

    pub fn withdraw_facts(&self) -> Option<&WithdrawCollateralFacts> {
        self.withdraw_facts.as_ref()
    }

    pub fn repay_facts(&self) -> Option<&RepayFacts> {
        self.repay_facts.as_ref()
    }

    pub fn borrow_facts(&self) -> Option<&BorrowFacts> {
        self.borrow_facts.as_ref()
    }
}

impl<'de> Deserialize<'de> for PlannedPosition {
    fn deserialize<D: Deserializer<'de>>(_deserializer: D) -> Result<Self, D::Error> {
        Err(<D::Error as serde::de::Error>::custom(
            "planned positions are built in-process and cannot be forged through JSON",
        ))
    }
}

data! {
    /// Single planning input: the bound request, the same observed snapshot and
    /// explicit oracle evidence (`NoExternalDecode` or this round's complete
    /// `OracleDecodeAnswer`). There is no default or absent answer state, and
    /// decoded facts must match the snapshot batch slot B.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct PositionPlanningInput {
        request: PositionRequest,
        snapshot: PositionSnapshot,
        oracle: OraclePlanEvidence,
    }
}

impl PositionPlanningInput {
    pub fn new(
        request: PositionRequest,
        snapshot: PositionSnapshot,
        oracle: OraclePlanEvidence,
    ) -> Result<Self, SafeError> {
        if request.scope() != snapshot.scope() {
            return Err(invalid("planning request scope disagrees with snapshot"));
        }
        match request.wallet() {
            Some(wallet) if wallet == snapshot.wallet() => {}
            _ => return Err(invalid("planning request wallet disagrees with snapshot")),
        }
        if request.market() != snapshot.market() {
            return Err(invalid("planning request market disagrees with snapshot"));
        }
        if request.reserve() != snapshot.target_reserve() {
            return Err(invalid("planning request reserve disagrees with snapshot"));
        }
        if let Some(obligation) = request.obligation() {
            if snapshot.obligation() != Some(obligation) {
                return Err(invalid(
                    "planning request obligation disagrees with snapshot",
                ));
            }
        }
        if let OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(facts)) = &oracle {
            if facts.network() != snapshot.chain().network()
                || facts.batch_slot() != snapshot.batch().slot()
            {
                return Err(invalid(
                    "oracle facts batch disagrees with snapshot batch slot",
                ));
            }
        }
        Ok(Self {
            request,
            snapshot,
            oracle,
        })
    }

    pub fn request(&self) -> &PositionRequest {
        &self.request
    }

    pub fn snapshot(&self) -> &PositionSnapshot {
        &self.snapshot
    }

    pub fn oracle(&self) -> &OraclePlanEvidence {
        &self.oracle
    }
}

impl<'de> Deserialize<'de> for PositionPlanningInput {
    fn deserialize<D: Deserializer<'de>>(_deserializer: D) -> Result<Self, D::Error> {
        Err(<D::Error as serde::de::Error>::custom(
            "position planning inputs are built in-process from bound evidence",
        ))
    }
}

data! {
    /// One required simulated account difference.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawSimulatedAccountDiff")]
    pub struct SimulatedAccountDiff {
        address: AccountId,
        owner: AccountId,
        lamports_before: u64,
        lamports_after: u64,
        data_before: Vec<u8>,
        data_after: Vec<u8>,
    }
}

impl SimulatedAccountDiff {
    pub fn new(
        address: AccountId,
        owner: AccountId,
        lamports_before: u64,
        lamports_after: u64,
        data_before: Vec<u8>,
        data_after: Vec<u8>,
    ) -> Result<Self, SafeError> {
        require_canonical_address(&address)?;
        require_canonical_address(&owner)?;
        if data_before.len() > MAX_ACCOUNT_DATA_BYTES || data_after.len() > MAX_ACCOUNT_DATA_BYTES {
            return Err(invalid("simulated account data exceeds supported size"));
        }
        Ok(Self {
            address,
            owner,
            lamports_before,
            lamports_after,
            data_before,
            data_after,
        })
    }

    pub fn address(&self) -> &AccountId {
        &self.address
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    pub fn lamports_before(&self) -> u64 {
        self.lamports_before
    }

    pub fn lamports_after(&self) -> u64 {
        self.lamports_after
    }

    pub fn data_before(&self) -> &[u8] {
        &self.data_before
    }

    pub fn data_after(&self) -> &[u8] {
        &self.data_after
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSimulatedAccountDiff {
    address: AccountId,
    owner: AccountId,
    lamports_before: u64,
    lamports_after: u64,
    data_before: Vec<u8>,
    data_after: Vec<u8>,
}

impl TryFrom<RawSimulatedAccountDiff> for SimulatedAccountDiff {
    type Error = SafeError;

    fn try_from(raw: RawSimulatedAccountDiff) -> Result<Self, Self::Error> {
        Self::new(
            raw.address,
            raw.owner,
            raw.lamports_before,
            raw.lamports_after,
            raw.data_before,
            raw.data_after,
        )
    }
}

data! {
    /// Simulation receipt binding the exact message, digest, slot, outcome and
    /// required simulated account differences.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawSimulationReceipt")]
    pub struct SimulationReceipt {
        message: UnsignedMessage,
        message_digest: MessageDigest,
        slot: Slot,
        outcome: SimulationOutcome,
        account_diffs: Vec<SimulatedAccountDiff>,
    }
}

impl SimulationReceipt {
    pub fn new(
        message: UnsignedMessage,
        message_digest: MessageDigest,
        slot: Slot,
        outcome: SimulationOutcome,
        account_diffs: Vec<SimulatedAccountDiff>,
    ) -> Result<Self, SafeError> {
        let mut seen = std::collections::BTreeSet::new();
        for diff in &account_diffs {
            if !seen.insert(diff.address().clone()) {
                return Err(invalid(
                    "simulation receipt contains duplicate account diffs",
                ));
            }
        }
        Ok(Self {
            message,
            message_digest,
            slot,
            outcome,
            account_diffs,
        })
    }

    pub fn message(&self) -> &UnsignedMessage {
        &self.message
    }

    pub fn message_digest(&self) -> MessageDigest {
        self.message_digest
    }

    pub fn slot(&self) -> Slot {
        self.slot
    }

    pub fn outcome(&self) -> &SimulationOutcome {
        &self.outcome
    }

    pub fn account_diffs(&self) -> &[SimulatedAccountDiff] {
        &self.account_diffs
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSimulationReceipt {
    message: UnsignedMessage,
    message_digest: MessageDigest,
    slot: Slot,
    outcome: SimulationOutcome,
    account_diffs: Vec<SimulatedAccountDiff>,
}

impl TryFrom<RawSimulationReceipt> for SimulationReceipt {
    type Error = SafeError;

    fn try_from(raw: RawSimulationReceipt) -> Result<Self, Self::Error> {
        Self::new(
            raw.message,
            raw.message_digest,
            raw.slot,
            raw.outcome,
            raw.account_diffs,
        )
    }
}

data! {
    /// One-time preview state. Transitions are decided by the component layer.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum PreviewState {
        Available,
        Claimed {
            claimed_at: Timestamp,
        },
        SignedVerified {
            signature: SignatureBytes,
            signed_at: Timestamp,
        },
        Frozen {
            signature: SignatureBytes,
            frozen_at: Timestamp,
        },
        Submitted {
            signature: SignatureBytes,
            submitted_at: Timestamp,
        },
        Confirmed {
            signature: SignatureBytes,
            slot: Slot,
            confirmed_at: Timestamp,
        },
        Failed {
            signature: Option<SignatureBytes>,
            failed_at: Timestamp,
        },
        Unknown {
            signature: Option<SignatureBytes>,
            observed_at: Timestamp,
        },
    }
}

data! {
    /// Locally persisted v2 preview record. It contains public canonical
    /// payload bytes and never key material or a complete signed transaction.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPreviewRecord")]
    pub struct PreviewRecord {
        schema_version: FormatVersion,
        digest: ConfirmationDigest,
        canonical_payload: Vec<u8>,
        nonce: String,
        issued_at: Timestamp,
        expires_at: Timestamp,
        revision: Revision,
        state: PreviewState,
    }
}

impl PreviewRecord {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        digest: ConfirmationDigest,
        canonical_payload: Vec<u8>,
        nonce: impl Into<String>,
        issued_at: Timestamp,
        expires_at: Timestamp,
        revision: Revision,
        state: PreviewState,
    ) -> Result<Self, SafeError> {
        let nonce = nonce.into();
        if nonce.is_empty()
            || nonce.len() > 128
            || !nonce
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err(invalid("preview nonce is invalid"));
        }
        if canonical_payload.is_empty() || canonical_payload.len() > MAX_PREVIEW_PAYLOAD_BYTES {
            return Err(invalid("preview payload size is out of range"));
        }
        if issued_at.as_millis() < 0 {
            return Err(invalid("preview issue time must not be negative"));
        }
        let expected_expiry = issued_at
            .as_millis()
            .checked_add(PREVIEW_TTL_MILLIS)
            .ok_or_else(|| invalid("preview expiry overflows"))?;
        if expires_at.as_millis() != expected_expiry {
            return Err(invalid(
                "preview expiry must equal issue time plus 300000 ms",
            ));
        }
        Ok(Self {
            schema_version: FormatVersion::new(POSITION_PREVIEW_SCHEMA_VERSION),
            digest,
            canonical_payload,
            nonce,
            issued_at,
            expires_at,
            revision,
            state,
        })
    }

    pub fn schema_version(&self) -> &FormatVersion {
        &self.schema_version
    }

    pub fn digest(&self) -> ConfirmationDigest {
        self.digest
    }

    pub fn canonical_payload(&self) -> &[u8] {
        &self.canonical_payload
    }

    pub fn nonce(&self) -> &str {
        &self.nonce
    }

    pub fn issued_at(&self) -> Timestamp {
        self.issued_at
    }

    pub fn expires_at(&self) -> Timestamp {
        self.expires_at
    }

    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn state(&self) -> &PreviewState {
        &self.state
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPreviewRecord {
    schema_version: FormatVersion,
    digest: ConfirmationDigest,
    canonical_payload: Vec<u8>,
    nonce: String,
    issued_at: Timestamp,
    expires_at: Timestamp,
    revision: Revision,
    state: PreviewState,
}

impl TryFrom<RawPreviewRecord> for PreviewRecord {
    type Error = SafeError;

    fn try_from(raw: RawPreviewRecord) -> Result<Self, Self::Error> {
        if raw.schema_version != FormatVersion::new(POSITION_PREVIEW_SCHEMA_VERSION) {
            return Err(invalid("unsupported preview record version"));
        }
        Self::new(
            raw.digest,
            raw.canonical_payload,
            raw.nonce,
            raw.issued_at,
            raw.expires_at,
            raw.revision,
            raw.state,
        )
    }
}

data! {
    /// Stage at which a fixed position error occurred.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum PositionStage {
        Parse,
        Read,
        Resolve,
        Plan,
        Compile,
        Simulate,
        Preview,
        Execute,
        Sign,
        Submit,
        Confirm,
        Project,
    }
}

impl PositionStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            PositionStage::Parse => "parse",
            PositionStage::Read => "read",
            PositionStage::Resolve => "resolve",
            PositionStage::Plan => "plan",
            PositionStage::Compile => "compile",
            PositionStage::Simulate => "simulate",
            PositionStage::Preview => "preview",
            PositionStage::Execute => "execute",
            PositionStage::Sign => "sign",
            PositionStage::Submit => "submit",
            PositionStage::Confirm => "confirm",
            PositionStage::Project => "project",
        }
    }
}

data! {
    /// Fixed position error code: a named wrapper for legacy write codes plus
    /// the position-specific codes.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum PositionError {
        Write { code: WriteErrorCode },
        ExecutionDisabled,
        InvalidRpcUrl,
        SnapshotIncomplete,
        UnsupportedConfiguration,
        PriceInvalid,
        NoDebt,
        RepayExceedsDebt,
        RepayCapExceeded,
        BorrowTooSmall,
        BorrowLimitExceeded,
        BorrowDisabled,
        FeeUnavailable,
        FeeExceeded,
        PreviewUnavailable,
        PreviewConsumed,
        InvalidSignature,
    }
}

impl PositionError {
    pub const fn from_write(code: WriteErrorCode) -> Self {
        PositionError::Write { code }
    }

    pub const fn code(self) -> &'static str {
        match self {
            PositionError::Write { code } => code.as_str(),
            PositionError::ExecutionDisabled => "ExecutionDisabled",
            PositionError::InvalidRpcUrl => "InvalidRpcUrl",
            PositionError::SnapshotIncomplete => "SnapshotIncomplete",
            PositionError::UnsupportedConfiguration => "UnsupportedConfiguration",
            PositionError::PriceInvalid => "PriceInvalid",
            PositionError::NoDebt => "NoDebt",
            PositionError::RepayExceedsDebt => "RepayExceedsDebt",
            PositionError::RepayCapExceeded => "RepayCapExceeded",
            PositionError::BorrowTooSmall => "BorrowTooSmall",
            PositionError::BorrowLimitExceeded => "BorrowLimitExceeded",
            PositionError::BorrowDisabled => "BorrowDisabled",
            PositionError::FeeUnavailable => "FeeUnavailable",
            PositionError::FeeExceeded => "FeeExceeded",
            PositionError::PreviewUnavailable => "PreviewUnavailable",
            PositionError::PreviewConsumed => "PreviewConsumed",
            PositionError::InvalidSignature => "InvalidSignature",
        }
    }

    pub const fn stage(self) -> PositionStage {
        match self {
            PositionError::Write { code } => match code {
                WriteErrorCode::InvalidAmount
                | WriteErrorCode::AmountOutOfBounds
                | WriteErrorCode::UnsupportedOperation => PositionStage::Parse,
                WriteErrorCode::UnsupportedNetwork
                | WriteErrorCode::ObligationDiscoveryIncomplete
                | WriteErrorCode::ObligationNotFound
                | WriteErrorCode::MultipleObligationsInMarket => PositionStage::Resolve,
                WriteErrorCode::SimulationFailed => PositionStage::Simulate,
                WriteErrorCode::ConfirmationRequired
                | WriteErrorCode::ConfirmationDigestMismatch
                | WriteErrorCode::ConfirmationExpired => PositionStage::Preview,
                WriteErrorCode::SignerUnavailable
                | WriteErrorCode::SignerIdentityMismatch
                | WriteErrorCode::SignerDenied
                | WriteErrorCode::SignerLocked
                | WriteErrorCode::SignerProviderUnsupported
                | WriteErrorCode::HardwareSignerUnavailable
                | WriteErrorCode::UnlockFailed
                | WriteErrorCode::TooManyUnlockAttempts
                | WriteErrorCode::WrongPassphrase
                | WriteErrorCode::KeyUnreadable
                | WriteErrorCode::KeyPermissionRejected
                | WriteErrorCode::OpenSslUnavailable
                | WriteErrorCode::OpenSslUnsupported => PositionStage::Sign,
                WriteErrorCode::SubmitRejected
                | WriteErrorCode::SubmitUnknown
                | WriteErrorCode::NotConfirmed
                | WriteErrorCode::BlockhashExpired
                | WriteErrorCode::ExpiredBeforeBroadcast => PositionStage::Submit,
                WriteErrorCode::TransactionTooLarge => PositionStage::Compile,
                _ => PositionStage::Plan,
            },
            PositionError::ExecutionDisabled => PositionStage::Execute,
            PositionError::InvalidRpcUrl => PositionStage::Read,
            PositionError::SnapshotIncomplete => PositionStage::Read,
            PositionError::UnsupportedConfiguration => PositionStage::Read,
            PositionError::PriceInvalid => PositionStage::Read,
            PositionError::NoDebt
            | PositionError::RepayExceedsDebt
            | PositionError::RepayCapExceeded
            | PositionError::BorrowTooSmall
            | PositionError::BorrowLimitExceeded
            | PositionError::BorrowDisabled => PositionStage::Plan,
            PositionError::FeeUnavailable | PositionError::FeeExceeded => PositionStage::Simulate,
            PositionError::PreviewUnavailable | PositionError::PreviewConsumed => {
                PositionStage::Preview
            }
            PositionError::InvalidSignature => PositionStage::Sign,
        }
    }

    pub const fn retryable(self) -> bool {
        match self {
            PositionError::Write { code } => matches!(
                code,
                WriteErrorCode::SubmitUnknown
                    | WriteErrorCode::SimulationFailed
                    | WriteErrorCode::ObligationDiscoveryIncomplete
            ),
            PositionError::SnapshotIncomplete
            | PositionError::FeeUnavailable
            | PositionError::PreviewUnavailable
            | PositionError::InvalidRpcUrl => true,
            _ => false,
        }
    }

    pub const fn next_action(self) -> &'static str {
        match self.stage() {
            PositionStage::Parse => "Fix the command arguments and retry.",
            PositionStage::Read => "Check the single RPC endpoint and snapshot, then retry.",
            PositionStage::Resolve => "Resolve the wallet obligation explicitly and retry.",
            PositionStage::Plan => "Adjust the requested amount or position and preview again.",
            PositionStage::Compile => "Re-plan the transaction within the size limit.",
            PositionStage::Simulate => "Resolve the simulation failure and preview again.",
            PositionStage::Preview => "Run a fresh simulation preview and confirm its digest.",
            PositionStage::Execute => "Execution is disabled until explicitly authorized.",
            PositionStage::Sign => "Check the independent signer identity and retry.",
            PositionStage::Submit => "Check the stored signature status before deciding.",
            PositionStage::Confirm => "Inspect the transaction status before deciding.",
            PositionStage::Project => "Re-run the command to produce a fresh report.",
        }
    }
}

impl fmt::Display for PositionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl Serialize for PositionError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.code())
    }
}

impl<'de> Deserialize<'de> for PositionError {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        let code = match raw.as_str() {
            "ExecutionDisabled" => PositionError::ExecutionDisabled,
            "InvalidRpcUrl" => PositionError::InvalidRpcUrl,
            "SnapshotIncomplete" => PositionError::SnapshotIncomplete,
            "UnsupportedConfiguration" => PositionError::UnsupportedConfiguration,
            "PriceInvalid" => PositionError::PriceInvalid,
            "NoDebt" => PositionError::NoDebt,
            "RepayExceedsDebt" => PositionError::RepayExceedsDebt,
            "RepayCapExceeded" => PositionError::RepayCapExceeded,
            "BorrowTooSmall" => PositionError::BorrowTooSmall,
            "BorrowLimitExceeded" => PositionError::BorrowLimitExceeded,
            "BorrowDisabled" => PositionError::BorrowDisabled,
            "FeeUnavailable" => PositionError::FeeUnavailable,
            "FeeExceeded" => PositionError::FeeExceeded,
            "PreviewUnavailable" => PositionError::PreviewUnavailable,
            "PreviewConsumed" => PositionError::PreviewConsumed,
            "InvalidSignature" => PositionError::InvalidSignature,
            other => WriteErrorCode::from_code_str(other)
                .map(PositionError::from_write)
                .ok_or_else(|| serde::de::Error::custom("unknown position error code"))?,
        };
        Ok(code)
    }
}

data! {
    /// Typed task result: completed value or one fixed-code position failure
    /// carrying its stage and retryability. No field-text parsing is needed to
    /// recover the code.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub enum PositionTaskResult<T> {
        Completed(T),
        Failed(PositionFailure),
    }
}

impl<T> PositionTaskResult<T> {
    pub const fn is_completed(&self) -> bool {
        matches!(self, PositionTaskResult::Completed(_))
    }

    pub fn completed(self) -> Option<T> {
        match self {
            PositionTaskResult::Completed(value) => Some(value),
            PositionTaskResult::Failed(_) => None,
        }
    }

    pub const fn failure(&self) -> Option<PositionFailure> {
        match self {
            PositionTaskResult::Completed(_) => None,
            PositionTaskResult::Failed(failure) => Some(*failure),
        }
    }

    pub fn from_result(result: Result<T, PositionError>) -> Self {
        match result {
            Ok(value) => PositionTaskResult::Completed(value),
            Err(error) => PositionTaskResult::Failed(PositionFailure::new(error)),
        }
    }
}

data! {
    /// Fixed typed position failure carrying the stage and retry flag derived
    /// from the code. Deserialization rejects any stage/retry disagreement.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionFailure")]
    pub struct PositionFailure {
        error: PositionError,
        stage: PositionStage,
        retryable: bool,
    }
}

impl PositionFailure {
    pub const fn new(error: PositionError) -> Self {
        Self {
            error,
            stage: error.stage(),
            retryable: error.retryable(),
        }
    }

    pub const fn from_write(code: WriteErrorCode) -> Self {
        Self::new(PositionError::from_write(code))
    }

    pub const fn error(&self) -> PositionError {
        self.error
    }

    pub const fn code(&self) -> &'static str {
        self.error.code()
    }

    pub const fn stage(&self) -> PositionStage {
        self.stage
    }

    pub const fn retryable(&self) -> bool {
        self.retryable
    }

    pub const fn next_action(&self) -> &'static str {
        self.error.next_action()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionFailure {
    error: PositionError,
    stage: PositionStage,
    retryable: bool,
}

impl TryFrom<RawPositionFailure> for PositionFailure {
    type Error = SafeError;

    fn try_from(raw: RawPositionFailure) -> Result<Self, Self::Error> {
        let failure = Self::new(raw.error);
        if raw.stage != failure.stage || raw.retryable != failure.retryable {
            return Err(invalid(
                "position failure stage or retry flag disagrees with its code",
            ));
        }
        Ok(failure)
    }
}

data! {
    /// Fixed reason for an optional report field left null.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionFieldReason")]
    pub struct PositionFieldReason {
        field: String,
        reason: String,
    }
}

impl PositionFieldReason {
    pub fn new(field: impl Into<String>, reason: impl Into<String>) -> Result<Self, SafeError> {
        let field = field.into();
        let reason = reason.into();
        if field.is_empty() || reason.is_empty() {
            return Err(invalid("field reason must name a field and reason"));
        }
        Ok(Self { field, reason })
    }

    pub fn field(&self) -> &str {
        &self.field
    }

    pub fn reason(&self) -> &str {
        &self.reason
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionFieldReason {
    field: String,
    reason: String,
}

impl TryFrom<RawPositionFieldReason> for PositionFieldReason {
    type Error = SafeError;

    fn try_from(raw: RawPositionFieldReason) -> Result<Self, Self::Error> {
        Self::new(raw.field, raw.reason)
    }
}

data! {
    /// Frozen compiled/execution handle reusing the shared unsigned message and
    /// signed transaction shapes.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionExecution")]
    pub struct PositionExecution {
        message: UnsignedMessage,
        message_digest: MessageDigest,
        signed_transaction: Option<SignedTransaction>,
        last_valid_block_height: Option<u64>,
    }
}

impl PositionExecution {
    pub fn new(
        message: UnsignedMessage,
        message_digest: MessageDigest,
        signed_transaction: Option<SignedTransaction>,
        last_valid_block_height: Option<u64>,
    ) -> Result<Self, SafeError> {
        if let Some(signed) = &signed_transaction {
            if signed.message_digest() != message_digest {
                return Err(invalid(
                    "signed transaction digest does not match the execution digest",
                ));
            }
        }
        Ok(Self {
            message,
            message_digest,
            signed_transaction,
            last_valid_block_height,
        })
    }

    pub fn message(&self) -> &UnsignedMessage {
        &self.message
    }

    pub fn message_digest(&self) -> MessageDigest {
        self.message_digest
    }

    pub fn signed_transaction(&self) -> Option<&SignedTransaction> {
        self.signed_transaction.as_ref()
    }

    pub fn last_valid_block_height(&self) -> Option<u64> {
        self.last_valid_block_height
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionExecution {
    message: UnsignedMessage,
    message_digest: MessageDigest,
    signed_transaction: Option<SignedTransaction>,
    last_valid_block_height: Option<u64>,
}

impl TryFrom<RawPositionExecution> for PositionExecution {
    type Error = SafeError;

    fn try_from(raw: RawPositionExecution) -> Result<Self, Self::Error> {
        Self::new(
            raw.message,
            raw.message_digest,
            raw.signed_transaction,
            raw.last_valid_block_height,
        )
    }
}

data! {
    /// Stable v2 report status.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum PositionStatus {
        Simulated,
        Confirmed,
        Refused,
        SimulationFailed,
        NeedsPreview,
        Failed,
        Rejected,
        Unknown,
    }
}

impl PositionStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            PositionStatus::Simulated => "simulated",
            PositionStatus::Confirmed => "confirmed",
            PositionStatus::Refused => "refused",
            PositionStatus::SimulationFailed => "simulation_failed",
            PositionStatus::NeedsPreview => "needs_preview",
            PositionStatus::Failed => "failed",
            PositionStatus::Rejected => "rejected",
            PositionStatus::Unknown => "unknown",
        }
    }
}

data! {
    /// Checked report variant: a planned report carries the full plan identity,
    /// while an early refusal may be sealed before wallet/mint/plan exist.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum PositionReportVariant {
        Planned,
        EarlyRefusal,
    }
}

impl Default for PositionReportVariant {
    fn default() -> Self {
        PositionReportVariant::Planned
    }
}

fn serialize_report_u64<S: Serializer>(value: &u64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&value.to_string())
}

fn deserialize_report_u64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum NumberOrString {
        Number(u64),
        String(String),
    }
    match NumberOrString::deserialize(deserializer)? {
        NumberOrString::Number(value) => Ok(value),
        NumberOrString::String(text) => text.parse::<u64>().map_err(serde::de::Error::custom),
    }
}

fn serialize_report_network<S: Serializer>(
    network: &Network,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(network.as_str())
}

fn deserialize_report_network<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Network, D::Error> {
    let raw = String::deserialize(deserializer)?;
    match raw.as_str() {
        "mainnet-beta" | "mainnet_beta" => Ok(Network::MainnetBeta),
        "devnet" => Ok(Network::Devnet),
        "testnet" => Ok(Network::Testnet),
        _ => Err(serde::de::Error::custom("unsupported network name")),
    }
}

/// Every optional report field that may be null with a field reason.
const EARLY_REFUSAL_REASON_FIELDS: &[&str] = &[
    "wallet",
    "expectedSigner",
    "market",
    "obligation",
    "action",
    "reserve",
    "mint",
    "amount",
    "accounts",
    "quote",
    "fees",
    "rent",
    "risk",
    "simulation",
    "signature",
    "confirmationDigest",
    "expiresAt",
    "nextAction",
];

data! {
    /// Single source for both text and JSON v2 reports.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionReport")]
    pub struct PositionReport {
        schema_version: FormatVersion,
        policy_version: PolicyVersion,
        command: PositionCommand,
        mode: PositionMode,
        status: PositionStatus,
        submitted: Option<bool>,
        signature: Option<SignatureBytes>,
        #[serde(serialize_with = "serialize_report_network")]
        network: Network,
        wallet: Option<WalletAddress>,
        expected_signer: Option<WalletAddress>,
        market: Option<AccountId>,
        obligation: Option<AccountId>,
        action: Option<PositionAction>,
        reserve: Option<AccountId>,
        mint: Option<MintId>,
        amount: Option<PositionAmount>,
        accounts: Vec<AccountMetaPlan>,
        quote: Option<PositionQuote>,
        fees: Option<PositionFeeBreakdown>,
        rent: Vec<RentEstimate>,
        #[serde(serialize_with = "serialize_report_u64")]
        total_rent_lamports: u64,
        risk: Option<PositionRisk>,
        simulation: Option<SimulationReceipt>,
        warnings: Vec<String>,
        confirmation_digest: Option<ConfirmationDigest>,
        expires_at: Option<Timestamp>,
        error: Option<PositionError>,
        next_action: Option<String>,
        missing_reasons: Vec<PositionFieldReason>,
        #[serde(skip)]
        variant: PositionReportVariant,
    }
}

impl PositionReport {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        policy_version: PolicyVersion,
        mode: PositionMode,
        status: PositionStatus,
        submitted: Option<bool>,
        signature: Option<SignatureBytes>,
        wallet: WalletAddress,
        expected_signer: WalletAddress,
        market: AccountId,
        obligation: Option<AccountId>,
        action: PositionAction,
        reserve: AccountId,
        mint: MintId,
        accounts: Vec<AccountMetaPlan>,
        quote: Option<PositionQuote>,
        fees: Option<PositionFeeBreakdown>,
        rent: Vec<RentEstimate>,
        risk: Option<PositionRisk>,
        simulation: Option<SimulationReceipt>,
        warnings: Vec<String>,
        confirmation_digest: Option<ConfirmationDigest>,
        expires_at: Option<Timestamp>,
        error: Option<PositionError>,
        next_action: Option<String>,
        missing_reasons: Vec<PositionFieldReason>,
    ) -> Result<Self, SafeError> {
        if policy_version != PolicyVersion(POSITION_POLICY_VERSION) {
            return Err(invalid("unsupported position policy version"));
        }
        if wallet != expected_signer {
            return Err(invalid("expected signer must equal the wallet"));
        }
        require_canonical_address(&market)?;
        require_canonical_address(&reserve)?;
        require_canonical_mint(&mint)?;
        if let Some(obligation) = &obligation {
            require_canonical_address(obligation)?;
        }
        let mut rebuilt_accounts = Vec::with_capacity(accounts.len());
        let mut seen_accounts = std::collections::BTreeSet::new();
        for account in accounts {
            let rebuilt = AccountMetaPlan::new(
                account.address().clone(),
                account.is_signer(),
                account.is_writable(),
            )?;
            require_canonical_address(rebuilt.address())?;
            if !seen_accounts.insert(rebuilt.address().clone()) {
                return Err(invalid("report contains duplicate accounts"));
            }
            rebuilt_accounts.push(rebuilt);
        }
        let mut rebuilt_rent = Vec::with_capacity(rent.len());
        let mut total_rent_lamports: u64 = 0;
        for estimate in rent {
            let rebuilt =
                RentEstimate::new(estimate.lamports(), estimate.bytes(), estimate.slot())?;
            total_rent_lamports = total_rent_lamports
                .checked_add(rebuilt.lamports())
                .ok_or_else(|| invalid("report rent total overflows"))?;
            rebuilt_rent.push(rebuilt);
        }
        if confirmation_digest.is_some() != expires_at.is_some() {
            return Err(invalid(
                "confirmation digest and expiry must both be present or absent",
            ));
        }
        if let Some(expires_at) = expires_at {
            if expires_at.as_millis() < 0 {
                return Err(invalid("report expiry must not be negative"));
            }
        }
        if let Some(quote) = &quote {
            if !quote.matches_action(action) {
                return Err(invalid("report quote does not match the action"));
            }
        }
        let quote_rent = quote.as_ref().map(|quote| quote.fees().rent_lamports());
        if let Some(fees) = fees {
            if fees.rent_lamports() != total_rent_lamports {
                return Err(invalid("report fee rent must match the rent list"));
            }
            if let Some(quote_rent) = quote_rent {
                if let Some(quote) = &quote {
                    if fees != quote.fees() {
                        return Err(invalid("report fees must match the quote fees"));
                    }
                }
                if quote_rent != total_rent_lamports {
                    return Err(invalid("quote rent must match the report rent"));
                }
            }
        } else if let Some(quote_rent) = quote_rent {
            if quote_rent != total_rent_lamports {
                return Err(invalid("quote rent must match the report rent"));
            }
        }
        let mut seen_fields = std::collections::BTreeSet::new();
        for entry in &missing_reasons {
            if entry.field().is_empty() || entry.reason().is_empty() {
                return Err(invalid("field reason must name a field and reason"));
            }
            if !seen_fields.insert(entry.field().to_string()) {
                return Err(invalid("duplicate report field reason"));
            }
        }
        match (submitted, signature) {
            (Some(false), Some(_)) => {
                return Err(invalid("an unsent report must not carry a signature"));
            }
            (Some(true), None) => {
                return Err(invalid("an accepted report must carry a signature"));
            }
            _ => {}
        }
        match status {
            PositionStatus::Simulated => {
                if submitted != Some(false) || error.is_some() || simulation.is_none() {
                    return Err(invalid(
                        "simulated report requires submission=false and a simulation receipt",
                    ));
                }
                if mode.is_execute() {
                    return Err(invalid("simulated status requires simulate mode"));
                }
                if rebuilt_accounts.is_empty() {
                    return Err(invalid("successful report requires accounts"));
                }
            }
            PositionStatus::Confirmed => {
                if submitted != Some(true)
                    || error.is_some()
                    || signature.is_none()
                    || simulation.is_none()
                {
                    return Err(invalid(
                        "confirmed report requires submission=true, signature and simulation",
                    ));
                }
                if !mode.is_execute() {
                    return Err(invalid("confirmed status requires execute mode"));
                }
                if rebuilt_accounts.is_empty() {
                    return Err(invalid("successful report requires accounts"));
                }
            }
            PositionStatus::Refused
            | PositionStatus::SimulationFailed
            | PositionStatus::NeedsPreview
            | PositionStatus::Rejected => {
                if submitted != Some(false) || error.is_none() || signature.is_some() {
                    return Err(invalid(
                        "non-executing failure requires submission=false, no signature and an error",
                    ));
                }
            }
            PositionStatus::Failed => {
                if error.is_none() || signature.is_some() != (submitted == Some(true)) {
                    return Err(invalid(
                        "failed report requires an error and signature iff accepted",
                    ));
                }
            }
            PositionStatus::Unknown => {
                if submitted.is_some() || signature.is_none() || error.is_none() {
                    return Err(invalid(
                        "unknown report requires submitted=null, signature and error",
                    ));
                }
            }
        }
        if matches!(
            (mode, status),
            (
                PositionMode::Simulate,
                PositionStatus::Confirmed
                    | PositionStatus::Failed
                    | PositionStatus::Rejected
                    | PositionStatus::Unknown
            )
        ) {
            return Err(invalid("execute-only status requires execute mode"));
        }
        if let Some(next_action) = &next_action {
            if next_action.is_empty() {
                return Err(invalid("report next action must not be empty"));
            }
        }
        let amount = PositionAmount::from_action(action)?;

        Ok(Self {
            schema_version: FormatVersion::new(POSITION_OUTPUT_SCHEMA_VERSION),
            policy_version,
            command: action.command(),
            mode,
            status,
            submitted,
            signature,
            network: Network::MainnetBeta,
            wallet: Some(wallet),
            expected_signer: Some(expected_signer),
            market: Some(market),
            obligation,
            action: Some(action),
            reserve: Some(reserve),
            mint: Some(mint),
            amount: Some(amount),
            accounts: rebuilt_accounts,
            quote,
            fees,
            rent: rebuilt_rent,
            total_rent_lamports,
            risk,
            simulation,
            warnings,
            confirmation_digest,
            expires_at,
            error,
            next_action,
            missing_reasons,
            variant: PositionReportVariant::Planned,
        })
    }

    /// Seals an early refusal before any plan exists. Wallet, expected signer,
    /// market, action, reserve and mint may all be unknown (null) and every
    /// unknown nullable field must have a unique missingReasons entry. No plan,
    /// quote, fee, risk, simulation, signature or digest may be attached.
    #[allow(clippy::too_many_arguments)]
    pub fn early_refusal(
        policy_version: PolicyVersion,
        command: PositionCommand,
        mode: PositionMode,
        wallet: Option<WalletAddress>,
        expected_signer: Option<WalletAddress>,
        market: Option<AccountId>,
        obligation: Option<AccountId>,
        action: Option<PositionAction>,
        reserve: Option<AccountId>,
        mint: Option<MintId>,
        warnings: Vec<String>,
        error: PositionError,
        next_action: Option<String>,
        missing_reasons: Vec<PositionFieldReason>,
    ) -> Result<Self, SafeError> {
        if policy_version != PolicyVersion(POSITION_POLICY_VERSION) {
            return Err(invalid("unsupported position policy version"));
        }
        if let (Some(wallet), Some(expected_signer)) = (&wallet, &expected_signer) {
            if wallet != expected_signer {
                return Err(invalid("expected signer must equal the wallet"));
            }
        }
        if let Some(market) = &market {
            require_canonical_address(market)?;
        }
        if let Some(reserve) = &reserve {
            require_canonical_address(reserve)?;
        }
        if let Some(mint) = &mint {
            require_canonical_mint(mint)?;
        }
        if let Some(obligation) = &obligation {
            require_canonical_address(obligation)?;
        }
        if let Some(action) = action {
            if action.command() != command {
                return Err(invalid("refusal action does not match the command"));
            }
        }
        if let Some(next_action) = &next_action {
            if next_action.is_empty() {
                return Err(invalid("report next action must not be empty"));
            }
        }
        let essential_missing = wallet.is_none()
            || expected_signer.is_none()
            || market.is_none()
            || action.is_none()
            || reserve.is_none()
            || mint.is_none();
        if !essential_missing {
            return Err(invalid(
                "early refusal variant requires at least one unknown plan identity field",
            ));
        }
        let mut expected_reasons = std::collections::BTreeSet::new();
        if wallet.is_none() {
            expected_reasons.insert("wallet");
        }
        if expected_signer.is_none() {
            expected_reasons.insert("expectedSigner");
        }
        if market.is_none() {
            expected_reasons.insert("market");
        }
        if obligation.is_none() {
            expected_reasons.insert("obligation");
        }
        if action.is_none() {
            expected_reasons.insert("action");
            expected_reasons.insert("amount");
        }
        if reserve.is_none() {
            expected_reasons.insert("reserve");
        }
        if mint.is_none() {
            expected_reasons.insert("mint");
        }
        expected_reasons.insert("accounts");
        expected_reasons.insert("quote");
        expected_reasons.insert("fees");
        expected_reasons.insert("rent");
        expected_reasons.insert("risk");
        expected_reasons.insert("simulation");
        expected_reasons.insert("signature");
        expected_reasons.insert("confirmationDigest");
        expected_reasons.insert("expiresAt");
        if next_action.is_none() {
            expected_reasons.insert("nextAction");
        }
        let mut provided_reasons = std::collections::BTreeSet::new();
        for entry in &missing_reasons {
            if entry.field().is_empty() || entry.reason().is_empty() {
                return Err(invalid("field reason must name a field and reason"));
            }
            if !EARLY_REFUSAL_REASON_FIELDS.contains(&entry.field()) {
                return Err(invalid("early refusal reason names an unknown field"));
            }
            if !provided_reasons.insert(entry.field()) {
                return Err(invalid("duplicate report field reason"));
            }
        }
        if provided_reasons != expected_reasons {
            return Err(invalid(
                "early refusal missing reasons must cover exactly the null fields",
            ));
        }
        let amount = match action {
            Some(action) => Some(PositionAmount::from_action(action)?),
            None => None,
        };
        Ok(Self {
            schema_version: FormatVersion::new(POSITION_OUTPUT_SCHEMA_VERSION),
            policy_version,
            command,
            mode,
            status: PositionStatus::Refused,
            submitted: Some(false),
            signature: None,
            network: Network::MainnetBeta,
            wallet,
            expected_signer,
            market,
            obligation,
            action,
            reserve,
            mint,
            amount,
            accounts: Vec::new(),
            quote: None,
            fees: None,
            rent: Vec::new(),
            total_rent_lamports: 0,
            risk: None,
            simulation: None,
            warnings,
            confirmation_digest: None,
            expires_at: None,
            error: Some(error),
            next_action,
            missing_reasons,
            variant: PositionReportVariant::EarlyRefusal,
        })
    }

    pub fn schema_version(&self) -> &FormatVersion {
        &self.schema_version
    }

    pub fn policy_version(&self) -> PolicyVersion {
        self.policy_version
    }

    pub fn variant(&self) -> PositionReportVariant {
        self.variant
    }

    pub fn has_plan(&self) -> bool {
        self.variant == PositionReportVariant::Planned
    }

    pub fn command(&self) -> PositionCommand {
        self.command
    }

    pub fn mode(&self) -> PositionMode {
        self.mode
    }

    pub fn status(&self) -> PositionStatus {
        self.status
    }

    pub fn submitted(&self) -> Option<bool> {
        self.submitted
    }

    pub fn signature(&self) -> Option<SignatureBytes> {
        self.signature
    }

    pub fn network(&self) -> Network {
        self.network
    }

    pub fn wallet(&self) -> &WalletAddress {
        self.wallet
            .as_ref()
            .expect("planned position report carries a wallet")
    }

    pub fn wallet_opt(&self) -> Option<&WalletAddress> {
        self.wallet.as_ref()
    }

    pub fn expected_signer(&self) -> &WalletAddress {
        self.expected_signer
            .as_ref()
            .expect("planned position report carries an expected signer")
    }

    pub fn expected_signer_opt(&self) -> Option<&WalletAddress> {
        self.expected_signer.as_ref()
    }

    pub fn market(&self) -> &AccountId {
        self.market
            .as_ref()
            .expect("planned position report carries a market")
    }

    pub fn market_opt(&self) -> Option<&AccountId> {
        self.market.as_ref()
    }

    pub fn obligation(&self) -> Option<&AccountId> {
        self.obligation.as_ref()
    }

    pub fn action(&self) -> PositionAction {
        self.action
            .expect("planned position report carries an action")
    }

    pub fn action_opt(&self) -> Option<PositionAction> {
        self.action
    }

    pub fn reserve(&self) -> &AccountId {
        self.reserve
            .as_ref()
            .expect("planned position report carries a reserve")
    }

    pub fn reserve_opt(&self) -> Option<&AccountId> {
        self.reserve.as_ref()
    }

    pub fn mint(&self) -> &MintId {
        self.mint
            .as_ref()
            .expect("planned position report carries a mint")
    }

    pub fn mint_opt(&self) -> Option<&MintId> {
        self.mint.as_ref()
    }

    pub fn amount(&self) -> PositionAmount {
        self.amount
            .expect("planned position report carries an amount")
    }

    pub fn amount_opt(&self) -> Option<PositionAmount> {
        self.amount
    }

    pub fn accounts(&self) -> &[AccountMetaPlan] {
        &self.accounts
    }

    pub fn quote(&self) -> Option<&PositionQuote> {
        self.quote.as_ref()
    }

    pub fn fees(&self) -> Option<PositionFeeBreakdown> {
        self.fees
    }

    pub fn rent(&self) -> &[RentEstimate] {
        &self.rent
    }

    pub fn total_rent_lamports(&self) -> u64 {
        self.total_rent_lamports
    }

    pub fn risk(&self) -> Option<&PositionRisk> {
        self.risk.as_ref()
    }

    pub fn simulation(&self) -> Option<&SimulationReceipt> {
        self.simulation.as_ref()
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn confirmation_digest(&self) -> Option<ConfirmationDigest> {
        self.confirmation_digest
    }

    pub fn expires_at(&self) -> Option<Timestamp> {
        self.expires_at
    }

    pub fn error(&self) -> Option<PositionError> {
        self.error
    }

    pub fn next_action(&self) -> Option<&str> {
        self.next_action.as_deref()
    }

    pub fn missing_reasons(&self) -> &[PositionFieldReason] {
        &self.missing_reasons
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPositionReport {
    schema_version: FormatVersion,
    policy_version: PolicyVersion,
    command: PositionCommand,
    mode: PositionMode,
    status: PositionStatus,
    submitted: Option<bool>,
    signature: Option<SignatureBytes>,
    #[serde(deserialize_with = "deserialize_report_network")]
    network: Network,
    wallet: NullableField<WalletAddress>,
    expected_signer: NullableField<WalletAddress>,
    market: NullableField<AccountId>,
    obligation: Option<AccountId>,
    action: NullableField<PositionAction>,
    reserve: NullableField<AccountId>,
    mint: NullableField<MintId>,
    amount: NullableField<PositionAmount>,
    accounts: Vec<AccountMetaPlan>,
    quote: Option<PositionQuote>,
    fees: Option<PositionFeeBreakdown>,
    rent: Vec<RentEstimate>,
    #[serde(deserialize_with = "deserialize_report_u64")]
    total_rent_lamports: u64,
    risk: Option<PositionRisk>,
    simulation: Option<SimulationReceipt>,
    warnings: Vec<String>,
    confirmation_digest: Option<ConfirmationDigest>,
    expires_at: Option<Timestamp>,
    error: Option<PositionError>,
    next_action: Option<String>,
    missing_reasons: Vec<PositionFieldReason>,
}

impl TryFrom<RawPositionReport> for PositionReport {
    type Error = SafeError;

    fn try_from(raw: RawPositionReport) -> Result<Self, Self::Error> {
        if raw.schema_version != FormatVersion::new(POSITION_OUTPUT_SCHEMA_VERSION) {
            return Err(invalid("unsupported position report version"));
        }
        if raw.network != Network::MainnetBeta {
            return Err(SafeError::new(
                SafeErrorCode::UnsupportedSource,
                "only mainnet-beta is supported",
            ));
        }
        let wallet = raw.wallet.into_option();
        let expected_signer = raw.expected_signer.into_option();
        let market = raw.market.into_option();
        let action = raw.action.into_option();
        let reserve = raw.reserve.into_option();
        let mint = raw.mint.into_option();
        let amount = raw.amount.into_option();
        let essential_missing = wallet.is_none()
            || expected_signer.is_none()
            || market.is_none()
            || action.is_none()
            || reserve.is_none()
            || mint.is_none();
        let report = if raw.status == PositionStatus::Refused && essential_missing {
            if !raw.accounts.is_empty()
                || raw.quote.is_some()
                || raw.fees.is_some()
                || !raw.rent.is_empty()
                || raw.total_rent_lamports != 0
                || raw.risk.is_some()
                || raw.simulation.is_some()
                || raw.signature.is_some()
                || raw.confirmation_digest.is_some()
                || raw.expires_at.is_some()
                || raw.submitted != Some(false)
                || raw.error.is_none()
            {
                return Err(invalid(
                    "early refusal must not carry plan, preview, signature or simulation fields",
                ));
            }
            Self::early_refusal(
                raw.policy_version,
                raw.command,
                raw.mode,
                wallet,
                expected_signer,
                market,
                raw.obligation,
                action,
                reserve,
                mint,
                raw.warnings,
                raw.error
                    .ok_or_else(|| invalid("early refusal requires an error"))?,
                raw.next_action,
                raw.missing_reasons,
            )?
        } else {
            let wallet = wallet.ok_or_else(|| invalid("planned report requires a wallet"))?;
            let expected_signer = expected_signer
                .ok_or_else(|| invalid("planned report requires an expected signer"))?;
            let market = market.ok_or_else(|| invalid("planned report requires a market"))?;
            let action = action.ok_or_else(|| invalid("planned report requires an action"))?;
            let reserve = reserve.ok_or_else(|| invalid("planned report requires a reserve"))?;
            let mint = mint.ok_or_else(|| invalid("planned report requires a mint"))?;
            Self::new(
                raw.policy_version,
                raw.mode,
                raw.status,
                raw.submitted,
                raw.signature,
                wallet,
                expected_signer,
                market,
                raw.obligation,
                action,
                reserve,
                mint,
                raw.accounts,
                raw.quote,
                raw.fees,
                raw.rent,
                raw.risk,
                raw.simulation,
                raw.warnings,
                raw.confirmation_digest,
                raw.expires_at,
                raw.error,
                raw.next_action,
                raw.missing_reasons,
            )?
        };
        if raw.command != report.command()
            || amount != report.amount_opt()
            || raw.total_rent_lamports != report.total_rent_lamports()
        {
            return Err(invalid("report derived fields disagree with the request"));
        }
        Ok(report)
    }
}
