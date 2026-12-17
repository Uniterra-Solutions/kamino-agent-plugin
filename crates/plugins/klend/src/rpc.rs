//! Offline/simulated RPC boundary for direct KLend account reads.
//!
//! The reader never opens a socket. A provider supplies program accounts and
//! reserve accounts through this trait; every terminal stop reason is explicit
//! so callers can return partial results together with unexamined scope.

use kamino_agent_data::contracts::StopReason;
use kamino_agent_data::shapes::{AccountId, Slot};

/// One raw account returned by an account source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawRpcAccount {
    pub address: AccountId,
    pub owner: AccountId,
    pub data: Vec<u8>,
    pub slot: Option<Slot>,
}

/// One terminal answer from a program-account scan page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanPage {
    /// A page of accounts with an optional continuation cursor. `None` means
    /// all matching accounts were returned.
    Page {
        accounts: Vec<RawRpcAccount>,
        next_cursor: Option<String>,
    },
    /// A page was returned but the source stopped early for the given reason.
    Interrupted {
        accounts: Vec<RawRpcAccount>,
        reason: StopReason,
    },
    /// The source terminated without usable accounts and with a failure class.
    Failed(StopReason),
}

/// One terminal answer for a single reserve-account read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountResponse {
    Found(RawRpcAccount),
    NotFound,
    Failed(StopReason),
}

/// Account source used by the KLend reader. Implementations may be in-memory
/// simulations or RPC adapters; both surface the same terminal classifications.
pub trait KlendAccountSource {
    /// Enumerate program-owned accounts independent of any market list.
    fn scan_program_accounts(&mut self, program_id: &AccountId, cursor: Option<&str>) -> ScanPage;

    /// Fetch one reserve account by address.
    fn get_account(&mut self, address: &AccountId) -> AccountResponse;
}
