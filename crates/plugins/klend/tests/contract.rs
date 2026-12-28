//! Contract tests for the KLend plugin task machine.

use std::collections::{BTreeMap, VecDeque};

use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::PAGE_VERSION;
use kamino_agent_data::shapes::*;
use kamino_agent_plugin_klend::{
    AccountResponse, AccountScanQuery, KlendAccountSource, PositionPlannerTask, ScanPage,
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
    let first = PositionPlannerTask.read_query_evidence(&mut first_source, &request);
    let mut second_source = EmptyKlend;
    let second = PositionPlannerTask.read_query_evidence(&mut second_source, &request);
    assert_eq!(first.outcome, EvidenceOutcome::Complete);
    assert_eq!(second, first);
}
