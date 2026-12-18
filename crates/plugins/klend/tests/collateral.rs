//! Public acceptance tests for T4 KLend obligation discovery, collateral
//! planning, quote rounding, fail-closed preconditions and simulation
//! error classification. All fixtures are public synthetic accounts.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::str::FromStr;

use base64::Engine;
use kamino_agent_data::shapes::{AccountId, ChainAccount, MintId, Network, Slot, WalletAddress};
use kamino_agent_data::write::*;
use kamino_agent_plugin_klend::{
    AccountResponse, AccountScanQuery, CollateralPlanContext, DepositPlanRequest,
    KlendAccountSource, KlendCollateralTask, KlendSimulationClassifier, ObligationDiscoveryRequest,
    ObligationTargetRequest, ReserveTargetRequest, ScanPage, SimulationFailure,
    WithdrawPlanRequest,
};
use solana_pubkey::Pubkey;

const PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const TOKEN_PROGRAM_BYTES: [u8; 32] = [
    6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237,
    95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
];

fn token_program() -> &'static str {
    static VALUE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    VALUE
        .get_or_init(|| Pubkey::new_from_array(TOKEN_PROGRAM_BYTES).to_string())
        .as_str()
}
const COMPUTE_BUDGET: &str = "ComputeBudget111111111111111111111111111111";
const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";
const SYSVAR_INSTRUCTIONS: &str = "Sysvar1nstructions1111111111111111111111111";
const FARMS_PROGRAM: &str = "FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr";
const WALLET_CV4: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const WALLET_NO_OB: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";
const MARKET_7U3: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const MARKET_BTU: &str = "Btu8835QDYgdTnMJJBSidbfQhrZzryZbMhCpty6h6Xdk";
const OBLIGATION_7U3: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const OBLIGATION_BTU: &str = "2CepNy1SYr4eVAryUB8ReMoWTRMH6jCQX2EhpbhEBZpw";
const RESERVE_7U3: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";
const RESERVE_7U3_BORROW: &str = "37Jk2zkz23vkAYBT66HM2gaqJuNg2nYLsCreQAVt5MWK";
const RESERVE_BTU: &str = "5rvXFUUZp1JsJ3bhJUYwWC2bEzo6WEnmAXZ9vnku9dDR";
const USDC_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const SLOT: u64 = 483_058_428;
const NOW_TS: u64 = 1_700_000_000;
const SCALE_SF: u128 = 1u128 << 60;

// ------------------------- minimal fixture JSON reader -------------------------

#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    fn get(&self, key: &str) -> &Json {
        match self {
            Json::Obj(map) => map.get(key).unwrap_or_else(|| panic!("missing key {key}")),
            _ => panic!("not an object when reading {key}"),
        }
    }
    fn as_str(&self) -> &str {
        match self {
            Json::Str(text) => text,
            _ => panic!("not a string: {self:?}"),
        }
    }
    fn as_u64(&self) -> u64 {
        match self {
            Json::Number(text) | Json::Str(text) => text.parse().unwrap(),
            _ => panic!("not a number: {self:?}"),
        }
    }
    fn as_bool(&self) -> bool {
        match self {
            Json::Bool(value) => *value,
            _ => panic!("not a bool: {self:?}"),
        }
    }
    fn as_arr(&self) -> &[Json] {
        match self {
            Json::Arr(items) => items,
            _ => panic!("not an array: {self:?}"),
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn parse(text: &'a str) -> Json {
        let mut parser = Self {
            bytes: text.as_bytes(),
            pos: 0,
        };
        let value = parser.value();
        parser.skip_ws();
        assert!(parser.pos == parser.bytes.len());
        value
    }
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }
    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(byte) if byte.is_ascii_whitespace()) {
            self.pos += 1;
        }
    }
    fn expect(&mut self, byte: u8) {
        assert_eq!(self.peek(), Some(byte), "unexpected JSON at {}", self.pos);
        self.pos += 1;
    }
    fn value(&mut self) -> Json {
        self.skip_ws();
        match self.peek().unwrap() {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => Json::Str(self.string()),
            b't' => {
                self.literal("true");
                Json::Bool(true)
            }
            b'f' => {
                self.literal("false");
                Json::Bool(false)
            }
            b'n' => {
                self.literal("null");
                Json::Null
            }
            _ => self.number(),
        }
    }
    fn literal(&mut self, value: &str) {
        assert_eq!(
            &self.bytes[self.pos..self.pos + value.len()],
            value.as_bytes()
        );
        self.pos += value.len();
    }
    fn number(&mut self) -> Json {
        let start = self.pos;
        while matches!(self.peek(), Some(b) if b == b'-' || b.is_ascii_digit()) {
            self.pos += 1;
        }
        Json::Number(
            std::str::from_utf8(&self.bytes[start..self.pos])
                .unwrap()
                .to_string(),
        )
    }
    fn string(&mut self) -> String {
        self.expect(b'"');
        let mut text = String::new();
        loop {
            let byte = self.peek().unwrap();
            self.pos += 1;
            match byte {
                b'"' => return text,
                b'\\' => {
                    let escape = self.peek().unwrap();
                    self.pos += 1;
                    match escape {
                        b'"' => text.push('"'),
                        b'\\' => text.push('\\'),
                        b'/' => text.push('/'),
                        b'n' => text.push('\n'),
                        b'r' => text.push('\r'),
                        b't' => text.push('\t'),
                        b'u' => {
                            let hex =
                                std::str::from_utf8(&self.bytes[self.pos..self.pos + 4]).unwrap();
                            self.pos += 4;
                            let code = u32::from_str_radix(hex, 16).unwrap();
                            text.push(char::from_u32(code).unwrap());
                        }
                        _ => text.push(char::from(escape)),
                    }
                }
                other => text.push(char::from(other)),
            }
        }
    }
    fn object(&mut self) -> Json {
        self.expect(b'{');
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Json::Obj(map);
        }
        loop {
            self.skip_ws();
            let key = self.string();
            self.skip_ws();
            self.expect(b':');
            let value = self.value();
            map.insert(key, value);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Json::Obj(map);
                }
                _ => panic!("bad JSON object"),
            }
        }
    }
    fn array(&mut self) -> Json {
        self.expect(b'[');
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Json::Arr(items);
        }
        loop {
            items.push(self.value());
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Json::Arr(items);
                }
                _ => panic!("bad JSON array"),
            }
        }
    }
}

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/klend/collateral")
}

fn fixture_json(name: &str) -> Json {
    let path = fixture_dir().join(name);
    let text = fs::read_to_string(&path).unwrap_or_else(|error| panic!("read {path:?}: {error}"));
    JsonParser::parse(&text)
}

fn decode_b64(text: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .expect("valid fixture base64")
}

fn fixture_accounts(name: &str) -> BTreeMap<String, ChainAccount> {
    let json = fixture_json(name);
    let mut accounts = BTreeMap::new();
    for item in json.get("accounts").as_arr() {
        let address = item.get("address").as_str().to_string();
        let account = ChainAccount {
            address: AccountId::new(address.clone()),
            owner: AccountId::new(item.get("owner").as_str()),
            data: decode_b64(item.get("data_base64").as_str()),
            slot: Some(Slot(item.get("slot").as_u64())),
        };
        accounts.insert(address, account);
    }
    accounts
}

fn parse_pk(text: &str) -> Pubkey {
    Pubkey::from_str(text).unwrap()
}

fn json_pubkey(value: &Json) -> Pubkey {
    let items = value.as_arr();
    assert_eq!(items.len(), 32, "public key must be a 32-byte array");
    let mut bytes = [0u8; 32];
    for (slot, item) in bytes.iter_mut().zip(items) {
        let number = item.as_u64();
        *slot = u8::try_from(number).unwrap_or_else(|_| panic!("byte out of range: {number}"));
    }
    Pubkey::new_from_array(bytes)
}

fn key_bytes(text: &str) -> [u8; 32] {
    parse_pk(text).to_bytes()
}

fn write_u64(data: &mut [u8], offset: usize, value: u64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_i64(data: &mut [u8], offset: usize, value: i64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_pubkey(data: &mut [u8], offset: usize, address: &str) {
    data[offset..offset + 32].copy_from_slice(&key_bytes(address));
}

fn write_u128(data: &mut [u8], offset: usize, value: u128) {
    data[offset..offset + 16].copy_from_slice(&value.to_le_bytes());
}

// ------------------------- scripted source -------------------------

struct ScriptedSource {
    pages: VecDeque<ScanPage>,
    accounts: BTreeMap<String, AccountResponse>,
}

impl ScriptedSource {
    fn from_accounts(accounts: BTreeMap<String, ChainAccount>) -> Self {
        Self {
            pages: VecDeque::new(),
            accounts: accounts
                .into_iter()
                .map(|(address, account)| (address, AccountResponse::Found(account)))
                .collect(),
        }
    }
    fn with_page(mut self, page: ScanPage) -> Self {
        self.pages.push_back(page);
        self
    }
    fn with_account(mut self, account: ChainAccount) -> Self {
        self.accounts.insert(
            account.address.as_str().to_string(),
            AccountResponse::Found(account),
        );
        self
    }
}

impl KlendAccountSource for ScriptedSource {
    fn scan_program_accounts(&mut self, _query: &AccountScanQuery) -> ScanPage {
        self.pages.pop_front().unwrap_or(ScanPage::Failed {
            reason: kamino_agent_data::contracts::StopReason::SourceFailed,
            context_slot: None,
        })
    }
    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        self.accounts
            .get(address.as_str())
            .cloned()
            .unwrap_or(AccountResponse::NotFound { context_slot: None })
    }
}

// ------------------------- builders -------------------------

fn wallet(text: &str) -> WalletAddress {
    WalletAddress::parse(text).unwrap()
}

fn context() -> CollateralPlanContext {
    CollateralPlanContext {
        program_id: AccountId::new(PROGRAM),
        wallet_sol_balance: Some(10_000_000_000),
        user_metadata_rent: Some(RentEstimate::new(1_000_000, 1_032, Slot(SLOT)).unwrap()),
        obligation_rent: Some(RentEstimate::new(2_500_000, 3_344, Slot(SLOT)).unwrap()),
        ata_rent: Some(RentEstimate::new(2_039_280, 165, Slot(SLOT)).unwrap()),
        lookup_table_addresses: Vec::new(),
        lookup_table_accounts: Vec::new(),
        current_timestamp: Some(NOW_TS),
    }
}

#[allow(clippy::too_many_arguments)]
fn intent(
    operation: WriteOperation,
    market: &str,
    obligation: &str,
    resolution: ObligationResolution,
    reserve: &str,
    amount: AmountSpec,
    min_bounds: u64,
    max_bounds: u64,
) -> WriteIntent {
    WriteIntent::new(
        operation,
        Network::MainnetBeta,
        wallet(WALLET_CV4),
        AccountId::new(market),
        AccountId::new(obligation),
        resolution,
        AccountId::new(reserve),
        MintId(USDC_MINT.to_string()),
        amount,
        FeeBound::new(5_000).unwrap(),
        RentBound::new(10_000_000).unwrap(),
        QuoteBounds::new(min_bounds, max_bounds).unwrap(),
        PolicyVersion(1),
        "nonce-1".to_string(),
    )
    .unwrap()
}

fn deposit_request_existing() -> DepositPlanRequest {
    DepositPlanRequest {
        intent: intent(
            WriteOperation::DepositCollateral,
            MARKET_7U3,
            OBLIGATION_7U3,
            ObligationResolution::use_existing(AccountId::new(OBLIGATION_7U3)).unwrap(),
            RESERVE_7U3,
            AmountSpec::liquidity_base_units(1_000_001).unwrap(),
            1_000_000,
            1_000_000,
        ),
        context: context(),
    }
}

fn discover_request(
    operation: WriteOperation,
    market: &str,
    requested: Option<&str>,
) -> ObligationDiscoveryRequest {
    ObligationDiscoveryRequest {
        program_id: AccountId::new(PROGRAM),
        wallet: wallet(WALLET_CV4),
        market: AccountId::new(market),
        operation,
        requested_obligation: requested.map(AccountId::new),
    }
}

fn meta_pubkeys(instruction: &InstructionPlan) -> Vec<String> {
    instruction
        .accounts()
        .iter()
        .map(|meta| meta.address().as_str().to_string())
        .collect()
}

fn derive_lma(market: &str) -> String {
    Pubkey::find_program_address(&[b"lma", parse_pk(market).as_ref()], &parse_pk(PROGRAM))
        .0
        .to_string()
}

fn derive_reserve_pdas_current(reserve: &str) -> (String, String, String, String) {
    let program = parse_pk(PROGRAM);
    let key = parse_pk(reserve);
    let derive = |seed: &[u8]| {
        Pubkey::find_program_address(&[seed, key.as_ref()], &program)
            .0
            .to_string()
    };
    (
        derive(b"reserve_liq_supply"),
        derive(b"fee_receiver"),
        derive(b"reserve_coll_mint"),
        derive(b"reserve_coll_supply"),
    )
}

fn derive_reserve_pdas_legacy(market: &str, mint: &str) -> (String, String, String, String) {
    let program = parse_pk(PROGRAM);
    let market = parse_pk(market);
    let mint = parse_pk(mint);
    let derive = |seed: &[u8]| {
        Pubkey::find_program_address(&[seed, market.as_ref(), mint.as_ref()], &program)
            .0
            .to_string()
    };
    (
        derive(b"reserve_liq_supply"),
        derive(b"fee_receiver"),
        derive(b"reserve_coll_mint"),
        derive(b"reserve_coll_supply"),
    )
}

fn derive_ata(owner: &str, token_program: &str, mint: &str) -> String {
    let ata_program = parse_pk(ATA_PROGRAM);
    let owner = parse_pk(owner);
    let token_program = parse_pk(token_program);
    let mint = parse_pk(mint);
    Pubkey::find_program_address(
        &[owner.as_ref(), token_program.as_ref(), mint.as_ref()],
        &ata_program,
    )
    .0
    .to_string()
}

fn token_account_data(mint: &str, owner: &str, amount: u64) -> Vec<u8> {
    let mut data = vec![0u8; 165];
    write_pubkey(&mut data, 0, mint);
    write_pubkey(&mut data, 32, owner);
    write_u64(&mut data, 64, amount);
    data
}

fn scan_page(accounts: Vec<ChainAccount>) -> ScanPage {
    ScanPage::Page {
        accounts,
        next_cursor: None,
        context_slot: Some(Slot(SLOT)),
    }
}

// ------------------------- discovery tests -------------------------

#[test]
fn discovery_resolves_zero_one_multiple_and_failures_without_guessing() {
    // Existing sample wallet: each market has exactly one obligation.
    let world = fixture_accounts("existing-7u3.json");
    let market = world.get(MARKET_7U3).unwrap().clone();
    let obligation = world.get(OBLIGATION_7U3).unwrap().clone();
    let reserve = world.get(RESERVE_7U3).unwrap().clone();
    let borrow = world.get(RESERVE_7U3_BORROW).unwrap().clone();
    let token = world
        .get(&derive_ata(WALLET_CV4, token_program(), USDC_MINT))
        .unwrap()
        .clone();
    let build_source = || {
        ScriptedSource::from_accounts(BTreeMap::from([
            (MARKET_7U3.to_string(), market.clone()),
            (RESERVE_7U3.to_string(), reserve.clone()),
            (RESERVE_7U3_BORROW.to_string(), borrow.clone()),
            (
                derive_ata(WALLET_CV4, token_program(), USDC_MINT),
                token.clone(),
            ),
        ]))
    };

    let mut source = build_source().with_page(scan_page(vec![obligation.clone()]));
    let resolution = KlendCollateralTask::new(&mut source)
        .discover_obligations(&discover_request(
            WriteOperation::DepositCollateral,
            MARKET_7U3,
            None,
        ))
        .unwrap();
    assert_eq!(
        resolution,
        ObligationResolution::UseExisting {
            address: AccountId::new(OBLIGATION_7U3)
        }
    );

    // Existing Btu market has one obligation with no borrows.
    let btu = fixture_accounts("existing-btu.json");
    let mut source = ScriptedSource::from_accounts(BTreeMap::from([
        (MARKET_BTU.to_string(), btu.get(MARKET_BTU).unwrap().clone()),
        (
            OBLIGATION_BTU.to_string(),
            btu.get(OBLIGATION_BTU).unwrap().clone(),
        ),
    ]))
    .with_page(scan_page(vec![btu.get(OBLIGATION_BTU).unwrap().clone()]));
    let resolution = KlendCollateralTask::new(&mut source)
        .discover_obligations(&ObligationDiscoveryRequest {
            program_id: AccountId::new(PROGRAM),
            wallet: wallet(WALLET_CV4),
            market: AccountId::new(MARKET_BTU),
            operation: WriteOperation::WithdrawCollateral,
            requested_obligation: None,
        })
        .unwrap();
    assert_eq!(
        resolution,
        ObligationResolution::UseExisting {
            address: AccountId::new(OBLIGATION_BTU)
        }
    );

    // Multiple obligations in a market require --obligation.
    let mut second = obligation.clone();
    second.address = AccountId::new("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT");
    let mut source = build_source().with_page(scan_page(vec![obligation.clone(), second]));
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .discover_obligations(&discover_request(
                WriteOperation::DepositCollateral,
                MARKET_7U3,
                None
            ))
            .unwrap_err(),
        WriteErrorCode::MultipleObligationsInMarket
    );

    // Incomplete scan variants never count as zero obligations.
    for page in [
        ScanPage::Failed {
            reason: kamino_agent_data::contracts::StopReason::Timeout,
            context_slot: Some(Slot(SLOT)),
        },
        ScanPage::Interrupted {
            accounts: Vec::new(),
            reason: kamino_agent_data::contracts::StopReason::PaginationInterrupted,
            context_slot: Some(Slot(SLOT)),
        },
        ScanPage::Page {
            accounts: Vec::new(),
            next_cursor: None,
            context_slot: None,
        },
        ScanPage::Page {
            accounts: Vec::new(),
            next_cursor: Some("cursor-1".to_string()),
            context_slot: Some(Slot(SLOT)),
        },
    ] {
        let mut source = build_source().with_page(page);
        assert_eq!(
            KlendCollateralTask::new(&mut source)
                .discover_obligations(&discover_request(
                    WriteOperation::DepositCollateral,
                    MARKET_7U3,
                    None
                ))
                .unwrap_err(),
            WriteErrorCode::ObligationDiscoveryIncomplete
        );
    }

    // A malformed scanned account also makes discovery incomplete.
    let mut malformed = obligation.clone();
    malformed.data = vec![0u8; 16];
    malformed.address = AccountId::new("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT");
    let mut source = build_source().with_page(scan_page(vec![malformed]));
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .discover_obligations(&discover_request(
                WriteOperation::DepositCollateral,
                MARKET_7U3,
                None
            ))
            .unwrap_err(),
        WriteErrorCode::ObligationDiscoveryIncomplete
    );

    // --obligation must exist, belong to the wallet and the market.
    let mut source = build_source();
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .discover_obligations(&discover_request(
                WriteOperation::DepositCollateral,
                MARKET_7U3,
                Some("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT")
            ))
            .unwrap_err(),
        WriteErrorCode::ObligationNotFound
    );
    let mut other_owner = obligation.clone();
    write_pubkey(&mut other_owner.data, 64, WALLET_NO_OB);
    let mut source = build_source().with_account(other_owner.clone());
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .discover_obligations(&discover_request(
                WriteOperation::DepositCollateral,
                MARKET_7U3,
                Some(OBLIGATION_7U3)
            ))
            .unwrap_err(),
        WriteErrorCode::ObligationOwnerMismatch
    );
    let mut other_market = obligation.clone();
    write_pubkey(&mut other_market.data, 32, MARKET_BTU);
    let mut source = build_source().with_account(other_market);
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .discover_obligations(&discover_request(
                WriteOperation::DepositCollateral,
                MARKET_7U3,
                Some(OBLIGATION_7U3)
            ))
            .unwrap_err(),
        WriteErrorCode::ObligationMarketMismatch
    );

    // Withdraw with zero obligations refuses and never creates one.
    let mut source = build_source().with_page(scan_page(Vec::new()));
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .discover_obligations(&discover_request(
                WriteOperation::WithdrawCollateral,
                MARKET_7U3,
                None
            ))
            .unwrap_err(),
        WriteErrorCode::ObligationInitUnsupportedForWithdraw
    );

    // Missing market fails closed before any scan.
    let mut source = ScriptedSource::from_accounts(BTreeMap::new());
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .discover_obligations(&discover_request(
                WriteOperation::DepositCollateral,
                MARKET_7U3,
                None
            ))
            .unwrap_err(),
        WriteErrorCode::ContractViolation
    );
}

#[test]
fn discovery_zero_obligations_plans_vanilla_pda_and_metadata_decision() {
    let world = fixture_accounts("no-obligation-7u3.json");
    let mut source = ScriptedSource::from_accounts(world.clone()).with_page(scan_page(Vec::new()));
    let resolution = KlendCollateralTask::new(&mut source)
        .discover_obligations(&ObligationDiscoveryRequest {
            program_id: AccountId::new(PROGRAM),
            wallet: wallet(WALLET_NO_OB),
            market: AccountId::new(MARKET_7U3),
            operation: WriteOperation::DepositCollateral,
            requested_obligation: None,
        })
        .unwrap();
    let json = fixture_json("no-obligation-7u3.json");
    let expected_pda = json.get("expected_vanilla_obligation_pda").as_str();
    assert_eq!(
        resolution,
        ObligationResolution::CreateNew {
            pda: AccountId::new(expected_pda),
            tag: 0,
            id: 0,
            create_user_metadata: true,
        }
    );

    // Existing valid metadata means initUserMetadata is not required.
    let metadata_json = fixture_json("user-metadata.json");
    let metadata_account = ChainAccount {
        address: AccountId::new(metadata_json.get("address").as_str()),
        owner: AccountId::new(metadata_json.get("owner").as_str()),
        data: decode_b64(metadata_json.get("data_base64").as_str()),
        slot: Some(Slot(SLOT)),
    };
    let mut source = ScriptedSource::from_accounts(world.clone())
        .with_account(metadata_account.clone())
        .with_page(scan_page(Vec::new()));
    let resolution = KlendCollateralTask::new(&mut source)
        .discover_obligations(&ObligationDiscoveryRequest {
            program_id: AccountId::new(PROGRAM),
            wallet: wallet(WALLET_NO_OB),
            market: AccountId::new(MARKET_7U3),
            operation: WriteOperation::DepositCollateral,
            requested_obligation: None,
        })
        .unwrap();
    assert_eq!(
        resolution,
        ObligationResolution::CreateNew {
            pda: AccountId::new(expected_pda),
            tag: 0,
            id: 0,
            create_user_metadata: false,
        }
    );

    // Corrupted metadata fails closed.
    let mut corrupt = metadata_account.clone();
    corrupt.data[0] ^= 0xff;
    let mut source = ScriptedSource::from_accounts(world.clone())
        .with_account(corrupt)
        .with_page(scan_page(Vec::new()));
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .discover_obligations(&ObligationDiscoveryRequest {
                program_id: AccountId::new(PROGRAM),
                wallet: wallet(WALLET_NO_OB),
                market: AccountId::new(MARKET_7U3),
                operation: WriteOperation::DepositCollateral,
                requested_obligation: None,
            })
            .unwrap_err(),
        WriteErrorCode::UserMetadataInvalid
    );

    // Occupied Vanilla PDA fails closed.
    let mut occupied = ChainAccount {
        address: AccountId::new(expected_pda),
        owner: AccountId::new(PROGRAM),
        data: vec![1u8; 16],
        slot: Some(Slot(SLOT)),
    };
    occupied.slot = Some(Slot(SLOT));
    let mut source = ScriptedSource::from_accounts(world)
        .with_account(occupied)
        .with_page(scan_page(Vec::new()));
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .discover_obligations(&ObligationDiscoveryRequest {
                program_id: AccountId::new(PROGRAM),
                wallet: wallet(WALLET_NO_OB),
                market: AccountId::new(MARKET_7U3),
                operation: WriteOperation::DepositCollateral,
                requested_obligation: None,
            })
            .unwrap_err(),
        WriteErrorCode::ObligationPdaOccupied
    );
}

// ------------------------- plan tests -------------------------

#[test]
fn existing_deposit_plan_has_canonical_instructions_accounts_and_quote() {
    let world = fixture_accounts("existing-7u3.json");
    let mut source = ScriptedSource::from_accounts(world);
    let plan = KlendCollateralTask::new(&mut source)
        .plan_deposit(&deposit_request_existing())
        .unwrap();

    assert_eq!(plan.compute_unit_limit(), 1_000_000);
    assert!(plan.lookup_table_addresses().is_empty());
    assert_eq!(plan.instructions().len(), 5);
    assert!(!plan.requires_ata_creation());
    assert!(plan.rent_estimates().is_empty());
    let kinds: Vec<InstructionKind> = plan
        .instructions()
        .iter()
        .map(InstructionPlan::kind)
        .collect();
    assert_eq!(
        kinds,
        vec![
            InstructionKind::ComputeBudget,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshObligation,
            InstructionKind::DepositCollateralV2,
        ]
    );
    assert!(
        plan.instructions()
            .iter()
            .all(
                |instruction| instruction.kind() != InstructionKind::InitUserMetadata
                    && instruction.kind() != InstructionKind::InitObligation
            )
    );

    // ComputeBudget: program id and 1,000,000 CU data.
    let compute = &plan.instructions()[0];
    assert_eq!(compute.program_id().as_str(), COMPUTE_BUDGET);
    assert_eq!(compute.data(), &[2, 0x40, 0x42, 0x0f, 0x00]);

    // Refresh order: borrow reserve (other) first, then target reserve.
    let refresh_borrow = &plan.instructions()[1];
    assert_eq!(refresh_borrow.program_id().as_str(), PROGRAM);
    assert_eq!(refresh_borrow.data(), &[2, 218, 138, 235, 79, 201, 25, 102]);
    let borrow_accounts = meta_pubkeys(refresh_borrow);
    assert_eq!(borrow_accounts[0], RESERVE_7U3_BORROW);
    assert!(refresh_borrow.accounts()[0].is_writable());
    assert_eq!(borrow_accounts[1], MARKET_7U3);
    assert_eq!(borrow_accounts[2], PROGRAM); // pyth placeholder
    assert_eq!(
        borrow_accounts[5],
        "3NJYftD5sjVfxSnUdZ1wVML8f3aD6wFNTJ4vaQJ8g4sX"
    );

    let refresh_target = &plan.instructions()[2];
    let target_accounts = meta_pubkeys(refresh_target);
    assert_eq!(target_accounts[0], RESERVE_7U3);
    assert_eq!(target_accounts[1], MARKET_7U3);
    assert_eq!(
        target_accounts[2],
        "H6ARHf6YXhGYeQfUzQNGk6rDNnLBQKrenN712K4AQJEG"
    );

    // Refresh obligation: market, obligation, deposit reserve, borrow reserve.
    let refresh_obligation = &plan.instructions()[3];
    assert_eq!(
        refresh_obligation.data(),
        &[33, 132, 147, 228, 151, 192, 72, 89]
    );
    assert_eq!(
        meta_pubkeys(refresh_obligation),
        vec![MARKET_7U3, OBLIGATION_7U3, RESERVE_7U3, RESERVE_7U3_BORROW]
    );
    assert!(refresh_obligation.accounts()[2].is_writable());
    assert!(refresh_obligation.accounts()[3].is_writable());

    // Main V2 deposit instruction.
    let main = &plan.instructions()[4];
    assert_eq!(main.program_id().as_str(), PROGRAM);
    assert_eq!(
        main.data(),
        &[
            216, 224, 191, 27, 204, 151, 102, 175, // discriminator
            0x40, 0x42, 0x0f, 0x00, 0x00, 0x00, 0x00, 0x00 // 1_000_000
        ]
    );
    let accounts = meta_pubkeys(main);
    let (supply_vault, _fee_vault, collateral_mint, collateral_supply) =
        derive_reserve_pdas_legacy(MARKET_7U3, USDC_MINT);
    let source_ata = derive_ata(WALLET_CV4, token_program(), USDC_MINT);
    assert_eq!(
        accounts,
        vec![
            WALLET_CV4.to_string(),
            OBLIGATION_7U3.to_string(),
            MARKET_7U3.to_string(),
            derive_lma(MARKET_7U3),
            RESERVE_7U3.to_string(),
            USDC_MINT.to_string(),
            supply_vault,
            collateral_mint,
            collateral_supply,
            source_ata,
            PROGRAM.to_string(),
            token_program().to_string(),
            token_program().to_string(),
            SYSVAR_INSTRUCTIONS.to_string(),
            PROGRAM.to_string(),
            PROGRAM.to_string(),
            FARMS_PROGRAM.to_string(),
        ]
    );
    assert!(main.accounts()[0].is_signer() && main.accounts()[0].is_writable());
    assert!(main.accounts()[1].is_writable());
    assert!(!main.accounts()[2].is_writable());
    assert!(!main.accounts()[10].is_writable());
    assert!(!main.accounts()[14].is_writable());
    assert!(!main.accounts()[15].is_writable());

    let quote = plan.quote();
    assert_eq!(
        quote,
        &CollateralQuote::deposit(1_000_001, 1_000_000, 333_333, 6, 6, 1_000_000, 1_000_000)
            .unwrap()
    );
    match quote {
        CollateralQuote::Deposit {
            requested_liquidity,
            actual_liquidity,
            minted_collateral,
            ..
        } => {
            assert_eq!(*requested_liquidity - *actual_liquidity, 1); // dust
            assert_eq!(*actual_liquidity, 1_000_000);
            assert_eq!(*minted_collateral, 333_333);
        }
        _ => panic!("deposit quote expected"),
    }
    assert_eq!(
        plan.obligation_resolution(),
        &ObligationResolution::UseExisting {
            address: AccountId::new(OBLIGATION_7U3)
        }
    );
    assert_eq!(plan.fee_bound().max_lamports(), 5_000);
}

#[test]
fn existing_btu_deposit_and_read_target_work_without_borrows() {
    let world = fixture_accounts("existing-btu.json");
    let mut source = ScriptedSource::from_accounts(world);
    let target = KlendCollateralTask::new(&mut source)
        .read_obligation_target(&ObligationTargetRequest {
            program_id: AccountId::new(PROGRAM),
            wallet: wallet(WALLET_CV4),
            market: AccountId::new(MARKET_BTU),
            obligation: AccountId::new(OBLIGATION_BTU),
        })
        .unwrap();
    assert_eq!(target.address().as_str(), OBLIGATION_BTU);
    assert_eq!(target.market().as_str(), MARKET_BTU);
    assert_eq!(target.owner().as_str(), WALLET_CV4);
    assert_eq!(target.deposits().len(), 1);
    assert_eq!(target.deposits()[0].deposited_collateral(), 1_080_000_000);
    assert!(target.borrows().is_empty());
    assert!(target.referrer().is_none());

    let plan = KlendCollateralTask::new(&mut source)
        .plan_deposit(&DepositPlanRequest {
            intent: intent(
                WriteOperation::DepositCollateral,
                MARKET_BTU,
                OBLIGATION_BTU,
                ObligationResolution::use_existing(AccountId::new(OBLIGATION_BTU)).unwrap(),
                RESERVE_BTU,
                AmountSpec::liquidity_base_units(1_000_000).unwrap(),
                1_000_000,
                1_000_000,
            ),
            context: context(),
        })
        .unwrap();
    // No borrows: only target reserve in obligation, so [ComputeBudget, Refresh, RefreshObligation, Deposit].
    let kinds: Vec<InstructionKind> = plan
        .instructions()
        .iter()
        .map(InstructionPlan::kind)
        .collect();
    assert_eq!(
        kinds,
        vec![
            InstructionKind::ComputeBudget,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshObligation,
            InstructionKind::DepositCollateralV2,
        ]
    );
    assert_eq!(
        plan.quote(),
        &CollateralQuote::deposit(1_000_000, 1_000_000, 800_000, 6, 6, 1_000_000, 1_000_000)
            .unwrap()
    );
}

#[test]
fn create_obligation_plan_is_single_atomic_transaction_with_rent_and_pda() {
    let world = fixture_accounts("no-obligation-7u3.json");
    let json = fixture_json("no-obligation-7u3.json");
    let pda = json.get("expected_vanilla_obligation_pda").as_str();
    let meta_pda = json.get("expected_user_metadata_pda").as_str();
    let request = DepositPlanRequest {
        intent: WriteIntent::new(
            WriteOperation::DepositCollateral,
            Network::MainnetBeta,
            wallet(WALLET_NO_OB),
            AccountId::new(MARKET_7U3),
            AccountId::new(pda),
            ObligationResolution::create_new_vanilla(AccountId::new(pda), true).unwrap(),
            AccountId::new(RESERVE_7U3),
            MintId(USDC_MINT.to_string()),
            AmountSpec::liquidity_base_units(1_000_001).unwrap(),
            FeeBound::new(5_000).unwrap(),
            RentBound::new(10_000_000).unwrap(),
            QuoteBounds::new(1_000_000, 1_000_000).unwrap(),
            PolicyVersion(1),
            "nonce-create".to_string(),
        )
        .unwrap(),
        context: context(),
    };
    let mut source = ScriptedSource::from_accounts(world.clone());
    let plan = KlendCollateralTask::new(&mut source)
        .plan_deposit(&request)
        .unwrap();
    let kinds: Vec<InstructionKind> = plan
        .instructions()
        .iter()
        .map(InstructionPlan::kind)
        .collect();
    assert_eq!(
        kinds,
        vec![
            InstructionKind::ComputeBudget,
            InstructionKind::InitUserMetadata,
            InstructionKind::InitObligation,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshObligation,
            InstructionKind::DepositCollateralV2,
        ]
    );
    assert_eq!(plan.rent_estimates().len(), 2);
    assert_eq!(plan.rent_estimates()[0].bytes(), 1_032);
    assert_eq!(plan.rent_estimates()[0].lamports(), 1_000_000);
    assert_eq!(plan.rent_estimates()[1].bytes(), 3_344);
    assert_eq!(plan.rent_estimates()[1].lamports(), 2_500_000);
    assert_eq!(
        plan.rent_estimates()
            .iter()
            .map(RentEstimate::lamports)
            .sum::<u64>(),
        3_500_000
    );
    assert_eq!(
        plan.obligation_resolution(),
        &ObligationResolution::CreateNew {
            pda: AccountId::new(pda),
            tag: 0,
            id: 0,
            create_user_metadata: true,
        }
    );

    // initUserMetadata accounts and args user_lookup_table = default.
    let init_meta = &plan.instructions()[1];
    assert_eq!(
        meta_pubkeys(init_meta),
        vec![
            WALLET_NO_OB.to_string(),
            WALLET_NO_OB.to_string(),
            meta_pda.to_string(),
            PROGRAM.to_string(),
            "SysvarRent111111111111111111111111111111111".to_string(),
            SYSTEM_PROGRAM.to_string(),
        ]
    );
    assert_eq!(init_meta.data().len(), 40);
    assert_eq!(init_meta.data()[..8], [117, 169, 176, 69, 197, 23, 15, 162]);
    assert!(init_meta.data()[8..].iter().all(|byte| *byte == 0));
    assert!(init_meta.accounts()[2].is_writable());

    // initObligation accounts and args tag=0, id=0.
    let init_ob = &plan.instructions()[2];
    assert_eq!(
        meta_pubkeys(init_ob),
        vec![
            WALLET_NO_OB.to_string(),
            WALLET_NO_OB.to_string(),
            pda.to_string(),
            MARKET_7U3.to_string(),
            SYSTEM_PROGRAM.to_string(),
            SYSTEM_PROGRAM.to_string(),
            meta_pda.to_string(),
            "SysvarRent111111111111111111111111111111111".to_string(),
            SYSTEM_PROGRAM.to_string(),
        ]
    );
    assert_eq!(init_ob.data(), &[251, 10, 231, 76, 27, 11, 159, 96, 0, 0]);
    assert!(init_ob.accounts()[2].is_writable());

    // refreshObligation for create path has empty remaining accounts.
    let refresh_ob = &plan.instructions()[4];
    assert_eq!(
        meta_pubkeys(refresh_ob),
        vec![MARKET_7U3.to_string(), pda.to_string()]
    );
    let main = &plan.instructions()[5];
    assert_eq!(meta_pubkeys(main)[1], pda);

    // Existing metadata skips initUserMetadata and metadata rent.
    let metadata_json = fixture_json("user-metadata.json");
    let metadata_account = ChainAccount {
        address: AccountId::new(metadata_json.get("address").as_str()),
        owner: AccountId::new(metadata_json.get("owner").as_str()),
        data: decode_b64(metadata_json.get("data_base64").as_str()),
        slot: Some(Slot(SLOT)),
    };
    let request_existing_meta = DepositPlanRequest {
        intent: WriteIntent::new(
            WriteOperation::DepositCollateral,
            Network::MainnetBeta,
            wallet(WALLET_NO_OB),
            AccountId::new(MARKET_7U3),
            AccountId::new(pda),
            ObligationResolution::create_new_vanilla(AccountId::new(pda), false).unwrap(),
            AccountId::new(RESERVE_7U3),
            MintId(USDC_MINT.to_string()),
            AmountSpec::liquidity_base_units(1_000_001).unwrap(),
            FeeBound::new(5_000).unwrap(),
            RentBound::new(10_000_000).unwrap(),
            QuoteBounds::new(1_000_000, 1_000_000).unwrap(),
            PolicyVersion(1),
            "nonce-create-meta".to_string(),
        )
        .unwrap(),
        context: context(),
    };
    let mut source = ScriptedSource::from_accounts(world.clone()).with_account(metadata_account);
    let plan = KlendCollateralTask::new(&mut source)
        .plan_deposit(&request_existing_meta)
        .unwrap();
    let kinds: Vec<InstructionKind> = plan
        .instructions()
        .iter()
        .map(InstructionPlan::kind)
        .collect();
    assert_eq!(
        kinds,
        vec![
            InstructionKind::ComputeBudget,
            InstructionKind::InitObligation,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshObligation,
            InstructionKind::DepositCollateralV2,
        ]
    );
    assert_eq!(plan.rent_estimates().len(), 1);
    assert_eq!(plan.rent_estimates()[0].bytes(), 3_344);

    // Create path fail-closed: missing rent, insufficient SOL, occupied PDA,
    // corrupt metadata, and mismatched create flag.
    let mut source = ScriptedSource::from_accounts(world.clone());
    let mut missing_rent = request.clone();
    missing_rent.context.obligation_rent = None;
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&missing_rent)
            .unwrap_err(),
        WriteErrorCode::RentEstimateUnavailable
    );
    let mut poor = request.clone();
    poor.context.wallet_sol_balance = Some(3_000_000);
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&poor)
            .unwrap_err(),
        WriteErrorCode::InsufficientRentBalance
    );
    let mut rent_over_bound = request.clone();
    rent_over_bound.intent = WriteIntent::new(
        WriteOperation::DepositCollateral,
        Network::MainnetBeta,
        wallet(WALLET_NO_OB),
        AccountId::new(MARKET_7U3),
        AccountId::new(pda),
        ObligationResolution::create_new_vanilla(AccountId::new(pda), true).unwrap(),
        AccountId::new(RESERVE_7U3),
        MintId(USDC_MINT.to_string()),
        AmountSpec::liquidity_base_units(1_000_001).unwrap(),
        FeeBound::new(5_000).unwrap(),
        RentBound::new(1_000_000).unwrap(),
        QuoteBounds::new(1_000_000, 1_000_000).unwrap(),
        PolicyVersion(1),
        "nonce-rent".to_string(),
    )
    .unwrap();
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&rent_over_bound)
            .unwrap_err(),
        WriteErrorCode::BoundsExceeded
    );

    let mut occupied = request.clone();
    occupied.context.obligation_rent =
        Some(RentEstimate::new(2_500_000, 3_344, Slot(SLOT)).unwrap());
    let mut source = ScriptedSource::from_accounts(world.clone()).with_account(ChainAccount {
        address: AccountId::new(pda),
        owner: AccountId::new(PROGRAM),
        data: vec![0u8; 8],
        slot: Some(Slot(SLOT)),
    });
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&request)
            .unwrap_err(),
        WriteErrorCode::ObligationPdaOccupied
    );

    let mut source = ScriptedSource::from_accounts(world.clone());
    let mut flag_mismatch = request.clone();
    flag_mismatch.intent = WriteIntent::new(
        WriteOperation::DepositCollateral,
        Network::MainnetBeta,
        wallet(WALLET_NO_OB),
        AccountId::new(MARKET_7U3),
        AccountId::new(pda),
        ObligationResolution::create_new_vanilla(AccountId::new(pda), false).unwrap(),
        AccountId::new(RESERVE_7U3),
        MintId(USDC_MINT.to_string()),
        AmountSpec::liquidity_base_units(1_000_001).unwrap(),
        FeeBound::new(5_000).unwrap(),
        RentBound::new(10_000_000).unwrap(),
        QuoteBounds::new(1_000_000, 1_000_000).unwrap(),
        PolicyVersion(1),
        "nonce-flag".to_string(),
    )
    .unwrap();
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&flag_mismatch)
            .unwrap_err(),
        WriteErrorCode::UserMetadataInvalid
    );

    let mut data = decode_b64(metadata_json.get("data_base64").as_str());
    data[0] ^= 0xff;
    let mut source = ScriptedSource::from_accounts(world).with_account(ChainAccount {
        address: AccountId::new(meta_pda),
        owner: AccountId::new(PROGRAM),
        data,
        slot: Some(Slot(SLOT)),
    });
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&request)
            .unwrap_err(),
        WriteErrorCode::UserMetadataInvalid
    );
}

#[test]
fn withdraw_plan_all_and_partial_quote_rounding_ata_and_close() {
    // No-borrows sample obligation: withdraw --all closes the obligation.
    let world = fixture_accounts("existing-btu.json");
    let mut source = ScriptedSource::from_accounts(world.clone());
    // Destination ATA exists in this fixture (same USDC ATA as source).
    let plan = KlendCollateralTask::new(&mut source)
        .plan_withdraw(&WithdrawPlanRequest {
            intent: intent(
                WriteOperation::WithdrawCollateral,
                MARKET_BTU,
                OBLIGATION_BTU,
                ObligationResolution::use_existing(AccountId::new(OBLIGATION_BTU)).unwrap(),
                RESERVE_BTU,
                AmountSpec::all_collateral(),
                1_350_000_000,
                1_350_000_000,
            ),
            context: context(),
        })
        .unwrap();
    let kinds: Vec<InstructionKind> = plan
        .instructions()
        .iter()
        .map(InstructionPlan::kind)
        .collect();
    assert_eq!(
        kinds,
        vec![
            InstructionKind::ComputeBudget,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshObligation,
            InstructionKind::WithdrawCollateralV2,
        ]
    );
    // collateral 1_080_000_000 * total_liquidity 5_000_000_000 / supply 4_000_000_000
    // = 1_350_000_000 exactly.
    assert_eq!(
        plan.quote(),
        &CollateralQuote::withdraw(
            1_080_000_000,
            1_350_000_000,
            6,
            6,
            1_350_000_000,
            1_350_000_000,
            Some(kamino_agent_data::shapes::ExactDecimal::parse("0").unwrap()),
            None,
            true,
        )
        .unwrap()
    );
    let main = plan.instructions().last().unwrap();
    assert_eq!(main.kind(), InstructionKind::WithdrawCollateralV2);
    assert_eq!(main.data()[..8], [235, 52, 119, 152, 149, 197, 20, 7]);
    assert_eq!(main.data()[8..], 1_080_000_000u64.to_le_bytes());
    let accounts = meta_pubkeys(main);
    let (supply_vault, _fee_vault, collateral_mint, collateral_supply) =
        derive_reserve_pdas_current(RESERVE_BTU);
    let destination = derive_ata(WALLET_CV4, token_program(), USDC_MINT);
    assert_eq!(
        accounts,
        vec![
            WALLET_CV4.to_string(),
            OBLIGATION_BTU.to_string(),
            MARKET_BTU.to_string(),
            derive_lma(MARKET_BTU),
            RESERVE_BTU.to_string(),
            USDC_MINT.to_string(),
            collateral_supply,
            collateral_mint,
            supply_vault,
            destination.clone(),
            PROGRAM.to_string(),
            token_program().to_string(),
            token_program().to_string(),
            SYSVAR_INSTRUCTIONS.to_string(),
            PROGRAM.to_string(),
            PROGRAM.to_string(),
            FARMS_PROGRAM.to_string(),
        ]
    );

    // Remove destination ATA => idempotent create ATA instruction + rent.
    let mut accounts_without_ata = world;
    accounts_without_ata.remove(&destination);
    let mut source = ScriptedSource::from_accounts(accounts_without_ata);
    let plan = KlendCollateralTask::new(&mut source)
        .plan_withdraw(&WithdrawPlanRequest {
            intent: intent(
                WriteOperation::WithdrawCollateral,
                MARKET_BTU,
                OBLIGATION_BTU,
                ObligationResolution::use_existing(AccountId::new(OBLIGATION_BTU)).unwrap(),
                RESERVE_BTU,
                AmountSpec::all_collateral(),
                1_350_000_000,
                1_350_000_000,
            ),
            context: context(),
        })
        .unwrap();
    assert!(plan.requires_ata_creation());
    assert_eq!(plan.rent_estimates().len(), 1);
    assert_eq!(plan.rent_estimates()[0].bytes(), 165);
    let kinds: Vec<InstructionKind> = plan
        .instructions()
        .iter()
        .map(InstructionPlan::kind)
        .collect();
    assert_eq!(kinds[0], InstructionKind::ComputeBudget);
    assert_eq!(kinds[1], InstructionKind::CreateAssociatedTokenAccount);
    let create_ata = &plan.instructions()[1];
    assert_eq!(create_ata.program_id().as_str(), ATA_PROGRAM);
    assert_eq!(create_ata.data(), &[1]);
    assert_eq!(
        meta_pubkeys(create_ata),
        vec![
            WALLET_CV4.to_string(),
            destination.clone(),
            WALLET_CV4.to_string(),
            USDC_MINT.to_string(),
            SYSTEM_PROGRAM.to_string(),
            token_program().to_string(),
        ]
    );

    // Withdraw with borrows: partial withdrawal passes, oversized violates health.
    let world = fixture_accounts("existing-7u3.json");
    let mut source = ScriptedSource::from_accounts(world.clone());
    let plan = KlendCollateralTask::new(&mut source)
        .plan_withdraw(&WithdrawPlanRequest {
            intent: intent(
                WriteOperation::WithdrawCollateral,
                MARKET_7U3,
                OBLIGATION_7U3,
                ObligationResolution::use_existing(AccountId::new(OBLIGATION_7U3)).unwrap(),
                RESERVE_7U3,
                AmountSpec::collateral_base_units(100_000_000).unwrap(),
                300_000_000,
                300_000_000,
            ),
            context: context(),
        })
        .unwrap();
    let quote = plan.quote();
    match quote {
        CollateralQuote::Withdraw {
            collateral,
            expected_liquidity,
            projected_ltv,
            projected_health,
            closes_obligation,
            ..
        } => {
            assert_eq!(*collateral, 100_000_000);
            assert_eq!(*expected_liquidity, 300_000_000);
            assert!(projected_ltv.is_some());
            assert!(projected_health.is_some());
            assert!(!closes_obligation);
        }
        _ => panic!("withdraw quote expected"),
    }
    let kinds: Vec<InstructionKind> = plan
        .instructions()
        .iter()
        .map(InstructionPlan::kind)
        .collect();
    assert_eq!(
        kinds,
        vec![
            InstructionKind::ComputeBudget,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshObligation,
            InstructionKind::WithdrawCollateralV2,
        ]
    );
    // Withdraw health/LTV: > max_withdraw_value fails closed.
    let mut source = ScriptedSource::from_accounts(world.clone());
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_withdraw(&WithdrawPlanRequest {
                intent: intent(
                    WriteOperation::WithdrawCollateral,
                    MARKET_7U3,
                    OBLIGATION_7U3,
                    ObligationResolution::use_existing(AccountId::new(OBLIGATION_7U3)).unwrap(),
                    RESERVE_7U3,
                    AmountSpec::collateral_base_units(600_000_000).unwrap(),
                    0,
                    2_000_000_000,
                ),
                context: context(),
            })
            .unwrap_err(),
        WriteErrorCode::WithdrawWouldViolateHealth
    );

    // Zero/magic/wrong-unit amounts reject.
    for amount in [
        AmountSpec::CollateralBaseUnits(0),
        AmountSpec::CollateralBaseUnits(u64::MAX),
        AmountSpec::LiquidityBaseUnits(1),
    ] {
        let mut source = ScriptedSource::from_accounts(world.clone());
        let request = WithdrawPlanRequest {
            intent: WriteIntent::new(
                WriteOperation::WithdrawCollateral,
                Network::MainnetBeta,
                wallet(WALLET_CV4),
                AccountId::new(MARKET_7U3),
                AccountId::new(OBLIGATION_7U3),
                ObligationResolution::use_existing(AccountId::new(OBLIGATION_7U3)).unwrap(),
                AccountId::new(RESERVE_7U3),
                MintId(USDC_MINT.to_string()),
                amount,
                FeeBound::new(5_000).unwrap(),
                RentBound::new(10_000_000).unwrap(),
                QuoteBounds::new(0, 2_000_000_000).unwrap(),
                PolicyVersion(1),
                "nonce-amount".to_string(),
            )
            .unwrap(),
            context: context(),
        };
        assert_eq!(
            KlendCollateralTask::new(&mut source)
                .plan_withdraw(&request)
                .unwrap_err(),
            WriteErrorCode::InvalidAmount
        );
    }

    let mut source = ScriptedSource::from_accounts(world.clone());
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_withdraw(&WithdrawPlanRequest {
                intent: intent(
                    WriteOperation::WithdrawCollateral,
                    MARKET_7U3,
                    OBLIGATION_7U3,
                    ObligationResolution::use_existing(AccountId::new(OBLIGATION_7U3)).unwrap(),
                    RESERVE_7U3,
                    AmountSpec::collateral_base_units(1_200_000_001).unwrap(),
                    0,
                    2_000_000_000,
                ),
                context: context(),
            })
            .unwrap_err(),
        WriteErrorCode::InsufficientAmount
    );
    // Withdraw never creates an obligation.
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_withdraw(&WithdrawPlanRequest {
                intent: intent(
                    WriteOperation::WithdrawCollateral,
                    MARKET_7U3,
                    OBLIGATION_7U3,
                    ObligationResolution::create_new_vanilla(AccountId::new(OBLIGATION_7U3), false)
                        .unwrap(),
                    RESERVE_7U3,
                    AmountSpec::all_collateral(),
                    0,
                    2_000_000_000,
                ),
                context: context(),
            })
            .unwrap_err(),
        WriteErrorCode::ObligationInitUnsupportedForWithdraw
    );
    // Bounds exceeded.
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_withdraw(&WithdrawPlanRequest {
                intent: intent(
                    WriteOperation::WithdrawCollateral,
                    MARKET_7U3,
                    OBLIGATION_7U3,
                    ObligationResolution::use_existing(AccountId::new(OBLIGATION_7U3)).unwrap(),
                    RESERVE_7U3,
                    AmountSpec::collateral_base_units(100_000_000).unwrap(),
                    300_000_001,
                    400_000_000,
                ),
                context: context(),
            })
            .unwrap_err(),
        WriteErrorCode::BoundsExceeded
    );
}

#[test]
fn deposit_bounds_and_errors_are_fail_closed() {
    let world = fixture_accounts("existing-7u3.json");
    let mut source = ScriptedSource::from_accounts(world.clone());
    let mut request = deposit_request_existing();
    request.intent = intent(
        WriteOperation::DepositCollateral,
        MARKET_7U3,
        OBLIGATION_7U3,
        ObligationResolution::use_existing(AccountId::new(OBLIGATION_7U3)).unwrap(),
        RESERVE_7U3,
        AmountSpec::liquidity_base_units(1_000_001).unwrap(),
        1_000_000,
        1_000_000,
    );
    // bounds mismatch (actual 1_000_000 vs 999_999..999_999)
    request.intent = WriteIntent::new(
        WriteOperation::DepositCollateral,
        Network::MainnetBeta,
        wallet(WALLET_CV4),
        AccountId::new(MARKET_7U3),
        AccountId::new(OBLIGATION_7U3),
        ObligationResolution::use_existing(AccountId::new(OBLIGATION_7U3)).unwrap(),
        AccountId::new(RESERVE_7U3),
        MintId(USDC_MINT.to_string()),
        AmountSpec::liquidity_base_units(1_000_001).unwrap(),
        FeeBound::new(5_000).unwrap(),
        RentBound::new(10_000_000).unwrap(),
        QuoteBounds::new(999_999, 999_999).unwrap(),
        PolicyVersion(1),
        "nonce-bounds".to_string(),
    )
    .unwrap();
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&request)
            .unwrap_err(),
        WriteErrorCode::BoundsExceeded
    );

    // Missing/thin source ATA, insufficient balance.
    let source_ata = derive_ata(WALLET_CV4, token_program(), USDC_MINT);
    let mut without_ata = world.clone();
    without_ata.remove(&source_ata);
    let mut source = ScriptedSource::from_accounts(without_ata);
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&deposit_request_existing())
            .unwrap_err(),
        WriteErrorCode::SourceTokenAccountMissing
    );
    let mut thin = world.clone();
    thin.get_mut(&source_ata).unwrap().data = token_account_data(USDC_MINT, WALLET_CV4, 1);
    let mut source = ScriptedSource::from_accounts(thin);
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&deposit_request_existing())
            .unwrap_err(),
        WriteErrorCode::InsufficientAmount
    );

    // Zero and u64::MAX magic amounts reject.
    for bad_amount in [0u64, u64::MAX] {
        let mut source = ScriptedSource::from_accounts(world.clone());
        let mut request = deposit_request_existing();
        if bad_amount != 0 {
            request.intent = WriteIntent::new(
                WriteOperation::DepositCollateral,
                Network::MainnetBeta,
                wallet(WALLET_CV4),
                AccountId::new(MARKET_7U3),
                AccountId::new(OBLIGATION_7U3),
                ObligationResolution::use_existing(AccountId::new(OBLIGATION_7U3)).unwrap(),
                AccountId::new(RESERVE_7U3),
                MintId(USDC_MINT.to_string()),
                AmountSpec::LiquidityBaseUnits(bad_amount),
                FeeBound::new(5_000).unwrap(),
                RentBound::new(10_000_000).unwrap(),
                QuoteBounds::new(0, u64::MAX).unwrap(),
                PolicyVersion(1),
                "nonce-zero".to_string(),
            )
            .unwrap();
        } else {
            request.intent = WriteIntent::new(
                WriteOperation::DepositCollateral,
                Network::MainnetBeta,
                wallet(WALLET_CV4),
                AccountId::new(MARKET_7U3),
                AccountId::new(OBLIGATION_7U3),
                ObligationResolution::use_existing(AccountId::new(OBLIGATION_7U3)).unwrap(),
                AccountId::new(RESERVE_7U3),
                MintId(USDC_MINT.to_string()),
                AmountSpec::LiquidityBaseUnits(0),
                FeeBound::new(5_000).unwrap(),
                RentBound::new(10_000_000).unwrap(),
                QuoteBounds::new(0, u64::MAX).unwrap(),
                PolicyVersion(1),
                "nonce-zero".to_string(),
            )
            .unwrap();
        }
        assert_eq!(
            KlendCollateralTask::new(&mut source)
                .plan_deposit(&request)
                .unwrap_err(),
            WriteErrorCode::InvalidAmount
        );
    }

    // Tiny deposit rounds to zero collateral => InsufficientAmount.
    let mut source = ScriptedSource::from_accounts(world);
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&DepositPlanRequest {
                intent: intent(
                    WriteOperation::DepositCollateral,
                    MARKET_7U3,
                    OBLIGATION_7U3,
                    ObligationResolution::use_existing(AccountId::new(OBLIGATION_7U3)).unwrap(),
                    RESERVE_7U3,
                    AmountSpec::liquidity_base_units(1).unwrap(),
                    0,
                    u64::MAX,
                ),
                context: context(),
            })
            .unwrap_err(),
        WriteErrorCode::InsufficientAmount
    );
}

// ------------------------- fail-closed mutation tests -------------------------

#[test]
fn reserve_and_obligation_preconditions_fail_closed() {
    let base = fixture_accounts("existing-7u3.json");
    let reserve_ata = derive_ata(WALLET_CV4, token_program(), USDC_MINT);

    let plan_deposit_with = |mutate: &dyn Fn(&mut BTreeMap<String, ChainAccount>)| {
        let mut world = base.clone();
        mutate(&mut world);
        let mut source = ScriptedSource::from_accounts(world);
        KlendCollateralTask::new(&mut source).plan_deposit(&deposit_request_existing())
    };
    let withdraw_request = WithdrawPlanRequest {
        intent: intent(
            WriteOperation::WithdrawCollateral,
            MARKET_7U3,
            OBLIGATION_7U3,
            ObligationResolution::use_existing(AccountId::new(OBLIGATION_7U3)).unwrap(),
            RESERVE_7U3,
            AmountSpec::collateral_base_units(100_000_000).unwrap(),
            300_000_000,
            300_000_000,
        ),
        context: context(),
    };
    let plan_withdraw_with = |mutate: &dyn Fn(&mut BTreeMap<String, ChainAccount>)| {
        let mut world = base.clone();
        mutate(&mut world);
        let mut source = ScriptedSource::from_accounts(world);
        KlendCollateralTask::new(&mut source).plan_withdraw(&withdraw_request)
    };

    assert_eq!(
        plan_deposit_with(&|world| {
            world.get_mut(RESERVE_7U3).unwrap().data[8] = 2;
        })
        .unwrap_err(),
        WriteErrorCode::ReserveVersionMismatch
    );
    assert_eq!(
        plan_withdraw_with(&|world| {
            world.get_mut(RESERVE_7U3).unwrap().data[4856] = 1;
        })
        .unwrap_err(),
        WriteErrorCode::ReserveObsolete
    );
    assert_eq!(
        plan_withdraw_with(&|world| {
            world.get_mut(RESERVE_7U3).unwrap().data[4864] = 1;
        })
        .unwrap_err(),
        WriteErrorCode::ReserveEmergencyMode
    );
    assert_eq!(
        plan_withdraw_with(&|world| {
            world.get_mut(RESERVE_7U3).unwrap().data[24] = 1;
        })
        .unwrap_err(),
        WriteErrorCode::ReserveStale
    );
    assert_eq!(
        plan_withdraw_with(&|world| {
            write_pubkey(
                &mut world.get_mut(RESERVE_7U3).unwrap().data,
                32,
                MARKET_BTU,
            );
        })
        .unwrap_err(),
        WriteErrorCode::ReserveMarketMismatch
    );
    assert_eq!(
        plan_withdraw_with(&|world| {
            write_pubkey(
                &mut world.get_mut(RESERVE_7U3).unwrap().data,
                64,
                "FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr",
            );
        })
        .unwrap_err(),
        WriteErrorCode::CollateralStakedInFarm
    );
    assert_eq!(
        plan_withdraw_with(&|world| {
            world.get_mut(OBLIGATION_7U3).unwrap().data[24] = 1;
        })
        .unwrap_err(),
        WriteErrorCode::ObligationStale
    );
    assert_eq!(
        plan_withdraw_with(&|world| {
            write_pubkey(
                &mut world.get_mut(OBLIGATION_7U3).unwrap().data,
                32,
                MARKET_BTU,
            );
        })
        .unwrap_err(),
        WriteErrorCode::ObligationMarketMismatch
    );
    assert_eq!(
        plan_withdraw_with(&|world| {
            write_pubkey(
                &mut world.get_mut(OBLIGATION_7U3).unwrap().data,
                64,
                WALLET_NO_OB,
            );
        })
        .unwrap_err(),
        WriteErrorCode::ObligationOwnerMismatch
    );
    assert_eq!(
        plan_deposit_with(&|world| {
            write_u128(&mut world.get_mut(RESERVE_7U3).unwrap().data, 248, 0);
        })
        .unwrap_err(),
        WriteErrorCode::SimulationFailed
    );

    // Deposit limit and elevation group disable.
    assert_eq!(
        plan_deposit_with(&|world| {
            write_u64(&mut world.get_mut(RESERVE_7U3).unwrap().data, 5016, 1_000);
        })
        .unwrap_err(),
        WriteErrorCode::DepositLimitExceeded
    );
    assert_eq!(
        plan_deposit_with(&|world| {
            let data = &mut world.get_mut(RESERVE_7U3).unwrap().data;
            data[4870] = 10; // take rate unchanged
            data[5500] = 1; // disable collateral outside elevation
        })
        .unwrap_err(),
        WriteErrorCode::DepositDisabledOutsideElevationGroup
    );
    // Deposit slots full (8 active deposits) requiring a new reserve.
    assert_eq!(
        plan_deposit_with(&|world| {
            let data = &mut world.get_mut(OBLIGATION_7U3).unwrap().data;
            for index in 0..8 {
                let base = 96 + index * 136;
                write_pubkey(data, base, RESERVE_7U3_BORROW);
                write_u64(data, base + 32, 1);
            }
        })
        .unwrap_err(),
        WriteErrorCode::MaxReservesAsCollateral
    );

    // Withdraw liquidity / queue / cap / health.
    assert_eq!(
        plan_withdraw_with(&|world| {
            write_u64(&mut world.get_mut(RESERVE_7U3).unwrap().data, 224, 1);
        })
        .unwrap_err(),
        WriteErrorCode::InsufficientLiquidity
    );
    assert_eq!(
        plan_withdraw_with(&|world| {
            let data = &mut world.get_mut(RESERVE_7U3).unwrap().data;
            write_u64(data, 224, 1);
            write_u64(data, 6968, 900_000_000);
        })
        .unwrap_err(),
        WriteErrorCode::WithdrawQueueRequired
    );
    assert_eq!(
        plan_withdraw_with(&|world| {
            let data = &mut world.get_mut(RESERVE_7U3).unwrap().data;
            write_i64(data, 5416, 100);
            write_i64(data, 5424, 0);
            write_u64(data, 5432, NOW_TS);
            write_u64(data, 5440, 1_000);
        })
        .unwrap_err(),
        WriteErrorCode::WithdrawalCapReached
    );
    // Cap resets after interval elapsed: plan succeeds.
    let mut capped = base.clone();
    {
        let data = &mut capped.get_mut(RESERVE_7U3).unwrap().data;
        write_i64(data, 5416, 500_000_000);
        write_i64(data, 5424, 500_000_000);
        write_u64(data, 5432, NOW_TS - 2_000);
        write_u64(data, 5440, 1_000);
    }
    let mut source = ScriptedSource::from_accounts(capped);
    assert!(
        KlendCollateralTask::new(&mut source)
            .plan_withdraw(&withdraw_request)
            .is_ok()
    );

    // Health/LTV variants.
    assert_eq!(
        plan_withdraw_with(&|world| {
            let data = &mut world.get_mut(OBLIGATION_7U3).unwrap().data;
            write_u128(data, 2240, 575 * SCALE_SF); // allowed == debt => max withdraw zero
        })
        .unwrap_err(),
        WriteErrorCode::WithdrawWouldViolateHealth
    );
    assert_eq!(
        plan_withdraw_with(&|world| {
            let data = &mut world.get_mut(OBLIGATION_7U3).unwrap().data;
            write_u128(data, 1192, 100 * SCALE_SF); // new total zero with debt
            write_u128(data, 2224, 50 * SCALE_SF);
        })
        .unwrap_err(),
        WriteErrorCode::LiabilitiesBiggerThanAssets
    );
    assert_eq!(
        plan_withdraw_with(&|world| {
            let data = &mut world.get_mut(OBLIGATION_7U3).unwrap().data;
            // Keep new_total > 0 but make liabilities >= new total.
            write_u128(data, 2224, 1_150 * SCALE_SF);
        })
        .unwrap_err(),
        WriteErrorCode::LiabilitiesBiggerThanAssets
    );
    assert_eq!(
        plan_withdraw_with(&|world| {
            let data = &mut world.get_mut(OBLIGATION_7U3).unwrap().data;
            // Low unhealthy buffer so new LTV >= new unhealthy LTV.
            write_u128(data, 2256, 600 * SCALE_SF);
            write_u128(data, 2240, 960 * SCALE_SF);
        })
        .unwrap_err(),
        WriteErrorCode::WorseLtvThanUnhealthyLtv
    );
    assert_eq!(
        plan_withdraw_with(&|world| {
            let data = &mut world.get_mut(OBLIGATION_7U3).unwrap().data;
            data[2286] = 1; // obsolete deposit reserves while target active
        })
        .unwrap_err(),
        WriteErrorCode::ObligationInObsoleteReserve
    );
    // Invalid destination ATA fails closed.
    assert_eq!(
        plan_withdraw_with(&|world| {
            let ata = derive_ata(WALLET_CV4, token_program(), USDC_MINT);
            let account = world.get_mut(&ata).unwrap();
            write_pubkey(&mut account.data, 0, USDC_MINT);
            write_pubkey(&mut account.data, 32, WALLET_NO_OB);
        })
        .unwrap_err(),
        WriteErrorCode::DestinationTokenAccountUnavailable
    );
    // Ensure source ATA was not accidentally mutated in base.
    assert!(base.contains_key(&reserve_ata));
}

// ------------------------- referrer, rounding vectors, fixtures -------------------------

#[test]
fn referrer_token_states_are_ordered_and_oracle_placeholders_are_used() {
    let mut world = fixture_accounts("existing-7u3.json");
    // Referrer present: one borrow => one referrer token state after reserve remaining accounts.
    let referrer = "9xQeWvG816bUx9EPjHmaT23yvVM2ZWbrrpZb9PusVFin";
    write_pubkey(
        &mut world.get_mut(OBLIGATION_7U3).unwrap().data,
        2288,
        referrer,
    );
    let mut source = ScriptedSource::from_accounts(world.clone());
    let plan = KlendCollateralTask::new(&mut source)
        .plan_deposit(&deposit_request_existing())
        .unwrap();
    let refresh_ob = plan
        .instructions()
        .iter()
        .find(|instruction| instruction.kind() == InstructionKind::RefreshObligation)
        .unwrap();
    let accounts = meta_pubkeys(refresh_ob);
    assert_eq!(accounts.len(), 5);
    let expected_rts = Pubkey::find_program_address(
        &[
            b"referrer_acc",
            parse_pk(referrer).as_ref(),
            parse_pk(RESERVE_7U3_BORROW).as_ref(),
        ],
        &parse_pk(PROGRAM),
    )
    .0
    .to_string();
    assert_eq!(accounts[4], expected_rts);
    assert!(refresh_ob.accounts()[4].is_writable());

    // Zero protocol take rate borrow reserve becomes padding (still appended).
    world.get_mut(RESERVE_7U3_BORROW).unwrap().data[4870] = 0;
    let mut source = ScriptedSource::from_accounts(world);
    let plan = KlendCollateralTask::new(&mut source)
        .plan_deposit(&deposit_request_existing())
        .unwrap();
    let refresh_ob = plan
        .instructions()
        .iter()
        .find(|instruction| instruction.kind() == InstructionKind::RefreshObligation)
        .unwrap();
    assert_eq!(meta_pubkeys(refresh_ob)[4], expected_rts);
}

#[test]
fn rounding_vectors_match_fixture_and_platform_accounts() {
    let vectors = fixture_json("rounding-vectors.json");
    let world = fixture_accounts("existing-7u3.json");
    let ata = derive_ata(WALLET_CV4, token_program(), USDC_MINT);
    for vector in vectors.get("deposit").as_arr() {
        let requested = vector.get("requested_liquidity").as_u64();
        let expected_minted = vector.get("expected_minted_collateral").as_u64();
        let expected_actual = vector.get("expected_actual_liquidity").as_u64();
        let expected_dust = vector.get("expected_dust").as_u64();
        let mut source = ScriptedSource::from_accounts(world.clone());
        let request = DepositPlanRequest {
            intent: intent(
                WriteOperation::DepositCollateral,
                MARKET_7U3,
                OBLIGATION_7U3,
                ObligationResolution::use_existing(AccountId::new(OBLIGATION_7U3)).unwrap(),
                RESERVE_7U3,
                AmountSpec::LiquidityBaseUnits(requested),
                0,
                u64::MAX,
            ),
            context: context(),
        };
        let result = KlendCollateralTask::new(&mut source).plan_deposit(&request);
        if expected_minted == 0 {
            assert_eq!(result.unwrap_err(), WriteErrorCode::InsufficientAmount);
        } else {
            let plan = result.unwrap();
            match plan.quote() {
                CollateralQuote::Deposit {
                    requested_liquidity,
                    actual_liquidity,
                    minted_collateral,
                    ..
                } => {
                    assert_eq!(*requested_liquidity, requested);
                    assert_eq!(*minted_collateral, expected_minted);
                    assert_eq!(*actual_liquidity, expected_actual);
                    assert_eq!(*requested_liquidity - *actual_liquidity, expected_dust);
                }
                _ => panic!("deposit quote expected"),
            }
        }
    }
    for vector in vectors.get("withdraw").as_arr() {
        let collateral = vector.get("collateral").as_u64();
        let expected_liquidity = vector.get("expected_liquidity").as_u64();
        // Ensure destination exists.
        let mut world_with_ata = world.clone();
        if !world_with_ata.contains_key(&ata) {
            world_with_ata.insert(
                ata.clone(),
                ChainAccount {
                    address: AccountId::new(ata.clone()),
                    owner: AccountId::new(token_program()),
                    data: token_account_data(USDC_MINT, WALLET_CV4, 0),
                    slot: Some(Slot(SLOT)),
                },
            );
        }
        let mut source = ScriptedSource::from_accounts(world_with_ata);
        let plan = KlendCollateralTask::new(&mut source)
            .plan_withdraw(&WithdrawPlanRequest {
                intent: intent(
                    WriteOperation::WithdrawCollateral,
                    MARKET_7U3,
                    OBLIGATION_7U3,
                    ObligationResolution::use_existing(AccountId::new(OBLIGATION_7U3)).unwrap(),
                    RESERVE_7U3,
                    AmountSpec::collateral_base_units(collateral).unwrap(),
                    0,
                    u64::MAX,
                ),
                context: context(),
            })
            .unwrap();
        match plan.quote() {
            CollateralQuote::Withdraw {
                expected_liquidity: expected,
                ..
            } => assert_eq!(*expected, expected_liquidity),
            _ => panic!("withdraw quote expected"),
        }
    }
}

#[test]
fn unknown_program_wrong_owner_mint_pda_and_missing_deposit_reject() {
    let world = fixture_accounts("existing-7u3.json");
    // Unknown program id is rejected before account reads.
    let mut source = ScriptedSource::from_accounts(world.clone());
    let mut bad_ctx = context();
    bad_ctx.program_id = AccountId::new(token_program());
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&DepositPlanRequest {
                intent: deposit_request_existing().intent,
                context: bad_ctx,
            })
            .unwrap_err(),
        WriteErrorCode::ContractViolation
    );
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .discover_obligations(&ObligationDiscoveryRequest {
                program_id: AccountId::new(token_program()),
                wallet: wallet(WALLET_CV4),
                market: AccountId::new(MARKET_7U3),
                operation: WriteOperation::DepositCollateral,
                requested_obligation: None,
            })
            .unwrap_err(),
        WriteErrorCode::ContractViolation
    );

    // Wrong program owner on obligation / reserve.
    let mut world_bad_ob = world.clone();
    world_bad_ob.get_mut(OBLIGATION_7U3).unwrap().owner = AccountId::new(token_program());
    let mut source = ScriptedSource::from_accounts(world_bad_ob);
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&deposit_request_existing())
            .unwrap_err(),
        WriteErrorCode::ObligationNotFound
    );
    let mut world_bad_reserve = world.clone();
    world_bad_reserve.get_mut(RESERVE_7U3).unwrap().owner = AccountId::new(token_program());
    let mut source = ScriptedSource::from_accounts(world_bad_reserve);
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&deposit_request_existing())
            .unwrap_err(),
        WriteErrorCode::ReserveNotFound
    );

    // Wrong liquidity mint and non-derived reserve PDA reject.
    let mut world_bad_mint = world.clone();
    write_pubkey(
        &mut world_bad_mint.get_mut(RESERVE_7U3).unwrap().data,
        128,
        "cbbtcf3aa214zXHbiAZQwf4122FBYbraNdFqgw4iMij",
    );
    let mut source = ScriptedSource::from_accounts(world_bad_mint);
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&deposit_request_existing())
            .unwrap_err(),
        WriteErrorCode::ContractViolation
    );
    let mut world_bad_pda = world.clone();
    write_pubkey(
        &mut world_bad_pda.get_mut(RESERVE_7U3).unwrap().data,
        160,
        "9xQeWvG816bUx9EPjHmaT23yvVM2ZWbrrpZb9PusVFin",
    );
    let mut source = ScriptedSource::from_accounts(world_bad_pda);
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&deposit_request_existing())
            .unwrap_err(),
        WriteErrorCode::ContractViolation
    );

    // Wrong source token account owner / mint.
    let source_ata = derive_ata(WALLET_CV4, token_program(), USDC_MINT);
    let mut world_bad_ata = world.clone();
    write_pubkey(
        &mut world_bad_ata.get_mut(&source_ata).unwrap().data,
        32,
        WALLET_NO_OB,
    );
    let mut source = ScriptedSource::from_accounts(world_bad_ata);
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&deposit_request_existing())
            .unwrap_err(),
        WriteErrorCode::SourceTokenAccountMissing
    );

    // Withdraw reserve with no deposited collateral -> ObligationCollateralEmpty.
    let mut source = ScriptedSource::from_accounts(world.clone());
    let request = WithdrawPlanRequest {
        intent: WriteIntent::new(
            WriteOperation::WithdrawCollateral,
            Network::MainnetBeta,
            wallet(WALLET_CV4),
            AccountId::new(MARKET_7U3),
            AccountId::new(OBLIGATION_7U3),
            ObligationResolution::use_existing(AccountId::new(OBLIGATION_7U3)).unwrap(),
            AccountId::new(RESERVE_7U3_BORROW),
            MintId("cbbtcf3aa214zXHbiAZQwf4122FBYbraNdFqgw4iMij".to_string()),
            AmountSpec::collateral_base_units(1).unwrap(),
            FeeBound::new(5_000).unwrap(),
            RentBound::new(10_000_000).unwrap(),
            QuoteBounds::new(0, u64::MAX).unwrap(),
            PolicyVersion(1),
            "nonce-empty".to_string(),
        )
        .unwrap(),
        context: context(),
    };
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_withdraw(&request)
            .unwrap_err(),
        WriteErrorCode::ObligationCollateralEmpty
    );

    // Withdraw leaves a dust collateral value below min net value.
    let btu = fixture_accounts("existing-btu.json");
    let mut thin = btu;
    {
        let data = &mut thin.get_mut(OBLIGATION_BTU).unwrap().data;
        write_u128(data, 96 + 40, SCALE_SF);
    }
    let mut source = ScriptedSource::from_accounts(thin);
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_withdraw(&WithdrawPlanRequest {
                intent: intent(
                    WriteOperation::WithdrawCollateral,
                    MARKET_BTU,
                    OBLIGATION_BTU,
                    ObligationResolution::use_existing(AccountId::new(OBLIGATION_BTU)).unwrap(),
                    RESERVE_BTU,
                    AmountSpec::collateral_base_units(1_079_999_999).unwrap(),
                    0,
                    u64::MAX,
                ),
                context: context(),
            })
            .unwrap_err(),
        WriteErrorCode::NetValueRemainingTooSmall
    );
}

#[test]
fn discovery_cursor_and_duplicate_conflicts_are_incomplete() {
    let world = fixture_accounts("existing-7u3.json");
    let market = world.get(MARKET_7U3).unwrap().clone();
    let obligation = world.get(OBLIGATION_7U3).unwrap().clone();
    let base =
        ScriptedSource::from_accounts(BTreeMap::from([(MARKET_7U3.to_string(), market.clone())]));

    // Duplicate continuation cursor.
    let mut source = ScriptedSource {
        pages: VecDeque::from([
            ScanPage::Page {
                accounts: vec![obligation.clone()],
                next_cursor: Some("cursor-a".to_string()),
                context_slot: Some(Slot(SLOT)),
            },
            ScanPage::Page {
                accounts: Vec::new(),
                next_cursor: Some("cursor-a".to_string()),
                context_slot: Some(Slot(SLOT)),
            },
        ]),
        accounts: base.accounts.clone(),
    };
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .discover_obligations(&discover_request(
                WriteOperation::DepositCollateral,
                MARKET_7U3,
                None
            ))
            .unwrap_err(),
        WriteErrorCode::ObligationDiscoveryIncomplete
    );

    // Same address with conflicting bytes.
    let mut conflicting = obligation.clone();
    write_u64(&mut conflicting.data, 16, SLOT + 1);
    let mut source = ScriptedSource {
        pages: VecDeque::from([ScanPage::Page {
            accounts: vec![obligation.clone(), conflicting],
            next_cursor: None,
            context_slot: Some(Slot(SLOT)),
        }]),
        accounts: base.accounts,
    };
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .discover_obligations(&discover_request(
                WriteOperation::DepositCollateral,
                MARKET_7U3,
                None
            ))
            .unwrap_err(),
        WriteErrorCode::ObligationDiscoveryIncomplete
    );
}

#[test]
fn declared_fixtures_are_public_synthetic_and_manifested() {
    let manifest = fixture_json("manifest.json");
    assert_eq!(manifest.get("source").as_str(), "synthetic");
    assert_eq!(manifest.get("program_id").as_str(), PROGRAM);
    assert!(manifest.get("no_secrets").as_bool());
    let reason = manifest.get("synthesis_reason").as_str();
    assert!(reason.contains("synthetic") || reason.contains("synthesized"));
    for entry in manifest.get("files").as_arr() {
        let file = entry.get("file").as_str();
        assert!(fixture_dir().join(file).is_file(), "missing fixture {file}");
    }
    // Public sample addresses are used without any secret material.
    let existing = fixture_json("existing-7u3.json");
    assert_eq!(existing.get("wallet").as_str(), WALLET_CV4);
    assert_eq!(existing.get("obligation").as_str(), OBLIGATION_7U3);
    let btu = fixture_json("existing-btu.json");
    assert_eq!(btu.get("market").as_str(), MARKET_BTU);
    assert_eq!(btu.get("obligation").as_str(), OBLIGATION_BTU);
    let no_ob = fixture_json("no-obligation-7u3.json");
    assert_eq!(no_ob.get("wallet").as_str(), WALLET_NO_OB);
    // No key material words appear in fixture files.
    for file in [
        "manifest.json",
        "existing-7u3.json",
        "existing-btu.json",
        "no-obligation-7u3.json",
        "user-metadata.json",
        "rounding-vectors.json",
        "pda-vectors.json",
    ] {
        let text = fs::read_to_string(fixture_dir().join(file)).unwrap();
        for forbidden in ["PRIVATE KEY", "passphrase", "secretKey", "seed_phrase"] {
            assert!(
                !text.contains(forbidden),
                "{file} must not contain {forbidden}"
            );
        }
    }
}

// ------------------------- simulation classification -------------------------

#[test]
fn simulation_errors_map_to_fixed_codes() {
    let classify = |error: &str| {
        KlendSimulationClassifier::classify(&SimulationFailure {
            error: Some(error.to_string()),
            logs: Vec::new(),
        })
    };
    assert_eq!(
        classify("Custom(6008)"),
        WriteErrorCode::InsufficientLiquidity
    );
    assert_eq!(
        classify("Custom(6011)"),
        WriteErrorCode::WithdrawWouldViolateHealth
    );
    assert_eq!(
        classify("Custom(6010)"),
        WriteErrorCode::WithdrawWouldViolateHealth
    );
    assert_eq!(
        classify("Custom(6116)"),
        WriteErrorCode::WithdrawWouldViolateHealth
    );
    assert_eq!(
        classify("Custom(6092)"),
        WriteErrorCode::NetValueRemainingTooSmall
    );
    assert_eq!(classify("Custom(6093)"), WriteErrorCode::WorseLtvBlocked);
    assert_eq!(
        classify("Custom(6094)"),
        WriteErrorCode::LiabilitiesBiggerThanAssets
    );
    assert_eq!(
        classify("Custom(6119)"),
        WriteErrorCode::WorseLtvThanUnhealthyLtv
    );
    assert_eq!(
        classify("Custom(6064)"),
        WriteErrorCode::WithdrawalCapReached
    );
    assert_eq!(classify("Custom(6082)"), WriteErrorCode::ReserveObsolete);
    assert_eq!(
        classify("Custom(6084)"),
        WriteErrorCode::ObligationInObsoleteReserve
    );
    assert_eq!(
        classify("Custom(6175)"),
        WriteErrorCode::ReserveEmergencyMode
    );
    assert_eq!(classify("Custom(6009)"), WriteErrorCode::ReserveStale);
    assert_eq!(classify("Custom(6017)"), WriteErrorCode::ObligationStale);
    assert_eq!(
        classify("Custom(6090)"),
        WriteErrorCode::DepositLimitExceeded
    );
    assert_eq!(
        classify("Custom(6110)"),
        WriteErrorCode::DepositDisabledOutsideElevationGroup
    );
    assert_eq!(
        classify("Custom(6120)"),
        WriteErrorCode::CollateralStakedInFarm
    );
    assert_eq!(
        classify("Custom(6026)"),
        WriteErrorCode::ObligationCollateralEmpty
    );
    assert_eq!(
        classify(r#"{"InstructionError":[0,{"Custom":6008}]}"#),
        WriteErrorCode::InsufficientLiquidity
    );
    assert_eq!(
        classify("custom program error: 0x1778"),
        WriteErrorCode::InsufficientLiquidity
    );
    assert_eq!(
        classify("Error Number: 6008. Error Message: Insufficient liquidity available"),
        WriteErrorCode::InsufficientLiquidity
    );
    let logs = KlendSimulationClassifier::classify(&SimulationFailure {
        error: None,
        logs: vec!["Program log: Error: Withdraw amount too large".to_string()],
    });
    assert_eq!(logs, WriteErrorCode::WithdrawWouldViolateHealth);
    assert_eq!(
        KlendSimulationClassifier::classify(&SimulationFailure {
            error: None,
            logs: vec!["Program failed to complete".to_string()],
        }),
        WriteErrorCode::SimulationFailed
    );
}

// ------------------------- size / lookup table / misc -------------------------

#[test]
fn transaction_size_guard_and_lookup_table_behaviour() {
    // Existing create path fits without a lookup table.
    let world = fixture_accounts("no-obligation-7u3.json");
    let json = fixture_json("no-obligation-7u3.json");
    let pda = json.get("expected_vanilla_obligation_pda").as_str();
    let build_request = |ctx: CollateralPlanContext| DepositPlanRequest {
        intent: WriteIntent::new(
            WriteOperation::DepositCollateral,
            Network::MainnetBeta,
            wallet(WALLET_NO_OB),
            AccountId::new(MARKET_7U3),
            AccountId::new(pda),
            ObligationResolution::create_new_vanilla(AccountId::new(pda), true).unwrap(),
            AccountId::new(RESERVE_7U3),
            MintId(USDC_MINT.to_string()),
            AmountSpec::liquidity_base_units(1_000_001).unwrap(),
            FeeBound::new(5_000).unwrap(),
            RentBound::new(10_000_000).unwrap(),
            QuoteBounds::new(1_000_000, 1_000_000).unwrap(),
            PolicyVersion(1),
            "nonce-size".to_string(),
        )
        .unwrap(),
        context: ctx,
    };
    let mut source = ScriptedSource::from_accounts(world.clone());
    let plan = KlendCollateralTask::new(&mut source)
        .plan_deposit(&build_request(context()))
        .unwrap();
    assert!(plan.lookup_table_addresses().is_empty());

    // Many distinct reserves force an oversized legacy transaction unless a
    // verified lookup table covers the dynamic accounts.
    let mut heavy = fixture_accounts("existing-7u3.json");
    let mut extra_reserves = Vec::new();
    let mut extra_oracles = Vec::new();
    for seed in 1..=7u8 {
        let reserve_key =
            Pubkey::find_program_address(&[b"t4-heavy-reserve", &[seed]], &parse_pk(PROGRAM)).0;
        let reserve_text = reserve_key.to_string();
        let (supply_vault, fee_vault, collateral_mint, collateral_supply) =
            derive_reserve_pdas_current(&reserve_text);
        let mut data = heavy.get(RESERVE_7U3).unwrap().data.clone();
        write_pubkey(&mut data, 160, &supply_vault);
        write_pubkey(&mut data, 192, &fee_vault);
        write_pubkey(&mut data, 2560, &collateral_mint);
        write_pubkey(&mut data, 2600, &collateral_supply);
        data[4870] = 10;
        let pyth = Pubkey::find_program_address(&[b"t4-heavy-pyth", &[seed]], &parse_pk(PROGRAM)).0;
        let sb_price =
            Pubkey::find_program_address(&[b"t4-heavy-sb", &[seed]], &parse_pk(PROGRAM)).0;
        let sb_twap =
            Pubkey::find_program_address(&[b"t4-heavy-twap", &[seed]], &parse_pk(PROGRAM)).0;
        let scope =
            Pubkey::find_program_address(&[b"t4-heavy-scope", &[seed]], &parse_pk(PROGRAM)).0;
        write_pubkey(&mut data, 5112, &scope.to_string());
        write_pubkey(&mut data, 5160, &sb_price.to_string());
        write_pubkey(&mut data, 5192, &sb_twap.to_string());
        write_pubkey(&mut data, 5224, &pyth.to_string());
        extra_oracles.extend([
            pyth.to_string(),
            sb_price.to_string(),
            sb_twap.to_string(),
            scope.to_string(),
        ]);
        heavy.insert(
            reserve_text.clone(),
            ChainAccount {
                address: AccountId::new(reserve_text.clone()),
                owner: AccountId::new(PROGRAM),
                data,
                slot: Some(Slot(SLOT)),
            },
        );
        extra_reserves.push(reserve_text);
    }
    {
        let ob_data = &mut heavy.get_mut(OBLIGATION_7U3).unwrap().data;
        for (offset, reserve_text) in extra_reserves.iter().enumerate() {
            let base = 96 + (offset + 1) * 136;
            write_pubkey(ob_data, base, reserve_text);
            write_u64(ob_data, base + 32, 1);
        }
    }
    let mut source = ScriptedSource::from_accounts(heavy.clone());
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .plan_deposit(&deposit_request_existing())
            .unwrap_err(),
        WriteErrorCode::TransactionTooLarge
    );
    // With lookup table accounts covering every unique account, v0 fits.
    let mut ctx = context();
    let mut tables: Vec<AccountId> = heavy.keys().map(AccountId::new).collect();
    for key in [
        PROGRAM,
        COMPUTE_BUDGET,
        token_program(),
        SYSTEM_PROGRAM,
        ATA_PROGRAM,
        SYSVAR_INSTRUCTIONS,
        FARMS_PROGRAM,
        USDC_MINT,
        OBLIGATION_7U3,
        MARKET_7U3,
        RESERVE_7U3,
        RESERVE_7U3_BORROW,
        "H6ARHf6YXhGYeQfUzQNGk6rDNnLBQKrenN712K4AQJEG",
        "3NJYftD5sjVfxSnUdZ1wVML8f3aD6wFNTJ4vaQJ8g4sX",
    ] {
        tables.push(AccountId::new(key));
    }
    tables.push(AccountId::new(derive_lma(MARKET_7U3)));
    tables.push(AccountId::new(derive_ata(
        WALLET_CV4,
        token_program(),
        USDC_MINT,
    )));
    for oracle in extra_oracles {
        tables.push(AccountId::new(oracle));
    }
    {
        let (supply, _fee, mint, supply_coll) = derive_reserve_pdas_legacy(MARKET_7U3, USDC_MINT);
        tables.push(AccountId::new(supply));
        tables.push(AccountId::new(mint));
        tables.push(AccountId::new(supply_coll));
    }
    for reserve in extra_reserves.iter().map(String::as_str) {
        let (supply, _fee, mint, supply_coll) = derive_reserve_pdas_current(reserve);
        tables.push(AccountId::new(supply));
        tables.push(AccountId::new(mint));
        tables.push(AccountId::new(supply_coll));
    }
    tables.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    tables.dedup();
    ctx.lookup_table_addresses = vec![AccountId::new(
        "9xQeWvG816bUx9EPjHmaT23yvVM2ZWbrrpZb9PusVFin",
    )];
    ctx.lookup_table_accounts = tables;
    let mut source = ScriptedSource::from_accounts(heavy);
    let plan = KlendCollateralTask::new(&mut source)
        .plan_deposit(&DepositPlanRequest {
            intent: deposit_request_existing().intent,
            context: ctx,
        })
        .unwrap();
    assert_eq!(plan.lookup_table_addresses().len(), 1);
}

#[test]
fn public_surface_does_not_use_floating_point() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut stack = vec![root];
    while let Some(path) = stack.pop() {
        for entry in fs::read_dir(&path).unwrap() {
            let entry = entry.unwrap();
            let file = entry.path();
            if file.is_dir() {
                stack.push(file);
            } else if file.extension().and_then(|ext| ext.to_str()) == Some("rs") {
                let text = fs::read_to_string(&file).unwrap();
                assert!(!text.contains("f64"), "{} contains f64", file.display());
                assert!(!text.contains("f32"), "{} contains f32", file.display());
            }
        }
    }
}

#[test]
fn reserve_pda_vectors_accept_current_and_legacy_schemes_and_reject_mixed_or_wrong_fee() {
    let vectors = fixture_json("pda-vectors.json");
    let expected_program = json_pubkey(vectors.get("program_id"));
    assert_eq!(expected_program, parse_pk(PROGRAM));
    let base = fixture_accounts("existing-7u3.json");
    let reserve_index = base.get(RESERVE_7U3).unwrap();
    for vector in vectors.get("reserve_vectors").as_arr() {
        let market = json_pubkey(vector.get("market"));
        let mint = json_pubkey(vector.get("mint"));
        let reserve = json_pubkey(vector.get("reserve"));
        let expected_supply = json_pubkey(vector.get("liquidity_supply"));
        let expected_fee = json_pubkey(vector.get("fee_receiver"));
        let expected_mint = json_pubkey(vector.get("collateral_mint"));
        let expected_supply_vault = json_pubkey(vector.get("collateral_supply"));
        let scheme = vector.get("scheme").as_str();
        let seeds: Vec<&[u8]> = if scheme == "legacy" {
            vec![b"reserve_liq_supply", market.as_ref(), mint.as_ref()]
        } else {
            vec![b"reserve_liq_supply", reserve.as_ref()]
        };
        assert_eq!(
            Pubkey::find_program_address(&seeds, &expected_program).0,
            expected_supply
        );
        let fee_seeds: Vec<&[u8]> = if scheme == "legacy" {
            vec![b"fee_receiver", market.as_ref(), mint.as_ref()]
        } else {
            vec![b"fee_receiver", reserve.as_ref()]
        };
        assert_eq!(
            Pubkey::find_program_address(&fee_seeds, &expected_program).0,
            expected_fee
        );
        let mint_seeds: Vec<&[u8]> = if scheme == "legacy" {
            vec![b"reserve_coll_mint", market.as_ref(), mint.as_ref()]
        } else {
            vec![b"reserve_coll_mint", reserve.as_ref()]
        };
        assert_eq!(
            Pubkey::find_program_address(&mint_seeds, &expected_program).0,
            expected_mint
        );
        let supply_seeds: Vec<&[u8]> = if scheme == "legacy" {
            vec![b"reserve_coll_supply", market.as_ref(), mint.as_ref()]
        } else {
            vec![b"reserve_coll_supply", reserve.as_ref()]
        };
        assert_eq!(
            Pubkey::find_program_address(&supply_seeds, &expected_program).0,
            expected_supply_vault
        );
    }
    // Fixture 7u3 reserve stores the legacy scheme vectors exactly.
    for (offset, field) in [
        (160, "liquidity_supply"),
        (192, "fee_receiver"),
        (2560, "collateral_mint"),
        (2600, "collateral_supply"),
    ] {
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(&reserve_index.data[offset..offset + 32]);
        assert_eq!(
            Pubkey::new_from_array(bytes),
            json_pubkey(vectors.get("reserve_vectors").as_arr()[0].get(field))
        );
    }
    assert_eq!(
        parse_pk(&derive_lma(MARKET_7U3)),
        json_pubkey(vectors.get("address_vectors").get("market_authority_7u3"))
    );
    assert_eq!(
        parse_pk(&derive_lma(MARKET_BTU)),
        json_pubkey(vectors.get("address_vectors").get("market_authority_btu"))
    );
    let no_ob = fixture_json("no-obligation-7u3.json");
    assert_eq!(
        parse_pk(no_ob.get("expected_vanilla_obligation_pda").as_str()),
        json_pubkey(
            vectors
                .get("address_vectors")
                .get("vanilla_obligation_wallet_4vjm_market_7u3")
        )
    );
    assert_eq!(
        parse_pk(no_ob.get("expected_user_metadata_pda").as_str()),
        json_pubkey(
            vectors
                .get("address_vectors")
                .get("user_metadata_wallet_4vjm")
        )
    );

    // Current vendor scheme fixture reads successfully.
    let mut btu_source = ScriptedSource::from_accounts(fixture_accounts("existing-btu.json"));
    KlendCollateralTask::new(&mut btu_source)
        .read_reserve_target(&ReserveTargetRequest {
            program_id: AccountId::new(PROGRAM),
            market: AccountId::new(MARKET_BTU),
            reserve: AccountId::new(RESERVE_BTU),
        })
        .unwrap();

    let request = ReserveTargetRequest {
        program_id: AccountId::new(PROGRAM),
        market: AccountId::new(MARKET_7U3),
        reserve: AccountId::new(RESERVE_7U3),
    };
    // Wrong fee receiver fails closed.
    let mut wrong_fee = base.clone();
    write_pubkey(
        &mut wrong_fee.get_mut(RESERVE_7U3).unwrap().data,
        192,
        WALLET_NO_OB,
    );
    let mut source = ScriptedSource::from_accounts(wrong_fee);
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .read_reserve_target(&request)
            .unwrap_err(),
        WriteErrorCode::ContractViolation
    );
    // Mixing legacy supply with current collateral mint fails closed.
    let mut mixed = base.clone();
    let (current_supply, _fee, current_mint, current_supply_vault) =
        derive_reserve_pdas_current(RESERVE_7U3);
    write_pubkey(
        &mut mixed.get_mut(RESERVE_7U3).unwrap().data,
        160,
        &current_supply,
    );
    write_pubkey(
        &mut mixed.get_mut(RESERVE_7U3).unwrap().data,
        2560,
        &current_mint,
    );
    write_pubkey(
        &mut mixed.get_mut(RESERVE_7U3).unwrap().data,
        2600,
        &current_supply_vault,
    );
    let mut source = ScriptedSource::from_accounts(mixed);
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .read_reserve_target(&request)
            .unwrap_err(),
        WriteErrorCode::ContractViolation
    );
}

#[test]
fn reserve_target_reads_verified_mint_decimals_and_market_relations() {
    let world = fixture_accounts("existing-7u3.json");
    let mut source = ScriptedSource::from_accounts(world);
    let reserve = KlendCollateralTask::new(&mut source)
        .read_reserve_target(&ReserveTargetRequest {
            program_id: AccountId::new(PROGRAM),
            market: AccountId::new(MARKET_7U3),
            reserve: AccountId::new(RESERVE_7U3),
        })
        .unwrap();
    assert_eq!(reserve.reserve().as_str(), RESERVE_7U3);
    assert_eq!(reserve.market().as_str(), MARKET_7U3);
    assert_eq!(reserve.liquidity_mint().0, USDC_MINT);
    assert_eq!(reserve.liquidity_decimals(), 6);
    assert_eq!(reserve.collateral_decimals(), 6);
    assert_eq!(reserve.reserve_version(), 1);
    assert!(!reserve.obsolete());
    assert!(!reserve.emergency_mode());
    assert!(!reserve.stale());

    // Market mismatch and missing reserve fail closed.
    let mut world = fixture_accounts("existing-7u3.json");
    world.insert(
        MARKET_BTU.to_string(),
        ChainAccount {
            address: AccountId::new(MARKET_BTU),
            owner: AccountId::new(PROGRAM),
            data: vec![0u8; 8],
            slot: Some(Slot(SLOT)),
        },
    );
    let mut source = ScriptedSource::from_accounts(world.clone());
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .read_reserve_target(&ReserveTargetRequest {
                program_id: AccountId::new(PROGRAM),
                market: AccountId::new(MARKET_BTU),
                reserve: AccountId::new(RESERVE_7U3),
            })
            .unwrap_err(),
        WriteErrorCode::ReserveMarketMismatch
    );
    let mut source = ScriptedSource::from_accounts(world);
    assert_eq!(
        KlendCollateralTask::new(&mut source)
            .read_reserve_target(&ReserveTargetRequest {
                program_id: AccountId::new(PROGRAM),
                market: AccountId::new(MARKET_7U3),
                reserve: AccountId::new("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT"),
            })
            .unwrap_err(),
        WriteErrorCode::ReserveNotFound
    );
}
