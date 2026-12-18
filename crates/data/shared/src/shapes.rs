//! Cross-boundary data shapes and public result types.
//!
//! This layer holds identifiers, slots, timestamps, directions, shares, asset
//! types, observations, evidence, coverage, reports and safe error/result
//! classifications. It contains no I/O, no global singletons and no external
//! SDK types; private fields are narrowed by this layer's constructors.

use std::fmt;
use std::str::FromStr;

use kamino_agent_kernel::data;

use serde::de::Error as DeError;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

data! {
    /// A validated Solana Base58 public address (exactly 32 decoded bytes).
    ///
    /// Construction never echoes the rejected input. Simulated secret-key arrays,
    /// long keys, illegal characters and wrong lengths all produce the same fixed
    /// [`AddressError::InvalidPublicAddress`] reason.
    #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct WalletAddress {
        bytes: [u8; 32],
        canonical: String,
    }
}

data! {
    /// Fixed rejection for any invalid public-address input.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum AddressError {
        InvalidPublicAddress,
    }
}

impl fmt::Display for AddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "invalid public address: provide a Solana Base58 public address (32 bytes), never a secret key",
        )
    }
}

impl std::error::Error for AddressError {}

impl WalletAddress {
    /// Parse raw text as a public address without echoing the text on failure.
    pub fn parse(input: &str) -> Result<Self, AddressError> {
        if input.is_empty() || input.chars().any(|c| c.is_whitespace()) {
            return Err(AddressError::InvalidPublicAddress);
        }
        // Reject obvious serialized arrays and punctuation before Base58 so
        // secret-like input takes the same fixed rejection path.
        if input.chars().any(
            |c| !matches!(c, '1'..='9' | 'A'..='H' | 'J'..='N' | 'P'..='Z' | 'a'..='k' | 'm'..='z'),
        ) {
            return Err(AddressError::InvalidPublicAddress);
        }
        let decoded = bs58::decode(input)
            .into_vec()
            .map_err(|_| AddressError::InvalidPublicAddress)?;
        let bytes: [u8; 32] = decoded
            .try_into()
            .map_err(|_| AddressError::InvalidPublicAddress)?;
        let canonical = bs58::encode(bytes).into_string();
        if canonical != input {
            return Err(AddressError::InvalidPublicAddress);
        }
        Ok(Self { bytes, canonical })
    }

    /// Construct from exactly 32 bytes.
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        let canonical = bs58::encode(bytes).into_string();
        Self { bytes, canonical }
    }

    /// The exact 32 decoded bytes.
    pub fn bytes(&self) -> [u8; 32] {
        self.bytes
    }

    /// Canonical Base58 text of the full address.
    pub fn as_str(&self) -> &str {
        &self.canonical
    }
}

impl fmt::Display for WalletAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.canonical)
    }
}

impl fmt::Debug for WalletAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("WalletAddress")
            .field(&self.canonical)
            .finish()
    }
}

impl FromStr for WalletAddress {
    type Err = AddressError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for WalletAddress {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.canonical)
    }
}

impl<'de> Deserialize<'de> for WalletAddress {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(D::Error::custom)
    }
}

data! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Network {
        MainnetBeta,
        Devnet,
        Testnet,
    }
}

impl Network {
    pub const ALL: &'static [Network] = &[Network::MainnetBeta, Network::Devnet, Network::Testnet];

    pub const fn as_str(self) -> &'static str {
        match self {
            Network::MainnetBeta => "mainnet-beta",
            Network::Devnet => "devnet",
            Network::Testnet => "testnet",
        }
    }
}

impl fmt::Display for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Network {
    type Err = SafeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "mainnet-beta" => Ok(Network::MainnetBeta),
            "devnet" => Ok(Network::Devnet),
            "testnet" => Ok(Network::Testnet),
            _ => Err(SafeError::new(
                SafeErrorCode::InvalidInput,
                "unsupported network name",
            )),
        }
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(transparent)]
    pub struct ConfigId(pub String);
}

impl ConfigId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(transparent)]
    pub struct AccountId(pub String);
}

impl AccountId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(transparent)]
    pub struct MarketId(pub String);
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(transparent)]
    pub struct MintId(pub String);
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(transparent)]
    pub struct RequestId(pub String);
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(transparent)]
    pub struct FieldId(pub String);
}

impl FieldId {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

data! {
    /// One on-chain account returned by a program-account scan or account read.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    pub struct ChainAccount {
        pub address: AccountId,
        pub owner: AccountId,
        pub data: Vec<u8>,
        pub slot: Option<Slot>,
    }
}

data! {
    /// One byte filter a provider may apply before returning accounts.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    pub struct AccountFilter {
        pub offset: u64,
        pub value: Vec<u8>,
    }
}

data! {
    /// Monotonic revision token guarding every binding write and delete.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(transparent)]
    pub struct Revision(pub u64);
}

impl Revision {
    pub const INITIAL: Revision = Revision(0);

    pub const fn get(self) -> u64 {
        self.0
    }

    pub const fn next(self) -> Revision {
        Revision(self.0.wrapping_add(1))
    }
}

impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

data! {
    /// Slot number reported by a source.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(transparent)]
    pub struct Slot(pub u64);
}

impl Slot {
    pub const fn get(self) -> u64 {
        self.0
    }
}

data! {
    /// Milliseconds since the Unix epoch, supplied by the host clock.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(transparent)]
    pub struct Timestamp(pub i64);
}

impl Timestamp {
    pub const fn from_millis(unix_millis: i64) -> Self {
        Self(unix_millis)
    }

    pub const fn as_millis(self) -> i64 {
        self.0
    }
}

data! {
    /// Validated exact decimal text: optional `-`, digits, optional fractional part.
    ///
    /// No exponent, no leading `+`, no whitespace. Negative zero is represented as
    /// `-0` only when the source produced it and remains distinct in text from `0`.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct ExactDecimal(String);
}

impl ExactDecimal {
    pub fn parse(value: impl Into<String>) -> Result<Self, SafeError> {
        let text = value.into();
        if is_exact_decimal(&text) {
            Ok(Self(text))
        } else {
            Err(SafeError::new(
                SafeErrorCode::ContractViolation,
                "value is not an exact decimal string",
            ))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_exact_decimal(text: &str) -> bool {
    let body = text.strip_prefix('-').unwrap_or(text);
    if body.is_empty() {
        return false;
    }
    let mut parts = body.split('.');
    let integer = parts.next().unwrap_or("");
    let fraction = parts.next();
    if parts.next().is_some() {
        return false;
    }
    let digits_only = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    if !digits_only(integer) {
        return false;
    }
    match fraction {
        None => true,
        Some(frac) => digits_only(frac),
    }
}

impl fmt::Display for ExactDecimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for ExactDecimal {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ExactDecimal {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(raw).map_err(D::Error::custom)
    }
}

data! {
    /// Version tag of a contract or output format.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(transparent)]
    pub struct FormatVersion(pub String);
}

impl FormatVersion {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

data! {
    /// Page/field catalog version used to freeze a query and a report.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(transparent)]
    pub struct PageVersion(pub String);
}

impl PageVersion {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

data! {
    /// Scope of a local setting: one config file identity and one network.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    pub struct Scope {
        pub config_id: ConfigId,
        pub network: Network,
    }
}

impl Scope {
    pub fn new(config_id: impl Into<String>, network: Network) -> Self {
        Self {
            config_id: ConfigId::new(config_id),
            network,
        }
    }
}

data! {
    /// The single verified public address stored for a scope, or an explicit
    /// cleared marker that preserves a revision without keeping the address.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Binding {
        pub revision: Revision,
        pub state: BindingState,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub enum BindingState {
        Unbound,
        Bound(WalletAddress),
        Cleared,
    }
}

impl Binding {
    pub fn unbound(revision: Revision) -> Self {
        Self {
            revision,
            state: BindingState::Unbound,
        }
    }

    pub fn bound(revision: Revision, wallet: WalletAddress) -> Self {
        Self {
            revision,
            state: BindingState::Bound(wallet),
        }
    }

    pub fn cleared(revision: Revision) -> Self {
        Self {
            revision,
            state: BindingState::Cleared,
        }
    }

    pub fn wallet(&self) -> Option<&WalletAddress> {
        match &self.state {
            BindingState::Bound(wallet) => Some(wallet),
            BindingState::Unbound | BindingState::Cleared => None,
        }
    }
}

data! {
    /// Frozen identity of one query. Changing local settings cannot change it.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct QueryTarget {
        pub request_id: RequestId,
        pub scope: Scope,
        pub wallet: WalletAddress,
        pub binding_revision: Revision,
        pub read_started_at: Timestamp,
        pub page_version: PageVersion,
    }
}

data! {
    /// Inclusive-or-open range of slots represented by a report.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SlotRange {
        pub min: Option<Slot>,
        pub max: Option<Slot>,
    }
}

impl SlotRange {
    pub fn new(min: Option<Slot>, max: Option<Slot>) -> Self {
        Self { min, max }
    }
}

data! {
    /// Product sections returned by the portfolio source plus withdrawal tickets.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum PortfolioSection {
        Lending,
        Multiply,
        Leverage,
        Earn,
        PrivateCredit,
        Liquidity,
        Staking,
        WithdrawTickets,
    }
}

impl PortfolioSection {
    pub const ALL: &'static [PortfolioSection] = &[
        PortfolioSection::Lending,
        PortfolioSection::Multiply,
        PortfolioSection::Leverage,
        PortfolioSection::Earn,
        PortfolioSection::PrivateCredit,
        PortfolioSection::Liquidity,
        PortfolioSection::Staking,
        PortfolioSection::WithdrawTickets,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            PortfolioSection::Lending => "lending",
            PortfolioSection::Multiply => "multiply",
            PortfolioSection::Leverage => "leverage",
            PortfolioSection::Earn => "earn",
            PortfolioSection::PrivateCredit => "privateCredit",
            PortfolioSection::Liquidity => "liquidity",
            PortfolioSection::Staking => "staking",
            PortfolioSection::WithdrawTickets => "withdrawTickets",
        }
    }
}

data! {
    /// Economic kind of an equity key.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum EquityKind {
        Lending,
        Multiply,
        Leverage,
        Earn,
        PrivateCredit,
        Liquidity,
        Staking,
        WithdrawTicket,
        Unknown,
    }
}

data! {
    /// Direction or asset role of an observation line.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Direction {
        Deposit,
        Borrow,
        Share,
        TokenA,
        TokenB,
        Staked,
        Unstaked,
        Reward,
        Ticket,
    }
}

impl Direction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Direction::Deposit => "deposit",
            Direction::Borrow => "borrow",
            Direction::Share => "share",
            Direction::TokenA => "token_a",
            Direction::TokenB => "token_b",
            Direction::Staked => "staked",
            Direction::Unstaked => "unstaked",
            Direction::Reward => "reward",
            Direction::Ticket => "ticket",
        }
    }
}

data! {
    /// Identity of the account/product behind a position key.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    pub enum PositionSubject {
        Obligation(ObligationLocator),
        Vault(VaultLocator),
        Strategy(StrategyLocator),
        Stake(StakeLocator),
        WithdrawTicket(TicketLocator),
        UnknownProduct(UnknownProductLocator),
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    pub struct ObligationLocator {
        pub market: MarketId,
        pub obligation: AccountId,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    pub struct VaultLocator {
        pub vault: AccountId,
        pub product_label: Option<String>,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    pub struct StrategyLocator {
        pub strategy: AccountId,
        pub share_mint: MintId,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    pub struct StakeLocator {
        pub farm: AccountId,
        pub mint: MintId,
        pub sub_account: Option<AccountId>,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    pub struct TicketLocator {
        pub ticket: AccountId,
        pub reserve: Option<AccountId>,
        pub vault: Option<AccountId>,
    }
}

data! {
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    pub struct UnknownProductLocator {
        pub product_name: String,
        pub product_id: AccountId,
    }
}

data! {
    /// Equity key prefixed by network, queried address and equity kind.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    pub struct PositionKey {
        pub network: Network,
        pub wallet: WalletAddress,
        pub kind: EquityKind,
        pub subject: PositionSubject,
    }
}

impl PositionKey {
    pub fn obligation(
        network: Network,
        wallet: WalletAddress,
        kind: EquityKind,
        market: impl Into<String>,
        obligation: impl Into<String>,
    ) -> Self {
        Self {
            network,
            wallet,
            kind,
            subject: PositionSubject::Obligation(ObligationLocator {
                market: MarketId(market.into()),
                obligation: AccountId(obligation.into()),
            }),
        }
    }
}

data! {
    /// Asset-side detail within a position; deposits and borrows are never netted.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    pub struct AssetLine {
        pub direction: Direction,
        pub reserve: Option<AccountId>,
        pub mint: MintId,
    }
}

data! {
    /// Unit attached to an observed value.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub enum Unit {
        /// Display in target-token decimal units with the mint's decimals.
        TokenAmount(u8),
        Usd,
        /// Raw decimal ratio; display multiplies by 100 exactly once.
        Ratio,
        Percent,
        Count,
        Boolean,
        Text,
        Identifier,
        Slot,
        Timestamp,
        UnixMilliseconds,
    }
}

data! {
    /// Why a value is missing. Never folded into numeric zero.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum MissingReason {
        SourceNull,
        FieldAbsent,
        NotApplicable,
        Unavailable,
        PendingVerification,
        Stale,
        PriceUnavailable,
        RateUnavailable,
        StreamHeld,
        Unsupported,
        UnknownPeriod,
        NotComputed,
        TruncatedHistory,
    }
}

data! {
    /// Value carried by an observation; null, missing and zero stay distinct.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub enum ObservationValue {
        Decimal(ExactDecimal),
        Boolean(bool),
        Text(String),
        Null,
        Missing(MissingReason),
    }
}

data! {
    /// Origin category of an observation or evidence item.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SourceOrigin {
        PortfolioApi,
        KlendProgram,
        MetricsApi,
        LocalSettings,
        HostClock,
        EvidenceReduction,
        Contract,
    }
}

data! {
    /// Source of an observation; `locator` is a safe public locator or fixture id.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SourceRef {
        pub origin: SourceOrigin,
        pub locator: String,
    }
}

data! {
    /// One typed fact with field, value, unit, source, read time, data time and slot.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Observation {
        pub key: PositionKey,
        pub line: Option<AssetLine>,
        pub field: FieldId,
        pub value: ObservationValue,
        pub unit: Unit,
        pub source: SourceRef,
        pub observed_at: Timestamp,
        pub data_time: Option<Timestamp>,
        pub slot: Option<Slot>,
        /// Additional corroborating sources for this observation beyond the
        /// primary `source`. A merged equal-value observation lists every
        /// non-primary contributing source deterministically; the durable `source`
        /// remains the primary source.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub corroborating_sources: Vec<SourceRef>,
    }
}

data! {
    /// Evidence for one portfolio section or withdrawal-ticket stream.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SectionEvidence {
        pub section: PortfolioSection,
        pub indexed: Option<bool>,
        pub applied_slot: Option<Slot>,
        pub min_slot: Option<Slot>,
        pub read_at: Timestamp,
        pub price_updated_at: Option<Timestamp>,
        pub equity_updated_at: Option<Timestamp>,
        pub stream_held: bool,
        pub outcome: SectionOutcome,
        pub issue: Option<Issue>,
    }
}

data! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SectionOutcome {
        Responded,
        Failed,
        Missing,
        Unsupported,
    }
}

data! {
    /// Verification flags for a directly discovered KLend obligation account.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct AccountEvidence {
        pub obligation: AccountId,
        pub market: MarketId,
        pub program_owner: AccountId,
        pub wallet_owner: AccountId,
        pub layout: String,
        pub program_owner_verified: bool,
        pub wallet_owner_verified: bool,
        pub market_verified: bool,
        pub layout_supported: bool,
        pub slot: Option<Slot>,
        pub observed_at: Timestamp,
        pub source: SourceRef,
    }
}

data! {
    /// Stable codes for every documented gap class.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum IssueCode {
        MissingSection,
        UnknownProduct,
        IndexedFalseUnproven,
        AppliedSlotUnknown,
        SyncLag,
        StreamHeld,
        RateUnavailable,
        PriceUnavailable,
        StaleData,
        PaginationInterrupted,
        DecodeFailure,
        OwnerMismatch,
        LayoutUnsupported,
        MissingConverter,
        InterestRegression,
        Overflow,
        ConflictingObservation,
        MissingUniqueKey,
        PnlTruncated,
        PeriodUnknown,
        UnsupportedNetwork,
        Timeout,
        LimitReached,
        DuplicateCursor,
        SourceRejected,
        SourceFailed,
        Unbound,
        SettingUnreadable,
        SettingInvalidVersion,
        SettingCorrupt,
        WriteConflict,
        WriteNotSubmitted,
        WriteUncertain,
        PendingVerification,
        UnmappedField,
        InvalidInput,
        ContractViolation,
        WithdrawTicketUnlinked,
        WithdrawTicketExpired,
    }
}

data! {
    /// What an issue affects.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub enum AffectedItem {
        All,
        Section(PortfolioSection),
        Account(AccountId),
        Field(FieldId),
        Position(PositionKey),
    }
}

data! {
    /// A gap with affected scope, reason, next step and retryability.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Issue {
        pub code: IssueCode,
        pub affected: Vec<AffectedItem>,
        pub reason: String,
        pub next_step: String,
        pub retryable: bool,
    }
}

/// Alias used by reconciliation when referring to a gap.
pub type Gap = Issue;

data! {
    /// Two observations for the same key/field that disagree; both are preserved.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ConflictingObservation {
        pub key: PositionKey,
        pub field: FieldId,
        pub first: Observation,
        pub second: Observation,
        pub reason: String,
    }
}

data! {
    /// Everything collected before sealing a report, with evidence preserved.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Dataset {
        pub target: QueryTarget,
        pub observations: Vec<Observation>,
        pub conflicts: Vec<ConflictingObservation>,
        pub sections: Vec<SectionEvidence>,
        pub accounts: Vec<AccountEvidence>,
        pub issues: Vec<Issue>,
        pub slot_range: Option<SlotRange>,
        pub observed_at: Timestamp,
    }
}

data! {
    /// Coverage evidence without a second cached completeness flag.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Coverage {
        pub sections: Vec<SectionEvidence>,
        pub accounts: Vec<AccountEvidence>,
        pub conflicts: Vec<ConflictingObservation>,
        pub slot_range: Option<SlotRange>,
    }
}

data! {
    /// Complete, partial or error; only `Complete` with zero records may say
    /// "no positions".
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum Completeness {
        Complete,
        Partial,
        Error,
    }
}

data! {
    /// Page grouping displayed by the positions page.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum PageGroup {
        Borrowing,
        Multiply,
        Leverage,
        Earn,
        PrivateCredit,
        Liquidity,
        Staking,
        WithdrawTickets,
        Supplemental,
    }
}

data! {
    /// One reconciled position record with all its observations and issues.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct PositionRecord {
        pub key: PositionKey,
        pub group: PageGroup,
        pub observations: Vec<Observation>,
        pub issues: Vec<Issue>,
    }
}

data! {
    /// Display group with optional count (only computed for complete groups).
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct PositionGroup {
        pub group: PageGroup,
        pub label: String,
        pub position_count: Option<u64>,
        pub records: Vec<PositionRecord>,
    }
}

data! {
    /// Command kind reported in text and JSON projections.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum CommandKind {
        Bind,
        Rebind,
        Unbind,
        ViewBinding,
        Query,
    }
}

data! {
    /// The single report produced once at sealing and shared by text and JSON.
    ///
    /// `scope` carries the config identity and network the report was produced
    /// for, so binding and error reports with no `target` can still state their
    /// network. Query reports may keep it equal to `target.scope`; binding reports
    /// set `Some(scope)` when the scope is known.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Report {
        pub schema_version: FormatVersion,
        pub command: CommandKind,
        pub binding: Binding,
        pub scope: Option<Scope>,
        pub target: Option<QueryTarget>,
        pub observed_at: Timestamp,
        pub slot_range: Option<SlotRange>,
        pub scope_version: PageVersion,
        pub status: Completeness,
        pub coverage: Coverage,
        pub groups: Vec<PositionGroup>,
        pub positions: Vec<PositionRecord>,
        pub issues: Vec<Issue>,
    }
}

data! {
    /// Classification of safe errors shown to the user.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SafeErrorCode {
        InvalidInput,
        SensitiveInput,
        SettingUnreadable,
        SettingInvalidVersion,
        SettingCorrupt,
        Unbound,
        NotConfirmed,
        WriteConflict,
        WriteNotSubmitted,
        WriteUncertain,
        ContractViolation,
        UnsupportedSource,
        SourceFailed,
        TimedOut,
        OutputFailed,
        PendingVerification,
    }
}

data! {
    /// Stable error with fixed safe text; never carries raw user input.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SafeError {
        pub code: SafeErrorCode,
        pub message: String,
    }
}

impl SafeError {
    pub fn new(code: SafeErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for SafeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for SafeError {}
