//! T29 Scope evidence fixture validation.
//!
//! This test reads only repository fixtures and performs independent decoding
//! and checked integer arithmetic. It does not call RPC, does not use a signer
//! or key material, and does not import production KLend or Scope decoders as
//! an oracle.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde_json::{Value, json};

const CAPTURE_FILE: &str = "independent-exploration-capture.json";
const CAPTURE_SHA256: &str = "3af1bfbe6f86ae18947fc61a4b483fbb37126425b85b66d7641be8071c92536e";
const SCOPE_TYPES_FILE: &str = "scope-types-and-feed-decode.json";
const SCOPE_TYPES_SHA256: &str = "d23ccb08e8d5596e09d853dd51a7b6a36b105ab629810b4538157315aa9aa50b";
const EXPECTED_FILE: &str = "expected-corrected.json";
const MANIFEST_FILE: &str = "manifest.json";
const README_FILE: &str = "README.md";

fn address(bytes: [u8; 32]) -> &'static str {
    Box::leak(bs58::encode(bytes).into_string().into_boxed_str())
}

fn wallet_address() -> &'static str {
    address([
        0xb1, 0x08, 0x59, 0x2b, 0x64, 0x4a, 0x96, 0xf9, 0x6b, 0x52, 0xee, 0x4f, 0x9a, 0x7d, 0xa4,
        0xe3, 0xf3, 0x66, 0xae, 0x4a, 0xdc, 0x37, 0xf6, 0x49, 0xda, 0x11, 0x9c, 0x90, 0x4d, 0xf1,
        0xa1, 0xa1,
    ])
}

fn market_address() -> &'static str {
    address([
        0x66, 0x7a, 0xe8, 0xd4, 0x58, 0x55, 0xa9, 0x75, 0x50, 0x53, 0x49, 0x2c, 0x80, 0x4a, 0x1e,
        0x70, 0xd1, 0x00, 0x58, 0x19, 0xa8, 0x3a, 0x2b, 0xe2, 0x76, 0x9b, 0x19, 0x0d, 0x0d, 0x2d,
        0xe1, 0x12,
    ])
}

fn obligation_address() -> &'static str {
    address([
        0xd7, 0x89, 0xe4, 0x0f, 0xb1, 0x16, 0x7c, 0xf7, 0x5d, 0x3d, 0x5f, 0x6b, 0x05, 0x5e, 0xaa,
        0xf7, 0x2d, 0x2c, 0xb0, 0x37, 0x1c, 0x76, 0x17, 0x58, 0x69, 0xc7, 0xfd, 0x6e, 0x80, 0xcc,
        0xc7, 0x22,
    ])
}

fn deposit_reserve_address() -> &'static str {
    address([
        0xb3, 0xca, 0x89, 0x6f, 0xdd, 0x9e, 0x73, 0x19, 0xa2, 0x6e, 0x06, 0xcd, 0xf9, 0xad, 0x5f,
        0xee, 0x4e, 0x23, 0xf2, 0x49, 0xbb, 0x40, 0x67, 0xc8, 0x9d, 0x5b, 0x60, 0x2a, 0xcd, 0x22,
        0xe0, 0x6c,
    ])
}

fn borrow_reserve_address() -> &'static str {
    address([
        0x1f, 0x54, 0xeb, 0x6c, 0x2f, 0x83, 0xf1, 0x20, 0x88, 0xc3, 0x32, 0x7d, 0xe0, 0x22, 0x6f,
        0x9f, 0xf6, 0x94, 0x74, 0x5e, 0xcb, 0xe6, 0x5b, 0x8f, 0x71, 0xcb, 0x7a, 0xfb, 0x17, 0x23,
        0xc2, 0x84,
    ])
}

fn feed_address() -> &'static str {
    address([
        0x2a, 0xcb, 0xba, 0xc7, 0x49, 0x36, 0xe2, 0x52, 0x22, 0x3a, 0xf2, 0xe2, 0x4b, 0x8d, 0x68,
        0x01, 0xc7, 0x0c, 0x0e, 0x37, 0x5a, 0x5f, 0xe9, 0xb4, 0x06, 0xfb, 0x9a, 0xc5, 0x99, 0x13,
        0x9b, 0x2a,
    ])
}

fn feed_owner_address() -> &'static str {
    address([
        0xf1, 0x84, 0x25, 0x44, 0xb9, 0x8f, 0x16, 0xdd, 0x81, 0xe7, 0xa7, 0x0c, 0x83, 0x4d, 0x85,
        0x86, 0x0c, 0x58, 0xbb, 0xc8, 0xdb, 0x52, 0xc2, 0x1f, 0xe2, 0xbc, 0x4c, 0xdf, 0xca, 0x2f,
        0x5e, 0x03,
    ])
}

fn clock_address() -> &'static str {
    address([
        0x06, 0xa7, 0xd5, 0x17, 0x18, 0xc7, 0x74, 0xc9, 0x28, 0x56, 0x63, 0x98, 0x69, 0x1d, 0x5e,
        0xb6, 0x8b, 0x5e, 0xb8, 0xa3, 0x9b, 0x4b, 0x6d, 0x5c, 0x73, 0x55, 0x5b, 0x21, 0x00, 0x00,
        0x00, 0x00,
    ])
}

fn clock_owner_address() -> &'static str {
    address([
        0x06, 0xa7, 0xd5, 0x17, 0x18, 0x75, 0xf7, 0x29, 0xc7, 0x3d, 0x93, 0x40, 0x8f, 0x21, 0x61,
        0x20, 0x06, 0x7e, 0xd8, 0x8c, 0x76, 0xe0, 0x8c, 0x28, 0x7f, 0xc1, 0x94, 0x60, 0x00, 0x00,
        0x00, 0x00,
    ])
}

fn token_program_address() -> &'static str {
    address([
        0x06, 0xdd, 0xf6, 0xe1, 0xd7, 0x65, 0xa1, 0x93, 0xd9, 0xcb, 0xe1, 0x46, 0xce, 0xeb, 0x79,
        0xac, 0x1c, 0xb4, 0x85, 0xed, 0x5f, 0x5b, 0x37, 0x91, 0x3a, 0x8c, 0xf5, 0x85, 0x7e, 0xff,
        0x00, 0xa9,
    ])
}

fn token_usdc_ata_address() -> &'static str {
    address([
        0x1f, 0x49, 0x5e, 0xe8, 0xa0, 0x3f, 0x2f, 0x8b, 0x85, 0x0f, 0xa9, 0xdf, 0xdd, 0x6a, 0xcc,
        0xa1, 0x1b, 0xfa, 0xfa, 0x58, 0x39, 0x70, 0x83, 0xcc, 0xd4, 0x70, 0xbf, 0xcb, 0x79, 0x31,
        0x30, 0x54,
    ])
}

fn token_cbbtc_ata_address() -> &'static str {
    address([
        0xc6, 0x62, 0x8e, 0x8d, 0x74, 0x98, 0x44, 0x89, 0xc9, 0x78, 0x67, 0x05, 0xab, 0xb7, 0x4a,
        0x8d, 0xe4, 0x52, 0x7a, 0x4c, 0x07, 0x38, 0x6b, 0xe9, 0xb1, 0x96, 0x12, 0x29, 0x5e, 0x2a,
        0xf6, 0xc1,
    ])
}

fn oracle_mappings_address() -> &'static str {
    address([
        0x3b, 0x5a, 0x81, 0x13, 0x57, 0xe5, 0x65, 0x08, 0x62, 0x00, 0xfb, 0xa2, 0xa6, 0x4e, 0xe7,
        0x6c, 0x5c, 0x90, 0x68, 0xc7, 0x2a, 0x2f, 0x6e, 0x97, 0x41, 0x36, 0x1e, 0x19, 0x84, 0x3a,
        0x53, 0xb3,
    ])
}

fn genesis_hash_address() -> &'static str {
    address([
        0x45, 0x29, 0x69, 0x98, 0xa6, 0xf8, 0xe2, 0xa7, 0x84, 0xdb, 0x5d, 0x9f, 0x95, 0xe1, 0x8f,
        0xc2, 0x3f, 0x70, 0x44, 0x1a, 0x10, 0x39, 0x44, 0x68, 0x01, 0x08, 0x98, 0x79, 0xb0, 0x8c,
        0x7e, 0xf0,
    ])
}

const SCAN_SLOT: u64 = 485_943_884;
const EXPLORATION_HIGHEST_SLOT: u64 = 485_943_898;
const F_SLOT: u64 = 485_943_898;
const B_SLOT: u64 = 485_943_898;
const BLOCK_TIME: i64 = 1_798_233_422;
const CLOCK_TIMESTAMP: i64 = 1_798_233_425;
const OBLIGATION_TIMESTAMP_U32: u32 = 1_796_440_665;
const OBLIGATION_FIRST_DEBT_U128: u128 = 1_511_607_529_512_508_577_549_771;
const OBLIGATION_FIRST_DEBT_LOW_U64: u64 = 7_533_136_453_079_928_267;
const SCOPE_TYPES_COMMIT: &str = "2fb674083e98ced60fc4df95814358926f28ea46";
const SCOPE_DISCRIMINATOR_HEX: &str = "598076dd0648b492";
const DATED_PRICE_BASE_OFFSET: usize = 40;
const DATED_PRICE_STRIDE: usize = 56;
const SCOPE_ARRAY_LENGTH: usize = 512;
const SCOPE_ACCOUNT_LEN: usize = 28_712;

// Architecture §9.1 independent expected values.
const PLAN_PRICES: [(u16, u64, u64, u64, u64, &str); 4] = [
    (
        13,
        99_986_626_000_000_000,
        17,
        485_943_656,
        1_798_233_372,
        "1152767312884820856",
    ),
    (
        456,
        99_979_454,
        8,
        485_943_626,
        1_798_233_365,
        "1152684625354510453",
    ),
    (
        175,
        494_400_082_756_814_850,
        13,
        485_943_826,
        1_798_233_409,
        "57000448728973663826665",
    ),
    (
        462,
        4_938_910_640_000,
        8,
        485_943_825,
        1_798_233_408,
        "56941762861875655466182",
    ),
];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("host layer directory")
        .parent()
        .expect("crates directory")
        .parent()
        .expect("workspace root")
        .to_path_buf()
}

fn fixture_dir() -> PathBuf {
    workspace_root().join("fixtures/rpc/position-scope-mainnet")
}

fn read_text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&read_text(path))
        .unwrap_or_else(|error| panic!("parse {}: {error}", path.display()))
}

fn fixture_json(name: &str) -> Value {
    read_json(&fixture_dir().join(name))
}

fn sha256_hex(data: &[u8]) -> String {
    let digest = sha256_bytes(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut hash: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_length = (data.len() as u64).wrapping_mul(8);
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_length.to_be_bytes());
    for chunk in message.chunks_exact(64) {
        let mut schedule = [0u32; 64];
        for (index, word) in schedule.iter_mut().take(16).enumerate() {
            let base = index * 4;
            *word = u32::from_be_bytes([
                chunk[base],
                chunk[base + 1],
                chunk[base + 2],
                chunk[base + 3],
            ]);
        }
        for index in 16..64 {
            let s0 = schedule[index - 15].rotate_right(7)
                ^ schedule[index - 15].rotate_right(18)
                ^ (schedule[index - 15] >> 3);
            let s1 = schedule[index - 2].rotate_right(17)
                ^ schedule[index - 2].rotate_right(19)
                ^ (schedule[index - 2] >> 10);
            schedule[index] = schedule[index - 16]
                .wrapping_add(s0)
                .wrapping_add(schedule[index - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = hash;
        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[index])
                .wrapping_add(schedule[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        hash[0] = hash[0].wrapping_add(a);
        hash[1] = hash[1].wrapping_add(b);
        hash[2] = hash[2].wrapping_add(c);
        hash[3] = hash[3].wrapping_add(d);
        hash[4] = hash[4].wrapping_add(e);
        hash[5] = hash[5].wrapping_add(f);
        hash[6] = hash[6].wrapping_add(g);
        hash[7] = hash[7].wrapping_add(h);
    }
    let mut out = [0u8; 32];
    for (index, word) in hash.iter().enumerate() {
        out[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn get_str<'a>(value: &'a Value, path: &str) -> Result<&'a str, String> {
    value
        .as_str()
        .ok_or_else(|| format!("{path} must be a string"))
}

fn get_u64(value: &Value, path: &str) -> Result<u64, String> {
    value
        .as_u64()
        .ok_or_else(|| format!("{path} must be an unsigned integer"))
}

fn get_bool(value: &Value, path: &str) -> Result<bool, String> {
    value
        .as_bool()
        .ok_or_else(|| format!("{path} must be a boolean"))
}

fn get_arr<'a>(value: &'a Value, path: &str) -> Result<&'a Vec<Value>, String> {
    value
        .as_array()
        .ok_or_else(|| format!("{path} must be an array"))
}

fn get_obj<'a>(value: &'a Value, path: &str) -> Result<&'a serde_json::Map<String, Value>, String> {
    value
        .as_object()
        .ok_or_else(|| format!("{path} must be an object"))
}

fn read_le<const N: usize>(data: &[u8], offset: usize, path: &str) -> Result<[u8; N], String> {
    let end = offset
        .checked_add(N)
        .ok_or_else(|| format!("{path}: offset overflow"))?;
    let slice = data
        .get(offset..end)
        .ok_or_else(|| format!("{path}: truncated at offset {offset} need {N} bytes"))?;
    let mut out = [0u8; N];
    out.copy_from_slice(slice);
    Ok(out)
}

fn read_u16(data: &[u8], offset: usize, path: &str) -> Result<u16, String> {
    Ok(u16::from_le_bytes(read_le::<2>(data, offset, path)?))
}

fn read_u32(data: &[u8], offset: usize, path: &str) -> Result<u32, String> {
    Ok(u32::from_le_bytes(read_le::<4>(data, offset, path)?))
}

fn read_u64(data: &[u8], offset: usize, path: &str) -> Result<u64, String> {
    Ok(u64::from_le_bytes(read_le::<8>(data, offset, path)?))
}

fn read_i64(data: &[u8], offset: usize, path: &str) -> Result<i64, String> {
    Ok(i64::from_le_bytes(read_le::<8>(data, offset, path)?))
}

fn read_u128(data: &[u8], offset: usize, path: &str) -> Result<u128, String> {
    Ok(u128::from_le_bytes(read_le::<16>(data, offset, path)?))
}

fn read_u16x4(data: &[u8], offset: usize, path: &str) -> Result<[u16; 4], String> {
    Ok([
        read_u16(data, offset, path)?,
        read_u16(data, offset + 2, path)?,
        read_u16(data, offset + 4, path)?,
        read_u16(data, offset + 6, path)?,
    ])
}

fn decode_b64_data(data: &Value, path: &str) -> Result<Vec<u8>, String> {
    let pair = get_arr(data, path)?;
    if pair.len() != 2 || pair[1].as_str() != Some("base64") {
        return Err(format!("{path} must be [base64, \"base64\"]"));
    }
    let encoded = get_str(&pair[0], &format!("{path}[0]"))?;
    base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|error| format!("{path}[0] invalid base64: {error}"))
}

struct VerifiedAccount {
    owner: String,
    executable: bool,
    raw: Vec<u8>,
    sha256: String,
}

struct VerifiedGma {
    context_slot: u64,
    min_context_slot: u64,
    b_slot: u64,
    accounts: BTreeMap<String, VerifiedAccount>,
}

impl VerifiedGma {
    fn account(&self, address: &str) -> Result<&VerifiedAccount, String> {
        self.accounts
            .get(address)
            .ok_or_else(|| format!("missing batch account {address}"))
    }
}

fn validate_gma_capture(capture: &Value) -> Result<VerifiedGma, String> {
    if capture.get("schemaVersion").and_then(Value::as_u64) != Some(1) {
        return Err("capture schemaVersion must be 1".into());
    }
    if capture.get("network").and_then(Value::as_str) != Some("mainnet-beta") {
        return Err("capture network must be mainnet-beta".into());
    }
    if capture.get("endpoint").and_then(Value::as_str)
        != Some("https://api.mainnet-beta.solana.com")
    {
        return Err("capture endpoint mismatch".into());
    }
    if capture.get("genesisHash").and_then(Value::as_str) != Some(genesis_hash_address()) {
        return Err("capture genesisHash mismatch".into());
    }
    let slots = capture.get("slots").ok_or("capture missing slots")?;
    let scan_slot = get_u64(&slots["scanSlot"], "slots.scanSlot")?;
    let exploration_highest = get_u64(
        &slots["explorationHighestSlot"],
        "slots.explorationHighestSlot",
    )?;
    let f_slot = get_u64(&slots["F"], "slots.F")?;
    let b_slot = get_u64(&slots["B"], "slots.B")?;
    if scan_slot != SCAN_SLOT
        || exploration_highest != EXPLORATION_HIGHEST_SLOT
        || f_slot != F_SLOT.max(SCAN_SLOT).max(EXPLORATION_HIGHEST_SLOT)
        || b_slot != B_SLOT
    {
        return Err(format!(
            "slot evidence mismatch: S={scan_slot} explorationHighest={exploration_highest} F={f_slot} B={b_slot}"
        ));
    }

    let exchanges = get_arr(
        capture.get("exchanges").ok_or("missing exchanges")?,
        "exchanges",
    )?;
    if exchanges.is_empty() {
        return Err("capture has no exchanges".into());
    }
    let allowed_methods = [
        "getGenesisHash",
        "getSlot",
        "getBlockTime",
        "getProgramAccounts",
        "getAccountInfo",
        "getTokenAccountsByOwner",
        "getMultipleAccounts",
    ];
    for (index, exchange) in exchanges.iter().enumerate() {
        let method = get_str(&exchange["method"], &format!("exchanges[{index}].method"))?;
        if !allowed_methods.contains(&method) {
            return Err(format!(
                "exchanges[{index}] uses read-only method allowlist violation: {method}"
            ));
        }
    }
    let last_index = exchanges.len() - 1;
    let last = &exchanges[last_index];
    if last["method"].as_str() != Some("getMultipleAccounts") {
        return Err("last exchange must be getMultipleAccounts".into());
    }
    let last_id = last["id"].clone();
    let params = get_arr(&last["params"], "last exchange params")?;
    if params.len() != 2 {
        return Err("last getMultipleAccounts params must have two entries".into());
    }
    let requested_values = get_arr(&params[0], "getMultipleAccounts accounts")?;
    if requested_values.len() != 21 {
        return Err(format!(
            "getMultipleAccounts must request 21 accounts, got {}",
            requested_values.len()
        ));
    }
    let mut requested = Vec::with_capacity(21);
    let mut seen_requested = BTreeSet::new();
    for (index, value) in requested_values.iter().enumerate() {
        let address = get_str(value, &format!("getMultipleAccounts accounts[{index}]"))?;
        if !seen_requested.insert(address.to_string()) {
            return Err(format!("duplicate requested account {address}"));
        }
        requested.push(address.to_string());
    }
    let options = get_obj(&params[1], "getMultipleAccounts options")?;
    if options.get("encoding").and_then(Value::as_str) != Some("base64")
        || options.get("commitment").and_then(Value::as_str) != Some("confirmed")
    {
        return Err("getMultipleAccounts must use base64 and confirmed".into());
    }
    let min_context_slot = get_u64(
        options
            .get("minContextSlot")
            .ok_or("getMultipleAccounts missing minContextSlot")?,
        "minContextSlot",
    )?;
    if min_context_slot != f_slot {
        return Err(format!(
            "minContextSlot {min_context_slot} must equal F {f_slot}"
        ));
    }

    let response = &last["response"];
    if response["jsonrpc"].as_str() != Some("2.0") || response["id"] != last_id {
        return Err("getMultipleAccounts response envelope mismatch".into());
    }
    let result = response
        .get("result")
        .ok_or("getMultipleAccounts response missing result")?;
    let context_slot = get_u64(&result["context"]["slot"], "response context slot")?;
    if context_slot != b_slot || context_slot < f_slot {
        return Err(format!(
            "response context slot {context_slot} must equal B {b_slot} and be >= F {f_slot}"
        ));
    }
    let values = get_arr(
        result.get("value").ok_or("response missing value")?,
        "response value",
    )?;
    if values.len() != 21 {
        return Err(format!(
            "getMultipleAccounts must return 21 account values, got {}",
            values.len()
        ));
    }

    let batch = capture.get("batch").ok_or("capture missing batch")?;
    let batch_order = get_arr(&batch["requestedOrder"], "batch.requestedOrder")?;
    let batch_order_values = batch_order
        .iter()
        .enumerate()
        .map(|(index, value)| get_str(value, &format!("batch.requestedOrder[{index}]")))
        .collect::<Result<Vec<_>, _>>()?;
    if batch_order_values != requested.iter().map(String::as_str).collect::<Vec<_>>() {
        return Err(
            "batch.requestedOrder does not match last getMultipleAccounts request order".into(),
        );
    }
    if get_u64(&batch["count"], "batch.count")? != 21
        || get_u64(&batch["contextSlot"], "batch.contextSlot")? != context_slot
        || get_u64(&batch["minContextSlotF"], "batch.minContextSlotF")? != min_context_slot
    {
        return Err("batch context/count metadata mismatch".into());
    }
    let batch_accounts = get_arr(&batch["accounts"], "batch.accounts")?;
    if batch_accounts.len() != 21 {
        return Err(format!(
            "batch.accounts must contain 21 accounts, got {}",
            batch_accounts.len()
        ));
    }

    let mut accounts = BTreeMap::new();
    for (index, (address, raw_value)) in requested.iter().zip(values.iter()).enumerate() {
        let path = format!("response.value[{index}]");
        if raw_value.is_null() {
            return Err(format!("{path} must not be null"));
        }
        let batch_account = &batch_accounts[index];
        if batch_account["pubkey"].as_str() != Some(address.as_str()) {
            return Err(format!(
                "{path} pubkey/order mismatch: expected {address}, batch has {}",
                batch_account["pubkey"]
            ));
        }
        let owner = get_str(&raw_value["owner"], &format!("{path}.owner"))?;
        let executable = get_bool(&raw_value["executable"], &format!("{path}.executable"))?;
        let lamports = get_u64(&raw_value["lamports"], &format!("{path}.lamports"))?;
        let raw = decode_b64_data(&raw_value["data"], &format!("{path}.data"))?;
        let digest = sha256_hex(&raw);
        let data_len = raw.len();

        if batch_account["owner"].as_str() != Some(owner)
            || batch_account["executable"].as_bool() != Some(executable)
            || batch_account["lamports"].as_u64() != Some(lamports)
            || batch_account["dataLen"].as_u64() != Some(data_len as u64)
            || batch_account["dataB64"].as_str() != raw_value["data"][0].as_str()
            || batch_account["sha256"].as_str() != Some(digest.as_str())
        {
            return Err(format!(
                "{path} account {address} metadata/bytes/sha256 does not match batch.accounts"
            ));
        }
        if accounts
            .insert(
                address.clone(),
                VerifiedAccount {
                    owner: owner.to_string(),
                    executable,
                    raw,
                    sha256: digest,
                },
            )
            .is_some()
        {
            return Err(format!("duplicate account {address}"));
        }
    }
    for expected_address in [
        market_address(),
        obligation_address(),
        deposit_reserve_address(),
        borrow_reserve_address(),
        feed_address(),
        clock_address(),
        token_program_address(),
        token_usdc_ata_address(),
        token_cbbtc_ata_address(),
    ] {
        if !accounts.contains_key(expected_address) {
            return Err(format!("missing required account {expected_address}"));
        }
    }
    let clock = &accounts[clock_address()];
    if clock.owner != clock_owner_address() || clock.executable || clock.raw.len() != 40 {
        return Err("Clock account owner/executable/length mismatch".into());
    }
    let clock_slot = read_u64(&clock.raw, 0, "clock.slot")?;
    let clock_timestamp = read_i64(&clock.raw, 32, "clock.unix_timestamp")?;
    if clock_slot != b_slot || clock_timestamp != CLOCK_TIMESTAMP {
        return Err(format!(
            "Clock raw values mismatch: slot={clock_slot} timestamp={clock_timestamp}"
        ));
    }

    Ok(VerifiedGma {
        context_slot,
        min_context_slot,
        b_slot,
        accounts,
    })
}

fn expected_price_rows(expected: &Value) -> Result<&Vec<Value>, String> {
    let feed = expected
        .get("scopeFeed")
        .ok_or("expected missing scopeFeed")?;
    get_arr(
        feed.get("prices")
            .ok_or("expected scopeFeed missing prices")?,
        "scopeFeed.prices",
    )
}

fn validate_expected(expected: &Value, gma: &VerifiedGma) -> Result<(), String> {
    if expected.get("schemaVersion").and_then(Value::as_u64) != Some(1) {
        return Err("expected-corrected schemaVersion must be 1".into());
    }
    if expected.get("network").and_then(Value::as_str) != Some("mainnet-beta")
        || expected.get("commitment").and_then(Value::as_str) != Some("confirmed")
    {
        return Err("expected-corrected network/commitment mismatch".into());
    }
    let derived = expected
        .get("derivedFrom")
        .ok_or("expected missing derivedFrom")?;
    if derived["file"].as_str() != Some(CAPTURE_FILE)
        || derived["sha256"].as_str() != Some(CAPTURE_SHA256)
        || derived["sourceSummaryUsedAsOracle"].as_bool() != Some(false)
        || derived["method"].as_str() != Some("getMultipleAccounts")
        || derived["rawResponseAccounts"].as_u64() != Some(21)
        || derived["contextSlot"].as_u64() != Some(gma.context_slot)
        || derived["minContextSlot"].as_u64() != Some(gma.min_context_slot)
    {
        return Err("expected-corrected derivedFrom evidence mismatch".into());
    }

    let vector = expected
        .get("publicVector")
        .ok_or("expected missing publicVector")?;
    for (field, address) in [
        ("wallet", wallet_address()),
        ("market", market_address()),
        ("obligation", obligation_address()),
        ("depositReserve", deposit_reserve_address()),
        ("borrowReserve", borrow_reserve_address()),
        ("scopeFeed", feed_address()),
    ] {
        if vector[field].as_str() != Some(address) {
            return Err(format!("expected publicVector.{field} mismatch"));
        }
    }

    let slots = expected.get("slots").ok_or("expected missing slots")?;
    if slots["scanSlot"].as_u64() != Some(SCAN_SLOT)
        || slots["explorationHighestSlot"].as_u64() != Some(EXPLORATION_HIGHEST_SLOT)
        || slots["F"].as_u64() != Some(F_SLOT)
        || slots["B"].as_u64() != Some(B_SLOT)
        || slots["BgeF"].as_bool() != Some(true)
        || slots["getBlockTimeUnixSeconds"].as_i64() != Some(BLOCK_TIME)
        || slots["getBlockTimeUsed"].as_bool() != Some(false)
        || slots["BminusScanSlot"].as_u64() != Some(14)
    {
        return Err("expected slots evidence mismatch".into());
    }
    let clock_expected = slots.get("clock").ok_or("expected missing clock")?;
    let clock = gma.account(clock_address())?;
    let raw_clock_slot = read_u64(&clock.raw, 0, "clock.slot")?;
    let raw_clock_timestamp = read_i64(&clock.raw, 32, "clock.unix_timestamp")?;
    if raw_clock_slot != gma.b_slot
        || raw_clock_timestamp != CLOCK_TIMESTAMP
        || clock_expected["address"].as_str() != Some(clock_address())
        || clock_expected["owner"].as_str() != Some(clock_owner_address())
        || clock_expected["executable"].as_bool() != Some(false)
        || clock_expected["dataLen"].as_u64() != Some(40)
        || clock_expected["slot"].as_u64() != Some(raw_clock_slot)
        || clock_expected["unixTimestamp"].as_i64() != Some(raw_clock_timestamp)
    {
        return Err(format!(
            "expected Clock mismatch: raw slot={raw_clock_slot} timestamp={raw_clock_timestamp}"
        ));
    }
    if raw_clock_timestamp == BLOCK_TIME {
        return Err("Clock timestamp must not use getBlockTime".into());
    }

    let feed_expected = expected
        .get("scopeFeed")
        .ok_or("expected missing scopeFeed")?;
    let feed = gma.account(feed_address())?;
    if feed.owner != feed_owner_address() || feed.executable || feed.raw.len() != SCOPE_ACCOUNT_LEN
    {
        return Err("Scope feed owner/executable/length mismatch".into());
    }
    let discriminator: String = feed.raw[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let mappings = bs58::encode(&feed.raw[8..40]).into_string();
    if feed_expected["address"].as_str() != Some(feed_address())
        || feed_expected["owner"].as_str() != Some(feed_owner_address())
        || feed_expected["executable"].as_bool() != Some(false)
        || feed_expected["dataLen"].as_u64() != Some(SCOPE_ACCOUNT_LEN as u64)
        || feed_expected["discriminatorHex"].as_str() != Some(discriminator.as_str())
        || feed_expected["oracleMappings"].as_str() != Some(mappings.as_str())
        || feed_expected["oracleMappingsOffset"].as_str() != Some("8..40")
        || feed_expected["datedPriceBaseOffset"].as_u64() != Some(DATED_PRICE_BASE_OFFSET as u64)
        || feed_expected["datedPriceStride"].as_u64() != Some(DATED_PRICE_STRIDE as u64)
        || feed_expected["arrayLength"].as_u64() != Some(SCOPE_ARRAY_LENGTH as u64)
    {
        return Err("Scope feed header/identity mismatch".into());
    }
    if discriminator != SCOPE_DISCRIMINATOR_HEX || mappings != oracle_mappings_address() {
        return Err(format!(
            "Scope feed header mismatch: discriminator={discriminator} mappings={mappings}"
        ));
    }

    let rows = expected_price_rows(expected)?;
    if rows.len() != PLAN_PRICES.len() {
        return Err(format!(
            "expected must contain four Scope price rows, got {}",
            rows.len()
        ));
    }
    let mut seen_positions = BTreeSet::new();
    let mut seen_roles = BTreeSet::new();
    let mut derived_floor_scaled: BTreeMap<u64, u128> = BTreeMap::new();
    for row in rows {
        let role = get_str(&row["role"], "price.role")?.to_string();
        let position = get_u64(&row["position"], "price.position")?;
        let offset = get_u64(&row["offset"], "price.offset")? as usize;
        if position >= SCOPE_ARRAY_LENGTH as u64
            || !seen_positions.insert(position)
            || !seen_roles.insert(role.clone())
        {
            return Err(format!(
                "duplicate or out-of-range price position {position}"
            ));
        }
        let expected_offset = DATED_PRICE_BASE_OFFSET + DATED_PRICE_STRIDE * position as usize;
        if offset != expected_offset {
            return Err(format!(
                "price position {position} must use offset {expected_offset}, got {offset}"
            ));
        }
        let value = read_u64(&feed.raw, offset, "datedPrice.value")?;
        let exp = read_u64(&feed.raw, offset + 8, "datedPrice.exp")?;
        let last_updated_slot = read_u64(&feed.raw, offset + 16, "datedPrice.last_updated_slot")?;
        let unix_timestamp = read_u64(&feed.raw, offset + 24, "datedPrice.unix_timestamp")?;
        let trailing_index = read_u16(&feed.raw, offset + 54, "datedPrice.index")?;
        if trailing_index != 0 {
            return Err(format!(
                "position {position} trailing index field must be 0, got {trailing_index}"
            ));
        }
        if row["readBy"].as_str() != Some("array_position")
            || row["trailingIndexField"].as_u64() != Some(trailing_index as u64)
        {
            return Err(format!(
                "position {position} must be read by array position and record trailing index 0"
            ));
        }
        if row["value"].as_str() != Some(value.to_string().as_str())
            || row["exp"].as_u64() != Some(exp)
            || row["lastUpdatedSlot"].as_u64() != Some(last_updated_slot)
            || row["unixTimestamp"].as_u64() != Some(unix_timestamp)
        {
            return Err(format!(
                "position {position} expected fields do not match raw bytes"
            ));
        }
        let age = raw_clock_timestamp
            .checked_sub(unix_timestamp as i64)
            .ok_or("price timestamp after Clock")?;
        if age < 0 || row["ageSecondsAtB"].as_i64() != Some(age) {
            return Err(format!(
                "position {position} age {age} at B does not match expected"
            ));
        }
        let floor = checked_scaled_price(value, exp)?;
        if row["floorScaled60"].as_str() != Some(floor.to_string().as_str()) {
            return Err(format!(
                "position {position} floor differs from expected-corrected; raw bytes give {floor}"
            ));
        }
        derived_floor_scaled.insert(position, floor);

        let plan_row = PLAN_PRICES
            .iter()
            .find(|plan| plan.0 as u64 == position)
            .ok_or_else(|| format!("unexpected plan price position {position}"))?;
        if plan_row.1 != value
            || plan_row.2 != exp
            || plan_row.3 != last_updated_slot
            || plan_row.4 != unix_timestamp
            || plan_row.5 != floor.to_string()
        {
            return Err(format!(
                "position {position} raw decode/arithmetic disagrees with architecture §9.1 constants"
            ));
        }
    }
    for (position, _, _, _, _, _) in PLAN_PRICES {
        if !seen_positions.contains(&(position as u64)) {
            return Err(format!("missing plan price position {position}"));
        }
    }
    for (role, position) in [
        ("usdc_spot", 13u64),
        ("usdc_twap", 456),
        ("cbbtc_spot", 175),
        ("cbbtc_twap", 462),
    ] {
        let row = rows
            .iter()
            .find(|row| row["role"].as_str() == Some(role))
            .ok_or_else(|| format!("missing price role {role}"))?;
        if row["position"].as_u64() != Some(position) {
            return Err(format!("price role {role} must use position {position}"));
        }
    }
    let _ = derived_floor_scaled;

    let reserves = get_arr(
        expected
            .get("reserves")
            .ok_or("expected missing reserves")?,
        "reserves",
    )?;
    if reserves.len() != 2 {
        return Err("expected must contain two reserves".into());
    }
    let reserve_plan = [
        (
            "usdc",
            deposit_reserve_address(),
            180u64,
            240u64,
            300u64,
            [13u16, 65535, 65535, 65535],
            [456u16, 65535, 65535, 65535],
        ),
        (
            "cbbtc",
            borrow_reserve_address(),
            120u64,
            120u64,
            1000u64,
            [175u16, 65535, 65535, 65535],
            [462u16, 65535, 65535, 65535],
        ),
    ];
    for (expected_role, expected_address, spot_age, twap_age, divergence, spot_chain, twap_chain) in
        reserve_plan
    {
        let account = gma.account(expected_address)?;
        let raw = &account.raw;
        if raw.len() != 8624 {
            return Err(format!("reserve {expected_role} must be 8624 bytes"));
        }
        let stale = raw[24] != 0;
        let emergency = raw[4864];
        let max_divergence = read_u64(raw, 5088, "reserve.max_twap_divergence_bps")?;
        let max_age_spot = read_u64(raw, 5096, "reserve.max_age_price_seconds")?;
        let max_age_twap = read_u64(raw, 5104, "reserve.max_age_twap_seconds")?;
        let decoded_spot_chain = read_u16x4(raw, 5144, "reserve.scope_price_chain")?;
        let decoded_twap_chain = read_u16x4(raw, 5152, "reserve.scope_twap_chain")?;
        let block_price_usage = raw[5256];
        if stale
            || emergency != 0
            || max_age_spot != spot_age
            || max_age_twap != twap_age
            || max_divergence != divergence
            || decoded_spot_chain != spot_chain
            || decoded_twap_chain != twap_chain
            || block_price_usage != 0
        {
            return Err(format!(
                "reserve {expected_role} raw fields mismatch: stale={stale} emergency={emergency} maxAgeSpot={max_age_spot} maxAgeTwap={max_age_twap} divergence={max_divergence} blockPriceUsage={block_price_usage}"
            ));
        }
        let row = reserves
            .iter()
            .find(|row| row["role"].as_str() == Some(expected_role))
            .ok_or_else(|| format!("expected missing reserve role {expected_role}"))?;
        if row["address"].as_str() != Some(expected_address)
            || row["dataLen"].as_u64() != Some(raw.len() as u64)
            || row["stale"].as_bool() != Some(stale)
            || row["emergencyModeByte"].as_u64() != Some(emergency as u64)
            || row["maxAgeSpotSeconds"].as_u64() != Some(max_age_spot)
            || row["maxAgeTwapSeconds"].as_u64() != Some(max_age_twap)
            || row["maxTwapDivergenceBps"].as_u64() != Some(max_divergence)
            || row["scopePriceChain"].as_array().map(|values| {
                values
                    .iter()
                    .map(Value::as_u64)
                    .collect::<Option<Vec<_>>>()
                    .map(|v| {
                        v == decoded_spot_chain
                            .iter()
                            .map(|x| *x as u64)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or(false)
            }) != Some(true)
            || row["scopeTwapChain"].as_array().map(|values| {
                values
                    .iter()
                    .map(Value::as_u64)
                    .collect::<Option<Vec<_>>>()
                    .map(|v| {
                        v == decoded_twap_chain
                            .iter()
                            .map(|x| *x as u64)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or(false)
            }) != Some(true)
            || row["blockPriceUsage"].as_u64() != Some(block_price_usage as u64)
        {
            return Err(format!(
                "reserve {expected_role} expected fields do not match raw bytes"
            ));
        }
    }

    let obligation_expected = expected
        .get("obligation")
        .ok_or("expected missing obligation")?;
    let obligation = gma.account(obligation_address())?;
    let raw = &obligation.raw;
    if raw.len() != 3344 {
        return Err("obligation must be 3344 bytes".into());
    }
    let stale_byte = raw[24];
    let timestamp = read_u32(raw, 28, "obligation.last_update_timestamp")?;
    let first_borrow_reserve = bs58::encode(&raw[1208..1240]).into_string();
    let debt = read_u128(raw, 1296, "obligation.first_borrow.amount_sf")?;
    let debt_low = read_u64(raw, 1296, "obligation.first_borrow.low_u64")?;
    let debt_high = read_u64(raw, 1304, "obligation.first_borrow.high_u64")?;
    if stale_byte != 1
        || timestamp != OBLIGATION_TIMESTAMP_U32
        || first_borrow_reserve != borrow_reserve_address()
        || debt != OBLIGATION_FIRST_DEBT_U128
        || debt_low != OBLIGATION_FIRST_DEBT_LOW_U64
        || debt_high == 0
    {
        return Err(format!(
            "obligation raw fields mismatch: stale={stale_byte} timestamp={timestamp} firstBorrowReserve={first_borrow_reserve} debt={debt} low={debt_low} high={debt_high}"
        ));
    }
    if obligation_expected["address"].as_str() != Some(obligation_address())
        || obligation_expected["dataLen"].as_u64() != Some(raw.len() as u64)
        || obligation_expected["staleByte"].as_u64() != Some(stale_byte as u64)
        || obligation_expected["lastUpdateTimestampU32"].as_u64() != Some(timestamp as u64)
        || obligation_expected["firstBorrow"]["reserve"].as_str()
            != Some(first_borrow_reserve.as_str())
        || obligation_expected["firstBorrow"]["amountU128"].as_str()
            != Some(debt.to_string().as_str())
    {
        return Err("obligation expected fields do not match raw bytes".into());
    }
    Ok(())
}

fn checked_scaled_price(value: u64, exp: u64) -> Result<u128, String> {
    if exp > 36 {
        return Err(format!("price exp {exp} exceeds supported exact range"));
    }
    let numerator = (value as u128)
        .checked_mul(1u128 << 60)
        .ok_or("price scaled numerator overflow")?;
    let denominator = 10u128
        .checked_pow(exp as u32)
        .ok_or("price denominator overflow")?;
    if denominator == 0 {
        return Err("zero price denominator".into());
    }
    Ok(numerator / denominator)
}

fn validate_scope_types_document(dir: &Path, expected: &Value) -> Result<(), String> {
    let doc = read_json(&dir.join(SCOPE_TYPES_FILE));
    let source = doc
        .get("scopeTypesSource")
        .ok_or("scope-types missing scopeTypesSource")?;
    if doc["scopeProgramMainnetExpected"].as_str() != Some(feed_owner_address())
        || source["commit"].as_str() != Some(SCOPE_TYPES_COMMIT)
        || source["package"].as_str() != Some("scope-types 1.0.0")
        || source["programIdMainnet"].as_str() != Some(feed_owner_address())
        || source["expectedAccountLen"].as_u64() != Some(SCOPE_ACCOUNT_LEN as u64)
    {
        return Err("scope-types source identity mismatch".into());
    }
    let feed = doc
        .get("feedAccount")
        .ok_or("scope-types missing feedAccount")?;
    if feed["address"].as_str() != Some(feed_address())
        || feed["owner"].as_str() != Some(feed_owner_address())
        || feed["executable"].as_bool() != Some(false)
        || feed["dataLen"].as_u64() != Some(SCOPE_ACCOUNT_LEN as u64)
        || feed["discriminatorHex"].as_str() != Some(SCOPE_DISCRIMINATOR_HEX)
        || feed["discriminatorMatches"].as_bool() != Some(true)
        || feed["oracleMappings"].as_str() != Some(oracle_mappings_address())
    {
        return Err("scope-types feed identity mismatch".into());
    }
    if doc["clock"]["address"].as_str() != Some(clock_address())
        || doc["clock"]["owner"].as_str() != Some(clock_owner_address())
        || doc["clock"]["dataLen"].as_u64() != Some(40)
        || doc["clock"]["slot"].as_u64() != Some(B_SLOT)
        || doc["clock"]["unix_timestamp"].as_i64() != Some(CLOCK_TIMESTAMP)
    {
        return Err("scope-types Clock mismatch".into());
    }
    let rows = expected_price_rows(expected)?;
    for row in rows {
        let position = get_u64(&row["position"], "price.position")?;
        let decoded = feed["decoded"]
            .get(position.to_string())
            .ok_or_else(|| format!("scope-types missing decoded price {position}"))?;
        if decoded["index"].as_u64() != Some(position)
            || decoded["value"].as_u64().map(|v| v.to_string()).as_deref() != row["value"].as_str()
            || decoded["exp"].as_u64() != row["exp"].as_u64()
            || decoded["last_updated_slot"].as_u64() != row["lastUpdatedSlot"].as_u64()
            || decoded["unix_timestamp"].as_u64() != row["unixTimestamp"].as_u64()
            || decoded["array_index_field"].as_u64() != Some(0)
        {
            return Err(format!(
                "scope-types decoded price {position} disagrees with expected-corrected"
            ));
        }
    }
    Ok(())
}

fn validate_manifest(manifest: &Value, dir: &Path) -> Result<(), String> {
    if manifest.get("schemaVersion").and_then(Value::as_u64) != Some(1) {
        return Err("manifest schemaVersion must be 1".into());
    }
    if manifest.get("fixtureSet").and_then(Value::as_str) != Some("rpc/position-scope-mainnet")
        || manifest.get("plan").and_then(Value::as_str)
            != Some("20261225T1140Z-position-management")
    {
        return Err("manifest fixtureSet/plan mismatch".into());
    }
    let requirements = get_arr(&manifest["requirements"], "requirements")?;
    for required in ["R1", "R6", "R9", "R14", "R16"] {
        if !requirements
            .iter()
            .any(|value| value.as_str() == Some(required))
        {
            return Err(format!("manifest missing requirement {required}"));
        }
    }
    let source = manifest.get("source").ok_or("manifest missing source")?;
    if source["providedBy"]
        .as_str()
        .is_none_or(|value| !value.contains("memory/2026-12-26-scope-capture/"))
        || source["endpoint"].as_str() != Some("https://api.mainnet-beta.solana.com")
        || source["network"].as_str() != Some("mainnet-beta")
        || source["readOnly"].as_bool() != Some(true)
        || source["secretMaterial"].as_bool() != Some(false)
    {
        return Err("manifest source metadata mismatch".into());
    }

    let originals = get_obj(
        manifest
            .get("originals")
            .ok_or("manifest missing originals")?,
        "originals",
    )?;
    let required_originals = [
        CAPTURE_FILE,
        SCOPE_TYPES_FILE,
        README_FILE,
        "cli/borrow.stderr.txt",
        "cli/borrow.stdout.json",
        "cli/deposit-collateral.stderr.txt",
        "cli/deposit-collateral.stdout.json",
        "cli/repay.stderr.txt",
        "cli/repay.stdout.json",
        "cli/withdraw-collateral.stderr.txt",
        "cli/withdraw-collateral.stdout.json",
    ];
    if originals.len() != required_originals.len() {
        return Err(format!(
            "manifest originals must list exactly {} files, got {}",
            required_originals.len(),
            originals.len()
        ));
    }
    for relative in required_originals {
        let entry = originals
            .get(relative)
            .ok_or_else(|| format!("manifest missing original {relative}"))?;
        if entry["copiedUnchanged"].as_bool() != Some(true) {
            return Err(format!(
                "original {relative} must be marked copiedUnchanged"
            ));
        }
        let expected_hash = get_str(&entry["sha256"], &format!("originals[{relative}].sha256"))?;
        let path = dir.join(relative);
        let bytes = fs::read(&path).map_err(|error| format!("read {}: {error}", path.display()))?;
        let actual_hash = sha256_hex(&bytes);
        if actual_hash != expected_hash {
            return Err(format!(
                "original {relative} sha256 mismatch: manifest {expected_hash}, file {actual_hash}"
            ));
        }
        if relative == CAPTURE_FILE && actual_hash != CAPTURE_SHA256 {
            return Err("original capture sha256 does not match required T29 hash".into());
        }
        if relative == SCOPE_TYPES_FILE && actual_hash != SCOPE_TYPES_SHA256 {
            return Err("original scope-types sha256 does not match required T29 hash".into());
        }
    }
    if dir.join("capture-summary.json").exists() {
        return Err("capture-summary.json must not be copied into the fixture".into());
    }
    if manifest["notCopied"]
        .get("capture-summary.json")
        .and_then(Value::as_str)
        .is_none_or(|note| !note.contains("never an oracle"))
    {
        return Err("manifest must state capture-summary.json is not an oracle".into());
    }

    let scope_types = manifest
        .get("scopeTypes")
        .ok_or("manifest missing scopeTypes")?;
    if scope_types["package"].as_str() != Some("scope-types 1.0.0")
        || scope_types["commit"].as_str() != Some(SCOPE_TYPES_COMMIT)
        || scope_types["programIdMainnet"].as_str() != Some(feed_owner_address())
        || scope_types["feedOwner"].as_str() != Some(feed_owner_address())
        || scope_types["feedExecutable"].as_bool() != Some(false)
        || scope_types["expectedAccountLen"].as_u64() != Some(SCOPE_ACCOUNT_LEN as u64)
        || scope_types["discriminatorHex"].as_str() != Some(SCOPE_DISCRIMINATOR_HEX)
        || scope_types["datedPriceBaseOffset"].as_u64() != Some(DATED_PRICE_BASE_OFFSET as u64)
        || scope_types["datedPriceStride"].as_u64() != Some(DATED_PRICE_STRIDE as u64)
    {
        return Err("manifest scopeTypes metadata mismatch".into());
    }
    let vector = manifest
        .get("publicVector")
        .ok_or("manifest missing publicVector")?;
    for (field, address) in [
        ("wallet", wallet_address()),
        ("market", market_address()),
        ("obligation", obligation_address()),
        ("depositReserve", deposit_reserve_address()),
        ("borrowReserve", borrow_reserve_address()),
        ("scopeFeed", feed_address()),
    ] {
        if vector[field].as_str() != Some(address) {
            return Err(format!("manifest publicVector.{field} mismatch"));
        }
    }
    let gma = manifest
        .get("independentGmaVerification")
        .ok_or("manifest missing independentGmaVerification")?;
    if gma["method"].as_str() != Some("getMultipleAccounts")
        || gma["requestAccountCount"].as_u64() != Some(21)
        || gma["responseAccountCount"].as_u64() != Some(21)
        || gma["batchAccountCount"].as_u64() != Some(21)
        || gma["allNonNull"].as_bool() != Some(true)
        || gma["requestMatchesBatchRequestedOrder"].as_bool() != Some(true)
        || gma["responseMatchesBatchAccounts"].as_bool() != Some(true)
        || gma["minContextSlot"].as_u64() != Some(F_SLOT)
        || gma["contextSlot"].as_u64() != Some(B_SLOT)
        || gma["F"].as_u64() != Some(F_SLOT)
        || gma["B"].as_u64() != Some(B_SLOT)
        || gma["S"].as_u64() != Some(SCAN_SLOT)
        || gma["explorationHighestSlot"].as_u64() != Some(EXPLORATION_HIGHEST_SLOT)
    {
        return Err("manifest independent GMA verification mismatch".into());
    }
    let corrected = manifest
        .get("correctedVector")
        .ok_or("manifest missing correctedVector")?;
    if corrected["file"].as_str() != Some(EXPECTED_FILE)
        || corrected["sourceSummaryUsedAsOracle"].as_bool() != Some(false)
    {
        return Err("manifest correctedVector metadata mismatch".into());
    }

    let classification = manifest
        .get("classification")
        .ok_or("manifest missing classification")?;
    let t28 = classification
        .get("t28OriginalRecordings")
        .ok_or("manifest missing classification.t28OriginalRecordings")?;
    if t28["path"]
        .as_str()
        .is_none_or(|path| !path.contains("fixtures/rpc/position-mainnet/"))
        || t28["status"]
            .as_str()
            .is_none_or(|status| !status.contains("unchanged") || !status.contains("not spliced"))
    {
        return Err("manifest T28 classification missing unchanged/no-splice statement".into());
    }
    if !workspace_root()
        .join("fixtures/rpc/position-mainnet/manifest.json")
        .exists()
    {
        return Err("T28 position-mainnet manifest must remain present".into());
    }
    let independent = classification
        .get("independentGmaCapture")
        .ok_or("manifest missing classification.independentGmaCapture")?;
    if independent["path"].as_str() != Some(CAPTURE_FILE) {
        return Err("manifest independent GMA classification mismatch".into());
    }
    let old_cli = classification
        .get("oldCliRerun")
        .ok_or("manifest missing classification.oldCliRerun")?;
    if old_cli["path"].as_str() != Some("cli/") {
        return Err("manifest old CLI classification path mismatch".into());
    }
    for (command, error_code) in [
        ("deposit-collateral", "UnsupportedConfiguration"),
        ("withdraw-collateral", "UnsupportedConfiguration"),
        ("repay", "UnsupportedConfiguration"),
        ("borrow", "SnapshotIncomplete"),
    ] {
        let result = old_cli["results"]
            .get(command)
            .ok_or_else(|| format!("manifest old CLI results missing {command}"))?;
        if result["status"].as_str() != Some("refused")
            || result["error"].as_str() != Some(error_code)
            || result["exitCode"].as_u64() != Some(1)
            || result["submitted"].as_bool() != Some(false)
            || !result["signature"].is_null()
            || result["simulateTransactionCalls"].as_u64() != Some(0)
        {
            return Err(format!("manifest old CLI result mismatch for {command}"));
        }
    }
    let future = classification
        .get("futureNewCli")
        .ok_or("manifest missing classification.futureNewCli")?;
    if future["status"].as_str() != Some("not obtained in T29") {
        return Err("future new CLI must be classified as not obtained in T29".into());
    }
    Ok(())
}

fn validate_cli_reports(dir: &Path, manifest: &Value) -> Result<(), String> {
    let old_cli = &manifest["classification"]["oldCliRerun"]["results"];
    for (command, error_code) in [
        ("deposit-collateral", "UnsupportedConfiguration"),
        ("withdraw-collateral", "UnsupportedConfiguration"),
        ("repay", "UnsupportedConfiguration"),
        ("borrow", "SnapshotIncomplete"),
    ] {
        let stderr_path = dir.join(format!("cli/{command}.stderr.txt"));
        let stdout_path = dir.join(format!("cli/{command}.stdout.json"));
        if !fs::read(&stderr_path)
            .map_err(|error| format!("read {}: {error}", stderr_path.display()))?
            .is_empty()
        {
            return Err(format!("{command} stderr must be empty"));
        }
        let report = read_json(&stdout_path);
        if report["schemaVersion"].as_str() != Some("tx-output/v2")
            || report["command"].as_str() != Some(command)
            || report["mode"].as_str() != Some("simulate")
            || report["status"].as_str() != Some("refused")
            || report["submitted"].as_bool() != Some(false)
            || !report["signature"].is_null()
            || !report["confirmationDigest"].is_null()
            || !report["expiresAt"].is_null()
            || !report["simulation"].is_null()
            || report["error"].as_str() != Some(error_code)
            || report["expectedSigner"].as_str() != Some(wallet_address())
            || report["wallet"].as_str() != Some(wallet_address())
            || report["market"].as_str() != Some(market_address())
            || report["obligation"].as_str() != Some(obligation_address())
            || report["reserve"].as_str() != Some(deposit_reserve_address())
            || report["amount"]["value"].as_str() != Some("1000")
            || get_arr(&report["accounts"], "report.accounts")?.len() != 0
        {
            return Err(format!("{command} historical CLI report mismatch"));
        }
        let manifest_result = &old_cli[command];
        if manifest_result["error"].as_str() != Some(error_code)
            || manifest_result["status"].as_str() != Some("refused")
        {
            return Err(format!("{command} manifest CLI result mismatch"));
        }
    }
    Ok(())
}

fn scan_text_for_secrets(text: &str, path: &str) -> Result<(), String> {
    const FORBIDDEN_TOKENS: [&str; 12] = [
        "-----BEGIN",
        "PRIVATE KEY",
        "\"privateKey\"",
        "\"secretKey\"",
        "\"keypair\"",
        "\"mnemonic\"",
        "\"seedPhrase\"",
        "\"Authorization\"",
        "\"authorization\"",
        "\"x-api-key\"",
        "\"signerSocket\"",
        "\"signer-socket\"",
    ];
    for token in FORBIDDEN_TOKENS {
        if text.contains(token) {
            return Err(format!(
                "{path} contains forbidden sensitive token {token:?}"
            ));
        }
    }
    if text.contains("/Users/") {
        return Err(format!("{path} contains an absolute personal home path"));
    }
    for (index, _) in text.match_indices("://") {
        let rest = &text[index + 3..];
        let authority = rest
            .split(|character: char| character.is_whitespace() || character == '/')
            .next()
            .unwrap_or(rest);
        if authority.contains('@') {
            return Err(format!("{path} contains URL credentials"));
        }
    }
    Ok(())
}

fn scan_json_secret_keys(value: &Value, path: &str) -> Result<(), String> {
    const FORBIDDEN_KEY_PARTS: [&str; 12] = [
        "privatekey",
        "secretkey",
        "keypair",
        "mnemonic",
        "seedphrase",
        "password",
        "credential",
        "authorization",
        "apikey",
        "authtoken",
        "accesstoken",
        "refreshtoken",
    ];
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let lowered = key.to_ascii_lowercase();
                for part in FORBIDDEN_KEY_PARTS {
                    if lowered.contains(part) {
                        return Err(format!("{path}.{key} is a forbidden sensitive key"));
                    }
                }
                scan_json_secret_keys(child, &format!("{path}.{key}"))?;
            }
        }
        Value::Array(values) => {
            for (index, child) in values.iter().enumerate() {
                scan_json_secret_keys(child, &format!("{path}[{index}]"))?;
            }
        }
        Value::String(text) => {
            if text.contains("-----BEGIN") || text.contains("PRIVATE KEY") {
                return Err(format!("{path} contains private key marker"));
            }
            if let Some((prefix, rest)) = text.split_once("://") {
                if matches!(prefix, "http" | "https") {
                    let authority = rest.split('/').next().unwrap_or(rest);
                    if authority.contains('@') {
                        return Err(format!("{path} contains URL credentials"));
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn validate_no_sensitive_material(dir: &Path) -> Result<(), String> {
    let mut files = vec![
        dir.join(CAPTURE_FILE),
        dir.join(SCOPE_TYPES_FILE),
        dir.join(README_FILE),
        dir.join(EXPECTED_FILE),
        dir.join(MANIFEST_FILE),
    ];
    for command in [
        "deposit-collateral",
        "withdraw-collateral",
        "repay",
        "borrow",
    ] {
        files.push(dir.join(format!("cli/{command}.stdout.json")));
        files.push(dir.join(format!("cli/{command}.stderr.txt")));
    }
    for file in files {
        let text = read_text(&file);
        scan_text_for_secrets(&text, &file.display().to_string())?;
    }
    let capture = read_json(&dir.join(CAPTURE_FILE));
    let exchanges = get_arr(&capture["exchanges"], "exchanges")?;
    let forbidden_methods = [
        "sendTransaction",
        "getSignatureStatuses",
        "signTransaction",
        "simulateTransaction",
        "requestAirdrop",
    ];
    for (index, exchange) in exchanges.iter().enumerate() {
        let method = get_str(&exchange["method"], &format!("exchanges[{index}].method"))?;
        if forbidden_methods.contains(&method) {
            return Err(format!("capture contains forbidden RPC method {method}"));
        }
    }
    for name in [CAPTURE_FILE, SCOPE_TYPES_FILE, EXPECTED_FILE, MANIFEST_FILE] {
        let json = read_json(&dir.join(name));
        scan_json_secret_keys(&json, name)?;
    }
    Ok(())
}

fn validate_fixture_at(dir: &Path) -> Result<(), String> {
    let manifest = read_json(&dir.join(MANIFEST_FILE));
    validate_manifest(&manifest, dir)?;
    let capture = read_json(&dir.join(CAPTURE_FILE));
    let expected = read_json(&dir.join(EXPECTED_FILE));
    let gma = validate_gma_capture(&capture)?;
    validate_expected(&expected, &gma)?;
    validate_scope_types_document(dir, &expected)?;
    validate_cli_reports(dir, &manifest)?;
    validate_no_sensitive_material(dir)?;
    Ok(())
}

fn validate_capture_with_expected(capture: &Value, expected: &Value) -> Result<(), String> {
    let gma = validate_gma_capture(capture)?;
    validate_expected(expected, &gma)
}

fn mutate_account_bytes(
    capture: &mut Value,
    pubkey: &str,
    offset: usize,
    replacement: u8,
) -> Result<(), String> {
    let exchanges = capture
        .get_mut("exchanges")
        .and_then(Value::as_array_mut)
        .ok_or("capture missing exchanges")?;
    let last = exchanges.last_mut().ok_or("capture has no exchanges")?;
    let requested = get_arr(&last["params"][0], "requested")?;
    let index = requested
        .iter()
        .position(|value| value.as_str() == Some(pubkey))
        .ok_or_else(|| format!("requested account {pubkey} not found"))?;
    let value = last["response"]["result"]["value"]
        .as_array_mut()
        .ok_or("response value is not an array")?;
    let encoded = get_str(&value[index]["data"][0], "response data[0]")?.to_string();
    let mut raw = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|error| format!("decode base64: {error}"))?;
    *raw.get_mut(offset)
        .ok_or_else(|| format!("offset {offset} outside account bytes"))? = replacement;
    let new_encoded = base64::engine::general_purpose::STANDARD.encode(&raw);
    value[index]["data"][0] = json!(new_encoded);
    let batch_account = &mut capture["batch"]["accounts"][index];
    batch_account["dataLen"] = json!(raw.len());
    batch_account["dataB64"] = json!(new_encoded);
    batch_account["sha256"] = json!(sha256_hex(&raw));
    Ok(())
}

#[test]
fn sha256_helper_matches_known_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn t29_public_originals_and_corrected_vectors_validate() {
    let dir = fixture_dir();
    validate_fixture_at(&dir).unwrap_or_else(|error| panic!("fixture validation failed: {error}"));

    let capture_bytes = fs::read(dir.join(CAPTURE_FILE)).expect("read capture");
    assert_eq!(sha256_hex(&capture_bytes), CAPTURE_SHA256);
    let scope_types_bytes = fs::read(dir.join(SCOPE_TYPES_FILE)).expect("read scope types");
    assert_eq!(sha256_hex(&scope_types_bytes), SCOPE_TYPES_SHA256);
    assert_eq!(
        sha256_hex(&fs::read(dir.join(README_FILE)).expect("read README")),
        "f8932d00aebb5ab8a24380e10f81893d63b79ad915c8758866b82ea1a0deb36a"
    );

    let capture = fixture_json(CAPTURE_FILE);
    let expected = fixture_json(EXPECTED_FILE);
    let gma = validate_gma_capture(&capture).expect("capture GMA");
    assert_eq!(gma.context_slot, B_SLOT);
    assert_eq!(gma.min_context_slot, F_SLOT);
    assert_eq!(gma.accounts.len(), 21);
    assert_eq!(
        gma.account(feed_address()).expect("feed").raw.len(),
        SCOPE_ACCOUNT_LEN
    );
    validate_expected(&expected, &gma).expect("corrected expected");
    validate_scope_types_document(&dir, &expected).expect("scope-types doc");
}

#[test]
fn t29_gma_request_and_all_21_raw_accounts_match_batch_accounts() {
    let capture = fixture_json(CAPTURE_FILE);
    let gma = validate_gma_capture(&capture).expect("GMA request/response/batch must match");
    assert_eq!(gma.accounts.len(), 21);
    let pubkeys = [
        market_address(),
        obligation_address(),
        borrow_reserve_address(),
        deposit_reserve_address(),
        token_usdc_ata_address(),
        address([
            0x21, 0x0b, 0x9f, 0x67, 0xe3, 0xd0, 0x97, 0x75, 0x31, 0x59, 0x7c, 0x4c, 0x38, 0x0e,
            0xa8, 0x38, 0x46, 0xd0, 0x2a, 0x43, 0xac, 0x17, 0x32, 0xdb, 0x49, 0x92, 0x91, 0x26,
            0xc2, 0x9c, 0x30, 0xef,
        ]),
        feed_address(),
        address([
            0x5e, 0xa4, 0x9d, 0xe2, 0x1d, 0x3c, 0x06, 0xb2, 0x5b, 0xb9, 0x5a, 0x39, 0xa7, 0x5c,
            0x59, 0xd1, 0xc8, 0x27, 0x99, 0x3a, 0x9a, 0xb0, 0xf7, 0x59, 0x24, 0xde, 0x1b, 0x03,
            0x19, 0xbe, 0x5c, 0x67,
        ]),
        address([
            0x79, 0xde, 0x20, 0x7d, 0x21, 0xef, 0xcc, 0xe3, 0x27, 0x8a, 0x94, 0x7b, 0x79, 0xdd,
            0x89, 0xac, 0xbf, 0x2e, 0x0c, 0x10, 0xad, 0x0b, 0x1c, 0xb8, 0xd7, 0x24, 0xc8, 0x19,
            0xac, 0x94, 0xc1, 0x60,
        ]),
        address([
            0x95, 0x47, 0x1d, 0x6b, 0xd2, 0x6d, 0x8f, 0x56, 0xd2, 0x3c, 0x8a, 0xed, 0xe4, 0xf1,
            0xb9, 0x4e, 0x8e, 0x58, 0x88, 0xbf, 0xe9, 0x7b, 0x61, 0x9f, 0xfd, 0x7a, 0x2f, 0xa7,
            0xf7, 0xd1, 0x86, 0x9f,
        ]),
        address([
            0x96, 0x7f, 0xb3, 0xb7, 0x58, 0x5e, 0xb4, 0x43, 0x37, 0x65, 0x6b, 0xd0, 0x16, 0x03,
            0xbb, 0x55, 0x79, 0xd5, 0x47, 0x70, 0xb9, 0xd4, 0x0b, 0x1e, 0xae, 0x4c, 0x0c, 0xc3,
            0xa8, 0x0c, 0x6d, 0xdc,
        ]),
        address([
            0x9d, 0x58, 0xba, 0x71, 0xa2, 0x75, 0xc7, 0xe9, 0x4e, 0x2b, 0xff, 0x59, 0x7f, 0xa8,
            0x5b, 0x01, 0xa8, 0x99, 0x15, 0x1f, 0x14, 0x30, 0xea, 0xaf, 0x17, 0x29, 0x18, 0x17,
            0x3e, 0xed, 0x5c, 0xbe,
        ]),
        address([
            0x9d, 0xa6, 0x00, 0x6e, 0x10, 0x4e, 0x61, 0xde, 0x06, 0xd8, 0x27, 0xbb, 0x95, 0x8a,
            0x5c, 0x9f, 0xa7, 0xfe, 0x5b, 0x10, 0xf8, 0xab, 0x2a, 0x19, 0xfa, 0xb4, 0x22, 0xb8,
            0x52, 0x66, 0x4b, 0x61,
        ]),
        address([
            0x9e, 0xc8, 0xed, 0xd2, 0x2d, 0x6c, 0x04, 0x1c, 0x83, 0x48, 0xdb, 0xde, 0xfb, 0xa4,
            0x52, 0xad, 0xa3, 0xbb, 0x0e, 0xb2, 0xa5, 0x81, 0xd2, 0xdd, 0x4e, 0xa4, 0x8b, 0xc8,
            0x52, 0x2f, 0xae, 0x79,
        ]),
        token_cbbtc_ata_address(),
        address([
            0xc6, 0xfa, 0x7a, 0xf3, 0xbe, 0xdb, 0xad, 0x3a, 0x3d, 0x65, 0xf3, 0x6a, 0xab, 0xc9,
            0x74, 0x31, 0xb1, 0xbb, 0xe4, 0xc2, 0xd2, 0xf6, 0xe0, 0xe4, 0x7c, 0xa6, 0x02, 0x03,
            0x45, 0x2f, 0x5d, 0x61,
        ]),
        address([
            0xff, 0x21, 0xb6, 0x87, 0x1e, 0x31, 0x4c, 0x96, 0xe0, 0x84, 0x8b, 0xa1, 0x51, 0x17,
            0xec, 0x8c, 0xef, 0x84, 0x33, 0xb5, 0xa5, 0x94, 0xff, 0x2b, 0x88, 0x79, 0x8b, 0x7e,
            0x6d, 0x37, 0xb8, 0x4e,
        ]),
        token_program_address(),
        address([
            0x09, 0x1e, 0x73, 0xd1, 0x7a, 0x55, 0x26, 0xd4, 0x48, 0xe5, 0x89, 0xae, 0xa5, 0xaf,
            0xe7, 0xc2, 0x2c, 0xd6, 0x1c, 0x5b, 0x66, 0xa8, 0x6a, 0x42, 0x7a, 0xb2, 0x62, 0x30,
            0x95, 0x14, 0xe5, 0x5c,
        ]),
        address([
            0x0a, 0x62, 0x66, 0x95, 0x15, 0x09, 0xa3, 0x39, 0x26, 0x95, 0xc9, 0x12, 0x4c, 0x79,
            0x70, 0xe6, 0x16, 0x28, 0xad, 0x3b, 0xfc, 0x0f, 0xeb, 0xb7, 0x9b, 0xa7, 0xa2, 0x9b,
            0x62, 0xfd, 0x72, 0x2f,
        ]),
        clock_address(),
    ];
    let exchanges = capture["exchanges"].as_array().expect("exchanges");
    let requested = exchanges.last().expect("last exchange")["params"][0]
        .as_array()
        .expect("requested accounts");
    let requested: Vec<&str> = requested
        .iter()
        .map(|value| value.as_str().expect("address"))
        .collect();
    assert_eq!(requested, pubkeys);
    for pubkey in pubkeys {
        let account = gma.account(pubkey).expect("account present");
        assert_eq!(account.sha256, sha256_hex(&account.raw));
    }
}

#[test]
fn t29_independent_arithmetic_matches_architecture_section_9_1() {
    let capture = fixture_json(CAPTURE_FILE);
    let expected = fixture_json(EXPECTED_FILE);
    let gma = validate_gma_capture(&capture).expect("capture GMA");
    validate_expected(&expected, &gma).expect("expected arithmetic");
    let feed = gma.account(feed_address()).expect("feed");
    for (position, value, exp, slot, timestamp, floor) in PLAN_PRICES {
        let offset = 40 + 56 * position as usize;
        assert_eq!(read_u64(&feed.raw, offset, "value").expect("value"), value);
        assert_eq!(read_u64(&feed.raw, offset + 8, "exp").expect("exp"), exp);
        assert_eq!(
            read_u64(&feed.raw, offset + 16, "slot").expect("slot"),
            slot
        );
        assert_eq!(
            read_u64(&feed.raw, offset + 24, "timestamp").expect("timestamp"),
            timestamp
        );
        assert_eq!(read_u16(&feed.raw, offset + 54, "index").expect("index"), 0);
        assert_eq!(
            checked_scaled_price(value, exp).expect("floor").to_string(),
            floor
        );
    }
}

#[test]
fn t29_mutation_reordered_gma_accounts_is_rejected() {
    let mut capture = fixture_json(CAPTURE_FILE);
    let expected = fixture_json(EXPECTED_FILE);
    let values = capture["exchanges"]
        .as_array_mut()
        .expect("exchanges")
        .last_mut()
        .expect("last exchange")["response"]["result"]["value"]
        .as_array_mut()
        .expect("response values");
    values.swap(0, 1);
    assert!(
        validate_capture_with_expected(&capture, &expected).is_err(),
        "reordering response accounts must be detected"
    );

    let mut capture = fixture_json(CAPTURE_FILE);
    let accounts = capture["batch"]["accounts"]
        .as_array_mut()
        .expect("batch accounts");
    accounts.swap(0, 1);
    assert!(
        validate_capture_with_expected(&capture, &expected).is_err(),
        "reordering batch.accounts must be detected"
    );
}

#[test]
fn t29_mutation_missing_gma_account_is_rejected() {
    let mut capture = fixture_json(CAPTURE_FILE);
    let expected = fixture_json(EXPECTED_FILE);
    capture["exchanges"]
        .as_array_mut()
        .expect("exchanges")
        .last_mut()
        .expect("last exchange")["response"]["result"]["value"]
        .as_array_mut()
        .expect("response values")
        .pop();
    assert!(
        validate_capture_with_expected(&capture, &expected).is_err(),
        "missing response account must be detected"
    );

    let mut capture = fixture_json(CAPTURE_FILE);
    capture["batch"]["accounts"]
        .as_array_mut()
        .expect("batch accounts")
        .pop();
    assert!(
        validate_capture_with_expected(&capture, &expected).is_err(),
        "missing batch.accounts entry must be detected"
    );
}

#[test]
fn t29_mutation_single_byte_change_is_rejected() {
    let expected = fixture_json(EXPECTED_FILE);
    let mut capture = fixture_json(CAPTURE_FILE);
    let feed = capture["batch"]["accounts"]
        .as_array()
        .expect("batch accounts")
        .iter()
        .find(|account| account["pubkey"].as_str() == Some(feed_address()))
        .expect("feed account")["dataB64"]
        .as_str()
        .expect("feed base64");
    let raw = base64::engine::general_purpose::STANDARD
        .decode(feed)
        .expect("decode feed");
    let offset = DATED_PRICE_BASE_OFFSET + DATED_PRICE_STRIDE * 13;
    let replacement = raw[offset] ^ 0x01;
    mutate_account_bytes(&mut capture, feed_address(), offset, replacement)
        .expect("mutate feed byte");
    assert!(
        validate_capture_with_expected(&capture, &expected).is_err(),
        "one changed Scope price byte must be detected even when digest is recomputed"
    );

    let mut capture = fixture_json(CAPTURE_FILE);
    mutate_account_bytes(&mut capture, obligation_address(), 1296, 0).expect("mutate debt byte");
    assert!(
        validate_capture_with_expected(&capture, &expected).is_err(),
        "one changed obligation debt byte must be detected"
    );
}

#[test]
fn t29_mutation_wrong_account_digest_is_rejected() {
    let mut capture = fixture_json(CAPTURE_FILE);
    let expected = fixture_json(EXPECTED_FILE);
    capture["batch"]["accounts"][0]["sha256"] = json!("0".repeat(64));
    assert!(
        validate_capture_with_expected(&capture, &expected).is_err(),
        "wrong batch account sha256 must be rejected"
    );

    let mut capture = fixture_json(CAPTURE_FILE);
    let encoded = capture["exchanges"]
        .as_array_mut()
        .expect("exchanges")
        .last_mut()
        .expect("last exchange")["response"]["result"]["value"][0]["data"][0]
        .as_str()
        .expect("account data")
        .to_string();
    let mut raw = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .expect("decode");
    raw[0] ^= 0x01;
    capture["exchanges"]
        .as_array_mut()
        .expect("exchanges")
        .last_mut()
        .expect("last exchange")["response"]["result"]["value"][0]["data"][0] =
        json!(base64::engine::general_purpose::STANDARD.encode(raw));
    assert!(
        validate_capture_with_expected(&capture, &expected).is_err(),
        "raw response byte change without matching batch account must be rejected"
    );
}

#[test]
fn t29_mutation_wrong_time_is_rejected() {
    let capture = fixture_json(CAPTURE_FILE);
    let mut expected = fixture_json(EXPECTED_FILE);
    expected["slots"]["clock"]["unixTimestamp"] = json!(BLOCK_TIME);
    assert!(
        validate_capture_with_expected(&capture, &expected).is_err(),
        "getBlockTime must not replace Clock unix_timestamp"
    );

    let mut expected = fixture_json(EXPECTED_FILE);
    expected["scopeFeed"]["prices"][0]["ageSecondsAtB"] = json!(50);
    assert!(
        validate_capture_with_expected(&capture, &expected).is_err(),
        "wrong price age at B must be rejected"
    );

    let mut capture = fixture_json(CAPTURE_FILE);
    let expected = fixture_json(EXPECTED_FILE);
    let clock_index = capture["exchanges"]
        .as_array()
        .expect("exchanges")
        .last()
        .expect("last exchange")["params"][0]
        .as_array()
        .expect("requested")
        .iter()
        .position(|value| value.as_str() == Some(clock_address()))
        .expect("clock in request");
    let raw_value = &capture["exchanges"]
        .as_array()
        .expect("exchanges")
        .last()
        .expect("last exchange")["response"]["result"]["value"][clock_index]["data"][0];
    let mut raw = base64::engine::general_purpose::STANDARD
        .decode(raw_value.as_str().expect("clock data"))
        .expect("decode clock");
    raw[32..40].copy_from_slice(&BLOCK_TIME.to_le_bytes());
    let new_encoded = base64::engine::general_purpose::STANDARD.encode(&raw);
    capture["exchanges"]
        .as_array_mut()
        .expect("exchanges")
        .last_mut()
        .expect("last exchange")["response"]["result"]["value"][clock_index]["data"][0] =
        json!(new_encoded);
    let batch_clock = &mut capture["batch"]["accounts"][clock_index];
    batch_clock["dataB64"] = json!(new_encoded);
    batch_clock["sha256"] = json!(sha256_hex(&raw));
    assert!(
        validate_capture_with_expected(&capture, &expected).is_err(),
        "mutated Clock timestamp to getBlockTime must be rejected"
    );
}

#[test]
fn t29_mutation_truncated_u128_debt_is_rejected() {
    let capture = fixture_json(CAPTURE_FILE);
    let mut expected = fixture_json(EXPECTED_FILE);
    expected["obligation"]["firstBorrow"]["amountU128"] =
        json!(OBLIGATION_FIRST_DEBT_LOW_U64.to_string());
    assert!(
        validate_capture_with_expected(&capture, &expected).is_err(),
        "truncating the u128 debt to its low u64 must be rejected"
    );

    let mut expected = fixture_json(EXPECTED_FILE);
    expected["obligation"]["lastUpdateTimestampU32"] = json!(15_341_646_710_939_288_153u64);
    assert!(
        validate_capture_with_expected(&capture, &expected).is_err(),
        "using the summary's wrong obligation timestamp must be rejected"
    );
}

#[test]
fn t29_mutation_wrong_summary_derived_values_are_rejected() {
    let capture = fixture_json(CAPTURE_FILE);
    let base_expected = fixture_json(EXPECTED_FILE);
    let mutations: Vec<(&str, Box<dyn Fn(&mut Value)>)> = vec![
        (
            "emergencyMode 256",
            Box::new(|expected| {
                expected["reserves"][0]["emergencyModeByte"] = json!(256);
            }),
        ),
        (
            "maxAgeSpot 2",
            Box::new(|expected| {
                expected["reserves"][0]["maxAgeSpotSeconds"] = json!(2);
            }),
        ),
        (
            "maxAgeSpot 0",
            Box::new(|expected| {
                expected["reserves"][1]["maxAgeSpotSeconds"] = json!(0);
            }),
        ),
        (
            "clock blockTime",
            Box::new(|expected| {
                expected["slots"]["clock"]["unixTimestamp"] = json!(BLOCK_TIME);
            }),
        ),
        (
            "obligation summary timestamp",
            Box::new(|expected| {
                expected["obligation"]["lastUpdateTimestampU32"] =
                    json!(15_341_646_710_939_288_153u64);
            }),
        ),
        (
            "obligation summary low-u64 debt",
            Box::new(|expected| {
                expected["obligation"]["firstBorrow"]["amountU128"] =
                    json!(OBLIGATION_FIRST_DEBT_LOW_U64.to_string());
            }),
        ),
    ];
    for (name, mutate) in mutations {
        let mut expected = base_expected.clone();
        mutate(&mut expected);
        assert!(
            validate_capture_with_expected(&capture, &expected).is_err(),
            "known wrong summary value ({name}) must not pass as expected"
        );
    }
}

#[test]
fn t29_mutation_dated_price_trailing_index_is_zero_and_position_read_wins() {
    let capture = fixture_json(CAPTURE_FILE);
    let base_expected = fixture_json(EXPECTED_FILE);
    for index in 0..4 {
        let mut expected = base_expected.clone();
        expected["scopeFeed"]["prices"][index]["trailingIndexField"] = json!(0);
        validate_capture_with_expected(&capture, &expected)
            .unwrap_or_else(|error| panic!("baseline trailing index row {index}: {error}"));
    }
    let mut expected = base_expected.clone();
    expected["scopeFeed"]["prices"][0]["trailingIndexField"] = json!(13);
    assert!(
        validate_capture_with_expected(&capture, &expected).is_err(),
        "non-zero trailing index field must be rejected"
    );
    let mut expected = base_expected.clone();
    expected["scopeFeed"]["prices"][0]["position"] = json!(0);
    assert!(
        validate_capture_with_expected(&capture, &expected).is_err(),
        "reading a price by trailing index instead of array position must fail"
    );
}

#[test]
fn t29_mutation_manifest_classification_is_required() {
    let dir = fixture_dir();
    let manifest = fixture_json(MANIFEST_FILE);
    validate_manifest(&manifest, &dir).expect("baseline manifest");

    for mutation in [
        "remove_t28",
        "remove_independent",
        "remove_old_cli",
        "remove_future",
        "fake_future_success",
        "splice_old_cli_success",
    ] {
        let mut mutated = manifest.clone();
        match mutation {
            "remove_t28" => {
                mutated["classification"]
                    .as_object_mut()
                    .expect("classification")
                    .remove("t28OriginalRecordings");
            }
            "remove_independent" => {
                mutated["classification"]
                    .as_object_mut()
                    .expect("classification")
                    .remove("independentGmaCapture");
            }
            "remove_old_cli" => {
                mutated["classification"]
                    .as_object_mut()
                    .expect("classification")
                    .remove("oldCliRerun");
            }
            "remove_future" => {
                mutated["classification"]
                    .as_object_mut()
                    .expect("classification")
                    .remove("futureNewCli");
            }
            "fake_future_success" => {
                mutated["classification"]["futureNewCli"]["status"] = json!("simulated success");
            }
            "splice_old_cli_success" => {
                mutated["classification"]["oldCliRerun"]["results"]["deposit-collateral"]["status"] =
                    json!("simulated");
            }
            _ => unreachable!(),
        }
        assert!(
            validate_manifest(&mutated, &dir).is_err(),
            "manifest mutation {mutation} must be rejected"
        );
    }
}

#[test]
fn t29_recordings_have_no_signer_private_key_credentials_send_or_status() {
    let dir = fixture_dir();
    validate_no_sensitive_material(&dir).expect("fixture must contain no sensitive material");
    assert!(!dir.join("capture-summary.json").exists());
    let capture = fixture_json(CAPTURE_FILE);
    for exchange in capture["exchanges"].as_array().expect("exchanges") {
        let method = exchange["method"].as_str().expect("method");
        assert!(!matches!(
            method,
            "sendTransaction" | "getSignatureStatuses" | "signTransaction" | "simulateTransaction"
        ));
    }
    assert!(scan_text_for_secrets("-----BEGIN PRIVATE KEY-----", "mutated").is_err());
    assert!(scan_text_for_secrets("https://user:pass@example.invalid/rpc", "mutated").is_err());
    assert!(scan_text_for_secrets("/Users/example/repo", "mutated").is_err());
    assert!(scan_json_secret_keys(&json!({"privateKey": "x"}), "mutated").is_err());
    assert!(
        scan_json_secret_keys(
            &json!({"endpoint": "https://user:pass@example.invalid"}),
            "mutated"
        )
        .is_err()
    );
}

#[test]
fn production_host_has_no_duplicate_scope_price_layout_decode() {
    fn collect_sources(dir: &Path, out: &mut Vec<PathBuf>) {
        let mut entries: Vec<PathBuf> = fs::read_dir(dir)
            .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
            .map(|entry| entry.expect("dir entry").path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                collect_sources(&path, out);
            } else if path.extension().and_then(|extension| extension.to_str()) == Some("rs") {
                out.push(path);
            }
        }
    }

    let source_root = workspace_root().join("crates/host/cli/src");
    let mut sources = Vec::new();
    collect_sources(&source_root, &mut sources);
    assert!(!sources.is_empty(), "host sources must be scanned");
    for file in sources {
        let source = fs::read_to_string(&file).expect("read host source");
        for forbidden in [
            "SCOPE_PRICES_HEADER_BYTES",
            "SCOPE_PRICE_ENTRY_BYTES",
            "SCOPE_PRICES_ACCOUNT_BYTES",
            "SCOPE_PRICES_DISCRIMINATOR",
            "SCOPE_ORACLE_OWNER",
            "verify_fact_against_batch",
        ] {
            assert!(
                !source.contains(forbidden),
                "{} must not duplicate Scope price layout decoding ({forbidden})",
                file.display()
            );
        }
    }
}
