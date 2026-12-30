//! Pure cross-boundary data shapes for the CCTP V2 cross-chain bridge.
//!
//! Every shape carries private fields and narrows construction through a
//! checked constructor. Deserialization goes through the same constructor, so
//! zero or over-limit amounts, wrong chains or domains, mismatched token
//! accounts, missing reasons and malformed reports cannot re-enter from JSON.
//! I/O, clocks, RPC, Iris transport, ABI decisions, risk judgement and state
//! transitions live in other layers; this module contains only frozen shapes
//! and structural invariants.
//!
//! ```compile_fail
//! use uniclaviger_data::bridge::UsdcAmount;
//! let _ = UsdcAmount(1);
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::bridge::BridgeError;
//! let _ = BridgeError {
//!     code: unreachable!(),
//!     stage: unreachable!(),
//!     retryable: false,
//!     next_action: String::new(),
//! };
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::bridge::UsdcAmount;
//! let amount = UsdcAmount::new(1).unwrap();
//! let _ = amount.is_zero();
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::bridge::BridgeRoute;
//! use uniclaviger_data::bridge::BridgeChain;
//! let _ = BridgeRoute {
//!     source: BridgeChain::EthereumMainnet,
//!     destination: BridgeChain::SolanaMainnetBeta,
//! };
//! ```

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use serde::de::Error as DeError;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uniclaviger_kernel::data;

use crate::shapes::{
    FormatVersion, MintId, RequestId, Revision, SafeError, SafeErrorCode, Slot, Timestamp,
    WalletAddress,
};
use crate::write::{MessageDigest, SignatureBytes};

/// Independent bridge text/JSON report schema version (never `tx-output/v2`).
pub const BRIDGE_OUTPUT_SCHEMA_VERSION: &str = "bridge-output/v1";

/// Durable bridge transfer record schema version.
pub const BRIDGE_TRANSFER_SCHEMA_VERSION: &str = "bridge-transfer/v1";

/// Locally persisted single-step bridge preview schema version.
pub const BRIDGE_PREVIEW_SCHEMA_VERSION: &str = "bridge-preview/v1";

/// Bridge confirmation digest domain tag (never the position domain).
pub const BRIDGE_CONFIRMATION_DOMAIN: &str = "uniclaviger-bridge-confirmation/v1";

/// Fixed bridge preview lifetime in milliseconds (300 seconds).
pub const BRIDGE_PREVIEW_TTL_MILLIS: i64 = 300_000;

/// Store namespace for durable bridge transfer records.
pub const BRIDGE_TRANSFER_NAMESPACE: &str = "bridge-transfers/v1";

/// Store namespace for one-step bridge previews.
pub const BRIDGE_PREVIEW_NAMESPACE: &str = "bridge-previews/v1";

/// Native USDC decimals on every supported chain.
pub const MAX_USDC_DECIMALS: u8 = 6;

/// Base units per one native USDC.
pub const USDC_BASE_UNITS_PER_USD: u64 = 1_000_000;

/// Largest transfer amount in base units: 10,000,000 USDC.
pub const MAX_BRIDGE_USDC_BASE_UNITS: u64 = 10_000_000 * USDC_BASE_UNITS_PER_USD;

/// Maximum chain-neutral frozen signed transaction bytes.
pub const MAX_BRIDGE_TRANSACTION_BYTES: usize = 64 * 1_024;

/// Maximum canonical preview payload bytes.
pub const MAX_BRIDGE_PREVIEW_PAYLOAD_BYTES: usize = 64 * 1_024;

/// Maximum Iris attestation proof bytes represented in data.
pub const MAX_BRIDGE_ATTESTATION_BYTES: usize = 64 * 1_024;

/// Maximum simulated state-diff bytes per side.
pub const MAX_BRIDGE_STATE_DIFF_BYTES: usize = 1_024 * 1_024;

/// CCTP domain for Ethereum Mainnet.
pub const CCTP_DOMAIN_ETHEREUM: u32 = 0;

/// CCTP domain for Arbitrum One.
pub const CCTP_DOMAIN_ARBITRUM: u32 = 3;

/// CCTP domain for Solana mainnet-beta.
pub const CCTP_DOMAIN_SOLANA: u32 = 5;

/// EVM chain id for Ethereum Mainnet.
pub const EVM_CHAIN_ID_ETHEREUM: u64 = 1;

/// EVM chain id for Arbitrum One.
pub const EVM_CHAIN_ID_ARBITRUM: u64 = 42_161;

fn invalid(message: &'static str) -> SafeError {
    SafeError::new(SafeErrorCode::InvalidInput, message)
}

fn unsupported(message: &'static str) -> SafeError {
    SafeError::new(SafeErrorCode::UnsupportedSource, message)
}

fn is_evm_chain(chain: BridgeChain) -> bool {
    matches!(
        chain,
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne
    )
}

fn route_allowed(source: BridgeChain, destination: BridgeChain) -> bool {
    (is_evm_chain(source) && destination == BridgeChain::SolanaMainnetBeta)
        || (source == BridgeChain::SolanaMainnetBeta && is_evm_chain(destination))
}

fn is_hex_digit(byte: &u8) -> bool {
    byte.is_ascii_hexdigit()
}

fn strip_evm_prefix(input: &str) -> Result<&str, SafeError> {
    input
        .strip_prefix("0x")
        .ok_or_else(|| invalid("invalid EVM hex value"))
}

fn require_canonical_mint(mint: &MintId) -> Result<(), SafeError> {
    if WalletAddress::parse(&mint.0).is_err() {
        return Err(invalid("invalid Solana mint address"));
    }
    Ok(())
}

fn decode_evm_address(input: &str) -> Result<String, SafeError> {
    let hex = strip_evm_prefix(input)?;
    if hex.len() != 40 || !hex.bytes().all(|byte| is_hex_digit(&byte)) {
        return Err(invalid("invalid EVM address"));
    }
    if hex.bytes().all(|byte| byte == b'0') {
        return Err(invalid("EVM zero address is not allowed"));
    }
    Ok(format!("0x{}", hex.to_ascii_lowercase()))
}

fn decode_evm_hash(input: &str) -> Result<String, SafeError> {
    let hex = strip_evm_prefix(input)?;
    if hex.len() != 64 || !hex.bytes().all(|byte| is_hex_digit(&byte)) {
        return Err(invalid("invalid EVM transaction hash"));
    }
    if hex.bytes().all(|byte| byte == b'0') {
        return Err(invalid("EVM zero transaction hash is not allowed"));
    }
    Ok(format!("0x{}", hex.to_ascii_lowercase()))
}

fn decode_fixed_hex<const N: usize>(input: &str) -> Result<[u8; N], SafeError> {
    if input.len() != N * 2 {
        return Err(invalid("invalid hex value length"));
    }
    let bytes = input.as_bytes();
    let mut output = [0u8; N];
    for (index, slot) in output.iter_mut().enumerate() {
        let high = hex_nibble(bytes[index * 2])?;
        let low = hex_nibble(bytes[index * 2 + 1])?;
        *slot = (high << 4) | low;
    }
    Ok(output)
}

fn hex_nibble(byte: u8) -> Result<u8, SafeError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(invalid("invalid hex digit")),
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

fn parse_usdc_units(text: &str, allow_zero: bool) -> Result<u64, SafeError> {
    if text.is_empty()
        || text
            .bytes()
            .any(|byte| !byte.is_ascii_digit() && byte != b'.')
    {
        return Err(invalid("invalid native USDC decimal amount"));
    }
    let mut parts = text.split('.');
    let integer = parts.next().unwrap_or("");
    if integer.is_empty()
        || !integer.bytes().all(|byte| byte.is_ascii_digit())
        || (integer.len() > 1 && integer.starts_with('0'))
    {
        return Err(invalid("invalid native USDC decimal amount"));
    }
    let fraction = parts.next();
    if parts.next().is_some() {
        return Err(invalid("invalid native USDC decimal amount"));
    }
    let fraction_text = match fraction {
        None => "",
        Some(value) => {
            if value.is_empty()
                || value.len() > usize::from(MAX_USDC_DECIMALS)
                || !value.bytes().all(|byte| byte.is_ascii_digit())
            {
                return Err(invalid("invalid native USDC decimal amount"));
            }
            value
        }
    };
    let whole: u64 = integer
        .parse()
        .map_err(|_| invalid("native USDC amount is out of range"))?;
    let mut units = whole
        .checked_mul(USDC_BASE_UNITS_PER_USD)
        .ok_or_else(|| invalid("native USDC amount is out of range"))?;
    let mut fraction_units: u64 = 0;
    for byte in fraction_text.bytes() {
        fraction_units = fraction_units
            .checked_mul(10)
            .and_then(|value| value.checked_add(u64::from(byte - b'0')))
            .ok_or_else(|| invalid("native USDC amount is out of range"))?;
    }
    for _ in fraction_text.len()..usize::from(MAX_USDC_DECIMALS) {
        fraction_units = fraction_units
            .checked_mul(10)
            .ok_or_else(|| invalid("native USDC amount is out of range"))?;
    }
    units = units
        .checked_add(fraction_units)
        .ok_or_else(|| invalid("native USDC amount is out of range"))?;
    if units > MAX_BRIDGE_USDC_BASE_UNITS {
        return Err(invalid(
            "native USDC amount exceeds the 10,000,000 USDC limit",
        ));
    }
    if !allow_zero && units == 0 {
        return Err(invalid("native USDC amount must be greater than zero"));
    }
    Ok(units)
}

fn parse_canonical_u64(text: &str) -> Result<u64, SafeError> {
    if text.is_empty()
        || !text.bytes().all(|byte| byte.is_ascii_digit())
        || (text.len() > 1 && text.starts_with('0'))
    {
        return Err(invalid("invalid unsigned integer text"));
    }
    text.parse::<u64>()
        .map_err(|_| invalid("unsigned integer text is out of range"))
}

fn format_usdc_units(units: u64) -> String {
    let whole = units / USDC_BASE_UNITS_PER_USD;
    let fraction = units % USDC_BASE_UNITS_PER_USD;
    format!("{whole}.{fraction:06}")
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

data! {
    /// Supported bridge chains: the two approved EVM chains and Solana mainnet.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum BridgeChain {
        #[serde(rename = "ethereum-mainnet")]
        EthereumMainnet,
        #[serde(rename = "arbitrum-one")]
        ArbitrumOne,
        #[serde(rename = "solana-mainnet-beta")]
        SolanaMainnetBeta,
    }
}

impl BridgeChain {
    pub const ALL: &'static [BridgeChain] = &[
        BridgeChain::EthereumMainnet,
        BridgeChain::ArbitrumOne,
        BridgeChain::SolanaMainnetBeta,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            BridgeChain::EthereumMainnet => "ethereum-mainnet",
            BridgeChain::ArbitrumOne => "arbitrum-one",
            BridgeChain::SolanaMainnetBeta => "solana-mainnet-beta",
        }
    }

    /// Protocol CCTP domain bound to this chain.
    pub const fn domain(self) -> CctpDomain {
        match self {
            BridgeChain::EthereumMainnet => CctpDomain(CCTP_DOMAIN_ETHEREUM),
            BridgeChain::ArbitrumOne => CctpDomain(CCTP_DOMAIN_ARBITRUM),
            BridgeChain::SolanaMainnetBeta => CctpDomain(CCTP_DOMAIN_SOLANA),
        }
    }

    /// EVM chain id for EVM chains, `None` for Solana.
    pub const fn evm_chain_id(self) -> Option<u64> {
        match self {
            BridgeChain::EthereumMainnet => Some(EVM_CHAIN_ID_ETHEREUM),
            BridgeChain::ArbitrumOne => Some(EVM_CHAIN_ID_ARBITRUM),
            BridgeChain::SolanaMainnetBeta => None,
        }
    }
}

impl fmt::Display for BridgeChain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

data! {
    /// CCTP domain id restricted to the three approved domains.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct CctpDomain(u32);
}

impl CctpDomain {
    pub fn new(value: u32) -> Result<Self, SafeError> {
        match value {
            CCTP_DOMAIN_ETHEREUM | CCTP_DOMAIN_ARBITRUM | CCTP_DOMAIN_SOLANA => Ok(Self(value)),
            _ => Err(invalid("unsupported CCTP domain")),
        }
    }

    pub const fn for_chain(chain: BridgeChain) -> Self {
        chain.domain()
    }

    pub const fn get(self) -> u32 {
        self.0
    }

    pub const fn chain(self) -> BridgeChain {
        match self.0 {
            CCTP_DOMAIN_ETHEREUM => BridgeChain::EthereumMainnet,
            CCTP_DOMAIN_ARBITRUM => BridgeChain::ArbitrumOne,
            _ => BridgeChain::SolanaMainnetBeta,
        }
    }
}

impl fmt::Display for CctpDomain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl Serialize for CctpDomain {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u32(self.0)
    }
}

impl<'de> Deserialize<'de> for CctpDomain {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = u32::deserialize(deserializer)?;
        Self::new(raw).map_err(D::Error::custom)
    }
}

data! {
    /// One approved bidirectional native USDC route between an EVM chain and
    /// Solana mainnet-beta. Only the four approved pairs can be constructed.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawBridgeRoute")]
    pub struct BridgeRoute {
        source: BridgeChain,
        destination: BridgeChain,
    }
}

impl BridgeRoute {
    pub const ALL: [BridgeRoute; 4] = [
        BridgeRoute {
            source: BridgeChain::EthereumMainnet,
            destination: BridgeChain::SolanaMainnetBeta,
        },
        BridgeRoute {
            source: BridgeChain::SolanaMainnetBeta,
            destination: BridgeChain::EthereumMainnet,
        },
        BridgeRoute {
            source: BridgeChain::ArbitrumOne,
            destination: BridgeChain::SolanaMainnetBeta,
        },
        BridgeRoute {
            source: BridgeChain::SolanaMainnetBeta,
            destination: BridgeChain::ArbitrumOne,
        },
    ];

    pub fn new(source: BridgeChain, destination: BridgeChain) -> Result<Self, SafeError> {
        if source == destination || !route_allowed(source, destination) {
            return Err(unsupported("unsupported bridge route"));
        }
        Ok(Self {
            source,
            destination,
        })
    }

    pub fn source(&self) -> BridgeChain {
        self.source
    }

    pub fn destination(&self) -> BridgeChain {
        self.destination
    }

    pub fn source_domain(&self) -> CctpDomain {
        self.source.domain()
    }

    pub fn destination_domain(&self) -> CctpDomain {
        self.destination.domain()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawBridgeRoute {
    source: BridgeChain,
    destination: BridgeChain,
}

impl TryFrom<RawBridgeRoute> for BridgeRoute {
    type Error = SafeError;

    fn try_from(raw: RawBridgeRoute) -> Result<Self, Self::Error> {
        Self::new(raw.source, raw.destination)
    }
}

data! {
    /// Canonical lowercase `0x`-prefixed EVM address; zero address rejected.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct EvmAddress(String);
}

impl EvmAddress {
    pub fn parse(input: &str) -> Result<Self, SafeError> {
        decode_evm_address(input).map(Self)
    }

    pub fn from_bytes(bytes: [u8; 20]) -> Result<Self, SafeError> {
        if bytes.iter().all(|byte| *byte == 0) {
            return Err(invalid("EVM zero address is not allowed"));
        }
        Ok(Self(format!("0x{}", encode_hex(&bytes))))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn bytes(&self) -> [u8; 20] {
        let hex = self.0.strip_prefix("0x").unwrap_or("");
        let mut output = [0u8; 20];
        for (index, slot) in output.iter_mut().enumerate() {
            let high = hex_nibble(hex.as_bytes()[index * 2]).unwrap_or(0);
            let low = hex_nibble(hex.as_bytes()[index * 2 + 1]).unwrap_or(0);
            *slot = (high << 4) | low;
        }
        output
    }
}

impl fmt::Display for EvmAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for EvmAddress {
    type Err = SafeError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

impl Serialize for EvmAddress {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for EvmAddress {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// Canonical lowercase `0x`-prefixed 32-byte EVM transaction hash.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct EvmTransactionHash(String);
}

impl EvmTransactionHash {
    pub fn parse(input: &str) -> Result<Self, SafeError> {
        decode_evm_hash(input).map(Self)
    }

    pub fn from_bytes(bytes: [u8; 32]) -> Result<Self, SafeError> {
        if bytes.iter().all(|byte| *byte == 0) {
            return Err(invalid("EVM zero transaction hash is not allowed"));
        }
        Ok(Self(format!("0x{}", encode_hex(&bytes))))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for EvmTransactionHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for EvmTransactionHash {
    type Err = SafeError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

impl Serialize for EvmTransactionHash {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for EvmTransactionHash {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// Bridge step confirmation digest: 32 private bytes, lowercase hex text.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct BridgeDigest([u8; 32]);
}

impl BridgeDigest {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn parse_hex(input: &str) -> Result<Self, SafeError> {
        let bytes = decode_fixed_hex::<32>(input)
            .map_err(|_| invalid("invalid bridge confirmation digest"))?;
        Ok(Self(bytes))
    }

    pub fn bytes(&self) -> [u8; 32] {
        self.0
    }

    pub fn to_hex(&self) -> String {
        encode_hex(&self.0)
    }
}

impl fmt::Display for BridgeDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl FromStr for BridgeDigest {
    type Err = SafeError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse_hex(text)
    }
}

impl Serialize for BridgeDigest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for BridgeDigest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_hex(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// CCTP message identity: 32 private bytes, lowercase hex text, non-zero.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct MessageId([u8; 32]);
}

impl MessageId {
    pub fn from_bytes(bytes: [u8; 32]) -> Result<Self, SafeError> {
        if bytes.iter().all(|byte| *byte == 0) {
            return Err(invalid("CCTP message id must not be zero"));
        }
        Ok(Self(bytes))
    }

    pub fn parse_hex(input: &str) -> Result<Self, SafeError> {
        let bytes =
            decode_fixed_hex::<32>(input).map_err(|_| invalid("invalid CCTP message id"))?;
        Self::from_bytes(bytes)
    }

    pub fn bytes(&self) -> [u8; 32] {
        self.0
    }

    pub fn to_hex(&self) -> String {
        encode_hex(&self.0)
    }
}

impl fmt::Display for MessageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl FromStr for MessageId {
    type Err = SafeError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse_hex(text)
    }
}

impl Serialize for MessageId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for MessageId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_hex(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// Checked native USDC transfer amount: `1..=10,000,000` USDC in 6-decimal
    /// base units. Serialized as an exact 6-decimal decimal string.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct UsdcAmount(u64);
}

impl UsdcAmount {
    pub fn new(base_units: u64) -> Result<Self, SafeError> {
        if base_units == 0 {
            return Err(invalid("native USDC amount must be greater than zero"));
        }
        if base_units > MAX_BRIDGE_USDC_BASE_UNITS {
            return Err(invalid(
                "native USDC amount exceeds the 10,000,000 USDC limit",
            ));
        }
        Ok(Self(base_units))
    }

    pub fn parse_decimal(text: &str) -> Result<Self, SafeError> {
        Self::new(parse_usdc_units(text, false)?)
    }

    pub const fn base_units(self) -> u64 {
        self.0
    }

    pub fn to_decimal_string(self) -> String {
        format_usdc_units(self.0)
    }
}

impl fmt::Display for UsdcAmount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_decimal_string())
    }
}

impl FromStr for UsdcAmount {
    type Err = SafeError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse_decimal(text)
    }
}

impl Serialize for UsdcAmount {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_decimal_string())
    }
}

impl<'de> Deserialize<'de> for UsdcAmount {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_decimal(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// Checked native USDC fee or fee cap: `0..=10,000,000` USDC in base units.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct UsdcFee(u64);
}

impl UsdcFee {
    pub const ZERO: UsdcFee = UsdcFee(0);

    pub fn new(base_units: u64) -> Result<Self, SafeError> {
        if base_units > MAX_BRIDGE_USDC_BASE_UNITS {
            return Err(invalid("native USDC fee exceeds the 10,000,000 USDC limit"));
        }
        Ok(Self(base_units))
    }

    pub fn parse_decimal(text: &str) -> Result<Self, SafeError> {
        Self::new(parse_usdc_units(text, true)?)
    }

    pub const fn base_units(self) -> u64 {
        self.0
    }

    pub fn to_decimal_string(self) -> String {
        format_usdc_units(self.0)
    }
}

impl fmt::Display for UsdcFee {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_decimal_string())
    }
}

impl FromStr for UsdcFee {
    type Err = SafeError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse_decimal(text)
    }
}

impl Serialize for UsdcFee {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_decimal_string())
    }
}

impl<'de> Deserialize<'de> for UsdcFee {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_decimal(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// CCTP transfer speed mode: Standard by omission, explicit Fast allowed.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum BridgeMode {
        Standard,
        Fast,
    }
}

impl BridgeMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            BridgeMode::Standard => "standard",
            BridgeMode::Fast => "fast",
        }
    }
}

data! {
    /// Bridge CLI command reported in a bridge report.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum BridgeCommand {
        Routes,
        Quote,
        Prepare,
        Approve,
        Burn,
        Status,
        Resume,
        Reattest,
        Receive,
    }
}

impl BridgeCommand {
    pub const fn as_str(self) -> &'static str {
        match self {
            BridgeCommand::Routes => "routes",
            BridgeCommand::Quote => "quote",
            BridgeCommand::Prepare => "prepare",
            BridgeCommand::Approve => "approve",
            BridgeCommand::Burn => "burn",
            BridgeCommand::Status => "status",
            BridgeCommand::Resume => "resume",
            BridgeCommand::Reattest => "reattest",
            BridgeCommand::Receive => "receive",
        }
    }
}

data! {
    /// One independently simulated and confirmed write step.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum BridgeWriteStep {
        Approve,
        Burn,
        Receive,
    }
}

impl BridgeWriteStep {
    pub const fn as_str(self) -> &'static str {
        match self {
            BridgeWriteStep::Approve => "approve",
            BridgeWriteStep::Burn => "burn",
            BridgeWriteStep::Receive => "receive",
        }
    }
}

fn step_chain(route: BridgeRoute, step: BridgeWriteStep) -> BridgeChain {
    match step {
        BridgeWriteStep::Approve | BridgeWriteStep::Burn => route.source(),
        BridgeWriteStep::Receive => route.destination(),
    }
}

data! {
    /// Current-step result reported separately from the whole-transfer status.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum BridgeStepResult {
        Simulated,
        Confirmed,
        Refused,
        SimulationFailed,
        NeedsPreview,
        Failed,
        Rejected,
        Pending,
        Unknown,
        Completed,
    }
}

impl BridgeStepResult {
    pub const fn as_str(self) -> &'static str {
        match self {
            BridgeStepResult::Simulated => "simulated",
            BridgeStepResult::Confirmed => "confirmed",
            BridgeStepResult::Refused => "refused",
            BridgeStepResult::SimulationFailed => "simulation_failed",
            BridgeStepResult::NeedsPreview => "needs_preview",
            BridgeStepResult::Failed => "failed",
            BridgeStepResult::Rejected => "rejected",
            BridgeStepResult::Pending => "pending",
            BridgeStepResult::Unknown => "unknown",
            BridgeStepResult::Completed => "completed",
        }
    }
}

data! {
    /// Whole-transfer lifecycle status. Distinct values distinguish submit
    /// unknown, attestation pending/expired/ready and manual intervention.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum BridgeTransferStatus {
        Precheck,
        Quoted,
        ApproveNeeded,
        ApproveSkipped,
        ApproveSimulated,
        ApproveConfirmed,
        BurnSimulated,
        BurnConfirmed,
        BurnFailed,
        BurnUnknown,
        AttestationPending,
        AttestationExpired,
        AttestationReady,
        ReceiveSimulated,
        ReceiveConfirmed,
        ReceiveFailed,
        ReceiveUnknown,
        SubmitUnknown,
        Completed,
        ManualIntervention,
        Failed,
        Rejected,
    }
}

impl BridgeTransferStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            BridgeTransferStatus::Precheck => "precheck",
            BridgeTransferStatus::Quoted => "quoted",
            BridgeTransferStatus::ApproveNeeded => "approve_needed",
            BridgeTransferStatus::ApproveSkipped => "approve_skipped",
            BridgeTransferStatus::ApproveSimulated => "approve_simulated",
            BridgeTransferStatus::ApproveConfirmed => "approve_confirmed",
            BridgeTransferStatus::BurnSimulated => "burn_simulated",
            BridgeTransferStatus::BurnConfirmed => "burn_confirmed",
            BridgeTransferStatus::BurnFailed => "burn_failed",
            BridgeTransferStatus::BurnUnknown => "burn_unknown",
            BridgeTransferStatus::AttestationPending => "attestation_pending",
            BridgeTransferStatus::AttestationExpired => "attestation_expired",
            BridgeTransferStatus::AttestationReady => "attestation_ready",
            BridgeTransferStatus::ReceiveSimulated => "receive_simulated",
            BridgeTransferStatus::ReceiveConfirmed => "receive_confirmed",
            BridgeTransferStatus::ReceiveFailed => "receive_failed",
            BridgeTransferStatus::ReceiveUnknown => "receive_unknown",
            BridgeTransferStatus::SubmitUnknown => "submit_unknown",
            BridgeTransferStatus::Completed => "completed",
            BridgeTransferStatus::ManualIntervention => "manual_intervention",
            BridgeTransferStatus::Failed => "failed",
            BridgeTransferStatus::Rejected => "rejected",
        }
    }
}

data! {
    /// Machine-readable next step for a transfer record or report.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum BridgeNextStep {
        FixInput,
        Precheck,
        Quote,
        Approve,
        Burn,
        WaitForAttestation,
        RequestReattestation,
        Receive,
        Resume,
        CheckStatus,
        ManualIntervention,
        Complete,
    }
}

impl BridgeNextStep {
    pub const fn as_str(self) -> &'static str {
        match self {
            BridgeNextStep::FixInput => "fix_input",
            BridgeNextStep::Precheck => "precheck",
            BridgeNextStep::Quote => "quote",
            BridgeNextStep::Approve => "approve",
            BridgeNextStep::Burn => "burn",
            BridgeNextStep::WaitForAttestation => "wait_for_attestation",
            BridgeNextStep::RequestReattestation => "request_reattestation",
            BridgeNextStep::Receive => "receive",
            BridgeNextStep::Resume => "resume",
            BridgeNextStep::CheckStatus => "check_status",
            BridgeNextStep::ManualIntervention => "manual_intervention",
            BridgeNextStep::Complete => "complete",
        }
    }
}

data! {
    /// Stage at which a fixed bridge error occurred.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum BridgeStage {
        Parse,
        Resolve,
        Precheck,
        Quote,
        Approve,
        Burn,
        Simulate,
        Preview,
        Execute,
        Sign,
        Submit,
        Attest,
        Status,
        Resume,
        Receive,
        Confirm,
        Store,
        Project,
    }
}

impl BridgeStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            BridgeStage::Parse => "parse",
            BridgeStage::Resolve => "resolve",
            BridgeStage::Precheck => "precheck",
            BridgeStage::Quote => "quote",
            BridgeStage::Approve => "approve",
            BridgeStage::Burn => "burn",
            BridgeStage::Simulate => "simulate",
            BridgeStage::Preview => "preview",
            BridgeStage::Execute => "execute",
            BridgeStage::Sign => "sign",
            BridgeStage::Submit => "submit",
            BridgeStage::Attest => "attest",
            BridgeStage::Status => "status",
            BridgeStage::Resume => "resume",
            BridgeStage::Receive => "receive",
            BridgeStage::Confirm => "confirm",
            BridgeStage::Store => "store",
            BridgeStage::Project => "project",
        }
    }
}

data! {
    /// Fixed bridge error codes covering validation, fail-closed gates,
    /// signer/host boundaries, attestation and status/resume.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum BridgeErrorCode {
        InvalidInput,
        UnsupportedRoute,
        UnsupportedNetwork,
        InvalidAddress,
        ZeroAddress,
        WrongChain,
        InvalidAmount,
        AmountOutOfBounds,
        InvalidFeeBound,
        NetAmountNotPositive,
        WrongMint,
        WrongOwner,
        MissingAta,
        InsufficientBalance,
        InsufficientChainFee,
        InsufficientRent,
        Paused,
        Frozen,
        Denylisted,
        SourceUnavailable,
        RateLimited,
        QuoteUnavailable,
        FeeUnknown,
        FeeExceeded,
        ApprovalRequired,
        ApprovalInsufficient,
        SimulationFailed,
        PreviewUnavailable,
        PreviewConsumed,
        ConfirmationRequired,
        ConfirmationDigestMismatch,
        ConfirmationExpired,
        ExecutionDisabled,
        SignerUnavailable,
        SignerLocked,
        SignerIdentityMismatch,
        SignerDenied,
        InvalidSignature,
        SubmitRejected,
        SubmitUnknown,
        AttestationPending,
        AttestationExpired,
        AttestationRateLimited,
        InvalidAttestation,
        MessageMismatch,
        MessageExpired,
        MessageAlreadyConsumed,
        DestinationGasInsufficient,
        DestinationProofMissing,
        ManualIntervention,
        StoreCorrupt,
        StoreUnavailable,
        NoMatchingTransfer,
        MultipleCandidates,
        ProtocolVersionUnsupported,
    }
}

impl BridgeErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            BridgeErrorCode::InvalidInput => "InvalidInput",
            BridgeErrorCode::UnsupportedRoute => "UnsupportedRoute",
            BridgeErrorCode::UnsupportedNetwork => "UnsupportedNetwork",
            BridgeErrorCode::InvalidAddress => "InvalidAddress",
            BridgeErrorCode::ZeroAddress => "ZeroAddress",
            BridgeErrorCode::WrongChain => "WrongChain",
            BridgeErrorCode::InvalidAmount => "InvalidAmount",
            BridgeErrorCode::AmountOutOfBounds => "AmountOutOfBounds",
            BridgeErrorCode::InvalidFeeBound => "InvalidFeeBound",
            BridgeErrorCode::NetAmountNotPositive => "NetAmountNotPositive",
            BridgeErrorCode::WrongMint => "WrongMint",
            BridgeErrorCode::WrongOwner => "WrongOwner",
            BridgeErrorCode::MissingAta => "MissingAta",
            BridgeErrorCode::InsufficientBalance => "InsufficientBalance",
            BridgeErrorCode::InsufficientChainFee => "InsufficientChainFee",
            BridgeErrorCode::InsufficientRent => "InsufficientRent",
            BridgeErrorCode::Paused => "Paused",
            BridgeErrorCode::Frozen => "Frozen",
            BridgeErrorCode::Denylisted => "Denylisted",
            BridgeErrorCode::SourceUnavailable => "SourceUnavailable",
            BridgeErrorCode::RateLimited => "RateLimited",
            BridgeErrorCode::QuoteUnavailable => "QuoteUnavailable",
            BridgeErrorCode::FeeUnknown => "FeeUnknown",
            BridgeErrorCode::FeeExceeded => "FeeExceeded",
            BridgeErrorCode::ApprovalRequired => "ApprovalRequired",
            BridgeErrorCode::ApprovalInsufficient => "ApprovalInsufficient",
            BridgeErrorCode::SimulationFailed => "SimulationFailed",
            BridgeErrorCode::PreviewUnavailable => "PreviewUnavailable",
            BridgeErrorCode::PreviewConsumed => "PreviewConsumed",
            BridgeErrorCode::ConfirmationRequired => "ConfirmationRequired",
            BridgeErrorCode::ConfirmationDigestMismatch => "ConfirmationDigestMismatch",
            BridgeErrorCode::ConfirmationExpired => "ConfirmationExpired",
            BridgeErrorCode::ExecutionDisabled => "ExecutionDisabled",
            BridgeErrorCode::SignerUnavailable => "SignerUnavailable",
            BridgeErrorCode::SignerLocked => "SignerLocked",
            BridgeErrorCode::SignerIdentityMismatch => "SignerIdentityMismatch",
            BridgeErrorCode::SignerDenied => "SignerDenied",
            BridgeErrorCode::InvalidSignature => "InvalidSignature",
            BridgeErrorCode::SubmitRejected => "SubmitRejected",
            BridgeErrorCode::SubmitUnknown => "SubmitUnknown",
            BridgeErrorCode::AttestationPending => "AttestationPending",
            BridgeErrorCode::AttestationExpired => "AttestationExpired",
            BridgeErrorCode::AttestationRateLimited => "AttestationRateLimited",
            BridgeErrorCode::InvalidAttestation => "InvalidAttestation",
            BridgeErrorCode::MessageMismatch => "MessageMismatch",
            BridgeErrorCode::MessageExpired => "MessageExpired",
            BridgeErrorCode::MessageAlreadyConsumed => "MessageAlreadyConsumed",
            BridgeErrorCode::DestinationGasInsufficient => "DestinationGasInsufficient",
            BridgeErrorCode::DestinationProofMissing => "DestinationProofMissing",
            BridgeErrorCode::ManualIntervention => "ManualIntervention",
            BridgeErrorCode::StoreCorrupt => "StoreCorrupt",
            BridgeErrorCode::StoreUnavailable => "StoreUnavailable",
            BridgeErrorCode::NoMatchingTransfer => "NoMatchingTransfer",
            BridgeErrorCode::MultipleCandidates => "MultipleCandidates",
            BridgeErrorCode::ProtocolVersionUnsupported => "ProtocolVersionUnsupported",
        }
    }
}

data! {
    /// Fixed bridge error with code, stage, retryability and next action.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawBridgeError")]
    pub struct BridgeError {
        code: BridgeErrorCode,
        stage: BridgeStage,
        retryable: bool,
        next_action: String,
    }
}

impl BridgeError {
    pub fn new(
        code: BridgeErrorCode,
        stage: BridgeStage,
        retryable: bool,
        next_action: impl Into<String>,
    ) -> Result<Self, SafeError> {
        let next_action = next_action.into();
        if next_action.is_empty()
            || next_action.len() > 256
            || next_action.chars().any(char::is_control)
        {
            return Err(invalid("bridge error next action is invalid"));
        }
        Ok(Self {
            code,
            stage,
            retryable,
            next_action,
        })
    }

    pub fn code(&self) -> BridgeErrorCode {
        self.code
    }

    pub fn stage(&self) -> BridgeStage {
        self.stage
    }

    pub fn retryable(&self) -> bool {
        self.retryable
    }

    pub fn next_action(&self) -> &str {
        &self.next_action
    }
}

impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code.as_str())
    }
}

impl std::error::Error for BridgeError {}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawBridgeError {
    code: BridgeErrorCode,
    stage: BridgeStage,
    retryable: bool,
    next_action: String,
}

impl TryFrom<RawBridgeError> for BridgeError {
    type Error = SafeError;

    fn try_from(raw: RawBridgeError) -> Result<Self, Self::Error> {
        Self::new(raw.code, raw.stage, raw.retryable, raw.next_action)
    }
}

data! {
    /// Reason code for any unknown value; never silently folded into zero or
    /// omitted.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum UnknownReasonCode {
        SourceUnavailable,
        RateLimited,
        TimedOut,
        NotQueried,
        PendingAttestation,
        MissingEvidence,
        NotApplicable,
        UnsupportedFormat,
        InsufficientData,
    }
}

impl UnknownReasonCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            UnknownReasonCode::SourceUnavailable => "source_unavailable",
            UnknownReasonCode::RateLimited => "rate_limited",
            UnknownReasonCode::TimedOut => "timed_out",
            UnknownReasonCode::NotQueried => "not_queried",
            UnknownReasonCode::PendingAttestation => "pending_attestation",
            UnknownReasonCode::MissingEvidence => "missing_evidence",
            UnknownReasonCode::NotApplicable => "not_applicable",
            UnknownReasonCode::UnsupportedFormat => "unsupported_format",
            UnknownReasonCode::InsufficientData => "insufficient_data",
        }
    }
}

data! {
    /// Mandatory reason attached to every unknown value or missing field.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawUnknownReason")]
    pub struct UnknownReason {
        code: UnknownReasonCode,
        message: String,
    }
}

impl UnknownReason {
    pub fn new(code: UnknownReasonCode, message: impl Into<String>) -> Result<Self, SafeError> {
        let message = message.into();
        if message.is_empty() || message.len() > 256 || message.chars().any(char::is_control) {
            return Err(invalid("unknown reason message is invalid"));
        }
        Ok(Self { code, message })
    }

    pub fn code(&self) -> UnknownReasonCode {
        self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawUnknownReason {
    code: UnknownReasonCode,
    message: String,
}

impl TryFrom<RawUnknownReason> for UnknownReason {
    type Error = SafeError;

    fn try_from(raw: RawUnknownReason) -> Result<Self, Self::Error> {
        Self::new(raw.code, raw.message)
    }
}

data! {
    /// A value that is either known or explicitly unknown with a reason. There
    /// is no zero-filled or silently missing variant.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case", tag = "kind", content = "value")]
    pub enum Fact<T> {
        Known(T),
        Unknown(UnknownReason),
    }
}

impl<T> Fact<T> {
    pub fn known(&self) -> Option<&T> {
        match self {
            Fact::Known(value) => Some(value),
            Fact::Unknown(_) => None,
        }
    }

    pub fn unknown_reason(&self) -> Option<&UnknownReason> {
        match self {
            Fact::Known(_) => None,
            Fact::Unknown(reason) => Some(reason),
        }
    }
}

data! {
    /// Native gas currency of a supported chain.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum NativeCurrency {
        Eth,
        Sol,
    }
}

impl NativeCurrency {
    pub const fn as_str(self) -> &'static str {
        match self {
            NativeCurrency::Eth => "eth",
            NativeCurrency::Sol => "sol",
        }
    }
}

data! {
    /// Known positive native-chain fee estimate with its chain and currency.
    /// Serialized with canonical unsigned base-unit decimal text like the
    /// frozen `bridge-output/v1` schema requires.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawNativeFee")]
    pub struct NativeFee {
        chain: BridgeChain,
        currency: NativeCurrency,
        base_units: u64,
    }
}

impl Serialize for NativeFee {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("NativeFee", 3)?;
        state.serialize_field("chain", &self.chain)?;
        state.serialize_field("currency", &self.currency)?;
        state.serialize_field("baseUnits", &self.base_units.to_string())?;
        state.end()
    }
}

impl NativeFee {
    pub fn new(
        chain: BridgeChain,
        currency: NativeCurrency,
        base_units: u64,
    ) -> Result<Self, SafeError> {
        if base_units == 0 {
            return Err(invalid("native chain fee must be positive"));
        }
        let expected = if is_evm_chain(chain) {
            NativeCurrency::Eth
        } else {
            NativeCurrency::Sol
        };
        if currency != expected {
            return Err(invalid("native fee currency does not match the chain"));
        }
        Ok(Self {
            chain,
            currency,
            base_units,
        })
    }

    pub fn chain(&self) -> BridgeChain {
        self.chain
    }

    pub fn currency(&self) -> NativeCurrency {
        self.currency
    }

    pub fn base_units(&self) -> u64 {
        self.base_units
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawNativeFee {
    chain: BridgeChain,
    currency: NativeCurrency,
    base_units: String,
}

impl TryFrom<RawNativeFee> for NativeFee {
    type Error = SafeError;

    fn try_from(raw: RawNativeFee) -> Result<Self, Self::Error> {
        Self::new(
            raw.chain,
            raw.currency,
            parse_canonical_u64(&raw.base_units)?,
        )
    }
}

data! {
    /// Known Solana rent estimate with account size and canonical lamports
    /// decimal text matching the frozen `bridge-output/v1` schema.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawSolanaRentEstimate")]
    pub struct SolanaRentEstimate {
        account_bytes: u64,
        lamports: u64,
    }
}

impl Serialize for SolanaRentEstimate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("SolanaRentEstimate", 2)?;
        state.serialize_field("accountBytes", &self.account_bytes)?;
        state.serialize_field("lamports", &self.lamports.to_string())?;
        state.end()
    }
}

impl SolanaRentEstimate {
    pub fn new(account_bytes: u64, lamports: u64) -> Result<Self, SafeError> {
        if account_bytes == 0 {
            return Err(invalid("rent account size must be positive"));
        }
        if lamports == 0 {
            return Err(invalid("rent estimate must be positive"));
        }
        Ok(Self {
            account_bytes,
            lamports,
        })
    }

    pub fn account_bytes(&self) -> u64 {
        self.account_bytes
    }

    pub fn lamports(&self) -> u64 {
        self.lamports
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawSolanaRentEstimate {
    account_bytes: u64,
    lamports: String,
}

impl TryFrom<RawSolanaRentEstimate> for SolanaRentEstimate {
    type Error = SafeError;

    fn try_from(raw: RawSolanaRentEstimate) -> Result<Self, Self::Error> {
        Self::new(raw.account_bytes, parse_canonical_u64(&raw.lamports)?)
    }
}

data! {
    /// Quote breakdown for one approved route and mode. All amounts are
    /// checked; unknown fees carry a reason and are never filled with zero.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawBridgeQuote")]
    pub struct BridgeQuote {
        route: BridgeRoute,
        amount: UsdcAmount,
        mode: BridgeMode,
        protocol_fee: Fact<UsdcFee>,
        fee_bound: UsdcFee,
        max_debit: UsdcAmount,
        min_received: UsdcAmount,
        source_native_fee: Fact<NativeFee>,
        destination_native_fee: Fact<NativeFee>,
        approve_cost: Fact<NativeFee>,
        solana_rent: Fact<SolanaRentEstimate>,
        quoted_at: Timestamp,
    }
}

impl BridgeQuote {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        route: BridgeRoute,
        amount: UsdcAmount,
        mode: BridgeMode,
        protocol_fee: Fact<UsdcFee>,
        fee_bound: UsdcFee,
        source_native_fee: Fact<NativeFee>,
        destination_native_fee: Fact<NativeFee>,
        approve_cost: Fact<NativeFee>,
        solana_rent: Fact<SolanaRentEstimate>,
        quoted_at: Timestamp,
    ) -> Result<Self, SafeError> {
        if quoted_at.as_millis() <= 0 {
            return Err(invalid("quote time must be positive"));
        }
        if fee_bound.base_units() >= amount.base_units() {
            return Err(invalid("fee bound must be less than the transfer amount"));
        }
        let max_debit_units = amount
            .base_units()
            .checked_add(fee_bound.base_units())
            .ok_or_else(|| invalid("maximum debit overflows"))?;
        let max_debit = UsdcAmount::new(max_debit_units)
            .map_err(|_| invalid("maximum debit exceeds the native USDC limit"))?;
        let min_received_units = amount.base_units() - fee_bound.base_units();
        let min_received = UsdcAmount::new(min_received_units)
            .map_err(|_| invalid("minimum received amount must be positive"))?;
        if let Fact::Known(fee) = &protocol_fee {
            if fee.base_units() > fee_bound.base_units() {
                return Err(invalid("estimated protocol fee exceeds the fee bound"));
            }
        }
        if let Fact::Known(fee) = &source_native_fee {
            if fee.chain() != route.source() {
                return Err(invalid("source chain fee does not match the route"));
            }
        }
        if let Fact::Known(fee) = &destination_native_fee {
            if fee.chain() != route.destination() {
                return Err(invalid("destination chain fee does not match the route"));
            }
        }
        if let Fact::Known(fee) = &approve_cost {
            if fee.chain() != route.source() {
                return Err(invalid("approval cost does not match the source chain"));
            }
        }
        Ok(Self {
            route,
            amount,
            mode,
            protocol_fee,
            fee_bound,
            max_debit,
            min_received,
            source_native_fee,
            destination_native_fee,
            approve_cost,
            solana_rent,
            quoted_at,
        })
    }

    pub fn route(&self) -> BridgeRoute {
        self.route
    }

    pub fn amount(&self) -> UsdcAmount {
        self.amount
    }

    pub fn mode(&self) -> BridgeMode {
        self.mode
    }

    pub fn protocol_fee(&self) -> &Fact<UsdcFee> {
        &self.protocol_fee
    }

    pub fn fee_bound(&self) -> UsdcFee {
        self.fee_bound
    }

    pub fn max_debit(&self) -> UsdcAmount {
        self.max_debit
    }

    pub fn min_received(&self) -> UsdcAmount {
        self.min_received
    }

    pub fn source_native_fee(&self) -> &Fact<NativeFee> {
        &self.source_native_fee
    }

    pub fn destination_native_fee(&self) -> &Fact<NativeFee> {
        &self.destination_native_fee
    }

    pub fn approve_cost(&self) -> &Fact<NativeFee> {
        &self.approve_cost
    }

    pub fn solana_rent(&self) -> &Fact<SolanaRentEstimate> {
        &self.solana_rent
    }

    pub fn quoted_at(&self) -> Timestamp {
        self.quoted_at
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawBridgeQuote {
    route: BridgeRoute,
    amount: UsdcAmount,
    mode: BridgeMode,
    protocol_fee: Fact<UsdcFee>,
    fee_bound: UsdcFee,
    max_debit: UsdcAmount,
    min_received: UsdcAmount,
    source_native_fee: Fact<NativeFee>,
    destination_native_fee: Fact<NativeFee>,
    approve_cost: Fact<NativeFee>,
    solana_rent: Fact<SolanaRentEstimate>,
    quoted_at: Timestamp,
}

impl TryFrom<RawBridgeQuote> for BridgeQuote {
    type Error = SafeError;

    fn try_from(raw: RawBridgeQuote) -> Result<Self, Self::Error> {
        let quote = Self::new(
            raw.route,
            raw.amount,
            raw.mode,
            raw.protocol_fee,
            raw.fee_bound,
            raw.source_native_fee,
            raw.destination_native_fee,
            raw.approve_cost,
            raw.solana_rent,
            raw.quoted_at,
        )?;
        if raw.max_debit != quote.max_debit() || raw.min_received != quote.min_received() {
            return Err(invalid("quote derived amounts disagree with the request"));
        }
        Ok(quote)
    }
}

data! {
    /// Chain-typed account address; EVM and Solana address families never mix.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case", tag = "kind", content = "value")]
    pub enum ChainAddress {
        Evm(EvmAddress),
        Solana(WalletAddress),
    }
}

data! {
    /// Account address bound to its chain; the address family must match.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawChainAccountAddress")]
    pub struct ChainAccountAddress {
        chain: BridgeChain,
        address: ChainAddress,
    }
}

impl ChainAccountAddress {
    pub fn new(chain: BridgeChain, address: ChainAddress) -> Result<Self, SafeError> {
        let matches = match (&address, is_evm_chain(chain)) {
            (ChainAddress::Evm(_), true) => true,
            (ChainAddress::Solana(_), false) => true,
            _ => false,
        };
        if !matches {
            return Err(invalid("account address family does not match the chain"));
        }
        Ok(Self { chain, address })
    }

    pub fn evm(chain: BridgeChain, address: EvmAddress) -> Result<Self, SafeError> {
        Self::new(chain, ChainAddress::Evm(address))
    }

    pub fn solana(address: WalletAddress) -> Self {
        Self {
            chain: BridgeChain::SolanaMainnetBeta,
            address: ChainAddress::Solana(address),
        }
    }

    pub fn chain(&self) -> BridgeChain {
        self.chain
    }

    pub fn address(&self) -> &ChainAddress {
        &self.address
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawChainAccountAddress {
    chain: BridgeChain,
    address: ChainAddress,
}

impl TryFrom<RawChainAccountAddress> for ChainAccountAddress {
    type Error = SafeError;

    fn try_from(raw: RawChainAccountAddress) -> Result<Self, Self::Error> {
        Self::new(raw.chain, raw.address)
    }
}

data! {
    /// Solana recipient wallet plus the verified native USDC token account
    /// (ATA) address, mint and owner. Mint and owner must match the declared
    /// native USDC mint and recipient wallet.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawSolanaUsdcRecipient")]
    pub struct SolanaUsdcRecipient {
        owner: WalletAddress,
        usdc_mint: MintId,
        ata: WalletAddress,
        ata_mint: MintId,
        ata_owner: WalletAddress,
    }
}

impl SolanaUsdcRecipient {
    pub fn new(
        owner: WalletAddress,
        usdc_mint: MintId,
        ata: WalletAddress,
        ata_mint: MintId,
        ata_owner: WalletAddress,
    ) -> Result<Self, SafeError> {
        require_canonical_mint(&usdc_mint)?;
        require_canonical_mint(&ata_mint)?;
        if ata_owner != owner {
            return Err(invalid(
                "USDC token account owner does not match the recipient",
            ));
        }
        if ata_mint != usdc_mint {
            return Err(invalid(
                "USDC token account mint does not match the native USDC mint",
            ));
        }
        if ata == owner || WalletAddress::parse(&ata_mint.0).ok() == Some(ata.clone()) {
            return Err(invalid("USDC token account address is invalid"));
        }
        Ok(Self {
            owner,
            usdc_mint,
            ata,
            ata_mint,
            ata_owner,
        })
    }

    pub fn owner(&self) -> &WalletAddress {
        &self.owner
    }

    pub fn usdc_mint(&self) -> &MintId {
        &self.usdc_mint
    }

    pub fn ata(&self) -> &WalletAddress {
        &self.ata
    }

    pub fn ata_mint(&self) -> &MintId {
        &self.ata_mint
    }

    pub fn ata_owner(&self) -> &WalletAddress {
        &self.ata_owner
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawSolanaUsdcRecipient {
    owner: WalletAddress,
    usdc_mint: MintId,
    ata: WalletAddress,
    ata_mint: MintId,
    ata_owner: WalletAddress,
}

impl TryFrom<RawSolanaUsdcRecipient> for SolanaUsdcRecipient {
    type Error = SafeError;

    fn try_from(raw: RawSolanaUsdcRecipient) -> Result<Self, Self::Error> {
        Self::new(
            raw.owner,
            raw.usdc_mint,
            raw.ata,
            raw.ata_mint,
            raw.ata_owner,
        )
    }
}

data! {
    /// Destination recipient address shape: an EVM address or the Solana
    /// wallet plus verified native USDC token account.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case", tag = "kind", content = "value")]
    pub enum BridgeRecipientAddress {
        Evm(EvmAddress),
        Solana(SolanaUsdcRecipient),
    }
}

data! {
    /// Destination recipient bound to its destination chain.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawBridgeRecipient")]
    pub struct BridgeRecipient {
        chain: BridgeChain,
        address: BridgeRecipientAddress,
    }
}

impl BridgeRecipient {
    pub fn new(chain: BridgeChain, address: BridgeRecipientAddress) -> Result<Self, SafeError> {
        let matches = match (&address, is_evm_chain(chain)) {
            (BridgeRecipientAddress::Evm(_), true) => true,
            (BridgeRecipientAddress::Solana(_), false) => true,
            _ => false,
        };
        if !matches {
            return Err(invalid("recipient address family does not match the chain"));
        }
        Ok(Self { chain, address })
    }

    pub fn evm(chain: BridgeChain, address: EvmAddress) -> Result<Self, SafeError> {
        Self::new(chain, BridgeRecipientAddress::Evm(address))
    }

    pub fn solana(recipient: SolanaUsdcRecipient) -> Result<Self, SafeError> {
        Self::new(
            BridgeChain::SolanaMainnetBeta,
            BridgeRecipientAddress::Solana(recipient),
        )
    }

    pub fn chain(&self) -> BridgeChain {
        self.chain
    }

    pub fn address(&self) -> &BridgeRecipientAddress {
        &self.address
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawBridgeRecipient {
    chain: BridgeChain,
    address: BridgeRecipientAddress,
}

impl TryFrom<RawBridgeRecipient> for BridgeRecipient {
    type Error = SafeError;

    fn try_from(raw: RawBridgeRecipient) -> Result<Self, Self::Error> {
        Self::new(raw.chain, raw.address)
    }
}

data! {
    /// Native USDC token identity on one supported chain. Non-zero canonical
    /// chain address only; the exact profile allowlist is checked by plugins.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawNativeUsdcAsset")]
    pub struct NativeUsdcAsset {
        chain: BridgeChain,
        address: ChainAddress,
    }
}

impl NativeUsdcAsset {
    pub fn new(chain: BridgeChain, address: ChainAddress) -> Result<Self, SafeError> {
        let matches = match (&address, is_evm_chain(chain)) {
            (ChainAddress::Evm(_), true) => true,
            (ChainAddress::Solana(_), false) => true,
            _ => false,
        };
        if !matches {
            return Err(invalid("native USDC asset family does not match the chain"));
        }
        Ok(Self { chain, address })
    }

    pub fn evm(chain: BridgeChain, address: EvmAddress) -> Result<Self, SafeError> {
        Self::new(chain, ChainAddress::Evm(address))
    }

    pub fn solana(mint: MintId) -> Result<Self, SafeError> {
        require_canonical_mint(&mint)?;
        let address =
            WalletAddress::parse(&mint.0).map_err(|_| invalid("invalid Solana mint address"))?;
        Self::new(
            BridgeChain::SolanaMainnetBeta,
            ChainAddress::Solana(address),
        )
    }

    pub fn chain(&self) -> BridgeChain {
        self.chain
    }

    pub fn address(&self) -> &ChainAddress {
        &self.address
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawNativeUsdcAsset {
    chain: BridgeChain,
    address: ChainAddress,
}

impl TryFrom<RawNativeUsdcAsset> for NativeUsdcAsset {
    type Error = SafeError;

    fn try_from(raw: RawNativeUsdcAsset) -> Result<Self, Self::Error> {
        Self::new(raw.chain, raw.address)
    }
}

data! {
    /// Checked CCTP burn message binding source and destination domains,
    /// source-chain native USDC asset, exact amount, destination recipient and
    /// message identity.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawBurnMessage")]
    pub struct BurnMessage {
        source_domain: CctpDomain,
        destination_domain: CctpDomain,
        asset: NativeUsdcAsset,
        amount: UsdcAmount,
        recipient: BridgeRecipient,
        message_id: MessageId,
    }
}

impl BurnMessage {
    pub fn new(
        source_domain: CctpDomain,
        destination_domain: CctpDomain,
        asset: NativeUsdcAsset,
        amount: UsdcAmount,
        recipient: BridgeRecipient,
        message_id: MessageId,
    ) -> Result<Self, SafeError> {
        let source = source_domain.chain();
        let destination = destination_domain.chain();
        BridgeRoute::new(source, destination)
            .map_err(|_| invalid("burn message domains are not an approved route"))?;
        if asset.chain() != source {
            return Err(invalid(
                "burn message asset does not match the source chain",
            ));
        }
        if recipient.chain() != destination {
            return Err(invalid(
                "burn message recipient does not match the destination chain",
            ));
        }
        Ok(Self {
            source_domain,
            destination_domain,
            asset,
            amount,
            recipient,
            message_id,
        })
    }

    pub fn source_domain(&self) -> CctpDomain {
        self.source_domain
    }

    pub fn destination_domain(&self) -> CctpDomain {
        self.destination_domain
    }

    pub fn asset(&self) -> &NativeUsdcAsset {
        &self.asset
    }

    pub fn amount(&self) -> UsdcAmount {
        self.amount
    }

    pub fn recipient(&self) -> &BridgeRecipient {
        &self.recipient
    }

    pub fn message_id(&self) -> MessageId {
        self.message_id
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawBurnMessage {
    source_domain: CctpDomain,
    destination_domain: CctpDomain,
    asset: NativeUsdcAsset,
    amount: UsdcAmount,
    recipient: BridgeRecipient,
    message_id: MessageId,
}

impl TryFrom<RawBurnMessage> for BurnMessage {
    type Error = SafeError;

    fn try_from(raw: RawBurnMessage) -> Result<Self, Self::Error> {
        Self::new(
            raw.source_domain,
            raw.destination_domain,
            raw.asset,
            raw.amount,
            raw.recipient,
            raw.message_id,
        )
    }
}

data! {
    /// Iris attestation classification for one CCTP message.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum IrisAttestationStatus {
        Pending,
        Ready,
        Expired,
        FastExpired,
        RateLimited,
        Unavailable,
    }
}

impl IrisAttestationStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            IrisAttestationStatus::Pending => "pending",
            IrisAttestationStatus::Ready => "ready",
            IrisAttestationStatus::Expired => "expired",
            IrisAttestationStatus::FastExpired => "fast_expired",
            IrisAttestationStatus::RateLimited => "rate_limited",
            IrisAttestationStatus::Unavailable => "unavailable",
        }
    }
}

data! {
    /// Iris attestation fact for one message: only `Ready` carries proof bytes
    /// and every non-ready status carries an explicit reason.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawIrisAttestation")]
    pub struct IrisAttestation {
        message_id: MessageId,
        status: IrisAttestationStatus,
        attestation: Option<Vec<u8>>,
        observed_at: Timestamp,
        reason: Option<UnknownReason>,
    }
}

impl IrisAttestation {
    pub fn new(
        message_id: MessageId,
        status: IrisAttestationStatus,
        attestation: Option<Vec<u8>>,
        observed_at: Timestamp,
        reason: Option<UnknownReason>,
    ) -> Result<Self, SafeError> {
        if observed_at.as_millis() <= 0 {
            return Err(invalid("attestation observation time must be positive"));
        }
        match status {
            IrisAttestationStatus::Ready => {
                let proof = attestation
                    .as_ref()
                    .ok_or_else(|| invalid("ready attestation requires proof bytes"))?;
                if proof.is_empty() || proof.len() > MAX_BRIDGE_ATTESTATION_BYTES {
                    return Err(invalid("attestation proof size is out of range"));
                }
                if reason.is_some() {
                    return Err(invalid(
                        "ready attestation must not carry an unknown reason",
                    ));
                }
            }
            _ => {
                if attestation.is_some() {
                    return Err(invalid("non-ready attestation must not carry proof bytes"));
                }
                if reason.is_none() {
                    return Err(invalid("non-ready attestation requires an explicit reason"));
                }
            }
        }
        Ok(Self {
            message_id,
            status,
            attestation,
            observed_at,
            reason,
        })
    }

    pub fn message_id(&self) -> MessageId {
        self.message_id
    }

    pub fn status(&self) -> IrisAttestationStatus {
        self.status
    }

    pub fn attestation(&self) -> Option<&[u8]> {
        self.attestation.as_deref()
    }

    pub fn observed_at(&self) -> Timestamp {
        self.observed_at
    }

    pub fn reason(&self) -> Option<&UnknownReason> {
        self.reason.as_ref()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawIrisAttestation {
    message_id: MessageId,
    status: IrisAttestationStatus,
    attestation: NullableField<Vec<u8>>,
    observed_at: Timestamp,
    reason: NullableField<UnknownReason>,
}

impl TryFrom<RawIrisAttestation> for IrisAttestation {
    type Error = SafeError;

    fn try_from(raw: RawIrisAttestation) -> Result<Self, Self::Error> {
        Self::new(
            raw.message_id,
            raw.status,
            raw.attestation.into_option(),
            raw.observed_at,
            raw.reason.into_option(),
        )
    }
}

data! {
    /// Simulated step outcome kind.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SimulationResultKind {
        Succeeded,
        Reverted,
    }
}

data! {
    /// Simulation result: succeeded carries no failure reason; reverted carries
    /// one.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawSimulationResult")]
    pub struct SimulationResult {
        kind: SimulationResultKind,
        reason: Option<String>,
    }
}

impl SimulationResult {
    pub fn new(kind: SimulationResultKind, reason: Option<String>) -> Result<Self, SafeError> {
        match kind {
            SimulationResultKind::Succeeded => {
                if reason.is_some() {
                    return Err(invalid(
                        "successful simulation must not carry a failure reason",
                    ));
                }
            }
            SimulationResultKind::Reverted => {
                let reason = reason
                    .as_ref()
                    .ok_or_else(|| invalid("reverted simulation requires a reason"))?;
                if reason.is_empty() || reason.len() > 256 || reason.chars().any(char::is_control) {
                    return Err(invalid("simulation failure reason is invalid"));
                }
            }
        }
        Ok(Self { kind, reason })
    }

    pub fn succeeded() -> Self {
        Self {
            kind: SimulationResultKind::Succeeded,
            reason: None,
        }
    }

    pub fn reverted(reason: impl Into<String>) -> Result<Self, SafeError> {
        Self::new(SimulationResultKind::Reverted, Some(reason.into()))
    }

    pub fn kind(&self) -> SimulationResultKind {
        self.kind
    }

    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawSimulationResult {
    kind: SimulationResultKind,
    reason: NullableField<String>,
}

impl TryFrom<RawSimulationResult> for SimulationResult {
    type Error = SafeError;

    fn try_from(raw: RawSimulationResult) -> Result<Self, Self::Error> {
        Self::new(raw.kind, raw.reason.into_option())
    }
}

data! {
    /// One required state difference produced by simulation.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawBridgeStateDiff")]
    pub struct BridgeStateDiff {
        chain: BridgeChain,
        account: ChainAccountAddress,
        before: Vec<u8>,
        after: Vec<u8>,
    }
}

impl BridgeStateDiff {
    pub fn new(
        chain: BridgeChain,
        account: ChainAccountAddress,
        before: Vec<u8>,
        after: Vec<u8>,
    ) -> Result<Self, SafeError> {
        if account.chain() != chain {
            return Err(invalid(
                "state diff account chain disagrees with the diff chain",
            ));
        }
        if before.len() > MAX_BRIDGE_STATE_DIFF_BYTES || after.len() > MAX_BRIDGE_STATE_DIFF_BYTES {
            return Err(invalid("state diff data exceeds supported size"));
        }
        if before == after {
            return Err(invalid("state diff must change the account state"));
        }
        Ok(Self {
            chain,
            account,
            before,
            after,
        })
    }

    pub fn chain(&self) -> BridgeChain {
        self.chain
    }

    pub fn account(&self) -> &ChainAccountAddress {
        &self.account
    }

    pub fn before(&self) -> &[u8] {
        &self.before
    }

    pub fn after(&self) -> &[u8] {
        &self.after
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawBridgeStateDiff {
    chain: BridgeChain,
    account: ChainAccountAddress,
    before: Vec<u8>,
    after: Vec<u8>,
}

impl TryFrom<RawBridgeStateDiff> for BridgeStateDiff {
    type Error = SafeError;

    fn try_from(raw: RawBridgeStateDiff) -> Result<Self, Self::Error> {
        Self::new(raw.chain, raw.account, raw.before, raw.after)
    }
}

data! {
    /// Per-step simulation receipt binding step, confirmation digest, message
    /// digest/identity where applicable, observed slot, result and required
    /// state differences.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawBridgeSimulationReceipt")]
    pub struct BridgeSimulationReceipt {
        step: BridgeWriteStep,
        step_digest: BridgeDigest,
        message_digest: Option<MessageDigest>,
        message_id: Option<MessageId>,
        slot: Slot,
        result: SimulationResult,
        required_diffs: Vec<BridgeStateDiff>,
    }
}

impl BridgeSimulationReceipt {
    pub fn new(
        step: BridgeWriteStep,
        step_digest: BridgeDigest,
        message_digest: Option<MessageDigest>,
        message_id: Option<MessageId>,
        slot: Slot,
        result: SimulationResult,
        required_diffs: Vec<BridgeStateDiff>,
    ) -> Result<Self, SafeError> {
        if slot.get() == 0 {
            return Err(invalid("simulation receipt slot is required"));
        }
        match step {
            BridgeWriteStep::Approve => {
                if message_digest.is_some() || message_id.is_some() {
                    return Err(invalid(
                        "approval simulation must not bind a message identity",
                    ));
                }
            }
            BridgeWriteStep::Burn | BridgeWriteStep::Receive => {
                if message_digest.is_none() || message_id.is_none() {
                    return Err(invalid(
                        "burn and receive simulations require message identity",
                    ));
                }
            }
        }
        match result.kind() {
            SimulationResultKind::Succeeded => {
                if required_diffs.is_empty() {
                    return Err(invalid(
                        "successful simulation requires required state diffs",
                    ));
                }
            }
            SimulationResultKind::Reverted => {
                if !required_diffs.is_empty() {
                    return Err(invalid(
                        "reverted simulation must not carry required state diffs",
                    ));
                }
            }
        }
        let mut seen = BTreeSet::new();
        for diff in &required_diffs {
            let key = format!("{}:{}", diff.chain().as_str(), account_key(diff.account()));
            if !seen.insert(key) {
                return Err(invalid("simulation receipt contains duplicate state diffs"));
            }
        }
        Ok(Self {
            step,
            step_digest,
            message_digest,
            message_id,
            slot,
            result,
            required_diffs,
        })
    }

    pub fn step(&self) -> BridgeWriteStep {
        self.step
    }

    pub fn step_digest(&self) -> BridgeDigest {
        self.step_digest
    }

    pub fn message_digest(&self) -> Option<MessageDigest> {
        self.message_digest
    }

    pub fn message_id(&self) -> Option<MessageId> {
        self.message_id
    }

    pub fn slot(&self) -> Slot {
        self.slot
    }

    pub fn result(&self) -> &SimulationResult {
        &self.result
    }

    pub fn required_diffs(&self) -> &[BridgeStateDiff] {
        &self.required_diffs
    }
}

fn account_key(account: &ChainAccountAddress) -> String {
    match account.address() {
        ChainAddress::Evm(address) => address.as_str().to_string(),
        ChainAddress::Solana(address) => address.as_str().to_string(),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawBridgeSimulationReceipt {
    step: BridgeWriteStep,
    step_digest: BridgeDigest,
    message_digest: NullableField<MessageDigest>,
    message_id: NullableField<MessageId>,
    slot: Slot,
    result: SimulationResult,
    required_diffs: Vec<BridgeStateDiff>,
}

impl TryFrom<RawBridgeSimulationReceipt> for BridgeSimulationReceipt {
    type Error = SafeError;

    fn try_from(raw: RawBridgeSimulationReceipt) -> Result<Self, Self::Error> {
        Self::new(
            raw.step,
            raw.step_digest,
            raw.message_digest.into_option(),
            raw.message_id.into_option(),
            raw.slot,
            raw.result,
            raw.required_diffs,
        )
    }
}

data! {
    /// Immutable reference to one earlier bridge preview digest in a step's
    /// history. Pointer replacement appends the previous current preview here;
    /// preview bytes are never rewritten or replaced by a new digest.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawBridgePreviewReference")]
    pub struct BridgePreviewReference {
        digest: BridgeDigest,
        preview_revision: Revision,
    }
}

impl BridgePreviewReference {
    pub fn new(digest: BridgeDigest, preview_revision: Revision) -> Self {
        Self {
            digest,
            preview_revision,
        }
    }

    pub fn digest(&self) -> BridgeDigest {
        self.digest
    }

    pub fn preview_revision(&self) -> Revision {
        self.preview_revision
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawBridgePreviewReference {
    digest: BridgeDigest,
    preview_revision: Revision,
}

impl TryFrom<RawBridgePreviewReference> for BridgePreviewReference {
    type Error = SafeError;

    fn try_from(raw: RawBridgePreviewReference) -> Result<Self, Self::Error> {
        Ok(Self::new(raw.digest, raw.preview_revision))
    }
}

data! {
    /// Per-step durable state. `Confirmed` and `SubmitUnknown` require a
    /// transaction identity; not-started, skipped and simulated steps do not.
    /// `current_preview_digest` is a replaceable pointer to the immutable
    /// current preview, `preview_revision` tracks that preview's lifecycle
    /// revision, `record_revision` records the record CAS revision that last
    /// changed this step pointer, and `preview_history` retains earlier
    /// preview references.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawBridgeStepRecord")]
    pub struct BridgeStepRecord {
        step: BridgeWriteStep,
        state: BridgeStepState,
        tx: Option<BridgeTransactionIdentity>,
        current_preview_digest: Option<BridgeDigest>,
        preview_revision: Revision,
        record_revision: Revision,
        preview_history: Vec<BridgePreviewReference>,
    }
}

impl BridgeStepRecord {
    pub fn new(
        step: BridgeWriteStep,
        state: BridgeStepState,
        tx: Option<BridgeTransactionIdentity>,
        step_digest: Option<BridgeDigest>,
    ) -> Result<Self, SafeError> {
        Self::with_pointer(
            step,
            state,
            tx,
            step_digest,
            Revision::INITIAL,
            Revision::INITIAL,
            Vec::new(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_pointer(
        step: BridgeWriteStep,
        state: BridgeStepState,
        tx: Option<BridgeTransactionIdentity>,
        current_preview_digest: Option<BridgeDigest>,
        preview_revision: Revision,
        record_revision: Revision,
        preview_history: Vec<BridgePreviewReference>,
    ) -> Result<Self, SafeError> {
        match state {
            BridgeStepState::NotStarted | BridgeStepState::Skipped | BridgeStepState::Simulated => {
                if tx.is_some() {
                    return Err(invalid(
                        "unsubmitted step must not carry a transaction identity",
                    ));
                }
            }
            BridgeStepState::Confirmed | BridgeStepState::SubmitUnknown => {
                if tx.is_none() {
                    return Err(invalid(
                        "confirmed or unknown step requires a transaction identity",
                    ));
                }
            }
            BridgeStepState::Failed
            | BridgeStepState::Rejected
            | BridgeStepState::ManualIntervention => {}
        }
        let mut seen = BTreeSet::new();
        for reference in &preview_history {
            if !seen.insert(reference.digest()) {
                return Err(invalid("step preview history contains duplicate digests"));
            }
            if current_preview_digest == Some(reference.digest()) {
                return Err(invalid(
                    "step preview history must not repeat the current preview digest",
                ));
            }
        }
        Ok(Self {
            step,
            state,
            tx,
            current_preview_digest,
            preview_revision,
            record_revision,
            preview_history,
        })
    }

    pub fn step(&self) -> BridgeWriteStep {
        self.step
    }

    pub fn state(&self) -> BridgeStepState {
        self.state
    }

    pub fn tx(&self) -> Option<&BridgeTransactionIdentity> {
        self.tx.as_ref()
    }

    pub fn current_preview_digest(&self) -> Option<BridgeDigest> {
        self.current_preview_digest
    }

    /// Backward-compatible accessor for the current preview pointer.
    pub fn step_digest(&self) -> Option<BridgeDigest> {
        self.current_preview_digest
    }

    pub fn preview_revision(&self) -> Revision {
        self.preview_revision
    }

    pub fn record_revision(&self) -> Revision {
        self.record_revision
    }

    pub fn preview_history(&self) -> &[BridgePreviewReference] {
        &self.preview_history
    }

    pub fn with_record_revision(&self, record_revision: Revision) -> Result<Self, SafeError> {
        Self::with_pointer(
            self.step,
            self.state,
            self.tx.clone(),
            self.current_preview_digest,
            self.preview_revision,
            record_revision,
            self.preview_history.clone(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_pointer_replacement(
        &self,
        state: BridgeStepState,
        tx: Option<BridgeTransactionIdentity>,
        current_preview_digest: Option<BridgeDigest>,
        preview_revision: Revision,
        record_revision: Revision,
        preview_history: Vec<BridgePreviewReference>,
    ) -> Result<Self, SafeError> {
        Self::with_pointer(
            self.step,
            state,
            tx,
            current_preview_digest,
            preview_revision,
            record_revision,
            preview_history,
        )
    }
}

data! {
    /// Fixed state of one write step.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum BridgeStepState {
        NotStarted,
        Skipped,
        Simulated,
        Confirmed,
        Failed,
        Rejected,
        SubmitUnknown,
        ManualIntervention,
    }
}

impl BridgeStepState {
    pub const fn as_str(self) -> &'static str {
        match self {
            BridgeStepState::NotStarted => "not_started",
            BridgeStepState::Skipped => "skipped",
            BridgeStepState::Simulated => "simulated",
            BridgeStepState::Confirmed => "confirmed",
            BridgeStepState::Failed => "failed",
            BridgeStepState::Rejected => "rejected",
            BridgeStepState::SubmitUnknown => "submit_unknown",
            BridgeStepState::ManualIntervention => "manual_intervention",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawBridgeStepRecord {
    step: BridgeWriteStep,
    state: BridgeStepState,
    tx: NullableField<BridgeTransactionIdentity>,
    #[serde(default)]
    current_preview_digest: Option<BridgeDigest>,
    #[serde(default)]
    step_digest: Option<BridgeDigest>,
    #[serde(default)]
    preview_revision: Option<Revision>,
    #[serde(default)]
    record_revision: Option<Revision>,
    #[serde(default)]
    preview_history: Vec<BridgePreviewReference>,
}

impl TryFrom<RawBridgeStepRecord> for BridgeStepRecord {
    type Error = SafeError;

    fn try_from(raw: RawBridgeStepRecord) -> Result<Self, Self::Error> {
        let current = raw.current_preview_digest.or(raw.step_digest);
        Self::with_pointer(
            raw.step,
            raw.state,
            raw.tx.into_option(),
            current,
            raw.preview_revision.unwrap_or(Revision::INITIAL),
            raw.record_revision.unwrap_or(Revision::INITIAL),
            raw.preview_history,
        )
    }
}

data! {
    /// Transaction identity kind. EVM is a 32-byte hash, Solana a 64-byte
    /// Ed25519 signature; each is bound to its chain by the enclosing identity.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case", tag = "kind", content = "value")]
    pub enum BridgeTransactionKind {
        EvmHash(EvmTransactionHash),
        SolanaSignature(SignatureBytes),
    }
}

data! {
    /// Chain-bound EVM or Solana transaction identity.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawBridgeTransactionIdentity")]
    pub struct BridgeTransactionIdentity {
        chain: BridgeChain,
        kind: BridgeTransactionKind,
    }
}

impl BridgeTransactionIdentity {
    pub fn new(chain: BridgeChain, kind: BridgeTransactionKind) -> Result<Self, SafeError> {
        match (&kind, is_evm_chain(chain)) {
            (BridgeTransactionKind::EvmHash(_), true) => {}
            (BridgeTransactionKind::SolanaSignature(_), false) => {}
            _ => {
                return Err(invalid(
                    "transaction identity kind does not match the chain",
                ));
            }
        }
        Ok(Self { chain, kind })
    }

    pub fn evm(chain: BridgeChain, hash: EvmTransactionHash) -> Result<Self, SafeError> {
        Self::new(chain, BridgeTransactionKind::EvmHash(hash))
    }

    pub fn solana(signature: SignatureBytes) -> Self {
        Self {
            chain: BridgeChain::SolanaMainnetBeta,
            kind: BridgeTransactionKind::SolanaSignature(signature),
        }
    }

    pub fn chain(&self) -> BridgeChain {
        self.chain
    }

    pub fn kind(&self) -> &BridgeTransactionKind {
        &self.kind
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawBridgeTransactionIdentity {
    chain: BridgeChain,
    kind: BridgeTransactionKind,
}

impl TryFrom<RawBridgeTransactionIdentity> for BridgeTransactionIdentity {
    type Error = SafeError;

    fn try_from(raw: RawBridgeTransactionIdentity) -> Result<Self, Self::Error> {
        Self::new(raw.chain, raw.kind)
    }
}

data! {
    /// Chain-neutral frozen signed transaction bytes envelope.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawFrozenSignedBytes")]
    pub struct FrozenSignedBytes {
        chain: BridgeChain,
        bytes: Vec<u8>,
        unsigned_digest: MessageDigest,
    }
}

impl FrozenSignedBytes {
    pub fn new(
        chain: BridgeChain,
        bytes: Vec<u8>,
        unsigned_digest: MessageDigest,
    ) -> Result<Self, SafeError> {
        if bytes.is_empty() || bytes.len() > MAX_BRIDGE_TRANSACTION_BYTES {
            return Err(invalid("frozen signed transaction size is out of range"));
        }
        Ok(Self {
            chain,
            bytes,
            unsigned_digest,
        })
    }

    pub fn chain(&self) -> BridgeChain {
        self.chain
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn unsigned_digest(&self) -> MessageDigest {
        self.unsigned_digest
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawFrozenSignedBytes {
    chain: BridgeChain,
    bytes: Vec<u8>,
    unsigned_digest: MessageDigest,
}

impl TryFrom<RawFrozenSignedBytes> for FrozenSignedBytes {
    type Error = SafeError;

    fn try_from(raw: RawFrozenSignedBytes) -> Result<Self, Self::Error> {
        Self::new(raw.chain, raw.bytes, raw.unsigned_digest)
    }
}

data! {
    /// One chain-bound step digest or message digest entry for last-known facts.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawLastKnownFact")]
    pub struct LastKnownFact {
        key: String,
        value: String,
        observed_at: Timestamp,
    }
}

impl LastKnownFact {
    pub fn new(
        key: impl Into<String>,
        value: impl Into<String>,
        observed_at: Timestamp,
    ) -> Result<Self, SafeError> {
        let key = key.into();
        let value = value.into();
        if key.is_empty()
            || key.len() > 128
            || !key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        {
            return Err(invalid("last known fact key is invalid"));
        }
        if value.is_empty() || value.len() > 8_192 || value.chars().any(char::is_control) {
            return Err(invalid("last known fact value is invalid"));
        }
        if observed_at.as_millis() <= 0 {
            return Err(invalid("last known fact time must be positive"));
        }
        Ok(Self {
            key,
            value,
            observed_at,
        })
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn observed_at(&self) -> Timestamp {
        self.observed_at
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawLastKnownFact {
    key: String,
    value: String,
    observed_at: Timestamp,
}

impl TryFrom<RawLastKnownFact> for LastKnownFact {
    type Error = SafeError;

    fn try_from(raw: RawLastKnownFact) -> Result<Self, Self::Error> {
        Self::new(raw.key, raw.value, raw.observed_at)
    }
}

data! {
    /// Verified transfer facts: source/destination domains, source asset,
    /// amount and destination recipient. A mismatched set cannot be built.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawVerifiedTransferFacts")]
    pub struct VerifiedTransferFacts {
        source_domain: CctpDomain,
        destination_domain: CctpDomain,
        asset: NativeUsdcAsset,
        amount: UsdcAmount,
        recipient: BridgeRecipient,
    }
}

impl VerifiedTransferFacts {
    pub fn new(
        source_domain: CctpDomain,
        destination_domain: CctpDomain,
        asset: NativeUsdcAsset,
        amount: UsdcAmount,
        recipient: BridgeRecipient,
    ) -> Result<Self, SafeError> {
        let source = source_domain.chain();
        let destination = destination_domain.chain();
        BridgeRoute::new(source, destination)
            .map_err(|_| invalid("verified transfer domains are not an approved route"))?;
        if asset.chain() != source {
            return Err(invalid("verified asset does not match the source chain"));
        }
        if recipient.chain() != destination {
            return Err(invalid(
                "verified recipient does not match the destination chain",
            ));
        }
        Ok(Self {
            source_domain,
            destination_domain,
            asset,
            amount,
            recipient,
        })
    }

    pub fn source_domain(&self) -> CctpDomain {
        self.source_domain
    }

    pub fn destination_domain(&self) -> CctpDomain {
        self.destination_domain
    }

    pub fn asset(&self) -> &NativeUsdcAsset {
        &self.asset
    }

    pub fn amount(&self) -> UsdcAmount {
        self.amount
    }

    pub fn recipient(&self) -> &BridgeRecipient {
        &self.recipient
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawVerifiedTransferFacts {
    source_domain: CctpDomain,
    destination_domain: CctpDomain,
    asset: NativeUsdcAsset,
    amount: UsdcAmount,
    recipient: BridgeRecipient,
}

impl TryFrom<RawVerifiedTransferFacts> for VerifiedTransferFacts {
    type Error = SafeError;

    fn try_from(raw: RawVerifiedTransferFacts) -> Result<Self, Self::Error> {
        Self::new(
            raw.source_domain,
            raw.destination_domain,
            raw.asset,
            raw.amount,
            raw.recipient,
        )
    }
}

data! {
    /// Safe durable transfer identifier usable as one store path component.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct BridgeTransferId(String);
}

impl BridgeTransferId {
    pub fn parse(input: &str) -> Result<Self, SafeError> {
        if input.is_empty()
            || input.len() > 128
            || !input
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            || input == "-"
            || input == "_"
        {
            return Err(invalid("invalid bridge transfer id"));
        }
        Ok(Self(input.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for BridgeTransferId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for BridgeTransferId {
    type Err = SafeError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::parse(text)
    }
}

impl Serialize for BridgeTransferId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for BridgeTransferId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// Durable per-transfer record: source request identity, burn transaction,
    /// message identity, verified facts, per-step states and last-known facts.
    /// Independent of any local preview.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawBridgeTransferRecord")]
    pub struct BridgeTransferRecord {
        schema_version: FormatVersion,
        transfer_id: BridgeTransferId,
        route: BridgeRoute,
        source_request_id: RequestId,
        payer: ChainAccountAddress,
        recipient: BridgeRecipient,
        amount: UsdcAmount,
        mode: BridgeMode,
        fee_bound: UsdcFee,
        status: BridgeTransferStatus,
        next_step: BridgeNextStep,
        burn_tx: Option<BridgeTransactionIdentity>,
        message_id: Option<MessageId>,
        verified: Option<VerifiedTransferFacts>,
        approve: BridgeStepRecord,
        burn: BridgeStepRecord,
        receive: BridgeStepRecord,
        last_known: Vec<LastKnownFact>,
        updated_at: Timestamp,
    }
}

impl BridgeTransferRecord {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        transfer_id: BridgeTransferId,
        route: BridgeRoute,
        source_request_id: RequestId,
        payer: ChainAccountAddress,
        recipient: BridgeRecipient,
        amount: UsdcAmount,
        mode: BridgeMode,
        fee_bound: UsdcFee,
        status: BridgeTransferStatus,
        next_step: BridgeNextStep,
        burn_tx: Option<BridgeTransactionIdentity>,
        message_id: Option<MessageId>,
        verified: Option<VerifiedTransferFacts>,
        approve: BridgeStepRecord,
        burn: BridgeStepRecord,
        receive: BridgeStepRecord,
        last_known: Vec<LastKnownFact>,
        updated_at: Timestamp,
    ) -> Result<Self, SafeError> {
        if source_request_id.0.is_empty() {
            return Err(invalid("source request identity is required"));
        }
        if payer.chain() != route.source() {
            return Err(invalid("payer chain does not match the route source"));
        }
        if recipient.chain() != route.destination() {
            return Err(invalid(
                "recipient chain does not match the route destination",
            ));
        }
        if fee_bound.base_units() >= amount.base_units() {
            return Err(invalid("fee bound must be less than the transfer amount"));
        }
        if updated_at.as_millis() <= 0 {
            return Err(invalid("transfer record update time must be positive"));
        }
        if approve.step() != BridgeWriteStep::Approve
            || burn.step() != BridgeWriteStep::Burn
            || receive.step() != BridgeWriteStep::Receive
        {
            return Err(invalid("step record kind disagrees with its slot"));
        }
        if !is_evm_chain(route.source())
            && (approve.state() != BridgeStepState::Skipped || approve.tx().is_some())
        {
            return Err(invalid("Solana source must skip the approval step"));
        }
        validate_step_chain(approve.tx(), route.source())?;
        validate_step_chain(burn.tx(), route.source())?;
        validate_step_chain(receive.tx(), route.destination())?;
        if approve.state() == BridgeStepState::Confirmed && approve.tx().is_none() {
            return Err(invalid(
                "confirmed approval requires a transaction identity",
            ));
        }
        if let Some(verified) = &verified {
            if message_id.is_none() || burn.tx().is_none() {
                return Err(invalid(
                    "verified facts require burn transaction and message id",
                ));
            }
            if burn.state() != BridgeStepState::Confirmed {
                return Err(invalid("verified facts require a confirmed burn"));
            }
            if verified.source_domain() != route.source_domain()
                || verified.destination_domain() != route.destination_domain()
                || verified.amount() != amount
                || verified.recipient() != &recipient
            {
                return Err(invalid("verified facts disagree with the transfer record"));
            }
            if verified.asset().chain() != route.source() {
                return Err(invalid(
                    "verified asset chain disagrees with the route source",
                ));
            }
        }
        if message_id.is_some()
            && (burn.tx().is_none() || burn.state() != BridgeStepState::Confirmed)
        {
            return Err(invalid(
                "message identity requires a confirmed burn transaction",
            ));
        }
        if receive.state() != BridgeStepState::NotStarted
            && receive.state() != BridgeStepState::Skipped
            && (verified.is_none() || message_id.is_none())
        {
            return Err(invalid(
                "receive progress requires verified facts and message identity",
            ));
        }
        match status {
            BridgeTransferStatus::Completed => {
                if receive.state() != BridgeStepState::Confirmed
                    || receive.tx().is_none()
                    || burn.state() != BridgeStepState::Confirmed
                    || message_id.is_none()
                    || verified.is_none()
                {
                    return Err(invalid(
                        "completed transfer requires confirmed burn and receive",
                    ));
                }
                if next_step != BridgeNextStep::Complete {
                    return Err(invalid(
                        "completed transfer must report the complete next step",
                    ));
                }
            }
            BridgeTransferStatus::AttestationPending
            | BridgeTransferStatus::AttestationExpired
            | BridgeTransferStatus::AttestationReady => {
                if burn.state() != BridgeStepState::Confirmed
                    || message_id.is_none()
                    || verified.is_none()
                {
                    return Err(invalid(
                        "attestation status requires a confirmed burn and verified facts",
                    ));
                }
            }
            BridgeTransferStatus::ReceiveSimulated => {
                if receive.state() != BridgeStepState::Simulated {
                    return Err(invalid(
                        "receive simulated status requires a simulated receive step",
                    ));
                }
            }
            BridgeTransferStatus::ReceiveConfirmed => {
                if receive.state() != BridgeStepState::Confirmed || receive.tx().is_none() {
                    return Err(invalid(
                        "receive confirmed status requires a confirmed receive step",
                    ));
                }
            }
            BridgeTransferStatus::ReceiveUnknown | BridgeTransferStatus::SubmitUnknown => {
                if burn.state() != BridgeStepState::SubmitUnknown
                    && receive.state() != BridgeStepState::SubmitUnknown
                {
                    return Err(invalid("submit unknown status requires an unknown step"));
                }
            }
            BridgeTransferStatus::ReceiveFailed => {
                if !matches!(
                    receive.state(),
                    BridgeStepState::Failed | BridgeStepState::Rejected
                ) {
                    return Err(invalid(
                        "receive failed status requires a failed receive step",
                    ));
                }
            }
            BridgeTransferStatus::BurnUnknown => {
                if burn.state() != BridgeStepState::SubmitUnknown {
                    return Err(invalid("burn unknown status requires an unknown burn step"));
                }
            }
            BridgeTransferStatus::BurnSimulated => {
                if burn.state() != BridgeStepState::Simulated {
                    return Err(invalid(
                        "burn simulated status requires a simulated burn step",
                    ));
                }
            }
            BridgeTransferStatus::BurnConfirmed => {
                if burn.state() != BridgeStepState::Confirmed || burn.tx().is_none() {
                    return Err(invalid(
                        "burn confirmed status requires a confirmed burn step",
                    ));
                }
            }
            BridgeTransferStatus::BurnFailed => {
                if !matches!(
                    burn.state(),
                    BridgeStepState::Failed | BridgeStepState::Rejected
                ) {
                    return Err(invalid("burn failed status requires a failed burn step"));
                }
            }
            BridgeTransferStatus::Precheck
            | BridgeTransferStatus::Quoted
            | BridgeTransferStatus::ApproveNeeded
            | BridgeTransferStatus::ApproveSkipped
            | BridgeTransferStatus::ApproveSimulated
            | BridgeTransferStatus::ApproveConfirmed => {
                if burn.state() != BridgeStepState::NotStarted
                    || receive.state() != BridgeStepState::NotStarted
                {
                    return Err(invalid(
                        "pre-burn status must not carry burn or receive progress",
                    ));
                }
            }
            _ => {}
        }
        if status == BridgeTransferStatus::ManualIntervention
            && next_step != BridgeNextStep::ManualIntervention
        {
            return Err(invalid(
                "manual intervention status must report manual intervention",
            ));
        }
        if next_step == BridgeNextStep::Complete && status != BridgeTransferStatus::Completed {
            return Err(invalid("complete next step requires a completed transfer"));
        }
        let mut seen_keys = BTreeSet::new();
        for fact in &last_known {
            if !seen_keys.insert(fact.key().to_string()) {
                return Err(invalid(
                    "transfer record contains duplicate last-known facts",
                ));
            }
        }
        Ok(Self {
            schema_version: FormatVersion::new(BRIDGE_TRANSFER_SCHEMA_VERSION),
            transfer_id,
            route,
            source_request_id,
            payer,
            recipient,
            amount,
            mode,
            fee_bound,
            status,
            next_step,
            burn_tx,
            message_id,
            verified,
            approve,
            burn,
            receive,
            last_known,
            updated_at,
        })
    }

    pub fn schema_version(&self) -> &FormatVersion {
        &self.schema_version
    }

    pub fn transfer_id(&self) -> &BridgeTransferId {
        &self.transfer_id
    }

    pub fn route(&self) -> BridgeRoute {
        self.route
    }

    pub fn source_request_id(&self) -> &RequestId {
        &self.source_request_id
    }

    pub fn payer(&self) -> &ChainAccountAddress {
        &self.payer
    }

    pub fn recipient(&self) -> &BridgeRecipient {
        &self.recipient
    }

    pub fn amount(&self) -> UsdcAmount {
        self.amount
    }

    pub fn mode(&self) -> BridgeMode {
        self.mode
    }

    pub fn fee_bound(&self) -> UsdcFee {
        self.fee_bound
    }

    pub fn status(&self) -> BridgeTransferStatus {
        self.status
    }

    pub fn next_step(&self) -> BridgeNextStep {
        self.next_step
    }

    pub fn burn_tx(&self) -> Option<&BridgeTransactionIdentity> {
        self.burn_tx.as_ref()
    }

    pub fn message_id(&self) -> Option<MessageId> {
        self.message_id
    }

    pub fn verified(&self) -> Option<&VerifiedTransferFacts> {
        self.verified.as_ref()
    }

    pub fn approve(&self) -> &BridgeStepRecord {
        &self.approve
    }

    pub fn burn(&self) -> &BridgeStepRecord {
        &self.burn
    }

    pub fn receive(&self) -> &BridgeStepRecord {
        &self.receive
    }

    pub fn last_known(&self) -> &[LastKnownFact] {
        &self.last_known
    }

    pub fn updated_at(&self) -> Timestamp {
        self.updated_at
    }

    /// Replace one step record and rebuild the checked transfer record,
    /// preserving every other durable field. Pointer/history invariants are
    /// enforced by the store CAS layer.
    pub fn with_step_record(
        &self,
        step_record: BridgeStepRecord,
        updated_at: Timestamp,
    ) -> Result<Self, SafeError> {
        let (approve, burn, receive) = match step_record.step() {
            BridgeWriteStep::Approve => (step_record, self.burn.clone(), self.receive.clone()),
            BridgeWriteStep::Burn => (self.approve.clone(), step_record, self.receive.clone()),
            BridgeWriteStep::Receive => (self.approve.clone(), self.burn.clone(), step_record),
        };
        Self::new(
            self.transfer_id.clone(),
            self.route,
            self.source_request_id.clone(),
            self.payer.clone(),
            self.recipient.clone(),
            self.amount,
            self.mode,
            self.fee_bound,
            self.status,
            self.next_step,
            self.burn_tx.clone(),
            self.message_id,
            self.verified.clone(),
            approve,
            burn,
            receive,
            self.last_known.clone(),
            updated_at,
        )
    }
}

fn validate_step_chain(
    tx: Option<&BridgeTransactionIdentity>,
    expected_chain: BridgeChain,
) -> Result<(), SafeError> {
    if let Some(tx) = tx {
        if tx.chain() != expected_chain {
            return Err(invalid(
                "step transaction chain does not match the route step",
            ));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawBridgeTransferRecord {
    schema_version: FormatVersion,
    transfer_id: BridgeTransferId,
    route: BridgeRoute,
    source_request_id: RequestId,
    payer: ChainAccountAddress,
    recipient: BridgeRecipient,
    amount: UsdcAmount,
    mode: BridgeMode,
    fee_bound: UsdcFee,
    status: BridgeTransferStatus,
    next_step: BridgeNextStep,
    burn_tx: NullableField<BridgeTransactionIdentity>,
    message_id: NullableField<MessageId>,
    verified: NullableField<VerifiedTransferFacts>,
    approve: BridgeStepRecord,
    burn: BridgeStepRecord,
    receive: BridgeStepRecord,
    last_known: Vec<LastKnownFact>,
    updated_at: Timestamp,
}

impl TryFrom<RawBridgeTransferRecord> for BridgeTransferRecord {
    type Error = SafeError;

    fn try_from(raw: RawBridgeTransferRecord) -> Result<Self, Self::Error> {
        if raw.schema_version != FormatVersion::new(BRIDGE_TRANSFER_SCHEMA_VERSION) {
            return Err(invalid("unsupported bridge transfer record version"));
        }
        Self::new(
            raw.transfer_id,
            raw.route,
            raw.source_request_id,
            raw.payer,
            raw.recipient,
            raw.amount,
            raw.mode,
            raw.fee_bound,
            raw.status,
            raw.next_step,
            raw.burn_tx.into_option(),
            raw.message_id.into_option(),
            raw.verified.into_option(),
            raw.approve,
            raw.burn,
            raw.receive,
            raw.last_known,
            raw.updated_at,
        )
    }
}

data! {
    /// Chain-bound signature bytes for a bridge step: 65-byte EVM ECDSA
    /// `r||s||v` or 64-byte Solana Ed25519 signature.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawBridgeSignature")]
    pub struct BridgeSignature {
        chain: BridgeChain,
        bytes: Vec<u8>,
    }
}

impl BridgeSignature {
    pub fn new(chain: BridgeChain, bytes: Vec<u8>) -> Result<Self, SafeError> {
        let expected_len = if is_evm_chain(chain) { 65 } else { 64 };
        if bytes.len() != expected_len {
            return Err(invalid("bridge signature length does not match the chain"));
        }
        if bytes.iter().all(|byte| *byte == 0) {
            return Err(invalid("bridge signature must not be all zero"));
        }
        Ok(Self { chain, bytes })
    }

    pub fn chain(&self) -> BridgeChain {
        self.chain
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawBridgeSignature {
    chain: BridgeChain,
    bytes: Vec<u8>,
}

impl TryFrom<RawBridgeSignature> for BridgeSignature {
    type Error = SafeError;

    fn try_from(raw: RawBridgeSignature) -> Result<Self, Self::Error> {
        Self::new(raw.chain, raw.bytes)
    }
}

data! {
    /// One-time bridge preview state. Transitions are decided by the component
    /// and store layers; unknown never becomes failed or completed here.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum BridgePreviewState {
        Available,
        Superseded {
            superseded_at: Timestamp,
        },
        Stale {
            stale_at: Timestamp,
        },
        Claimed {
            claimed_at: Timestamp,
        },
        SignedVerified {
            signature: BridgeSignature,
            signed_at: Timestamp,
        },
        Frozen {
            signature: BridgeSignature,
            frozen_at: Timestamp,
        },
        Submitted {
            signature: BridgeSignature,
            submitted_at: Timestamp,
        },
        Confirmed {
            signature: BridgeSignature,
            tx: BridgeTransactionIdentity,
            confirmed_at: Timestamp,
        },
        Failed {
            signature: Option<BridgeSignature>,
            failed_at: Timestamp,
        },
        Unknown {
            signature: Option<BridgeSignature>,
            observed_at: Timestamp,
        },
    }
}

data! {
    /// Locally persisted single-step bridge preview record. It binds the
    /// transfer id, step, route, amount, mode, fee bound, recipient and message
    /// identity to one 300-second digest preview and never contains secrets.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawBridgePreviewRecord")]
    pub struct BridgePreviewRecord {
        schema_version: FormatVersion,
        digest: BridgeDigest,
        transfer_id: BridgeTransferId,
        source_request_id: RequestId,
        step: BridgeWriteStep,
        route: BridgeRoute,
        amount: UsdcAmount,
        mode: BridgeMode,
        fee_bound: UsdcFee,
        recipient: BridgeRecipient,
        message_id: Option<MessageId>,
        canonical_payload: Vec<u8>,
        nonce: String,
        issued_at: Timestamp,
        expires_at: Timestamp,
        revision: Revision,
        state: BridgePreviewState,
    }
}

impl BridgePreviewRecord {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        digest: BridgeDigest,
        transfer_id: BridgeTransferId,
        source_request_id: RequestId,
        step: BridgeWriteStep,
        route: BridgeRoute,
        amount: UsdcAmount,
        mode: BridgeMode,
        fee_bound: UsdcFee,
        recipient: BridgeRecipient,
        message_id: Option<MessageId>,
        canonical_payload: Vec<u8>,
        nonce: impl Into<String>,
        issued_at: Timestamp,
        expires_at: Timestamp,
        revision: Revision,
        state: BridgePreviewState,
    ) -> Result<Self, SafeError> {
        if source_request_id.0.is_empty() {
            return Err(invalid("source request identity is required"));
        }
        if recipient.chain() != route.destination() {
            return Err(invalid(
                "preview recipient does not match the route destination",
            ));
        }
        if fee_bound.base_units() >= amount.base_units() {
            return Err(invalid("fee bound must be less than the transfer amount"));
        }
        match step {
            BridgeWriteStep::Approve => {
                if message_id.is_some() {
                    return Err(invalid("approval preview must not bind a message identity"));
                }
            }
            BridgeWriteStep::Burn | BridgeWriteStep::Receive => {
                if message_id.is_none() {
                    return Err(invalid(
                        "burn and receive previews require a message identity",
                    ));
                }
            }
        }
        let nonce = nonce.into();
        if nonce.is_empty()
            || nonce.len() > 128
            || !nonce
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err(invalid("preview nonce is invalid"));
        }
        if canonical_payload.is_empty()
            || canonical_payload.len() > MAX_BRIDGE_PREVIEW_PAYLOAD_BYTES
        {
            return Err(invalid("preview payload size is out of range"));
        }
        if issued_at.as_millis() < 0 {
            return Err(invalid("preview issue time must not be negative"));
        }
        let expected_expiry = issued_at
            .as_millis()
            .checked_add(BRIDGE_PREVIEW_TTL_MILLIS)
            .ok_or_else(|| invalid("preview expiry overflows"))?;
        if expires_at.as_millis() != expected_expiry {
            return Err(invalid(
                "preview expiry must equal issue time plus 300000 ms",
            ));
        }
        let expected_chain = step_chain(route, step);
        match &state {
            BridgePreviewState::Available
            | BridgePreviewState::Superseded { .. }
            | BridgePreviewState::Stale { .. }
            | BridgePreviewState::Claimed { .. } => {}
            BridgePreviewState::SignedVerified { signature, .. }
            | BridgePreviewState::Frozen { signature, .. }
            | BridgePreviewState::Submitted { signature, .. } => {
                if signature.chain() != expected_chain {
                    return Err(invalid("preview signature chain does not match the step"));
                }
            }
            BridgePreviewState::Confirmed { signature, tx, .. } => {
                if signature.chain() != expected_chain || tx.chain() != expected_chain {
                    return Err(invalid(
                        "confirmed preview signature or transaction disagrees with the step",
                    ));
                }
            }
            BridgePreviewState::Failed { signature, .. }
            | BridgePreviewState::Unknown { signature, .. } => {
                if let Some(signature) = signature {
                    if signature.chain() != expected_chain {
                        return Err(invalid("preview signature chain does not match the step"));
                    }
                }
            }
        }
        Ok(Self {
            schema_version: FormatVersion::new(BRIDGE_PREVIEW_SCHEMA_VERSION),
            digest,
            transfer_id,
            source_request_id,
            step,
            route,
            amount,
            mode,
            fee_bound,
            recipient,
            message_id,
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

    pub fn digest(&self) -> BridgeDigest {
        self.digest
    }

    pub fn transfer_id(&self) -> &BridgeTransferId {
        &self.transfer_id
    }

    pub fn source_request_id(&self) -> &RequestId {
        &self.source_request_id
    }

    pub fn step(&self) -> BridgeWriteStep {
        self.step
    }

    pub fn route(&self) -> BridgeRoute {
        self.route
    }

    pub fn amount(&self) -> UsdcAmount {
        self.amount
    }

    pub fn mode(&self) -> BridgeMode {
        self.mode
    }

    pub fn fee_bound(&self) -> UsdcFee {
        self.fee_bound
    }

    pub fn recipient(&self) -> &BridgeRecipient {
        &self.recipient
    }

    pub fn message_id(&self) -> Option<MessageId> {
        self.message_id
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

    pub fn state(&self) -> &BridgePreviewState {
        &self.state
    }

    /// Build a new immutable-content preview record carrying an updated
    /// lifecycle revision and state. Digest, payload, binding and expiry are
    /// preserved; transitions are validated by the store layer.
    pub fn with_state(
        &self,
        revision: Revision,
        state: BridgePreviewState,
    ) -> Result<Self, SafeError> {
        Self::new(
            self.digest,
            self.transfer_id.clone(),
            self.source_request_id.clone(),
            self.step,
            self.route,
            self.amount,
            self.mode,
            self.fee_bound,
            self.recipient.clone(),
            self.message_id,
            self.canonical_payload.clone(),
            self.nonce.clone(),
            self.issued_at,
            self.expires_at,
            revision,
            state,
        )
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawBridgePreviewRecord {
    schema_version: FormatVersion,
    digest: BridgeDigest,
    transfer_id: BridgeTransferId,
    source_request_id: RequestId,
    step: BridgeWriteStep,
    route: BridgeRoute,
    amount: UsdcAmount,
    mode: BridgeMode,
    fee_bound: UsdcFee,
    recipient: BridgeRecipient,
    message_id: NullableField<MessageId>,
    canonical_payload: Vec<u8>,
    nonce: String,
    issued_at: Timestamp,
    expires_at: Timestamp,
    revision: Revision,
    state: BridgePreviewState,
}

impl TryFrom<RawBridgePreviewRecord> for BridgePreviewRecord {
    type Error = SafeError;

    fn try_from(raw: RawBridgePreviewRecord) -> Result<Self, Self::Error> {
        if raw.schema_version != FormatVersion::new(BRIDGE_PREVIEW_SCHEMA_VERSION) {
            return Err(invalid("unsupported bridge preview record version"));
        }
        Self::new(
            raw.digest,
            raw.transfer_id,
            raw.source_request_id,
            raw.step,
            raw.route,
            raw.amount,
            raw.mode,
            raw.fee_bound,
            raw.recipient,
            raw.message_id.into_option(),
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
    /// Three-way submission state for a bridge step: not submitted, submitted
    /// (current step only) or unknown. JSON strings are `false`, `true` and
    /// `unknown`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum SubmittedState {
        False,
        True,
        Unknown,
    }
}

impl SubmittedState {
    pub const fn as_str(self) -> &'static str {
        match self {
            SubmittedState::False => "false",
            SubmittedState::True => "true",
            SubmittedState::Unknown => "unknown",
        }
    }
}

data! {
    /// Why one report field is null. Every missing value must have exactly one
    /// non-empty reason; zero is never filled in for a missing value.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawBridgeFieldReason")]
    pub struct BridgeFieldReason {
        field: String,
        reason: String,
    }
}

impl BridgeFieldReason {
    pub fn new(field: impl Into<String>, reason: impl Into<String>) -> Result<Self, SafeError> {
        let field = field.into();
        let reason = reason.into();
        if field.is_empty()
            || field.len() > 128
            || !field
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        {
            return Err(invalid("report field reason names an invalid field"));
        }
        if reason.is_empty() || reason.len() > 256 || reason.chars().any(char::is_control) {
            return Err(invalid("report field reason must name a reason"));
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
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawBridgeFieldReason {
    field: String,
    reason: String,
}

impl TryFrom<RawBridgeFieldReason> for BridgeFieldReason {
    type Error = SafeError;

    fn try_from(raw: RawBridgeFieldReason) -> Result<Self, Self::Error> {
        Self::new(raw.field, raw.reason)
    }
}

/// Optional report fields that must have exactly one reason when null.
const BRIDGE_REPORT_REASON_FIELDS: &[&str] = &[
    "transferId",
    "route",
    "mode",
    "amount",
    "quote",
    "sourceTx",
    "destinationTx",
    "messageId",
    "attestation",
    "confirmationDigest",
    "expiresAt",
    "nextStep",
];

pub const BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS: usize = 256;
pub const BRIDGE_DIAGNOSTIC_MAX_ERROR_DATA_CHARS: usize = 256;
pub const BRIDGE_DIAGNOSTIC_MAX_LOGS: usize = 8;
pub const BRIDGE_DIAGNOSTIC_MAX_LOG_CHARS: usize = 256;
pub const BRIDGE_DIAGNOSTIC_MAX_LOG_TOTAL_CHARS: usize = 1_024;

data! {
    /// Coarse fail-closed category for structured simulation or Iris
    /// diagnostics. Older categories keep their exact wire strings.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum BridgeSimulationDiagnosticCategory {
        RpcRequestError,
        RpcRejected,
        HttpRejected,
        TransportError,
        Timeout,
        LocalValidation,
        Precondition,
        ProgramRejected,
        RpcUnavailable,
        MalformedResponse,
        IrisTransportError,
        IrisHttpError,
        IrisNonJsonResponse,
        IrisShapeMismatch,
        Other,
    }
}

impl BridgeSimulationDiagnosticCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RpcRequestError => "rpc_request_error",
            Self::RpcRejected => "rpc_rejected",
            Self::HttpRejected => "http_rejected",
            Self::TransportError => "transport_error",
            Self::Timeout => "timeout",
            Self::LocalValidation => "local_validation",
            Self::Precondition => "precondition",
            Self::ProgramRejected => "program_rejected",
            Self::RpcUnavailable => "rpc_unavailable",
            Self::MalformedResponse => "malformed_response",
            Self::IrisTransportError => "iris_transport_error",
            Self::IrisHttpError => "iris_http_error",
            Self::IrisNonJsonResponse => "iris_non_json_response",
            Self::IrisShapeMismatch => "iris_shape_mismatch",
            Self::Other => "other",
        }
    }
}

data! {
    /// Bounded, de-identified simulation diagnostic attached to an otherwise
    /// unchanged fixed error. It never carries an RPC URL, credentials or raw
    /// key material.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawBridgeSimulationDiagnostics")]
    pub struct BridgeSimulationDiagnostics {
        category: BridgeSimulationDiagnosticCategory,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rpc_error_code: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rpc_error_data: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        http_status: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        logs: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        units_consumed: Option<u64>,
    }
}

impl BridgeSimulationDiagnostics {
    pub fn new(
        category: BridgeSimulationDiagnosticCategory,
        rpc_error_code: Option<i64>,
        message: Option<String>,
        logs: Vec<String>,
        units_consumed: Option<u64>,
    ) -> Result<Self, SafeError> {
        if let Some(message) = &message {
            if message.is_empty()
                || message.chars().count() > BRIDGE_DIAGNOSTIC_MAX_MESSAGE_CHARS
                || message.chars().any(char::is_control)
            {
                return Err(invalid("bridge diagnostic message is invalid"));
            }
        }
        if logs.len() > BRIDGE_DIAGNOSTIC_MAX_LOGS {
            return Err(invalid("bridge diagnostic logs exceed the line limit"));
        }
        let mut total = 0usize;
        for line in &logs {
            if line.is_empty()
                || line.chars().count() > BRIDGE_DIAGNOSTIC_MAX_LOG_CHARS
                || line.chars().any(char::is_control)
            {
                return Err(invalid("bridge diagnostic log line is invalid"));
            }
            total = total
                .checked_add(line.chars().count())
                .ok_or_else(|| invalid("bridge diagnostic logs overflow"))?;
        }
        if total > BRIDGE_DIAGNOSTIC_MAX_LOG_TOTAL_CHARS {
            return Err(invalid("bridge diagnostic logs exceed the total limit"));
        }
        Ok(Self {
            category,
            rpc_error_code,
            rpc_error_data: None,
            http_status: None,
            message,
            logs,
            units_consumed,
        })
    }

    /// Attach the HTTP status observed for an Iris or EVM RPC failure (for
    /// example 403 or 429) without changing any fixed error field or older
    /// diagnostic fields.
    pub fn with_http_status(mut self, status: u16) -> Self {
        self.http_status = Some(status);
        self
    }

    /// Attach bounded, sanitized RPC error `data` text without changing any
    /// fixed error field or older diagnostic fields.
    pub fn with_rpc_error_data(mut self, data: String) -> Self {
        let clean: String = data
            .chars()
            .filter(|ch| !ch.is_control())
            .take(BRIDGE_DIAGNOSTIC_MAX_ERROR_DATA_CHARS)
            .collect();
        let trimmed = clean.trim();
        if !trimmed.is_empty() {
            self.rpc_error_data = Some(trimmed.to_string());
        }
        self
    }

    pub fn category(&self) -> BridgeSimulationDiagnosticCategory {
        self.category
    }

    pub fn rpc_error_code(&self) -> Option<i64> {
        self.rpc_error_code
    }

    pub fn rpc_error_data(&self) -> Option<&str> {
        self.rpc_error_data.as_deref()
    }

    pub fn http_status(&self) -> Option<u16> {
        self.http_status
    }

    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    pub fn logs(&self) -> &[String] {
        &self.logs
    }

    pub fn units_consumed(&self) -> Option<u64> {
        self.units_consumed
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawBridgeSimulationDiagnostics {
    category: BridgeSimulationDiagnosticCategory,
    #[serde(default)]
    rpc_error_code: Option<i64>,
    #[serde(default)]
    rpc_error_data: Option<String>,
    #[serde(default)]
    http_status: Option<u16>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    logs: Vec<String>,
    #[serde(default)]
    units_consumed: Option<u64>,
}

impl TryFrom<RawBridgeSimulationDiagnostics> for BridgeSimulationDiagnostics {
    type Error = SafeError;

    fn try_from(raw: RawBridgeSimulationDiagnostics) -> Result<Self, Self::Error> {
        let diagnostics = Self::new(
            raw.category,
            raw.rpc_error_code,
            raw.message,
            raw.logs,
            raw.units_consumed,
        )?;
        let diagnostics = match raw.rpc_error_data {
            Some(data) => {
                if data.chars().count() > BRIDGE_DIAGNOSTIC_MAX_ERROR_DATA_CHARS
                    || data.chars().any(char::is_control)
                {
                    return Err(invalid("bridge diagnostic RPC error data is invalid"));
                }
                diagnostics.with_rpc_error_data(data)
            }
            None => diagnostics,
        };
        Ok(match raw.http_status {
            Some(status) => {
                if !(100..=599).contains(&status) {
                    return Err(invalid("bridge diagnostic HTTP status is out of range"));
                }
                diagnostics.with_http_status(status)
            }
            None => diagnostics,
        })
    }
}

data! {
    /// Single sealed bridge report shared by text and JSON projections.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", try_from = "RawBridgeReport")]
    pub struct BridgeReport {
        schema_version: FormatVersion,
        command: BridgeCommand,
        step_result: BridgeStepResult,
        submitted: SubmittedState,
        transfer_status: BridgeTransferStatus,
        transfer_id: Option<BridgeTransferId>,
        route: Option<BridgeRoute>,
        mode: Option<BridgeMode>,
        amount: Option<UsdcAmount>,
        quote: Option<BridgeQuote>,
        source_tx: Option<BridgeTransactionIdentity>,
        destination_tx: Option<BridgeTransactionIdentity>,
        message_id: Option<MessageId>,
        attestation: Option<IrisAttestation>,
        confirmation_digest: Option<BridgeDigest>,
        expires_at: Option<Timestamp>,
        next_step: Option<BridgeNextStep>,
        error: Option<BridgeError>,
        warnings: Vec<String>,
        missing_reasons: Vec<BridgeFieldReason>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        diagnostics: Option<BridgeSimulationDiagnostics>,
        observed_at: Timestamp,
    }
}

impl BridgeReport {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        command: BridgeCommand,
        step_result: BridgeStepResult,
        submitted: SubmittedState,
        transfer_status: BridgeTransferStatus,
        transfer_id: Option<BridgeTransferId>,
        route: Option<BridgeRoute>,
        mode: Option<BridgeMode>,
        amount: Option<UsdcAmount>,
        quote: Option<BridgeQuote>,
        source_tx: Option<BridgeTransactionIdentity>,
        destination_tx: Option<BridgeTransactionIdentity>,
        message_id: Option<MessageId>,
        attestation: Option<IrisAttestation>,
        confirmation_digest: Option<BridgeDigest>,
        expires_at: Option<Timestamp>,
        next_step: Option<BridgeNextStep>,
        error: Option<BridgeError>,
        warnings: Vec<String>,
        missing_reasons: Vec<BridgeFieldReason>,
        observed_at: Timestamp,
    ) -> Result<Self, SafeError> {
        if observed_at.as_millis() <= 0 {
            return Err(invalid("report observation time must be positive"));
        }
        if confirmation_digest.is_some() != expires_at.is_some() {
            return Err(invalid(
                "confirmation digest and expiry must appear together",
            ));
        }
        if let Some(quote) = &quote {
            if route != Some(quote.route())
                || amount != Some(quote.amount())
                || mode != Some(quote.mode())
            {
                return Err(invalid("report fields disagree with the quote"));
            }
        }
        if let Some(route) = route {
            if let Some(tx) = &source_tx {
                if tx.chain() != route.source() {
                    return Err(invalid(
                        "source transaction does not match the route source",
                    ));
                }
            }
            if let Some(tx) = &destination_tx {
                if tx.chain() != route.destination() {
                    return Err(invalid(
                        "destination transaction does not match the route destination",
                    ));
                }
            }
        } else if source_tx.is_some() || destination_tx.is_some() {
            return Err(invalid("transaction identity requires a route"));
        }
        if submitted == SubmittedState::True && source_tx.is_none() && destination_tx.is_none() {
            return Err(invalid("submitted report requires a transaction identity"));
        }
        if transfer_status == BridgeTransferStatus::Completed && destination_tx.is_none() {
            return Err(invalid(
                "completed report requires a destination transaction",
            ));
        }
        if transfer_status == BridgeTransferStatus::Completed
            && next_step != Some(BridgeNextStep::Complete)
        {
            return Err(invalid(
                "completed report must report the complete next step",
            ));
        }
        let expected: BTreeSet<&str> = [
            ("transferId", transfer_id.is_none()),
            ("route", route.is_none()),
            ("mode", mode.is_none()),
            ("amount", amount.is_none()),
            ("quote", quote.is_none()),
            ("sourceTx", source_tx.is_none()),
            ("destinationTx", destination_tx.is_none()),
            ("messageId", message_id.is_none()),
            ("attestation", attestation.is_none()),
            ("confirmationDigest", confirmation_digest.is_none()),
            ("expiresAt", expires_at.is_none()),
            ("nextStep", next_step.is_none()),
        ]
        .into_iter()
        .filter_map(|(field, missing)| missing.then_some(field))
        .collect();
        let mut provided = BTreeSet::new();
        for entry in &missing_reasons {
            if !BRIDGE_REPORT_REASON_FIELDS.contains(&entry.field()) {
                return Err(invalid("report reason names an unknown field"));
            }
            if !provided.insert(entry.field()) {
                return Err(invalid("duplicate report field reason"));
            }
        }
        if provided != expected {
            return Err(invalid(
                "report missing reasons must cover exactly the null fields",
            ));
        }
        Ok(Self {
            schema_version: FormatVersion::new(BRIDGE_OUTPUT_SCHEMA_VERSION),
            command,
            step_result,
            submitted,
            transfer_status,
            transfer_id,
            route,
            mode,
            amount,
            quote,
            source_tx,
            destination_tx,
            message_id,
            attestation,
            confirmation_digest,
            expires_at,
            next_step,
            error,
            warnings,
            missing_reasons,
            diagnostics: None,
            observed_at,
        })
    }

    /// Attach optional structured diagnostics without changing the fixed
    /// error fields, decision path or report invariants.
    pub fn with_diagnostics(mut self, diagnostics: Option<BridgeSimulationDiagnostics>) -> Self {
        self.diagnostics = diagnostics;
        self
    }

    pub fn diagnostics(&self) -> Option<&BridgeSimulationDiagnostics> {
        self.diagnostics.as_ref()
    }

    pub fn schema_version(&self) -> &FormatVersion {
        &self.schema_version
    }

    pub fn command(&self) -> BridgeCommand {
        self.command
    }

    pub fn step_result(&self) -> BridgeStepResult {
        self.step_result
    }

    pub fn submitted(&self) -> SubmittedState {
        self.submitted
    }

    pub fn transfer_status(&self) -> BridgeTransferStatus {
        self.transfer_status
    }

    pub fn transfer_id(&self) -> Option<&BridgeTransferId> {
        self.transfer_id.as_ref()
    }

    pub fn route(&self) -> Option<BridgeRoute> {
        self.route
    }

    pub fn mode(&self) -> Option<BridgeMode> {
        self.mode
    }

    pub fn amount(&self) -> Option<UsdcAmount> {
        self.amount
    }

    pub fn quote(&self) -> Option<&BridgeQuote> {
        self.quote.as_ref()
    }

    pub fn source_tx(&self) -> Option<&BridgeTransactionIdentity> {
        self.source_tx.as_ref()
    }

    pub fn destination_tx(&self) -> Option<&BridgeTransactionIdentity> {
        self.destination_tx.as_ref()
    }

    pub fn message_id(&self) -> Option<MessageId> {
        self.message_id
    }

    pub fn attestation(&self) -> Option<&IrisAttestation> {
        self.attestation.as_ref()
    }

    pub fn confirmation_digest(&self) -> Option<BridgeDigest> {
        self.confirmation_digest
    }

    pub fn expires_at(&self) -> Option<Timestamp> {
        self.expires_at
    }

    pub fn next_step(&self) -> Option<BridgeNextStep> {
        self.next_step
    }

    pub fn error(&self) -> Option<&BridgeError> {
        self.error.as_ref()
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn missing_reasons(&self) -> &[BridgeFieldReason] {
        &self.missing_reasons
    }

    pub fn observed_at(&self) -> Timestamp {
        self.observed_at
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RawBridgeReport {
    schema_version: FormatVersion,
    command: BridgeCommand,
    step_result: BridgeStepResult,
    submitted: SubmittedState,
    transfer_status: BridgeTransferStatus,
    transfer_id: NullableField<BridgeTransferId>,
    route: NullableField<BridgeRoute>,
    mode: NullableField<BridgeMode>,
    amount: NullableField<UsdcAmount>,
    quote: NullableField<BridgeQuote>,
    source_tx: NullableField<BridgeTransactionIdentity>,
    destination_tx: NullableField<BridgeTransactionIdentity>,
    message_id: NullableField<MessageId>,
    attestation: NullableField<IrisAttestation>,
    confirmation_digest: NullableField<BridgeDigest>,
    expires_at: NullableField<Timestamp>,
    next_step: NullableField<BridgeNextStep>,
    error: NullableField<BridgeError>,
    warnings: Vec<String>,
    missing_reasons: Vec<BridgeFieldReason>,
    #[serde(default)]
    diagnostics: Option<BridgeSimulationDiagnostics>,
    observed_at: Timestamp,
}

impl TryFrom<RawBridgeReport> for BridgeReport {
    type Error = SafeError;

    fn try_from(raw: RawBridgeReport) -> Result<Self, Self::Error> {
        if raw.schema_version != FormatVersion::new(BRIDGE_OUTPUT_SCHEMA_VERSION) {
            return Err(invalid("unsupported bridge report version"));
        }
        Self::new(
            raw.command,
            raw.step_result,
            raw.submitted,
            raw.transfer_status,
            raw.transfer_id.into_option(),
            raw.route.into_option(),
            raw.mode.into_option(),
            raw.amount.into_option(),
            raw.quote.into_option(),
            raw.source_tx.into_option(),
            raw.destination_tx.into_option(),
            raw.message_id.into_option(),
            raw.attestation.into_option(),
            raw.confirmation_digest.into_option(),
            raw.expires_at.into_option(),
            raw.next_step.into_option(),
            raw.error.into_option(),
            raw.warnings,
            raw.missing_reasons,
            raw.observed_at,
        )
        .map(|report| report.with_diagnostics(raw.diagnostics))
    }
}
