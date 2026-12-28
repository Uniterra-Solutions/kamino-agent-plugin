//! Query-policy account scan for the wallet-level KLend read.
//!
//! Keeps the frozen v1 policy: owner-only memcmp filter (no market filter),
//! at most 256 pages, context slot min/max, missing context slot gap,
//! duplicate cursor/limit/interrupted/failed partial outcomes and explicit
//! unexamined scope. Only `KlendAccountSource::scan_program_accounts` is used.

use kamino_agent_data::contracts::{EvidenceOutcome, StopReason, UnexaminedScope};
use kamino_agent_data::shapes::{
    AccountId, AffectedItem, ChainAccount, Issue, IssueCode, MissingReason, WalletAddress,
};

use super::observed::{MAX_SCAN_PAGES, ScanPagination, SlotBounds, obligation_owner_filter};
use super::rpc::{KlendAccountSource, ScanPage};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScanTerminal {
    Complete,
    Partial(StopReason),
    Failed(StopReason),
}

pub(crate) struct ScanResult {
    pub(crate) accounts: Vec<ChainAccount>,
    pub(crate) terminal: ScanTerminal,
    pub(crate) issue: Option<Issue>,
    pub(crate) unexamined: Vec<UnexaminedScope>,
    pub(crate) slots: SlotBounds,
}

pub(crate) fn scan_query_accounts(
    source: &mut dyn KlendAccountSource,
    program_id: &AccountId,
    wallet: &WalletAddress,
) -> ScanResult {
    let owner_filter = obligation_owner_filter(wallet);
    let mut accounts = Vec::new();
    let mut pagination = ScanPagination::new();
    let mut slots = SlotBounds::default();
    let mut missing_context_slot = false;

    loop {
        let pages = pagination.begin_page();
        let query = pagination.query(program_id, vec![owner_filter.clone()]);
        match source.scan_program_accounts(&query) {
            ScanPage::Page {
                accounts: mut page_accounts,
                next_cursor,
                context_slot,
            } => {
                if context_slot.is_some() {
                    slots.record(context_slot);
                } else {
                    missing_context_slot = true;
                }
                accounts.append(&mut page_accounts);
                match next_cursor {
                    None => {
                        if missing_context_slot {
                            let reason = StopReason::SourceFailed;
                            let terminal = if accounts.is_empty() {
                                ScanTerminal::Failed(reason)
                            } else {
                                ScanTerminal::Partial(reason)
                            };
                            return ScanResult {
                                accounts,
                                terminal,
                                issue: Some(missing_context_slot_issue()),
                                unexamined: vec![UnexaminedScope {
                                    description: "KLend account completeness could not be certified because the scan response omitted its context slot".to_string(),
                                    section: None,
                                }],
                                slots,
                            };
                        }
                        return ScanResult {
                            accounts,
                            terminal: ScanTerminal::Complete,
                            issue: None,
                            unexamined: Vec::new(),
                            slots,
                        };
                    }
                    Some(next) => {
                        if !pagination.advance(next) {
                            let reason = StopReason::DuplicateCursor;
                            return ScanResult {
                                accounts,
                                terminal: ScanTerminal::Partial(reason),
                                issue: Some(stop_issue(
                                    reason,
                                    "KLend program account scan repeated a pagination cursor",
                                )),
                                unexamined: vec![UnexaminedScope {
                                    description: "remaining KLend accounts after a repeated pagination cursor"
                                        .to_string(),
                                    section: None,
                                }],
                                slots,
                            };
                        }
                        if pages as usize >= MAX_SCAN_PAGES {
                            let reason = StopReason::LimitReached;
                            return ScanResult {
                                accounts,
                                terminal: ScanTerminal::Partial(reason),
                                issue: Some(stop_issue(
                                    reason,
                                    "KLend program account scan reached its page limit",
                                )),
                                unexamined: vec![UnexaminedScope {
                                    description:
                                        "remaining KLend accounts after the scan page limit"
                                            .to_string(),
                                    section: None,
                                }],
                                slots,
                            };
                        }
                    }
                }
            }
            ScanPage::Interrupted {
                accounts: mut page_accounts,
                reason,
                context_slot,
            } => {
                slots.record(context_slot);
                accounts.append(&mut page_accounts);
                return ScanResult {
                    accounts,
                    terminal: ScanTerminal::Partial(reason),
                    issue: Some(stop_issue(
                        reason,
                        "KLend program account scan stopped before all pages were examined",
                    )),
                    unexamined: vec![UnexaminedScope {
                        description: format!(
                            "remaining KLend accounts after scan interruption: {}",
                            stop_reason_label(reason)
                        ),
                        section: None,
                    }],
                    slots,
                };
            }
            ScanPage::Failed {
                reason,
                context_slot,
            } => {
                slots.record(context_slot);
                return ScanResult {
                    accounts,
                    terminal: ScanTerminal::Failed(reason),
                    issue: Some(stop_issue(
                        reason,
                        "KLend program account scan failed before accounts were enumerated",
                    )),
                    unexamined: vec![UnexaminedScope {
                        description: format!(
                            "all KLend accounts for the wallet were not examined: {}",
                            stop_reason_label(reason)
                        ),
                        section: None,
                    }],
                    slots,
                };
            }
        }
    }
}

fn missing_context_slot_issue() -> Issue {
    Issue {
        code: IssueCode::SourceFailed,
        affected: vec![AffectedItem::All],
        reason:
            "KLend program account scan omitted the context slot required to certify completeness"
                .to_string(),
        next_step: next_step(true).to_string(),
        retryable: true,
    }
}

pub(crate) fn stop_issue_code(reason: StopReason) -> IssueCode {
    match reason {
        StopReason::PaginationInterrupted => IssueCode::PaginationInterrupted,
        StopReason::Timeout => IssueCode::Timeout,
        StopReason::Rejected => IssueCode::SourceRejected,
        StopReason::LimitReached => IssueCode::LimitReached,
        StopReason::DuplicateCursor => IssueCode::DuplicateCursor,
        StopReason::SourceFailed => IssueCode::SourceFailed,
        StopReason::Unsupported => IssueCode::UnsupportedNetwork,
    }
}

pub(crate) fn stop_missing_reason(reason: StopReason) -> MissingReason {
    match reason {
        StopReason::PaginationInterrupted
        | StopReason::Timeout
        | StopReason::Rejected
        | StopReason::LimitReached
        | StopReason::DuplicateCursor
        | StopReason::SourceFailed => MissingReason::Unavailable,
        StopReason::Unsupported => MissingReason::Unsupported,
    }
}

pub(crate) fn stop_reason_label(reason: StopReason) -> &'static str {
    match reason {
        StopReason::PaginationInterrupted => "pagination interrupted",
        StopReason::Timeout => "timeout",
        StopReason::Rejected => "source rejected",
        StopReason::LimitReached => "read limit reached",
        StopReason::DuplicateCursor => "duplicate pagination cursor",
        StopReason::SourceFailed => "source failed",
        StopReason::Unsupported => "unsupported source",
    }
}

pub(crate) fn failed_outcome(reason: StopReason) -> EvidenceOutcome {
    match reason {
        StopReason::Timeout => EvidenceOutcome::TimedOut,
        StopReason::Rejected => EvidenceOutcome::Rejected,
        StopReason::LimitReached => EvidenceOutcome::LimitReached,
        StopReason::DuplicateCursor => EvidenceOutcome::DuplicateCursor,
        StopReason::Unsupported => EvidenceOutcome::Unsupported,
        StopReason::SourceFailed | StopReason::PaginationInterrupted => EvidenceOutcome::Failed,
    }
}

pub(crate) fn stop_issue(reason: StopReason, context: &str) -> Issue {
    let code = stop_issue_code(reason);
    let retryable = !matches!(reason, StopReason::Unsupported);
    Issue {
        code,
        affected: vec![AffectedItem::All],
        reason: format!("{context}: {}", stop_reason_label(reason)),
        next_step: next_step(retryable).to_string(),
        retryable,
    }
}

pub(crate) fn gap(
    code: IssueCode,
    affected: Vec<AffectedItem>,
    reason: String,
    retryable: bool,
) -> Issue {
    Issue {
        code,
        affected,
        reason,
        next_step: next_step(retryable).to_string(),
        retryable,
    }
}

pub(crate) fn next_step(retryable: bool) -> &'static str {
    if retryable {
        "retry the KLend read; do not treat the affected amount as zero"
    } else {
        "review the conflicting source data before retrying"
    }
}
