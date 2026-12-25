//! Frozen cross-boundary shapes for the v2 KLend position-management flow.
//!
//! Every shape carries private fields and narrows construction through a
//! checked constructor. Deserialization goes through the same constructors,
//! so zero or `u64::MAX` amounts, wrong units, inverted bounds, incomplete
//! snapshots and illegal report states cannot re-enter from JSON. Judgement,
//! hashing, rounding, I/O and state transitions live in the component layer;
//! this module contains only frozen shape and invariants.

use std::fmt;
use std::str::FromStr;

use kamino_agent_kernel::data;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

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

fn invalid(message: &'static str) -> SafeError {
    SafeError::new(SafeErrorCode::InvalidInput, message)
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
        scan_pages: u32,
        accounts_read: u32,
        scan_complete: bool,
        accounts_consistent: bool,
    }
}

impl PositionCompletenessEvidence {
    pub fn new(
        scanned_program: AccountId,
        min_context_slot: Slot,
        scan_pages: u32,
        accounts_read: u32,
        scan_complete: bool,
        accounts_consistent: bool,
    ) -> Result<Self, SafeError> {
        require_canonical_address(&scanned_program)?;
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
    scan_pages: u32,
    accounts_read: u32,
    scan_complete: bool,
    accounts_consistent: bool,
}

impl TryFrom<RawPositionCompletenessEvidence> for PositionCompletenessEvidence {
    type Error = SafeError;

    fn try_from(raw: RawPositionCompletenessEvidence) -> Result<Self, Self::Error> {
        Self::new(
            raw.scanned_program,
            raw.min_context_slot,
            raw.scan_pages,
            raw.accounts_read,
            raw.scan_complete,
            raw.accounts_consistent,
        )
    }
}

data! {
    /// One raw on-chain account snapshot at the snapshot slot.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionAccountSnapshot")]
    pub struct PositionAccountSnapshot {
        address: AccountId,
        owner: AccountId,
        lamports: u64,
        data: Vec<u8>,
    }
}

impl PositionAccountSnapshot {
    pub fn new(
        address: AccountId,
        owner: AccountId,
        lamports: u64,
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
    data: Vec<u8>,
}

impl TryFrom<RawPositionAccountSnapshot> for PositionAccountSnapshot {
    type Error = SafeError;

    fn try_from(raw: RawPositionAccountSnapshot) -> Result<Self, Self::Error> {
        Self::new(raw.address, raw.owner, raw.lamports, raw.data)
    }
}

data! {
    /// Complete position snapshot: chain context, completeness evidence,
    /// wallet/market/obligation/target reserve and all verified accounts.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawPositionSnapshot")]
    pub struct PositionSnapshot {
        schema_version: FormatVersion,
        scope: Scope,
        chain: PositionChainContext,
        evidence: PositionCompletenessEvidence,
        wallet: WalletAddress,
        market: AccountId,
        obligation: Option<AccountId>,
        target_reserve: AccountId,
        accounts: Vec<PositionAccountSnapshot>,
    }
}

impl PositionSnapshot {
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
        if scope.config_id.0.is_empty() {
            return Err(invalid("scope config id is required"));
        }
        if scope.network != chain.network() || chain.network() != Network::MainnetBeta {
            return Err(SafeError::new(
                SafeErrorCode::UnsupportedSource,
                "only mainnet-beta is supported",
            ));
        }
        require_canonical_address(&market)?;
        require_canonical_address(&target_reserve)?;
        if let Some(obligation) = &obligation {
            require_canonical_address(obligation)?;
        }
        if chain.slot().get() < evidence.min_context_slot().get() {
            return Err(invalid("snapshot slot is below evidence context slot"));
        }
        if accounts.is_empty() {
            return Err(invalid("snapshot accounts are required"));
        }
        if accounts.len() != evidence.accounts_read() as usize {
            return Err(invalid("snapshot account count disagrees with evidence"));
        }
        let mut seen = std::collections::BTreeSet::new();
        for account in &accounts {
            if !seen.insert(account.address().clone()) {
                return Err(invalid("snapshot contains duplicate accounts"));
            }
        }
        if !seen.contains(&target_reserve) {
            return Err(invalid("snapshot is missing the target reserve account"));
        }
        if let Some(obligation) = &obligation {
            if !seen.contains(obligation) {
                return Err(invalid("snapshot is missing the obligation account"));
            }
        }
        Ok(Self {
            schema_version: FormatVersion::new(POSITION_SNAPSHOT_VERSION),
            scope,
            chain,
            evidence,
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
        network: Network,
        wallet: WalletAddress,
        expected_signer: WalletAddress,
        market: AccountId,
        obligation: Option<AccountId>,
        action: PositionAction,
        reserve: AccountId,
        mint: MintId,
        amount: PositionAmount,
        accounts: Vec<AccountMetaPlan>,
        quote: Option<PositionQuote>,
        fees: Option<PositionFeeBreakdown>,
        rent: Vec<RentEstimate>,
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

        Ok(Self {
            schema_version: FormatVersion::new(POSITION_OUTPUT_SCHEMA_VERSION),
            policy_version,
            command: action.command(),
            mode,
            status,
            submitted,
            signature,
            network: Network::MainnetBeta,
            wallet,
            expected_signer,
            market,
            obligation,
            action,
            reserve,
            mint,
            amount: PositionAmount::from_action(action)?,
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
        })
    }

    pub fn schema_version(&self) -> &FormatVersion {
        &self.schema_version
    }

    pub fn policy_version(&self) -> PolicyVersion {
        self.policy_version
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
        &self.wallet
    }

    pub fn expected_signer(&self) -> &WalletAddress {
        &self.expected_signer
    }

    pub fn market(&self) -> &AccountId {
        &self.market
    }

    pub fn obligation(&self) -> Option<&AccountId> {
        self.obligation.as_ref()
    }

    pub fn action(&self) -> PositionAction {
        self.action
    }

    pub fn reserve(&self) -> &AccountId {
        &self.reserve
    }

    pub fn mint(&self) -> &MintId {
        &self.mint
    }

    pub fn amount(&self) -> PositionAmount {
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
    network: Network,
    wallet: WalletAddress,
    expected_signer: WalletAddress,
    market: AccountId,
    obligation: Option<AccountId>,
    action: PositionAction,
    reserve: AccountId,
    mint: MintId,
    amount: PositionAmount,
    accounts: Vec<AccountMetaPlan>,
    quote: Option<PositionQuote>,
    fees: Option<PositionFeeBreakdown>,
    rent: Vec<RentEstimate>,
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
        let report = Self::new(
            raw.policy_version,
            raw.mode,
            raw.status,
            raw.submitted,
            raw.signature,
            raw.wallet,
            raw.expected_signer,
            raw.market,
            raw.obligation,
            raw.action,
            raw.reserve,
            raw.mint,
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
        )?;
        if raw.command != report.command()
            || raw.amount != report.amount()
            || raw.total_rent_lamports != report.total_rent_lamports
        {
            return Err(invalid("report derived fields disagree with the request"));
        }
        Ok(report)
    }
}
