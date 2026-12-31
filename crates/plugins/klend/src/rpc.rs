//! RPC boundary declarations for direct KLend account reads.
//!
//! The KLend reader never opens a socket and never calls the Host account
//! source directly: scan and reserve-account reads are forwarded as typed
//! read events. A provider supplies program accounts and reserve accounts
//! through this trait for planners and Host forwarding; every terminal answer
//! is explicit so callers can return partial results together with unexamined
//! scope. The account payload uses the shared [`ChainAccount`] boundary shape.

use uniclaviger_data::contracts::StopReason;
use uniclaviger_data::position::{ObservedBatch, PositionBatchInput, PositionTaskResult};
use uniclaviger_data::shapes::{AccountFilter, AccountId, ChainAccount, Slot};

/// Query for one page of program-owned accounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountScanQuery {
    pub program_id: AccountId,
    pub filters: Vec<AccountFilter>,
    pub cursor: Option<String>,
}

/// Host-forwarded read event for one reserve account. The Host answers it
/// with one typed [`AccountResponse`]; the KLend reader decodes the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountReadQuery {
    pub address: AccountId,
}

/// One terminal answer from a program-account scan page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanPage {
    /// A page of accounts with an optional continuation cursor and the context
    /// slot observed by the source, if any. `next_cursor` `None` means all
    /// matching accounts were returned.
    Page {
        accounts: Vec<ChainAccount>,
        next_cursor: Option<String>,
        context_slot: Option<Slot>,
    },
    /// A page was returned but the source stopped early for the given reason.
    Interrupted {
        accounts: Vec<ChainAccount>,
        reason: StopReason,
        context_slot: Option<Slot>,
    },
    /// The source terminated without usable accounts and with a failure class.
    Failed {
        reason: StopReason,
        context_slot: Option<Slot>,
    },
}

/// One terminal answer for a single reserve-account read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountResponse {
    Found(ChainAccount),
    NotFound {
        context_slot: Option<Slot>,
    },
    Failed {
        reason: StopReason,
        context_slot: Option<Slot>,
    },
}

/// Account source used by the KLend reader. Implementations may be in-memory
/// simulations or RPC adapters; both surface the same terminal classifications.
pub trait KlendAccountSource {
    /// Enumerate program-owned accounts independent of any market list.
    fn scan_program_accounts(&mut self, query: &AccountScanQuery) -> ScanPage;

    /// Fetch one reserve account by address.
    fn get_account(&mut self, address: &AccountId) -> AccountResponse;
}

/// Injected final single-batch port for one consistent observation at slot B.
/// K supplies the retained scan S evidence, exploration high slot, caller
/// floor and unique ordered demand; the Host/Q implementation performs one
/// confirmed getMultipleAccounts and preserves order, null, owner, executable,
/// lamports and bytes.
pub trait KlendBatchSource {
    fn read_batch(&mut self, input: PositionBatchInput) -> PositionTaskResult<ObservedBatch>;
}
