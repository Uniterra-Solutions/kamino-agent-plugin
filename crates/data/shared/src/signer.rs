//! Pure CLI-facing signer protocol data.
//!
//! These shapes describe `GetIdentity` and `SignMessage` requests/responses
//! exchanged with the independent Signer Host over its Unix domain sign socket.
//! They carry only public values and unsigned message bytes. Control-protocol
//! shapes (unlock/lock/status and passphrase frames) are deliberately absent
//! from this CLI-facing crate:
//!
//! ```compile_fail
//! use uniclaviger_data::signer::control::ControlRequest;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::signer::UnlockFrame;
//! ```
//!
//! Key material, key-file paths and decrypt/unlock operations are absent from
//! the CLI-facing signer data module:
//!
//! ```compile_fail
//! use uniclaviger_data::signer::SignerPrivateKey;
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::signer::SignerIdentityV2;
//! let identity: SignerIdentityV2 = unreachable!();
//! let _ = identity.decrypt_private_key();
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::signer::SignMessageRequest;
//! let _ = SignMessageRequest {
//!     request_id: unreachable!(),
//!     message_bytes: Vec::new(),
//!     message_digest: unreachable!(),
//!     network: unreachable!(),
//!     context: String::new(),
//! };
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::signer::SignMessageRequestV2;
//! let _ = SignMessageRequestV2 {
//!     protocol_version: 2,
//!     request_id: unreachable!(),
//!     message_bytes: Vec::new(),
//!     message_digest: unreachable!(),
//!     chain: unreachable!(),
//!     slot: unreachable!(),
//!     scheme: unreachable!(),
//!     capability: unreachable!(),
//!     expected_public_identity: unreachable!(),
//!     context: String::new(),
//! };
//! ```
//!
//! The v1 wire contract (`GetIdentity`/`SignMessage`, Ed25519/Solana-only) is
//! frozen. The v2 envelope binds every sign request to an explicit scheme,
//! chain, key slot, expected public identity, digest and capability. EVM
//! public keys, addresses and `r||s||v` signatures use dedicated shapes rather
//! than the fixed 32/64-byte Solana Ed25519 shapes.

use std::fmt;
use std::str::FromStr;

use serde::de::Error as DeError;
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uniclaviger_kernel::data;

use crate::bridge::{BridgeTransferId, BridgeWriteStep};
use crate::shapes::{Network, RequestId, SafeError, SafeErrorCode};
use crate::write::{MAX_TRANSACTION_BYTES, MessageDigest, SignatureBytes, WriteErrorCode};

pub use crate::write::{SignerPublicKey, SignerSocketPath};

/// Signer protocol version implemented by the frozen v1 Ed25519/Solana-only
/// wire contract.
pub const SIGNER_PROTOCOL_VERSION: u16 = 1;

/// Version of the v2 envelope carrying scheme, chain, key-slot, expected
/// public identity, digest and capability bindings.
pub const SIGNER_PROTOCOL_VERSION_V2: u16 = 2;

/// Maximum bytes accepted for one unsigned v2 signer message. This is a
/// signer-protocol limit, not the Solana transaction size limit, so EVM
/// transactions are not constrained by Solana-only limits.
pub const MAX_SIGNER_V2_MESSAGE_BYTES: usize = 16 * 1_024;

/// Maximum lifetime of a one-time controlled event-account capability.
pub const SIGNER_EVENT_ACCOUNT_CAPABILITY_TTL_MS: u64 = 300_000;

fn invalid(message: &'static str) -> SafeError {
    SafeError::new(SafeErrorCode::InvalidInput, message)
}

data! {
    /// Fixed v2 signer protocol errors. No variant carries raw input or
    /// secret material.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SignerProtocolError {
        UnsupportedProtocolVersion,
        UnsupportedCapability,
        SchemeMismatch,
        ChainMismatch,
        SlotMismatch,
        ExpectedIdentityMismatch,
        InvalidRequest,
        SignerLocked,
        EventAccountUnavailable,
        EventAccountBindingMismatch,
    }
}

impl SignerProtocolError {
    pub const fn as_str(self) -> &'static str {
        match self {
            SignerProtocolError::UnsupportedProtocolVersion => "UnsupportedProtocolVersion",
            SignerProtocolError::UnsupportedCapability => "UnsupportedCapability",
            SignerProtocolError::SchemeMismatch => "SchemeMismatch",
            SignerProtocolError::ChainMismatch => "ChainMismatch",
            SignerProtocolError::SlotMismatch => "SlotMismatch",
            SignerProtocolError::ExpectedIdentityMismatch => "ExpectedIdentityMismatch",
            SignerProtocolError::InvalidRequest => "InvalidRequest",
            SignerProtocolError::SignerLocked => "SignerLocked",
            SignerProtocolError::EventAccountUnavailable => "EventAccountUnavailable",
            SignerProtocolError::EventAccountBindingMismatch => "EventAccountBindingMismatch",
        }
    }
}

impl fmt::Display for SignerProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SignerProtocolError::UnsupportedProtocolVersion => {
                "signer protocol version is unsupported"
            }
            SignerProtocolError::UnsupportedCapability => "signer capability is unsupported",
            SignerProtocolError::SchemeMismatch => "signer signature scheme does not match",
            SignerProtocolError::ChainMismatch => "signer chain does not match",
            SignerProtocolError::SlotMismatch => "signer key slot does not match",
            SignerProtocolError::ExpectedIdentityMismatch => {
                "signer public identity does not match the expected identity"
            }
            SignerProtocolError::InvalidRequest => "signer request is invalid",
            SignerProtocolError::SignerLocked => "signer key slot is locked",
            SignerProtocolError::EventAccountUnavailable => {
                "signer event account capability is unavailable"
            }
            SignerProtocolError::EventAccountBindingMismatch => {
                "signer event account capability binding does not match"
            }
        })
    }
}

impl std::error::Error for SignerProtocolError {}

data! {
    /// Signature scheme accepted by the signer protocol.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SignatureScheme {
        Ed25519,
        EvmEcdsa,
    }
}

impl SignatureScheme {
    pub const fn as_str(self) -> &'static str {
        match self {
            SignatureScheme::Ed25519 => "ed25519",
            SignatureScheme::EvmEcdsa => "evm_ecdsa",
        }
    }
}

data! {
    /// Full chain identity used by the v2 signer envelope. EVM chains are not
    /// squeezed into the Solana-only [`Network`] shape.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SignerChain {
        EthereumMainnet,
        ArbitrumOne,
        SolanaMainnetBeta,
    }
}

impl SignerChain {
    pub const fn as_str(self) -> &'static str {
        match self {
            SignerChain::EthereumMainnet => "ethereum_mainnet",
            SignerChain::ArbitrumOne => "arbitrum_one",
            SignerChain::SolanaMainnetBeta => "solana_mainnet_beta",
        }
    }

    /// Numeric EVM chain id when the chain is an EVM chain.
    pub const fn chain_id(self) -> Option<u64> {
        match self {
            SignerChain::EthereumMainnet => Some(1),
            SignerChain::ArbitrumOne => Some(42_161),
            SignerChain::SolanaMainnetBeta => None,
        }
    }

    pub const fn key_slot(self) -> SignerKeySlot {
        match self {
            SignerChain::EthereumMainnet | SignerChain::ArbitrumOne => SignerKeySlot::EvmEcdsa,
            SignerChain::SolanaMainnetBeta => SignerKeySlot::SolanaEd25519,
        }
    }

    pub const fn scheme(self) -> SignatureScheme {
        self.key_slot().scheme()
    }

    /// The Solana-only chain identity corresponding to a v1 network. Only
    /// `mainnet-beta` maps; devnet/testnet are not approved signer chains.
    pub const fn from_network(network: Network) -> Option<Self> {
        match network {
            Network::MainnetBeta => Some(SignerChain::SolanaMainnetBeta),
            Network::Devnet | Network::Testnet => None,
        }
    }
}

impl fmt::Display for SignerChain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

data! {
    /// Independent key-slot identity. The two slots are mutually exclusive:
    /// a Solana Ed25519 slot can never sign EVM requests and an EVM ECDSA slot
    /// can never sign Solana requests.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SignerKeySlot {
        SolanaEd25519,
        EvmEcdsa,
    }
}

impl SignerKeySlot {
    pub const fn as_str(self) -> &'static str {
        match self {
            SignerKeySlot::SolanaEd25519 => "solana_ed25519",
            SignerKeySlot::EvmEcdsa => "evm_ecdsa",
        }
    }

    pub const fn scheme(self) -> SignatureScheme {
        match self {
            SignerKeySlot::SolanaEd25519 => SignatureScheme::Ed25519,
            SignerKeySlot::EvmEcdsa => SignatureScheme::EvmEcdsa,
        }
    }

    pub const fn capability(self) -> SignerCapability {
        match self {
            SignerKeySlot::SolanaEd25519 => SignerCapability::SolanaEd25519,
            SignerKeySlot::EvmEcdsa => SignerCapability::EvmEcdsa,
        }
    }
}

impl fmt::Display for SignerKeySlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

data! {
    /// Capability granted by unlocking one slot. A capability is bound to one
    /// key slot, one signature scheme and the chains that slot may sign for.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SignerCapability {
        SolanaEd25519,
        EvmEcdsa,
    }
}

impl SignerCapability {
    pub const fn as_str(self) -> &'static str {
        match self {
            SignerCapability::SolanaEd25519 => "solana_ed25519",
            SignerCapability::EvmEcdsa => "evm_ecdsa",
        }
    }

    pub const fn slot(self) -> SignerKeySlot {
        match self {
            SignerCapability::SolanaEd25519 => SignerKeySlot::SolanaEd25519,
            SignerCapability::EvmEcdsa => SignerKeySlot::EvmEcdsa,
        }
    }

    pub const fn scheme(self) -> SignatureScheme {
        self.slot().scheme()
    }

    pub const fn chains(self) -> &'static [SignerChain] {
        match self {
            SignerCapability::SolanaEd25519 => &[SignerChain::SolanaMainnetBeta],
            SignerCapability::EvmEcdsa => &[SignerChain::EthereumMainnet, SignerChain::ArbitrumOne],
        }
    }

    pub fn supports_chain(self, chain: SignerChain) -> bool {
        self.chains().contains(&chain)
    }
}

impl fmt::Display for SignerCapability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

fn decode_prefixed_lower_hex(input: &str, prefix: &str, bytes_len: usize) -> Option<Vec<u8>> {
    let body = input.strip_prefix(prefix)?;
    if body.len() != bytes_len * 2 {
        return None;
    }
    if !body
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let mut out = Vec::with_capacity(bytes_len);
    let mut idx = 0;
    while idx < body.len() {
        let hi = (body.as_bytes()[idx] as char).to_digit(16)? as u8;
        let lo = (body.as_bytes()[idx + 1] as char).to_digit(16)? as u8;
        out.push((hi << 4) | lo);
        idx += 2;
    }
    Some(out)
}

fn encode_lower_hex(prefix: &str, bytes: &[u8]) -> String {
    let mut out = String::with_capacity(prefix.len() + bytes.len() * 2);
    out.push_str(prefix);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

data! {
    /// EVM address (20 bytes, canonical `0x`-prefixed lowercase hex). The zero
    /// address is rejected. Address-to-public-key correspondence is verified
    /// by the signer implementation, not by this pure data shape.
    #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct EvmAddress {
        bytes: [u8; 20],
        canonical: String,
    }
}

impl EvmAddress {
    pub fn parse(input: &str) -> Result<Self, SignerProtocolError> {
        let bytes = decode_prefixed_lower_hex(input, "0x", 20)
            .ok_or(SignerProtocolError::InvalidRequest)?;
        let bytes: [u8; 20] = bytes
            .try_into()
            .map_err(|_| SignerProtocolError::InvalidRequest)?;
        Self::from_bytes(bytes)
    }

    pub fn from_bytes(bytes: [u8; 20]) -> Result<Self, SignerProtocolError> {
        if bytes.iter().all(|b| *b == 0) {
            return Err(SignerProtocolError::InvalidRequest);
        }
        let canonical = encode_lower_hex("0x", &bytes);
        Ok(Self { bytes, canonical })
    }

    pub fn bytes(&self) -> [u8; 20] {
        self.bytes
    }

    pub fn as_str(&self) -> &str {
        &self.canonical
    }

    pub fn to_hex(&self) -> String {
        self.canonical.clone()
    }
}

impl fmt::Debug for EvmAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("EvmAddress").field(&self.canonical).finish()
    }
}

impl fmt::Display for EvmAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.canonical)
    }
}

impl FromStr for EvmAddress {
    type Err = SignerProtocolError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for EvmAddress {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.canonical)
    }
}

impl<'de> Deserialize<'de> for EvmAddress {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// Uncompressed secp256k1 public key coordinates (`x||y`, 64 bytes,
    /// canonical `0x`-prefixed lowercase hex). This is deliberately distinct
    /// from the 32-byte Ed25519 [`SignerPublicKey`].
    #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct EvmPublicKey {
        bytes: [u8; 64],
        canonical: String,
    }
}

impl EvmPublicKey {
    pub fn parse(input: &str) -> Result<Self, SignerProtocolError> {
        let bytes = decode_prefixed_lower_hex(input, "0x", 64)
            .ok_or(SignerProtocolError::InvalidRequest)?;
        let bytes: [u8; 64] = bytes
            .try_into()
            .map_err(|_| SignerProtocolError::InvalidRequest)?;
        Self::from_bytes(bytes)
    }

    pub fn from_bytes(bytes: [u8; 64]) -> Result<Self, SignerProtocolError> {
        if bytes.iter().all(|b| *b == 0) {
            return Err(SignerProtocolError::InvalidRequest);
        }
        let canonical = encode_lower_hex("0x", &bytes);
        Ok(Self { bytes, canonical })
    }

    pub fn bytes(&self) -> [u8; 64] {
        self.bytes
    }

    pub fn as_str(&self) -> &str {
        &self.canonical
    }

    pub fn to_hex(&self) -> String {
        self.canonical.clone()
    }
}

impl fmt::Debug for EvmPublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("EvmPublicKey")
            .field(&self.canonical)
            .finish()
    }
}

impl fmt::Display for EvmPublicKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.canonical)
    }
}

impl FromStr for EvmPublicKey {
    type Err = SignerProtocolError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for EvmPublicKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.canonical)
    }
}

impl<'de> Deserialize<'de> for EvmPublicKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// EVM ECDSA signature encoded as 65 bytes `r||s||v`, canonical
    /// `0x`-prefixed lowercase hex. This is deliberately distinct from the
    /// 64-byte Ed25519 [`SignatureBytes`]. Only Ethereum `v` values 27/28 and
    /// non-zero `r`/`s` are accepted as shape-valid.
    #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct EvmSignature {
        bytes: [u8; 65],
        canonical: String,
    }
}

impl EvmSignature {
    pub fn new(r: [u8; 32], s: [u8; 32], v: u8) -> Result<Self, SignerProtocolError> {
        if r.iter().all(|b| *b == 0) || s.iter().all(|b| *b == 0) {
            return Err(SignerProtocolError::InvalidRequest);
        }
        if !matches!(v, 27 | 28) {
            return Err(SignerProtocolError::InvalidRequest);
        }
        let mut bytes = [0u8; 65];
        bytes[..32].copy_from_slice(&r);
        bytes[32..64].copy_from_slice(&s);
        bytes[64] = v;
        Self::from_bytes(bytes)
    }

    pub fn from_bytes(bytes: [u8; 65]) -> Result<Self, SignerProtocolError> {
        if bytes[..32].iter().all(|b| *b == 0) || bytes[32..64].iter().all(|b| *b == 0) {
            return Err(SignerProtocolError::InvalidRequest);
        }
        if !matches!(bytes[64], 27 | 28) {
            return Err(SignerProtocolError::InvalidRequest);
        }
        let canonical = encode_lower_hex("0x", &bytes);
        Ok(Self { bytes, canonical })
    }

    pub fn parse_hex(input: &str) -> Result<Self, SignerProtocolError> {
        let bytes = decode_prefixed_lower_hex(input, "0x", 65)
            .ok_or(SignerProtocolError::InvalidRequest)?;
        let bytes: [u8; 65] = bytes
            .try_into()
            .map_err(|_| SignerProtocolError::InvalidRequest)?;
        Self::from_bytes(bytes)
    }

    pub fn r(&self) -> [u8; 32] {
        let mut r = [0u8; 32];
        r.copy_from_slice(&self.bytes[..32]);
        r
    }

    pub fn s(&self) -> [u8; 32] {
        let mut s = [0u8; 32];
        s.copy_from_slice(&self.bytes[32..64]);
        s
    }

    pub fn v(&self) -> u8 {
        self.bytes[64]
    }

    pub fn bytes(&self) -> [u8; 65] {
        self.bytes
    }

    pub fn as_str(&self) -> &str {
        &self.canonical
    }

    pub fn to_hex(&self) -> String {
        self.canonical.clone()
    }
}

impl fmt::Debug for EvmSignature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("EvmSignature")
            .field(&self.canonical)
            .finish()
    }
}

impl fmt::Display for EvmSignature {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.canonical)
    }
}

impl FromStr for EvmSignature {
    type Err = SignerProtocolError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_hex(s)
    }
}

impl Serialize for EvmSignature {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.canonical)
    }
}

impl<'de> Deserialize<'de> for EvmSignature {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse_hex(&raw).map_err(D::Error::custom)
    }
}

data! {
    /// Signer provider field reserved by the protocol. P0 implements only
    /// OpenSSL; the hardware variant is reserved and must fail closed.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub enum SignerProvider {
        #[serde(rename = "openssl")]
        OpenSsl,
        #[serde(rename = "hardware")]
        Hardware,
    }
}

impl SignerProvider {
    pub const fn as_str(self) -> &'static str {
        match self {
            SignerProvider::OpenSsl => "openssl",
            SignerProvider::Hardware => "hardware",
        }
    }
}

data! {
    /// Cached unlock state reported by `GetIdentity`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SignerState {
        Locked,
        Unlocked,
    }
}

data! {
    /// Public signer identity returned by v1 `GetIdentity`. Never carries key
    /// bytes, key paths or passphrases. The v1 contract is Ed25519/Solana-only.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    pub struct SignerIdentity {
        protocol_version: u16,
        scheme: SignatureScheme,
        signer_public_key: SignerPublicKey,
        network_supported: Vec<Network>,
        provider: SignerProvider,
        state: SignerState,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerIdentityWire {
    protocol_version: u16,
    scheme: SignatureScheme,
    signer_public_key: SignerPublicKey,
    network_supported: Vec<Network>,
    provider: SignerProvider,
    state: SignerState,
}

impl<'de> Deserialize<'de> for SignerIdentity {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SignerIdentityWire::deserialize(deserializer)?;
        Self::new(
            wire.protocol_version,
            wire.scheme,
            wire.signer_public_key,
            wire.network_supported,
            wire.provider,
            wire.state,
        )
        .map_err(D::Error::custom)
    }
}

impl SignerIdentity {
    pub fn new(
        protocol_version: u16,
        scheme: SignatureScheme,
        signer_public_key: SignerPublicKey,
        network_supported: Vec<Network>,
        provider: SignerProvider,
        state: SignerState,
    ) -> Result<Self, SafeError> {
        if protocol_version == 0 || network_supported.is_empty() {
            return Err(invalid("signer identity is incomplete"));
        }
        if scheme != SignatureScheme::Ed25519 {
            return Err(invalid("v1 signer identity only supports ed25519"));
        }
        Ok(Self {
            protocol_version,
            scheme,
            signer_public_key,
            network_supported,
            provider,
            state,
        })
    }

    pub fn protocol_version(&self) -> u16 {
        self.protocol_version
    }

    pub fn scheme(&self) -> SignatureScheme {
        self.scheme
    }

    pub fn signer_public_key(&self) -> &SignerPublicKey {
        &self.signer_public_key
    }

    pub fn network_supported(&self) -> &[Network] {
        &self.network_supported
    }

    pub fn provider(&self) -> SignerProvider {
        self.provider
    }

    pub fn state(&self) -> SignerState {
        self.state
    }

    /// Negotiate a v2 requirement against a v1-shaped identity. A v1-only
    /// identity reports its protocol version first, so a v2 client receives an
    /// explicit unsupported-protocol-version error instead of silently
    /// downgrading or falling back to another slot or scheme. A v1 identity
    /// can never offer the EVM capability.
    pub fn negotiate_v2(
        &self,
        required_capability: SignerCapability,
    ) -> Result<(), SignerProtocolError> {
        if self.protocol_version < SIGNER_PROTOCOL_VERSION_V2 {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if required_capability != SignerCapability::SolanaEd25519
            || self.scheme != SignatureScheme::Ed25519
            || !self.network_supported.contains(&Network::MainnetBeta)
        {
            return Err(SignerProtocolError::UnsupportedCapability);
        }
        Ok(())
    }
}

data! {
    /// Public identity of one signer key slot. The variant itself fixes the
    /// slot and scheme; EVM identities use dedicated ECDSA key/address shapes.
    #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case", deny_unknown_fields)]
    pub enum SignerSlotPublicIdentity {
        SolanaEd25519 { public_key: SignerPublicKey },
        EvmEcdsa {
            public_key: EvmPublicKey,
            address: EvmAddress,
        },
    }
}

impl SignerSlotPublicIdentity {
    pub fn solana_ed25519(public_key: SignerPublicKey) -> Self {
        SignerSlotPublicIdentity::SolanaEd25519 { public_key }
    }

    pub fn evm_ecdsa(public_key: EvmPublicKey, address: EvmAddress) -> Self {
        SignerSlotPublicIdentity::EvmEcdsa {
            public_key,
            address,
        }
    }

    pub const fn slot(&self) -> SignerKeySlot {
        match self {
            SignerSlotPublicIdentity::SolanaEd25519 { .. } => SignerKeySlot::SolanaEd25519,
            SignerSlotPublicIdentity::EvmEcdsa { .. } => SignerKeySlot::EvmEcdsa,
        }
    }

    pub const fn scheme(&self) -> SignatureScheme {
        self.slot().scheme()
    }

    pub fn solana_public_key(&self) -> Option<&SignerPublicKey> {
        match self {
            SignerSlotPublicIdentity::SolanaEd25519 { public_key } => Some(public_key),
            SignerSlotPublicIdentity::EvmEcdsa { .. } => None,
        }
    }

    pub fn evm_public_key(&self) -> Option<&EvmPublicKey> {
        match self {
            SignerSlotPublicIdentity::EvmEcdsa { public_key, .. } => Some(public_key),
            SignerSlotPublicIdentity::SolanaEd25519 { .. } => None,
        }
    }

    pub fn evm_address(&self) -> Option<&EvmAddress> {
        match self {
            SignerSlotPublicIdentity::EvmEcdsa { address, .. } => Some(address),
            SignerSlotPublicIdentity::SolanaEd25519 { .. } => None,
        }
    }
}

data! {
    /// Per-slot v2 public identity, supported chains and unlock state. Private
    /// keys, key paths and passphrases have no field here.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SignerSlotIdentity {
        slot: SignerKeySlot,
        scheme: SignatureScheme,
        capability: SignerCapability,
        chains: Vec<SignerChain>,
        public_identity: SignerSlotPublicIdentity,
        unlock_state: SignerState,
    }
}

impl SignerSlotIdentity {
    pub fn new(
        slot: SignerKeySlot,
        scheme: SignatureScheme,
        capability: SignerCapability,
        chains: Vec<SignerChain>,
        public_identity: SignerSlotPublicIdentity,
        unlock_state: SignerState,
    ) -> Result<Self, SignerProtocolError> {
        if slot.scheme() != scheme || public_identity.scheme() != scheme {
            return Err(SignerProtocolError::SchemeMismatch);
        }
        if capability.slot() != slot || capability.scheme() != scheme {
            return Err(SignerProtocolError::UnsupportedCapability);
        }
        if public_identity.slot() != slot {
            return Err(SignerProtocolError::ExpectedIdentityMismatch);
        }
        if chains.is_empty() || chains.len() > capability.chains().len() {
            return Err(SignerProtocolError::ChainMismatch);
        }
        let mut seen = Vec::with_capacity(chains.len());
        for chain in &chains {
            if chain.key_slot() != slot
                || chain.scheme() != scheme
                || !capability.supports_chain(*chain)
                || seen.contains(chain)
            {
                return Err(SignerProtocolError::ChainMismatch);
            }
            seen.push(*chain);
        }
        Ok(Self {
            slot,
            scheme,
            capability,
            chains,
            public_identity,
            unlock_state,
        })
    }

    pub fn solana_ed25519(public_key: SignerPublicKey, unlock_state: SignerState) -> Self {
        Self {
            slot: SignerKeySlot::SolanaEd25519,
            scheme: SignatureScheme::Ed25519,
            capability: SignerCapability::SolanaEd25519,
            chains: vec![SignerChain::SolanaMainnetBeta],
            public_identity: SignerSlotPublicIdentity::solana_ed25519(public_key),
            unlock_state,
        }
    }

    pub fn evm_ecdsa(
        public_key: EvmPublicKey,
        address: EvmAddress,
        unlock_state: SignerState,
    ) -> Self {
        Self {
            slot: SignerKeySlot::EvmEcdsa,
            scheme: SignatureScheme::EvmEcdsa,
            capability: SignerCapability::EvmEcdsa,
            chains: vec![SignerChain::EthereumMainnet, SignerChain::ArbitrumOne],
            public_identity: SignerSlotPublicIdentity::evm_ecdsa(public_key, address),
            unlock_state,
        }
    }

    pub fn slot(&self) -> SignerKeySlot {
        self.slot
    }

    pub fn scheme(&self) -> SignatureScheme {
        self.scheme
    }

    pub fn capability(&self) -> SignerCapability {
        self.capability
    }

    pub fn chains(&self) -> &[SignerChain] {
        &self.chains
    }

    pub fn public_identity(&self) -> &SignerSlotPublicIdentity {
        &self.public_identity
    }

    pub fn unlock_state(&self) -> SignerState {
        self.unlock_state
    }
}

impl Serialize for SignerSlotIdentity {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("SignerSlotIdentity", 6)?;
        state.serialize_field("slot", &self.slot)?;
        state.serialize_field("scheme", &self.scheme)?;
        state.serialize_field("capability", &self.capability)?;
        state.serialize_field("chains", &self.chains)?;
        state.serialize_field("public_identity", &self.public_identity)?;
        state.serialize_field("unlock_state", &self.unlock_state)?;
        state.end()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerSlotIdentityWire {
    slot: SignerKeySlot,
    scheme: SignatureScheme,
    capability: SignerCapability,
    chains: Vec<SignerChain>,
    public_identity: SignerSlotPublicIdentity,
    unlock_state: SignerState,
}

impl<'de> Deserialize<'de> for SignerSlotIdentity {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SignerSlotIdentityWire::deserialize(deserializer)?;
        Self::new(
            wire.slot,
            wire.scheme,
            wire.capability,
            wire.chains,
            wire.public_identity,
            wire.unlock_state,
        )
        .map_err(D::Error::custom)
    }
}

data! {
    /// Complete v2 signer identity: provider plus one per-slot public identity
    /// and unlock state. Never carries private keys, key paths or passphrases.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SignerIdentityV2 {
        protocol_version: u16,
        provider: SignerProvider,
        slots: Vec<SignerSlotIdentity>,
    }
}

impl SignerIdentityV2 {
    pub fn new(
        protocol_version: u16,
        provider: SignerProvider,
        slots: Vec<SignerSlotIdentity>,
    ) -> Result<Self, SignerProtocolError> {
        if protocol_version != SIGNER_PROTOCOL_VERSION_V2 {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if slots.is_empty() {
            return Err(SignerProtocolError::InvalidRequest);
        }
        for (idx, slot) in slots.iter().enumerate() {
            if slots[..idx].iter().any(|other| other.slot() == slot.slot()) {
                return Err(SignerProtocolError::SlotMismatch);
            }
        }
        Ok(Self {
            protocol_version,
            provider,
            slots,
        })
    }

    /// Old single-key startup equals one Solana Ed25519 slot.
    pub fn single_solana_slot(
        public_key: SignerPublicKey,
        provider: SignerProvider,
        unlock_state: SignerState,
    ) -> Self {
        Self {
            protocol_version: SIGNER_PROTOCOL_VERSION_V2,
            provider,
            slots: vec![SignerSlotIdentity::solana_ed25519(public_key, unlock_state)],
        }
    }

    /// Single EVM ECDSA slot covering Ethereum Mainnet and Arbitrum One.
    pub fn single_evm_slot(
        public_key: EvmPublicKey,
        address: EvmAddress,
        provider: SignerProvider,
        unlock_state: SignerState,
    ) -> Self {
        Self {
            protocol_version: SIGNER_PROTOCOL_VERSION_V2,
            provider,
            slots: vec![SignerSlotIdentity::evm_ecdsa(
                public_key,
                address,
                unlock_state,
            )],
        }
    }

    /// Map a v1 single-key identity onto the v2 representation: exactly one
    /// Solana Ed25519 slot with the same public key and unlock state.
    pub fn from_v1_single_key(identity: &SignerIdentity) -> Result<Self, SignerProtocolError> {
        if identity.protocol_version() == 0 {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if identity.scheme() != SignatureScheme::Ed25519 {
            return Err(SignerProtocolError::UnsupportedCapability);
        }
        if !identity.network_supported().contains(&Network::MainnetBeta) {
            return Err(SignerProtocolError::ChainMismatch);
        }
        Ok(Self::single_solana_slot(
            identity.signer_public_key().clone(),
            identity.provider(),
            identity.state(),
        ))
    }

    pub fn protocol_version(&self) -> u16 {
        self.protocol_version
    }

    pub fn provider(&self) -> SignerProvider {
        self.provider
    }

    pub fn slots(&self) -> &[SignerSlotIdentity] {
        &self.slots
    }

    pub fn slot(&self, slot: SignerKeySlot) -> Option<&SignerSlotIdentity> {
        self.slots.iter().find(|entry| entry.slot() == slot)
    }

    /// Map a v1 request onto a v2 Solana-only request. Acceptance is possible
    /// only when this identity has a Solana Ed25519 slot and the v1 request is
    /// mainnet-beta; an EVM-only identity rejects the v1 request explicitly.
    pub fn bind_v1_request(
        &self,
        request: &SignMessageRequest,
    ) -> Result<SignMessageRequestV2, SignerProtocolError> {
        let chain = SignerChain::from_network(request.network())
            .ok_or(SignerProtocolError::ChainMismatch)?;
        if chain != SignerChain::SolanaMainnetBeta {
            return Err(SignerProtocolError::ChainMismatch);
        }
        let slot = self
            .slot(SignerKeySlot::SolanaEd25519)
            .ok_or(SignerProtocolError::UnsupportedCapability)?;
        if slot.scheme() != SignatureScheme::Ed25519
            || slot.capability() != SignerCapability::SolanaEd25519
            || !slot.chains().contains(&SignerChain::SolanaMainnetBeta)
        {
            return Err(SignerProtocolError::UnsupportedCapability);
        }
        SignMessageRequestV2::new(
            SIGNER_PROTOCOL_VERSION_V2,
            request.request_id().clone(),
            request.message_bytes().to_vec(),
            request.message_digest(),
            SignerChain::SolanaMainnetBeta,
            SignerKeySlot::SolanaEd25519,
            SignatureScheme::Ed25519,
            SignerCapability::SolanaEd25519,
            slot.public_identity().clone(),
            request.context().to_string(),
        )
    }

    /// Validate the full binding of a v2 request against this identity and the
    /// selected slot's unlock state. Unlocking one slot never authorizes the
    /// other slot: the requested slot must itself be `Unlocked`.
    pub fn validate_request(
        &self,
        request: &SignMessageRequestV2,
    ) -> Result<(), SignerProtocolError> {
        request.validate_binding(self)?;
        let slot = self
            .slot(request.slot())
            .ok_or(SignerProtocolError::UnsupportedCapability)?;
        if slot.unlock_state() != SignerState::Unlocked {
            return Err(SignerProtocolError::SignerLocked);
        }
        Ok(())
    }
}

impl Serialize for SignerIdentityV2 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("SignerIdentityV2", 3)?;
        state.serialize_field("protocol_version", &self.protocol_version)?;
        state.serialize_field("provider", &self.provider)?;
        state.serialize_field("slots", &self.slots)?;
        state.end()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerIdentityV2Wire {
    protocol_version: u16,
    provider: SignerProvider,
    slots: Vec<SignerSlotIdentity>,
}

impl<'de> Deserialize<'de> for SignerIdentityV2 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SignerIdentityV2Wire::deserialize(deserializer)?;
        Self::new(wire.protocol_version, wire.provider, wire.slots).map_err(D::Error::custom)
    }
}

data! {
    /// `SignMessage` request containing only the complete unsigned message
    /// bytes, their digest, network and public context. No transaction parser,
    /// file path or secret field exists here.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct SignMessageRequest {
        request_id: RequestId,
        message_bytes: Vec<u8>,
        message_digest: MessageDigest,
        network: Network,
        context: String,
    }
}

impl SignMessageRequest {
    pub fn new(
        request_id: RequestId,
        message_bytes: Vec<u8>,
        message_digest: MessageDigest,
        network: Network,
        context: impl Into<String>,
    ) -> Result<Self, SafeError> {
        let context = context.into();
        if request_id.0.is_empty()
            || message_bytes.is_empty()
            || message_bytes.len() > MAX_TRANSACTION_BYTES
            || context.is_empty()
            || context.len() > 256
        {
            return Err(invalid("sign message request is incomplete"));
        }
        if network != Network::MainnetBeta {
            return Err(SafeError::new(
                SafeErrorCode::UnsupportedSource,
                "only mainnet-beta is supported",
            ));
        }
        Ok(Self {
            request_id,
            message_bytes,
            message_digest,
            network,
            context,
        })
    }

    pub fn request_id(&self) -> &RequestId {
        &self.request_id
    }

    pub fn message_bytes(&self) -> &[u8] {
        &self.message_bytes
    }

    pub fn message_digest(&self) -> MessageDigest {
        self.message_digest
    }

    pub fn network(&self) -> Network {
        self.network
    }

    pub fn context(&self) -> &str {
        &self.context
    }
}

data! {
    /// Successful `SignMessage` reply: a 64-byte Ed25519 signature and the
    /// signer public key that produced it for local verification.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    pub struct SignedMessage {
        request_id: RequestId,
        signature: SignatureBytes,
        signer_public_key: SignerPublicKey,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignedMessageWire {
    request_id: RequestId,
    signature: SignatureBytes,
    signer_public_key: SignerPublicKey,
}

impl<'de> Deserialize<'de> for SignedMessage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SignedMessageWire::deserialize(deserializer)?;
        Self::new(wire.request_id, wire.signature, wire.signer_public_key).map_err(D::Error::custom)
    }
}

impl SignedMessage {
    pub fn new(
        request_id: RequestId,
        signature: SignatureBytes,
        signer_public_key: SignerPublicKey,
    ) -> Result<Self, SafeError> {
        if request_id.0.is_empty() {
            return Err(invalid("signed message request id is required"));
        }
        Ok(Self {
            request_id,
            signature,
            signer_public_key,
        })
    }

    pub fn request_id(&self) -> &RequestId {
        &self.request_id
    }

    pub fn signature(&self) -> SignatureBytes {
        self.signature
    }

    pub fn signer_public_key(&self) -> &SignerPublicKey {
        &self.signer_public_key
    }
}

data! {
    /// Sign-socket request enum. Only identity discovery and exact-message
    /// signing exist; there is no arbitrary-file or key-export request.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SignerRequest {
        GetIdentity,
        SignMessage(SignMessageRequest),
    }
}

data! {
    /// Sign-socket response enum with fixed error codes.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SignerResponse {
        Identity(SignerIdentity),
        Signed(SignedMessage),
        Error(WriteErrorCode),
    }
}

data! {
    /// v2 per-slot identity request. The slot and capability are explicit;
    /// a missing slot is never guessed.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SignerGetIdentityRequestV2 {
        protocol_version: u16,
        slot: SignerKeySlot,
        capability: SignerCapability,
    }
}

impl SignerGetIdentityRequestV2 {
    pub fn new(
        protocol_version: u16,
        slot: SignerKeySlot,
        capability: SignerCapability,
    ) -> Result<Self, SignerProtocolError> {
        if protocol_version != SIGNER_PROTOCOL_VERSION_V2 {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if capability.slot() != slot {
            return Err(SignerProtocolError::UnsupportedCapability);
        }
        Ok(Self {
            protocol_version,
            slot,
            capability,
        })
    }

    pub fn protocol_version(&self) -> u16 {
        self.protocol_version
    }

    pub fn slot(&self) -> SignerKeySlot {
        self.slot
    }

    pub fn capability(&self) -> SignerCapability {
        self.capability
    }
}

impl Serialize for SignerGetIdentityRequestV2 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("SignerGetIdentityRequestV2", 3)?;
        state.serialize_field("protocol_version", &self.protocol_version)?;
        state.serialize_field("slot", &self.slot)?;
        state.serialize_field("capability", &self.capability)?;
        state.end()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerGetIdentityRequestV2Wire {
    protocol_version: u16,
    slot: SignerKeySlot,
    capability: SignerCapability,
}

impl<'de> Deserialize<'de> for SignerGetIdentityRequestV2 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SignerGetIdentityRequestV2Wire::deserialize(deserializer)?;
        Self::new(wire.protocol_version, wire.slot, wire.capability).map_err(D::Error::custom)
    }
}

data! {
    /// v2 `SignMessage` request bound to one scheme, chain, key slot, expected
    /// public identity, digest and capability. No private key, key path or
    /// passphrase field exists here.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SignMessageRequestV2 {
        protocol_version: u16,
        request_id: RequestId,
        message_bytes: Vec<u8>,
        message_digest: MessageDigest,
        chain: SignerChain,
        slot: SignerKeySlot,
        scheme: SignatureScheme,
        capability: SignerCapability,
        expected_public_identity: SignerSlotPublicIdentity,
        context: String,
    }
}

impl SignMessageRequestV2 {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        protocol_version: u16,
        request_id: RequestId,
        message_bytes: Vec<u8>,
        message_digest: MessageDigest,
        chain: SignerChain,
        slot: SignerKeySlot,
        scheme: SignatureScheme,
        capability: SignerCapability,
        expected_public_identity: SignerSlotPublicIdentity,
        context: impl Into<String>,
    ) -> Result<Self, SignerProtocolError> {
        let context = context.into();
        if protocol_version != SIGNER_PROTOCOL_VERSION_V2 {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if request_id.0.is_empty()
            || message_bytes.is_empty()
            || message_bytes.len() > MAX_SIGNER_V2_MESSAGE_BYTES
            || context.is_empty()
            || context.len() > 256
        {
            return Err(SignerProtocolError::InvalidRequest);
        }
        if slot.scheme() != scheme || expected_public_identity.scheme() != scheme {
            return Err(SignerProtocolError::SchemeMismatch);
        }
        if capability.slot() != slot || capability.scheme() != scheme {
            return Err(SignerProtocolError::UnsupportedCapability);
        }
        if chain.key_slot() != slot || chain.scheme() != scheme || !capability.supports_chain(chain)
        {
            return Err(SignerProtocolError::ChainMismatch);
        }
        if expected_public_identity.slot() != slot {
            return Err(SignerProtocolError::ExpectedIdentityMismatch);
        }
        Ok(Self {
            protocol_version,
            request_id,
            message_bytes,
            message_digest,
            chain,
            slot,
            scheme,
            capability,
            expected_public_identity,
            context,
        })
    }

    pub fn protocol_version(&self) -> u16 {
        self.protocol_version
    }

    pub fn request_id(&self) -> &RequestId {
        &self.request_id
    }

    pub fn message_bytes(&self) -> &[u8] {
        &self.message_bytes
    }

    pub fn message_digest(&self) -> MessageDigest {
        self.message_digest
    }

    pub fn chain(&self) -> SignerChain {
        self.chain
    }

    pub fn slot(&self) -> SignerKeySlot {
        self.slot
    }

    pub fn scheme(&self) -> SignatureScheme {
        self.scheme
    }

    pub fn capability(&self) -> SignerCapability {
        self.capability
    }

    pub fn expected_public_identity(&self) -> &SignerSlotPublicIdentity {
        &self.expected_public_identity
    }

    pub fn context(&self) -> &str {
        &self.context
    }

    /// Validate that this request's scheme, chain, slot, capability and
    /// expected public identity are offered by the given v2 identity.
    pub fn validate_binding(&self, identity: &SignerIdentityV2) -> Result<(), SignerProtocolError> {
        if identity.protocol_version() != self.protocol_version {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        let slot = identity
            .slot(self.slot)
            .ok_or(SignerProtocolError::UnsupportedCapability)?;
        if slot.scheme() != self.scheme {
            return Err(SignerProtocolError::SchemeMismatch);
        }
        if slot.capability() != self.capability || !slot.capability().supports_chain(self.chain) {
            return Err(SignerProtocolError::UnsupportedCapability);
        }
        if !slot.chains().contains(&self.chain) {
            return Err(SignerProtocolError::ChainMismatch);
        }
        if slot.public_identity() != &self.expected_public_identity {
            return Err(SignerProtocolError::ExpectedIdentityMismatch);
        }
        Ok(())
    }
}

impl Serialize for SignMessageRequestV2 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("SignMessageRequestV2", 10)?;
        state.serialize_field("protocol_version", &self.protocol_version)?;
        state.serialize_field("request_id", &self.request_id)?;
        state.serialize_field("message_bytes", &self.message_bytes)?;
        state.serialize_field("message_digest", &self.message_digest)?;
        state.serialize_field("chain", &self.chain)?;
        state.serialize_field("slot", &self.slot)?;
        state.serialize_field("scheme", &self.scheme)?;
        state.serialize_field("capability", &self.capability)?;
        state.serialize_field("expected_public_identity", &self.expected_public_identity)?;
        state.serialize_field("context", &self.context)?;
        state.end()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignMessageRequestV2Wire {
    protocol_version: u16,
    request_id: RequestId,
    message_bytes: Vec<u8>,
    message_digest: MessageDigest,
    chain: SignerChain,
    slot: SignerKeySlot,
    scheme: SignatureScheme,
    capability: SignerCapability,
    expected_public_identity: SignerSlotPublicIdentity,
    context: String,
}

impl<'de> Deserialize<'de> for SignMessageRequestV2 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SignMessageRequestV2Wire::deserialize(deserializer)?;
        Self::new(
            wire.protocol_version,
            wire.request_id,
            wire.message_bytes,
            wire.message_digest,
            wire.chain,
            wire.slot,
            wire.scheme,
            wire.capability,
            wire.expected_public_identity,
            wire.context,
        )
        .map_err(D::Error::custom)
    }
}

data! {
    /// Scheme-tagged signer signature. Ed25519 reuses the frozen 64-byte
    /// `SignatureBytes`; EVM ECDSA uses the dedicated 65-byte `EvmSignature`.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SignerSignature {
        Ed25519(SignatureBytes),
        EvmEcdsa(EvmSignature),
    }
}

impl SignerSignature {
    pub const fn scheme(&self) -> SignatureScheme {
        match self {
            SignerSignature::Ed25519(_) => SignatureScheme::Ed25519,
            SignerSignature::EvmEcdsa(_) => SignatureScheme::EvmEcdsa,
        }
    }
}

data! {
    /// Successful v2 `SignMessage` reply bound to request id, digest, scheme,
    /// chain, slot, capability and the signer's public identity. No secret
    /// field exists here.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SignedMessageV2 {
        protocol_version: u16,
        request_id: RequestId,
        message_digest: MessageDigest,
        scheme: SignatureScheme,
        chain: SignerChain,
        slot: SignerKeySlot,
        capability: SignerCapability,
        signer_public_identity: SignerSlotPublicIdentity,
        signature: SignerSignature,
    }
}

impl SignedMessageV2 {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        protocol_version: u16,
        request_id: RequestId,
        message_digest: MessageDigest,
        scheme: SignatureScheme,
        chain: SignerChain,
        slot: SignerKeySlot,
        capability: SignerCapability,
        signer_public_identity: SignerSlotPublicIdentity,
        signature: SignerSignature,
    ) -> Result<Self, SignerProtocolError> {
        if protocol_version != SIGNER_PROTOCOL_VERSION_V2 {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if request_id.0.is_empty() {
            return Err(SignerProtocolError::InvalidRequest);
        }
        if slot.scheme() != scheme
            || signer_public_identity.scheme() != scheme
            || signature.scheme() != scheme
        {
            return Err(SignerProtocolError::SchemeMismatch);
        }
        if capability.slot() != slot || capability.scheme() != scheme {
            return Err(SignerProtocolError::UnsupportedCapability);
        }
        if chain.key_slot() != slot || chain.scheme() != scheme || !capability.supports_chain(chain)
        {
            return Err(SignerProtocolError::ChainMismatch);
        }
        if signer_public_identity.slot() != slot {
            return Err(SignerProtocolError::ExpectedIdentityMismatch);
        }
        Ok(Self {
            protocol_version,
            request_id,
            message_digest,
            scheme,
            chain,
            slot,
            capability,
            signer_public_identity,
            signature,
        })
    }

    pub fn protocol_version(&self) -> u16 {
        self.protocol_version
    }

    pub fn request_id(&self) -> &RequestId {
        &self.request_id
    }

    pub fn message_digest(&self) -> MessageDigest {
        self.message_digest
    }

    pub fn scheme(&self) -> SignatureScheme {
        self.scheme
    }

    pub fn chain(&self) -> SignerChain {
        self.chain
    }

    pub fn slot(&self) -> SignerKeySlot {
        self.slot
    }

    pub fn capability(&self) -> SignerCapability {
        self.capability
    }

    pub fn signer_public_identity(&self) -> &SignerSlotPublicIdentity {
        &self.signer_public_identity
    }

    pub fn signature(&self) -> &SignerSignature {
        &self.signature
    }

    /// Bind a v2 signed reply back to the originating request. The returned
    /// signer identity must equal the request's expected public identity, and
    /// request id, digest, scheme, chain, slot and capability must all match.
    pub fn validate_against_request(
        &self,
        request: &SignMessageRequestV2,
    ) -> Result<(), SignerProtocolError> {
        if self.protocol_version != request.protocol_version {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if self.request_id != request.request_id || self.message_digest != request.message_digest {
            return Err(SignerProtocolError::InvalidRequest);
        }
        if self.scheme != request.scheme || self.signature.scheme() != request.scheme {
            return Err(SignerProtocolError::SchemeMismatch);
        }
        if self.slot != request.slot {
            return Err(SignerProtocolError::SlotMismatch);
        }
        if self.chain != request.chain {
            return Err(SignerProtocolError::ChainMismatch);
        }
        if self.capability != request.capability {
            return Err(SignerProtocolError::UnsupportedCapability);
        }
        if self.signer_public_identity != request.expected_public_identity {
            return Err(SignerProtocolError::ExpectedIdentityMismatch);
        }
        Ok(())
    }
}

impl Serialize for SignedMessageV2 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("SignedMessageV2", 9)?;
        state.serialize_field("protocol_version", &self.protocol_version)?;
        state.serialize_field("request_id", &self.request_id)?;
        state.serialize_field("message_digest", &self.message_digest)?;
        state.serialize_field("scheme", &self.scheme)?;
        state.serialize_field("chain", &self.chain)?;
        state.serialize_field("slot", &self.slot)?;
        state.serialize_field("capability", &self.capability)?;
        state.serialize_field("signer_public_identity", &self.signer_public_identity)?;
        state.serialize_field("signature", &self.signature)?;
        state.end()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignedMessageV2Wire {
    protocol_version: u16,
    request_id: RequestId,
    message_digest: MessageDigest,
    scheme: SignatureScheme,
    chain: SignerChain,
    slot: SignerKeySlot,
    capability: SignerCapability,
    signer_public_identity: SignerSlotPublicIdentity,
    signature: SignerSignature,
}

impl<'de> Deserialize<'de> for SignedMessageV2 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SignedMessageV2Wire::deserialize(deserializer)?;
        Self::new(
            wire.protocol_version,
            wire.request_id,
            wire.message_digest,
            wire.scheme,
            wire.chain,
            wire.slot,
            wire.capability,
            wire.signer_public_identity,
            wire.signature,
        )
        .map_err(D::Error::custom)
    }
}

data! {
    /// Capability class for one controlled one-time ephemeral event account.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SignerEventAccountCapability {
        SolanaBurnEventEd25519,
    }
}

impl SignerEventAccountCapability {
    pub const fn as_str(self) -> &'static str {
        match self {
            SignerEventAccountCapability::SolanaBurnEventEd25519 => "solana_burn_event_ed25519",
        }
    }
}

fn valid_event_account_handle_text(input: &str) -> bool {
    !input.is_empty()
        && input.len() <= 128
        && input
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        && !input.starts_with('.')
        && !input.ends_with('.')
}

data! {
    /// Opaque, public, one-time handle returned by the Signer Host for a
    /// controlled ephemeral event account. It is not a key and carries no
    /// key material or persistent slot identity.
    #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct SignerEventAccountHandle(String);
}

impl SignerEventAccountHandle {
    pub fn parse(input: &str) -> Result<Self, SignerProtocolError> {
        if !valid_event_account_handle_text(input) {
            return Err(SignerProtocolError::InvalidRequest);
        }
        Ok(Self(input.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SignerEventAccountHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for SignerEventAccountHandle {
    type Err = SignerProtocolError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for SignerEventAccountHandle {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for SignerEventAccountHandle {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(D::Error::custom)
    }
}

fn valid_event_account_public_key(public_key: &SignerPublicKey) -> bool {
    !public_key.bytes().iter().all(|byte| *byte == 0)
}

data! {
    /// v2 controlled allocation request for one ephemeral event account bound
    /// to a transfer id, the source burn step and the Solana mainnet chain.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SignerAllocateEventAccountRequest {
        protocol_version: u16,
        transfer_id: BridgeTransferId,
        step: BridgeWriteStep,
        chain: SignerChain,
        capability: SignerEventAccountCapability,
    }
}

impl SignerAllocateEventAccountRequest {
    pub fn new(
        protocol_version: u16,
        transfer_id: BridgeTransferId,
        step: BridgeWriteStep,
        chain: SignerChain,
        capability: SignerEventAccountCapability,
    ) -> Result<Self, SignerProtocolError> {
        if protocol_version != SIGNER_PROTOCOL_VERSION_V2 {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if step != BridgeWriteStep::Burn || chain != SignerChain::SolanaMainnetBeta {
            return Err(SignerProtocolError::ChainMismatch);
        }
        Ok(Self {
            protocol_version,
            transfer_id,
            step,
            chain,
            capability,
        })
    }

    pub fn protocol_version(&self) -> u16 {
        self.protocol_version
    }

    pub fn transfer_id(&self) -> &BridgeTransferId {
        &self.transfer_id
    }

    pub fn step(&self) -> BridgeWriteStep {
        self.step
    }

    pub fn chain(&self) -> SignerChain {
        self.chain
    }

    pub fn capability(&self) -> SignerEventAccountCapability {
        self.capability
    }
}

impl Serialize for SignerAllocateEventAccountRequest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("SignerAllocateEventAccountRequest", 5)?;
        state.serialize_field("protocol_version", &self.protocol_version)?;
        state.serialize_field("transfer_id", &self.transfer_id)?;
        state.serialize_field("step", &self.step)?;
        state.serialize_field("chain", &self.chain)?;
        state.serialize_field("capability", &self.capability)?;
        state.end()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerAllocateEventAccountRequestWire {
    protocol_version: u16,
    transfer_id: BridgeTransferId,
    step: BridgeWriteStep,
    chain: SignerChain,
    capability: SignerEventAccountCapability,
}

impl<'de> Deserialize<'de> for SignerAllocateEventAccountRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SignerAllocateEventAccountRequestWire::deserialize(deserializer)?;
        Self::new(
            wire.protocol_version,
            wire.transfer_id,
            wire.step,
            wire.chain,
            wire.capability,
        )
        .map_err(D::Error::custom)
    }
}

data! {
    /// Signer reply to one allocation: public key, opaque handle and capability
    /// expiry only. No key material or persistent slot exists in this shape.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SignerEventAccountAllocation {
        protocol_version: u16,
        handle: SignerEventAccountHandle,
        transfer_id: BridgeTransferId,
        step: BridgeWriteStep,
        chain: SignerChain,
        capability: SignerEventAccountCapability,
        event_public_key: SignerPublicKey,
        capability_expires_at_ms: u64,
    }
}

impl SignerEventAccountAllocation {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        protocol_version: u16,
        handle: SignerEventAccountHandle,
        transfer_id: BridgeTransferId,
        step: BridgeWriteStep,
        chain: SignerChain,
        capability: SignerEventAccountCapability,
        event_public_key: SignerPublicKey,
        capability_expires_at_ms: u64,
    ) -> Result<Self, SignerProtocolError> {
        if protocol_version != SIGNER_PROTOCOL_VERSION_V2 {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if step != BridgeWriteStep::Burn || chain != SignerChain::SolanaMainnetBeta {
            return Err(SignerProtocolError::ChainMismatch);
        }
        if !valid_event_account_public_key(&event_public_key) || capability_expires_at_ms == 0 {
            return Err(SignerProtocolError::InvalidRequest);
        }
        Ok(Self {
            protocol_version,
            handle,
            transfer_id,
            step,
            chain,
            capability,
            event_public_key,
            capability_expires_at_ms,
        })
    }

    pub fn protocol_version(&self) -> u16 {
        self.protocol_version
    }

    pub fn handle(&self) -> &SignerEventAccountHandle {
        &self.handle
    }

    pub fn transfer_id(&self) -> &BridgeTransferId {
        &self.transfer_id
    }

    pub fn step(&self) -> BridgeWriteStep {
        self.step
    }

    pub fn chain(&self) -> SignerChain {
        self.chain
    }

    pub fn capability(&self) -> SignerEventAccountCapability {
        self.capability
    }

    pub fn event_public_key(&self) -> &SignerPublicKey {
        &self.event_public_key
    }

    pub fn capability_expires_at_ms(&self) -> u64 {
        self.capability_expires_at_ms
    }
}

impl Serialize for SignerEventAccountAllocation {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("SignerEventAccountAllocation", 8)?;
        state.serialize_field("protocol_version", &self.protocol_version)?;
        state.serialize_field("handle", &self.handle)?;
        state.serialize_field("transfer_id", &self.transfer_id)?;
        state.serialize_field("step", &self.step)?;
        state.serialize_field("chain", &self.chain)?;
        state.serialize_field("capability", &self.capability)?;
        state.serialize_field("event_public_key", &self.event_public_key)?;
        state.serialize_field("capability_expires_at_ms", &self.capability_expires_at_ms)?;
        state.end()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerEventAccountAllocationWire {
    protocol_version: u16,
    handle: SignerEventAccountHandle,
    transfer_id: BridgeTransferId,
    step: BridgeWriteStep,
    chain: SignerChain,
    capability: SignerEventAccountCapability,
    event_public_key: SignerPublicKey,
    capability_expires_at_ms: u64,
}

impl<'de> Deserialize<'de> for SignerEventAccountAllocation {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SignerEventAccountAllocationWire::deserialize(deserializer)?;
        Self::new(
            wire.protocol_version,
            wire.handle,
            wire.transfer_id,
            wire.step,
            wire.chain,
            wire.capability,
            wire.event_public_key,
            wire.capability_expires_at_ms,
        )
        .map_err(D::Error::custom)
    }
}

data! {
    /// v2 request to sign exactly one frozen burn transaction digest with the
    /// ephemeral event-account capability identified by `handle`. The handle
    /// binds transfer id, burn step, chain, public key and exact digest.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SignerSignEventAccountRequest {
        protocol_version: u16,
        request_id: RequestId,
        handle: SignerEventAccountHandle,
        transfer_id: BridgeTransferId,
        step: BridgeWriteStep,
        chain: SignerChain,
        capability: SignerEventAccountCapability,
        event_public_key: SignerPublicKey,
        message_bytes: Vec<u8>,
        message_digest: MessageDigest,
    }
}

impl SignerSignEventAccountRequest {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        protocol_version: u16,
        request_id: RequestId,
        handle: SignerEventAccountHandle,
        transfer_id: BridgeTransferId,
        step: BridgeWriteStep,
        chain: SignerChain,
        capability: SignerEventAccountCapability,
        event_public_key: SignerPublicKey,
        message_bytes: Vec<u8>,
        message_digest: MessageDigest,
    ) -> Result<Self, SignerProtocolError> {
        if protocol_version != SIGNER_PROTOCOL_VERSION_V2 {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if request_id.0.is_empty()
            || message_bytes.is_empty()
            || message_bytes.len() > MAX_TRANSACTION_BYTES
        {
            return Err(SignerProtocolError::InvalidRequest);
        }
        if step != BridgeWriteStep::Burn || chain != SignerChain::SolanaMainnetBeta {
            return Err(SignerProtocolError::ChainMismatch);
        }
        if !valid_event_account_public_key(&event_public_key) {
            return Err(SignerProtocolError::ExpectedIdentityMismatch);
        }
        Ok(Self {
            protocol_version,
            request_id,
            handle,
            transfer_id,
            step,
            chain,
            capability,
            event_public_key,
            message_bytes,
            message_digest,
        })
    }

    pub fn protocol_version(&self) -> u16 {
        self.protocol_version
    }

    pub fn request_id(&self) -> &RequestId {
        &self.request_id
    }

    pub fn handle(&self) -> &SignerEventAccountHandle {
        &self.handle
    }

    pub fn transfer_id(&self) -> &BridgeTransferId {
        &self.transfer_id
    }

    pub fn step(&self) -> BridgeWriteStep {
        self.step
    }

    pub fn chain(&self) -> SignerChain {
        self.chain
    }

    pub fn capability(&self) -> SignerEventAccountCapability {
        self.capability
    }

    pub fn event_public_key(&self) -> &SignerPublicKey {
        &self.event_public_key
    }

    pub fn message_bytes(&self) -> &[u8] {
        &self.message_bytes
    }

    pub fn message_digest(&self) -> MessageDigest {
        self.message_digest
    }
}

impl Serialize for SignerSignEventAccountRequest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("SignerSignEventAccountRequest", 10)?;
        state.serialize_field("protocol_version", &self.protocol_version)?;
        state.serialize_field("request_id", &self.request_id)?;
        state.serialize_field("handle", &self.handle)?;
        state.serialize_field("transfer_id", &self.transfer_id)?;
        state.serialize_field("step", &self.step)?;
        state.serialize_field("chain", &self.chain)?;
        state.serialize_field("capability", &self.capability)?;
        state.serialize_field("event_public_key", &self.event_public_key)?;
        state.serialize_field("message_bytes", &self.message_bytes)?;
        state.serialize_field("message_digest", &self.message_digest)?;
        state.end()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerSignEventAccountRequestWire {
    protocol_version: u16,
    request_id: RequestId,
    handle: SignerEventAccountHandle,
    transfer_id: BridgeTransferId,
    step: BridgeWriteStep,
    chain: SignerChain,
    capability: SignerEventAccountCapability,
    event_public_key: SignerPublicKey,
    message_bytes: Vec<u8>,
    message_digest: MessageDigest,
}

impl<'de> Deserialize<'de> for SignerSignEventAccountRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SignerSignEventAccountRequestWire::deserialize(deserializer)?;
        Self::new(
            wire.protocol_version,
            wire.request_id,
            wire.handle,
            wire.transfer_id,
            wire.step,
            wire.chain,
            wire.capability,
            wire.event_public_key,
            wire.message_bytes,
            wire.message_digest,
        )
        .map_err(D::Error::custom)
    }
}

data! {
    /// Successful one-time event-account signature reply bound to the exact
    /// request handle, transfer, burn step, chain, public key and digest.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SignerEventAccountSignature {
        protocol_version: u16,
        request_id: RequestId,
        handle: SignerEventAccountHandle,
        transfer_id: BridgeTransferId,
        step: BridgeWriteStep,
        chain: SignerChain,
        capability: SignerEventAccountCapability,
        event_public_key: SignerPublicKey,
        message_digest: MessageDigest,
        signature: SignatureBytes,
        capability_expires_at_ms: u64,
    }
}

impl SignerEventAccountSignature {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        protocol_version: u16,
        request_id: RequestId,
        handle: SignerEventAccountHandle,
        transfer_id: BridgeTransferId,
        step: BridgeWriteStep,
        chain: SignerChain,
        capability: SignerEventAccountCapability,
        event_public_key: SignerPublicKey,
        message_digest: MessageDigest,
        signature: SignatureBytes,
        capability_expires_at_ms: u64,
    ) -> Result<Self, SignerProtocolError> {
        if protocol_version != SIGNER_PROTOCOL_VERSION_V2 {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if request_id.0.is_empty()
            || step != BridgeWriteStep::Burn
            || chain != SignerChain::SolanaMainnetBeta
            || !valid_event_account_public_key(&event_public_key)
            || capability_expires_at_ms == 0
        {
            return Err(SignerProtocolError::InvalidRequest);
        }
        Ok(Self {
            protocol_version,
            request_id,
            handle,
            transfer_id,
            step,
            chain,
            capability,
            event_public_key,
            message_digest,
            signature,
            capability_expires_at_ms,
        })
    }

    pub fn protocol_version(&self) -> u16 {
        self.protocol_version
    }

    pub fn request_id(&self) -> &RequestId {
        &self.request_id
    }

    pub fn handle(&self) -> &SignerEventAccountHandle {
        &self.handle
    }

    pub fn transfer_id(&self) -> &BridgeTransferId {
        &self.transfer_id
    }

    pub fn step(&self) -> BridgeWriteStep {
        self.step
    }

    pub fn chain(&self) -> SignerChain {
        self.chain
    }

    pub fn capability(&self) -> SignerEventAccountCapability {
        self.capability
    }

    pub fn event_public_key(&self) -> &SignerPublicKey {
        &self.event_public_key
    }

    pub fn message_digest(&self) -> MessageDigest {
        self.message_digest
    }

    pub fn signature(&self) -> SignatureBytes {
        self.signature
    }

    pub fn capability_expires_at_ms(&self) -> u64 {
        self.capability_expires_at_ms
    }

    pub fn validate_against_request(
        &self,
        request: &SignerSignEventAccountRequest,
    ) -> Result<(), SignerProtocolError> {
        if self.protocol_version != request.protocol_version {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if self.request_id != request.request_id || self.message_digest != request.message_digest {
            return Err(SignerProtocolError::InvalidRequest);
        }
        if self.chain != request.chain || self.step != request.step {
            return Err(SignerProtocolError::ChainMismatch);
        }
        if self.capability != request.capability {
            return Err(SignerProtocolError::UnsupportedCapability);
        }
        if self.handle != request.handle
            || self.transfer_id != request.transfer_id
            || self.event_public_key != request.event_public_key
        {
            return Err(SignerProtocolError::EventAccountBindingMismatch);
        }
        Ok(())
    }
}

impl Serialize for SignerEventAccountSignature {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("SignerEventAccountSignature", 11)?;
        state.serialize_field("protocol_version", &self.protocol_version)?;
        state.serialize_field("request_id", &self.request_id)?;
        state.serialize_field("handle", &self.handle)?;
        state.serialize_field("transfer_id", &self.transfer_id)?;
        state.serialize_field("step", &self.step)?;
        state.serialize_field("chain", &self.chain)?;
        state.serialize_field("capability", &self.capability)?;
        state.serialize_field("event_public_key", &self.event_public_key)?;
        state.serialize_field("message_digest", &self.message_digest)?;
        state.serialize_field("signature", &self.signature)?;
        state.serialize_field("capability_expires_at_ms", &self.capability_expires_at_ms)?;
        state.end()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerEventAccountSignatureWire {
    protocol_version: u16,
    request_id: RequestId,
    handle: SignerEventAccountHandle,
    transfer_id: BridgeTransferId,
    step: BridgeWriteStep,
    chain: SignerChain,
    capability: SignerEventAccountCapability,
    event_public_key: SignerPublicKey,
    message_digest: MessageDigest,
    signature: SignatureBytes,
    capability_expires_at_ms: u64,
}

impl<'de> Deserialize<'de> for SignerEventAccountSignature {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SignerEventAccountSignatureWire::deserialize(deserializer)?;
        Self::new(
            wire.protocol_version,
            wire.request_id,
            wire.handle,
            wire.transfer_id,
            wire.step,
            wire.chain,
            wire.capability,
            wire.event_public_key,
            wire.message_digest,
            wire.signature,
            wire.capability_expires_at_ms,
        )
        .map_err(D::Error::custom)
    }
}

data! {
    /// v2 request to retire one controlled event-account capability after a
    /// confirmed pre-broadcast source failure. No further signing is allowed.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SignerRetireEventAccountRequest {
        protocol_version: u16,
        handle: SignerEventAccountHandle,
        transfer_id: BridgeTransferId,
        step: BridgeWriteStep,
        chain: SignerChain,
        capability: SignerEventAccountCapability,
        event_public_key: SignerPublicKey,
    }
}

impl SignerRetireEventAccountRequest {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        protocol_version: u16,
        handle: SignerEventAccountHandle,
        transfer_id: BridgeTransferId,
        step: BridgeWriteStep,
        chain: SignerChain,
        capability: SignerEventAccountCapability,
        event_public_key: SignerPublicKey,
    ) -> Result<Self, SignerProtocolError> {
        if protocol_version != SIGNER_PROTOCOL_VERSION_V2 {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if step != BridgeWriteStep::Burn || chain != SignerChain::SolanaMainnetBeta {
            return Err(SignerProtocolError::ChainMismatch);
        }
        if !valid_event_account_public_key(&event_public_key) {
            return Err(SignerProtocolError::ExpectedIdentityMismatch);
        }
        Ok(Self {
            protocol_version,
            handle,
            transfer_id,
            step,
            chain,
            capability,
            event_public_key,
        })
    }

    pub fn protocol_version(&self) -> u16 {
        self.protocol_version
    }

    pub fn handle(&self) -> &SignerEventAccountHandle {
        &self.handle
    }

    pub fn transfer_id(&self) -> &BridgeTransferId {
        &self.transfer_id
    }

    pub fn step(&self) -> BridgeWriteStep {
        self.step
    }

    pub fn chain(&self) -> SignerChain {
        self.chain
    }

    pub fn capability(&self) -> SignerEventAccountCapability {
        self.capability
    }

    pub fn event_public_key(&self) -> &SignerPublicKey {
        &self.event_public_key
    }
}

impl Serialize for SignerRetireEventAccountRequest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("SignerRetireEventAccountRequest", 7)?;
        state.serialize_field("protocol_version", &self.protocol_version)?;
        state.serialize_field("handle", &self.handle)?;
        state.serialize_field("transfer_id", &self.transfer_id)?;
        state.serialize_field("step", &self.step)?;
        state.serialize_field("chain", &self.chain)?;
        state.serialize_field("capability", &self.capability)?;
        state.serialize_field("event_public_key", &self.event_public_key)?;
        state.end()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerRetireEventAccountRequestWire {
    protocol_version: u16,
    handle: SignerEventAccountHandle,
    transfer_id: BridgeTransferId,
    step: BridgeWriteStep,
    chain: SignerChain,
    capability: SignerEventAccountCapability,
    event_public_key: SignerPublicKey,
}

impl<'de> Deserialize<'de> for SignerRetireEventAccountRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SignerRetireEventAccountRequestWire::deserialize(deserializer)?;
        Self::new(
            wire.protocol_version,
            wire.handle,
            wire.transfer_id,
            wire.step,
            wire.chain,
            wire.capability,
            wire.event_public_key,
        )
        .map_err(D::Error::custom)
    }
}

data! {
    /// Successful retirement reply for one controlled event-account capability.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SignerEventAccountRetirement {
        protocol_version: u16,
        handle: SignerEventAccountHandle,
        transfer_id: BridgeTransferId,
        step: BridgeWriteStep,
        chain: SignerChain,
        capability: SignerEventAccountCapability,
        event_public_key: SignerPublicKey,
        retired: bool,
    }
}

impl SignerEventAccountRetirement {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        protocol_version: u16,
        handle: SignerEventAccountHandle,
        transfer_id: BridgeTransferId,
        step: BridgeWriteStep,
        chain: SignerChain,
        capability: SignerEventAccountCapability,
        event_public_key: SignerPublicKey,
        retired: bool,
    ) -> Result<Self, SignerProtocolError> {
        if protocol_version != SIGNER_PROTOCOL_VERSION_V2 {
            return Err(SignerProtocolError::UnsupportedProtocolVersion);
        }
        if !retired {
            return Err(SignerProtocolError::InvalidRequest);
        }
        if step != BridgeWriteStep::Burn
            || chain != SignerChain::SolanaMainnetBeta
            || !valid_event_account_public_key(&event_public_key)
        {
            return Err(SignerProtocolError::InvalidRequest);
        }
        Ok(Self {
            protocol_version,
            handle,
            transfer_id,
            step,
            chain,
            capability,
            event_public_key,
            retired,
        })
    }

    pub fn protocol_version(&self) -> u16 {
        self.protocol_version
    }

    pub fn handle(&self) -> &SignerEventAccountHandle {
        &self.handle
    }

    pub fn transfer_id(&self) -> &BridgeTransferId {
        &self.transfer_id
    }

    pub fn step(&self) -> BridgeWriteStep {
        self.step
    }

    pub fn chain(&self) -> SignerChain {
        self.chain
    }

    pub fn capability(&self) -> SignerEventAccountCapability {
        self.capability
    }

    pub fn event_public_key(&self) -> &SignerPublicKey {
        &self.event_public_key
    }

    pub fn retired(&self) -> bool {
        self.retired
    }
}

impl Serialize for SignerEventAccountRetirement {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("SignerEventAccountRetirement", 8)?;
        state.serialize_field("protocol_version", &self.protocol_version)?;
        state.serialize_field("handle", &self.handle)?;
        state.serialize_field("transfer_id", &self.transfer_id)?;
        state.serialize_field("step", &self.step)?;
        state.serialize_field("chain", &self.chain)?;
        state.serialize_field("capability", &self.capability)?;
        state.serialize_field("event_public_key", &self.event_public_key)?;
        state.serialize_field("retired", &self.retired)?;
        state.end()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerEventAccountRetirementWire {
    protocol_version: u16,
    handle: SignerEventAccountHandle,
    transfer_id: BridgeTransferId,
    step: BridgeWriteStep,
    chain: SignerChain,
    capability: SignerEventAccountCapability,
    event_public_key: SignerPublicKey,
    retired: bool,
}

impl<'de> Deserialize<'de> for SignerEventAccountRetirement {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SignerEventAccountRetirementWire::deserialize(deserializer)?;
        Self::new(
            wire.protocol_version,
            wire.handle,
            wire.transfer_id,
            wire.step,
            wire.chain,
            wire.capability,
            wire.event_public_key,
            wire.retired,
        )
        .map_err(D::Error::custom)
    }
}

data! {
    /// v2 sign-socket request enum: explicit-slot identity discovery,
    /// exact-message signing and controlled one-time event-account capability
    /// allocation/signing/retirement. No unlock/lock/status or key-export
    /// message exists on the CLI-facing sign socket.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SignerRequestV2 {
        GetIdentity(SignerGetIdentityRequestV2),
        SignMessage(SignMessageRequestV2),
        AllocateEventAccount(SignerAllocateEventAccountRequest),
        SignEventAccountDigest(SignerSignEventAccountRequest),
        RetireEventAccount(SignerRetireEventAccountRequest),
    }
}

data! {
    /// v2 sign-socket response enum with per-slot identity, signed reply,
    /// controlled event-account capability replies and fixed protocol errors.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SignerResponseV2 {
        Identity(SignerSlotIdentity),
        Signed(SignedMessageV2),
        Error(SignerProtocolError),
        EventAccountAllocated(SignerEventAccountAllocation),
        EventAccountSigned(SignerEventAccountSignature),
        EventAccountRetired(SignerEventAccountRetirement),
    }
}

data! {
    /// Request-scoped metadata accepted by the signer transport layer; no
    /// secret or control-channel content.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    pub struct SignerConnectionConfig {
        socket_path: SignerSocketPath,
        max_frame_bytes: u32,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SignerConnectionConfigWire {
    socket_path: SignerSocketPath,
    max_frame_bytes: u32,
}

impl<'de> Deserialize<'de> for SignerConnectionConfig {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SignerConnectionConfigWire::deserialize(deserializer)?;
        Self::new(wire.socket_path, wire.max_frame_bytes).map_err(D::Error::custom)
    }
}

impl SignerConnectionConfig {
    pub fn new(socket_path: SignerSocketPath, max_frame_bytes: u32) -> Result<Self, SafeError> {
        if max_frame_bytes == 0 {
            return Err(invalid("signer frame limit must be non-zero"));
        }
        Ok(Self {
            socket_path,
            max_frame_bytes,
        })
    }

    pub fn socket_path(&self) -> &SignerSocketPath {
        &self.socket_path
    }

    pub fn max_frame_bytes(&self) -> u32 {
        self.max_frame_bytes
    }
}
