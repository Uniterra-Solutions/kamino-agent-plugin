use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::fixed::{
    FixedPointError, SCALE_SF, ScaledFactor, WideUint, accrue_borrow_sf,
    accrue_borrow_to_token_amount, certificate_to_token_amount, collateral_to_liquidity_atoms,
    liquidity_sf, render_atoms,
};
use crate::layout::{
    OBLIGATION_DATA_LEN, OBLIGATION_DISCRIMINATOR, RESERVE_DATA_LEN, RESERVE_DISCRIMINATOR,
    decode_obligation, decode_reserve,
};
use crate::read::collect_klend_evidence;
use crate::rpc::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};
use kamino_agent_data::contracts::{
    EvidenceOutcome, ExternalEvidence, KlendReadRequest, StopReason,
};
use kamino_agent_data::positions::PAGE_VERSION;
use kamino_agent_data::shapes::{
    AccountFilter, AccountId, ChainAccount, Direction, ExactDecimal, IssueCode, MissingReason,
    Network, Observation, ObservationValue, PageVersion, PositionSubject, QueryTarget, RequestId,
    Revision, Scope, Slot, SlotRange, Timestamp, Unit, WalletAddress,
};

const PROGRAM_ID: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const WALLET_A: &str = "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a";

// Local protocol layout constants (independent of the product decoder).
const LOCAL_OBL_LEN: usize = 3344;
const LOCAL_RES_LEN: usize = 8624;
const LOCAL_OBL_DISC: [u8; 8] = [168, 206, 141, 106, 88, 76, 172, 167];
const LOCAL_RES_DISC: [u8; 8] = [43, 242, 204, 202, 26, 247, 59, 127];

// ---------------------------------------------------------------------------
// Minimal JSON reader for T1 fixtures (no extra test dependency is available)
// ---------------------------------------------------------------------------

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
            Json::Obj(map) => map
                .get(key)
                .unwrap_or_else(|| panic!("missing JSON key {key}")),
            _ => panic!("JSON value is not an object when reading {key}"),
        }
    }

    fn opt(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(map) => map.get(key),
            _ => None,
        }
    }

    fn as_str(&self) -> &str {
        match self {
            Json::Str(text) => text,
            _ => panic!("JSON value is not a string: {self:?}"),
        }
    }

    fn as_arr(&self) -> &[Json] {
        match self {
            Json::Arr(items) => items,
            _ => panic!("JSON value is not an array: {self:?}"),
        }
    }

    fn as_u128(&self) -> u128 {
        match self {
            Json::Number(text) | Json::Str(text) => text.parse().unwrap(),
            _ => panic!("JSON value is not a number: {self:?}"),
        }
    }

    fn as_u64(&self) -> u64 {
        u64::try_from(self.as_u128()).unwrap()
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            bytes: text.as_bytes(),
            pos: 0,
        }
    }

    fn parse(mut self) -> Json {
        let value = self.value();
        self.skip_ws();
        assert!(self.pos == self.bytes.len(), "trailing JSON data");
        value
    }

    fn value(&mut self) -> Json {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => Json::Str(self.string()),
            Some(b't') => {
                self.literal("true");
                Json::Bool(true)
            }
            Some(b'f') => {
                self.literal("false");
                Json::Bool(false)
            }
            Some(b'n') => {
                self.literal("null");
                Json::Null
            }
            Some(c) if c == b'-' || c.is_ascii_digit() => self.number(),
            other => panic!("unexpected JSON byte {other:?} at {}", self.pos),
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
                other => panic!("unexpected JSON object separator {other:?}"),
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
                other => panic!("unexpected JSON array separator {other:?}"),
            }
        }
    }

    fn string(&mut self) -> String {
        self.expect(b'"');
        let mut text = String::new();
        loop {
            let byte = self.peek().expect("unterminated JSON string");
            self.pos += 1;
            match byte {
                b'"' => return text,
                b'\\' => {
                    let escape = self.peek().expect("unterminated JSON escape");
                    self.pos += 1;
                    match escape {
                        b'"' => text.push('"'),
                        b'\\' => text.push('\\'),
                        b'/' => text.push('/'),
                        b'b' => text.push('\u{0008}'),
                        b'f' => text.push('\u{000c}'),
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
                        other => panic!("unsupported JSON escape {other}"),
                    }
                }
                other => text.push(char::from(other)),
            }
        }
    }

    fn number(&mut self) -> Json {
        let start = self.pos;
        while let Some(byte) = self.peek() {
            if byte == b'-'
                || byte == b'+'
                || byte == b'.'
                || byte == b'e'
                || byte == b'E'
                || byte.is_ascii_digit()
            {
                self.pos += 1;
            } else {
                break;
            }
        }
        Json::Number(
            std::str::from_utf8(&self.bytes[start..self.pos])
                .unwrap()
                .to_string(),
        )
    }

    fn literal(&mut self, expected: &str) {
        let slice = &self.bytes[self.pos..self.pos + expected.len()];
        assert_eq!(slice, expected.as_bytes());
        self.pos += expected.len();
    }

    fn skip_ws(&mut self) {
        while let Some(byte) = self.peek() {
            if byte.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn expect(&mut self, expected: u8) {
        assert_eq!(
            self.peek(),
            Some(expected),
            "unexpected JSON byte at {}",
            self.pos
        );
        self.pos += 1;
    }
}

fn fixture(name: &str) -> Json {
    let path = format!(
        "{}/../../../fixtures/positions/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    JsonParser::new(&text).parse()
}

// ---------------------------------------------------------------------------
// Independent account-byte builders for simulated RPC fixtures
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
    let bytes = WalletAddress::parse(address)
        .unwrap_or_else(|_| panic!("invalid fixture address {address}"))
        .bytes();
    data[offset..offset + 32].copy_from_slice(&bytes);
}

fn address_from_seed(seed: u8) -> String {
    WalletAddress::from_bytes([seed; 32]).as_str().to_string()
}

fn factor_limbs(factor: u128) -> [u64; 4] {
    [factor as u64, (factor >> 64) as u64, 0, 0]
}

#[derive(Clone)]
struct DepositSpec {
    reserve: String,
    certificate_atoms: u64,
}

#[derive(Clone)]
struct BorrowSpec {
    reserve: String,
    borrowed_amount_sf: u128,
    factor: u128,
}

#[derive(Clone)]
struct ObligationSpec {
    address: String,
    program_owner: String,
    market: String,
    owner: String,
    pending_owner: Option<String>,
    deposits: Vec<DepositSpec>,
    borrows: Vec<BorrowSpec>,
    slot: u64,
    timestamp: u32,
    tag: u64,
}

impl ObligationSpec {
    fn build(&self) -> Vec<u8> {
        assert!(self.deposits.len() <= 8);
        assert!(self.borrows.len() <= 5);
        let mut data = vec![0u8; LOCAL_OBL_LEN];
        data[..8].copy_from_slice(&LOCAL_OBL_DISC);
        write_u64(&mut data, 8, self.tag);
        write_u64(&mut data, 16, self.slot);
        write_u32(&mut data, 28, self.timestamp);
        write_pubkey(&mut data, 32, &self.market);
        write_pubkey(&mut data, 64, &self.owner);
        for (index, deposit) in self.deposits.iter().enumerate() {
            let base = 96 + index * 136;
            write_pubkey(&mut data, base, &deposit.reserve);
            write_u64(&mut data, base + 32, deposit.certificate_atoms);
        }
        for (index, borrow) in self.borrows.iter().enumerate() {
            let base = 1208 + index * 200;
            write_pubkey(&mut data, base, &borrow.reserve);
            for (limb_index, limb) in factor_limbs(borrow.factor).iter().enumerate() {
                write_u64(&mut data, base + 32 + limb_index * 8, *limb);
            }
            write_u128(&mut data, base + 88, borrow.borrowed_amount_sf);
        }
        if let Some(pending_owner) = &self.pending_owner {
            write_pubkey(&mut data, 2760, pending_owner);
        }
        data
    }

    fn raw(&self) -> ChainAccount {
        raw_account(
            &self.address,
            &self.program_owner,
            self.build(),
            Some(Slot(self.slot)),
        )
    }
}

#[derive(Clone)]
struct ReserveSpec {
    address: String,
    program_owner: String,
    version: u64,
    market: String,
    mint: String,
    decimals: u8,
    available_atoms: u64,
    borrowed_sf: u128,
    protocol_fee_sf: u128,
    referrer_fee_sf: u128,
    pending_fee_sf: u128,
    collateral_supply: u64,
    factor: u128,
    slot: u64,
    timestamp: u32,
}

impl ReserveSpec {
    fn simple(address: &str, market: &str, mint: &str, decimals: u8, slot: u64) -> Self {
        Self {
            address: address.to_string(),
            program_owner: PROGRAM_ID.to_string(),
            version: 1,
            market: market.to_string(),
            mint: mint.to_string(),
            decimals,
            available_atoms: 1_000_000_000_000_000,
            borrowed_sf: 0,
            protocol_fee_sf: 0,
            referrer_fee_sf: 0,
            pending_fee_sf: 0,
            collateral_supply: 1_000_000_000_000_000,
            factor: SCALE_SF,
            slot,
            timestamp: 1_700_000_000,
        }
    }

    fn build(&self) -> Vec<u8> {
        let mut data = vec![0u8; LOCAL_RES_LEN];
        data[..8].copy_from_slice(&LOCAL_RES_DISC);
        write_u64(&mut data, 8, self.version);
        write_u64(&mut data, 16, self.slot);
        write_u32(&mut data, 28, self.timestamp);
        write_pubkey(&mut data, 32, &self.market);
        write_pubkey(&mut data, 128, &self.mint);
        write_u64(&mut data, 224, self.available_atoms);
        write_u128(&mut data, 232, self.borrowed_sf);
        write_u64(&mut data, 272, u64::from(self.decimals));
        for (index, limb) in factor_limbs(self.factor).iter().enumerate() {
            write_u64(&mut data, 296 + index * 8, *limb);
        }
        write_u128(&mut data, 344, self.protocol_fee_sf);
        write_u128(&mut data, 360, self.referrer_fee_sf);
        write_u128(&mut data, 376, self.pending_fee_sf);
        write_u64(&mut data, 2592, self.collateral_supply);
        data
    }

    fn raw(&self) -> ChainAccount {
        raw_account(
            &self.address,
            &self.program_owner,
            self.build(),
            Some(Slot(self.slot)),
        )
    }
}

fn raw_account(address: &str, owner: &str, data: Vec<u8>, slot: Option<Slot>) -> ChainAccount {
    ChainAccount {
        address: AccountId::new(address),
        owner: AccountId::new(owner),
        data,
        slot,
    }
}

struct ScriptedSource {
    pages: VecDeque<ScanPage>,
    accounts: BTreeMap<String, AccountResponse>,
}

impl ScriptedSource {
    fn new(pages: Vec<ScanPage>, reserve_accounts: Vec<ChainAccount>) -> Self {
        let mut accounts = BTreeMap::new();
        for account in reserve_accounts {
            accounts.insert(
                account.address.as_str().to_string(),
                AccountResponse::Found(account),
            );
        }
        Self {
            pages: pages.into(),
            accounts,
        }
    }

    fn with_response(mut self, address: &str, response: AccountResponse) -> Self {
        self.accounts.insert(address.to_string(), response);
        self
    }
}

impl KlendAccountSource for ScriptedSource {
    fn scan_program_accounts(&mut self, query: &AccountScanQuery) -> ScanPage {
        self.pages
            .pop_front()
            .unwrap_or_else(|| panic!("unexpected extra scan call with cursor {:?}", query.cursor))
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        self.accounts
            .get(address.as_str())
            .cloned()
            .unwrap_or(AccountResponse::NotFound { context_slot: None })
    }
}

fn read_request(wallet: &str, program_id: &str) -> KlendReadRequest {
    let wallet = WalletAddress::parse(wallet).unwrap();
    let target = QueryTarget {
        request_id: RequestId("req-klend".to_string()),
        scope: Scope::new("test-config", Network::MainnetBeta),
        wallet,
        binding_revision: Revision(1),
        read_started_at: Timestamp::from_millis(1_700_000_000_000),
        page_version: PageVersion::new(PAGE_VERSION),
    };
    KlendReadRequest {
        target,
        program_id: AccountId::new(program_id),
    }
}

fn decimal_to_atoms(text: &str, decimals: u8) -> u64 {
    let (whole, fraction) = match text.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (text, ""),
    };
    assert!(fraction.len() <= usize::from(decimals));
    let whole: u128 = whole.parse().unwrap();
    let mut fraction = fraction.to_string();
    while fraction.len() < usize::from(decimals) {
        fraction.push('0');
    }
    let fraction: u128 = if fraction.is_empty() {
        0
    } else {
        fraction.parse().unwrap()
    };
    let scale = 10u128.pow(u32::from(decimals));
    u64::try_from(whole * scale + fraction).unwrap()
}

fn subject_obligation(observation: &Observation) -> Option<&str> {
    match &observation.key.subject {
        PositionSubject::Obligation(locator) => Some(locator.obligation.as_str()),
        _ => None,
    }
}

fn has_issue(evidence: &ExternalEvidence, code: kamino_agent_data::shapes::IssueCode) -> bool {
    evidence.issues.iter().any(|issue| issue.code == code)
}

fn observation_for<'a>(
    evidence: &'a ExternalEvidence,
    obligation: &str,
    direction: Direction,
    mint: &str,
) -> Option<&'a Observation> {
    evidence.observations.iter().find(|observation| {
        subject_obligation(observation) == Some(obligation)
            && observation
                .line
                .as_ref()
                .is_some_and(|line| line.direction == direction && line.mint.0 == mint)
    })
}

fn assert_missing_not_zero(observation: &Observation) {
    assert!(
        matches!(observation.value, ObservationValue::Missing(_)),
        "expected Missing value, got {:?}",
        observation.value
    );
    assert!(
        !matches!(observation.value, ObservationValue::Decimal(_)),
        "missing value must not be reported as a decimal amount"
    );
}

// ---------------------------------------------------------------------------
// Hand-calculated vectors and checked fixed-point operations
// ---------------------------------------------------------------------------

#[test]
fn hand_calculated_vectors_match_exact_fixed_point_results() {
    let vectors = fixture("hand-calculated-vectors.json");
    let scale = vectors
        .get("fixed_point")
        .get("scale_sf")
        .as_str()
        .parse::<u128>()
        .unwrap();
    assert_eq!(scale, SCALE_SF);
    assert_eq!(scale, 1u128 << 60);

    let list = vectors.get("vectors").as_arr();
    let by_id = |id: &str| {
        list.iter()
            .find(|vector| vector.get("id").as_str() == id)
            .unwrap_or_else(|| panic!("missing vector {id}"))
    };

    // Vector 1: reserve share conversion with three fee buckets.
    let vector_one = by_id("1");
    let inputs = vector_one.get("inputs");
    let available = inputs.get("available_atoms").as_u64();
    let borrowed_atoms = inputs.get("borrowed_atoms").as_u128();
    let protocol_atoms = inputs.get("protocol_fee_atoms").as_u128();
    let cumulative_atoms = inputs.get("cumulative_referral_fee_atoms").as_u128();
    let pending_atoms = inputs.get("pending_referral_fee_atoms").as_u128();
    let supply = inputs.get("supply_atoms").as_u64();
    let certificate = inputs.get("certificate_atoms").as_u64();
    let decimals = u8::try_from(inputs.get("token_decimals").as_u64()).unwrap();

    let liquidity = liquidity_sf(
        available,
        borrowed_atoms * scale,
        protocol_atoms * scale,
        cumulative_atoms * scale,
        pending_atoms * scale,
    )
    .unwrap();
    let expected_liquidity_atoms =
        available as u128 + borrowed_atoms - protocol_atoms - cumulative_atoms - pending_atoms;
    assert_eq!(liquidity, expected_liquidity_atoms * scale);
    assert_eq!(expected_liquidity_atoms, 1_250_000);
    let raw_atoms = collateral_to_liquidity_atoms(certificate, liquidity, supply).unwrap();
    assert_eq!(raw_atoms, vector_one.get("expected_raw_atoms").as_u128());
    let exact = certificate_to_token_amount(certificate, liquidity, supply, decimals).unwrap();
    assert_eq!(exact.as_str(), vector_one.get("expected").as_str());

    // Vectors 2 and 2.25: borrow accrual with factor 1 -> 1 and 1 -> 1.125.
    for id in ["2", "2.25"] {
        let vector = by_id(id);
        let inputs = vector.get("inputs");
        let stored_atoms = inputs.get("stored_borrow_atoms").as_u128();
        let old_factor = ScaledFactor::from_u128_sf(
            inputs
                .get("old_cumulative_factor_sf")
                .as_str()
                .parse()
                .unwrap(),
        );
        let new_factor = ScaledFactor::from_u128_sf(
            inputs
                .get("current_cumulative_factor_sf")
                .as_str()
                .parse()
                .unwrap(),
        );
        let decimals = u8::try_from(inputs.get("token_decimals").as_u64()).unwrap();
        let stored_sf = stored_atoms.checked_mul(SCALE_SF).unwrap();
        let accrued =
            accrue_borrow_to_token_amount(stored_sf, old_factor, new_factor, decimals).unwrap();
        assert_eq!(accrued.as_str(), vector.get("expected").as_str());
        assert_eq!(
            accrue_borrow_sf(stored_sf, old_factor, new_factor).unwrap(),
            decimal_to_atoms(vector.get("expected").as_str(), decimals) as u128 * SCALE_SF
        );
    }

    // Tiny non-zero amounts and lowest fixed-point units remain exact.
    for id in ["0.000000001", "lowest_fixed_point_unit"] {
        let vector = by_id(id);
        let inputs = vector.get("inputs");
        let atoms = inputs.get("raw_atoms").as_u128();
        let decimals = u8::try_from(inputs.get("token_decimals").as_u64()).unwrap();
        let rendered = render_atoms(atoms, decimals);
        assert_eq!(rendered.as_str(), vector.get("expected").as_str());
        assert_ne!(rendered.as_str(), "0");
    }

    // Missing/zero separation and negative ratio text stay distinct.
    assert_eq!(render_atoms(0, 6).as_str(), "0");
    assert!(
        ExactDecimal::parse("-0.0446")
            .unwrap()
            .as_str()
            .starts_with('-'),
        "negative ratio text remains negative"
    );
    let semantics = by_id("missing_and_true_zero");
    assert_eq!(semantics.get("inputs").get("zero").as_str(), "0");
    assert_eq!(semantics.get("expected").get("zero").as_str(), "known 0");
    assert!(
        semantics
            .get("expected")
            .get("source_null")
            .as_str()
            .contains("Null")
    );

    // Checked arithmetic errors are explicit and never wrap or round silently.
    assert_eq!(
        liquidity_sf(10, 0, 11 * SCALE_SF, 0, 0),
        Err(FixedPointError::Underflow)
    );
    assert_eq!(
        certificate_to_token_amount(1, SCALE_SF, 0, 6),
        Err(FixedPointError::NonZeroWithoutSupply)
    );
    assert_eq!(
        accrue_borrow_sf(
            1,
            ScaledFactor::from_u128_sf(SCALE_SF),
            ScaledFactor::from_u128_sf(SCALE_SF - 1)
        ),
        Err(FixedPointError::FactorRegression)
    );
    assert_eq!(
        accrue_borrow_sf(
            1,
            ScaledFactor::from_u128_sf(0),
            ScaledFactor::from_u128_sf(SCALE_SF)
        ),
        Err(FixedPointError::ZeroFactor)
    );
    assert_eq!(
        accrue_borrow_sf(
            u128::MAX,
            ScaledFactor::from_u128_sf(SCALE_SF),
            ScaledFactor::from_u128_sf(2 * SCALE_SF)
        ),
        Err(FixedPointError::Overflow)
    );
    let different_basis = ScaledFactor::from_parts(WideUint::from_u128(SCALE_SF), 59);
    assert_eq!(
        accrue_borrow_sf(1, different_basis, ScaledFactor::one()),
        Err(FixedPointError::BasisMismatch)
    );

    assert_eq!(
        decode_obligation(&vec![0u8; OBLIGATION_DATA_LEN])
            .unwrap_err()
            .description(),
        "account discriminator does not match the expected KLend layout"
    );
    assert_eq!(
        decode_reserve(&vec![0u8; RESERVE_DATA_LEN])
            .unwrap_err()
            .description(),
        "account discriminator does not match the expected KLend layout"
    );
    assert_eq!(OBLIGATION_DISCRIMINATOR, LOCAL_OBL_DISC);
    assert_eq!(RESERVE_DISCRIMINATOR, LOCAL_RES_DISC);
    assert_eq!(OBLIGATION_DATA_LEN, LOCAL_OBL_LEN);
    assert_eq!(RESERVE_DATA_LEN, LOCAL_RES_LEN);
}

// ---------------------------------------------------------------------------
// T1 synthetic wallet fixture: cross-market enumeration and exact amounts
// ---------------------------------------------------------------------------

struct ExpectedLine {
    obligation: String,
    direction: Direction,
    mint: String,
    reserve: String,
    decimals: u8,
    amount: String,
}

struct SyntheticWorld {
    raw_pages: Vec<Vec<ChainAccount>>,
    reserves: Vec<ChainAccount>,
    expected_lines: Vec<ExpectedLine>,
    expected_obligations: BTreeSet<String>,
}

fn build_synthetic_world() -> SyntheticWorld {
    let fixture_value = fixture("synthetic-wallet-a.json");
    let wallet = fixture_value.get("wallet").as_str().to_string();
    let pages = fixture_value.get("pages").as_arr();
    let expected_obligations: BTreeSet<String> = fixture_value
        .get("expected_unique_accounts")
        .as_arr()
        .iter()
        .map(|value| value.as_str().to_string())
        .collect();

    // The synthetic portfolio fixture reuses fictional reserve labels across
    // markets; on-chain reserves are market-scoped, so the simulated KLend
    // world assigns distinct reserve accounts per market while preserving
    // fixture mints, decimals, markets, obligations and amounts.
    let mut reserve_map: BTreeMap<(String, String, String), (String, u8)> = BTreeMap::new();
    let mut next_reserve_seed = 0x40u8;
    let first_market = pages[0].get("records").as_arr()[0]
        .get("market")
        .as_str()
        .to_string();
    for page in pages {
        for record in page.get("records").as_arr() {
            let market = record.get("market").as_str().to_string();
            for line in record.get("lines").as_arr() {
                let fixture_reserve = line.get("reserve").as_str().to_string();
                let mint = line.get("mint").as_str().to_string();
                let decimals = u8::try_from(line.get("decimals").as_u64()).unwrap();
                reserve_map
                    .entry((market.clone(), fixture_reserve.clone(), mint))
                    .or_insert_with(|| {
                        let actual = if market == first_market {
                            fixture_reserve
                        } else {
                            let generated = address_from_seed(next_reserve_seed);
                            next_reserve_seed += 1;
                            generated
                        };
                        (actual, decimals)
                    });
            }
        }
    }

    let mut reserves = Vec::new();
    let mut reserve_specs: BTreeMap<String, ReserveSpec> = BTreeMap::new();
    for ((market, _fixture_reserve, mint), (actual, decimals)) in &reserve_map {
        reserve_specs.entry(actual.clone()).or_insert_with(|| {
            let mut spec = ReserveSpec::simple(actual, market, mint, *decimals, 1000);
            spec.factor = SCALE_SF + SCALE_SF / 4;
            spec
        });
    }
    for spec in reserve_specs.values() {
        reserves.push(spec.raw());
    }

    let mut raw_pages = Vec::new();
    let mut expected_lines = Vec::new();
    for page in pages {
        let mut page_accounts = Vec::new();
        for record in page.get("records").as_arr() {
            let market = record.get("market").as_str().to_string();
            let obligation_address = record.get("obligation").as_str().to_string();
            let record_owner = record
                .opt("wallet")
                .map(|value| value.as_str().to_string())
                .unwrap_or_else(|| wallet.clone());
            let mut deposits = Vec::new();
            let mut borrows = Vec::new();
            for line in record.get("lines").as_arr() {
                let direction = line.get("direction").as_str();
                let mint = line.get("mint").as_str().to_string();
                let fixture_reserve = line.get("reserve").as_str().to_string();
                let decimals = u8::try_from(line.get("decimals").as_u64()).unwrap();
                let amount = line.get("amount").as_str().to_string();
                let (actual_reserve, _) = reserve_map
                    .get(&(market.clone(), fixture_reserve.clone(), mint.clone()))
                    .cloned()
                    .unwrap();
                let expected_atoms = decimal_to_atoms(&amount, decimals);
                match direction {
                    "deposit" => deposits.push(DepositSpec {
                        reserve: actual_reserve.clone(),
                        certificate_atoms: expected_atoms,
                    }),
                    "borrow" => {
                        // Reserve factor is 1.25; store the pre-accrual amount
                        // so the accrued result equals the fixture amount.
                        assert_eq!((expected_atoms * 4) % 5, 0);
                        let stored_atoms = expected_atoms * 4 / 5;
                        borrows.push(BorrowSpec {
                            reserve: actual_reserve.clone(),
                            borrowed_amount_sf: u128::from(stored_atoms) * SCALE_SF,
                            factor: SCALE_SF,
                        });
                    }
                    other => panic!("unexpected direction {other}"),
                }
                if record.opt("duplicate_of").is_none()
                    && record_owner == wallet
                    && record.get("record_id").as_str().starts_with('A')
                {
                    expected_lines.push(ExpectedLine {
                        obligation: obligation_address.clone(),
                        direction: if direction == "deposit" {
                            Direction::Deposit
                        } else {
                            Direction::Borrow
                        },
                        mint,
                        reserve: actual_reserve,
                        decimals,
                        amount,
                    });
                }
            }
            let spec = ObligationSpec {
                address: obligation_address,
                program_owner: PROGRAM_ID.to_string(),
                market,
                owner: record_owner,
                pending_owner: None,
                deposits,
                borrows,
                slot: 1000,
                timestamp: 1_700_000_000,
                tag: 0,
            };
            page_accounts.push(spec.raw());
        }
        raw_pages.push(page_accounts);
    }

    SyntheticWorld {
        raw_pages,
        reserves,
        expected_lines,
        expected_obligations,
    }
}

fn run_pages(raw_pages: &[Vec<ChainAccount>], reserves: &[ChainAccount]) -> ExternalEvidence {
    let mut pages = Vec::new();
    for (index, accounts) in raw_pages.iter().enumerate() {
        let next_cursor = if index + 1 < raw_pages.len() {
            Some(format!("page-{}", index + 2))
        } else {
            None
        };
        pages.push(ScanPage::Page {
            accounts: accounts.clone(),
            next_cursor,
            context_slot: Some(Slot(1000)),
        });
    }
    let request = read_request(WALLET_A, PROGRAM_ID);
    let mut source = ScriptedSource::new(pages, reserves.to_vec());
    collect_klend_evidence(&request, &mut source)
}

fn observation_signatures(evidence: &ExternalEvidence) -> Vec<String> {
    let mut signatures: Vec<String> = evidence
        .observations
        .iter()
        .map(|observation| format!("{observation:?}"))
        .collect();
    signatures.sort();
    signatures
}

#[test]
fn synthetic_wallet_fixture_enumerates_cross_market_accounts_without_duplicates() {
    let world = build_synthetic_world();
    let fixture_value = fixture("synthetic-wallet-a.json");
    let wallet = fixture_value.get("wallet").as_str();

    let evidence = run_pages(&world.raw_pages, &world.reserves);
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    assert!(evidence.issues.is_empty(), "issues: {:?}", evidence.issues);
    assert!(evidence.unexamined.is_empty());
    assert_eq!(
        evidence.observed_at,
        Timestamp::from_millis(1_700_000_000_000)
    );
    assert_eq!(
        evidence.slot_range,
        Some(kamino_agent_data::shapes::SlotRange::new(
            Some(Slot(1000)),
            Some(Slot(1000))
        ))
    );

    let evidence_accounts: BTreeSet<String> = evidence
        .accounts
        .iter()
        .map(|account| account.obligation.0.clone())
        .collect();
    assert_eq!(evidence_accounts, world.expected_obligations);
    assert_eq!(evidence.accounts.len(), 3, "exactly A1, A2, A3");
    for account in &evidence.accounts {
        assert!(account.program_owner_verified);
        assert!(account.wallet_owner_verified);
        assert!(account.market_verified);
        assert!(account.layout_supported);
        assert_eq!(account.program_owner.as_str(), PROGRAM_ID);
        assert_eq!(account.wallet_owner.as_str(), wallet);
        assert_eq!(account.layout, "klend-obligation-v1.28.1");
    }

    // Every fixture expected account line is present exactly once with mint,
    // reserve, direction, unit and exact decimal amount preserved.
    let mut seen_lines: BTreeSet<(String, String, String, String)> = BTreeSet::new();
    for expected in &world.expected_lines {
        let field = match expected.direction {
            Direction::Deposit => "borrowing.deposit_quantity",
            Direction::Borrow => "borrowing.borrow_quantity",
            _ => unreachable!(),
        };
        let matches: Vec<&Observation> = evidence
            .observations
            .iter()
            .filter(|observation| {
                subject_obligation(observation) == Some(expected.obligation.as_str())
                    && observation.field.as_str() == field
                    && observation.line.as_ref().is_some_and(|line| {
                        line.direction == expected.direction
                            && line.mint.0 == expected.mint
                            && line.reserve == Some(AccountId::new(expected.reserve.clone()))
                    })
            })
            .collect();
        assert_eq!(
            matches.len(),
            1,
            "expected one line for {:?} {} {}",
            expected.direction,
            expected.obligation,
            expected.mint
        );
        let observation = matches[0];
        assert_eq!(
            observation.value,
            ObservationValue::Decimal(ExactDecimal::parse(expected.amount.clone()).unwrap())
        );
        assert_eq!(observation.unit, Unit::TokenAmount(expected.decimals));
        assert!(seen_lines.insert((
            expected.obligation.clone(),
            format!("{:?}", expected.direction),
            expected.mint.clone(),
            expected.reserve.clone(),
        )));
    }
    assert_eq!(seen_lines.len(), 6, "A1 two, A2 one, A3 three lines");
    let quantity_observations = evidence
        .observations
        .iter()
        .filter(|observation| {
            matches!(
                observation.field.as_str(),
                "borrowing.deposit_quantity" | "borrowing.borrow_quantity"
            )
        })
        .count();
    assert_eq!(quantity_observations, 6);

    // The fixture's expected labeled accounts agree with the exact amounts.
    let expected_accounts = fixture_value.get("expected_accounts").as_arr();
    for entry in expected_accounts {
        let label = entry.get("label").as_str();
        let record = fixture_value
            .get("pages")
            .as_arr()
            .iter()
            .flat_map(|page| page.get("records").as_arr())
            .find(|record| record.get("record_id").as_str() == label)
            .unwrap();
        let obligation = record.get("obligation").as_str();
        for bucket in ["deposit", "borrow"] {
            let expected_bucket = entry.get(bucket).as_arr();
            let expected_lines: Vec<&Json> = record
                .get("lines")
                .as_arr()
                .iter()
                .filter(|line| line.get("direction").as_str() == bucket)
                .collect();
            assert_eq!(expected_bucket.len(), expected_lines.len());
            for expected in expected_bucket {
                let symbol = expected.get("symbol").as_str();
                let amount = expected.get("amount").as_str();
                let line = expected_lines
                    .iter()
                    .find(|line| line.get("mint_symbol").as_str() == symbol)
                    .unwrap();
                assert_eq!(line.get("amount").as_str(), amount);
                let direction = if bucket == "deposit" {
                    Direction::Deposit
                } else {
                    Direction::Borrow
                };
                let observation =
                    observation_for(&evidence, obligation, direction, line.get("mint").as_str())
                        .unwrap();
                assert_eq!(
                    observation.value,
                    ObservationValue::Decimal(ExactDecimal::parse(amount).unwrap())
                );
            }
        }
    }

    // Duplicate A1, other-wallet account and empty account are not positions.
    assert!(!evidence.observations.iter().any(|observation| {
        subject_obligation(observation) == Some("skJQSS6csSHJzZfcZToe3gyN8M2BMKnbH1YYY2wNTbV")
            || subject_obligation(observation)
                == Some("wei3wABWhvzigge84jFXySCd8untJRhB9KS3jLw6GFq")
    }));
    // A3 lives in the halted market page and is still included.
    assert_eq!(
        evidence
            .accounts
            .iter()
            .filter(|account| {
                account.obligation.as_str() == "oqtkwi1j2wZuJSh74CMk7wk77nFUQDt1Qhf3Liweew9"
            })
            .count(),
        1
    );
    let a1_occurrences = evidence
        .observations
        .iter()
        .filter(|observation| {
            subject_obligation(observation) == Some("g35TxFqwMx95vCk63fTxGTHb6ei4W24qg5t2x6xD3cT")
                && observation.field.as_str() == "borrowing.deposit_quantity"
        })
        .count();
    assert_eq!(a1_occurrences, 1, "duplicate A1 is counted once");

    // Reordering records and pages changes nothing about the account set or facts.
    let mut reordered_pages: Vec<Vec<ChainAccount>> = world
        .raw_pages
        .iter()
        .map(|page| {
            let mut accounts = page.clone();
            accounts.reverse();
            accounts
        })
        .collect();
    reordered_pages.reverse();
    let reordered = run_pages(&reordered_pages, &world.reserves);
    assert_eq!(reordered.outcome, EvidenceOutcome::Complete);
    let reordered_accounts: BTreeSet<String> = reordered
        .accounts
        .iter()
        .map(|account| account.obligation.0.clone())
        .collect();
    assert_eq!(reordered_accounts, evidence_accounts);
    assert_eq!(
        observation_signatures(&reordered),
        observation_signatures(&evidence)
    );
}

// ---------------------------------------------------------------------------
// Invalid layout, ownership and reserve gaps
// ---------------------------------------------------------------------------

fn simple_scenario(
    obligation: &ObligationSpec,
    reserves: Vec<ReserveSpec>,
    reserve_overrides: Vec<(String, AccountResponse)>,
) -> ExternalEvidence {
    scenario_with_context(obligation, reserves, reserve_overrides, Some(Slot(1000)))
}

fn scenario_with_context(
    obligation: &ObligationSpec,
    reserves: Vec<ReserveSpec>,
    reserve_overrides: Vec<(String, AccountResponse)>,
    context_slot: Option<Slot>,
) -> ExternalEvidence {
    scenario_with_raw_account(
        obligation.raw(),
        &obligation.owner,
        reserves,
        reserve_overrides,
        context_slot,
    )
}

fn scenario_with_raw_account(
    raw: ChainAccount,
    owner: &str,
    reserves: Vec<ReserveSpec>,
    reserve_overrides: Vec<(String, AccountResponse)>,
    context_slot: Option<Slot>,
) -> ExternalEvidence {
    let reserve_accounts: Vec<ChainAccount> = reserves.iter().map(ReserveSpec::raw).collect();
    let mut source = ScriptedSource::new(
        vec![ScanPage::Page {
            accounts: vec![raw],
            next_cursor: None,
            context_slot,
        }],
        reserve_accounts,
    );
    for (address, response) in reserve_overrides {
        source = source.with_response(&address, response);
    }
    let request = read_request(owner, PROGRAM_ID);
    collect_klend_evidence(&request, &mut source)
}

fn base_addresses() -> (String, String, String, String, String) {
    (
        address_from_seed(1), // market
        address_from_seed(2), // mint
        address_from_seed(3), // reserve
        address_from_seed(4), // obligation
        address_from_seed(5), // unrelated wallet
    )
}

fn base_obligation(
    market: &str,
    owner: &str,
    obligation: &str,
    reserve: &str,
    slot: u64,
) -> ObligationSpec {
    ObligationSpec {
        address: obligation.to_string(),
        program_owner: PROGRAM_ID.to_string(),
        market: market.to_string(),
        owner: owner.to_string(),
        pending_owner: None,
        deposits: vec![DepositSpec {
            reserve: reserve.to_string(),
            certificate_atoms: 1_000_000,
        }],
        borrows: Vec::new(),
        slot,
        timestamp: 1_700_000_000,
        tag: 0,
    }
}

#[test]
fn invalid_layout_and_owner_or_converter_gaps_are_explicit() {
    let (market, mint, reserve, obligation, unrelated_wallet) = base_addresses();
    let wallet = address_from_seed(6);
    let base_reserve = ReserveSpec::simple(&reserve, &market, &mint, 6, 1000);
    let base_ob = base_obligation(&market, &wallet, &obligation, &reserve, 1000);

    // Valid A1 plus a malformed account: usable facts stay, decode gap is explicit.
    let bad_address = address_from_seed(9);
    let bad_raw = raw_account(&bad_address, PROGRAM_ID, vec![1, 2, 3], Some(Slot(1000)));
    let mut source = ScriptedSource::new(
        vec![ScanPage::Page {
            accounts: vec![base_ob.raw(), bad_raw.clone()],
            next_cursor: None,
            context_slot: Some(Slot(1000)),
        }],
        vec![base_reserve.raw()],
    );
    let evidence = collect_klend_evidence(&read_request(&wallet, PROGRAM_ID), &mut source);
    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::SourceFailed)
    );
    assert_eq!(evidence.accounts.len(), 1);
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::DecodeFailure
    ));
    assert!(
        evidence
            .unexamined
            .iter()
            .any(|scope| scope.description.contains(&bad_address))
    );
    let deposit = observation_for(&evidence, &obligation, Direction::Deposit, &mint).unwrap();
    assert!(matches!(deposit.value, ObservationValue::Decimal(_)));

    // Only malformed data: never a complete empty account.
    let mut source = ScriptedSource::new(
        vec![ScanPage::Page {
            accounts: vec![bad_raw],
            next_cursor: None,
            context_slot: Some(Slot(1000)),
        }],
        vec![],
    );
    let evidence = collect_klend_evidence(&read_request(&wallet, PROGRAM_ID), &mut source);
    assert_eq!(evidence.outcome, EvidenceOutcome::Failed);
    assert!(evidence.accounts.is_empty());
    assert!(evidence.observations.is_empty());
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::DecodeFailure
    ));
    assert!(!evidence.unexamined.is_empty());

    // Obligation program owner mismatch is a gap, not an account.
    let mut wrong_owner_ob = base_ob.clone();
    wrong_owner_ob.program_owner = address_from_seed(77);
    let evidence = simple_scenario(&wrong_owner_ob, vec![base_reserve.clone()], vec![]);
    assert_eq!(evidence.outcome, EvidenceOutcome::Failed);
    assert!(evidence.accounts.is_empty());
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::OwnerMismatch
    ));

    // Missing reserve converter: account fact remains, amount is Missing not zero.
    let evidence = simple_scenario(&base_ob, vec![], vec![]);
    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::SourceFailed)
    );
    assert_eq!(evidence.accounts.len(), 1);
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::MissingConverter
    ));
    let deposit = observation_for(&evidence, &obligation, Direction::Deposit, &mint);
    assert!(
        deposit.is_none(),
        "no fake mint line when reserve is unavailable"
    );
    let missing_deposit = evidence
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
        .unwrap();
    assert_missing_not_zero(missing_deposit);
    assert_eq!(
        missing_deposit.value,
        ObservationValue::Missing(MissingReason::RateUnavailable)
    );

    // Reserve program owner mismatch.
    let mut wrong_owner_reserve = base_reserve.clone();
    wrong_owner_reserve.program_owner = address_from_seed(78);
    let evidence = simple_scenario(&base_ob, vec![wrong_owner_reserve], vec![]);
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::OwnerMismatch
    ));
    let missing_deposit = evidence
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
        .unwrap();
    assert_missing_not_zero(missing_deposit);

    // Reserve belongs to a different market.
    let other_market = unrelated_wallet;
    let mut wrong_market_reserve = base_reserve.clone();
    wrong_market_reserve.market = other_market;
    let evidence = simple_scenario(&base_ob, vec![wrong_market_reserve], vec![]);
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::OwnerMismatch
    ));
    assert!(!evidence.accounts[0].market_verified);
    let deposit = observation_for(&evidence, &obligation, Direction::Deposit, &mint).unwrap();
    assert_missing_not_zero(deposit);

    // Unsupported reserve layout version.
    let mut unsupported_reserve = base_reserve.clone();
    unsupported_reserve.version = 2;
    let evidence = simple_scenario(&base_ob, vec![unsupported_reserve], vec![]);
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::LayoutUnsupported
    ));
    let missing_deposit = evidence
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
        .unwrap();
    assert_missing_not_zero(missing_deposit);

    // Reserve read timeout remains a gap and a Missing value.
    let evidence = simple_scenario(
        &base_ob,
        vec![],
        vec![(
            reserve.clone(),
            AccountResponse::Failed {
                reason: StopReason::Timeout,
                context_slot: None,
            },
        )],
    );
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::Timeout
    ));
    let missing_deposit = evidence
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
        .unwrap();
    assert_missing_not_zero(missing_deposit);
}

// ---------------------------------------------------------------------------
// Regressing rate, overflow, zero supply and cross-time proving
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn borrow_scenario(
    market: &str,
    mint: &str,
    reserve: &str,
    obligation: &str,
    wallet: &str,
    obligation_slot: u64,
    reserve_slot: u64,
    account_factor: u128,
    reserve_factor: u128,
    stored_atoms: u128,
) -> ExternalEvidence {
    let obligation_spec = ObligationSpec {
        address: obligation.to_string(),
        program_owner: PROGRAM_ID.to_string(),
        market: market.to_string(),
        owner: wallet.to_string(),
        pending_owner: None,
        deposits: Vec::new(),
        borrows: vec![BorrowSpec {
            reserve: reserve.to_string(),
            borrowed_amount_sf: stored_atoms * SCALE_SF,
            factor: account_factor,
        }],
        slot: obligation_slot,
        timestamp: 1_700_000_000,
        tag: 0,
    };
    let mut reserve_spec = ReserveSpec::simple(reserve, market, mint, 6, reserve_slot);
    reserve_spec.factor = reserve_factor;
    simple_scenario(&obligation_spec, vec![reserve_spec], vec![])
}

#[test]
fn regressing_rates_overflow_and_unprovable_cross_time_are_gaps() {
    let (market, mint, reserve, obligation, _) = base_addresses();
    let wallet = address_from_seed(6);

    // Factor regression: reserve factor lower than obligation factor.
    let evidence = borrow_scenario(
        &market,
        &mint,
        &reserve,
        &obligation,
        &wallet,
        1000,
        1000,
        SCALE_SF + SCALE_SF / 8,
        SCALE_SF,
        2_000_000,
    );
    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::SourceFailed)
    );
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::InterestRegression
    ));
    let borrow = observation_for(&evidence, &obligation, Direction::Borrow, &mint).unwrap();
    assert_missing_not_zero(borrow);
    assert_eq!(
        borrow.value,
        ObservationValue::Missing(MissingReason::RateUnavailable)
    );

    // Old obligation factor zero.
    let evidence = borrow_scenario(
        &market,
        &mint,
        &reserve,
        &obligation,
        &wallet,
        1000,
        1000,
        0,
        SCALE_SF,
        2_000_000,
    );
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::RateUnavailable
    ));
    let borrow = observation_for(&evidence, &obligation, Direction::Borrow, &mint).unwrap();
    assert_missing_not_zero(borrow);

    // Checked-wide overflow during accrual.
    let obligation_spec = ObligationSpec {
        address: obligation.clone(),
        program_owner: PROGRAM_ID.to_string(),
        market: market.clone(),
        owner: wallet.clone(),
        pending_owner: None,
        deposits: Vec::new(),
        borrows: vec![BorrowSpec {
            reserve: reserve.clone(),
            borrowed_amount_sf: u128::MAX,
            factor: SCALE_SF,
        }],
        slot: 1000,
        timestamp: 1_700_000_000,
        tag: 0,
    };
    let mut reserve_spec = ReserveSpec::simple(&reserve, &market, &mint, 6, 1000);
    reserve_spec.factor = 2 * SCALE_SF;
    let evidence = simple_scenario(&obligation_spec, vec![reserve_spec], vec![]);
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::Overflow
    ));
    let borrow = observation_for(&evidence, &obligation, Direction::Borrow, &mint).unwrap();
    assert_missing_not_zero(borrow);

    // Deposit conversion uses the query-time reserve exchange rate: a newer
    // reserve slot converts exactly and does not require equal slots.
    let cross_deposit = ObligationSpec {
        address: obligation.clone(),
        program_owner: PROGRAM_ID.to_string(),
        market: market.clone(),
        owner: wallet.clone(),
        pending_owner: None,
        deposits: vec![DepositSpec {
            reserve: reserve.clone(),
            certificate_atoms: 1_000_000,
        }],
        borrows: Vec::new(),
        slot: 100,
        timestamp: 1_700_000_000,
        tag: 0,
    };
    let mut later_reserve = ReserveSpec::simple(&reserve, &market, &mint, 6, 101);
    later_reserve.collateral_supply = 1_000_000;
    later_reserve.available_atoms = 1_000_000;
    let evidence = simple_scenario(&cross_deposit, vec![later_reserve.clone()], vec![]);
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    assert!(evidence.issues.is_empty());
    let deposit = observation_for(&evidence, &obligation, Direction::Deposit, &mint).unwrap();
    assert_eq!(
        deposit.value,
        ObservationValue::Decimal(ExactDecimal::parse("1").unwrap())
    );

    // A reserve older than the obligation remains a stale gap, never zero.
    let mut stale_deposit = cross_deposit;
    stale_deposit.slot = 101;
    let mut earlier_reserve = later_reserve;
    earlier_reserve.slot = 100;
    let evidence = simple_scenario(&stale_deposit, vec![earlier_reserve], vec![]);
    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::SourceFailed)
    );
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::StaleData
    ));
    let deposit = observation_for(&evidence, &obligation, Direction::Deposit, &mint).unwrap();
    assert_missing_not_zero(deposit);
    assert_eq!(
        deposit.value,
        ObservationValue::Missing(MissingReason::Stale)
    );

    // Borrow accrual across time is provable when the reserve factor is later
    // and non-regressing; the exact vector 2.25 is produced.
    let evidence = borrow_scenario(
        &market,
        &mint,
        &reserve,
        &obligation,
        &wallet,
        100,
        101,
        SCALE_SF,
        SCALE_SF + SCALE_SF / 8,
        2_000_000,
    );
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    assert!(evidence.issues.is_empty());
    let borrow = observation_for(&evidence, &obligation, Direction::Borrow, &mint).unwrap();
    assert_eq!(
        borrow.value,
        ObservationValue::Decimal(ExactDecimal::parse("2.25").unwrap())
    );

    // Reserve data earlier than the obligation cannot prove current accrual
    // even when the factor value itself does not regress.
    let evidence = borrow_scenario(
        &market,
        &mint,
        &reserve,
        &obligation,
        &wallet,
        101,
        100,
        SCALE_SF,
        SCALE_SF,
        2_000_000,
    );
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::StaleData
    ));
    let borrow = observation_for(&evidence, &obligation, Direction::Borrow, &mint).unwrap();
    assert_eq!(
        borrow.value,
        ObservationValue::Missing(MissingReason::Stale)
    );

    // Nonzero position with zero collateral supply is a contradiction, not zero.
    let zero_supply_ob = ObligationSpec {
        address: obligation.clone(),
        program_owner: PROGRAM_ID.to_string(),
        market: market.clone(),
        owner: wallet.clone(),
        pending_owner: None,
        deposits: vec![DepositSpec {
            reserve: reserve.clone(),
            certificate_atoms: 1_000_000,
        }],
        borrows: Vec::new(),
        slot: 1000,
        timestamp: 1_700_000_000,
        tag: 0,
    };
    let mut zero_supply_reserve = ReserveSpec::simple(&reserve, &market, &mint, 6, 1000);
    zero_supply_reserve.available_atoms = 1_000_000;
    zero_supply_reserve.collateral_supply = 0;
    let evidence = simple_scenario(&zero_supply_ob, vec![zero_supply_reserve], vec![]);
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::ConflictingObservation
    ));
    let deposit = observation_for(&evidence, &obligation, Direction::Deposit, &mint).unwrap();
    assert_missing_not_zero(deposit);

    // Reserve fee buckets exceeding liquidity is a checked underflow gap.
    let mut fee_overflow_reserve = ReserveSpec::simple(&reserve, &market, &mint, 6, 1000);
    fee_overflow_reserve.available_atoms = 1_000_000;
    fee_overflow_reserve.collateral_supply = 1_000_000;
    fee_overflow_reserve.protocol_fee_sf = 2_000_000 * SCALE_SF;
    let evidence = simple_scenario(&zero_supply_ob, vec![fee_overflow_reserve], vec![]);
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::ConflictingObservation
    ));
    let deposit = observation_for(&evidence, &obligation, Direction::Deposit, &mint).unwrap();
    assert_missing_not_zero(deposit);
}

// ---------------------------------------------------------------------------
// Deposit query-time reserve conversion and slot chronology (amendments A1)
// ---------------------------------------------------------------------------

fn timing_reserve_spec(
    fixture_value: &Json,
    address: &str,
    market: &str,
    mint: &str,
    slot: u64,
) -> ReserveSpec {
    let reserve = fixture_value.get("reserve");
    let decimals = u8::try_from(reserve.get("mint_decimals").as_u64()).unwrap();
    let mut spec = ReserveSpec::simple(address, market, mint, decimals, slot);
    spec.timestamp = u32::try_from(reserve.get("last_update_timestamp").as_u64()).unwrap();
    spec.available_atoms = reserve.get("available_atoms").as_u64();
    spec.borrowed_sf = reserve.get("borrowed_atoms").as_u128() * SCALE_SF;
    spec.protocol_fee_sf = reserve.get("protocol_fee_atoms").as_u128() * SCALE_SF;
    spec.referrer_fee_sf = reserve.get("cumulative_referral_fee_atoms").as_u128() * SCALE_SF;
    spec.pending_fee_sf = reserve.get("pending_referral_fee_atoms").as_u128() * SCALE_SF;
    spec.collateral_supply = reserve.get("collateral_supply_atoms").as_u64();
    spec
}

#[test]
fn deposit_timing_converts_query_time_reserve_rate_across_slots() {
    let timing = fixture("klend-deposit-timing.json");
    let (market, mint, reserve, obligation, _) = base_addresses();
    let wallet = address_from_seed(6);
    let reserve_fixture = timing.get("reserve");
    let reserve_slot = reserve_fixture.get("slot").as_u64();
    let reserve_timestamp =
        u32::try_from(reserve_fixture.get("last_update_timestamp").as_u64()).unwrap();
    let decimals = u8::try_from(reserve_fixture.get("mint_decimals").as_u64()).unwrap();

    for entry in timing.get("obligations").as_arr() {
        let obligation_slot = entry.get("slot").as_u64();
        let obligation_timestamp =
            u32::try_from(entry.get("last_update_timestamp").as_u64()).unwrap();
        assert!(
            obligation_slot < reserve_slot,
            "fixture models a newer reserve"
        );
        let obligation_spec = ObligationSpec {
            address: obligation.clone(),
            program_owner: PROGRAM_ID.to_string(),
            market: market.clone(),
            owner: wallet.clone(),
            pending_owner: None,
            deposits: vec![DepositSpec {
                reserve: reserve.clone(),
                certificate_atoms: entry.get("certificate_atoms").as_u64(),
            }],
            borrows: Vec::new(),
            slot: obligation_slot,
            timestamp: obligation_timestamp,
            tag: 0,
        };
        let evidence = scenario_with_context(
            &obligation_spec,
            vec![timing_reserve_spec(
                &timing,
                &reserve,
                &market,
                &mint,
                reserve_slot,
            )],
            vec![],
            Some(Slot(reserve_slot)),
        );
        assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
        assert!(evidence.issues.is_empty(), "issues: {:?}", evidence.issues);
        assert!(!has_issue(&evidence, IssueCode::StaleData));

        let deposit = observation_for(&evidence, &obligation, Direction::Deposit, &mint).unwrap();
        assert_eq!(
            deposit.value,
            ObservationValue::Decimal(
                ExactDecimal::parse(entry.get("expected_token_amount").as_str()).unwrap()
            )
        );
        assert_eq!(deposit.unit, Unit::TokenAmount(decimals));
        assert_eq!(deposit.slot, Some(Slot(reserve_slot)));
        assert_eq!(
            deposit.data_time,
            Some(Timestamp::from_millis(i64::from(reserve_timestamp) * 1_000))
        );

        // Account evidence and identity observations keep the obligation
        // slot/time; the report slot range keeps both source slots.
        assert_eq!(evidence.accounts.len(), 1);
        assert_eq!(evidence.accounts[0].slot, Some(Slot(obligation_slot)));
        let identity = evidence
            .observations
            .iter()
            .find(|observation| observation.field.as_str() == "borrowing.account")
            .unwrap();
        assert_eq!(identity.slot, Some(Slot(obligation_slot)));
        assert_eq!(
            identity.data_time,
            Some(Timestamp::from_millis(
                i64::from(obligation_timestamp) * 1_000
            ))
        );
        assert_eq!(
            evidence.slot_range,
            Some(SlotRange::new(
                Some(Slot(obligation_slot)),
                Some(Slot(reserve_slot))
            ))
        );
    }

    // Equal obligation and reserve slots still convert.
    let equal_slot = reserve_slot;
    let equal_spec = ObligationSpec {
        address: obligation.clone(),
        program_owner: PROGRAM_ID.to_string(),
        market: market.clone(),
        owner: wallet.clone(),
        pending_owner: None,
        deposits: vec![DepositSpec {
            reserve: reserve.clone(),
            certificate_atoms: 800_000,
        }],
        borrows: Vec::new(),
        slot: equal_slot,
        timestamp: reserve_timestamp - 10,
        tag: 0,
    };
    let evidence = scenario_with_context(
        &equal_spec,
        vec![timing_reserve_spec(
            &timing, &reserve, &market, &mint, equal_slot,
        )],
        vec![],
        Some(Slot(equal_slot)),
    );
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    assert!(evidence.issues.is_empty(), "issues: {:?}", evidence.issues);
    let deposit = observation_for(&evidence, &obligation, Direction::Deposit, &mint).unwrap();
    assert_eq!(
        deposit.value,
        ObservationValue::Decimal(ExactDecimal::parse("1").unwrap())
    );
    assert_eq!(deposit.slot, Some(Slot(equal_slot)));
    assert_eq!(evidence.accounts[0].slot, Some(Slot(equal_slot)));
    assert_eq!(
        evidence.slot_range,
        Some(SlotRange::new(
            Some(Slot(equal_slot)),
            Some(Slot(equal_slot))
        ))
    );
}

#[test]
fn deposit_timing_preserves_gaps_and_borrow_chronology() {
    let timing = fixture("klend-deposit-timing.json");
    let (market, mint, reserve, obligation, other_market) = base_addresses();
    let wallet = address_from_seed(6);
    let reserve_slot = timing.get("reserve").get("slot").as_u64();
    let obligation_slot = timing.get("obligations").as_arr()[0].get("slot").as_u64();
    let obligation_timestamp = u32::try_from(
        timing.get("obligations").as_arr()[0]
            .get("last_update_timestamp")
            .as_u64(),
    )
    .unwrap();
    let deposit_obligation = ObligationSpec {
        address: obligation.clone(),
        program_owner: PROGRAM_ID.to_string(),
        market: market.clone(),
        owner: wallet.clone(),
        pending_owner: None,
        deposits: vec![DepositSpec {
            reserve: reserve.clone(),
            certificate_atoms: 800_000,
        }],
        borrows: Vec::new(),
        slot: obligation_slot,
        timestamp: obligation_timestamp,
        tag: 0,
    };

    // Reserve older than the obligation remains StaleData/Missing(Stale).
    let mut older_obligation = deposit_obligation.clone();
    older_obligation.slot = reserve_slot;
    let older_reserve_slot = obligation_slot;
    let evidence = scenario_with_context(
        &older_obligation,
        vec![timing_reserve_spec(
            &timing,
            &reserve,
            &market,
            &mint,
            older_reserve_slot,
        )],
        vec![],
        Some(Slot(reserve_slot)),
    );
    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::SourceFailed)
    );
    assert!(has_issue(&evidence, IssueCode::StaleData));
    let deposit = observation_for(&evidence, &obligation, Direction::Deposit, &mint).unwrap();
    assert_missing_not_zero(deposit);
    assert_eq!(
        deposit.value,
        ObservationValue::Missing(MissingReason::Stale)
    );
    assert_eq!(deposit.slot, Some(Slot(older_reserve_slot)));

    // Missing obligation slot: StaleData, never zero.
    let mut missing_obligation_spec = deposit_obligation.clone();
    missing_obligation_spec.slot = 0;
    let mut missing_obligation_raw = missing_obligation_spec.raw();
    missing_obligation_raw.slot = None;
    let evidence = scenario_with_raw_account(
        missing_obligation_raw,
        &wallet,
        vec![timing_reserve_spec(
            &timing,
            &reserve,
            &market,
            &mint,
            reserve_slot,
        )],
        vec![],
        Some(Slot(reserve_slot)),
    );
    assert!(has_issue(&evidence, IssueCode::StaleData));
    let deposit = observation_for(&evidence, &obligation, Direction::Deposit, &mint).unwrap();
    assert_missing_not_zero(deposit);
    assert_eq!(
        deposit.value,
        ObservationValue::Missing(MissingReason::Stale)
    );

    // Missing reserve slot: StaleData, never zero.
    let mut missing_reserve_spec = timing_reserve_spec(&timing, &reserve, &market, &mint, 0);
    missing_reserve_spec.timestamp = 0;
    let mut missing_reserve_raw = missing_reserve_spec.raw();
    missing_reserve_raw.slot = None;
    let evidence = scenario_with_context(
        &deposit_obligation,
        vec![timing_reserve_spec(
            &timing,
            &reserve,
            &market,
            &mint,
            reserve_slot,
        )],
        vec![(reserve.clone(), AccountResponse::Found(missing_reserve_raw))],
        Some(Slot(reserve_slot)),
    );
    assert!(has_issue(&evidence, IssueCode::StaleData));
    let deposit = observation_for(&evidence, &obligation, Direction::Deposit, &mint).unwrap();
    assert_missing_not_zero(deposit);
    assert_eq!(
        deposit.value,
        ObservationValue::Missing(MissingReason::Stale)
    );

    // Reserve load failure stays an explicit gap and Missing.
    let evidence = scenario_with_context(
        &deposit_obligation,
        vec![],
        vec![(
            reserve.clone(),
            AccountResponse::Failed {
                reason: StopReason::Timeout,
                context_slot: None,
            },
        )],
        Some(Slot(reserve_slot)),
    );
    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::SourceFailed)
    );
    assert!(has_issue(&evidence, IssueCode::Timeout));
    let deposit = evidence
        .observations
        .iter()
        .find(|observation| observation.field.as_str() == "borrowing.deposit_quantity")
        .unwrap();
    assert_missing_not_zero(deposit);
    assert_eq!(
        deposit.value,
        ObservationValue::Missing(MissingReason::Unavailable)
    );

    // Market mismatch stays an explicit gap and Missing, never zero.
    let evidence = scenario_with_context(
        &deposit_obligation,
        vec![timing_reserve_spec(
            &timing,
            &reserve,
            &other_market,
            &mint,
            reserve_slot,
        )],
        vec![],
        Some(Slot(reserve_slot)),
    );
    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::SourceFailed)
    );
    assert!(has_issue(&evidence, IssueCode::OwnerMismatch));
    assert!(!evidence.accounts[0].market_verified);
    let deposit = observation_for(&evidence, &obligation, Direction::Deposit, &mint).unwrap();
    assert_missing_not_zero(deposit);
    assert_eq!(
        deposit.value,
        ObservationValue::Missing(MissingReason::Unavailable)
    );

    // Borrow chronology is unchanged: an older reserve is stale.
    let evidence = borrow_scenario(
        &market,
        &mint,
        &reserve,
        &obligation,
        &wallet,
        reserve_slot,
        older_reserve_slot,
        SCALE_SF,
        SCALE_SF,
        2_000_000,
    );
    assert!(has_issue(&evidence, IssueCode::StaleData));
    let borrow = observation_for(&evidence, &obligation, Direction::Borrow, &mint).unwrap();
    assert_missing_not_zero(borrow);
    assert_eq!(
        borrow.value,
        ObservationValue::Missing(MissingReason::Stale)
    );

    // Borrow with a newer reserve still accrues exactly.
    let evidence = borrow_scenario(
        &market,
        &mint,
        &reserve,
        &obligation,
        &wallet,
        obligation_slot,
        reserve_slot,
        SCALE_SF,
        SCALE_SF + SCALE_SF / 8,
        2_000_000,
    );
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    assert!(evidence.issues.is_empty(), "issues: {:?}", evidence.issues);
    let borrow = observation_for(&evidence, &obligation, Direction::Borrow, &mint).unwrap();
    assert_eq!(
        borrow.value,
        ObservationValue::Decimal(ExactDecimal::parse("2.25").unwrap())
    );
}

// ---------------------------------------------------------------------------
// Scan completion, pagination interruption, duplicate cursor and timeouts
// ---------------------------------------------------------------------------

#[test]
fn scan_completion_and_failures_distinguish_proven_empty_from_errors() {
    let request = read_request(&address_from_seed(6), PROGRAM_ID);

    // Complete scan with zero accounts and a context slot is proven empty evidence.
    let mut source = ScriptedSource::new(
        vec![ScanPage::Page {
            accounts: Vec::new(),
            next_cursor: None,
            context_slot: Some(Slot(1600)),
        }],
        vec![],
    );
    let evidence = collect_klend_evidence(&request, &mut source);
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    assert!(evidence.accounts.is_empty());
    assert!(evidence.observations.is_empty());
    assert!(evidence.issues.is_empty());
    assert!(evidence.unexamined.is_empty());
    assert_eq!(
        evidence.slot_range,
        Some(SlotRange::new(Some(Slot(1600)), Some(Slot(1600))))
    );

    // Source failure returning an empty list is not proven empty.
    let mut source = ScriptedSource::new(
        vec![ScanPage::Failed {
            reason: StopReason::SourceFailed,
            context_slot: None,
        }],
        vec![],
    );
    let evidence = collect_klend_evidence(&request, &mut source);
    assert_eq!(evidence.outcome, EvidenceOutcome::Failed);
    assert!(!evidence.unexamined.is_empty());
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::SourceFailed
    ));

    // Full timeout.
    let mut source = ScriptedSource::new(
        vec![ScanPage::Failed {
            reason: StopReason::Timeout,
            context_slot: None,
        }],
        vec![],
    );
    let evidence = collect_klend_evidence(&request, &mut source);
    assert_eq!(evidence.outcome, EvidenceOutcome::TimedOut);
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::Timeout
    ));

    // Rejected source.
    let mut source = ScriptedSource::new(
        vec![ScanPage::Failed {
            reason: StopReason::Rejected,
            context_slot: None,
        }],
        vec![],
    );
    let evidence = collect_klend_evidence(&request, &mut source);
    assert_eq!(evidence.outcome, EvidenceOutcome::Rejected);
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::SourceRejected
    ));

    // Interrupted pagination keeps the already-read account and facts.
    let (market, mint, reserve, obligation, _) = base_addresses();
    let wallet = address_from_seed(6);
    let ob = base_obligation(&market, &wallet, &obligation, &reserve, 1000);
    let reserve_spec = ReserveSpec::simple(&reserve, &market, &mint, 6, 1000);
    let mut source = ScriptedSource::new(
        vec![ScanPage::Interrupted {
            accounts: vec![ob.raw()],
            reason: StopReason::PaginationInterrupted,
            context_slot: None,
        }],
        vec![reserve_spec.raw()],
    );
    let evidence = collect_klend_evidence(&read_request(&wallet, PROGRAM_ID), &mut source);
    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::PaginationInterrupted)
    );
    assert_eq!(evidence.accounts.len(), 1);
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::PaginationInterrupted
    ));
    assert!(!evidence.unexamined.is_empty());
    let deposit = observation_for(&evidence, &obligation, Direction::Deposit, &mint).unwrap();
    assert!(matches!(deposit.value, ObservationValue::Decimal(_)));

    // A repeated pagination cursor terminates with an explicit duplicate gap.
    let mut source = ScriptedSource::new(
        vec![
            ScanPage::Page {
                accounts: vec![ob.raw()],
                next_cursor: Some("cursor-1".to_string()),
                context_slot: Some(Slot(1000)),
            },
            ScanPage::Page {
                accounts: Vec::new(),
                next_cursor: Some("cursor-1".to_string()),
                context_slot: Some(Slot(1000)),
            },
        ],
        vec![reserve_spec.raw()],
    );
    let evidence = collect_klend_evidence(&read_request(&wallet, PROGRAM_ID), &mut source);
    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::DuplicateCursor)
    );
    assert!(has_issue(
        &evidence,
        kamino_agent_data::shapes::IssueCode::DuplicateCursor
    ));
    assert_eq!(evidence.accounts.len(), 1);
    assert!(!evidence.unexamined.is_empty());
}

// ---------------------------------------------------------------------------
// T3 owner filter, context-slot evidence and proven-empty semantics
// ---------------------------------------------------------------------------

struct QueryRecordingSource {
    pages: VecDeque<ScanPage>,
    queries: Vec<AccountScanQuery>,
}

impl QueryRecordingSource {
    fn new(pages: Vec<ScanPage>) -> Self {
        Self {
            pages: pages.into(),
            queries: Vec::new(),
        }
    }
}

impl KlendAccountSource for QueryRecordingSource {
    fn scan_program_accounts(&mut self, query: &AccountScanQuery) -> ScanPage {
        self.queries.push(query.clone());
        self.pages
            .pop_front()
            .unwrap_or_else(|| panic!("unexpected extra scan call with cursor {:?}", query.cursor))
    }

    fn get_account(&mut self, _address: &AccountId) -> AccountResponse {
        AccountResponse::NotFound { context_slot: None }
    }
}

#[test]
fn klend_scan_query_builds_owner_memcmp_filter_and_carries_cursor() {
    let wallet = address_from_seed(11);
    let request = read_request(&wallet, PROGRAM_ID);
    let expected_owner_bytes = WalletAddress::parse(&wallet).unwrap().bytes().to_vec();
    let mut source = QueryRecordingSource::new(vec![
        ScanPage::Page {
            accounts: Vec::new(),
            next_cursor: Some("cursor-page-2".to_string()),
            context_slot: Some(Slot(2000)),
        },
        ScanPage::Page {
            accounts: Vec::new(),
            next_cursor: None,
            context_slot: Some(Slot(2001)),
        },
    ]);
    let outcome = crate::KlendTask::new(&mut source).run(&request);
    assert_eq!(
        outcome.result_class,
        crate::KlendResultClass::EvidenceComplete
    );
    assert_eq!(outcome.evidence.outcome, EvidenceOutcome::Complete);
    assert_eq!(
        outcome.evidence.slot_range,
        Some(SlotRange::new(Some(Slot(2000)), Some(Slot(2001))))
    );

    assert_eq!(source.queries.len(), 2);
    let expected_filter = AccountFilter {
        offset: 64,
        value: expected_owner_bytes,
    };
    for query in &source.queries {
        assert_eq!(query.program_id.as_str(), PROGRAM_ID);
        assert_eq!(query.filters, vec![expected_filter.clone()]);
    }
    assert_eq!(source.queries[0].cursor, None);
    assert_eq!(source.queries[1].cursor.as_deref(), Some("cursor-page-2"));
}

#[test]
fn complete_scan_with_context_slot_proves_empty_and_records_slot_range() {
    let wallet = address_from_seed(6);
    let request = read_request(&wallet, PROGRAM_ID);
    let mut source = QueryRecordingSource::new(vec![ScanPage::Page {
        accounts: Vec::new(),
        next_cursor: None,
        context_slot: Some(Slot(4242)),
    }]);
    let outcome = crate::KlendTask::new(&mut source).run(&request);
    assert_eq!(
        outcome.result_class,
        crate::KlendResultClass::EvidenceComplete
    );
    let evidence = outcome.evidence;
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    assert!(evidence.accounts.is_empty());
    assert!(evidence.observations.is_empty());
    assert!(evidence.issues.is_empty());
    assert!(evidence.unexamined.is_empty());
    assert_eq!(
        evidence.slot_range,
        Some(SlotRange::new(Some(Slot(4242)), Some(Slot(4242))))
    );

    // A returned account owned by another wallet is defensively excluded; with
    // a complete scan and context slot the result is still proven empty.
    let (market, _, reserve, obligation, foreign_wallet) = base_addresses();
    let foreign = base_obligation(&market, &foreign_wallet, &obligation, &reserve, 4243);
    let mut source = QueryRecordingSource::new(vec![ScanPage::Page {
        accounts: vec![foreign.raw()],
        next_cursor: None,
        context_slot: Some(Slot(4243)),
    }]);
    let outcome = crate::KlendTask::new(&mut source).run(&request);
    assert_eq!(
        outcome.result_class,
        crate::KlendResultClass::EvidenceComplete
    );
    let evidence = outcome.evidence;
    assert_eq!(evidence.outcome, EvidenceOutcome::Complete);
    assert!(evidence.accounts.is_empty());
    assert!(evidence.observations.is_empty());
    assert!(evidence.issues.is_empty());
    assert_eq!(
        evidence.slot_range,
        Some(SlotRange::new(Some(Slot(4243)), Some(Slot(4243))))
    );
}

#[test]
fn missing_context_slot_is_a_gap_and_never_a_proven_empty_result() {
    let request = read_request(&address_from_seed(6), PROGRAM_ID);
    let mut source = QueryRecordingSource::new(vec![ScanPage::Page {
        accounts: Vec::new(),
        next_cursor: None,
        context_slot: None,
    }]);
    let outcome = crate::KlendTask::new(&mut source).run(&request);
    assert_eq!(outcome.evidence.outcome, EvidenceOutcome::Failed);
    assert_eq!(outcome.terminal, crate::klend_read_flow::State::Failed);
    assert_ne!(
        outcome.result_class,
        crate::KlendResultClass::EvidenceComplete
    );
    assert!(has_issue(&outcome.evidence, IssueCode::SourceFailed));
    assert!(!outcome.evidence.unexamined.is_empty());
    assert!(outcome.evidence.accounts.is_empty());
    assert!(outcome.evidence.observations.is_empty());
    assert_eq!(outcome.evidence.slot_range, None);

    // A complete page with usable facts but no context slot is partial, not complete.
    let (market, mint, reserve, obligation, _) = base_addresses();
    let wallet = address_from_seed(6);
    let ob = base_obligation(&market, &wallet, &obligation, &reserve, 1000);
    let reserve_spec = ReserveSpec::simple(&reserve, &market, &mint, 6, 1000);
    let mut source = ScriptedSource::new(
        vec![ScanPage::Page {
            accounts: vec![ob.raw()],
            next_cursor: None,
            context_slot: None,
        }],
        vec![reserve_spec.raw()],
    );
    let evidence = collect_klend_evidence(&read_request(&wallet, PROGRAM_ID), &mut source);
    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::SourceFailed)
    );
    assert_eq!(evidence.accounts.len(), 1);
    assert!(has_issue(&evidence, IssueCode::SourceFailed));
    assert!(!evidence.unexamined.is_empty());
}

#[test]
fn truncation_timeout_and_limit_reached_are_partial_or_failed_never_empty() {
    let request = read_request(&address_from_seed(6), PROGRAM_ID);
    let cases = [
        (
            ScanPage::Interrupted {
                accounts: Vec::new(),
                reason: StopReason::PaginationInterrupted,
                context_slot: Some(Slot(500)),
            },
            EvidenceOutcome::Partial(StopReason::PaginationInterrupted),
            IssueCode::PaginationInterrupted,
        ),
        (
            ScanPage::Failed {
                reason: StopReason::Timeout,
                context_slot: Some(Slot(501)),
            },
            EvidenceOutcome::TimedOut,
            IssueCode::Timeout,
        ),
        (
            ScanPage::Failed {
                reason: StopReason::LimitReached,
                context_slot: Some(Slot(502)),
            },
            EvidenceOutcome::LimitReached,
            IssueCode::LimitReached,
        ),
    ];
    for (page, expected_outcome, expected_issue) in cases {
        let mut source = QueryRecordingSource::new(vec![page]);
        let evidence = collect_klend_evidence(&request, &mut source);
        assert_eq!(evidence.outcome, expected_outcome);
        assert_ne!(evidence.outcome, EvidenceOutcome::Complete);
        assert!(has_issue(&evidence, expected_issue));
        assert!(!evidence.unexamined.is_empty());
        assert!(evidence.accounts.is_empty());
        assert!(evidence.observations.is_empty());
        assert!(evidence.slot_range.is_some());
    }
}

#[test]
fn conflicting_duplicate_account_content_remains_an_explicit_gap() {
    let (market, mint, reserve, obligation, _) = base_addresses();
    let wallet = address_from_seed(6);
    let first = base_obligation(&market, &wallet, &obligation, &reserve, 1000);
    let mut second = first.clone();
    second.deposits[0].certificate_atoms += 1;
    let reserve_spec = ReserveSpec::simple(&reserve, &market, &mint, 6, 1000);
    let mut source = ScriptedSource::new(
        vec![ScanPage::Page {
            accounts: vec![first.raw(), second.raw()],
            next_cursor: None,
            context_slot: Some(Slot(1000)),
        }],
        vec![reserve_spec.raw()],
    );
    let evidence = collect_klend_evidence(&read_request(&wallet, PROGRAM_ID), &mut source);
    assert_eq!(
        evidence.outcome,
        EvidenceOutcome::Partial(StopReason::SourceFailed)
    );
    assert_eq!(evidence.accounts.len(), 1);
    assert!(has_issue(&evidence, IssueCode::ConflictingObservation));
    assert!(
        evidence
            .unexamined
            .iter()
            .any(|scope| scope.description.contains("conflicting content"))
    );
}
