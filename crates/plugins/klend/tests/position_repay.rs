//! T15 KLend fixed-amount repay acceptance: counterexamples first, then
//! settlement/penalty/refresh/RepayV2 vectors over the private T15 module.
//!
//! The module sources are compiled by Rust path at the test crate root, the
//! same private visibility used by production; no library backdoor is added.

#[path = "../src/collateral.rs"]
mod collateral;
#[path = "../src/fixed.rs"]
mod fixed;
#[path = "../src/layout.rs"]
mod layout;
#[path = "../src/observed.rs"]
mod observed;
#[path = "../../../components/write-transaction/src/position_policy.rs"]
mod position_policy;
#[path = "../src/position_repay.rs"]
mod position_repay;
#[path = "../src/rpc.rs"]
mod rpc;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::str::FromStr;

use base64::Engine;
use solana_pubkey::Pubkey;
use uniclaviger_data::contracts::StopReason;
use uniclaviger_data::position::{PositionAction, PositionError, PositionMode, PositionRequest};
use uniclaviger_data::shapes::{AccountId, ChainAccount, Network, Scope, Slot, WalletAddress};
use uniclaviger_data::write::{InstructionKind, WriteErrorCode};

use collateral::position_risk::{
    ChainClock, OracleConfidence, OracleKind, OracleObservation, OracleQuote, RiskError,
};
use collateral::refresh::{refresh_position, validate_instruction_sequence};
use collateral::snapshot::{PositionVerifyRequest, VerifiedPosition, verify_position};
use position_repay::{calculate_early_repay_penalty, plan_repay, plan_repay_refreshed};
use rpc::{AccountResponse, AccountScanQuery, KlendAccountSource, ScanPage};

const REPAY_DISCRIMINATOR: [u8; 8] = [116, 174, 213, 76, 180, 53, 210, 144];
const KLEND_PROGRAM_BYTES: [u8; 32] = [
    4, 178, 172, 177, 18, 88, 204, 227, 104, 44, 65, 139, 168, 114, 255, 61, 249, 17, 2, 113, 47,
    21, 175, 18, 182, 190, 105, 179, 67, 91, 0, 8,
];
const FARMS_PROGRAM_BYTES: [u8; 32] = [
    216, 176, 16, 23, 99, 211, 229, 31, 18, 110, 97, 86, 222, 133, 222, 140, 97, 48, 89, 184, 68,
    104, 208, 218, 63, 232, 162, 162, 37, 28, 199, 1,
];
const SYSVAR_INSTRUCTIONS_BYTES: [u8; 32] = [
    6, 167, 213, 23, 24, 123, 209, 102, 53, 218, 212, 4, 85, 253, 194, 192, 193, 36, 198, 143, 33,
    86, 117, 165, 219, 186, 203, 95, 8, 0, 0, 0,
];
const ATA_PROGRAM_BYTES: [u8; 32] = [
    140, 151, 37, 143, 78, 36, 137, 241, 187, 61, 16, 41, 20, 142, 13, 131, 11, 90, 19, 153, 218,
    255, 16, 132, 4, 142, 123, 216, 219, 233, 248, 89,
];

fn klend_program_text() -> String {
    Pubkey::new_from_array(KLEND_PROGRAM_BYTES).to_string()
}
fn farms_program_text() -> String {
    Pubkey::new_from_array(FARMS_PROGRAM_BYTES).to_string()
}
fn sysvar_instructions_text() -> String {
    Pubkey::new_from_array(SYSVAR_INSTRUCTIONS_BYTES).to_string()
}

// ------------------------- fixture JSON reader -------------------------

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
                .unwrap_or_else(|| panic!("missing key {key} in {self:?}")),
            _ => panic!("not an object when reading {key}"),
        }
    }

    fn opt(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(map) => map.get(key),
            _ => None,
        }
    }

    fn as_arr(&self) -> &[Json] {
        match self {
            Json::Arr(items) => items,
            _ => panic!("not an array: {self:?}"),
        }
    }

    fn as_obj(&self) -> &BTreeMap<String, Json> {
        match self {
            Json::Obj(map) => map,
            _ => panic!("not an object: {self:?}"),
        }
    }

    fn as_str(&self) -> &str {
        match self {
            Json::Str(text) | Json::Number(text) => text,
            _ => panic!("not a string: {self:?}"),
        }
    }

    fn as_u64(&self) -> u64 {
        self.as_str()
            .parse()
            .unwrap_or_else(|_| panic!("not u64: {self:?}"))
    }

    fn as_u128(&self) -> u128 {
        self.as_str()
            .parse()
            .unwrap_or_else(|_| panic!("not u128: {self:?}"))
    }

    fn as_bool(&self) -> bool {
        match self {
            Json::Bool(value) => *value,
            Json::Number(text) | Json::Str(text) => match text.as_str() {
                "true" => true,
                "false" => false,
                _ => panic!("not a bool: {self:?}"),
            },
            _ => panic!("not a bool: {self:?}"),
        }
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
        self.skip_ws();
        let value = self.value();
        self.skip_ws();
        assert_eq!(self.pos, self.bytes.len(), "trailing JSON bytes");
        value
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(byte) = self.peek()
            && byte.is_ascii_whitespace()
        {
            self.pos += 1;
        }
    }

    fn expect(&mut self, byte: u8) {
        assert_eq!(self.peek(), Some(byte), "unexpected JSON at {}", self.pos);
        self.pos += 1;
    }

    fn literal(&mut self, expected: &str) {
        assert_eq!(
            &self.bytes[self.pos..self.pos + expected.len()],
            expected.as_bytes()
        );
        self.pos += expected.len();
    }

    fn value(&mut self) -> Json {
        self.skip_ws();
        match self.peek().expect("unexpected JSON end") {
            b'{' => {
                self.pos += 1;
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
                        _ => panic!("bad JSON object at {}", self.pos),
                    }
                }
            }
            b'[' => {
                self.pos += 1;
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
                        _ => panic!("bad JSON array at {}", self.pos),
                    }
                }
            }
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
            _ => {
                let start = self.pos;
                while matches!(self.peek(), Some(b) if b.is_ascii_digit()) {
                    self.pos += 1;
                }
                Json::Number(
                    std::str::from_utf8(&self.bytes[start..self.pos])
                        .unwrap()
                        .to_string(),
                )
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
                    let escaped = self.peek().expect("bad JSON escape");
                    self.pos += 1;
                    match escaped {
                        b'"' => text.push('"'),
                        b'\\' => text.push('\\'),
                        b'/' => text.push('/'),
                        b'n' => text.push('\n'),
                        b'r' => text.push('\r'),
                        b't' => text.push('\t'),
                        b'u' => {
                            let hex = std::str::from_utf8(&self.bytes[self.pos..self.pos + 4])
                                .expect("utf8 unicode escape");
                            let value = u32::from_str_radix(hex, 16).expect("unicode escape");
                            let ch = char::from_u32(value).expect("valid unicode escape");
                            text.push(ch);
                            self.pos += 4;
                        }
                        other => panic!("unsupported JSON escape \\{}", other as char),
                    }
                }
                other => text.push(other as char),
            }
        }
    }
}

fn repay_fixture() -> Json {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../fixtures/klend/position/repay.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    JsonParser::new(&text).parse()
}

fn decode_base64(text: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .unwrap_or_else(|error| panic!("invalid fixture base64: {error}"))
}

fn decode_hex(text: &str) -> Vec<u8> {
    assert!(text.len() % 2 == 0, "odd hex length");
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
        .collect()
}

fn base_accounts(fixture: &Json) -> BTreeMap<String, ChainAccount> {
    let slot = Slot(fixture.get("slot").as_u64());
    let mut accounts = BTreeMap::new();
    for entry in fixture.get("accounts").as_arr() {
        let role = entry.get("role").as_str().to_string();
        let address = AccountId::new(entry.get("address").as_str());
        let owner = AccountId::new(entry.get("owner").as_str());
        let account_slot = match entry.opt("slot") {
            Some(value) => Slot(value.as_u64()),
            None => slot,
        };
        accounts.insert(
            role,
            ChainAccount {
                address,
                owner,
                data: decode_base64(entry.get("data_base64").as_str()),
                slot: Some(account_slot),
            },
        );
    }
    accounts
}

fn apply_patches(accounts: &mut BTreeMap<String, ChainAccount>, vector: &Json) {
    if let Some(patches) = vector.opt("patches") {
        for patch in patches.as_arr() {
            let role = patch.get("role").as_str();
            let offset = usize::try_from(patch.get("offset").as_u64()).unwrap();
            let bytes = decode_hex(patch.get("hex").as_str());
            let account = accounts
                .get_mut(role)
                .unwrap_or_else(|| panic!("missing role {role}"));
            account.data[offset..offset + bytes.len()].copy_from_slice(&bytes);
        }
    }
    if let Some(removed) = vector.opt("remove_accounts") {
        for role in removed.as_arr() {
            accounts.remove(role.as_str());
        }
    }
    if let Some(owners) = vector.opt("set_owner") {
        for item in owners.as_arr() {
            let role = item.get("role").as_str();
            accounts.get_mut(role).unwrap().owner = AccountId::new(item.get("owner").as_str());
        }
    }
    if let Some(truncated) = vector.opt("truncate") {
        for item in truncated.as_arr() {
            let role = item.get("role").as_str();
            let length = usize::try_from(item.get("length").as_u64()).unwrap();
            accounts.get_mut(role).unwrap().data.truncate(length);
        }
    }
}

fn role_address(fixture: &Json, role: &str) -> String {
    fixture.get("roles").get(role).as_str().to_string()
}

struct ScriptedAccounts {
    accounts: BTreeMap<String, ChainAccount>,
    failed: BTreeSet<String>,
}

impl ScriptedAccounts {
    fn new(accounts: BTreeMap<String, ChainAccount>, failed: &[String]) -> Self {
        Self {
            accounts: accounts_by_address(&accounts),
            failed: failed.iter().cloned().collect(),
        }
    }
}

fn accounts_by_address(roles: &BTreeMap<String, ChainAccount>) -> BTreeMap<String, ChainAccount> {
    roles
        .values()
        .map(|account| (account.address.as_str().to_string(), account.clone()))
        .collect()
}

impl KlendAccountSource for ScriptedAccounts {
    fn scan_program_accounts(&mut self, _query: &AccountScanQuery) -> ScanPage {
        ScanPage::Failed {
            reason: StopReason::SourceFailed,
            context_slot: None,
        }
    }

    fn get_account(&mut self, address: &AccountId) -> AccountResponse {
        if self.failed.contains(address.as_str()) {
            return AccountResponse::Failed {
                reason: StopReason::SourceFailed,
                context_slot: None,
            };
        }
        match self.accounts.get(address.as_str()) {
            Some(account) => AccountResponse::Found(account.clone()),
            None => AccountResponse::NotFound { context_slot: None },
        }
    }
}

fn clock_for(fixture: &Json, offset_slots: u64) -> ChainClock {
    ChainClock {
        slot: fixture.get("slot").as_u64() + offset_slots,
        unix_timestamp: fixture.get("unix_timestamp").as_u64() + offset_slots,
    }
}

fn verify_for_target(
    fixture: &Json,
    accounts: &BTreeMap<String, ChainAccount>,
    target_reserve: &str,
    clock: ChainClock,
) -> Result<VerifiedPosition, WriteErrorCode> {
    let roles = fixture.get("roles");
    let request = PositionVerifyRequest {
        program_id: AccountId::new(fixture.get("program_id").as_str()),
        market: AccountId::new(roles.get("market").as_str()),
        wallet: WalletAddress::parse(roles.get("wallet").as_str()).unwrap(),
        obligation: AccountId::new(roles.get("obligation").as_str()),
        target_reserve: AccountId::new(target_reserve),
        observed_slot: Slot(fixture.get("slot").as_u64()),
        min_context_slot: Some(Slot(fixture.get("slot").as_u64())),
        clock,
        target_requires_referrer_state: false,
    };
    let mut source = ScriptedAccounts::new(accounts.clone(), &[]);
    verify_position(&mut source, &request)
}

fn observations_for(
    fixture: &Json,
    clock: ChainClock,
    target_reserve: &str,
) -> BTreeMap<String, Vec<OracleObservation>> {
    let roles = fixture.get("roles");
    let oracle = roles.get("oracle").as_str().to_string();
    let quote = OracleQuote {
        value: 1,
        exponent: 0,
        timestamp: clock.unix_timestamp,
        confidence: Some(OracleConfidence {
            value: 0,
            exponent: 0,
        }),
        available: true,
    };
    let mut addresses: Vec<String> = Vec::new();
    for list in [
        roles.get("deposit_reserves").as_arr(),
        roles.get("borrow_reserves").as_arr(),
    ] {
        for item in list {
            addresses.push(item.as_str().to_string());
        }
    }
    addresses.push(target_reserve.to_string());
    let mut map = BTreeMap::new();
    for address in addresses {
        map.insert(
            address,
            vec![OracleObservation {
                kind: OracleKind::Pyth,
                address: oracle.clone(),
                twap_address: None,
                price: quote.clone(),
                twap: None,
                full_verification: true,
            }],
        );
    }
    map
}

fn expected_error(label: &str) -> PositionError {
    match label {
        "NoDebt" => PositionError::NoDebt,
        "RepayExceedsDebt" => PositionError::RepayExceedsDebt,
        "RepayCapExceeded" => PositionError::RepayCapExceeded,
        "UnsupportedConfiguration" => PositionError::UnsupportedConfiguration,
        "PriceInvalid" => PositionError::PriceInvalid,
        other => PositionError::from_write(
            WriteErrorCode::from_code_str(other)
                .unwrap_or_else(|| panic!("unknown expected error code {other}")),
        ),
    }
}

fn admit_plan(
    plan: position_repay::RepayPlan,
    fixture: &Json,
    vector: &Json,
    target_reserve: &str,
) -> Result<position_repay::RepayPlan, PositionError> {
    let roles = fixture.get("roles");
    let wallet = WalletAddress::parse(roles.get("wallet").as_str()).unwrap();
    let cap = vector.get("cap").as_u64();
    let action = PositionAction::repay(cap)
        .map_err(|_| PositionError::from_write(WriteErrorCode::InvalidAmount))?;
    let request = PositionRequest::new(
        Scope::new("default", Network::MainnetBeta),
        Some(wallet),
        AccountId::new(roles.get("market").as_str()),
        Some(AccountId::new(roles.get("obligation").as_str())),
        AccountId::new(target_reserve),
        action,
        PositionMode::Simulate,
    )
    .map_err(|_| PositionError::from_write(WriteErrorCode::ContractViolation))?;
    let mut session = position_policy::RepaySession::new();
    let outcome = session.advance(position_policy::RepayInput::Start(
        position_policy::RepayStart {
            request,
            facts: plan.admission,
        },
    ));
    match outcome.error() {
        None => Ok(plan),
        Some(error) => Err(error),
    }
}

fn run_case(fixture: &Json, vector: &Json) -> Result<position_repay::RepayPlan, PositionError> {
    let mut accounts = base_accounts(fixture);
    apply_patches(&mut accounts, vector);
    let offset = vector
        .opt("clock_offset_slots")
        .map(Json::as_u64)
        .unwrap_or(0);
    let clock = clock_for(fixture, offset);
    let target_reserve = if let Some(role) = vector.opt("target_role") {
        role_address(fixture, role.as_str())
    } else {
        role_address(fixture, "target_reserve")
    };
    let verified = verify_for_target(fixture, &accounts, &target_reserve, clock)
        .map_err(PositionError::from_write)?;
    let drop_observations = vector
        .opt("drop_observations")
        .map(Json::as_bool)
        .unwrap_or(false);
    let observations = if drop_observations {
        BTreeMap::new()
    } else {
        observations_for(fixture, clock, &target_reserve)
    };
    let cap = vector.get("cap").as_u64();
    let mut source = ScriptedAccounts::new(accounts, &[]);
    match plan_repay(&mut source, &verified, cap, &observations) {
        Ok(plan) => admit_plan(plan, fixture, vector, &target_reserve),
        Err(error) => Err(error),
    }
}

// ------------------------- negative cases first -------------------------

#[test]
fn t15_repay_rejects_before_accept_evidence() {
    let fixture = repay_fixture();
    assert_eq!(fixture.get("task").as_str(), "T15 KLend fixed-amount repay");
    assert_eq!(fixture.get("program_id").as_str(), klend_program_text());
    assert_eq!(fixture.get("source").as_str(), "synthetic");
    assert_eq!(fixture.get("accounts").as_arr().len(), 11);
    let rejects = fixture.get("reject").as_arr();
    assert_eq!(rejects.len(), 33);
    assert!(!rejects.is_empty());
    for vector in rejects {
        let id = vector.get("id").as_str();
        let expected = vector.get("expected").as_str();
        let result = run_case(&fixture, vector);
        match result {
            Ok(_) => panic!("{id}: expected rejection {expected} but plan succeeded"),
            Err(error) => assert_eq!(
                error,
                expected_error(expected),
                "{id}: wrong rejection code"
            ),
        }
    }

    // Pure post-repay vendor invariant vectors (also used by the planner).
    let post_vectors = fixture.get("post_repay_vectors").as_arr();
    assert!(!post_vectors.is_empty());
    for vector in post_vectors {
        let id = vector.get("id").as_str();
        let expected = vector.get("expected").as_str();
        let result = position_policy::check_post_repay_invariants(
            vector.get("previous_total_bf_debt_sf").as_u128(),
            vector.get("new_total_bf_debt_sf").as_u128(),
            vector.get("total_deposited_sf").as_u128(),
            vector.get("remaining_borrow_borrowed_amount_sf").as_u128(),
            vector.get("new_liquidity_asset_mv_sf").as_u128(),
            vector.get("min_net_value_sf").as_u128(),
        );
        if expected.is_empty() {
            result.unwrap_or_else(|error| panic!("{id}: unexpected error {error:?}"));
        } else {
            let error = result.expect_err("expected invariant rejection");
            let actual = match error {
                position_policy::RepayRiskRejection::WorseLtvBlocked => "WorseLtvBlocked",
                position_policy::RepayRiskRejection::NetValueRemainingTooSmall => {
                    "NetValueRemainingTooSmall"
                }
                other => panic!("{id}: unhandled risk error {other:?}"),
            };
            assert_eq!(actual, expected, "{id}: wrong post-repay invariant code");
        }
    }
}

// ------------------------- accept evidence -------------------------

fn assert_quote(plan: &position_repay::RepayPlan, expected: &Json) {
    let quote = &plan.quote;
    assert_eq!(quote.requested_cap, expected.get("requested_cap").as_u64());
    assert_eq!(
        quote.debt_before_sf,
        expected.get("debt_before_sf").as_u128()
    );
    assert_eq!(
        quote.settled_debt_sf,
        expected.get("settled_debt_sf").as_u128()
    );
    assert_eq!(quote.base_repay, expected.get("base_repay").as_u64());
    assert_eq!(quote.penalty, expected.get("penalty").as_u64());
    assert_eq!(quote.actual_debit, expected.get("actual_debit").as_u64());
    assert_eq!(
        quote.remaining_debt_sf,
        expected.get("remaining_debt_sf").as_u128()
    );
    assert_eq!(quote.closes_borrow, expected.get("closes_borrow").as_bool());
    if let Some(before) = expected.opt("wallet_liquidity_before") {
        assert_eq!(quote.wallet_liquidity_before, before.as_u64());
    }
    if let Some(after) = expected.opt("wallet_liquidity_after") {
        assert_eq!(quote.wallet_liquidity_after, after.as_u64());
    }
    assert_eq!(quote.actual_debit, quote.base_repay + quote.penalty);
    assert!(quote.actual_debit <= quote.requested_cap);
    assert_eq!(
        quote.debt_before_sf - quote.settled_debt_sf,
        quote.remaining_debt_sf
    );
    assert_eq!(quote.closes_borrow, quote.remaining_debt_sf == 0);
}

fn assert_instruction_shape(plan: &position_repay::RepayPlan, cap: u64) {
    validate_instruction_sequence(&plan.instructions).expect("valid single-tx skeleton");
    let main = plan.instructions.last().expect("main instruction");
    assert_eq!(main.kind(), InstructionKind::RepayV2);
    assert_eq!(main.program_id().as_str(), klend_program_text());
    assert_eq!(main.data().len(), 16);
    assert_eq!(&main.data()[..8], &REPAY_DISCRIMINATOR);
    assert_eq!(
        &main.data()[8..],
        &cap.to_le_bytes(),
        "instruction argument must be the explicit LE cap N"
    );
    let mut main_count = 0usize;
    for instruction in &plan.instructions {
        assert_ne!(instruction.kind(), InstructionKind::InitObligation);
        assert_ne!(instruction.kind(), InstructionKind::InitUserMetadata);
        assert_ne!(
            instruction.kind(),
            InstructionKind::CreateAssociatedTokenAccount
        );
        assert_ne!(instruction.kind(), InstructionKind::BorrowV2);
        assert!(!matches!(
            instruction.kind(),
            InstructionKind::DepositCollateralV2 | InstructionKind::WithdrawCollateralV2
        ));
        if instruction.kind() == InstructionKind::RepayV2 {
            main_count += 1;
        }
    }
    assert_eq!(main_count, 1, "exactly one RepayV2 instruction");
    // Only the wallet owner is a signer; no extra transfer instruction exists.
    let mut signers = BTreeSet::new();
    for instruction in &plan.instructions {
        for account in instruction.accounts() {
            if account.is_signer() {
                signers.insert(account.address().as_str().to_string());
            }
        }
    }
    assert_eq!(signers.len(), 1, "single wallet signer");
    let system_program = Pubkey::default().to_string();
    assert!(
        !plan
            .instructions
            .iter()
            .any(|instruction| instruction.program_id().as_str() == system_program)
    );
}

#[test]
fn t15_repay_accepts_quotes_and_canonical_instruction_shape() {
    let fixture = repay_fixture();
    let accepts = fixture.get("accept").as_arr();
    assert_eq!(accepts.len(), 10);
    assert!(!accepts.is_empty());
    for vector in accepts {
        let id = vector.get("id").as_str();
        let cap = vector.get("cap").as_u64();
        let plan = run_case(&fixture, vector)
            .unwrap_or_else(|error| panic!("{id}: expected success, got {error}"));
        assert_quote(&plan, vector.get("expected"));
        assert_instruction_shape(&plan, cap);
        assert_eq!(plan.quote.requested_cap, cap);
    }
}

#[test]
fn t15_repay_base_decodes_every_meta_and_full_refresh() {
    let fixture = repay_fixture();
    let vector = fixture
        .get("accept")
        .as_arr()
        .iter()
        .find(|case| case.get("id").as_str() == "repay_40")
        .expect("repay_40 vector");
    let plan = run_case(&fixture, vector).expect("repay_40 plan");
    let roles = fixture.get("roles");

    // Shared refresh prefix: other obligation reserves deduplicated in
    // deposit-then-borrow order, target reserve once, then refreshObligation.
    let kinds: Vec<InstructionKind> = plan
        .instructions
        .iter()
        .map(|instruction| instruction.kind())
        .collect();
    assert_eq!(
        kinds,
        vec![
            InstructionKind::ComputeBudget,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshObligation,
            InstructionKind::RepayV2,
        ]
    );
    let refreshed_reserves: Vec<String> = plan.instructions[1..5]
        .iter()
        .map(|instruction| instruction.accounts()[0].address().as_str().to_string())
        .collect();
    assert_eq!(
        refreshed_reserves,
        vec![
            roles.get("deposit_reserves").as_arr()[0]
                .as_str()
                .to_string(),
            roles.get("deposit_reserves").as_arr()[1]
                .as_str()
                .to_string(),
            roles.get("borrow_reserves").as_arr()[0]
                .as_str()
                .to_string(),
            roles.get("borrow_reserves").as_arr()[1]
                .as_str()
                .to_string(),
        ]
    );
    for instruction in &plan.instructions[1..5] {
        assert_eq!(instruction.program_id().as_str(), klend_program_text());
        assert_eq!(instruction.data().len(), 8);
        assert!(instruction.accounts()[0].is_writable());
        assert!(!instruction.accounts()[0].is_signer());
        assert_eq!(
            instruction.accounts()[0].address().as_str(),
            instruction.accounts()[0].address().as_str()
        );
    }

    // refreshObligation carries all deposit and borrow reserves (never
    // deduplicated) plus the validated referrer state padding in order.
    let refresh_obligation = &plan.instructions[5];
    assert_eq!(
        refresh_obligation.kind(),
        InstructionKind::RefreshObligation
    );
    assert_eq!(
        refresh_obligation.program_id().as_str(),
        klend_program_text()
    );
    assert_eq!(refresh_obligation.data().len(), 8);
    let expected_obligation_accounts = vec![
        roles.get("market").as_str().to_string(),
        roles.get("obligation").as_str().to_string(),
        roles.get("deposit_reserves").as_arr()[0]
            .as_str()
            .to_string(),
        roles.get("deposit_reserves").as_arr()[1]
            .as_str()
            .to_string(),
        roles.get("borrow_reserves").as_arr()[0]
            .as_str()
            .to_string(),
        roles.get("borrow_reserves").as_arr()[1]
            .as_str()
            .to_string(),
        roles
            .get("referrer_states")
            .get("reserve_borrow_fee")
            .as_str()
            .to_string(),
        roles
            .get("referrer_states")
            .get("reserve_borrow_pad")
            .as_str()
            .to_string(),
    ];
    let actual_obligation_accounts: Vec<String> = refresh_obligation
        .accounts()
        .iter()
        .map(|meta| meta.address().as_str().to_string())
        .collect();
    assert_eq!(actual_obligation_accounts, expected_obligation_accounts);
    assert!(!refresh_obligation.accounts()[0].is_writable());
    assert!(
        refresh_obligation.accounts()[1..]
            .iter()
            .all(|meta| meta.is_writable() && !meta.is_signer())
    );

    // RepayV2 main instruction: every meta grid cell in vendor order.
    let main = plan.instructions.last().unwrap();
    let program_key = Pubkey::new_from_array(KLEND_PROGRAM_BYTES);
    let market_key = Pubkey::from_str(roles.get("market").as_str()).unwrap();
    let (market_authority, _) =
        Pubkey::find_program_address(&[b"lma", market_key.as_ref()], &program_key);
    let expected_metas: Vec<(String, bool, bool)> = vec![
        (roles.get("wallet").as_str().to_string(), true, false),
        (roles.get("obligation").as_str().to_string(), false, true),
        (roles.get("market").as_str().to_string(), false, false),
        (
            roles.get("target_reserve").as_str().to_string(),
            false,
            true,
        ),
        (
            roles
                .get("mints")
                .get("reserve_borrow_fee")
                .as_str()
                .to_string(),
            false,
            false,
        ),
        (roles.get("supply_vault").as_str().to_string(), false, true),
        (roles.get("source_ata").as_str().to_string(), false, true),
        (
            roles.get("token_program").as_str().to_string(),
            false,
            false,
        ),
        (sysvar_instructions_text(), false, false),
        (klend_program_text(), false, false),
        (klend_program_text(), false, false),
        (market_authority.to_string(), false, false),
        (farms_program_text(), false, false),
        (
            roles.get("deposit_reserves").as_arr()[0]
                .as_str()
                .to_string(),
            false,
            true,
        ),
        (
            roles.get("deposit_reserves").as_arr()[1]
                .as_str()
                .to_string(),
            false,
            true,
        ),
    ];
    let actual_metas: Vec<(String, bool, bool)> = main
        .accounts()
        .iter()
        .map(|meta| {
            (
                meta.address().as_str().to_string(),
                meta.is_signer(),
                meta.is_writable(),
            )
        })
        .collect();
    assert_eq!(actual_metas, expected_metas);
    assert_eq!(
        main.data(),
        &[REPAY_DISCRIMINATOR.as_slice(), &40u64.to_le_bytes()].concat()
    );

    // Source ATA is the canonical derived wallet ATA; no extra transfer,
    // creation, borrow or obligation initialization instruction exists.
    let wallet_key = Pubkey::from_str(roles.get("wallet").as_str()).unwrap();
    let token_program = Pubkey::from_str(roles.get("token_program").as_str()).unwrap();
    let mint = Pubkey::from_str(roles.get("mints").get("reserve_borrow_fee").as_str()).unwrap();
    let ata_program = Pubkey::new_from_array(ATA_PROGRAM_BYTES);
    let (derived_ata, _) = Pubkey::find_program_address(
        &[wallet_key.as_ref(), token_program.as_ref(), mint.as_ref()],
        &ata_program,
    );
    assert_eq!(roles.get("source_ata").as_str(), derived_ata.to_string());
    assert_eq!(plan.quote.liquidity_decimals, 6);
    assert_eq!(
        plan.instructions
            .iter()
            .filter(|instruction| matches!(
                instruction.kind(),
                InstructionKind::CreateAssociatedTokenAccount
                    | InstructionKind::InitObligation
                    | InstructionKind::InitUserMetadata
            ))
            .count(),
        0
    );
}

#[test]
fn t15_repay_penalty_helper_matches_vendor_vector() {
    let fixture = repay_fixture();
    let penalty_vector = fixture.get("penalty_vector");
    let mut accounts = base_accounts(&fixture);
    apply_patches(&mut accounts, penalty_vector);
    let reserve_account = accounts.get("reserve_borrow_fee").expect("reserve");
    let obligation_account = accounts.get("obligation").expect("obligation");
    let reserve = layout::decode_reserve(&reserve_account.data).expect("decode reserve");
    let obligation =
        layout::decode_obligation(&obligation_account.data).expect("decode obligation");
    let borrow = obligation
        .borrows
        .iter()
        .find(|borrow| borrow.reserve == reserve_account.address.as_str())
        .expect("target borrow");
    let settle_sf = penalty_vector.get("settle_sf").as_u128();
    let penalty = calculate_early_repay_penalty(
        &reserve,
        borrow,
        settle_sf,
        fixture.get("unix_timestamp").as_u64(),
    )
    .expect("penalty calculation");
    assert_eq!(penalty, penalty_vector.get("expected_penalty").as_u64());
    assert!(penalty > 0);
}

fn t36_write_pubkey(data: &mut [u8], offset: usize, text: &str) {
    let key = Pubkey::from_str(text).unwrap();
    data[offset..offset + 32].copy_from_slice(&key.to_bytes());
}

fn t36_write_u64(data: &mut [u8], offset: usize, value: u64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn t36_configure_scope_reserve(data: &mut [u8], feed: &str) {
    for offset in [5160usize, 5192, 5224] {
        data[offset..offset + 32].fill(0);
    }
    t36_write_pubkey(data, 5112, feed);
    for (offset, index) in [(5144usize, 13u16), (5152, 456u16)] {
        data[offset..offset + 2].copy_from_slice(&index.to_le_bytes());
        for i in 1..4 {
            data[offset + i * 2..offset + i * 2 + 2].copy_from_slice(&u16::MAX.to_le_bytes());
        }
    }
    t36_write_u64(data, 5088, 300);
    t36_write_u64(data, 5096, 180);
    t36_write_u64(data, 5104, 240);
    t36_write_u64(data, 5064, 0);
    t36_write_u64(data, 5072, 0);
    t36_write_u64(data, 5080, 0);
    data[5256] = 0;
}

#[test]
fn t36_scope_repay_uses_refreshed_round_and_sixth_feed_meta() {
    let fixture = repay_fixture();
    let vector = fixture
        .get("accept")
        .as_arr()
        .iter()
        .find(|case| case.get("id").as_str() == "repay_40")
        .expect("repay_40 vector");
    let feed = "3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH".to_string();
    let mut accounts = base_accounts(&fixture);
    apply_patches(&mut accounts, vector);
    let mut reserve_addresses = Vec::new();
    for account in accounts.values_mut() {
        if layout::decode_reserve(&account.data).is_ok() {
            t36_configure_scope_reserve(&mut account.data, &feed);
            account.data[25] = 0;
            reserve_addresses.push(account.address.as_str().to_string());
        }
    }
    let clock = clock_for(&fixture, 0);
    let target = role_address(&fixture, "target_reserve");
    let verified = verify_for_target(&fixture, &accounts, &target, clock).unwrap();
    let quote = OracleQuote {
        value: 1_000_000,
        exponent: 6,
        timestamp: clock.unix_timestamp,
        confidence: None,
        available: true,
    };
    let observation = OracleObservation {
        kind: OracleKind::Scope,
        address: feed.clone(),
        twap_address: None,
        price: quote.clone(),
        twap: Some(quote),
        full_verification: true,
    };
    let mut observations = BTreeMap::new();
    for address in &reserve_addresses {
        observations.insert(address.clone(), vec![observation.clone()]);
    }
    // Negative: missing Scope observation is rejected.
    assert!(refresh_position(&verified, &BTreeMap::new()).is_err());
    let refresh = refresh_position(&verified, &observations).unwrap();
    let mut source = ScriptedAccounts::new(accounts, &[]);
    let plan = plan_repay_refreshed(&mut source, &verified, &refresh, 40).unwrap();
    let kinds: Vec<InstructionKind> = plan
        .instructions
        .iter()
        .map(|instruction| instruction.kind())
        .collect();
    assert_eq!(kinds[0], InstructionKind::ComputeBudget);
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == InstructionKind::RefreshReserve)
            .count(),
        verified.reserves().len()
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == InstructionKind::RefreshObligation)
            .count(),
        1
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == InstructionKind::RepayV2)
            .count(),
        1
    );
    assert_eq!(kinds.last(), Some(&InstructionKind::RepayV2));
    assert!(!kinds.iter().any(|kind| matches!(
        kind,
        InstructionKind::DepositCollateralV2
            | InstructionKind::WithdrawCollateralV2
            | InstructionKind::BorrowV2
    )));
    for instruction in &plan.instructions {
        if instruction.kind() != InstructionKind::RefreshReserve {
            continue;
        }
        let metas = instruction.accounts();
        assert_eq!(metas.len(), 6);
        assert!(!metas[2].is_writable() && !metas[2].is_signer());
        assert!(!metas[3].is_writable() && !metas[3].is_signer());
        assert!(!metas[4].is_writable() && !metas[4].is_signer());
        assert_eq!(metas[5].address().as_str(), feed.as_str());
        assert!(!metas[5].is_writable() && !metas[5].is_signer());
    }
    let last_refresh = plan
        .instructions
        .iter()
        .filter(|instruction| instruction.kind() == InstructionKind::RefreshReserve)
        .last()
        .unwrap();
    assert_eq!(
        last_refresh.accounts()[0].address().as_str(),
        target.as_str()
    );
}

#[test]
fn t44_repay_debt_empty_keeps_placeholders_and_ignores_collateral_farm() {
    let fixture = repay_fixture();
    let vector = fixture
        .get("accept")
        .as_arr()
        .iter()
        .find(|case| case.get("id").as_str() == "repay_40")
        .expect("repay_40 vector");
    let feed = "3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH".to_string();
    let mut accounts = base_accounts(&fixture);
    apply_patches(&mut accounts, vector);
    let mut reserve_addresses = Vec::new();
    for account in accounts.values_mut() {
        if layout::decode_reserve(&account.data).is_ok() {
            t36_configure_scope_reserve(&mut account.data, &feed);
            account.data[25] = 0;
            reserve_addresses.push(account.address.as_str().to_string());
        }
    }
    let clock = clock_for(&fixture, 0);
    let target = role_address(&fixture, "target_reserve");
    let mut verified = verify_for_target(&fixture, &accounts, &target, clock).unwrap();
    let farm_key = Pubkey::new_from_array([0xd8; 32]);
    let farm_text = farm_key.to_string();
    let target_index = verified
        .reserves
        .iter()
        .position(|entry| entry.address == target)
        .unwrap();
    verified.reserves[target_index].reserve.farm_collateral = Some(farm_text.clone());
    for entry in &mut verified.reserves {
        entry.reserve.stale = true;
        entry.reserve.price_status = 0;
    }
    verified.obligation.stale = true;
    let quote = OracleQuote {
        value: 1_000_000,
        exponent: 6,
        timestamp: clock.unix_timestamp,
        confidence: None,
        available: true,
    };
    let observation = OracleObservation {
        kind: OracleKind::Scope,
        address: feed.clone(),
        twap_address: None,
        price: quote.clone(),
        twap: Some(quote),
        full_verification: true,
    };
    let mut observations = BTreeMap::new();
    for address in &reserve_addresses {
        observations.insert(address.clone(), vec![observation.clone()]);
    }
    let refresh = refresh_position(&verified, &observations).unwrap();
    let mut source = ScriptedAccounts::new(accounts, &[]);
    let plan = plan_repay_refreshed(&mut source, &verified, &refresh, 40).unwrap();
    let kinds: Vec<InstructionKind> = plan
        .instructions
        .iter()
        .map(|instruction| instruction.kind())
        .collect();
    assert_eq!(kinds[0], InstructionKind::ComputeBudget);
    assert_eq!(instructions_refresh_count(&plan), verified.reserves().len());
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| **kind == InstructionKind::RefreshObligation)
            .count(),
        1
    );
    assert_eq!(kinds.last(), Some(&InstructionKind::RepayV2));
    let main = plan.instructions.last().unwrap();
    let metas = main.accounts();
    assert_eq!(metas.len(), 13 + refresh.obligation.deposits.len());
    assert_eq!(metas[9].address().as_str(), klend_program_text());
    assert_eq!(metas[10].address().as_str(), klend_program_text());
    assert_eq!(metas[12].address().as_str(), farms_program_text());
    assert_eq!(
        metas[11].address().as_str(),
        Pubkey::find_program_address(
            &[
                b"lma",
                Pubkey::from_str(fixture.get("roles").get("market").as_str())
                    .unwrap()
                    .as_ref()
            ],
            &Pubkey::from_str(&klend_program_text()).unwrap(),
        )
        .0
        .to_string()
    );
    for index in [9, 10, 11, 12] {
        assert!(!metas[index].is_signer());
        assert!(!metas[index].is_writable());
    }
    assert!(
        !metas
            .iter()
            .any(|meta| meta.address().as_str() == farm_text)
    );
    for (offset, deposit) in refresh.obligation.deposits.iter().enumerate() {
        let meta = &metas[13 + offset];
        assert_eq!(meta.address().as_str(), deposit.reserve.as_str());
        assert!(meta.is_writable() && !meta.is_signer());
    }
    assert_eq!(&main.data()[..8], &REPAY_DISCRIMINATOR);
    assert_eq!(&main.data()[8..], &40u64.to_le_bytes());
}

fn instructions_refresh_count(plan: &position_repay::RepayPlan) -> usize {
    plan.instructions
        .iter()
        .filter(|instruction| instruction.kind() == InstructionKind::RefreshReserve)
        .count()
}
