//! Frozen cross-boundary shapes for Scope oracle price decoding.
//!
//! Every shape carries private fields and checked construction. Observed feed
//! views retain the expected and actual source address, owner, executable flag,
//! complete account bytes and unique sorted entry indices. Decoded facts keep
//! the source feed address, exact integer value and exponent, publication time,
//! update slot, batch slot B and the strict `SimulationOnly` usage ceiling.
//! A decoded answer also carries the in-memory decoder evidence digest binding
//! the observed feed bytes and decoded facts to one decode round; it is never
//! serialized and cannot be forged through JSON deserialization.
//!
//! ```compile_fail
//! use uniclaviger_data::oracle::OraclePriceIndex;
//! let _ = OraclePriceIndex(1);
//! ```
//!
//! ```compile_fail
//! use uniclaviger_data::oracle::OraclePriceFact;
//! let _ = OraclePriceFact::is_fresh;
//! ```

use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uniclaviger_kernel::data;

use crate::position::{MAX_ACCOUNT_DATA_BYTES, PositionPlanUsage};
use crate::shapes::{AccountId, Network, SafeError, SafeErrorCode, Slot, WalletAddress};

/// Mainnet Scope OraclePrices account owner.
pub const SCOPE_ORACLE_OWNER: &str = "HFn8GnPADiny6XqUoWE8uRPPxb29ikn4yTuPa9MF2fWJ";

/// Anchor account discriminator for the Scope OraclePrices account.
pub const SCOPE_PRICES_DISCRIMINATOR: [u8; 8] = [0x59, 0x80, 0x76, 0xdd, 0x06, 0x48, 0xb4, 0x92];

/// Exact OraclePrices account length: 8-byte discriminator, 32-byte mappings
/// header, then 512 fixed 56-byte price entries.
pub const SCOPE_PRICES_ACCOUNT_BYTES: usize = 8 + 32 + 512 * 56;

/// Number of fixed price entries in the OraclePrices account.
pub const SCOPE_PRICE_ENTRY_COUNT: usize = 512;

/// Byte offset of the first fixed price entry (8-byte discriminator plus the
/// 32-byte oracle mappings header).
pub const SCOPE_PRICES_HEADER_BYTES: usize = 40;

/// Fixed byte length of one oracle price entry.
pub const SCOPE_PRICE_ENTRY_BYTES: usize = 56;

fn invalid(message: &'static str) -> SafeError {
    SafeError::new(SafeErrorCode::InvalidInput, message)
}

fn require_canonical_address(address: &AccountId) -> Result<(), SafeError> {
    if WalletAddress::parse(address.as_str()).is_err() {
        return Err(invalid("invalid account address"));
    }
    Ok(())
}

data! {
    /// Validated Scope price entry index in the inclusive range `0..=511`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct OraclePriceIndex(u16);
}

impl OraclePriceIndex {
    pub fn new(value: u16) -> Result<Self, SafeError> {
        if usize::from(value) >= SCOPE_PRICE_ENTRY_COUNT {
            return Err(invalid("oracle price index is out of range"));
        }
        Ok(Self(value))
    }

    pub const fn get(self) -> u16 {
        self.0
    }
}

impl fmt::Display for OraclePriceIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl Serialize for OraclePriceIndex {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u16(self.0)
    }
}

impl<'de> Deserialize<'de> for OraclePriceIndex {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = u16::deserialize(deserializer)?;
        Self::new(raw).map_err(serde::de::Error::custom)
    }
}

data! {
    /// Read-only view of one demanded Scope feed account from one observed
    /// batch. Expected and actual addresses, owner, executable flag and the
    /// complete account bytes are retained so the decoder can classify feed
    /// identity and format failures without consulting another source.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct OracleFeedView {
        expected_address: AccountId,
        actual_address: AccountId,
        owner: AccountId,
        executable: bool,
        data: Vec<u8>,
        indices: Vec<OraclePriceIndex>,
    }
}

impl OracleFeedView {
    pub fn new(
        expected_address: AccountId,
        actual_address: AccountId,
        owner: AccountId,
        executable: bool,
        data: Vec<u8>,
        indices: Vec<OraclePriceIndex>,
    ) -> Result<Self, SafeError> {
        require_canonical_address(&expected_address)?;
        require_canonical_address(&actual_address)?;
        require_canonical_address(&owner)?;
        if data.len() > MAX_ACCOUNT_DATA_BYTES {
            return Err(invalid("oracle account data exceeds supported size"));
        }
        if indices.is_empty() {
            return Err(invalid("oracle feed view requires at least one index"));
        }
        let mut seen = BTreeSet::new();
        for index in &indices {
            if !seen.insert(*index) {
                return Err(invalid("oracle feed view contains duplicate indices"));
            }
        }
        let mut indices = indices;
        indices.sort_unstable();
        Ok(Self {
            expected_address,
            actual_address,
            owner,
            executable,
            data,
            indices,
        })
    }

    pub fn expected_address(&self) -> &AccountId {
        &self.expected_address
    }

    pub fn actual_address(&self) -> &AccountId {
        &self.actual_address
    }

    pub fn owner(&self) -> &AccountId {
        &self.owner
    }

    pub fn executable(&self) -> bool {
        self.executable
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn indices(&self) -> &[OraclePriceIndex] {
        &self.indices
    }
}

impl<'de> Deserialize<'de> for OracleFeedView {
    fn deserialize<D: Deserializer<'de>>(_deserializer: D) -> Result<Self, D::Error> {
        Err(<D::Error as serde::de::Error>::custom(
            "oracle feed views are built from an observed batch only",
        ))
    }
}

data! {
    /// Complete one-round Scope decode request: mainnet only, one batch slot B
    /// and one read-only view per unique feed. Feeds are kept in canonical
    /// feed-address order and each view's index set is unique and sorted.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct OracleDecodeInput {
        network: Network,
        batch_slot: Slot,
        feeds: Vec<OracleFeedView>,
    }
}

impl OracleDecodeInput {
    pub fn new(
        network: Network,
        batch_slot: Slot,
        feeds: Vec<OracleFeedView>,
    ) -> Result<Self, SafeError> {
        if network != Network::MainnetBeta {
            return Err(SafeError::new(
                SafeErrorCode::UnsupportedSource,
                "only mainnet-beta is supported",
            ));
        }
        if batch_slot.get() == 0 {
            return Err(invalid("oracle decode batch slot is required"));
        }
        if feeds.is_empty() {
            return Err(invalid("oracle decode input requires at least one feed"));
        }
        let mut expected_seen = BTreeSet::new();
        let mut actual_seen = BTreeSet::new();
        for feed in &feeds {
            if !expected_seen.insert(feed.expected_address().as_str().to_string()) {
                return Err(invalid("oracle decode input contains duplicate feeds"));
            }
            if !actual_seen.insert(feed.actual_address().as_str().to_string()) {
                return Err(invalid("oracle decode input contains duplicate accounts"));
            }
        }
        let mut feeds = feeds;
        feeds.sort_by(|left, right| {
            left.expected_address()
                .as_str()
                .cmp(right.expected_address().as_str())
        });
        Ok(Self {
            network,
            batch_slot,
            feeds,
        })
    }

    pub fn network(&self) -> Network {
        self.network
    }

    pub fn batch_slot(&self) -> Slot {
        self.batch_slot
    }

    pub fn feeds(&self) -> &[OracleFeedView] {
        &self.feeds
    }
}

impl<'de> Deserialize<'de> for OracleDecodeInput {
    fn deserialize<D: Deserializer<'de>>(_deserializer: D) -> Result<Self, D::Error> {
        Err(<D::Error as serde::de::Error>::custom(
            "oracle decode inputs cannot be forged through JSON",
        ))
    }
}

data! {
    /// Fixed reason a Scope decode stopped at a mutually exclusive terminal
    /// failure state. No RPC or transaction result is carried here.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum OracleDecodeFailureReason {
        InvalidRequest,
        Incomplete,
        WrongFeed,
        UnsupportedFormat,
        MissingPrice,
        InvalidData,
    }
}

data! {
    /// Typed Scope decode failure retaining only the fixed reason plus any feed
    /// address and entry index that were available at the failing step.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct OracleDecodeFailure {
        reason: OracleDecodeFailureReason,
        feed: Option<AccountId>,
        index: Option<OraclePriceIndex>,
    }
}

impl OracleDecodeFailure {
    pub fn new(
        reason: OracleDecodeFailureReason,
        feed: Option<AccountId>,
        index: Option<OraclePriceIndex>,
    ) -> Result<Self, SafeError> {
        if let Some(feed) = &feed {
            require_canonical_address(feed)?;
        }
        Ok(Self {
            reason,
            feed,
            index,
        })
    }

    pub fn reason(&self) -> OracleDecodeFailureReason {
        self.reason
    }

    pub fn feed(&self) -> Option<&AccountId> {
        self.feed.as_ref()
    }

    pub fn index(&self) -> Option<OraclePriceIndex> {
        self.index
    }
}

impl<'de> Deserialize<'de> for OracleDecodeFailure {
    fn deserialize<D: Deserializer<'de>>(_deserializer: D) -> Result<Self, D::Error> {
        Err(<D::Error as serde::de::Error>::custom(
            "oracle decode failures are never deserialized",
        ))
    }
}

data! {
    /// One decoded Scope price entry tied to its source feed address, exact raw
    /// integers and the originating batch slot B. Everything decoded from the
    /// Scope table is strictly `SimulationOnly`.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct OraclePriceFact {
        feed: AccountId,
        index: OraclePriceIndex,
        value: u64,
        exponent: u64,
        last_updated_slot: Slot,
        unix_timestamp: u64,
        batch_slot: Slot,
        usage: PositionPlanUsage,
    }
}

impl OraclePriceFact {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        feed: AccountId,
        index: OraclePriceIndex,
        value: u64,
        exponent: u64,
        last_updated_slot: Slot,
        unix_timestamp: u64,
        batch_slot: Slot,
        usage: PositionPlanUsage,
    ) -> Result<Self, SafeError> {
        require_canonical_address(&feed)?;
        if batch_slot.get() == 0 {
            return Err(invalid("oracle price fact requires a batch slot"));
        }
        if value == 0 {
            return Err(invalid("oracle price value must be positive"));
        }
        if unix_timestamp == 0 {
            return Err(invalid("oracle publication time must be positive"));
        }
        if last_updated_slot.get() > batch_slot.get() {
            return Err(invalid("oracle update slot must not exceed the batch slot"));
        }
        if usage != PositionPlanUsage::SimulationOnly {
            return Err(invalid("scope price facts are simulation-only"));
        }
        Ok(Self {
            feed,
            index,
            value,
            exponent,
            last_updated_slot,
            unix_timestamp,
            batch_slot,
            usage,
        })
    }

    pub fn feed(&self) -> &AccountId {
        &self.feed
    }

    pub fn index(&self) -> OraclePriceIndex {
        self.index
    }

    pub fn value(&self) -> u64 {
        self.value
    }

    pub fn exponent(&self) -> u64 {
        self.exponent
    }

    pub fn last_updated_slot(&self) -> Slot {
        self.last_updated_slot
    }

    pub fn unix_timestamp(&self) -> u64 {
        self.unix_timestamp
    }

    pub fn batch_slot(&self) -> Slot {
        self.batch_slot
    }

    pub fn usage(&self) -> PositionPlanUsage {
        self.usage
    }
}

impl<'de> Deserialize<'de> for OraclePriceFact {
    fn deserialize<D: Deserializer<'de>>(_deserializer: D) -> Result<Self, D::Error> {
        Err(<D::Error as serde::de::Error>::custom(
            "oracle price facts cannot be deserialized as trusted answers",
        ))
    }
}

data! {
    /// Complete successful decode result for one round: mainnet, one batch slot
    /// B, unique facts sorted by feed and index, and the `SimulationOnly`
    /// usage ceiling. Partial results are never represented.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct OracleFacts {
        network: Network,
        batch_slot: Slot,
        facts: Vec<OraclePriceFact>,
        usage: PositionPlanUsage,
        #[serde(skip)]
        decoder_evidence: Option<[u8; 32]>,
    }
}

impl OracleFacts {
    pub fn new(
        network: Network,
        batch_slot: Slot,
        facts: Vec<OraclePriceFact>,
        usage: PositionPlanUsage,
    ) -> Result<Self, SafeError> {
        if network != Network::MainnetBeta {
            return Err(SafeError::new(
                SafeErrorCode::UnsupportedSource,
                "only mainnet-beta is supported",
            ));
        }
        if batch_slot.get() == 0 {
            return Err(invalid("oracle facts require a batch slot"));
        }
        if usage != PositionPlanUsage::SimulationOnly {
            return Err(invalid("scope oracle facts are simulation-only"));
        }
        if facts.is_empty() {
            return Err(invalid("oracle facts require at least one price entry"));
        }
        let mut seen = BTreeSet::new();
        for fact in &facts {
            if fact.batch_slot() != batch_slot {
                return Err(invalid("oracle fact batch slot disagrees with facts batch"));
            }
            if fact.usage() != PositionPlanUsage::SimulationOnly {
                return Err(invalid("oracle fact must be simulation-only"));
            }
            if !seen.insert((fact.feed().as_str().to_string(), fact.index().get())) {
                return Err(invalid("oracle facts contain duplicate feed positions"));
            }
        }
        let mut facts = facts;
        facts.sort_by(|left, right| {
            left.feed()
                .as_str()
                .cmp(right.feed().as_str())
                .then_with(|| left.index().get().cmp(&right.index().get()))
        });
        Ok(Self {
            network,
            batch_slot,
            facts,
            usage,
            decoder_evidence: None,
        })
    }

    /// Bind this decoded answer to the exact checked decode input and facts
    /// produced by the Scope DecodePrices operation. Only the caller that
    /// actually observed the feed bytes and decoded the entries can construct
    /// this in-memory evidence digest; plain `new` facts carry no binding.
    pub fn with_decoder_evidence(mut self, input: &OracleDecodeInput) -> Self {
        self.decoder_evidence = Some(decoder_evidence_digest(input, &self));
        self
    }

    /// True only when this answer still carries the evidence digest for the
    /// same network, batch slot, observed feed views/indices and decoded facts.
    pub fn decoder_evidence_matches(&self, input: &OracleDecodeInput) -> bool {
        self.decoder_evidence == Some(decoder_evidence_digest(input, self))
    }

    pub fn network(&self) -> Network {
        self.network
    }

    pub fn batch_slot(&self) -> Slot {
        self.batch_slot
    }

    pub fn facts(&self) -> &[OraclePriceFact] {
        &self.facts
    }

    pub fn usage(&self) -> PositionPlanUsage {
        self.usage
    }
}

impl<'de> Deserialize<'de> for OracleFacts {
    fn deserialize<D: Deserializer<'de>>(_deserializer: D) -> Result<Self, D::Error> {
        Err(<D::Error as serde::de::Error>::custom(
            "oracle facts cannot be deserialized as trusted answers",
        ))
    }
}

fn push_len_prefixed(hasher: &mut EvidenceHasher, bytes: &[u8]) {
    hasher.update(&(bytes.len() as u64).to_be_bytes());
    hasher.update(bytes);
}

fn push_u64(hasher: &mut EvidenceHasher, value: u64) {
    hasher.update(&value.to_be_bytes());
}

fn push_u32(hasher: &mut EvidenceHasher, value: u32) {
    hasher.update(&value.to_be_bytes());
}

fn push_u16(hasher: &mut EvidenceHasher, value: u16) {
    hasher.update(&value.to_be_bytes());
}

fn usage_tag(usage: PositionPlanUsage) -> u8 {
    match usage {
        PositionPlanUsage::SimulationOnly => 0,
        PositionPlanUsage::ExecuteAllowed => 1,
    }
}

/// Digest of one complete Scope decode round: network, batch slot, every
/// observed feed view (identity, owner, executable flag, complete raw account
/// bytes and requested indices) and every decoded price fact. It is an
/// in-memory evidence binding only; no persistence or wire field is added.
fn decoder_evidence_digest(input: &OracleDecodeInput, facts: &OracleFacts) -> [u8; 32] {
    let mut hasher = EvidenceHasher::new();
    hasher.update(b"uniclaviger-scope-decoded-evidence/v1");
    push_len_prefixed(&mut hasher, input.network().as_str().as_bytes());
    push_u64(&mut hasher, input.batch_slot().get());
    push_u32(&mut hasher, input.feeds().len() as u32);
    for feed in input.feeds() {
        push_len_prefixed(&mut hasher, feed.expected_address().as_str().as_bytes());
        push_len_prefixed(&mut hasher, feed.actual_address().as_str().as_bytes());
        push_len_prefixed(&mut hasher, feed.owner().as_str().as_bytes());
        hasher.update(&[u8::from(feed.executable())]);
        push_len_prefixed(&mut hasher, feed.data());
        push_u32(&mut hasher, feed.indices().len() as u32);
        for index in feed.indices() {
            push_u16(&mut hasher, index.get());
        }
    }
    push_u32(&mut hasher, facts.facts().len() as u32);
    for fact in facts.facts() {
        push_len_prefixed(&mut hasher, fact.feed().as_str().as_bytes());
        push_u16(&mut hasher, fact.index().get());
        push_u64(&mut hasher, fact.value());
        push_u64(&mut hasher, fact.exponent());
        push_u64(&mut hasher, fact.last_updated_slot().get());
        push_u64(&mut hasher, fact.unix_timestamp());
        push_u64(&mut hasher, fact.batch_slot().get());
        hasher.update(&[usage_tag(fact.usage())]);
    }
    push_len_prefixed(&mut hasher, facts.network().as_str().as_bytes());
    push_u64(&mut hasher, facts.batch_slot().get());
    hasher.update(&[usage_tag(facts.usage())]);
    hasher.finish()
}

/// Minimal dependency-free SHA-256 used only for the in-memory evidence
/// binding between the Scope decoder and its consumer.
struct EvidenceHasher {
    state: [u32; 8],
    buffer: [u8; 64],
    buffered: usize,
    length: u64,
}

impl EvidenceHasher {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buffer: [0u8; 64],
            buffered: 0,
            length: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.length = self.length.wrapping_add(data.len() as u64);
        if self.buffered > 0 {
            let take = (64 - self.buffered).min(data.len());
            self.buffer[self.buffered..self.buffered + take].copy_from_slice(&data[..take]);
            self.buffered += take;
            data = &data[take..];
            if self.buffered == 64 {
                let block = self.buffer;
                self.compress(&block);
                self.buffered = 0;
            }
        }
        while data.len() >= 64 {
            let block: [u8; 64] = data[..64].try_into().expect("full sha256 block");
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buffer[..data.len()].copy_from_slice(data);
            self.buffered = data.len();
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut schedule = [0u32; 64];
        for (index, word) in schedule.iter_mut().take(16).enumerate() {
            let base = index * 4;
            *word = u32::from_be_bytes([
                block[base],
                block[base + 1],
                block[base + 2],
                block[base + 3],
            ]);
        }
        for index in 16..64 {
            let s0 = schedule[index - 15].rotate_right(7)
                ^ schedule[index - 15].rotate_right(18)
                ^ (schedule[index - 15] >> 3);
            let s1 = schedule[index - 2].rotate_right(17)
                ^ schedule[index - 2].rotate_right(19)
                ^ (schedule[index - 2] >> 10);
            schedule[index] = schedule[index - 16]
                .wrapping_add(s0)
                .wrapping_add(schedule[index - 7])
                .wrapping_add(s1);
        }
        let mut work = self.state;
        for index in 0..64 {
            let s1 = work[4].rotate_right(6) ^ work[4].rotate_right(11) ^ work[4].rotate_right(25);
            let choice = (work[4] & work[5]) ^ (!work[4] & work[6]);
            let temp1 = work[7]
                .wrapping_add(s1)
                .wrapping_add(choice)
                .wrapping_add(Self::K[index])
                .wrapping_add(schedule[index]);
            let s0 = work[0].rotate_right(2) ^ work[0].rotate_right(13) ^ work[0].rotate_right(22);
            let majority = (work[0] & work[1]) ^ (work[0] & work[2]) ^ (work[1] & work[2]);
            let temp2 = s0.wrapping_add(majority);
            work[7] = work[6];
            work[6] = work[5];
            work[5] = work[4];
            work[4] = work[3].wrapping_add(temp1);
            work[3] = work[2];
            work[2] = work[1];
            work[1] = work[0];
            work[0] = temp1.wrapping_add(temp2);
        }
        for (state, value) in self.state.iter_mut().zip(work) {
            *state = state.wrapping_add(value);
        }
    }

    fn finish(mut self) -> [u8; 32] {
        let bit_length = self.length.wrapping_mul(8);
        self.update(&[0x80]);
        let zeros = (56 + 64 - (self.buffered % 64)) % 64;
        self.update(&vec![0u8; zeros]);
        self.update(&bit_length.to_be_bytes());
        let mut out = [0u8; 32];
        for (chunk, word) in out.chunks_exact_mut(4).zip(self.state) {
            chunk.copy_from_slice(&word.to_be_bytes());
        }
        out
    }
}

data! {
    /// Single answer of the Scope decode task: complete decoded facts or one
    /// typed failure. Trusted answers are never deserialized from JSON.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum OracleDecodeAnswer {
        Decoded(OracleFacts),
        Failed(OracleDecodeFailure),
    }
}

impl<'de> Deserialize<'de> for OracleDecodeAnswer {
    fn deserialize<D: Deserializer<'de>>(_deserializer: D) -> Result<Self, D::Error> {
        Err(<D::Error as serde::de::Error>::custom(
            "oracle decode answers cannot be deserialized as trusted answers",
        ))
    }
}

data! {
    /// Price demand answered only by the KLend DescribePrices operation:
    /// either the snapshot needs no external decode, or one complete Scope
    /// decode input for the specified batch B that must be run.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum PriceDemand {
        NoExternalDecode,
        DecodeScopePrices(OracleDecodeInput),
    }
}

impl<'de> Deserialize<'de> for PriceDemand {
    fn deserialize<D: Deserializer<'de>>(_deserializer: D) -> Result<Self, D::Error> {
        Err(<D::Error as serde::de::Error>::custom(
            "price demand cannot be deserialized from JSON",
        ))
    }
}

data! {
    /// Explicit oracle evidence supplied to planning: either a proven
    /// `NoExternalDecode` answer or the one answer produced for this round.
    /// There is no absent/default variant that could be confused with either.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "snake_case")]
    pub enum OraclePlanEvidence {
        NoExternalDecode,
        DecodeScopePrices(OracleDecodeAnswer),
    }
}

impl<'de> Deserialize<'de> for OraclePlanEvidence {
    fn deserialize<D: Deserializer<'de>>(_deserializer: D) -> Result<Self, D::Error> {
        Err(<D::Error as serde::de::Error>::custom(
            "oracle planning evidence cannot be deserialized from JSON",
        ))
    }
}
