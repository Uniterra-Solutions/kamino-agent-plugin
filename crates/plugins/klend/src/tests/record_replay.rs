//! Record-and-replay tests for the KLend plugin.

use std::collections::{BTreeMap, VecDeque};

use crate::layout::{
    OBLIGATION_DATA_LEN, OBLIGATION_DISCRIMINATOR, RESERVE_DATA_LEN, RESERVE_DISCRIMINATOR,
};
use crate::read::KlendTask;
use crate::rpc::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};
use uniclaviger_data::contracts::*;
use uniclaviger_data::positions::PAGE_VERSION;
use uniclaviger_data::shapes::*;

const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const MARKET: &str = "GgBaCs3NCBuZN12kCJgAW63ydqohFkHEdfdEXBPzLHq";
const MINT: &str = "2UukDWSi4KVjT1uW3gymVHT6fWipU8QmoAW5BfJ6uksK";
const RESERVE: &str = "2M63RiFcaBhnuEY26tPQJUw7ALwr67d3etXXd5wWSctG";
const OBLIGATION: &str = "g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT";
const PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const NOW: i64 = 1_700_000_000_000;

const OBL_LAST_UPDATE_SLOT: usize = 16;
const OBL_LAST_UPDATE_TIMESTAMP: usize = 28;
const OBL_LENDING_MARKET: usize = 32;
const OBL_OWNER: usize = 64;
const OBL_DEPOSITS: usize = 96;
const OBL_DEPOSIT_RESERVE: usize = 0;
const OBL_DEPOSIT_AMOUNT: usize = 32;

const RES_VERSION: usize = 8;
const RES_LAST_UPDATE_SLOT: usize = 16;
const RES_LAST_UPDATE_TIMESTAMP: usize = 28;
const RES_LENDING_MARKET: usize = 32;
const RES_MINT: usize = 128;
const RES_TOTAL_AVAILABLE: usize = 224;
const RES_BORROWED_SF: usize = 232;
const RES_MINT_DECIMALS: usize = 272;
const RES_CUMULATIVE_FACTOR: usize = 296;
const RES_PROTOCOL_FEES_SF: usize = 344;
const RES_REFERRER_FEES_SF: usize = 360;
const RES_PENDING_REFERRER_FEES_SF: usize = 376;
const RES_COLLATERAL_SUPPLY: usize = 2592;

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/../../../fixtures/positions/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path}: {error}"))
}

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn scope() -> Scope {
    Scope::new("config-replay", Network::MainnetBeta)
}

fn target() -> QueryTarget {
    QueryTarget {
        request_id: RequestId("req-replay".to_string()),
        scope: scope(),
        wallet: wallet(WALLET_A),
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(NOW),
        page_version: PageVersion::new(PAGE_VERSION),
    }
}

// ---------------------------------------------------------------------------
// KLend replay: recorded hand-calculated vector converted through task machine
// ---------------------------------------------------------------------------

fn write_u32(data: &mut [u8], offset: usize, value: u32) {
    data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn write_u64(data: &mut [u8], offset: usize, value: u64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_u128(data: &mut [u8], offset: usize, value: u128) {
    data[offset..offset + 16].copy_from_slice(&value.to_le_bytes());
}

fn write_pubkey(data: &mut [u8], offset: usize, address: &str) {
    let bytes = wallet(address).bytes();
    data[offset..offset + 32].copy_from_slice(&bytes);
}

fn factor_limbs(factor: u128) -> [u64; 4] {
    [factor as u64, (factor >> 64) as u64, 0, 0]
}

fn recorded_reserve() -> ChainAccount {
    let scale = 1_u128 << 60;
    let mut data = vec![0_u8; RESERVE_DATA_LEN];
    data[..8].copy_from_slice(&RESERVE_DISCRIMINATOR);
    write_u64(&mut data, RES_VERSION, 1);
    write_u64(&mut data, RES_LAST_UPDATE_SLOT, 1000);
    write_u32(&mut data, RES_LAST_UPDATE_TIMESTAMP, 1_700_000_000);
    write_pubkey(&mut data, RES_LENDING_MARKET, MARKET);
    write_pubkey(&mut data, RES_MINT, MINT);
    write_u64(&mut data, RES_TOTAL_AVAILABLE, 1_010_000);
    write_u128(&mut data, RES_BORROWED_SF, 250_000 * scale);
    write_u64(&mut data, RES_MINT_DECIMALS, 6);
    for (index, limb) in factor_limbs(scale).into_iter().enumerate() {
        write_u64(&mut data, RES_CUMULATIVE_FACTOR + index * 8, limb);
    }
    write_u128(&mut data, RES_PROTOCOL_FEES_SF, 4_000 * scale);
    write_u128(&mut data, RES_REFERRER_FEES_SF, 4_000 * scale);
    write_u128(&mut data, RES_PENDING_REFERRER_FEES_SF, 2_000 * scale);
    write_u64(&mut data, RES_COLLATERAL_SUPPLY, 1_000_000);
    ChainAccount {
        address: AccountId::new(RESERVE.to_string()),
        owner: AccountId::new(PROGRAM_ID.to_string()),
        data,
        slot: Some(Slot(1000)),
    }
}

fn recorded_obligation() -> ChainAccount {
    let mut data = vec![0_u8; OBLIGATION_DATA_LEN];
    data[..8].copy_from_slice(&OBLIGATION_DISCRIMINATOR);
    write_u64(&mut data, OBL_LAST_UPDATE_SLOT, 1000);
    write_u32(&mut data, OBL_LAST_UPDATE_TIMESTAMP, 1_700_000_000);
    write_pubkey(&mut data, OBL_LENDING_MARKET, MARKET);
    write_pubkey(&mut data, OBL_OWNER, WALLET_A);
    write_pubkey(&mut data, OBL_DEPOSITS + OBL_DEPOSIT_RESERVE, RESERVE);
    write_u64(&mut data, OBL_DEPOSITS + OBL_DEPOSIT_AMOUNT, 800_000);
    ChainAccount {
        address: AccountId::new(OBLIGATION.to_string()),
        owner: AccountId::new(PROGRAM_ID.to_string()),
        data,
        slot: Some(Slot(1000)),
    }
}

struct RecordedKlend {
    pages: VecDeque<ScanPage>,
    reserves: BTreeMap<String, ChainAccount>,
}

impl RecordedKlend {
    fn new() -> Self {
        Self {
            pages: VecDeque::from([ScanPage::Page {
                accounts: vec![recorded_obligation()],
                next_cursor: None,
                context_slot: Some(Slot(1000)),
            }]),
            reserves: BTreeMap::from([(RESERVE.to_string(), recorded_reserve())]),
        }
    }
}

impl KlendAccountSource for RecordedKlend {
    fn scan_program_accounts(&mut self, _query: &AccountScanQuery) -> ScanPage {
        self.pages.pop_front().expect("recorded page")
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        match self.reserves.get(address.as_str()) {
            Some(account) => AccountResponse::Found(account.clone()),
            None => AccountResponse::NotFound { context_slot: None },
        }
    }
}

fn run_recorded(
    request: &KlendReadRequest,
    source: &mut dyn KlendAccountSource,
) -> ExternalEvidence {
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
fn klend_replays_recorded_vector_and_keeps_evidence_identical() {
    let vectors = fixture("hand-calculated-vectors.json");
    assert!(vectors.contains("\"expected_raw_atoms\": \"1000000\""));
    assert!(vectors.contains("\"expected\": \"2.25\""));
    assert!(vectors.contains("\"expected\": \"0.000000001\""));

    let request = KlendReadRequest {
        target: target(),
        program_id: AccountId::new(PROGRAM_ID.to_string()),
    };
    let mut first_source = RecordedKlend::new();
    let first = run_recorded(&request, &mut first_source);
    assert_eq!(first.outcome, EvidenceOutcome::Complete);
    let quantity = first
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
        .expect("deposit quantity observation");
    assert_eq!(
        quantity.value,
        ObservationValue::Decimal(ExactDecimal::parse("1").unwrap())
    );

    let mut second_source = RecordedKlend::new();
    let replay = run_recorded(&request, &mut second_source);
    assert_eq!(replay, first);
}
