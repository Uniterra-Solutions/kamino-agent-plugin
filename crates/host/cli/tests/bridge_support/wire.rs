#![allow(dead_code)]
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
