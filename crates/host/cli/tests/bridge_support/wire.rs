#![allow(dead_code)]
use base64::Engine as _;
use serde_json::Value;
use uniclaviger_data::write::SignatureBytes;

pub fn base64_decode(text: &str) -> Vec<u8> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(text)
        .expect("base64 payload")
}

pub fn base64_encode(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub fn hex_decode(text: &str) -> Vec<u8> {
    let raw = text.strip_prefix("0x").unwrap_or(text);
    assert!(raw.len() % 2 == 0, "hex payload must be even length");
    (0..raw.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&raw[index..index + 2], 16).expect("hex byte"))
        .collect()
}

pub fn first_solana_signature(bytes: &[u8]) -> SignatureBytes {
    let mut offset = 0usize;
    let mut count = 0usize;
    for index in 0..3 {
        let byte = bytes[offset];
        offset += 1;
        count |= usize::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            break;
        }
    }
    assert!(
        count >= 1 && bytes.len() >= offset + 64,
        "signed transaction has a signature"
    );
    let mut signature = [0u8; 64];
    signature.copy_from_slice(&bytes[offset..offset + 64]);
    SignatureBytes::from_bytes(signature)
}

pub fn request_method(body: &str) -> (String, Value) {
    let value: Value = serde_json::from_str(body).expect("json rpc body");
    (
        value["method"].as_str().unwrap_or("").to_string(),
        value["params"].clone(),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimulateEnvelopeSummary {
    pub version: &'static str,
    pub signature_count: usize,
    pub required_signatures: u8,
    pub key_count: usize,
    pub instruction_count: usize,
}

fn read_shortvec(bytes: &[u8], offset: &mut usize) -> Result<usize, String> {
    let mut value = 0usize;
    for index in 0..3 {
        let byte = *bytes
            .get(*offset)
            .ok_or_else(|| "truncated compact-u16".to_string())?;
        *offset += 1;
        value |= usize::from(byte & 0x7f) << (7 * index);
        if byte & 0x80 == 0 {
            if index > 0 && byte == 0 {
                return Err("non-canonical compact-u16".to_string());
            }
            return Ok(value);
        }
    }
    Err("invalid compact-u16".to_string())
}

/// Independent Solana simulateTransaction request validator for the scripted
/// RPC transport: parses compact-u16 signature count + zero placeholders +
/// legacy/v0 message + every instruction and rejects malformed envelopes the
/// way the real Solana RPC sanitizer does.
pub fn validate_simulate_envelope(params: &Value) -> Result<SimulateEnvelopeSummary, String> {
    let text = params
        .get(0)
        .and_then(Value::as_str)
        .ok_or_else(|| "missing base64 transaction".to_string())?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|_| "base64 transaction is invalid".to_string())?;
    if bytes.is_empty() || bytes.len() > 1_232 {
        return Err("transaction size is out of range".to_string());
    }
    let mut offset = 0usize;
    let signature_count = read_shortvec(&bytes, &mut offset)?;
    if signature_count == 0 || signature_count > 255 {
        return Err("signature count is invalid".to_string());
    }
    let signatures_end = offset
        .checked_add(signature_count * 64)
        .ok_or_else(|| "signature bytes overflow".to_string())?;
    if signatures_end >= bytes.len() {
        return Err("missing transaction message".to_string());
    }
    for signature in bytes[offset..signatures_end].chunks_exact(64) {
        if signature.iter().any(|byte| *byte != 0) {
            return Err("simulate placeholder signature must be zero".to_string());
        }
    }
    offset = signatures_end;
    let message = &bytes[offset..];
    let (version, header_offset) = if message[0] & 0x80 == 0 {
        ("legacy", 0usize)
    } else if message[0] == 0x80 {
        ("v0", 1usize)
    } else {
        return Err("unsupported message version".to_string());
    };
    if message.len() < header_offset + 3 {
        return Err("truncated message header".to_string());
    }
    let required_signatures = message[header_offset];
    let readonly_signed = message[header_offset + 1];
    let readonly_unsigned = message[header_offset + 2];
    if required_signatures == 0 {
        return Err("message requires zero signers".to_string());
    }
    if usize::from(required_signatures) != signature_count {
        return Err(format!(
            "signature count {signature_count} does not match message required signers {required_signatures}"
        ));
    }
    if readonly_signed >= required_signatures {
        return Err("invalid readonly signed account count".to_string());
    }
    let mut cursor = header_offset + 3;
    let key_count = read_shortvec(message, &mut cursor)?;
    if key_count == 0 || key_count > 256 {
        return Err("message account key count is invalid".to_string());
    }
    if usize::from(required_signatures) + usize::from(readonly_unsigned) > key_count {
        return Err("header account counts exceed key count".to_string());
    }
    let keys_end = cursor
        .checked_add(key_count * 32)
        .ok_or_else(|| "account keys overflow".to_string())?;
    if keys_end + 32 > message.len() {
        return Err("truncated account keys or blockhash".to_string());
    }
    cursor = keys_end + 32;
    let instruction_count = read_shortvec(message, &mut cursor)?;
    if instruction_count == 0 || instruction_count > 256 {
        return Err("instruction count is invalid".to_string());
    }
    let mut max_account_index = key_count;
    let mut instructions = Vec::with_capacity(instruction_count);
    for _ in 0..instruction_count {
        let program_index = *message
            .get(cursor)
            .ok_or_else(|| "truncated program index".to_string())?;
        cursor += 1;
        if usize::from(program_index) >= key_count {
            return Err("program index is out of range".to_string());
        }
        let accounts_len = read_shortvec(message, &mut cursor)?;
        let accounts_end = cursor
            .checked_add(accounts_len)
            .ok_or_else(|| "instruction accounts overflow".to_string())?;
        let accounts = message
            .get(cursor..accounts_end)
            .ok_or_else(|| "truncated instruction accounts".to_string())?;
        cursor = accounts_end;
        let data_len = read_shortvec(message, &mut cursor)?;
        let data_end = cursor
            .checked_add(data_len)
            .ok_or_else(|| "instruction data overflow".to_string())?;
        if data_end > message.len() {
            return Err("truncated instruction data".to_string());
        }
        cursor = data_end;
        instructions.push((program_index, accounts.to_vec()));
    }
    if version == "v0" {
        let lookup_count = read_shortvec(message, &mut cursor)?;
        for _ in 0..lookup_count {
            cursor = cursor
                .checked_add(32)
                .ok_or_else(|| "lookup overflow".to_string())?;
            if cursor > message.len() {
                return Err("truncated lookup table account key".to_string());
            }
            let writable_len = read_shortvec(message, &mut cursor)?;
            let writable_end = cursor
                .checked_add(writable_len)
                .ok_or_else(|| "lookup writable overflow".to_string())?;
            if writable_end > message.len() {
                return Err("truncated lookup writable indexes".to_string());
            }
            cursor = writable_end;
            let readonly_len = read_shortvec(message, &mut cursor)?;
            let readonly_end = cursor
                .checked_add(readonly_len)
                .ok_or_else(|| "lookup readonly overflow".to_string())?;
            if readonly_end > message.len() {
                return Err("truncated lookup readonly indexes".to_string());
            }
            cursor = readonly_end;
            max_account_index = max_account_index
                .checked_add(writable_len + readonly_len)
                .ok_or_else(|| "lookup account overflow".to_string())?;
        }
    }
    if cursor != message.len() {
        return Err("trailing bytes after message".to_string());
    }
    if max_account_index > 256 {
        return Err("too many total accounts".to_string());
    }
    for (_, accounts) in &instructions {
        if accounts
            .iter()
            .any(|index| usize::from(*index) >= max_account_index)
        {
            return Err("instruction account index is out of range".to_string());
        }
    }
    Ok(SimulateEnvelopeSummary {
        version,
        signature_count,
        required_signatures,
        key_count,
        instruction_count,
    })
}
