//! Cross-boundary data shapes and public result types.
//!
//! This layer holds identifiers, slots, timestamps, directions, shares, asset
//! types, observations, evidence, coverage, reports and safe error/result
//! classifications. It contains no I/O, no global singletons and no external
//! SDK types; private fields are narrowed by this layer's constructors.

use std::fmt;
use std::str::FromStr;

use uniclaviger_kernel::data;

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
    /// The single sealed report produced once by SealReport and shared by
    /// text and JSON projection. `status`, `proven_empty_scope` and
    /// `requires_retry` are the sealed answer; projections read them as facts
    /// instead of re-deriving completeness, empty-scope or gap conclusions.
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
        /// Sealed empty-set evidence: only a complete proven-empty query report
        /// may claim no positions.
        pub proven_empty_scope: bool,
        /// Sealed gap fact: at least one sealed issue carries a retry hint.
        pub requires_retry: bool,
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

fn fact_invalid(message: &'static str) -> SafeError {
    SafeError::new(SafeErrorCode::InvalidInput, message)
}

fn valid_identifier(text: &str, max_len: usize) -> bool {
    !text.is_empty()
        && text.len() <= max_len
        && text.chars().all(|c| !c.is_whitespace() && !c.is_control())
}

fn validate_source_locator(source: &SourceRef) -> Result<(), SafeError> {
    if !valid_identifier(&source.locator, 512) {
        return Err(fact_invalid(
            "source locator must be non-empty without whitespace",
        ));
    }
    Ok(())
}

fn validate_field_name(field: &FieldId) -> Result<(), SafeError> {
    if !valid_identifier(field.as_str(), 128) {
        return Err(fact_invalid(
            "field name must be non-empty without whitespace",
        ));
    }
    Ok(())
}

fn unit_accepts_value(unit: &Unit, value: &ObservationValue) -> bool {
    match value {
        ObservationValue::Null | ObservationValue::Missing(_) => true,
        ObservationValue::Boolean(_) => matches!(unit, Unit::Boolean),
        ObservationValue::Text(_) => matches!(unit, Unit::Text | Unit::Identifier),
        ObservationValue::Decimal(_) => {
            !matches!(unit, Unit::Boolean | Unit::Text | Unit::Identifier)
        }
    }
}

fn validate_observation_value(unit: &Unit, value: &ObservationValue) -> Result<(), SafeError> {
    if !unit_accepts_value(unit, value) {
        return Err(fact_invalid(
            "observation value does not match its declared unit",
        ));
    }
    Ok(())
}

fn encode_hex_bytes(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex_bytes(
    input: &str,
    expected_bytes: Option<usize>,
    max_bytes: usize,
) -> Option<Vec<u8>> {
    if input.is_empty() || input.len() % 2 != 0 {
        return None;
    }
    let byte_len = input.len() / 2;
    if byte_len > max_bytes || expected_bytes.is_some_and(|expected| byte_len != expected) {
        return None;
    }
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(byte_len);
    for pair in bytes.chunks_exact(2) {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        decoded.push(((hi << 4) | lo) as u8);
    }
    Some(decoded)
}

macro_rules! string_identifier_impls {
    ($name:ident) => {
        impl $name {
            pub fn new(value: impl AsRef<str>) -> Result<Self, SafeError> {
                Self::parse(value.as_ref())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl FromStr for $name {
            type Err = SafeError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Self::parse(s)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.0)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let raw = String::deserialize(deserializer)?;
                Self::parse(&raw).map_err(D::Error::custom)
            }
        }
    };
}

data! {
    /// Checked local scope identifier: non-empty, bounded, and without whitespace.
    ///
    /// ```compile_fail
    /// use uniclaviger_data::shapes::ScopeId;
    /// let _ = ScopeId("cfg".to_string());
    /// ```
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct ScopeId(String);
}

impl ScopeId {
    pub fn parse(input: &str) -> Result<Self, SafeError> {
        if !valid_identifier(input, 256) {
            return Err(fact_invalid(
                "scope id must be non-empty without whitespace",
            ));
        }
        Ok(Self(input.to_string()))
    }
}

string_identifier_impls!(ScopeId);

data! {
    /// Checked neutral public address text (Base58 or hex style); rejects blank,
    /// whitespace, control and non-ASCII input.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct Address(String);
}

impl Address {
    pub fn parse(input: &str) -> Result<Self, SafeError> {
        if input.is_empty()
            || input.len() > 128
            || !input.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return Err(fact_invalid(
                "address must be non-empty ASCII alphanumeric text",
            ));
        }
        Ok(Self(input.to_string()))
    }
}

string_identifier_impls!(Address);

data! {
    /// Opaque bounded page cursor; never blank or whitespace-bearing.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct PageCursor(String);
}

impl PageCursor {
    pub fn parse(input: &str) -> Result<Self, SafeError> {
        if input.is_empty() || input.len() > 2048 || !input.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(fact_invalid(
                "page cursor must be non-empty ASCII without whitespace",
            ));
        }
        Ok(Self(input.to_string()))
    }
}

string_identifier_impls!(PageCursor);

data! {
    /// Checked chain-neutral transaction identifier text.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct TransactionId(String);
}

impl TransactionId {
    pub fn parse(input: &str) -> Result<Self, SafeError> {
        if input.is_empty() || input.len() > 128 || !input.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(fact_invalid(
                "transaction id must be non-empty ASCII without whitespace",
            ));
        }
        Ok(Self(input.to_string()))
    }
}

string_identifier_impls!(TransactionId);

data! {
    /// Safe cross-chain transfer identifier usable as one path component.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct TransferId(String);
}

impl TransferId {
    pub fn parse(input: &str) -> Result<Self, SafeError> {
        if input.is_empty()
            || input.len() > 128
            || !input
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            || input == "-"
            || input == "_"
        {
            return Err(fact_invalid("invalid transfer id"));
        }
        Ok(Self(input.to_string()))
    }
}

string_identifier_impls!(TransferId);

data! {
    /// Chain-neutral identifier label for transaction and proof facts.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct ChainId(String);
}

impl ChainId {
    pub fn parse(input: &str) -> Result<Self, SafeError> {
        if !valid_identifier(input, 64)
            || !input
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
        {
            return Err(fact_invalid(
                "chain id must be non-empty ASCII label without whitespace",
            ));
        }
        Ok(Self(input.to_string()))
    }
}

string_identifier_impls!(ChainId);

data! {
    /// Checked asset identifier text.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct AssetId(String);
}

impl AssetId {
    pub fn parse(input: &str) -> Result<Self, SafeError> {
        if !valid_identifier(input, 128)
            || !input
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
        {
            return Err(fact_invalid(
                "asset id must be non-empty ASCII label without whitespace",
            ));
        }
        Ok(Self(input.to_string()))
    }
}

string_identifier_impls!(AssetId);

data! {
    /// Non-negative Unix millisecond occurrence time observed from a source.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct OccurredAt(i64);
}

impl OccurredAt {
    pub fn from_millis(unix_millis: i64) -> Result<Self, SafeError> {
        if unix_millis < 0 {
            return Err(fact_invalid("occurrence time must not be negative"));
        }
        Ok(Self(unix_millis))
    }

    pub const fn as_millis(self) -> i64 {
        self.0
    }
}

impl fmt::Display for OccurredAt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl Serialize for OccurredAt {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i64(self.0)
    }
}

impl<'de> Deserialize<'de> for OccurredAt {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = i64::deserialize(deserializer)?;
        Self::from_millis(raw).map_err(D::Error::custom)
    }
}

data! {
    /// One observed block position: required slot with optional height and hash.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawBlockPosition", deny_unknown_fields)]
    pub struct BlockPosition {
        slot: Slot,
        height: Option<u64>,
        block_hash: Option<String>,
    }
}

impl BlockPosition {
    pub fn new(
        slot: Slot,
        height: Option<u64>,
        block_hash: Option<String>,
    ) -> Result<Self, SafeError> {
        if let Some(hash) = block_hash.as_deref()
            && (!valid_identifier(hash, 128) || !hash.bytes().all(|b| b.is_ascii_graphic()))
        {
            return Err(fact_invalid(
                "block hash must be non-empty ASCII without whitespace",
            ));
        }
        Ok(Self {
            slot,
            height,
            block_hash,
        })
    }

    pub const fn slot(&self) -> Slot {
        self.slot
    }

    pub const fn height(&self) -> Option<u64> {
        self.height
    }

    pub fn block_hash(&self) -> Option<&str> {
        self.block_hash.as_deref()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBlockPosition {
    slot: Slot,
    height: Option<u64>,
    block_hash: Option<String>,
}

impl TryFrom<RawBlockPosition> for BlockPosition {
    type Error = SafeError;

    fn try_from(raw: RawBlockPosition) -> Result<Self, Self::Error> {
        Self::new(raw.slot, raw.height, raw.block_hash)
    }
}

data! {
    /// Neutral asset identity with its base-unit decimal precision.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawAsset", deny_unknown_fields)]
    pub struct Asset {
        id: AssetId,
        symbol: String,
        decimals: u8,
    }
}

impl Asset {
    pub fn new(id: AssetId, symbol: impl Into<String>, decimals: u8) -> Result<Self, SafeError> {
        let symbol = symbol.into();
        if !valid_identifier(&symbol, 64) || !symbol.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(fact_invalid(
                "asset symbol must be non-empty ASCII without whitespace",
            ));
        }
        Ok(Self {
            id,
            symbol,
            decimals,
        })
    }

    pub fn id(&self) -> &AssetId {
        &self.id
    }

    pub fn symbol(&self) -> &str {
        &self.symbol
    }

    pub const fn decimals(&self) -> u8 {
        self.decimals
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAsset {
    id: AssetId,
    symbol: String,
    decimals: u8,
}

impl TryFrom<RawAsset> for Asset {
    type Error = SafeError;

    fn try_from(raw: RawAsset) -> Result<Self, Self::Error> {
        Self::new(raw.id, raw.symbol, raw.decimals)
    }
}

data! {
    /// Non-negative asset amount whose declared unit must match the asset's
    /// base-unit decimals.
    ///
    /// ```compile_fail
    /// use uniclaviger_data::shapes::AssetAmount;
    /// fn no_judgement(amount: AssetAmount) {
    ///     let _ = amount.is_zero();
    /// }
    /// ```
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawAssetAmount", deny_unknown_fields)]
    pub struct AssetAmount {
        asset: Asset,
        amount: u64,
        unit: Unit,
    }
}

impl AssetAmount {
    pub fn new(asset: Asset, amount: u64, unit: Unit) -> Result<Self, SafeError> {
        if unit != Unit::TokenAmount(asset.decimals) {
            return Err(fact_invalid("amount unit does not match asset decimals"));
        }
        Ok(Self {
            asset,
            amount,
            unit,
        })
    }

    pub fn asset(&self) -> &Asset {
        &self.asset
    }

    pub const fn amount(&self) -> u64 {
        self.amount
    }

    pub fn unit(&self) -> &Unit {
        &self.unit
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAssetAmount {
    asset: Asset,
    amount: u64,
    unit: Unit,
}

impl TryFrom<RawAssetAmount> for AssetAmount {
    type Error = SafeError;

    fn try_from(raw: RawAssetAmount) -> Result<Self, Self::Error> {
        Self::new(raw.asset, raw.amount, raw.unit)
    }
}

data! {
    /// Non-negative per-asset spending limit with the exact asset unit.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawAmountLimit", deny_unknown_fields)]
    pub struct AmountLimit {
        asset: Asset,
        limit: u64,
        unit: Unit,
    }
}

impl AmountLimit {
    pub fn new(asset: Asset, limit: u64, unit: Unit) -> Result<Self, SafeError> {
        if unit != Unit::TokenAmount(asset.decimals) {
            return Err(fact_invalid("limit unit does not match asset decimals"));
        }
        Ok(Self { asset, limit, unit })
    }

    pub fn asset(&self) -> &Asset {
        &self.asset
    }

    pub const fn limit(&self) -> u64 {
        self.limit
    }

    pub fn unit(&self) -> &Unit {
        &self.unit
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAmountLimit {
    asset: Asset,
    limit: u64,
    unit: Unit,
}

impl TryFrom<RawAmountLimit> for AmountLimit {
    type Error = SafeError;

    fn try_from(raw: RawAmountLimit) -> Result<Self, Self::Error> {
        Self::new(raw.asset, raw.limit, raw.unit)
    }
}

data! {
    /// Observed non-negative fee sample with its asset unit, source and time.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawFeeSample", deny_unknown_fields)]
    pub struct FeeSample {
        asset: Asset,
        amount: u64,
        unit: Unit,
        source: SourceRef,
        observed_at: OccurredAt,
    }
}

impl FeeSample {
    pub fn new(
        asset: Asset,
        amount: u64,
        unit: Unit,
        source: SourceRef,
        observed_at: OccurredAt,
    ) -> Result<Self, SafeError> {
        if unit != Unit::TokenAmount(asset.decimals) {
            return Err(fact_invalid("fee unit does not match asset decimals"));
        }
        validate_source_locator(&source)?;
        Ok(Self {
            asset,
            amount,
            unit,
            source,
            observed_at,
        })
    }

    pub fn asset(&self) -> &Asset {
        &self.asset
    }

    pub const fn amount(&self) -> u64 {
        self.amount
    }

    pub fn unit(&self) -> &Unit {
        &self.unit
    }

    pub fn source(&self) -> &SourceRef {
        &self.source
    }

    pub const fn observed_at(&self) -> OccurredAt {
        self.observed_at
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFeeSample {
    asset: Asset,
    amount: u64,
    unit: Unit,
    source: SourceRef,
    observed_at: OccurredAt,
}

impl TryFrom<RawFeeSample> for FeeSample {
    type Error = SafeError;

    fn try_from(raw: RawFeeSample) -> Result<Self, Self::Error> {
        Self::new(raw.asset, raw.amount, raw.unit, raw.source, raw.observed_at)
    }
}

data! {
    /// Observed on-chain account content for one address, owner, slot and bytes.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawAccountContent", deny_unknown_fields)]
    pub struct AccountContent {
        address: Address,
        owner: Address,
        data: Vec<u8>,
        slot: Slot,
    }
}

impl AccountContent {
    pub fn new(address: Address, owner: Address, data: Vec<u8>, slot: Slot) -> Self {
        Self {
            address,
            owner,
            data,
            slot,
        }
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    pub fn owner(&self) -> &Address {
        &self.owner
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub const fn slot(&self) -> Slot {
        self.slot
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAccountContent {
    address: Address,
    owner: Address,
    data: Vec<u8>,
    slot: Slot,
}

impl TryFrom<RawAccountContent> for AccountContent {
    type Error = SafeError;

    fn try_from(raw: RawAccountContent) -> Result<Self, Self::Error> {
        Ok(Self::new(raw.address, raw.owner, raw.data, raw.slot))
    }
}

data! {
    /// Why a source explicitly observed an account as absent.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum AccountAbsenceReason {
        MissingAccount,
        OwnerMismatch,
    }
}

data! {
    /// Explicit absence evidence: requires address, slot, non-negative observed
    /// time, non-blank source locator and a reason. A missing field, blank source
    /// or extra account bytes cannot be forged through JSON.
    ///
    /// ```compile_fail
    /// use uniclaviger_data::shapes::AccountAbsenceEvidence;
    /// fn no_judgement(evidence: AccountAbsenceEvidence) {
    ///     let _ = evidence.is_absent();
    /// }
    /// ```
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawAccountAbsenceEvidence", deny_unknown_fields)]
    pub struct AccountAbsenceEvidence {
        address: Address,
        slot: Slot,
        observed_at: OccurredAt,
        source: SourceRef,
        reason: AccountAbsenceReason,
    }
}

impl AccountAbsenceEvidence {
    pub fn new(
        address: Address,
        slot: Slot,
        observed_at: OccurredAt,
        source: SourceRef,
        reason: AccountAbsenceReason,
    ) -> Result<Self, SafeError> {
        validate_source_locator(&source)?;
        Ok(Self {
            address,
            slot,
            observed_at,
            source,
            reason,
        })
    }

    pub fn address(&self) -> &Address {
        &self.address
    }

    pub const fn slot(&self) -> Slot {
        self.slot
    }

    pub const fn observed_at(&self) -> OccurredAt {
        self.observed_at
    }

    pub fn source(&self) -> &SourceRef {
        &self.source
    }

    pub const fn reason(&self) -> AccountAbsenceReason {
        self.reason
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAccountAbsenceEvidence {
    address: Address,
    slot: Slot,
    observed_at: OccurredAt,
    source: SourceRef,
    reason: AccountAbsenceReason,
}

impl TryFrom<RawAccountAbsenceEvidence> for AccountAbsenceEvidence {
    type Error = SafeError;

    fn try_from(raw: RawAccountAbsenceEvidence) -> Result<Self, Self::Error> {
        Self::new(
            raw.address,
            raw.slot,
            raw.observed_at,
            raw.source,
            raw.reason,
        )
    }
}

data! {
    /// Account fact: observed content or explicit absence evidence.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum AccountObservation {
        Present(AccountContent),
        Absent(AccountAbsenceEvidence),
    }
}

data! {
    /// Checked 32-byte message digest serialized as lowercase hex.
    #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct DigestValue([u8; 32]);
}

impl DigestValue {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn parse_hex(input: &str) -> Result<Self, SafeError> {
        let bytes = decode_hex_bytes(input, Some(32), 32)
            .ok_or_else(|| fact_invalid("invalid message digest"))?;
        let bytes: [u8; 32] = bytes
            .try_into()
            .map_err(|_| fact_invalid("invalid message digest"))?;
        Ok(Self(bytes))
    }

    pub fn bytes(&self) -> [u8; 32] {
        self.0
    }

    pub fn to_hex(&self) -> String {
        encode_hex_bytes(&self.0)
    }
}

impl fmt::Debug for DigestValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DigestValue").field(&self.to_hex()).finish()
    }
}

impl fmt::Display for DigestValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl FromStr for DigestValue {
    type Err = SafeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_hex(s)
    }
}

impl Serialize for DigestValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for DigestValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_hex(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// Chain-neutral bounded signature bytes serialized as lowercase hex.
    #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct SignatureValue(Vec<u8>);
}

impl SignatureValue {
    pub fn new(bytes: Vec<u8>) -> Result<Self, SafeError> {
        if bytes.is_empty() || bytes.len() > 128 {
            return Err(fact_invalid("signature size is out of range"));
        }
        Ok(Self(bytes))
    }

    pub fn parse_hex(input: &str) -> Result<Self, SafeError> {
        let bytes = decode_hex_bytes(input, None, 128)
            .ok_or_else(|| fact_invalid("invalid signature bytes"))?;
        Self::new(bytes)
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn to_hex(&self) -> String {
        encode_hex_bytes(&self.0)
    }
}

impl fmt::Debug for SignatureValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SignatureValue")
            .field(&self.to_hex())
            .finish()
    }
}

impl fmt::Display for SignatureValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl FromStr for SignatureValue {
    type Err = SafeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_hex(s)
    }
}

impl Serialize for SignatureValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for SignatureValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_hex(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// Message digest together with its observed signature.
    ///
    /// ```compile_fail
    /// use uniclaviger_data::shapes::MessageSignature;
    /// fn no_judgement(signature: MessageSignature) {
    ///     let _ = signature.is_valid();
    /// }
    /// ```
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct MessageSignature {
        digest: DigestValue,
        signature: SignatureValue,
    }
}

impl MessageSignature {
    pub fn new(digest: DigestValue, signature: SignatureValue) -> Self {
        Self { digest, signature }
    }

    pub const fn digest(&self) -> DigestValue {
        self.digest
    }

    pub fn signature(&self) -> &SignatureValue {
        &self.signature
    }
}

data! {
    /// Transaction payer fact on one chain.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct Payer {
        chain: ChainId,
        address: Address,
    }
}

impl Payer {
    pub fn new(chain: ChainId, address: Address) -> Self {
        Self { chain, address }
    }

    pub fn chain(&self) -> &ChainId {
        &self.chain
    }

    pub fn address(&self) -> &Address {
        &self.address
    }
}

data! {
    /// Recipient account fact on one chain.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct RecipientAccount {
        chain: ChainId,
        address: Address,
    }
}

impl RecipientAccount {
    pub fn new(chain: ChainId, address: Address) -> Self {
        Self { chain, address }
    }

    pub fn chain(&self) -> &ChainId {
        &self.chain
    }

    pub fn address(&self) -> &Address {
        &self.address
    }
}

data! {
    /// One named transaction parameter with a unit-compatible value.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawTransactionParameter", deny_unknown_fields)]
    pub struct TransactionParameter {
        name: FieldId,
        value: ObservationValue,
        unit: Unit,
    }
}

impl TransactionParameter {
    pub fn new(name: FieldId, value: ObservationValue, unit: Unit) -> Result<Self, SafeError> {
        validate_field_name(&name)?;
        validate_observation_value(&unit, &value)?;
        Ok(Self { name, value, unit })
    }

    pub fn name(&self) -> &FieldId {
        &self.name
    }

    pub fn value(&self) -> &ObservationValue {
        &self.value
    }

    pub fn unit(&self) -> &Unit {
        &self.unit
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTransactionParameter {
    name: FieldId,
    value: ObservationValue,
    unit: Unit,
}

impl TryFrom<RawTransactionParameter> for TransactionParameter {
    type Error = SafeError;

    fn try_from(raw: RawTransactionParameter) -> Result<Self, Self::Error> {
        Self::new(raw.name, raw.value, raw.unit)
    }
}

data! {
    /// Neutral transaction parameter set: chain, payer, optional recipient and
    /// limit, plus typed named parameters.
    ///
    /// ```compile_fail
    /// use uniclaviger_data::shapes::TransactionParameters;
    /// fn no_judgement(params: TransactionParameters) {
    ///     let _ = params.exceeds_limit();
    /// }
    /// ```
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawTransactionParameters", deny_unknown_fields)]
    pub struct TransactionParameters {
        chain: ChainId,
        payer: Payer,
        recipient: Option<RecipientAccount>,
        limit: Option<AmountLimit>,
        parameters: Vec<TransactionParameter>,
    }
}

impl TransactionParameters {
    pub fn new(
        chain: ChainId,
        payer: Payer,
        recipient: Option<RecipientAccount>,
        limit: Option<AmountLimit>,
        parameters: Vec<TransactionParameter>,
    ) -> Result<Self, SafeError> {
        if payer.chain != chain {
            return Err(fact_invalid("transaction payer chain must match"));
        }
        Ok(Self {
            chain,
            payer,
            recipient,
            limit,
            parameters,
        })
    }

    pub fn chain(&self) -> &ChainId {
        &self.chain
    }

    pub fn payer(&self) -> &Payer {
        &self.payer
    }

    pub fn recipient(&self) -> Option<&RecipientAccount> {
        self.recipient.as_ref()
    }

    pub fn limit(&self) -> Option<&AmountLimit> {
        self.limit.as_ref()
    }

    pub fn parameters(&self) -> &[TransactionParameter] {
        &self.parameters
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTransactionParameters {
    chain: ChainId,
    payer: Payer,
    recipient: Option<RecipientAccount>,
    limit: Option<AmountLimit>,
    parameters: Vec<TransactionParameter>,
}

impl TryFrom<RawTransactionParameters> for TransactionParameters {
    type Error = SafeError;

    fn try_from(raw: RawTransactionParameters) -> Result<Self, Self::Error> {
        Self::new(
            raw.chain,
            raw.payer,
            raw.recipient,
            raw.limit,
            raw.parameters,
        )
    }
}

data! {
    /// Chain-bound transaction reference.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct TransactionReference {
        chain: ChainId,
        transaction_id: TransactionId,
    }
}

impl TransactionReference {
    pub fn new(chain: ChainId, transaction_id: TransactionId) -> Self {
        Self {
            chain,
            transaction_id,
        }
    }

    pub fn chain(&self) -> &ChainId {
        &self.chain
    }

    pub fn transaction_id(&self) -> &TransactionId {
        &self.transaction_id
    }
}

data! {
    /// Observed source-chain event with its block position and emitter.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawSourceEventFact", deny_unknown_fields)]
    pub struct SourceEventFact {
        chain: ChainId,
        transaction: TransactionReference,
        event_index: u64,
        emitter: Address,
        block: BlockPosition,
        observed_at: OccurredAt,
    }
}

impl SourceEventFact {
    pub fn new(
        chain: ChainId,
        transaction: TransactionReference,
        event_index: u64,
        emitter: Address,
        block: BlockPosition,
        observed_at: OccurredAt,
    ) -> Result<Self, SafeError> {
        if transaction.chain != chain {
            return Err(fact_invalid(
                "source event chain must match its transaction",
            ));
        }
        Ok(Self {
            chain,
            transaction,
            event_index,
            emitter,
            block,
            observed_at,
        })
    }

    pub fn chain(&self) -> &ChainId {
        &self.chain
    }

    pub fn transaction(&self) -> &TransactionReference {
        &self.transaction
    }

    pub const fn event_index(&self) -> u64 {
        self.event_index
    }

    pub fn emitter(&self) -> &Address {
        &self.emitter
    }

    pub fn block(&self) -> &BlockPosition {
        &self.block
    }

    pub const fn observed_at(&self) -> OccurredAt {
        self.observed_at
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSourceEventFact {
    chain: ChainId,
    transaction: TransactionReference,
    event_index: u64,
    emitter: Address,
    block: BlockPosition,
    observed_at: OccurredAt,
}

impl TryFrom<RawSourceEventFact> for SourceEventFact {
    type Error = SafeError;

    fn try_from(raw: RawSourceEventFact) -> Result<Self, Self::Error> {
        Self::new(
            raw.chain,
            raw.transaction,
            raw.event_index,
            raw.emitter,
            raw.block,
            raw.observed_at,
        )
    }
}

data! {
    /// Source event together with the non-empty proof bytes for one transfer.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawSourceEventProof", deny_unknown_fields)]
    pub struct SourceEventProof {
        transfer_id: TransferId,
        message_digest: DigestValue,
        source_event: SourceEventFact,
        proof: Vec<u8>,
        observed_at: OccurredAt,
    }
}

impl SourceEventProof {
    pub fn new(
        transfer_id: TransferId,
        message_digest: DigestValue,
        source_event: SourceEventFact,
        proof: Vec<u8>,
        observed_at: OccurredAt,
    ) -> Result<Self, SafeError> {
        if proof.is_empty() {
            return Err(fact_invalid("source proof must not be empty"));
        }
        Ok(Self {
            transfer_id,
            message_digest,
            source_event,
            proof,
            observed_at,
        })
    }

    pub fn transfer_id(&self) -> &TransferId {
        &self.transfer_id
    }

    pub const fn message_digest(&self) -> DigestValue {
        self.message_digest
    }

    pub fn source_event(&self) -> &SourceEventFact {
        &self.source_event
    }

    pub fn proof(&self) -> &[u8] {
        &self.proof
    }

    pub const fn observed_at(&self) -> OccurredAt {
        self.observed_at
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSourceEventProof {
    transfer_id: TransferId,
    message_digest: DigestValue,
    source_event: SourceEventFact,
    proof: Vec<u8>,
    observed_at: OccurredAt,
}

impl TryFrom<RawSourceEventProof> for SourceEventProof {
    type Error = SafeError;

    fn try_from(raw: RawSourceEventProof) -> Result<Self, Self::Error> {
        Self::new(
            raw.transfer_id,
            raw.message_digest,
            raw.source_event,
            raw.proof,
            raw.observed_at,
        )
    }
}

data! {
    /// Observed destination credit fact bound to one transfer, transaction and asset.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawObservedCredit", deny_unknown_fields)]
    pub struct ObservedCredit {
        transfer_id: TransferId,
        transaction: TransactionReference,
        recipient: Address,
        asset: Asset,
        amount: AssetAmount,
        block: BlockPosition,
        observed_at: OccurredAt,
    }
}

impl ObservedCredit {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        transfer_id: TransferId,
        transaction: TransactionReference,
        recipient: Address,
        asset: Asset,
        amount: AssetAmount,
        block: BlockPosition,
        observed_at: OccurredAt,
    ) -> Result<Self, SafeError> {
        if amount.asset != asset {
            return Err(fact_invalid("credited amount asset does not match"));
        }
        Ok(Self {
            transfer_id,
            transaction,
            recipient,
            asset,
            amount,
            block,
            observed_at,
        })
    }

    pub fn transfer_id(&self) -> &TransferId {
        &self.transfer_id
    }

    pub fn transaction(&self) -> &TransactionReference {
        &self.transaction
    }

    pub fn recipient(&self) -> &Address {
        &self.recipient
    }

    pub fn asset(&self) -> &Asset {
        &self.asset
    }

    pub fn amount(&self) -> &AssetAmount {
        &self.amount
    }

    pub fn block(&self) -> &BlockPosition {
        &self.block
    }

    pub const fn observed_at(&self) -> OccurredAt {
        self.observed_at
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawObservedCredit {
    transfer_id: TransferId,
    transaction: TransactionReference,
    recipient: Address,
    asset: Asset,
    amount: AssetAmount,
    block: BlockPosition,
    observed_at: OccurredAt,
}

impl TryFrom<RawObservedCredit> for ObservedCredit {
    type Error = SafeError;

    fn try_from(raw: RawObservedCredit) -> Result<Self, Self::Error> {
        Self::new(
            raw.transfer_id,
            raw.transaction,
            raw.recipient,
            raw.asset,
            raw.amount,
            raw.block,
            raw.observed_at,
        )
    }
}

data! {
    /// Non-blank version tag together with its revision.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawVersionStamp", deny_unknown_fields)]
    pub struct VersionStamp {
        schema: FormatVersion,
        revision: Revision,
    }
}

impl VersionStamp {
    pub fn new(schema: FormatVersion, revision: Revision) -> Result<Self, SafeError> {
        if !valid_identifier(schema.as_str(), 128) {
            return Err(fact_invalid(
                "version schema must be non-empty without whitespace",
            ));
        }
        Ok(Self { schema, revision })
    }

    pub fn schema(&self) -> &FormatVersion {
        &self.schema
    }

    pub const fn revision(&self) -> Revision {
        self.revision
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawVersionStamp {
    schema: FormatVersion,
    revision: Revision,
}

impl TryFrom<RawVersionStamp> for VersionStamp {
    type Error = SafeError;

    fn try_from(raw: RawVersionStamp) -> Result<Self, Self::Error> {
        Self::new(raw.schema, raw.revision)
    }
}

data! {
    /// One observed metric sample with unit-compatible value, source and time.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawMetricSample", deny_unknown_fields)]
    pub struct MetricSample {
        name: FieldId,
        value: ObservationValue,
        unit: Unit,
        source: SourceRef,
        observed_at: OccurredAt,
        block: Option<BlockPosition>,
    }
}

impl MetricSample {
    pub fn new(
        name: FieldId,
        value: ObservationValue,
        unit: Unit,
        source: SourceRef,
        observed_at: OccurredAt,
        block: Option<BlockPosition>,
    ) -> Result<Self, SafeError> {
        validate_field_name(&name)?;
        validate_observation_value(&unit, &value)?;
        validate_source_locator(&source)?;
        Ok(Self {
            name,
            value,
            unit,
            source,
            observed_at,
            block,
        })
    }

    pub fn name(&self) -> &FieldId {
        &self.name
    }

    pub fn value(&self) -> &ObservationValue {
        &self.value
    }

    pub fn unit(&self) -> &Unit {
        &self.unit
    }

    pub fn source(&self) -> &SourceRef {
        &self.source
    }

    pub const fn observed_at(&self) -> OccurredAt {
        self.observed_at
    }

    pub fn block(&self) -> Option<&BlockPosition> {
        self.block.as_ref()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMetricSample {
    name: FieldId,
    value: ObservationValue,
    unit: Unit,
    source: SourceRef,
    observed_at: OccurredAt,
    block: Option<BlockPosition>,
}

impl TryFrom<RawMetricSample> for MetricSample {
    type Error = SafeError;

    fn try_from(raw: RawMetricSample) -> Result<Self, Self::Error> {
        Self::new(
            raw.name,
            raw.value,
            raw.unit,
            raw.source,
            raw.observed_at,
            raw.block,
        )
    }
}

data! {
    /// Summary of a revision history range with observation time.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawHistorySummary", deny_unknown_fields)]
    pub struct HistorySummary {
        from_revision: Revision,
        to_revision: Revision,
        entry_count: u64,
        last_observed_at: OccurredAt,
    }
}

impl HistorySummary {
    pub fn new(
        from_revision: Revision,
        to_revision: Revision,
        entry_count: u64,
        last_observed_at: OccurredAt,
    ) -> Result<Self, SafeError> {
        if from_revision > to_revision {
            return Err(fact_invalid("history summary range must not be reversed"));
        }
        Ok(Self {
            from_revision,
            to_revision,
            entry_count,
            last_observed_at,
        })
    }

    pub const fn from_revision(&self) -> Revision {
        self.from_revision
    }

    pub const fn to_revision(&self) -> Revision {
        self.to_revision
    }

    pub const fn entry_count(&self) -> u64 {
        self.entry_count
    }

    pub const fn last_observed_at(&self) -> OccurredAt {
        self.last_observed_at
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawHistorySummary {
    from_revision: Revision,
    to_revision: Revision,
    entry_count: u64,
    last_observed_at: OccurredAt,
}

impl TryFrom<RawHistorySummary> for HistorySummary {
    type Error = SafeError;

    fn try_from(raw: RawHistorySummary) -> Result<Self, Self::Error> {
        Self::new(
            raw.from_revision,
            raw.to_revision,
            raw.entry_count,
            raw.last_observed_at,
        )
    }
}

data! {
    /// Neutral observation value with field, unit, provenance and time.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawObservedFact", deny_unknown_fields)]
    pub struct ObservedFact {
        name: FieldId,
        value: ObservationValue,
        unit: Unit,
        source: SourceRef,
        observed_at: OccurredAt,
        slot: Option<Slot>,
    }
}

impl ObservedFact {
    pub fn new(
        name: FieldId,
        value: ObservationValue,
        unit: Unit,
        source: SourceRef,
        observed_at: OccurredAt,
        slot: Option<Slot>,
    ) -> Result<Self, SafeError> {
        validate_field_name(&name)?;
        validate_observation_value(&unit, &value)?;
        validate_source_locator(&source)?;
        Ok(Self {
            name,
            value,
            unit,
            source,
            observed_at,
            slot,
        })
    }

    pub fn name(&self) -> &FieldId {
        &self.name
    }

    pub fn value(&self) -> &ObservationValue {
        &self.value
    }

    pub fn unit(&self) -> &Unit {
        &self.unit
    }

    pub fn source(&self) -> &SourceRef {
        &self.source
    }

    pub const fn observed_at(&self) -> OccurredAt {
        self.observed_at
    }

    pub const fn slot(&self) -> Option<Slot> {
        self.slot
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawObservedFact {
    name: FieldId,
    value: ObservationValue,
    unit: Unit,
    source: SourceRef,
    observed_at: OccurredAt,
    slot: Option<Slot>,
}

impl TryFrom<RawObservedFact> for ObservedFact {
    type Error = SafeError;

    fn try_from(raw: RawObservedFact) -> Result<Self, Self::Error> {
        Self::new(
            raw.name,
            raw.value,
            raw.unit,
            raw.source,
            raw.observed_at,
            raw.slot,
        )
    }
}

data! {
    /// One simulated account field before and after value in a consistent unit.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawSimulationValue", deny_unknown_fields)]
    pub struct SimulationValue {
        account: Address,
        field: FieldId,
        before: ObservationValue,
        after: ObservationValue,
        unit: Unit,
    }
}

impl SimulationValue {
    pub fn new(
        account: Address,
        field: FieldId,
        before: ObservationValue,
        after: ObservationValue,
        unit: Unit,
    ) -> Result<Self, SafeError> {
        validate_field_name(&field)?;
        validate_observation_value(&unit, &before)?;
        validate_observation_value(&unit, &after)?;
        Ok(Self {
            account,
            field,
            before,
            after,
            unit,
        })
    }

    pub fn account(&self) -> &Address {
        &self.account
    }

    pub fn field(&self) -> &FieldId {
        &self.field
    }

    pub fn before(&self) -> &ObservationValue {
        &self.before
    }

    pub fn after(&self) -> &ObservationValue {
        &self.after
    }

    pub fn unit(&self) -> &Unit {
        &self.unit
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSimulationValue {
    account: Address,
    field: FieldId,
    before: ObservationValue,
    after: ObservationValue,
    unit: Unit,
}

impl TryFrom<RawSimulationValue> for SimulationValue {
    type Error = SafeError;

    fn try_from(raw: RawSimulationValue) -> Result<Self, Self::Error> {
        Self::new(raw.account, raw.field, raw.before, raw.after, raw.unit)
    }
}

data! {
    /// Simulated before/after field values observed at one block and time.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(try_from = "RawSimulationDiff", deny_unknown_fields)]
    pub struct SimulationDiff {
        block: BlockPosition,
        values: Vec<SimulationValue>,
        observed_at: OccurredAt,
    }
}

impl SimulationDiff {
    pub fn new(
        block: BlockPosition,
        values: Vec<SimulationValue>,
        observed_at: OccurredAt,
    ) -> Self {
        Self {
            block,
            values,
            observed_at,
        }
    }

    pub fn block(&self) -> &BlockPosition {
        &self.block
    }

    pub fn values(&self) -> &[SimulationValue] {
        &self.values
    }

    pub const fn observed_at(&self) -> OccurredAt {
        self.observed_at
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSimulationDiff {
    block: BlockPosition,
    values: Vec<SimulationValue>,
    observed_at: OccurredAt,
}

impl TryFrom<RawSimulationDiff> for SimulationDiff {
    type Error = SafeError;

    fn try_from(raw: RawSimulationDiff) -> Result<Self, Self::Error> {
        Ok(Self::new(raw.block, raw.values, raw.observed_at))
    }
}
