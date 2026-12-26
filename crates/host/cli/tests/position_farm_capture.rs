//! T40 stale/Farm supplemental public capture validation.
//!
//! Reads only repository fixtures and performs independent byte/offset
//! decoding, checked integer arithmetic and Solana PDA derivation. It never
//! reads the director's home directory, opens a network connection, uses a
//! signer or private key, signs, sends or queries signature status.

use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use base64::Engine as _;
use serde_json::{Value, json};
use solana_pubkey::Pubkey;

const CAPTURE_SHA256: &str = "c2f811650e2d797e7162cc03df8954cec64552ff2fc87bf70353211306483ad6";
const SUMMARY_SHA256: &str = "bdd458805a045f0da5a5e5b18fa6624d067bbf0a7c65ae788dea39d578e867b2";
const KLEND_PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const FARMS_PROGRAM: &str = "FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr";
const FARMS_PROGRAM_OWNER: &str = "BPFLoaderUpgradeab1e11111111111111111111111";
const TOKEN_PROGRAM_BYTES: [u8; 32] = [
    6, 221, 246, 225, 215, 101, 161, 147, 217, 203, 225, 70, 206, 235, 121, 172, 28, 180, 133, 237,
    95, 91, 55, 145, 58, 140, 245, 133, 126, 255, 0, 169,
];
const SCOPE_FEED: &str = "3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH";
const SCOPE_OWNER: &str = "HFn8GnPADiny6XqUoWE8uRPPxb29ikn4yTuPa9MF2fWJ";
const CLOCK: &str = "SysvarC1ock11111111111111111111111111111111";
const CLOCK_OWNER: &str = "Sysvar1111111111111111111111111111111111111";
const WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const OBLIGATION: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const USDC_RESERVE: &str = "D6q6wuQSrifJKZYpR1M8R4YawnLDtDsMmWM1NbBmgJ59";
const DEBT_RESERVE: &str = "37Jk2zkz23vkAYBT66HM2gaqJuNg2nYLsCreQAVt5MWK";
const USDC_FARM_STATE: &str = "JAvnB9AKtgPsTEoKmn24Bq64UMoYcrtWtq42HHBdsPkh";
const DEBT_FARM_STATE: &str = "9CinLHLAcMkzs4Ji8pwS2qwyz1LU46A4Ry7BNLGLubxs";
const USDC_USER_STATE: &str = "4jbTo8HdSv6Wc2z6svcn7cj3eC2R8HA7uPoHQWaaXyEp";
const MARKET_AUTHORITY: &str = "9DrvZvyWh1HuAoZxvYWMvkf2XCzryCpGgHqrMjyDWpmo";
const FARMS_FARM_STATE_DISCRIMINATOR: [u8; 8] = [0xc6, 0x66, 0xd8, 0x4a, 0x3f, 0x42, 0xa3, 0xbe];
const FARMS_USER_STATE_DISCRIMINATOR: [u8; 8] = [0x48, 0xb1, 0x55, 0xf9, 0x4c, 0xa7, 0xba, 0x7e];
const FARMS_USER_STATE_LEN: usize = 920;
const FARMS_FARM_STATE_LEN: usize = 8_336;
const SCOPE_FEED_LEN: usize = 28_712;
const SCOPE_DISCRIMINATOR: [u8; 8] = [0x59, 0x80, 0x76, 0xdd, 0x06, 0x48, 0xb4, 0x92];

const USER_STATE_FARM_STATE_OFFSET: usize = 16;
const USER_STATE_OWNER_OFFSET: usize = 48;
const USER_STATE_DELEGATED_OFFSET: usize = 80;
const USER_STATE_ACTIVE_STAKE_OFFSET: usize = 408;
const USER_STATE_BUMP_OFFSET: usize = 472;
const USER_STATE_DELEGATEE_OFFSET: usize = 480;
const FARM_STATE_NUM_REWARD_TOKENS_OFFSET: usize = 7232;
const FARM_STATE_NUM_USERS_OFFSET: usize = 7240;
const FARM_STATE_TOTAL_STAKED_AMOUNT_OFFSET: usize = 7248;
const FARM_STATE_FARM_VAULTS_AUTHORITY_OFFSET: usize = 7288;
const FARM_STATE_FARM_VAULTS_AUTHORITY_BUMP_OFFSET: usize = 7320;
const FARM_STATE_DELEGATE_AUTHORITY_OFFSET: usize = 7328;
const FARM_STATE_TIME_UNIT_OFFSET: usize = 7360;
const FARM_STATE_FROZEN_OFFSET: usize = 7361;
const FARM_STATE_DELEGATED_OFFSET: usize = 7362;
const FARM_STATE_TOTAL_ACTIVE_STAKE_SCALED_OFFSET: usize = 7408;

const OBL_LAST_UPDATE_SLOT: usize = 16;
const OBL_STALE: usize = 24;
const OBL_PRICE_STATUS: usize = 25;
const OBL_LAST_UPDATE_TIMESTAMP: usize = 28;
const OBL_DEPOSIT0_AMOUNT: usize = 128;
const OBL_BORROW0_FACTOR: usize = 1240;
const OBL_BORROW0_AMOUNT_SF: usize = 1296;
const OBL_BORROW0_OUTSIDE: usize = 1344;
const OBL_DEPOSITED_VALUE_SF: usize = 1192;
const OBL_BORROWED_MV_SF: usize = 2224;
const OBL_ALLOWED_SF: usize = 2240;
const OBL_UNHEALTHY_SF: usize = 2256;
const OBL_HAS_DEBT: usize = 2287;
const OBL_REFERRER: usize = 2288;
const RES_LAST_UPDATE_SLOT: usize = 16;
const RES_STALE: usize = 24;
const RES_PRICE_STATUS: usize = 25;
const RES_LAST_UPDATE_TIMESTAMP: usize = 28;
const RES_FARM_COLLATERAL: usize = 64;
const RES_FARM_DEBT: usize = 96;
const RES_STATUS: usize = 4856;
const RES_EMERGENCY: usize = 4864;
const RES_MAX_DIVERGENCE_BPS: usize = 5088;
const RES_MAX_AGE_PRICE: usize = 5096;
const RES_MAX_AGE_TWAP: usize = 5104;
const RES_SCOPE_FEED: usize = 5112;
const RES_SCOPE_SPOT: usize = 5144;
const RES_SCOPE_TWAP: usize = 5152;
const RES_BLOCK_PRICE_USAGE: usize = 5256;

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

fn fixture_dir() -> PathBuf {
    workspace_root().join("fixtures/rpc/position-farm-mainnet")
}

fn read_bytes(path: &Path) -> Vec<u8> {
    fs::read(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&String::from_utf8(read_bytes(path)).expect("utf8 fixture"))
        .unwrap_or_else(|error| panic!("parse {}: {error}", path.display()))
}

trait TextAccess {
    fn text_access(&self) -> Option<&str>;
}

impl TextAccess for Value {
    fn text_access(&self) -> Option<&str> {
        self.as_str()
    }
}

impl TextAccess for str {
    fn text_access(&self) -> Option<&str> {
        Some(self)
    }
}

impl TextAccess for String {
    fn text_access(&self) -> Option<&str> {
        Some(self.as_str())
    }
}

fn get_str<'a, T: TextAccess + ?Sized>(value: &'a T, path: &str) -> Result<&'a str, String> {
    value
        .text_access()
        .ok_or_else(|| format!("{path} must be a string"))
}

fn get_u64(value: &Value, path: &str) -> Result<u64, String> {
    value
        .as_u64()
        .ok_or_else(|| format!("{path} must be an unsigned integer"))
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

fn u64_le(data: &[u8], offset: usize, path: &str) -> Result<u64, String> {
    let raw: [u8; 8] = data
        .get(offset..offset + 8)
        .ok_or_else(|| format!("{path}: short u64 at offset {offset}"))?
        .try_into()
        .map_err(|_| format!("{path}: invalid u64 at offset {offset}"))?;
    Ok(u64::from_le_bytes(raw))
}

fn u32_le(data: &[u8], offset: usize, path: &str) -> Result<u32, String> {
    let raw: [u8; 4] = data
        .get(offset..offset + 4)
        .ok_or_else(|| format!("{path}: short u32 at offset {offset}"))?
        .try_into()
        .map_err(|_| format!("{path}: invalid u32 at offset {offset}"))?;
    Ok(u32::from_le_bytes(raw))
}

fn u128_le(data: &[u8], offset: usize, path: &str) -> Result<u128, String> {
    let raw: [u8; 16] = data
        .get(offset..offset + 16)
        .ok_or_else(|| format!("{path}: short u128 at offset {offset}"))?
        .try_into()
        .map_err(|_| format!("{path}: invalid u128 at offset {offset}"))?;
    Ok(u128::from_le_bytes(raw))
}

fn i64_le(data: &[u8], offset: usize, path: &str) -> Result<i64, String> {
    let raw: [u8; 8] = data
        .get(offset..offset + 8)
        .ok_or_else(|| format!("{path}: short i64 at offset {offset}"))?
        .try_into()
        .map_err(|_| format!("{path}: invalid i64 at offset {offset}"))?;
    Ok(i64::from_le_bytes(raw))
}

fn parse_u128_decimal(text: &str, path: &str) -> Result<u128, String> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("{path}: must be a canonical decimal u128 string"));
    }
    text.parse::<u128>()
        .map_err(|_| format!("{path}: u128 decimal overflow"))
}

fn pubkey_text(bytes: &[u8]) -> Result<String, String> {
    let raw: [u8; 32] = bytes
        .try_into()
        .map_err(|_| "pubkey slice must be 32 bytes".to_string())?;
    Ok(Pubkey::from(raw).to_string())
}

fn token_program_text() -> String {
    Pubkey::new_from_array(TOKEN_PROGRAM_BYTES).to_string()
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

fn validate_raw_file_bytes(
    manifest: &Value,
    capture_bytes: &[u8],
    summary_bytes: &[u8],
) -> Result<(), String> {
    let capture_hash = sha256_hex(capture_bytes);
    let summary_hash = sha256_hex(summary_bytes);
    if capture_hash != CAPTURE_SHA256 {
        return Err(format!("capture sha256 mismatch: {capture_hash}"));
    }
    if summary_hash != SUMMARY_SHA256 {
        return Err(format!("summary sha256 mismatch: {summary_hash}"));
    }
    let originals = get_obj(
        manifest
            .get("originals")
            .ok_or("manifest originals missing")?,
        "manifest.originals",
    )?;
    for (name, hash, bytes) in [
        (
            "raw/farm-batch-capture.json",
            capture_hash.as_str(),
            capture_bytes.len(),
        ),
        (
            "raw/farm-batch-summary.json",
            summary_hash.as_str(),
            summary_bytes.len(),
        ),
    ] {
        let entry = get_obj(
            originals
                .get(name)
                .ok_or(format!("missing original {name}"))?,
            name,
        )?;
        if get_str(entry.get("sha256").ok_or("sha missing")?, name)? != hash {
            return Err(format!("manifest {name} sha256 mismatch"));
        }
        if entry.get("copiedUnchanged").and_then(Value::as_bool) != Some(true) {
            return Err(format!("manifest {name} copiedUnchanged must be true"));
        }
        if get_u64(entry.get("bytes").ok_or("bytes missing")?, name)? != bytes as u64 {
            return Err(format!("manifest {name} byte count mismatch"));
        }
    }
    Ok(())
}

fn decode_base64_account(account: &Value, path: &str) -> Result<Vec<u8>, String> {
    let data = get_arr(
        account
            .get("data")
            .ok_or_else(|| format!("{path}.data missing"))?,
        &format!("{path}.data"),
    )?;
    if data.len() != 2 || get_str(&data[1], &format!("{path}.data[1]"))? != "base64" {
        return Err(format!("{path}: expected base64 data pair"));
    }
    base64::engine::general_purpose::STANDARD
        .decode(get_str(&data[0], &format!("{path}.data[0]"))?)
        .map_err(|_| format!("{path}: invalid base64"))
}

fn validate_scope_floor(value: u64, exponent: u64) -> Result<u128, String> {
    if exponent > 38 {
        return Err("scope exponent out of supported range".to_string());
    }
    let pow10 = 10u128
        .checked_pow(exponent as u32)
        .ok_or("scope exponent overflow")?;
    if value == 0 || pow10 == 0 {
        return Err("scope zero value".to_string());
    }
    (u128::from(value) << 60)
        .checked_div(pow10)
        .ok_or_else(|| "scope scaled60 overflow".to_string())
}

fn validate_evidence(
    capture: &Value,
    summary: &Value,
    manifest: &Value,
    expected: &Value,
) -> Result<(), String> {
    // Capture envelope and read-only method discipline.
    if get_u64(
        capture
            .get("schemaVersion")
            .ok_or("capture schemaVersion")?,
        "capture.schemaVersion",
    )? != 1
    {
        return Err("capture schemaVersion must be 1".to_string());
    }
    let exchanges = get_arr(
        capture.get("exchanges").ok_or("capture exchanges")?,
        "capture.exchanges",
    )?;
    let expected_methods = [
        "getGenesisHash",
        "getSlot",
        "getProgramAccounts",
        "getMultipleAccounts",
    ];
    if exchanges.len() != expected_methods.len() {
        return Err(format!(
            "capture must contain 4 read-only exchanges, got {}",
            exchanges.len()
        ));
    }
    let manifest_exchanges = get_arr(
        manifest.get("exchanges").ok_or("manifest exchanges")?,
        "manifest.exchanges",
    )?;
    if manifest_exchanges.len() != exchanges.len() {
        return Err("manifest exchange count mismatch".to_string());
    }
    let exchange_text = serde_json::to_string(exchanges).map_err(|_| "serialize exchanges")?;
    for forbidden in [
        "sendTransaction",
        "getSignatureStatuses",
        "signMessage",
        "signer",
        "privateKey",
        "secretKey",
        "seedPhrase",
    ] {
        if exchange_text.contains(forbidden) {
            return Err(format!(
                "capture exchanges contain forbidden token {forbidden}"
            ));
        }
    }
    for (index, exchange) in exchanges.iter().enumerate() {
        let path = format!("capture.exchanges[{index}]");
        if get_u64(exchange.get("id").ok_or("exchange id")?, &path)? != (index + 1) as u64 {
            return Err(format!("{path}: id must be {}", index + 1));
        }
        let method = get_str(exchange.get("method").ok_or("exchange method")?, &path)?;
        if method != expected_methods[index] {
            return Err(format!("{path}: method {method} out of order"));
        }
        let response = exchange.get("response").ok_or("exchange response")?;
        if get_str(response.get("jsonrpc").ok_or("response jsonrpc")?, &path)? != "2.0"
            || get_u64(response.get("id").ok_or("response id")?, &path)? != (index + 1) as u64
        {
            return Err(format!("{path}: malformed JSON-RPC response envelope"));
        }
        let manifest_exchange = &manifest_exchanges[index];
        if get_u64(
            manifest_exchange
                .get("sequence")
                .ok_or("manifest sequence")?,
            &format!("manifest.exchanges[{index}].sequence"),
        )? != (index + 1) as u64
            || get_str(
                manifest_exchange.get("method").ok_or("manifest method")?,
                &format!("manifest.exchanges[{index}].method"),
            )? != method
            || manifest_exchange.get("params") != exchange.get("params")
        {
            return Err(format!(
                "manifest exchange {index} disagrees with raw capture"
            ));
        }
    }
    if get_str(
        capture
            .get("exchanges")
            .and_then(|value| value.get(0))
            .and_then(|exchange| exchange.get("response"))
            .and_then(|response| response.get("result"))
            .ok_or("genesis result missing")?,
        "genesis",
    )? != get_str(
        manifest
            .get("source")
            .and_then(|source| source.get("genesisHash"))
            .ok_or("manifest genesis missing")?,
        "manifest.source.genesisHash",
    )? {
        return Err("genesis hash mismatch".to_string());
    }

    let gpa = &exchanges[2];
    let gma = &exchanges[3];
    let gpa_result = gpa
        .get("response")
        .and_then(|response| response.get("result"))
        .ok_or("GPA result missing")?;
    let gma_result = gma
        .get("response")
        .and_then(|response| response.get("result"))
        .ok_or("GMA result missing")?;
    let scan_slot = get_u64(
        gpa_result
            .get("context")
            .and_then(|context| context.get("slot"))
            .ok_or("GPA context slot")?,
        "GPA.context.slot",
    )?;
    let gma_params = get_arr(gma.get("params").ok_or("GMA params")?, "GMA.params")?;
    if gma_params.len() != 2 {
        return Err("GMA must have address list and config".to_string());
    }
    let request_addresses = get_arr(&gma_params[0], "GMA.params[0]")?;
    let gma_config = get_obj(&gma_params[1], "GMA.params[1]")?;
    let f_slot = get_u64(
        gma_config
            .get("minContextSlot")
            .ok_or("GMA minContextSlot")?,
        "GMA.minContextSlot",
    )?;
    if get_str(
        gma_config.get("encoding").ok_or("GMA encoding")?,
        "GMA.encoding",
    )? != "base64"
        || get_str(
            gma_config.get("commitment").ok_or("GMA commitment")?,
            "GMA.commitment",
        )? != "confirmed"
    {
        return Err("GMA config must be base64/confirmed".to_string());
    }
    let batch_slot = get_u64(
        gma_result
            .get("context")
            .and_then(|context| context.get("slot"))
            .ok_or("GMA context slot")?,
        "GMA.context.slot",
    )?;
    let values = get_arr(gma_result.get("value").ok_or("GMA values")?, "GMA.value")?;
    let manifest_slots = manifest.get("slots").ok_or("manifest slots")?;
    if get_u64(manifest_slots.get("S").ok_or("S")?, "slots.S")? != scan_slot
        || get_u64(manifest_slots.get("F").ok_or("F")?, "slots.F")? != f_slot
        || get_u64(manifest_slots.get("B").ok_or("B")?, "slots.B")? != batch_slot
        || get_u64(
            manifest_slots.get("getSlot").ok_or("getSlot")?,
            "slots.getSlot",
        )? != get_u64(
            exchanges[1]
                .get("response")
                .and_then(|response| response.get("result"))
                .ok_or("getSlot result")?,
            "getSlot.result",
        )?
    {
        return Err("manifest slots disagree with raw capture".to_string());
    }
    if batch_slot < f_slot || f_slot < scan_slot || batch_slot - scan_slot > 32 {
        return Err("raw capture violates S<=F<=B or 32-slot window".to_string());
    }
    if manifest_slots.get("BgeF").and_then(Value::as_bool) != Some(batch_slot >= f_slot) {
        return Err("manifest BgeF mismatch".to_string());
    }
    if get_u64(
        expected
            .get("slots")
            .and_then(|slots| slots.get("S"))
            .ok_or("expected slots.S")?,
        "expected.slots.S",
    )? != scan_slot
        || get_u64(
            expected
                .get("slots")
                .and_then(|slots| slots.get("F"))
                .ok_or("expected slots.F")?,
            "expected.slots.F",
        )? != f_slot
        || get_u64(
            expected
                .get("slots")
                .and_then(|slots| slots.get("B"))
                .ok_or("expected slots.B")?,
            "expected.slots.B",
        )? != batch_slot
    {
        return Err("expected-corrected slots disagree with raw capture".to_string());
    }

    // GPA must return exactly the obligation account at S.
    let gpa_values = get_arr(gpa_result.get("value").ok_or("GPA values")?, "GPA.value")?;
    if gpa_values.len() != 1
        || get_str(
            gpa_values[0].get("pubkey").ok_or("GPA pubkey")?,
            "GPA.value[0].pubkey",
        )? != OBLIGATION
    {
        return Err("GPA must scan exactly the obligation account".to_string());
    }
    let gpa_filters = get_arr(
        gpa.get("params")
            .and_then(|params| params.get(1))
            .and_then(|config| config.get("filters"))
            .ok_or("GPA filters")?,
        "GPA.filters",
    )?;
    if gpa_filters.len() != 2 {
        return Err("GPA must carry owner and market memcmp filters".to_string());
    }

    // GMA request/response order and the 24 non-null account metadata.
    let gma_manifest = manifest.get("gma").ok_or("manifest.gma")?;
    let manifest_order = get_arr(gma_manifest.get("order").ok_or("gma.order")?, "gma.order")?;
    let manifest_accounts = get_arr(
        gma_manifest.get("accounts").ok_or("gma.accounts")?,
        "gma.accounts",
    )?;
    if request_addresses.len() != 24
        || values.len() != 24
        || manifest_order.len() != 24
        || manifest_accounts.len() != 24
    {
        return Err("GMA must carry exactly 24 ordered accounts".to_string());
    }
    if get_u64(
        gma_manifest.get("nullCount").ok_or("nullCount")?,
        "gma.nullCount",
    )? != 0
        || gma_manifest.get("allNonNull").and_then(Value::as_bool) != Some(true)
    {
        return Err("manifest must record zero null GMA accounts".to_string());
    }
    let summary_accounts = get_obj(
        summary.get("accounts").ok_or("summary.accounts")?,
        "summary.accounts",
    )?;
    let mut raw_accounts: std::collections::BTreeMap<String, Vec<u8>> =
        std::collections::BTreeMap::new();
    let mut raw_meta: std::collections::BTreeMap<String, Value> = std::collections::BTreeMap::new();
    for index in 0..24 {
        let path = format!("GMA[{index}]");
        let address = get_str(&request_addresses[index], &format!("{path}.requestAddress"))?;
        if get_str(
            &manifest_order[index],
            &format!("manifest.gma.order[{index}]"),
        )? != address
        {
            return Err(format!(
                "{path}: manifest order disagrees with request order"
            ));
        }
        let manifest_account = &manifest_accounts[index];
        if get_u64(
            manifest_account.get("index").ok_or("account index")?,
            &format!("{path}.manifest.index"),
        )? != index as u64
            || get_str(
                manifest_account.get("address").ok_or("account address")?,
                &format!("{path}.manifest.address"),
            )? != address
        {
            return Err(format!("{path}: manifest account index/address mismatch"));
        }
        let value = &values[index];
        if value.is_null() || manifest_account.get("null").and_then(Value::as_bool) != Some(false) {
            return Err(format!("{path}: null GMA account is not allowed"));
        }
        let owner = get_str(value.get("owner").ok_or("account owner")?, &path)?;
        let executable = value
            .get("executable")
            .and_then(Value::as_bool)
            .ok_or_else(|| format!("{path}: executable missing"))?;
        let lamports = get_u64(value.get("lamports").ok_or("account lamports")?, &path)?;
        let data = decode_base64_account(value, &path)?;
        let digest = sha256_hex(&data);
        // Manifest account metadata must match the raw GMA value exactly.
        if get_str(
            manifest_account.get("owner").ok_or("manifest owner")?,
            &format!("{path}.manifest.owner"),
        )? != owner
            || manifest_account.get("executable").and_then(Value::as_bool) != Some(executable)
            || get_u64(
                manifest_account
                    .get("lamports")
                    .ok_or("manifest lamports")?,
                &format!("{path}.manifest.lamports"),
            )? != lamports
            || get_u64(
                manifest_account.get("dataLen").ok_or("manifest dataLen")?,
                &format!("{path}.manifest.dataLen"),
            )? != data.len() as u64
            || get_str(
                manifest_account.get("sha256").ok_or("manifest sha")?,
                &format!("{path}.manifest.sha256"),
            )? != digest
        {
            return Err(format!(
                "{path}: manifest metadata disagrees with raw capture"
            ));
        }
        // Summary account metadata (navigation derivative) must also match raw.
        let summary_entry = get_obj(
            summary_accounts
                .get(address)
                .ok_or_else(|| format!("{path}: summary account missing"))?,
            &format!("{path}.summary"),
        )?;
        if get_str(summary_entry.get("owner").ok_or("summary owner")?, &path)? != owner
            || summary_entry.get("executable").and_then(Value::as_bool) != Some(executable)
            || get_u64(
                summary_entry.get("lamports").ok_or("summary lamports")?,
                &path,
            )? != lamports
            || get_u64(
                summary_entry.get("dataLen").ok_or("summary dataLen")?,
                &path,
            )? != data.len() as u64
            || get_str(summary_entry.get("sha256").ok_or("summary sha")?, &path)? != digest
        {
            return Err(format!(
                "{path}: summary metadata disagrees with raw capture"
            ));
        }
        raw_accounts.insert(address.to_string(), data);
        raw_meta.insert(address.to_string(), value.clone());
    }

    let account = |address: &str| -> Result<&Vec<u8>, String> {
        raw_accounts
            .get(address)
            .ok_or_else(|| format!("missing required account {address}"))
    };
    let meta = |address: &str| -> Result<&Value, String> {
        raw_meta
            .get(address)
            .ok_or_else(|| format!("missing required account metadata {address}"))
    };
    let roles = get_obj(
        manifest.get("roles").ok_or("manifest roles")?,
        "manifest.roles",
    )?;
    for (role, address) in [
        ("payerWallet", WALLET),
        ("market", MARKET),
        ("obligation", OBLIGATION),
        ("usdcReserve", USDC_RESERVE),
        ("debtReserve", DEBT_RESERVE),
        ("farmsProgram", FARMS_PROGRAM),
        ("usdcFarmState", USDC_FARM_STATE),
        ("cbbtcCollateralFarmState", DEBT_FARM_STATE),
        ("usdcUserState", USDC_USER_STATE),
        ("clock", CLOCK),
        ("scopeFeed", SCOPE_FEED),
    ] {
        if get_str(roles.get(role).ok_or(format!("missing role {role}"))?, role)? != address {
            return Err(format!("manifest role {role} mismatch"));
        }
        if !raw_accounts.contains_key(address) {
            return Err(format!(
                "GMA missing required role {role} account {address}"
            ));
        }
    }

    if get_str(
        roles
            .get("marketAuthority")
            .ok_or("missing role marketAuthority")?,
        "roles.marketAuthority",
    )? != MARKET_AUTHORITY
    {
        return Err("manifest role marketAuthority mismatch".to_string());
    }

    // Clock facts.
    let clock_data = account(CLOCK)?;
    if clock_data.len() != 40
        || get_str(
            meta(CLOCK)?.get("owner").ok_or("clock owner")?,
            "clock.owner",
        )? != CLOCK_OWNER
        || meta(CLOCK)?.get("executable").and_then(Value::as_bool) != Some(false)
        || u64_le(clock_data, 0, "clock.slot")? != batch_slot
    {
        return Err("clock account must be 40-byte non-executable sysvar at B".to_string());
    }
    let clock_timestamp = i64_le(clock_data, 32, "clock.unixTimestamp")?;
    if clock_timestamp <= 0 {
        return Err("clock unix timestamp must be positive".to_string());
    }
    if get_u64(
        expected
            .get("slots")
            .and_then(|slots| slots.get("clock"))
            .and_then(|clock| clock.get("slot"))
            .ok_or("expected clock slot")?,
        "expected.slots.clock.slot",
    )? != batch_slot
        || get_u64(
            expected
                .get("slots")
                .and_then(|slots| slots.get("clock"))
                .and_then(|clock| clock.get("unixTimestamp"))
                .ok_or("expected clock timestamp")?,
            "expected.slots.clock.unixTimestamp",
        )? != clock_timestamp as u64
        || expected["slots"]["clock"]["dataLen"].as_u64() != Some(40)
        || expected["slots"]["clock"]["executable"].as_bool() != Some(false)
    {
        return Err("expected-corrected clock disagrees with raw capture".to_string());
    }

    // PDA derivation and bump checks.
    let farms_program_key = Pubkey::from_str(FARMS_PROGRAM).map_err(|_| "farms program key")?;
    let klend_program_key = Pubkey::from_str(KLEND_PROGRAM).map_err(|_| "klend program key")?;
    let farm_state_key = Pubkey::from_str(USDC_FARM_STATE).map_err(|_| "usdc farm state key")?;
    let obligation_key = Pubkey::from_str(OBLIGATION).map_err(|_| "obligation key")?;
    let market_key = Pubkey::from_str(MARKET).map_err(|_| "market key")?;
    let wallet_key = Pubkey::from_str(WALLET).map_err(|_| "wallet key")?;
    let derived_user = Pubkey::find_program_address(
        &[b"user", farm_state_key.as_ref(), obligation_key.as_ref()],
        &farms_program_key,
    );
    if derived_user.0.to_string() != USDC_USER_STATE || derived_user.1 != 254 {
        return Err(format!(
            "USDC UserState PDA mismatch: {} bump {}",
            derived_user.0, derived_user.1
        ));
    }
    let derived_market_authority =
        Pubkey::find_program_address(&[b"lma", market_key.as_ref()], &klend_program_key);
    if derived_market_authority.0.to_string() != MARKET_AUTHORITY
        || derived_market_authority.1 != 248
    {
        return Err(format!(
            "market authority PDA mismatch: {} bump {}",
            derived_market_authority.0, derived_market_authority.1
        ));
    }
    let wrong_user_seed = Pubkey::find_program_address(
        &[b"user", wallet_key.as_ref(), obligation_key.as_ref()],
        &farms_program_key,
    );
    if wrong_user_seed.0.to_string() == USDC_USER_STATE {
        return Err(
            "replacing FarmState seed with wallet must not match UserState PDA".to_string(),
        );
    }
    let pda = expected.get("pda").ok_or("expected.pda")?;
    if get_str(
        pda["userState"]["address"]
            .as_str()
            .ok_or("pda user address")?,
        "pda.user",
    )? != derived_user.0.to_string()
        || pda["userState"]["bump"].as_u64().ok_or("pda user bump")? != u64::from(derived_user.1)
        || get_str(
            pda["marketAuthority"]["address"]
                .as_str()
                .ok_or("pda market address")?,
            "pda.market",
        )? != derived_market_authority.0.to_string()
        || pda["marketAuthority"]["bump"]
            .as_u64()
            .ok_or("pda market bump")?
            != u64::from(derived_market_authority.1)
    {
        return Err("expected-corrected PDA vectors disagree with derivation".to_string());
    }

    // Obligation decode including the full u128 borrower_amount_sf.
    let obligation_data = account(OBLIGATION)?;
    if obligation_data.len() != 3_344 {
        return Err("obligation data length must be 3344".to_string());
    }
    let expected_obligation = expected.get("obligation").ok_or("expected.obligation")?;
    if sha256_hex(obligation_data)
        != get_str(
            expected_obligation
                .get("sha256")
                .ok_or("expected obligation sha")?,
            "obligation.sha256",
        )?
        || get_u64(
            expected_obligation
                .get("dataLen")
                .ok_or("obligation dataLen")?,
            "obligation.dataLen",
        )? != 3_344
    {
        return Err("obligation metadata mismatch".to_string());
    }
    let obl_stale = obligation_data[OBL_STALE];
    let obl_price_status = obligation_data[OBL_PRICE_STATUS];
    let obl_last_slot = u64_le(
        obligation_data,
        OBL_LAST_UPDATE_SLOT,
        "obligation.lastUpdateSlot",
    )?;
    let obl_last_ts = u32_le(
        obligation_data,
        OBL_LAST_UPDATE_TIMESTAMP,
        "obligation.lastUpdateTimestamp",
    )?;
    let obl_borrow_sf = u128_le(
        obligation_data,
        OBL_BORROW0_AMOUNT_SF,
        "obligation.borrowAmountSf",
    )?;
    if obl_stale != 1
        || obl_price_status
            != expected_obligation["lastUpdatePriceStatus"]
                .as_u64()
                .ok_or("obl pstatus")? as u8
        || obl_last_slot
            != expected_obligation["lastUpdateSlot"]
                .as_u64()
                .ok_or("obl last slot")?
        || u64::from(obl_last_ts)
            != expected_obligation["lastUpdateTimestamp"]
                .as_u64()
                .ok_or("obl timestamp")?
    {
        return Err("obligation stale/slot/price_status/timestamp mismatch".to_string());
    }
    if u64_le(
        obligation_data,
        OBL_DEPOSIT0_AMOUNT,
        "obligation.depositAmount",
    )? != expected_obligation["depositAmount"]
        .as_str()
        .and_then(|text| text.parse::<u64>().ok())
        .ok_or("expected depositAmount")?
    {
        return Err("obligation deposit amount mismatch".to_string());
    }
    let full_debt_text = get_str(
        expected_obligation["firstBorrow"]["borrowerAmountSf"]
            .as_str()
            .ok_or("full borrowerAmountSf must be a decimal string")?,
        "obligation.firstBorrow.borrowerAmountSf",
    )?;
    let full_debt = parse_u128_decimal(full_debt_text, "borrowerAmountSf")?;
    if full_debt != obl_borrow_sf {
        return Err(format!(
            "full u128 borrowerAmountSf mismatch: raw={obl_borrow_sf} expected={full_debt}"
        ));
    }
    if full_debt <= u128::from(u64::MAX) {
        return Err("full borrowerAmountSf must exceed u64::MAX".to_string());
    }
    let low_debt = u64_le_bytes(obligation_data, OBL_BORROW0_AMOUNT_SF)?;
    if get_str(
        expected_obligation["firstBorrow"]["borrowerAmountSfLow64"]
            .as_str()
            .ok_or("low64 missing")?,
        "borrowerAmountSfLow64",
    )? != low_debt.to_string()
        || get_u64(
            summary
                .get("obligation")
                .and_then(|obligation| obligation.get("borrowAmountSf"))
                .ok_or("summary borrowAmountSf")?,
            "summary.borrowAmountSf",
        )? != low_debt
        || full_debt == u128::from(low_debt)
    {
        return Err("low64 truncation must not be used as full u128 principal".to_string());
    }
    if u64_le(
        obligation_data,
        OBL_BORROW0_OUTSIDE,
        "obligation.borrowedOutside",
    )? != expected_obligation["firstBorrow"]["borrowedAmountOutsideElevationGroups"]
        .as_str()
        .and_then(|text| text.parse::<u64>().ok())
        .ok_or("outside field")?
        || obligation_data[OBL_HAS_DEBT]
            != expected_obligation["hasDebt"].as_u64().ok_or("hasDebt")? as u8
        || obligation_data[OBL_REFERRER..OBL_REFERRER + 32]
            .iter()
            .any(|byte| *byte != 0)
    {
        return Err("obligation has_debt/referrer/outside mismatch".to_string());
    }
    for (name, offset) in [
        ("cumulativeBorrowRateSf", OBL_BORROW0_FACTOR),
        ("depositedValueSf", OBL_DEPOSITED_VALUE_SF),
        ("borrowedAssetsMarketValueSf", OBL_BORROWED_MV_SF),
        ("allowedBorrowValueSf", OBL_ALLOWED_SF),
        ("unhealthyBorrowValueSf", OBL_UNHEALTHY_SF),
    ] {
        let raw = if name == "cumulativeBorrowRateSf" {
            u128_le(obligation_data, offset, name)?.to_string()
        } else {
            let value = u128_le(obligation_data, offset, name)?;
            value.to_string()
        };
        let expected_value = if name == "cumulativeBorrowRateSf" {
            get_str(
                expected_obligation["firstBorrow"]["cumulativeBorrowRateSf"]
                    .as_str()
                    .ok_or("cum factor")?,
                name,
            )?
        } else {
            get_str(
                expected_obligation[name]
                    .as_str()
                    .ok_or("expected obligation field")?,
                name,
            )?
        };
        if raw != expected_value {
            return Err(format!("obligation {name} mismatch"));
        }
    }

    // Reserve decode, stale bits, slot delta and price_status.
    let mut stale_bits = Vec::new();
    let mut reserve_facts = std::collections::BTreeMap::new();
    let expected_reserves = get_arr(
        expected.get("reserves").ok_or("expected.reserves")?,
        "expected.reserves",
    )?;
    if expected_reserves.len() != 2 {
        return Err("expected reserves must contain usdc and cbbtc".to_string());
    }
    for (index, expected_reserve) in expected_reserves.iter().enumerate() {
        let role = get_str(
            expected_reserve.get("role").ok_or("reserve role")?,
            "reserve.role",
        )?;
        let address = get_str(
            expected_reserve.get("address").ok_or("reserve address")?,
            "reserve.address",
        )?;
        let data = account(address)?;
        if data.len() != 8_624
            || sha256_hex(data)
                != get_str(
                    expected_reserve.get("sha256").ok_or("reserve sha")?,
                    "reserve.sha256",
                )?
            || get_u64(
                expected_reserve.get("dataLen").ok_or("reserve len")?,
                "reserve.dataLen",
            )? != 8_624
        {
            return Err(format!("reserve {role} identity metadata mismatch"));
        }
        let stale = data[RES_STALE];
        let price_status = data[RES_PRICE_STATUS];
        let last_slot = u64_le(data, RES_LAST_UPDATE_SLOT, "reserve.lastUpdateSlot")?;
        let last_ts = u32_le(
            data,
            RES_LAST_UPDATE_TIMESTAMP,
            "reserve.lastUpdateTimestamp",
        )?;
        let delta = batch_slot.saturating_sub(last_slot);
        stale_bits.push(stale);
        if stale != 1
            || u64::from(price_status)
                != expected_reserve["lastUpdatePriceStatus"]
                    .as_u64()
                    .ok_or("reserve pstatus")?
            || last_slot
                != expected_reserve["lastUpdateSlot"]
                    .as_u64()
                    .ok_or("reserve slot")?
            || delta
                != expected_reserve["slotDeltaFromB"]
                    .as_u64()
                    .ok_or("reserve delta")?
            || u64::from(last_ts)
                != expected_reserve["lastUpdateTimestamp"]
                    .as_u64()
                    .ok_or("reserve ts")?
            || data[RES_STATUS] != 0
            || data[RES_EMERGENCY] != 0
        {
            return Err(format!("reserve {role} stale/status/slot facts mismatch"));
        }
        if pubkey_text(&data[RES_FARM_COLLATERAL..RES_FARM_COLLATERAL + 32])?
            != get_str(
                expected_reserve["collateralFarm"]
                    .as_str()
                    .ok_or("reserve collateralFarm")?,
                "reserve.collateralFarm",
            )?
            || data[RES_FARM_DEBT..RES_FARM_DEBT + 32]
                .iter()
                .any(|byte| *byte != 0)
            || expected_reserve.get("debtFarm") != Some(&Value::Null)
        {
            return Err(format!("reserve {role} farm configuration mismatch"));
        }
        if pubkey_text(&data[RES_SCOPE_FEED..RES_SCOPE_FEED + 32])? != SCOPE_FEED
            || json!(bytes_to_u16_chain(
                &data[RES_SCOPE_SPOT..RES_SCOPE_SPOT + 8]
            )) != expected_reserve["scopeSpot"]
            || json!(bytes_to_u16_chain(
                &data[RES_SCOPE_TWAP..RES_SCOPE_TWAP + 8]
            )) != expected_reserve["scopeTwap"]
            || u64_le(data, RES_MAX_DIVERGENCE_BPS, "maxDivergence")?.to_string()
                != get_str(
                    expected_reserve["maxTwapDivergenceBps"]
                        .as_str()
                        .ok_or("max div")?,
                    "reserve.maxTwapDivergenceBps",
                )?
            || u64_le(data, RES_MAX_AGE_PRICE, "maxAgePrice")?.to_string()
                != get_str(
                    expected_reserve["maxAgePriceSeconds"]
                        .as_str()
                        .ok_or("max age price")?,
                    "reserve.maxAgePriceSeconds",
                )?
            || u64_le(data, RES_MAX_AGE_TWAP, "maxAgeTwap")?.to_string()
                != get_str(
                    expected_reserve["maxAgeTwapSeconds"]
                        .as_str()
                        .ok_or("max age twap")?,
                    "reserve.maxAgeTwapSeconds",
                )?
            || data[RES_BLOCK_PRICE_USAGE]
                != expected_reserve["blockPriceUsage"]
                    .as_u64()
                    .ok_or("block usage")? as u8
            || u128_le(data, 296, "reserve.cumulativeBorrowRateSf")?.to_string()
                != get_str(
                    expected_reserve["cumulativeBorrowRateSf"]
                        .as_str()
                        .ok_or("cum factor")?,
                    "reserve.cumulativeBorrowRateSf",
                )?
        {
            return Err(format!("reserve {role} scope/config/factor mismatch"));
        }
        reserve_facts.insert(
            role.to_string(),
            (last_slot, price_status, last_ts, data.to_vec()),
        );
        let _ = index;
    }
    stale_bits.push(obl_stale);
    let expected_bits = expected.get("staleBits").ok_or("expected.staleBits")?;
    if expected_bits.get("pattern").and_then(Value::as_str) != Some("111")
        || expected_bits.get("allThreeStale").and_then(Value::as_bool) != Some(true)
        || expected_bits.get("obligation").and_then(Value::as_u64) != Some(u64::from(obl_stale))
        || expected_bits.get("usdcReserve").and_then(Value::as_u64)
            != Some(u64::from(stale_bits[0]))
        || expected_bits.get("cbBtcReserve").and_then(Value::as_u64)
            != Some(u64::from(stale_bits[1]))
        || stale_bits != vec![1, 1, 1]
    {
        return Err("three stale bits must decode to 111".to_string());
    }
    let price_slots = expected
        .get("priceStatusAndSlots")
        .ok_or("priceStatusAndSlots")?;
    let usdc_facts = reserve_facts.get("usdc").ok_or("usdc reserve missing")?;
    let cbbtc_facts = reserve_facts.get("cbbtc").ok_or("cbbtc reserve missing")?;
    if price_slots["usdc"]["lastUpdateSlot"].as_u64() != Some(usdc_facts.0)
        || price_slots["usdc"]["slotDeltaFromB"].as_u64() != Some(batch_slot - usdc_facts.0)
        || price_slots["usdc"]["priceStatus"].as_u64() != Some(u64::from(usdc_facts.1))
        || price_slots["usdc"]["crossSlot"].as_bool() != Some(usdc_facts.0 != batch_slot)
        || price_slots["cbbtc"]["lastUpdateSlot"].as_u64() != Some(cbbtc_facts.0)
        || price_slots["cbbtc"]["slotDeltaFromB"].as_u64() != Some(batch_slot - cbbtc_facts.0)
        || price_slots["cbbtc"]["priceStatus"].as_u64() != Some(u64::from(cbbtc_facts.1))
        || price_slots["cbbtc"]["crossSlot"].as_bool() != Some(cbbtc_facts.0 != batch_slot)
        || batch_slot - usdc_facts.0 != 0
        || usdc_facts.1 != 0
        || batch_slot - cbbtc_facts.0 != 1663
        || cbbtc_facts.1 != 63
    {
        return Err(
            "USDC same-slot status=0 / cbBTC cross-slot 1663 status=63 mismatch".to_string(),
        );
    }

    // Scope feed and four price decisions.
    let feed_data = account(SCOPE_FEED)?;
    if feed_data.len() != SCOPE_FEED_LEN
        || feed_data[..8] != SCOPE_DISCRIMINATOR
        || get_str(
            meta(SCOPE_FEED)?.get("owner").ok_or("feed owner")?,
            "feed.owner",
        )? != SCOPE_OWNER
        || meta(SCOPE_FEED)?.get("executable").and_then(Value::as_bool) != Some(false)
    {
        return Err("Scope feed header/owner/length mismatch".to_string());
    }
    let decisions = get_arr(
        expected
            .get("scopePriceDecisions")
            .ok_or("scopePriceDecisions")?,
        "scopePriceDecisions",
    )?;
    if decisions.len() != 4 {
        return Err("four Scope price decisions are required".to_string());
    }
    let mut decision_values = std::collections::BTreeMap::new();
    for decision in decisions {
        let role = get_str(decision.get("role").ok_or("price role")?, "price.role")?;
        let position = get_u64(
            decision.get("position").ok_or("price position")?,
            "price.position",
        )?;
        if position > 511 {
            return Err("Scope position out of range".to_string());
        }
        let offset = get_u64(
            decision.get("offset").ok_or("price offset")?,
            "price.offset",
        )? as usize;
        if offset != 40 + 56 * position as usize {
            return Err("Scope price offset formula mismatch".to_string());
        }
        let value = u64_le(feed_data, offset, "scope.value")?;
        let exponent = u64_le(feed_data, offset + 8, "scope.exp")?;
        let slot = u64_le(feed_data, offset + 16, "scope.slot")?;
        let timestamp = u64_le(feed_data, offset + 24, "scope.ts")?;
        let tail = u16::from_le_bytes([feed_data[offset + 54], feed_data[offset + 55]]);
        if value.to_string() != get_str(decision["value"].as_str().ok_or("price value")?, "value")?
            || exponent != decision["exp"].as_u64().ok_or("exp")?
            || slot != decision["lastUpdatedSlot"].as_u64().ok_or("slot")?
            || timestamp != decision["unixTimestamp"].as_u64().ok_or("ts")?
            || tail != decision["trailingIndexField"].as_u64().ok_or("tail")? as u16
            || slot > batch_slot
        {
            return Err(format!("Scope price {role} raw values mismatch"));
        }
        let age = (clock_timestamp as u64)
            .checked_sub(timestamp)
            .ok_or_else(|| "Scope price timestamp is in the future".to_string())?;
        let floor = validate_scope_floor(value, exponent)?;
        let max_age = decision["maxAgeSeconds"].as_u64().ok_or("maxAgeSeconds")?;
        if age != decision["ageSecondsAtB"].as_u64().ok_or("age")?
            || floor.to_string()
                != get_str(decision["floorScaled60"].as_str().ok_or("floor")?, "floor")?
            || decision["withinMaxAge"].as_bool() != Some(age <= max_age)
            || age > max_age
        {
            return Err(format!("Scope price {role} age/floor/decision mismatch"));
        }
        decision_values.insert(role.to_string(), (floor, max_age, age));
    }
    let divergence = expected.get("scopeDivergenceChecks").ok_or("divergence")?;
    for (group, spot, twap, limit) in [
        ("usdc", "usdc_spot", "usdc_twap", 300u128),
        ("cbbtc", "cbbtc_spot", "cbbtc_twap", 1000u128),
    ] {
        let (spot_floor, _, _) = decision_values.get(spot).ok_or("missing spot")?;
        let (twap_floor, _, _) = decision_values.get(twap).ok_or("missing twap")?;
        let diff = spot_floor.abs_diff(*twap_floor);
        let passed = diff.checked_mul(10_000).ok_or("divergence overflow")?
            < spot_floor
                .checked_mul(limit)
                .ok_or("divergence threshold overflow")?;
        let entry = divergence.get(group).ok_or("missing divergence group")?;
        if entry["spotScaled60"].as_str() != Some(spot_floor.to_string().as_str())
            || entry["twapScaled60"].as_str() != Some(twap_floor.to_string().as_str())
            || entry["absDiffScaled60"].as_str() != Some(diff.to_string().as_str())
            || entry["maxDivergenceBps"].as_u64() != Some(limit as u64)
            || entry["passed"].as_bool() != Some(passed)
            || !passed
        {
            return Err(format!("Scope divergence check failed for {group}"));
        }
    }

    // Interest inputs and contract corrections.
    let interest = expected.get("interest").ok_or("expected.interest")?;
    let obl_age_secs = (clock_timestamp as u64)
        .checked_sub(u64::from(obl_last_ts))
        .ok_or("obligation timestamp in future")?;
    let obl_age_slots = batch_slot
        .checked_sub(obl_last_slot)
        .ok_or("obligation slot in future")?;
    let usdc_age_secs = (clock_timestamp as u64)
        .checked_sub(u64::from(usdc_facts.2))
        .ok_or("usdc timestamp in future")?;
    let cbbtc_age_secs = (clock_timestamp as u64)
        .checked_sub(u64::from(cbbtc_facts.2))
        .ok_or("cbbtc timestamp in future")?;
    if get_u64(
        interest.get("clockSlot").ok_or("clockSlot")?,
        "interest.clockSlot",
    )? != batch_slot
        || get_u64(
            interest.get("clockUnixTimestamp").ok_or("clockUnix")?,
            "interest.clockUnixTimestamp",
        )? != clock_timestamp as u64
        || get_u64(
            interest.get("obligationLastUpdateSlot").ok_or("obl slot")?,
            "interest.obligationLastUpdateSlot",
        )? != obl_last_slot
        || get_u64(
            interest
                .get("obligationLastUpdateTimestamp")
                .ok_or("obl ts")?,
            "interest.obligationLastUpdateTimestamp",
        )? != u64::from(obl_last_ts)
        || get_u64(
            interest.get("obligationAgeSecondsAtB").ok_or("obl age")?,
            "interest.obligationAgeSecondsAtB",
        )? != obl_age_secs
        || get_u64(
            interest.get("obligationSlotAgeAtB").ok_or("obl slot age")?,
            "interest.obligationSlotAgeAtB",
        )? != obl_age_slots
        || get_u64(
            interest
                .get("usdcReserveLastUpdateTimestamp")
                .ok_or("usdc ts")?,
            "interest.usdcReserveLastUpdateTimestamp",
        )? != u64::from(usdc_facts.2)
        || get_u64(
            interest.get("usdcReserveAgeSecondsAtB").ok_or("usdc age")?,
            "interest.usdcReserveAgeSecondsAtB",
        )? != usdc_age_secs
        || get_u64(
            interest
                .get("cbbtcReserveLastUpdateTimestamp")
                .ok_or("cbbtc ts")?,
            "interest.cbbtcReserveLastUpdateTimestamp",
        )? != u64::from(cbbtc_facts.2)
        || get_u64(
            interest
                .get("cbbtcReserveAgeSecondsAtB")
                .ok_or("cbbtc age")?,
            "interest.cbbtcReserveAgeSecondsAtB",
        )? != cbbtc_age_secs
        || get_str(
            interest
                .get("usdcCumulativeBorrowRateSf")
                .and_then(Value::as_str)
                .ok_or("usdc cum")?,
            "interest.usdcCumulativeBorrowRateSf",
        )? != u128_le(&usdc_facts.3, 296, "usdc cum")?.to_string()
        || get_str(
            interest
                .get("cbbtcCumulativeBorrowRateSf")
                .and_then(Value::as_str)
                .ok_or("cbbtc cum")?,
            "interest.cbbtcCumulativeBorrowRateSf",
        )? != u128_le(&cbbtc_facts.3, 296, "cbbtc cum")?.to_string()
    {
        return Err("interest timestamps/ages/cumulative factors mismatch".to_string());
    }

    // Farm program, FarmState and UserState layout/authorization facts.
    let deposit_amount = u64_le(
        obligation_data,
        OBL_DEPOSIT0_AMOUNT,
        "obligation.depositAmount",
    )?;
    let farms_program_data = account(FARMS_PROGRAM)?;
    let expected_farm = expected.get("farm").ok_or("expected.farm")?;
    if farms_program_data.len() != 36
        || get_str(
            meta(FARMS_PROGRAM)?.get("owner").ok_or("farms owner")?,
            "farms.owner",
        )? != FARMS_PROGRAM_OWNER
        || meta(FARMS_PROGRAM)?
            .get("executable")
            .and_then(Value::as_bool)
            != Some(true)
        || sha256_hex(farms_program_data)
            != get_str(
                expected_farm["program"]["sha256"]
                    .as_str()
                    .ok_or("farms program sha")?,
                "farm.program.sha256",
            )?
    {
        return Err("Farms program identity/executable metadata mismatch".to_string());
    }
    let decode_user_state = |address: &str, path: &str| -> Result<(), String> {
        let data = account(address)?;
        let metadata = meta(address)?;
        if data.len() != FARMS_USER_STATE_LEN
            || data[..8] != FARMS_USER_STATE_DISCRIMINATOR
            || get_str(metadata.get("owner").ok_or("user owner")?, path)? != FARMS_PROGRAM
            || metadata.get("executable").and_then(Value::as_bool) != Some(false)
        {
            return Err(format!(
                "{path}: UserState identity/owner/executable mismatch"
            ));
        }
        if get_str(
            &pubkey_text(&data[USER_STATE_FARM_STATE_OFFSET..USER_STATE_FARM_STATE_OFFSET + 32])?,
            path,
        )? != USDC_FARM_STATE
            || get_str(
                &pubkey_text(&data[USER_STATE_OWNER_OFFSET..USER_STATE_OWNER_OFFSET + 32])?,
                path,
            )? != WALLET
            || data[USER_STATE_DELEGATED_OFFSET] != 1
            || get_str(
                &pubkey_text(&data[USER_STATE_DELEGATEE_OFFSET..USER_STATE_DELEGATEE_OFFSET + 32])?,
                path,
            )? != OBLIGATION
            || u64_le(data, USER_STATE_BUMP_OFFSET, path)? != u64::from(derived_user.1)
        {
            return Err(format!(
                "{path}: UserState authorization/delegatee/bump mismatch"
            ));
        }
        let active_stake = u128_le(data, USER_STATE_ACTIVE_STAKE_OFFSET, path)?;
        let deposit_amount = u64_le(
            obligation_data,
            OBL_DEPOSIT0_AMOUNT,
            "obligation.depositAmount",
        )?;
        if active_stake != u128::from(deposit_amount)
            || active_stake > u128::from(u64::MAX)
            || active_stake.to_string()
                != get_str(
                    expected_farm["usdcUserState"]["activeStake"]
                        .as_str()
                        .ok_or("user stake")?,
                    "farm.usdcUserState.activeStake",
                )?
        {
            return Err(format!("{path}: UserState active stake mismatch"));
        }
        if expected_farm["usdcUserState"]["bump"].as_u64() != Some(u64::from(derived_user.1))
            || expected_farm["usdcUserState"]["delegatedByte"].as_u64() != Some(1)
            || expected_farm["usdcUserState"]["activeStakeFitsU64"].as_bool() != Some(true)
            || expected_farm["usdcUserState"]["activeStakeEqualsDepositAmount"].as_bool()
                != Some(true)
            || expected_farm["usdcUserState"]["ownerMatchesWallet"].as_bool() != Some(true)
            || expected_farm["usdcUserState"]["farmStateMatches"].as_bool() != Some(true)
            || expected_farm["usdcUserState"]["delegateeIsObligation"].as_bool() != Some(true)
            || expected_farm["usdcUserState"]["discriminatorHex"].as_str()
                != Some("48b155f94ca7ba7e")
            || expected_farm["usdcUserState"]["layout"]["activeStakeOffset"].as_u64()
                != Some(USER_STATE_ACTIVE_STAKE_OFFSET as u64)
            || expected_farm["usdcUserState"]["layout"]["bumpOffset"].as_u64()
                != Some(USER_STATE_BUMP_OFFSET as u64)
        {
            return Err(format!("{path}: expected UserState layout/facts mismatch"));
        }
        Ok(())
    };
    decode_user_state(USDC_USER_STATE, "farm.usdcUserState")?;
    let layout_source = expected_farm["layoutSource"]
        .as_str()
        .ok_or("farm.layoutSource")?;
    if !layout_source.contains("c2141a40216cfa6f4ca2d272fed351d0b0a0b981") {
        return Err("FarmState layout source commit missing".to_string());
    }
    let decode_farm_state = |address: &str, key: &str| -> Result<(), String> {
        let data = account(address)?;
        let metadata = meta(address)?;
        if data.len() != FARMS_FARM_STATE_LEN
            || data[..8] != FARMS_FARM_STATE_DISCRIMINATOR
            || get_str(metadata.get("owner").ok_or("farm owner")?, key)? != FARMS_PROGRAM
            || metadata.get("executable").and_then(Value::as_bool) != Some(false)
        {
            return Err(format!(
                "{key}: FarmState identity/owner/executable mismatch"
            ));
        }
        let expected_entry = &expected_farm[key];
        let num_reward_tokens = u64_le(data, FARM_STATE_NUM_REWARD_TOKENS_OFFSET, key)?;
        let num_users = u64_le(data, FARM_STATE_NUM_USERS_OFFSET, key)?;
        let time_unit = data[FARM_STATE_TIME_UNIT_OFFSET];
        let frozen_byte = data[FARM_STATE_FROZEN_OFFSET];
        let delegated_byte = data[FARM_STATE_DELEGATED_OFFSET];
        let expected_time_unit = expected_entry["timeUnit"]
            .as_u64()
            .ok_or("FarmState timeUnit")?;
        let expected_frozen_byte = if expected_entry["isFarmFrozen"]
            .as_bool()
            .ok_or("FarmState isFarmFrozen")?
        {
            1
        } else {
            0
        };
        if num_reward_tokens.to_string()
            != get_str(
                expected_entry["numRewardTokens"]
                    .as_str()
                    .ok_or("numRewardTokens")?,
                key,
            )?
            || num_users.to_string()
                != get_str(expected_entry["numUsers"].as_str().ok_or("numUsers")?, key)?
            || u64::from(time_unit) != expected_time_unit
            || frozen_byte != expected_frozen_byte
            || delegated_byte != 1
            || expected_entry["delegated"].as_bool() != Some(true)
            || expected_entry["delegatedByte"].as_u64() != Some(1)
            || expected_entry["isFarmDelegated"].as_bool() != Some(true)
            || pubkey_text(
                &data[FARM_STATE_DELEGATE_AUTHORITY_OFFSET
                    ..FARM_STATE_DELEGATE_AUTHORITY_OFFSET + 32],
            )? != MARKET_AUTHORITY
            || expected_entry["delegateAuthority"].as_str() != Some(MARKET_AUTHORITY)
            || expected_entry["delegateAuthorityMatchesMarketAuthority"].as_bool() != Some(true)
            || expected_entry["discriminatorHex"].as_str() != Some("c666d84a3f42a3be")
            || expected_entry["layout"]["accountBytes"].as_u64() != Some(8_336)
            || expected_entry["layout"]["discriminatorOffset"].as_u64() != Some(0)
            || expected_entry["layout"]["numRewardTokensOffset"].as_u64()
                != Some(FARM_STATE_NUM_REWARD_TOKENS_OFFSET as u64)
            || expected_entry["layout"]["numUsersOffset"].as_u64()
                != Some(FARM_STATE_NUM_USERS_OFFSET as u64)
            || expected_entry["layout"]["totalStakedAmountOffset"].as_u64()
                != Some(FARM_STATE_TOTAL_STAKED_AMOUNT_OFFSET as u64)
            || expected_entry["layout"]["farmVaultsAuthorityOffset"].as_u64()
                != Some(FARM_STATE_FARM_VAULTS_AUTHORITY_OFFSET as u64)
            || expected_entry["layout"]["farmVaultsAuthorityBumpOffset"].as_u64()
                != Some(FARM_STATE_FARM_VAULTS_AUTHORITY_BUMP_OFFSET as u64)
            || expected_entry["layout"]["delegateAuthorityOffset"].as_u64()
                != Some(FARM_STATE_DELEGATE_AUTHORITY_OFFSET as u64)
            || expected_entry["layout"]["timeUnitOffset"].as_u64()
                != Some(FARM_STATE_TIME_UNIT_OFFSET as u64)
            || expected_entry["layout"]["isFarmFrozenOffset"].as_u64()
                != Some(FARM_STATE_FROZEN_OFFSET as u64)
            || expected_entry["layout"]["isFarmDelegatedOffset"].as_u64()
                != Some(FARM_STATE_DELEGATED_OFFSET as u64)
            || expected_entry["layout"]["delegatedOffset"].as_u64()
                != Some(FARM_STATE_DELEGATED_OFFSET as u64)
            || expected_entry["layout"]["totalActiveStakeScaledOffset"].as_u64()
                != Some(FARM_STATE_TOTAL_ACTIVE_STAKE_SCALED_OFFSET as u64)
        {
            return Err(format!(
                "{key}: FarmState layout/delegated/authority mismatch"
            ));
        }
        let derived_authority = Pubkey::find_program_address(
            &[
                b"authority",
                Pubkey::from_str(address)
                    .map_err(|_| "farm state key")?
                    .as_ref(),
            ],
            &Pubkey::from_str(FARMS_PROGRAM).map_err(|_| "farms program key")?,
        );
        if expected_entry["authorityPda"].as_str() != Some(derived_authority.0.to_string().as_str())
            || expected_entry["authorityPdaBump"].as_u64() != Some(u64::from(derived_authority.1))
            || pubkey_text(
                &data[FARM_STATE_FARM_VAULTS_AUTHORITY_OFFSET
                    ..FARM_STATE_FARM_VAULTS_AUTHORITY_OFFSET + 32],
            )? != derived_authority.0.to_string()
            || u64_le(data, FARM_STATE_FARM_VAULTS_AUTHORITY_BUMP_OFFSET, key)?
                != u64::from(derived_authority.1)
        {
            return Err(format!("{key}: FarmState authority PDA/bump mismatch"));
        }
        let total_staked = u64_le(data, FARM_STATE_TOTAL_STAKED_AMOUNT_OFFSET, key)?;
        let total_active = u128_le(data, FARM_STATE_TOTAL_ACTIVE_STAKE_SCALED_OFFSET, key)?;
        if total_active != u128::from(total_staked)
            || total_staked.to_string()
                != get_str(
                    expected_entry["totalStakedAmount"]
                        .as_str()
                        .ok_or("totalStakedAmount")?,
                    key,
                )?
            || total_active.to_string()
                != get_str(
                    expected_entry["totalActiveStakeScaled"]
                        .as_str()
                        .ok_or("totalActiveStakeScaled")?,
                    key,
                )?
            || expected_entry["totalsConsistent"].as_bool() != Some(true)
            || total_staked < deposit_amount
        {
            return Err(format!("{key}: FarmState totals mismatch"));
        }
        Ok(())
    };
    decode_farm_state(USDC_FARM_STATE, "usdcFarmState")?;
    decode_farm_state(DEBT_FARM_STATE, "cbBtcFarmState")?;

    // Envelope/correction bookkeeping.
    if manifest
        .get("source")
        .and_then(|source| source.get("secretMaterial"))
        .and_then(Value::as_bool)
        != Some(false)
        || manifest.get("synthetic").and_then(Value::as_bool) != Some(false)
        || expected
            .get("derivedFrom")
            .and_then(|derived| derived.get("sourceSummaryUsedAsOracle"))
            .and_then(Value::as_bool)
            != Some(false)
    {
        return Err("manifest/expected provenance flags mismatch".to_string());
    }
    Ok(())
}

fn u64_le_bytes(data: &[u8], offset: usize) -> Result<u64, String> {
    u64_le(data, offset, "low64")
}

fn bytes_to_u16_chain(data: &[u8]) -> [u16; 4] {
    [
        u16::from_le_bytes([data[0], data[1]]),
        u16::from_le_bytes([data[2], data[3]]),
        u16::from_le_bytes([data[4], data[5]]),
        u16::from_le_bytes([data[6], data[7]]),
    ]
}

fn capture_with_mutated_account<F>(
    capture: &Value,
    address: &str,
    mutate: F,
) -> Result<Value, String>
where
    F: FnOnce(&mut Value) -> Result<(), String>,
{
    let mut changed = capture.clone();
    let request_addresses = changed["exchanges"][3]["params"][0]
        .as_array()
        .ok_or("GMA addresses missing")?
        .clone();
    let index = request_addresses
        .iter()
        .position(|value| value.as_str() == Some(address))
        .ok_or_else(|| format!("address {address} not in capture"))?;
    let gma = changed
        .get_mut("exchanges")
        .and_then(|exchanges| exchanges.get_mut(3))
        .and_then(|exchange| exchange.get_mut("response"))
        .and_then(|response| response.get_mut("result"))
        .and_then(|result| result.get_mut("value"))
        .and_then(Value::as_array_mut)
        .ok_or("GMA value array missing")?;
    mutate(&mut gma[index])?;
    Ok(changed)
}

fn set_account_data_bytes(account: &mut Value, bytes: Vec<u8>) {
    account["data"][0] = json!(base64::engine::general_purpose::STANDARD.encode(bytes));
}

#[test]
fn t40_farm_capture_counterexamples_then_positive_evidence() {
    let dir = fixture_dir();
    let capture_path = dir.join("raw/farm-batch-capture.json");
    let summary_path = dir.join("raw/farm-batch-summary.json");
    let capture_bytes = read_bytes(&capture_path);
    let summary_bytes = read_bytes(&summary_path);
    let capture = read_json(&capture_path);
    let summary = read_json(&summary_path);
    let manifest = read_json(&dir.join("manifest.json"));
    let expected = read_json(&dir.join("expected-corrected.json"));

    // SHA-256 helper known vectors and original file hashes.
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(sha256_hex(&capture_bytes), CAPTURE_SHA256);
    assert_eq!(sha256_hex(&summary_bytes), SUMMARY_SHA256);

    // ------------------------------ counterexamples first ------------------------------
    // Raw hash tamper in manifest.
    let mut bad_manifest = manifest.clone();
    bad_manifest["originals"]["raw/farm-batch-capture.json"]["sha256"] = json!("0".repeat(64));
    assert!(validate_raw_file_bytes(&bad_manifest, &capture_bytes, &summary_bytes).is_err());
    // Raw file byte tamper is detected by file hash check.
    let mut tampered_file = capture_bytes.clone();
    tampered_file[10] ^= 0x01;
    assert!(validate_raw_file_bytes(&manifest, &tampered_file, &summary_bytes).is_err());

    // Null in GMA response.
    let mut null_capture = capture.clone();
    null_capture["exchanges"][3]["response"]["result"]["value"][0] = Value::Null;
    assert!(validate_evidence(&null_capture, &summary, &manifest, &expected).is_err());

    // Account order swap.
    let mut swapped = capture.clone();
    swapped["exchanges"][3]["params"][0]
        .as_array_mut()
        .unwrap()
        .swap(0, 1);
    assert!(validate_evidence(&swapped, &summary, &manifest, &expected).is_err());
    let mut swapped_response = capture.clone();
    swapped_response["exchanges"][3]["response"]["result"]["value"]
        .as_array_mut()
        .unwrap()
        .swap(0, 1);
    assert!(validate_evidence(&swapped_response, &summary, &manifest, &expected).is_err());

    // Wrong owner / wrong length / wrong discriminator / byte tamper.
    let bad_owner = capture_with_mutated_account(&capture, USDC_USER_STATE, |account| {
        account["owner"] = json!(token_program_text());
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_owner, &summary, &manifest, &expected).is_err());
    let bad_farm_owner = capture_with_mutated_account(&capture, USDC_FARM_STATE, |account| {
        account["owner"] = json!(KLEND_PROGRAM);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_farm_owner, &summary, &manifest, &expected).is_err());
    let short_user = capture_with_mutated_account(&capture, USDC_USER_STATE, |account| {
        let mut bytes = decode_base64_account(account, "user")?;
        bytes.pop();
        set_account_data_bytes(account, bytes);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&short_user, &summary, &manifest, &expected).is_err());
    let bad_farm_disc = capture_with_mutated_account(&capture, USDC_FARM_STATE, |account| {
        let mut bytes = decode_base64_account(account, "farm")?;
        bytes[0] ^= 0xff;
        set_account_data_bytes(account, bytes);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_farm_disc, &summary, &manifest, &expected).is_err());
    let bad_user_disc = capture_with_mutated_account(&capture, USDC_USER_STATE, |account| {
        let mut bytes = decode_base64_account(account, "user")?;
        bytes[7] ^= 0xff;
        set_account_data_bytes(account, bytes);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_user_disc, &summary, &manifest, &expected).is_err());
    let bad_farm_len = capture_with_mutated_account(&capture, USDC_FARM_STATE, |account| {
        let mut bytes = decode_base64_account(account, "farm")?;
        bytes.push(0);
        set_account_data_bytes(account, bytes);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_farm_len, &summary, &manifest, &expected).is_err());
    let bad_byte = capture_with_mutated_account(&capture, USDC_RESERVE, |account| {
        let mut bytes = decode_base64_account(account, "reserve")?;
        bytes[RES_MAX_AGE_PRICE] ^= 0x01;
        set_account_data_bytes(account, bytes);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_byte, &summary, &manifest, &expected).is_err());

    // Each of the three stale bits must be 1; truncating u128 high half is
    // rejected; using low64 as principal or JSON number precision loss fails.
    for address in [OBLIGATION, USDC_RESERVE, DEBT_RESERVE] {
        let cleared = capture_with_mutated_account(&capture, address, |account| {
            let mut bytes = decode_base64_account(account, address)?;
            bytes[RES_STALE] = 0;
            set_account_data_bytes(account, bytes);
            Ok(())
        })
        .unwrap();
        assert!(validate_evidence(&cleared, &summary, &manifest, &expected).is_err());
    }
    let truncated_u128 = capture_with_mutated_account(&capture, OBLIGATION, |account| {
        let mut bytes = decode_base64_account(account, "obligation")?;
        bytes[OBL_BORROW0_AMOUNT_SF + 8..OBL_BORROW0_AMOUNT_SF + 16].fill(0);
        set_account_data_bytes(account, bytes);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&truncated_u128, &summary, &manifest, &expected).is_err());
    let mut low64_expected = expected.clone();
    low64_expected["obligation"]["firstBorrow"]["borrowerAmountSf"] = json!("7533136453079928267");
    assert!(validate_evidence(&capture, &summary, &manifest, &low64_expected).is_err());
    let mut number_expected = expected.clone();
    number_expected["obligation"]["firstBorrow"]["borrowerAmountSf"] =
        json!(1.5116075295125086e24_f64);
    assert!(validate_evidence(&capture, &summary, &manifest, &number_expected).is_err());

    // PDA wrong seed and missing User/Farm accounts cannot be substituted.
    let wrong_seed = Pubkey::find_program_address(
        &[
            b"user",
            Pubkey::from_str(WALLET).unwrap().as_ref(),
            Pubkey::from_str(OBLIGATION).unwrap().as_ref(),
        ],
        &Pubkey::from_str(FARMS_PROGRAM).unwrap(),
    );
    assert_ne!(wrong_seed.0.to_string(), USDC_USER_STATE);
    let wrong_market_seed = Pubkey::find_program_address(
        &[b"lma", Pubkey::from_str(OBLIGATION).unwrap().as_ref()],
        &Pubkey::from_str(KLEND_PROGRAM).unwrap(),
    );
    assert_ne!(wrong_market_seed.0.to_string(), MARKET_AUTHORITY);
    let old_t29 = read_json(
        &workspace_root()
            .join("fixtures/rpc/position-scope-mainnet/independent-exploration-capture.json"),
    );
    let t29_values = old_t29["exchanges"].as_array().unwrap().last().unwrap()["response"]["result"]
        ["value"]
        .as_array()
        .unwrap();
    let t29_addresses: Vec<&str> =
        old_t29["exchanges"].as_array().unwrap().last().unwrap()["params"][0]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect();
    assert_eq!(t29_values.len(), 21);
    for missing_required in [FARMS_PROGRAM, USDC_USER_STATE, WALLET] {
        assert!(
            !t29_addresses.contains(&missing_required),
            "old T29 capture must not contain T40 role {missing_required}"
        );
    }
    assert!(
        t29_addresses.len() == 21,
        "old T29 has only 21 accounts, not the 24 required"
    );
    let missing_farms = capture_with_mutated_account(&capture, USDC_USER_STATE, |_| Ok(()))
        .map(|mut value| {
            // Replace all farm-role GMA entries with null to prove they are required.
            let addresses: Vec<String> = [
                FARMS_PROGRAM,
                USDC_FARM_STATE,
                DEBT_FARM_STATE,
                USDC_USER_STATE,
            ]
            .iter()
            .map(|value| (*value).to_string())
            .collect();
            let params = value["exchanges"][3]["params"][0]
                .as_array()
                .unwrap()
                .clone();
            for required in &addresses {
                if let Some(index) = params
                    .iter()
                    .position(|address| address.as_str() == Some(required.as_str()))
                {
                    value["exchanges"][3]["response"]["result"]["value"][index] = Value::Null;
                }
            }
            value
        })
        .unwrap();
    assert!(validate_evidence(&missing_farms, &summary, &manifest, &expected).is_err());

    // Explicit delegated/stake/authority/totals/executable/base64/manifest metadata
    // counterexamples must all be recognized.
    let bad_delegated = capture_with_mutated_account(&capture, USDC_USER_STATE, |account| {
        let mut bytes = decode_base64_account(account, "user")?;
        bytes[USER_STATE_DELEGATED_OFFSET] = 0;
        set_account_data_bytes(account, bytes);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_delegated, &summary, &manifest, &expected).is_err());
    let bad_stake = capture_with_mutated_account(&capture, USDC_USER_STATE, |account| {
        let mut bytes = decode_base64_account(account, "user")?;
        bytes[USER_STATE_ACTIVE_STAKE_OFFSET] ^= 0x01;
        set_account_data_bytes(account, bytes);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_stake, &summary, &manifest, &expected).is_err());
    let bad_delegatee = capture_with_mutated_account(&capture, USDC_USER_STATE, |account| {
        let mut bytes = decode_base64_account(account, "user")?;
        bytes[USER_STATE_DELEGATEE_OFFSET] ^= 0x01;
        set_account_data_bytes(account, bytes);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_delegatee, &summary, &manifest, &expected).is_err());
    let bad_farm_delegate = capture_with_mutated_account(&capture, USDC_FARM_STATE, |account| {
        let mut bytes = decode_base64_account(account, "farm")?;
        bytes[FARM_STATE_DELEGATE_AUTHORITY_OFFSET] ^= 0x01;
        set_account_data_bytes(account, bytes);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_farm_delegate, &summary, &manifest, &expected).is_err());
    let bad_farm_total = capture_with_mutated_account(&capture, USDC_FARM_STATE, |account| {
        let mut bytes = decode_base64_account(account, "farm")?;
        bytes[FARM_STATE_TOTAL_STAKED_AMOUNT_OFFSET] ^= 0x01;
        set_account_data_bytes(account, bytes);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_farm_total, &summary, &manifest, &expected).is_err());
    let bad_farm_delegated = capture_with_mutated_account(&capture, USDC_FARM_STATE, |account| {
        let mut bytes = decode_base64_account(account, "farm")?;
        bytes[FARM_STATE_DELEGATED_OFFSET] = 0;
        set_account_data_bytes(account, bytes);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_farm_delegated, &summary, &manifest, &expected).is_err());
    let bad_executable = capture_with_mutated_account(&capture, FARMS_PROGRAM, |account| {
        account["executable"] = json!(false);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_executable, &summary, &manifest, &expected).is_err());
    let mut bad_base64 = capture.clone();
    bad_base64["exchanges"][3]["response"]["result"]["value"][0]["data"][0] = json!("@@@");
    assert!(validate_evidence(&bad_base64, &summary, &manifest, &expected).is_err());
    let mut bad_manifest_lamports = manifest.clone();
    bad_manifest_lamports["gma"]["accounts"][0]["lamports"] = json!(1u64);
    assert!(validate_evidence(&capture, &summary, &bad_manifest_lamports, &expected).is_err());
    let mut bad_manifest_role = manifest.clone();
    bad_manifest_role["roles"]["marketAuthority"] = json!(WALLET);
    assert!(validate_evidence(&capture, &summary, &bad_manifest_role, &expected).is_err());

    let bad_farm_delegated_btc =
        capture_with_mutated_account(&capture, DEBT_FARM_STATE, |account| {
            let mut bytes = decode_base64_account(account, "farm")?;
            bytes[FARM_STATE_DELEGATED_OFFSET] = 0;
            set_account_data_bytes(account, bytes);
            Ok(())
        })
        .unwrap();
    assert!(validate_evidence(&bad_farm_delegated_btc, &summary, &manifest, &expected).is_err());
    let bad_farm_num_reward = capture_with_mutated_account(&capture, USDC_FARM_STATE, |account| {
        let mut bytes = decode_base64_account(account, "farm")?;
        bytes[FARM_STATE_NUM_REWARD_TOKENS_OFFSET] ^= 0x01;
        set_account_data_bytes(account, bytes);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_farm_num_reward, &summary, &manifest, &expected).is_err());
    let bad_farm_7232_not_delegated =
        capture_with_mutated_account(&capture, DEBT_FARM_STATE, |account| {
            let mut bytes = decode_base64_account(account, "farm")?;
            bytes[FARM_STATE_NUM_REWARD_TOKENS_OFFSET] = 1;
            set_account_data_bytes(account, bytes);
            Ok(())
        })
        .unwrap();
    assert!(
        validate_evidence(&bad_farm_7232_not_delegated, &summary, &manifest, &expected).is_err()
    );
    let bad_farm_num_users = capture_with_mutated_account(&capture, USDC_FARM_STATE, |account| {
        let mut bytes = decode_base64_account(account, "farm")?;
        bytes[FARM_STATE_NUM_USERS_OFFSET] ^= 0x01;
        set_account_data_bytes(account, bytes);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_farm_num_users, &summary, &manifest, &expected).is_err());
    let bad_farm_time_unit = capture_with_mutated_account(&capture, USDC_FARM_STATE, |account| {
        let mut bytes = decode_base64_account(account, "farm")?;
        bytes[FARM_STATE_TIME_UNIT_OFFSET] = 2;
        set_account_data_bytes(account, bytes);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_farm_time_unit, &summary, &manifest, &expected).is_err());
    let bad_farm_frozen = capture_with_mutated_account(&capture, USDC_FARM_STATE, |account| {
        let mut bytes = decode_base64_account(account, "farm")?;
        bytes[FARM_STATE_FROZEN_OFFSET] = 1;
        set_account_data_bytes(account, bytes);
        Ok(())
    })
    .unwrap();
    assert!(validate_evidence(&bad_farm_frozen, &summary, &manifest, &expected).is_err());

    // ------------------------------ positive evidence ------------------------------
    validate_raw_file_bytes(&manifest, &capture_bytes, &summary_bytes).expect("original files");
    validate_evidence(&capture, &summary, &manifest, &expected).expect("T40 evidence");

    // Explicit headline facts.
    assert_eq!(manifest["source"]["secretMaterial"], false);
    assert_eq!(manifest["gma"]["nullCount"], 0);
    assert_eq!(manifest["gma"]["allNonNull"], true);
    assert_eq!(manifest["gma"]["requestAddressCount"], 24);
    assert_eq!(manifest["gma"]["responseValueCount"], 24);
    assert_eq!(manifest["slots"]["S"], 486_184_375);
    assert_eq!(manifest["slots"]["F"], 486_184_375);
    assert_eq!(manifest["slots"]["B"], 486_184_378);
    assert_eq!(manifest["slots"]["BgeF"], true);
    assert_eq!(expected["staleBits"]["pattern"], "111");
    assert_eq!(
        expected["obligation"]["firstBorrow"]["borrowerAmountSf"],
        "1511607529512508577549771"
    );
    assert_eq!(
        expected["obligation"]["firstBorrow"]["borrowerAmountSfLow64"],
        "7533136453079928267"
    );
    assert_eq!(expected["priceStatusAndSlots"]["usdc"]["slotDeltaFromB"], 0);
    assert_eq!(expected["priceStatusAndSlots"]["usdc"]["priceStatus"], 0);
    assert_eq!(
        expected["priceStatusAndSlots"]["cbbtc"]["slotDeltaFromB"],
        1663
    );
    assert_eq!(expected["priceStatusAndSlots"]["cbbtc"]["priceStatus"], 63);
    assert_eq!(expected["scopePriceDecisions"].as_array().unwrap().len(), 4);
    assert_eq!(expected["interest"]["obligationAgeSecondsAtB"], 1_844_712);
    assert_eq!(expected["interest"]["obligationSlotAgeAtB"], 8_561_822);
    assert_eq!(
        expected["farm"]["usdcUserState"]["address"],
        USDC_USER_STATE
    );
    assert_eq!(expected["farm"]["usdcUserState"]["bump"], 254);
    assert_eq!(expected["farm"]["usdcUserState"]["delegatedByte"], 1);
    assert_eq!(
        expected["farm"]["usdcUserState"]["activeStake"],
        "1091015138"
    );
    assert_eq!(expected["farm"]["usdcFarmState"]["delegated"], true);
    assert_eq!(expected["farm"]["usdcFarmState"]["delegatedByte"], 1);
    assert_eq!(expected["farm"]["cbBtcFarmState"]["delegated"], true);
    assert_eq!(expected["farm"]["cbBtcFarmState"]["delegatedByte"], 1);
    assert_eq!(
        expected["farm"]["usdcFarmState"]["layout"]["delegatedOffset"],
        7362
    );
    assert_eq!(
        expected["farm"]["cbBtcFarmState"]["layout"]["delegatedOffset"],
        7362
    );
    assert_eq!(
        expected["farm"]["usdcFarmState"]["layout"]["numRewardTokensOffset"],
        7232
    );
    assert_eq!(expected["farm"]["cbBtcFarmState"]["numRewardTokens"], "0");
    assert_eq!(expected["farm"]["usdcFarmState"]["numRewardTokens"], "1");
    assert_eq!(expected["farm"]["cbBtcFarmState"]["numUsers"], "9707");
    assert_eq!(expected["farm"]["usdcFarmState"]["numUsers"], "154621");
    assert_eq!(
        expected["farm"]["usdcUserState"]["layout"]["delegatedOffset"],
        80
    );
    assert_eq!(
        expected["farm"]["usdcFarmState"]["totalStakedAmount"],
        "42700903494541"
    );
    assert_eq!(
        expected["farm"]["cbBtcFarmState"]["totalStakedAmount"],
        "63195860310"
    );
    assert_eq!(
        expected["farm"]["usdcFarmState"]["totalActiveStakeScaled"],
        "42700903494541"
    );
    assert_eq!(
        expected["farm"]["cbBtcFarmState"]["totalActiveStakeScaled"],
        "63195860310"
    );
    assert!(
        expected["farm"]["layoutSource"]
            .as_str()
            .unwrap()
            .contains("c2141a40216cfa6f4ca2d272fed351d0b0a0b981")
    );
}
