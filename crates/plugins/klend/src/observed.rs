//! Low-level KLend account observation primitives shared by the query and
//! observed-snapshot readers.
//!
//! Everything here is crate-private: account header/owner checks, slot bounds
//! merging, the owner memcmp filter wrapper and pagination cursor tracking.
//! Query and snapshot policies stay in their own private modules.

use std::collections::BTreeSet;

use kamino_agent_data::shapes::{AccountFilter, AccountId, ChainAccount, Slot, WalletAddress};

use super::layout;
use super::rpc::AccountScanQuery;

/// Maximum number of program-account scan pages examined by KLend readers.
pub(crate) const MAX_SCAN_PAGES: usize = 256;

/// Provider-side owner memcmp filter selecting obligations of one wallet.
pub(crate) fn obligation_owner_filter(wallet: &WalletAddress) -> AccountFilter {
    layout::obligation_owner_filter(wallet)
}

/// True when the raw account carries the expected address.
pub(crate) fn account_address_is(account: &ChainAccount, expected_address: &str) -> bool {
    account.address.as_str() == expected_address
}

/// True when the raw account carries the expected program/account owner.
pub(crate) fn account_owner_is(account: &ChainAccount, expected_owner: &str) -> bool {
    account.owner.as_str() == expected_owner
}

/// Minimum and maximum observed slot accumulator. Absent slots leave both
/// bounds unchanged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct SlotBounds {
    min: Option<Slot>,
    max: Option<Slot>,
}

impl SlotBounds {
    pub(crate) fn record(&mut self, slot: Option<Slot>) {
        if let Some(slot) = slot {
            self.min = Some(self.min.map_or(slot, |min| min.min(slot)));
            self.max = Some(self.max.map_or(slot, |max| max.max(slot)));
        }
    }

    #[allow(dead_code)]
    pub(crate) fn min(&self) -> Option<Slot> {
        self.min
    }

    #[allow(dead_code)]
    pub(crate) fn max(&self) -> Option<Slot> {
        self.max
    }

    /// Highest observed slot, or slot zero when none has been observed.
    pub(crate) fn high_slot(&self) -> Slot {
        self.max.unwrap_or(Slot(0))
    }
}

/// Paged scan cursor and page counter shared by scan policies. Callers own
/// the policy decisions for missing slots, duplicate cursors and page limits.
#[derive(Debug, Default)]
pub(crate) struct ScanPagination {
    cursor: Option<String>,
    seen_cursors: BTreeSet<String>,
    pages: u32,
}

impl ScanPagination {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Start the next page and return its 1-based page number.
    pub(crate) fn begin_page(&mut self) -> u32 {
        self.pages += 1;
        self.pages
    }

    /// Number of pages started so far.
    pub(crate) fn pages(&self) -> u32 {
        self.pages
    }

    /// Build the scan query for the current cursor with the given filters.
    pub(crate) fn query(
        &self,
        program_id: &AccountId,
        filters: Vec<AccountFilter>,
    ) -> AccountScanQuery {
        AccountScanQuery {
            program_id: program_id.clone(),
            filters,
            cursor: self.cursor.clone(),
        }
    }

    /// Accept a non-terminal cursor. Returns false when it was already seen.
    pub(crate) fn advance(&mut self, next: String) -> bool {
        if !self.seen_cursors.insert(next.clone()) {
            return false;
        }
        self.cursor = Some(next);
        true
    }
}
