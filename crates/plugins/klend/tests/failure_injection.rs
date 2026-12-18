//! Failure injection for the KLend plugin.

use std::collections::VecDeque;

use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::PAGE_VERSION;
use kamino_agent_data::shapes::*;
use kamino_agent_plugin_klend::{
    AccountResponse, AccountScanQuery, KlendAccountSource, KlendTask, ScanPage, klend_read_flow,
};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const NOW: i64 = 1_700_000_000_000;

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-failure", Network::MainnetBeta)
}

fn target() -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-failure".to_string()),
        scope: scope(),
        wallet: wallet(WALLET_A),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

struct ScriptedSource {
    pages: VecDeque<ScanPage>,
}

impl KlendAccountSource for ScriptedSource {
    fn scan_program_accounts(&mut self, _query: &AccountScanQuery) -> ScanPage {
        self.pages.pop_front().unwrap_or(ScanPage::Failed {
            reason: StopReason::SourceFailed,
            context_slot: None,
        })
    }

    fn get_account(&mut self, _address: &AccountId) -> AccountResponse {
        AccountResponse::NotFound { context_slot: None }
    }
}

fn klend_request() -> KlendReadRequest {
    KlendReadRequest {
        target: target(),
        program_id: AccountId::new(PROGRAM_ID),
    }
}

fn run_klend(page: ScanPage) -> kamino_agent_plugin_klend::KlendTaskOutcome {
    let mut source = ScriptedSource {
        pages: VecDeque::from([page]),
    };
    KlendTask::new(&mut source).run(&klend_request())
}

#[test]
fn klend_timeout_refusal_error_format_and_partial_success() {
    let timeout = run_klend(ScanPage::Failed {
        reason: StopReason::Timeout,
        context_slot: None,
    });
    assert_eq!(timeout.terminal, klend_read_flow::State::UnavailableTimeout);
    assert_eq!(timeout.result_class.terminal_state(), timeout.terminal);
    assert_eq!(timeout.evidence.outcome, EvidenceOutcome::TimedOut);

    let refusal = run_klend(ScanPage::Failed {
        reason: StopReason::Rejected,
        context_slot: None,
    });
    assert_eq!(refusal.terminal, klend_read_flow::State::Refused);
    assert_eq!(refusal.evidence.outcome, EvidenceOutcome::Rejected);

    let malformed = ChainAccount {
        address: AccountId::new("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT".to_string()),
        owner: AccountId::new(PROGRAM_ID.to_string()),
        data: vec![0_u8; 16],
        slot: None,
    };
    let error_format = run_klend(ScanPage::Page {
        accounts: vec![malformed],
        next_cursor: None,
        context_slot: Some(Slot(1000)),
    });
    assert_eq!(error_format.terminal, klend_read_flow::State::Undecidable);
    assert_eq!(error_format.evidence.outcome, EvidenceOutcome::Failed);
    assert!(
        error_format
            .evidence
            .issues
            .iter()
            .any(|issue| issue.code == IssueCode::DecodeFailure)
    );

    let partial = run_klend(ScanPage::Interrupted {
        accounts: Vec::new(),
        reason: StopReason::PaginationInterrupted,
        context_slot: None,
    });
    assert_eq!(
        partial.terminal,
        klend_read_flow::State::EvidenceWithDifferences
    );
    assert_eq!(
        partial.evidence.outcome,
        EvidenceOutcome::Partial(StopReason::PaginationInterrupted)
    );
    assert!(!partial.evidence.unexamined.is_empty());
}
