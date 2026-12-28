//! Test-only support for T11 KLend position core and later operation targets.
//!
//! The private source modules are mounted by Rust path from their canonical
//! files; nothing here is exported by the library crate. Later independent
//! targets (T13–T16) can include this module and reuse the same verified
//! position, refresh prefix, referrer padding and health primitives.

#![allow(dead_code)]

#[path = "../../src/collateral.rs"]
pub(crate) mod collateral;
#[path = "../../src/fixed.rs"]
pub(crate) mod fixed;
#[path = "../../src/layout.rs"]
pub(crate) mod layout;
#[path = "../../src/observed.rs"]
pub(crate) mod observed;
#[path = "../../src/rpc.rs"]
pub(crate) mod rpc;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use base64::Engine;
use kamino_agent_data::contracts::StopReason;
use kamino_agent_data::shapes::{AccountId, ChainAccount, Slot};

/// Minimal ordered JSON value used by the offline KLend position fixtures.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Json {
    Null,
    Bool(bool),
    Number(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(BTreeMap<String, Json>),
}

impl Json {
    pub(crate) fn get(&self, key: &str) -> &Json {
        match self {
            Json::Obj(map) => map
                .get(key)
                .unwrap_or_else(|| panic!("missing key {key} in {self:?}")),
            _ => panic!("not an object when reading {key}"),
        }
    }

    pub(crate) fn opt(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(map) => map.get(key),
            _ => None,
        }
    }

    pub(crate) fn as_obj(&self) -> &BTreeMap<String, Json> {
        match self {
            Json::Obj(map) => map,
            _ => panic!("not an object: {self:?}"),
        }
    }

    pub(crate) fn as_arr(&self) -> &[Json] {
        match self {
            Json::Arr(items) => items,
            _ => panic!("not an array: {self:?}"),
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        match self {
            Json::Str(text) | Json::Number(text) => text,
            _ => panic!("not a string: {self:?}"),
        }
    }

    pub(crate) fn as_u64(&self) -> u64 {
        self.as_str()
            .parse()
            .unwrap_or_else(|_| panic!("not u64: {self:?}"))
    }

    pub(crate) fn as_u32(&self) -> u32 {
        u32::try_from(self.as_u64()).unwrap()
    }

    pub(crate) fn as_u16(&self) -> u16 {
        u16::try_from(self.as_u64()).unwrap()
    }

    pub(crate) fn as_u8(&self) -> u8 {
        u8::try_from(self.as_u64()).unwrap()
    }

    pub(crate) fn as_u128(&self) -> u128 {
        self.as_str()
            .parse()
            .unwrap_or_else(|_| panic!("not u128: {self:?}"))
    }

    pub(crate) fn as_bool(&self) -> bool {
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
        while let Some(b) = self.peek()
            && b.is_ascii_whitespace()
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
                if self.peek() == Some(b'-') {
                    self.pos += 1;
                }
                while matches!(self.peek(), Some(b) if b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'))
                {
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
                        other => panic!("unsupported JSON escape \\{}", other as char),
                    }
                }
                other => text.push(other as char),
            }
        }
    }
}

pub(crate) fn load_json(path: &str) -> Json {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    JsonParser::new(&text).parse()
}

pub(crate) fn common_fixture() -> Json {
    load_json("../../../fixtures/klend/position/common.json")
}

/// Scripted confirmed account source; every requested address resolves from
/// the map unless it was explicitly marked as a failed read.
pub(crate) struct ScriptedAccounts {
    pub(crate) accounts: BTreeMap<String, ChainAccount>,
    pub(crate) failed: BTreeSet<String>,
}

impl ScriptedAccounts {
    pub(crate) fn new(accounts: BTreeMap<String, ChainAccount>) -> Self {
        Self {
            accounts,
            failed: BTreeSet::new(),
        }
    }

    pub(crate) fn with_failure(mut self, address: &str) -> Self {
        self.failed.insert(address.to_string());
        self
    }

    pub(crate) fn account(&self, address: &str) -> &ChainAccount {
        self.accounts
            .get(address)
            .unwrap_or_else(|| panic!("missing fixture account {address}"))
    }

    pub(crate) fn account_mut(&mut self, address: &str) -> &mut ChainAccount {
        self.accounts
            .get_mut(address)
            .unwrap_or_else(|| panic!("missing fixture account {address}"))
    }
}

impl self::rpc::KlendAccountSource for ScriptedAccounts {
    fn scan_program_accounts(
        &mut self,
        _query: &self::rpc::AccountScanQuery,
    ) -> self::rpc::ScanPage {
        self::rpc::ScanPage::Failed {
            reason: StopReason::SourceFailed,
            context_slot: None,
        }
    }

    fn get_account(&mut self, address: &AccountId) -> self::rpc::AccountResponse {
        if self.failed.contains(address.as_str()) {
            return self::rpc::AccountResponse::Failed {
                reason: StopReason::SourceFailed,
                context_slot: None,
            };
        }
        match self.accounts.get(address.as_str()) {
            Some(account) => self::rpc::AccountResponse::Found(account.clone()),
            None => self::rpc::AccountResponse::NotFound { context_slot: None },
        }
    }
}

pub(crate) fn decode_base64(text: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .unwrap_or_else(|error| panic!("invalid fixture base64: {error}"))
}

pub(crate) fn fixture_accounts_by_role(fixture: &Json) -> BTreeMap<String, ChainAccount> {
    let slot = Slot(fixture.get("slot").as_u64());
    let mut accounts = BTreeMap::new();
    for entry in fixture.get("accounts").as_arr() {
        let role = entry.get("role").as_str();
        let address = AccountId::new(entry.get("address").as_str());
        let owner = AccountId::new(entry.get("owner").as_str());
        let account_slot = match entry.opt("slot") {
            Some(value) => Slot(value.as_u64()),
            None => slot,
        };
        let account = ChainAccount {
            address,
            owner,
            data: decode_base64(entry.get("data_base64").as_str()),
            slot: Some(account_slot),
        };
        accounts.insert(role.to_string(), account);
    }
    accounts
}

pub(crate) fn source_from_roles(roles: &BTreeMap<String, ChainAccount>) -> ScriptedAccounts {
    ScriptedAccounts::new(
        roles
            .values()
            .map(|account| (account.address.as_str().to_string(), account.clone()))
            .collect(),
    )
}

pub(crate) fn address_by_role(fixture: &Json, role: &str) -> String {
    fixture
        .get("accounts")
        .as_arr()
        .iter()
        .find(|entry| entry.get("role").as_str() == role)
        .unwrap_or_else(|| panic!("missing fixture role {role}"))
        .get("address")
        .as_str()
        .to_string()
}

pub(crate) fn decode_hex(text: &str) -> Vec<u8> {
    assert!(text.len() % 2 == 0, "odd hex length");
    (0..text.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap())
        .collect()
}

pub(crate) fn write_u64(data: &mut [u8], offset: usize, value: u64) {
    data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

pub(crate) fn write_pubkey_text(data: &mut [u8], offset: usize, text: &str) {
    use std::str::FromStr;
    let key = solana_pubkey::Pubkey::from_str(text).unwrap();
    data[offset..offset + 32].copy_from_slice(key.as_ref());
}

pub(crate) fn patch_bytes(target: &mut [u8], offset: usize, bytes: &[u8]) {
    target[offset..offset + bytes.len()].copy_from_slice(bytes);
}

/// Configure one reserve account payload to the single-segment Scope-only
/// layout used by T36 action tests (synthetic values; not mainnet capture).
pub(crate) fn configure_scope_reserve_data(data: &mut [u8], feed: &str, spot: u16, twap: u16) {
    for offset in [5160usize, 5192, 5224] {
        data[offset..offset + 32].fill(0);
    }
    write_pubkey_text(data, 5112, feed);
    for (offset, index) in [(5144usize, spot), (5152, twap)] {
        data[offset..offset + 2].copy_from_slice(&index.to_le_bytes());
        for i in 1..4 {
            data[offset + i * 2..offset + i * 2 + 2].copy_from_slice(&u16::MAX.to_le_bytes());
        }
    }
    write_u64(data, 5088, 300);
    write_u64(data, 5096, 180);
    write_u64(data, 5104, 240);
    write_u64(data, 5064, 0);
    write_u64(data, 5072, 0);
    write_u64(data, 5080, 0);
    data[5256] = 0;
}

/// Build the Scope observation quote map for the requested reserve addresses.
pub(crate) fn scope_observations(
    reserve_addresses: &[String],
    feed: &str,
    value: u128,
    exponent: u32,
    timestamp: u64,
    twap_value: u128,
    twap_exponent: u32,
    twap_timestamp: u64,
) -> BTreeMap<String, Vec<crate::position_support::collateral::position_risk::OracleObservation>> {
    use crate::position_support::collateral::position_risk::{
        OracleKind, OracleObservation, OracleQuote,
    };
    let price = OracleQuote {
        value,
        exponent,
        timestamp,
        confidence: None,
        available: true,
    };
    let twap = OracleQuote {
        value: twap_value,
        exponent: twap_exponent,
        timestamp: twap_timestamp,
        confidence: None,
        available: true,
    };
    let observation = OracleObservation {
        kind: OracleKind::Scope,
        address: feed.to_string(),
        twap_address: None,
        price,
        twap: Some(twap),
        full_verification: true,
    };
    let mut map = BTreeMap::new();
    for address in reserve_addresses {
        map.insert(address.clone(), vec![observation.clone()]);
    }
    map
}

/// Switch every reserve account in a scripted account map to a single-segment
/// Scope config and return the unique reserve addresses.
pub(crate) fn configure_all_scope_reserves(
    accounts: &mut BTreeMap<String, ChainAccount>,
    feed: &str,
) -> Vec<String> {
    let mut addresses = Vec::new();
    for account in accounts.values_mut() {
        if self::layout::decode_reserve(&account.data).is_ok() {
            configure_scope_reserve_data(&mut account.data, feed, 13, 456);
            addresses.push(account.address.as_str().to_string());
        }
    }
    addresses.sort();
    addresses.dedup();
    addresses
}

/// Load one raw account payload from the T29 public Scope capture final GMA
/// batch. The original fixture is read-only test input, never modified.
pub(crate) fn t29_capture_account_data(address: &str) -> Option<Vec<u8>> {
    let capture = load_json(
        "../../../fixtures/rpc/position-scope-mainnet/independent-exploration-capture.json",
    );
    capture
        .get("batch")
        .get("accounts")
        .as_arr()
        .iter()
        .find(|account| account.get("pubkey").as_str() == address)
        .map(|account| {
            base64::engine::general_purpose::STANDARD
                .decode(account.get("dataB64").as_str())
                .expect("T29 capture account base64")
        })
}
