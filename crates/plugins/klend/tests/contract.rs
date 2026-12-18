//! Contract tests for the KLend plugin task machine.

use std::collections::{BTreeMap, VecDeque};

use kamino_agent_data::contracts::*;
use kamino_agent_data::positions::PAGE_VERSION;
use kamino_agent_data::shapes::*;
use kamino_agent_kernel::{MachineSpec, validate_machine};
use kamino_agent_plugin_klend::{
    AccountResponse, AccountScanQuery, KlendAccountSource, KlendTask, ScanPage, klend_read_flow,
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

fn assert_machine(name: &str, spec: &MachineSpec, path: &[&str], expected: &[&str]) {
    assert_eq!(spec.name, name);
    validate_machine(spec).unwrap_or_else(|error| panic!("{name} invalid: {error}"));
    let mut state = spec.initial;
    let mut visited = vec![state];
    for event in path {
        let transition = spec
            .transitions
            .iter()
            .find(|transition| transition.from == state && transition.event == *event)
            .unwrap_or_else(|| {
                panic!("{name}: no declared transition from {state} on event {event}")
            });
        state = transition.target;
        visited.push(state);
    }
    assert_eq!(visited, expected, "{name}: transition path mismatch");
}

#[test]
fn klend_task_machine_has_declared_transition_paths() {
    assert_machine(
        "klend_read_flow",
        &klend_read_flow::SPEC,
        &[
            "Accept",
            "ScanPage",
            "NextPage",
            "ScanComplete",
            "AccountReceived",
            "DecodeSucceeded",
            "ReserveLoaded",
            "ConversionDone",
            "Finalize",
            "ReachEvidence",
        ],
        &[
            "Accepted",
            "ScanningPages",
            "ScanningPages",
            "ScanningPages",
            "Decoding",
            "Decoding",
            "Validating",
            "Converting",
            "Validating",
            "Finalizing",
            "EvidenceComplete",
        ],
    );
    assert_machine(
        "klend_read_flow",
        &klend_read_flow::SPEC,
        &[
            "Accept",
            "ScanFailed",
            "AccountReceived",
            "DecodeFailed",
            "Finalize",
            "ReachUndecidable",
        ],
        &[
            "Accepted",
            "ScanningPages",
            "Decoding",
            "Decoding",
            "Validating",
            "Finalizing",
            "Undecidable",
        ],
    );
    assert_machine(
        "klend_read_flow",
        &klend_read_flow::SPEC,
        &[
            "Accept",
            "ScanPage",
            "CursorRepeated",
            "Finalize",
            "ReachDifferences",
        ],
        &[
            "Accepted",
            "ScanningPages",
            "ScanningPages",
            "Decoding",
            "Finalizing",
            "EvidenceWithDifferences",
        ],
    );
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
    let first = KlendTask::new(&mut first_source).run(&request);
    let mut second_source = EmptyKlend;
    let second = KlendTask::new(&mut second_source).run(&request);
    assert_eq!(first.terminal, klend_read_flow::State::EvidenceComplete);
    assert_eq!(first.result_class.terminal_state(), first.terminal);
    assert_eq!(first.evidence.outcome, EvidenceOutcome::Complete);
    assert_eq!(second.terminal, first.terminal);
    assert_eq!(second.result_class, first.result_class);
    assert_eq!(second.evidence, first.evidence);
}
