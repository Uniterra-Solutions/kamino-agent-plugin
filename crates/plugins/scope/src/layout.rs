//! Private Scope OraclePrices byte layout checks.
//!
//! The layout is frozen to the mainnet OraclePrices account: an 8-byte Anchor
//! discriminator, the 32-byte oracle mappings header at 8..40, then 512 fixed
//! 56-byte entries starting at offset 40. Only the requested entry's four
//! little-endian u64 fields are read; reserved fields and the trailing u16
//! index field are preserved but never treated as version or validity guesses.

use kamino_agent_data::oracle::{
    OracleFeedView, SCOPE_ORACLE_OWNER, SCOPE_PRICE_ENTRY_BYTES, SCOPE_PRICE_ENTRY_COUNT,
    SCOPE_PRICES_ACCOUNT_BYTES, SCOPE_PRICES_DISCRIMINATOR, SCOPE_PRICES_HEADER_BYTES,
};

/// Header/identity classification produced before any entry bytes are read.
pub(super) enum HeaderCheck {
    Valid,
    MissingBytes,
    IdentityMismatch,
    UnsupportedLayout,
    MalformedHeader,
}

/// Raw little-endian integer fields of one requested price entry.
pub(super) struct RawPriceEntry {
    pub(super) value: u64,
    pub(super) exponent: u64,
    pub(super) last_updated_slot: u64,
    pub(super) unix_timestamp: u64,
}

/// Verify feed identity and fixed OraclePrices layout before reading entries.
pub(super) fn check_header(feed: &OracleFeedView) -> HeaderCheck {
    if feed.expected_address() != feed.actual_address()
        || feed.owner().as_str() != SCOPE_ORACLE_OWNER
        || feed.executable()
    {
        return HeaderCheck::IdentityMismatch;
    }
    let data = feed.data();
    if data.len() < SCOPE_PRICES_ACCOUNT_BYTES {
        return HeaderCheck::MissingBytes;
    }
    if data.len() > SCOPE_PRICES_ACCOUNT_BYTES {
        return HeaderCheck::UnsupportedLayout;
    }
    if data[..8] != SCOPE_PRICES_DISCRIMINATOR {
        return HeaderCheck::MalformedHeader;
    }
    HeaderCheck::Valid
}

fn entry_offset(index: usize) -> Option<usize> {
    if index >= SCOPE_PRICE_ENTRY_COUNT {
        return None;
    }
    Some(SCOPE_PRICES_HEADER_BYTES + SCOPE_PRICE_ENTRY_BYTES * index)
}

fn read_u64_le(bytes: &[u8], start: usize) -> Option<u64> {
    let slice = bytes.get(start..start + 8)?;
    let mut raw = [0u8; 8];
    raw.copy_from_slice(slice);
    Some(u64::from_le_bytes(raw))
}

/// Read only the requested array position's value/exp/update-slot/time fields.
pub(super) fn read_entry(data: &[u8], index: u16) -> Option<RawPriceEntry> {
    let offset = entry_offset(usize::from(index))?;
    if data.get(offset..offset + 32).is_none() {
        return None;
    }
    Some(RawPriceEntry {
        value: read_u64_le(data, offset)?,
        exponent: read_u64_le(data, offset + 8)?,
        last_updated_slot: read_u64_le(data, offset + 16)?,
        unix_timestamp: read_u64_le(data, offset + 24)?,
    })
}
