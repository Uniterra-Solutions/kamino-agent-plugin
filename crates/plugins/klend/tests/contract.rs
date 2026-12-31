//! Contract tests for the KLend plugin task machine.

use std::collections::{BTreeMap, VecDeque};

use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::PAGE_VERSION;
use uniclaviger_data::shapes::*;
use uniclaviger_klend::{
    AccountResponse, AccountScanQuery, KlendAccountSource, KlendTask, ScanPage,
};

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const NOW: i64 = 1_700_000_000_000;

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-contract", Network::MainnetBeta)
}

fn target() -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-contract".to_string()),
        scope: scope(),
        wallet: wallet(WALLET_A),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

struct ScriptedKlend {
    pages: VecDeque<ScanPage>,
    reserves: BTreeMap<String, ChainAccount>,
}

impl KlendAccountSource for ScriptedKlend {
    fn scan_program_accounts(&mut self, _query: &AccountScanQuery) -> ScanPage {
        self.pages.pop_front().expect("scripted scan page")
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        match self.reserves.get(address.as_str()) {
            Some(account) => AccountResponse::Found(account.clone()),
            None => AccountResponse::NotFound { context_slot: None },
        }
    }
}

struct EmptyKlend;

impl KlendAccountSource for EmptyKlend {
    fn scan_program_accounts(&mut self, _query: &AccountScanQuery) -> ScanPage {
        ScanPage::Page {
            accounts: Vec::new(),
            next_cursor: None,
            context_slot: Some(Slot(1000)),
        }
    }

    fn get_account(&mut self, _address: &AccountId) -> AccountResponse {
        AccountResponse::NotFound { context_slot: None }
    }
}

fn run_task(request: &KlendReadRequest, source: &mut dyn KlendAccountSource) -> ExternalEvidence {
    let mut task = KlendTask::new();
    let mut query = task.start(request);
    loop {
        let page = source.scan_program_accounts(&query);
        match task.accept_scan_page(page) {
            Some(next) => query = next,
            None => break,
        }
    }
    while let Some(query) = task.next_account_query() {
        let response = source.get_account(&query.address);
        task.accept_account(response);
    }
    task.finish()
}

#[test]
fn klend_task_contract_is_implementation_independent() {
    let request = KlendReadRequest {
        target: target(),
        program_id: AccountId::new("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD"),
    };
    let mut first_source = ScriptedKlend {
        pages: VecDeque::from([ScanPage::Page {
            accounts: Vec::new(),
            next_cursor: None,
            context_slot: Some(Slot(1000)),
        }]),
        reserves: BTreeMap::new(),
    };
    let first = run_task(&request, &mut first_source);
    let mut second_source = EmptyKlend;
    let second = run_task(&request, &mut second_source);
    assert_eq!(first.outcome, EvidenceOutcome::Complete);
    assert_eq!(second, first);
}
