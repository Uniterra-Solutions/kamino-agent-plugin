//! Keccak-256 and EIP-1559 EVM transaction encoding/decoding.
//!
//! Transactions are typed EIP-2718 type `0x02` payloads. Unsigned encoding is
//! `0x02 || rlp([chainId, nonce, maxPriorityFeePerGas, maxFeePerGas, gasLimit,
//! to, value, data, accessList])`; the signing digest is its Keccak-256 hash.
//! Signed encoding appends `[yParity, r, s]`, where a 65-byte signer signature
//! `r||s||v` with Ethereum `v` 27/28 maps to `yParity = v - 27`.
//!
//! Decoding is strict and independently invertible: canonical RLP only, no
//! trailing bytes, no leading-zero integers, bounded field widths, approved
//! chain ids only and exact signature reconstruction.

use sha3::{Digest, Keccak256};
use uniclaviger_data::bridge::{BridgeChain, EvmAddress, EvmTransactionHash};
use uniclaviger_kernel::machine;

use crate::calldata::{EvmCall, validate_call_parts};
use crate::nonce_gas::{EvmFeeBound, EvmFeeQuote};
use crate::{EvmError, EvmProfile};

const TRANSACTION_TYPE_EIP1559: u8 = 0x02;
const MAX_TRANSACTION_BYTES: usize = 64 * 1024;
const MAX_CALLDATA_BYTES: usize = 4 * 1024 * 1024;
const MAX_ACCESS_LIST_ENTRIES: usize = 64;
const MAX_STORAGE_KEYS_PER_ENTRY: usize = 64;

/// One EIP-1559 access-list entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessListEntry {
    address: EvmAddress,
    storage_keys: Vec<[u8; 32]>,
}

impl AccessListEntry {
    pub fn new(address: EvmAddress, storage_keys: Vec<[u8; 32]>) -> Result<Self, EvmError> {
        if storage_keys.len() > MAX_STORAGE_KEYS_PER_ENTRY {
            return Err(EvmError::InvalidRequest);
        }
        Ok(Self {
            address,
            storage_keys,
        })
    }

    pub fn address(&self) -> &EvmAddress {
        &self.address
    }

    pub fn storage_keys(&self) -> &[[u8; 32]] {
        &self.storage_keys
    }
}

/// Checked EIP-1559 transaction fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvmTransaction {
    chain: BridgeChain,
    nonce: u64,
    max_priority_fee_per_gas: u128,
    max_fee_per_gas: u128,
    gas_limit: u64,
    to: EvmAddress,
    value: u128,
    data: Vec<u8>,
    access_list: Vec<AccessListEntry>,
}

fn chain_id_for(chain: BridgeChain) -> Result<u64, EvmError> {
    match chain {
        BridgeChain::EthereumMainnet => Ok(uniclaviger_data::bridge::EVM_CHAIN_ID_ETHEREUM),
        BridgeChain::ArbitrumOne => Ok(uniclaviger_data::bridge::EVM_CHAIN_ID_ARBITRUM),
        BridgeChain::SolanaMainnetBeta => Err(EvmError::UnsupportedNetwork),
    }
}

fn chain_for_id(chain_id: u64) -> Result<BridgeChain, EvmError> {
    match chain_id {
        uniclaviger_data::bridge::EVM_CHAIN_ID_ETHEREUM => Ok(BridgeChain::EthereumMainnet),
        uniclaviger_data::bridge::EVM_CHAIN_ID_ARBITRUM => Ok(BridgeChain::ArbitrumOne),
        _ => Err(EvmError::UnsupportedNetwork),
    }
}

impl EvmTransaction {
    /// Build a transaction for one fixed bridge call.
    fn from_quote(
        chain: BridgeChain,
        nonce: u64,
        fee: &EvmFeeQuote,
        gas_limit: u64,
        call: &EvmCall,
        access_list: Vec<AccessListEntry>,
    ) -> Result<Self, EvmError> {
        chain_id_for(chain)?;
        Self::build(
            chain,
            nonce,
            fee.max_priority_fee_per_gas(),
            fee.max_fee_per_gas(),
            gas_limit,
            call.to().clone(),
            call.value(),
            call.data().to_vec(),
            access_list,
        )
    }

    /// Build a transaction from a checked fee bound.
    fn from_fee_bound(
        chain: BridgeChain,
        nonce: u64,
        bound: &EvmFeeBound,
        call: &EvmCall,
        access_list: Vec<AccessListEntry>,
    ) -> Result<Self, EvmError> {
        chain_id_for(chain)?;
        Self::build(
            chain,
            nonce,
            bound.max_priority_fee_per_gas(),
            bound.max_fee_per_gas(),
            bound.gas_limit(),
            call.to().clone(),
            call.value(),
            call.data().to_vec(),
            access_list,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        chain: BridgeChain,
        nonce: u64,
        max_priority_fee_per_gas: u128,
        max_fee_per_gas: u128,
        gas_limit: u64,
        to: EvmAddress,
        value: u128,
        data: Vec<u8>,
        access_list: Vec<AccessListEntry>,
    ) -> Result<Self, EvmError> {
        if gas_limit == 0
            || max_fee_per_gas == 0
            || max_priority_fee_per_gas > max_fee_per_gas
            || data.is_empty()
            || data.len() > MAX_CALLDATA_BYTES
            || access_list.len() > MAX_ACCESS_LIST_ENTRIES
        {
            return Err(EvmError::InvalidRequest);
        }
        Ok(Self {
            chain,
            nonce,
            max_priority_fee_per_gas,
            max_fee_per_gas,
            gas_limit,
            to,
            value,
            data,
            access_list,
        })
    }

    pub fn chain(&self) -> BridgeChain {
        self.chain
    }

    pub fn chain_id(&self) -> u64 {
        match self.chain {
            BridgeChain::EthereumMainnet => uniclaviger_data::bridge::EVM_CHAIN_ID_ETHEREUM,
            BridgeChain::ArbitrumOne => uniclaviger_data::bridge::EVM_CHAIN_ID_ARBITRUM,
            BridgeChain::SolanaMainnetBeta => unreachable!("EVM transaction chain is checked"),
        }
    }

    pub fn nonce(&self) -> u64 {
        self.nonce
    }

    pub fn max_priority_fee_per_gas(&self) -> u128 {
        self.max_priority_fee_per_gas
    }

    pub fn max_fee_per_gas(&self) -> u128 {
        self.max_fee_per_gas
    }

    pub fn gas_limit(&self) -> u64 {
        self.gas_limit
    }

    pub fn to(&self) -> &EvmAddress {
        &self.to
    }

    pub fn value(&self) -> u128 {
        self.value
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn access_list(&self) -> &[AccessListEntry] {
        &self.access_list
    }
}

/// Result of strict transaction decoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodedEvmTransaction {
    Unsigned(EvmTransaction),
    Signed {
        transaction: EvmTransaction,
        signature: [u8; 65],
    },
}

/// Keccak-256 hash.
pub fn keccak256(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Keccak256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut output = [0u8; 32];
    output.copy_from_slice(&digest);
    output
}

/// Keccak-256 as `0x`-prefixed lowercase hex.
pub fn keccak256_hex(bytes: &[u8]) -> String {
    encode_hex_prefixed(&keccak256(bytes))
}

pub(crate) fn encode_hex_prefixed(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(2 + bytes.len() * 2);
    output.push_str("0x");
    for byte in bytes {
        output.push(DIGITS[(byte >> 4) as usize] as char);
        output.push(DIGITS[(byte & 0x0f) as usize] as char);
    }
    output
}

pub(crate) fn parse_hex_quantity_u64(text: &str) -> Result<u64, EvmError> {
    parse_hex_quantity_u128(text)?
        .try_into()
        .map_err(|_| EvmError::MalformedResponse)
}

pub(crate) fn parse_hex_quantity_u128(text: &str) -> Result<u128, EvmError> {
    let hex = text.strip_prefix("0x").ok_or(EvmError::MalformedResponse)?;
    if hex.is_empty() || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(EvmError::MalformedResponse);
    }
    if hex.len() > 1 && hex.starts_with('0') {
        return Err(EvmError::MalformedResponse);
    }
    u128::from_str_radix(hex, 16).map_err(|_| EvmError::MalformedResponse)
}

pub(crate) fn decode_hex_data(text: &str) -> Result<Vec<u8>, EvmError> {
    let hex = text.strip_prefix("0x").ok_or(EvmError::MalformedResponse)?;
    if hex.len() % 2 != 0 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(EvmError::MalformedResponse);
    }
    let mut output = Vec::with_capacity(hex.len() / 2);
    let bytes = hex.as_bytes();
    for pair in bytes.chunks_exact(2) {
        let high = hex_nibble(pair[0])?;
        let low = hex_nibble(pair[1])?;
        output.push((high << 4) | low);
    }
    Ok(output)
}

fn hex_nibble(byte: u8) -> Result<u8, EvmError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(EvmError::MalformedResponse),
    }
}

fn minimal_int_bytes(mut value: [u8; 16], length: usize) -> Vec<u8> {
    let mut bytes: &mut [u8] = &mut value[..length];
    while bytes.first() == Some(&0) {
        bytes = &mut bytes[1..];
    }
    bytes.to_vec()
}

fn u128_bytes(value: u128) -> Vec<u8> {
    if value == 0 {
        return Vec::new();
    }
    let bytes = value.to_be_bytes();
    minimal_int_bytes(bytes, 16)
}

fn u64_bytes(value: u64) -> Vec<u8> {
    if value == 0 {
        return Vec::new();
    }
    let bytes = value.to_be_bytes();
    let start = bytes.iter().position(|byte| *byte != 0).unwrap_or(8);
    bytes[start..].to_vec()
}

fn encode_unsigned_fields(tx: &EvmTransaction) -> Vec<Vec<u8>> {
    let access_list = tx
        .access_list
        .iter()
        .map(|entry| {
            let keys = entry
                .storage_keys
                .iter()
                .map(|key| rlp_encode_bytes(key))
                .collect::<Vec<_>>()
                .concat();
            let entry_payload = [
                rlp_encode_bytes(&entry.address.bytes()),
                rlp_encode_list(&keys),
            ]
            .concat();
            rlp_encode_list(&entry_payload)
        })
        .collect::<Vec<_>>()
        .concat();
    vec![
        rlp_encode_bytes(&u64_bytes(tx.chain_id())),
        rlp_encode_bytes(&u64_bytes(tx.nonce)),
        rlp_encode_bytes(&u128_bytes(tx.max_priority_fee_per_gas)),
        rlp_encode_bytes(&u128_bytes(tx.max_fee_per_gas)),
        rlp_encode_bytes(&u64_bytes(tx.gas_limit)),
        rlp_encode_bytes(&tx.to.bytes()),
        rlp_encode_bytes(&u128_bytes(tx.value)),
        rlp_encode_bytes(&tx.data),
        rlp_encode_list(&access_list),
    ]
}

/// Encode the unsigned EIP-1559 payload used as signing preimage.
fn encode_unsigned_transaction(tx: &EvmTransaction) -> Vec<u8> {
    let fields = encode_unsigned_fields(tx);
    let payload = fields.concat();
    let mut output = Vec::with_capacity(1 + payload.len() + 8);
    output.push(TRANSACTION_TYPE_EIP1559);
    output.extend_from_slice(&rlp_encode_list(&payload));
    output
}

/// Keccak-256 of the unsigned EIP-1559 payload.
fn signing_digest(tx: &EvmTransaction) -> [u8; 32] {
    keccak256(&encode_unsigned_transaction(tx))
}

/// Encode one signed EIP-1559 transaction from a 65-byte `r||s||v` signature
/// with Ethereum `v` 27/28.
fn encode_signed_transaction(
    tx: &EvmTransaction,
    signature: &[u8; 65],
) -> Result<Vec<u8>, EvmError> {
    let (r, s, parity) = parse_signature(signature)?;
    let mut fields = encode_unsigned_fields(tx);
    let parity_bytes: &[u8] = if parity == 0 { &[] } else { &[parity] };
    fields.push(rlp_encode_bytes(parity_bytes));
    fields.push(rlp_encode_bytes(&trim_leading_zeros(&r)));
    fields.push(rlp_encode_bytes(&trim_leading_zeros(&s)));
    let payload = fields.concat();
    let mut output = Vec::with_capacity(1 + payload.len() + 8);
    output.push(TRANSACTION_TYPE_EIP1559);
    output.extend_from_slice(&rlp_encode_list(&payload));
    Ok(output)
}

fn parse_signature(signature: &[u8; 65]) -> Result<([u8; 32], [u8; 32], u8), EvmError> {
    let mut r = [0u8; 32];
    let mut s = [0u8; 32];
    r.copy_from_slice(&signature[..32]);
    s.copy_from_slice(&signature[32..64]);
    if r.iter().all(|byte| *byte == 0) || s.iter().all(|byte| *byte == 0) {
        return Err(EvmError::InvalidSignature);
    }
    let parity = match signature[64] {
        27 => 0u8,
        28 => 1u8,
        _ => return Err(EvmError::InvalidSignature),
    };
    Ok((r, s, parity))
}

fn trim_leading_zeros(bytes: &[u8; 32]) -> Vec<u8> {
    let start = bytes.iter().position(|byte| *byte != 0).unwrap_or(32);
    bytes[start..].to_vec()
}

fn rlp_encode_bytes(bytes: &[u8]) -> Vec<u8> {
    if bytes.len() == 1 && bytes[0] < 0x80 {
        return vec![bytes[0]];
    }
    let mut output = Vec::with_capacity(bytes.len() + 9);
    write_length_prefix(&mut output, bytes.len(), 0x80, 0xb7);
    output.extend_from_slice(bytes);
    output
}

fn rlp_encode_list(payload: &[u8]) -> Vec<u8> {
    let mut output = Vec::with_capacity(payload.len() + 9);
    write_length_prefix(&mut output, payload.len(), 0xc0, 0xf7);
    output.extend_from_slice(payload);
    output
}

fn write_length_prefix(output: &mut Vec<u8>, length: usize, short_base: u8, long_base: u8) {
    if length <= 55 {
        output.push(short_base + length as u8);
        return;
    }
    let length_bytes = usize_be_bytes(length);
    output.push(long_base + length_bytes.len() as u8);
    output.extend_from_slice(&length_bytes);
}

fn usize_be_bytes(value: usize) -> Vec<u8> {
    let bytes = (value as u64).to_be_bytes();
    let start = bytes.iter().position(|byte| *byte != 0).unwrap_or(8);
    bytes[start..].to_vec()
}

#[derive(Debug, Clone, Copy)]
enum RlpItem<'a> {
    Bytes(&'a [u8]),
    List(&'a [u8]),
}

fn decode_rlp_item(input: &[u8]) -> Result<(RlpItem<'_>, usize), EvmError> {
    let Some(&prefix) = input.first() else {
        return Err(EvmError::DecodeFailed);
    };
    if prefix < 0x80 {
        return Ok((RlpItem::Bytes(&input[..1]), 1));
    }
    if prefix <= 0xb7 {
        let length = usize::from(prefix - 0x80);
        let end = 1usize.checked_add(length).ok_or(EvmError::DecodeFailed)?;
        if end > input.len() {
            return Err(EvmError::DecodeFailed);
        }
        let payload = &input[1..end];
        if length == 1 && payload[0] < 0x80 {
            return Err(EvmError::DecodeFailed);
        }
        return Ok((RlpItem::Bytes(payload), end));
    }
    if prefix <= 0xbf {
        let (length, header) = decode_long_length(input, prefix - 0xb7)?;
        let end = header.checked_add(length).ok_or(EvmError::DecodeFailed)?;
        if end > input.len() || length <= 55 {
            return Err(EvmError::DecodeFailed);
        }
        return Ok((RlpItem::Bytes(&input[header..end]), end));
    }
    if prefix <= 0xf7 {
        let length = usize::from(prefix - 0xc0);
        let end = 1usize.checked_add(length).ok_or(EvmError::DecodeFailed)?;
        if end > input.len() {
            return Err(EvmError::DecodeFailed);
        }
        return Ok((RlpItem::List(&input[1..end]), end));
    }
    let (length, header) = decode_long_length(input, prefix - 0xf7)?;
    let end = header.checked_add(length).ok_or(EvmError::DecodeFailed)?;
    if end > input.len() || length <= 55 {
        return Err(EvmError::DecodeFailed);
    }
    Ok((RlpItem::List(&input[header..end]), end))
}

fn decode_long_length(input: &[u8], length_of_length: u8) -> Result<(usize, usize), EvmError> {
    let length_of_length = usize::from(length_of_length);
    if length_of_length == 0 || length_of_length > 8 {
        return Err(EvmError::DecodeFailed);
    }
    let end = 1usize
        .checked_add(length_of_length)
        .ok_or(EvmError::DecodeFailed)?;
    let bytes = input.get(1..end).ok_or(EvmError::DecodeFailed)?;
    if bytes.first() == Some(&0) {
        return Err(EvmError::DecodeFailed);
    }
    let mut value: usize = 0;
    for byte in bytes {
        value = value
            .checked_mul(256)
            .and_then(|current| current.checked_add(usize::from(*byte)))
            .ok_or(EvmError::DecodeFailed)?;
    }
    Ok((value, end))
}

fn decode_list_items(payload: &[u8]) -> Result<Vec<RlpItem<'_>>, EvmError> {
    let mut items = Vec::new();
    let mut offset = 0usize;
    while offset < payload.len() {
        let (item, consumed) = decode_rlp_item(&payload[offset..])?;
        offset = offset.checked_add(consumed).ok_or(EvmError::DecodeFailed)?;
        items.push(item);
    }
    if offset != payload.len() {
        return Err(EvmError::DecodeFailed);
    }
    Ok(items)
}

fn item_bytes<'a>(item: RlpItem<'a>) -> Result<&'a [u8], EvmError> {
    match item {
        RlpItem::Bytes(bytes) => Ok(bytes),
        RlpItem::List(_) => Err(EvmError::DecodeFailed),
    }
}

fn item_list<'a>(item: RlpItem<'a>) -> Result<&'a [u8], EvmError> {
    match item {
        RlpItem::List(payload) => Ok(payload),
        RlpItem::Bytes(_) => Err(EvmError::DecodeFailed),
    }
}

fn bytes_to_u128(bytes: &[u8]) -> Result<u128, EvmError> {
    if bytes.len() > 16 || bytes.first() == Some(&0) {
        return Err(EvmError::DecodeFailed);
    }
    let mut value = 0u128;
    for byte in bytes {
        value = (value << 8) | u128::from(*byte);
    }
    Ok(value)
}

fn bytes_to_u64(bytes: &[u8]) -> Result<u64, EvmError> {
    let value = bytes_to_u128(bytes)?;
    value.try_into().map_err(|_| EvmError::DecodeFailed)
}

fn bytes_to_signature_scalar(bytes: &[u8]) -> Result<[u8; 32], EvmError> {
    if bytes.is_empty() || bytes.len() > 32 || bytes.first() == Some(&0) {
        return Err(EvmError::DecodeFailed);
    }
    let mut scalar = [0u8; 32];
    scalar[32 - bytes.len()..].copy_from_slice(bytes);
    Ok(scalar)
}

fn decode_access_list(payload: &[u8]) -> Result<Vec<AccessListEntry>, EvmError> {
    let entries = decode_list_items(payload)?;
    if entries.len() > MAX_ACCESS_LIST_ENTRIES {
        return Err(EvmError::DecodeFailed);
    }
    let mut output = Vec::with_capacity(entries.len());
    for entry in entries {
        let entry_payload = item_list(entry)?;
        let fields = decode_list_items(entry_payload)?;
        if fields.len() != 2 {
            return Err(EvmError::DecodeFailed);
        }
        let address_bytes = item_bytes(fields[0])?;
        if address_bytes.len() != 20 {
            return Err(EvmError::DecodeFailed);
        }
        let mut address = [0u8; 20];
        address.copy_from_slice(address_bytes);
        let address = EvmAddress::from_bytes(address).map_err(|_| EvmError::DecodeFailed)?;
        let keys_payload = item_list(fields[1])?;
        let keys = decode_list_items(keys_payload)?;
        if keys.len() > MAX_STORAGE_KEYS_PER_ENTRY {
            return Err(EvmError::DecodeFailed);
        }
        let mut storage_keys = Vec::with_capacity(keys.len());
        for key in keys {
            let key_bytes = item_bytes(key)?;
            if key_bytes.len() != 32 {
                return Err(EvmError::DecodeFailed);
            }
            let mut key = [0u8; 32];
            key.copy_from_slice(key_bytes);
            storage_keys.push(key);
        }
        output.push(AccessListEntry::new(address, storage_keys)?);
    }
    Ok(output)
}

fn decode_common_fields(items: &[RlpItem<'_>]) -> Result<EvmTransaction, EvmError> {
    let chain_id = bytes_to_u64(item_bytes(items[0])?)?;
    let chain = chain_for_id(chain_id)?;
    let nonce = bytes_to_u64(item_bytes(items[1])?)?;
    let max_priority_fee_per_gas = bytes_to_u128(item_bytes(items[2])?)?;
    let max_fee_per_gas = bytes_to_u128(item_bytes(items[3])?)?;
    let gas_limit = bytes_to_u64(item_bytes(items[4])?)?;
    let to_bytes = item_bytes(items[5])?;
    if to_bytes.len() != 20 {
        return Err(EvmError::DecodeFailed);
    }
    let mut to_array = [0u8; 20];
    to_array.copy_from_slice(to_bytes);
    let to = EvmAddress::from_bytes(to_array).map_err(|_| EvmError::DecodeFailed)?;
    let value = bytes_to_u128(item_bytes(items[6])?)?;
    let data = item_bytes(items[7])?.to_vec();
    let access_list = decode_access_list(item_list(items[8])?)?;
    if gas_limit == 0
        || max_fee_per_gas == 0
        || max_priority_fee_per_gas > max_fee_per_gas
        || data.is_empty()
        || data.len() > MAX_CALLDATA_BYTES
    {
        return Err(EvmError::DecodeFailed);
    }
    Ok(EvmTransaction {
        chain,
        nonce,
        max_priority_fee_per_gas,
        max_fee_per_gas,
        gas_limit,
        to,
        value,
        data,
        access_list,
    })
}

/// Strictly decode an unsigned or signed type-2 EIP-1559 transaction.
fn decode_transaction(bytes: &[u8]) -> Result<DecodedEvmTransaction, EvmError> {
    if bytes.is_empty() || bytes.len() > MAX_TRANSACTION_BYTES {
        return Err(EvmError::DecodeFailed);
    }
    if bytes[0] != TRANSACTION_TYPE_EIP1559 {
        return Err(EvmError::DecodeFailed);
    }
    let (top, consumed) = decode_rlp_item(&bytes[1..])?;
    if consumed != bytes.len() - 1 {
        return Err(EvmError::DecodeFailed);
    }
    let payload = item_list(top)?;
    let items = decode_list_items(payload)?;
    match items.len() {
        9 => Ok(DecodedEvmTransaction::Unsigned(decode_common_fields(
            &items,
        )?)),
        12 => {
            let transaction = decode_common_fields(&items)?;
            let parity_bytes = item_bytes(items[9])?;
            let parity = match parity_bytes {
                [] => 0u8,
                [1] => 1u8,
                _ => return Err(EvmError::DecodeFailed),
            };
            let r = bytes_to_signature_scalar(item_bytes(items[10])?)?;
            let s = bytes_to_signature_scalar(item_bytes(items[11])?)?;
            let mut signature = [0u8; 65];
            signature[..32].copy_from_slice(&r);
            signature[32..64].copy_from_slice(&s);
            signature[64] = 27 + parity;
            Ok(DecodedEvmTransaction::Signed {
                transaction,
                signature,
            })
        }
        _ => Err(EvmError::DecodeFailed),
    }
}

/// Decode one signed transaction and require it to match the profile chain and
/// one of the fixed allowed bridge calls before broadcast.
fn validate_signed_transaction_for_profile(
    profile: &EvmProfile,
    bytes: &[u8],
) -> Result<(EvmTransaction, [u8; 65]), EvmError> {
    match decode_transaction(bytes)? {
        DecodedEvmTransaction::Unsigned(_) => Err(EvmError::InvalidSignature),
        DecodedEvmTransaction::Signed {
            transaction,
            signature,
        } => {
            if transaction.chain() != profile.chain()
                || transaction.chain_id() != profile.chain_id()
            {
                return Err(EvmError::ProfileMismatch);
            }
            validate_call_parts(
                profile,
                transaction.to(),
                transaction.data(),
                transaction.value(),
            )?;
            Ok((transaction, signature))
        }
    }
}

/// Keccak-256 hash of one strictly decoded signed transaction payload.
fn transaction_hash(signed_bytes: &[u8]) -> Result<EvmTransactionHash, EvmError> {
    match decode_transaction(signed_bytes)? {
        DecodedEvmTransaction::Unsigned(_) => Err(EvmError::InvalidSignature),
        DecodedEvmTransaction::Signed { .. } => {
            EvmTransactionHash::from_bytes(keccak256(signed_bytes))
                .map_err(|_| EvmError::DecodeFailed)
        }
    }
}


/// EncodeTransaction operation input: build and encode one unsigned EIP-1559
/// transaction from a checked fee quote or fee bound, or encode one signed
/// transaction from an existing checked transaction and 65-byte signature.
#[derive(Debug, Clone)]
pub enum EncodeTransactionInput<'a> {
    Quote {
        chain: BridgeChain,
        nonce: u64,
        fee: &'a EvmFeeQuote,
        gas_limit: u64,
        call: &'a EvmCall,
        access_list: Vec<AccessListEntry>,
    },
    FeeBound {
        chain: BridgeChain,
        nonce: u64,
        bound: &'a EvmFeeBound,
        call: &'a EvmCall,
        access_list: Vec<AccessListEntry>,
    },
    Signed {
        transaction: &'a EvmTransaction,
        signature: &'a [u8; 65],
    },
}

/// One encoded EIP-1559 transaction with its derived digest or hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodedEvmTransaction {
    Unsigned {
        transaction: EvmTransaction,
        bytes: Vec<u8>,
        signing_digest: [u8; 32],
    },
    Signed {
        transaction: EvmTransaction,
        bytes: Vec<u8>,
        transaction_hash: EvmTransactionHash,
    },
}

impl EncodedEvmTransaction {
    pub fn transaction(&self) -> &EvmTransaction {
        match self {
            Self::Unsigned { transaction, .. } | Self::Signed { transaction, .. } => transaction,
        }
    }

    pub fn bytes(&self) -> &[u8] {
        match self {
            Self::Unsigned { bytes, .. } | Self::Signed { bytes, .. } => bytes,
        }
    }

    pub fn signing_digest(&self) -> Option<[u8; 32]> {
        match self {
            Self::Unsigned { signing_digest, .. } => Some(*signing_digest),
            Self::Signed { .. } => None,
        }
    }

    pub fn transaction_hash(&self) -> Option<EvmTransactionHash> {
        match self {
            Self::Unsigned { .. } => None,
            Self::Signed {
                transaction_hash, ..
            } => Some(transaction_hash.clone()),
        }
    }
}

/// EncodeTransaction answer: encoded unsigned or signed payload, or a named
/// field/chain/signature refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodeTransactionOutcome {
    Encoded(EncodedEvmTransaction),
    InvalidRequest,
    UnsupportedNetwork,
    InvalidSignature,
}

impl EncodeTransactionOutcome {
    pub fn terminal_state(&self) -> encode_transaction_flow::State {
        match self {
            Self::Encoded(_) => encode_transaction_flow::State::Encoded,
            Self::InvalidRequest => encode_transaction_flow::State::InvalidRequest,
            Self::UnsupportedNetwork => encode_transaction_flow::State::UnsupportedNetwork,
            Self::InvalidSignature => encode_transaction_flow::State::InvalidSignature,
        }
    }

    pub fn into_result(self) -> Result<EncodedEvmTransaction, EvmError> {
        match self {
            Self::Encoded(encoded) => Ok(encoded),
            Self::InvalidRequest => Err(EvmError::InvalidRequest),
            Self::UnsupportedNetwork => Err(EvmError::UnsupportedNetwork),
            Self::InvalidSignature => Err(EvmError::InvalidSignature),
        }
    }
}

fn encode_transaction_input(
    input: &EncodeTransactionInput<'_>,
) -> Result<EncodedEvmTransaction, EvmError> {
    match input {
        EncodeTransactionInput::Quote {
            chain,
            nonce,
            fee,
            gas_limit,
            call,
            access_list,
        } => {
            let transaction = EvmTransaction::from_quote(
                *chain,
                *nonce,
                fee,
                *gas_limit,
                call,
                access_list.clone(),
            )?;
            let bytes = encode_unsigned_transaction(&transaction);
            let signing_digest = signing_digest(&transaction);
            Ok(EncodedEvmTransaction::Unsigned {
                transaction,
                bytes,
                signing_digest,
            })
        }
        EncodeTransactionInput::FeeBound {
            chain,
            nonce,
            bound,
            call,
            access_list,
        } => {
            let transaction = EvmTransaction::from_fee_bound(
                *chain,
                *nonce,
                bound,
                call,
                access_list.clone(),
            )?;
            let bytes = encode_unsigned_transaction(&transaction);
            let signing_digest = signing_digest(&transaction);
            Ok(EncodedEvmTransaction::Unsigned {
                transaction,
                bytes,
                signing_digest,
            })
        }
        EncodeTransactionInput::Signed {
            transaction,
            signature,
        } => {
            let bytes = encode_signed_transaction(transaction, signature)?;
            let transaction_hash = EvmTransactionHash::from_bytes(keccak256(&bytes))
                .map_err(|_| EvmError::DecodeFailed)?;
            Ok(EncodedEvmTransaction::Signed {
                transaction: (*transaction).clone(),
                bytes,
                transaction_hash,
            })
        }
    }
}

machine! {
    /// EncodeTransaction operation: build and encode one checked EIP-1559
    /// transaction (unsigned from quote/fee bound, or signed from transaction
    /// and 65-byte signature). Every other cell is an explicit reject returning
    /// `None` with no self-loop.
    pub encode_transaction_flow {
        initial: Requested;
        states { Requested, Encoding, Finalizing }
        terminal { Encoded, InvalidRequest, UnsupportedNetwork, InvalidSignature }
        events {
            Begin, Built, InvalidInput, Unsupported, SignatureInvalid,
            ReachEncoded, ReachInvalidRequest, ReachUnsupportedNetwork,
            ReachInvalidSignature
        }
        open {}
        transitions {
            Requested { Begin => Encoding }
            Encoding {
                Built => Finalizing,
                InvalidInput => Finalizing,
                Unsupported => Finalizing,
                SignatureInvalid => Finalizing,
            }
            Finalizing {
                ReachEncoded => Encoded,
                ReachInvalidRequest => InvalidRequest,
                ReachUnsupportedNetwork => UnsupportedNetwork,
                ReachInvalidSignature => InvalidSignature,
            }
        }
        reject {
            Requested {
                Built, InvalidInput, Unsupported, SignatureInvalid,
                ReachEncoded, ReachInvalidRequest, ReachUnsupportedNetwork,
                ReachInvalidSignature
            }
            Encoding {
                Begin, ReachEncoded, ReachInvalidRequest,
                ReachUnsupportedNetwork, ReachInvalidSignature
            }
            Finalizing { Begin, Built, InvalidInput, Unsupported, SignatureInvalid }
        }
    }
}

/// The single public EncodeTransaction operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct EncodeTransactionTask;

impl EncodeTransactionTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: EncodeTransactionInput<'_>) -> EncodeTransactionOutcome {
        let mut state = encode_transaction_flow::State::Requested
            .step(encode_transaction_flow::Event::Begin)
            .expect("encode_transaction_flow accepts Begin from Requested");
        match encode_transaction_input(&input) {
            Ok(encoded) => {
                state = state
                    .step(encode_transaction_flow::Event::Built)
                    .expect("encode_transaction_flow declares built transaction");
                let terminal = state
                    .step(encode_transaction_flow::Event::ReachEncoded)
                    .expect("encode_transaction_flow reaches Encoded");
                debug_assert_eq!(terminal, encode_transaction_flow::State::Encoded);
                EncodeTransactionOutcome::Encoded(encoded)
            }
            Err(EvmError::UnsupportedNetwork) => {
                state = state
                    .step(encode_transaction_flow::Event::Unsupported)
                    .expect("encode_transaction_flow declares unsupported network");
                let terminal = state
                    .step(encode_transaction_flow::Event::ReachUnsupportedNetwork)
                    .expect("encode_transaction_flow reaches UnsupportedNetwork");
                debug_assert_eq!(
                    terminal,
                    encode_transaction_flow::State::UnsupportedNetwork
                );
                EncodeTransactionOutcome::UnsupportedNetwork
            }
            Err(EvmError::InvalidSignature) => {
                state = state
                    .step(encode_transaction_flow::Event::SignatureInvalid)
                    .expect("encode_transaction_flow declares invalid signature");
                let terminal = state
                    .step(encode_transaction_flow::Event::ReachInvalidSignature)
                    .expect("encode_transaction_flow reaches InvalidSignature");
                debug_assert_eq!(
                    terminal,
                    encode_transaction_flow::State::InvalidSignature
                );
                EncodeTransactionOutcome::InvalidSignature
            }
            Err(_) => {
                state = state
                    .step(encode_transaction_flow::Event::InvalidInput)
                    .expect("encode_transaction_flow declares invalid input");
                let terminal = state
                    .step(encode_transaction_flow::Event::ReachInvalidRequest)
                    .expect("encode_transaction_flow reaches InvalidRequest");
                debug_assert_eq!(terminal, encode_transaction_flow::State::InvalidRequest);
                EncodeTransactionOutcome::InvalidRequest
            }
        }
    }
}

/// Declared input for the DecodeTransaction operation.
#[derive(Debug, Clone, Copy)]
pub struct DecodeTransactionInput<'a> {
    pub bytes: &'a [u8],
}

/// DecodeTransaction answer: canonical decoded transaction with its signed
/// payload hash (when signed), or DecodeFailed for malformed/non-canonical
/// bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeTransactionOutcome {
    Decoded {
        transaction: DecodedEvmTransaction,
        transaction_hash: Option<EvmTransactionHash>,
    },
    DecodeFailed,
}

impl DecodeTransactionOutcome {
    pub fn terminal_state(&self) -> decode_transaction_flow::State {
        match self {
            Self::Decoded { .. } => decode_transaction_flow::State::Decoded,
            Self::DecodeFailed => decode_transaction_flow::State::DecodeFailed,
        }
    }

    pub fn transaction_hash(&self) -> Option<EvmTransactionHash> {
        match self {
            Self::Decoded {
                transaction_hash, ..
            } => transaction_hash.clone(),
            Self::DecodeFailed => None,
        }
    }

    pub fn into_result(self) -> Result<DecodedEvmTransaction, EvmError> {
        match self {
            Self::Decoded { transaction, .. } => Ok(transaction),
            Self::DecodeFailed => Err(EvmError::DecodeFailed),
        }
    }

    pub fn into_transaction_hash(self) -> Result<EvmTransactionHash, EvmError> {
        match self {
            Self::Decoded {
                transaction_hash: Some(hash),
                ..
            } => Ok(hash),
            Self::Decoded {
                transaction: DecodedEvmTransaction::Unsigned(_),
                ..
            } => Err(EvmError::InvalidSignature),
            Self::Decoded {
                transaction: DecodedEvmTransaction::Signed { .. },
                transaction_hash: None,
            } => Err(EvmError::DecodeFailed),
            Self::DecodeFailed => Err(EvmError::DecodeFailed),
        }
    }
}

machine! {
    /// DecodeTransaction operation: strictly decode one canonical unsigned or
    /// signed EIP-1559 transaction. Every other cell is an explicit reject
    /// returning `None` with no self-loop.
    pub decode_transaction_flow {
        initial: Requested;
        states { Requested, Decoding, Finalizing }
        terminal { Decoded, DecodeFailed }
        events { Begin, DecodeOk, DecodeFailed, ReachDecoded, ReachDecodeFailed }
        open {}
        transitions {
            Requested { Begin => Decoding }
            Decoding {
                DecodeOk => Finalizing,
                DecodeFailed => Finalizing,
            }
            Finalizing {
                ReachDecoded => Decoded,
                ReachDecodeFailed => DecodeFailed,
            }
        }
        reject {
            Requested { DecodeOk, DecodeFailed, ReachDecoded, ReachDecodeFailed }
            Decoding { Begin, ReachDecoded, ReachDecodeFailed }
            Finalizing { Begin, DecodeOk, DecodeFailed }
        }
    }
}

fn decode_transaction_input(
    bytes: &[u8],
) -> Result<(DecodedEvmTransaction, Option<EvmTransactionHash>), EvmError> {
    let transaction = decode_transaction(bytes)?;
    let transaction_hash = match &transaction {
        DecodedEvmTransaction::Unsigned(_) => None,
        DecodedEvmTransaction::Signed { .. } => Some(
            EvmTransactionHash::from_bytes(keccak256(bytes))
                .map_err(|_| EvmError::DecodeFailed)?,
        ),
    };
    Ok((transaction, transaction_hash))
}

/// The single public DecodeTransaction operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DecodeTransactionTask;

impl DecodeTransactionTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: DecodeTransactionInput<'_>) -> DecodeTransactionOutcome {
        let mut state = decode_transaction_flow::State::Requested
            .step(decode_transaction_flow::Event::Begin)
            .expect("decode_transaction_flow accepts Begin from Requested");
        match decode_transaction_input(input.bytes) {
            Ok((transaction, transaction_hash)) => {
                state = state
                    .step(decode_transaction_flow::Event::DecodeOk)
                    .expect("decode_transaction_flow declares decoded transaction");
                let terminal = state
                    .step(decode_transaction_flow::Event::ReachDecoded)
                    .expect("decode_transaction_flow reaches Decoded");
                debug_assert_eq!(terminal, decode_transaction_flow::State::Decoded);
                DecodeTransactionOutcome::Decoded {
                    transaction,
                    transaction_hash,
                }
            }
            Err(_) => {
                state = state
                    .step(decode_transaction_flow::Event::DecodeFailed)
                    .expect("decode_transaction_flow declares malformed bytes");
                let terminal = state
                    .step(decode_transaction_flow::Event::ReachDecodeFailed)
                    .expect("decode_transaction_flow reaches DecodeFailed");
                debug_assert_eq!(terminal, decode_transaction_flow::State::DecodeFailed);
                DecodeTransactionOutcome::DecodeFailed
            }
        }
    }
}

// ---- Local secp256k1 ECDSA verification (no OpenSSL dependency) ----

#[derive(Clone, Copy, PartialEq, Eq)]
struct U256([u64; 4]); // little-endian limbs

impl U256 {
    fn zero() -> Self {
        Self([0; 4])
    }
    fn one() -> Self {
        Self([1, 0, 0, 0])
    }
    fn from_be_bytes(bytes: &[u8; 32]) -> Self {
        let mut limbs = [0u64; 4];
        for index in 0..4 {
            let start = 24 - index * 8;
            limbs[index] = u64::from_be_bytes([
                bytes[start],
                bytes[start + 1],
                bytes[start + 2],
                bytes[start + 3],
                bytes[start + 4],
                bytes[start + 5],
                bytes[start + 6],
                bytes[start + 7],
            ]);
        }
        Self(limbs)
    }
    fn is_zero(self) -> bool {
        self.0 == [0; 4]
    }
    fn bit(self, index: usize) -> bool {
        (self.0[index / 64] >> (index % 64)) & 1 == 1
    }
}

fn cmp_u256(a: U256, b: U256) -> std::cmp::Ordering {
    for index in (0..4).rev() {
        match a.0[index].cmp(&b.0[index]) {
            std::cmp::Ordering::Equal => continue,
            other => return other,
        }
    }
    std::cmp::Ordering::Equal
}

fn add_u256(a: U256, b: U256) -> (U256, u64) {
    let mut out = [0u64; 4];
    let mut carry = 0u128;
    for index in 0..4 {
        let sum = u128::from(a.0[index]) + u128::from(b.0[index]) + carry;
        out[index] = sum as u64;
        carry = sum >> 64;
    }
    (U256(out), carry as u64)
}

fn sub_u256(a: U256, b: U256) -> (U256, u64) {
    let mut out = [0u64; 4];
    let mut borrow = 0u128;
    for index in 0..4 {
        let lhs = u128::from(a.0[index]);
        let rhs = u128::from(b.0[index]) + borrow;
        if lhs >= rhs {
            out[index] = (lhs - rhs) as u64;
            borrow = 0;
        } else {
            out[index] = ((1u128 << 64) + lhs - rhs) as u64;
            borrow = 1;
        }
    }
    (U256(out), borrow as u64)
}

fn add_mod(a: U256, b: U256, modulus: U256) -> U256 {
    let (sum, carry) = add_u256(a, b);
    if carry > 0 || cmp_u256(sum, modulus) != std::cmp::Ordering::Less {
        sub_u256(sum, modulus).0
    } else {
        sum
    }
}

fn sub_mod(a: U256, b: U256, modulus: U256) -> U256 {
    let (diff, borrow) = sub_u256(a, b);
    if borrow > 0 {
        add_u256(diff, modulus).0
    } else {
        diff
    }
}

fn mul_mod(a: U256, b: U256, modulus: U256) -> U256 {
    let mut prod = [0u64; 8];
    for i in 0..4 {
        let mut carry = 0u128;
        for j in 0..4 {
            let term = u128::from(a.0[i]) * u128::from(b.0[j]) + u128::from(prod[i + j]) + carry;
            prod[i + j] = term as u64;
            carry = term >> 64;
        }
        let mut index = i + 4;
        while carry != 0 && index < 8 {
            let sum = u128::from(prod[index]) + carry;
            prod[index] = sum as u64;
            carry = sum >> 64;
            index += 1;
        }
    }
    let mut rem = U256::zero();
    for bit in (0..512).rev() {
        let limb = prod[bit / 64];
        let incoming = (limb >> (bit % 64)) & 1;
        let mut shifted = [0u64; 4];
        let mut carry = incoming;
        for (index, slot) in shifted.iter_mut().enumerate() {
            *slot = (rem.0[index] << 1) | carry;
            carry = rem.0[index] >> 63;
        }
        let shifted = U256(shifted);
        rem = if carry > 0 || cmp_u256(shifted, modulus) != std::cmp::Ordering::Less {
            sub_u256(shifted, modulus).0
        } else {
            shifted
        };
    }
    rem
}

fn pow_mod(base: U256, exponent: U256, modulus: U256) -> U256 {
    let mut result = U256::one();
    let mut current = base;
    for bit in 0..256 {
        if exponent.bit(bit) {
            result = mul_mod(result, current, modulus);
        }
        current = mul_mod(current, current, modulus);
    }
    result
}

fn inv_mod(value: U256, modulus: U256) -> Option<U256> {
    if value.is_zero() {
        return None;
    }
    let two = U256([2, 0, 0, 0]);
    let exponent = sub_u256(modulus, two).0;
    Some(pow_mod(value, exponent, modulus))
}

fn field_p() -> U256 {
    let mut bytes = [0xffu8; 32];
    bytes[27] = 0xfe;
    bytes[30] = 0xfc;
    bytes[31] = 0x2f;
    U256::from_be_bytes(&bytes)
}

fn order_n() -> U256 {
    let bytes: [u8; 32] = [
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xfe, 0xba, 0xae, 0xdc, 0xe6, 0xaf, 0x48, 0xa0, 0x3b, 0xbf, 0xd2, 0x5e, 0x8c, 0xd0, 0x36,
        0x41, 0x41,
    ];
    U256::from_be_bytes(&bytes)
}

fn generator() -> (U256, U256) {
    let gx: [u8; 32] = [
        0x79, 0xbe, 0x66, 0x7e, 0xf9, 0xdc, 0xbb, 0xac, 0x55, 0xa0, 0x62, 0x95, 0xce, 0x87, 0x0b,
        0x07, 0x02, 0x9b, 0xfc, 0xdb, 0x2d, 0xce, 0x28, 0xd9, 0x59, 0xf2, 0x81, 0x5b, 0x16, 0xf8,
        0x17, 0x98,
    ];
    let gy: [u8; 32] = [
        0x48, 0x3a, 0xda, 0x77, 0x26, 0xa3, 0xc4, 0x65, 0x5d, 0xa4, 0xfb, 0xfc, 0x0e, 0x11, 0x08,
        0xa8, 0xfd, 0x17, 0xb4, 0x48, 0xa6, 0x85, 0x54, 0x19, 0x9c, 0x47, 0xd0, 0x8f, 0xfb, 0x10,
        0xd4, 0xb8,
    ];
    (U256::from_be_bytes(&gx), U256::from_be_bytes(&gy))
}

#[derive(Clone, Copy)]
struct JacPoint {
    x: U256,
    y: U256,
    z: U256,
}

impl JacPoint {
    fn infinity() -> Self {
        Self {
            x: U256::zero(),
            y: U256::one(),
            z: U256::zero(),
        }
    }
    fn is_infinity(self) -> bool {
        self.z.is_zero()
    }
}

fn point_double(p: JacPoint, modulus: U256) -> JacPoint {
    if p.is_infinity() || p.y.is_zero() {
        return JacPoint::infinity();
    }
    let a = mul_mod(p.x, p.x, modulus);
    let b = mul_mod(p.y, p.y, modulus);
    let c = mul_mod(b, b, modulus);
    let x_plus_b = add_mod(p.x, b, modulus);
    let d_raw = mul_mod(x_plus_b, x_plus_b, modulus);
    let d = {
        let t = sub_mod(d_raw, a, modulus);
        let t = sub_mod(t, c, modulus);
        add_mod(t, t, modulus)
    };
    let e = {
        let two_a = add_mod(a, a, modulus);
        add_mod(two_a, a, modulus)
    };
    let f = mul_mod(e, e, modulus);
    let two_d = add_mod(d, d, modulus);
    let x3 = sub_mod(f, two_d, modulus);
    let c2 = add_mod(c, c, modulus);
    let c4 = add_mod(c2, c2, modulus);
    let c8 = add_mod(c4, c4, modulus);
    let d_minus_x3 = sub_mod(d, x3, modulus);
    let y3 = sub_mod(mul_mod(e, d_minus_x3, modulus), c8, modulus);
    let yz = mul_mod(p.y, p.z, modulus);
    let z3 = add_mod(yz, yz, modulus);
    JacPoint {
        x: x3,
        y: y3,
        z: z3,
    }
}

fn point_add(p: JacPoint, q: JacPoint, modulus: U256) -> JacPoint {
    if p.is_infinity() {
        return q;
    }
    if q.is_infinity() {
        return p;
    }
    let z1z1 = mul_mod(p.z, p.z, modulus);
    let z2z2 = mul_mod(q.z, q.z, modulus);
    let u1 = mul_mod(p.x, z2z2, modulus);
    let u2 = mul_mod(q.x, z1z1, modulus);
    let s1 = mul_mod(mul_mod(p.y, q.z, modulus), z2z2, modulus);
    let s2 = mul_mod(mul_mod(q.y, p.z, modulus), z1z1, modulus);
    if u1 == u2 {
        if s1 == s2 {
            return point_double(p, modulus);
        }
        return JacPoint::infinity();
    }
    let h = sub_mod(u2, u1, modulus);
    let h2 = add_mod(h, h, modulus);
    let i = mul_mod(h2, h2, modulus);
    let j = mul_mod(h, i, modulus);
    let r = {
        let diff = sub_mod(s2, s1, modulus);
        add_mod(diff, diff, modulus)
    };
    let v = mul_mod(u1, i, modulus);
    let r2 = mul_mod(r, r, modulus);
    let two_v = add_mod(v, v, modulus);
    let x3 = sub_mod(sub_mod(r2, j, modulus), two_v, modulus);
    let s1j = mul_mod(s1, j, modulus);
    let two_s1j = add_mod(s1j, s1j, modulus);
    let y3 = sub_mod(
        mul_mod(r, sub_mod(v, x3, modulus), modulus),
        two_s1j,
        modulus,
    );
    let z1z2 = mul_mod(p.z, q.z, modulus);
    let hz = mul_mod(h, z1z2, modulus);
    JacPoint {
        x: x3,
        y: y3,
        z: add_mod(hz, hz, modulus),
    }
}

fn point_mul(scalar: U256, point: JacPoint, modulus: U256) -> JacPoint {
    let mut acc = JacPoint::infinity();
    for bit in (0..256).rev() {
        acc = point_double(acc, modulus);
        if scalar.bit(bit) {
            acc = point_add(acc, point, modulus);
        }
    }
    acc
}

fn to_affine(point: JacPoint, modulus: U256) -> Option<(U256, U256)> {
    if point.is_infinity() {
        return None;
    }
    let zinv = inv_mod(point.z, modulus)?;
    let zinv2 = mul_mod(zinv, zinv, modulus);
    let zinv3 = mul_mod(zinv2, zinv, modulus);
    Some((
        mul_mod(point.x, zinv2, modulus),
        mul_mod(point.y, zinv3, modulus),
    ))
}

fn point_from_bytes(x: U256, y: U256, modulus: U256) -> Option<JacPoint> {
    if cmp_u256(x, modulus) != std::cmp::Ordering::Less
        || cmp_u256(y, modulus) != std::cmp::Ordering::Less
    {
        return None;
    }
    let lhs = mul_mod(y, y, modulus);
    let x3 = mul_mod(mul_mod(x, x, modulus), x, modulus);
    let rhs = add_mod(x3, U256([7, 0, 0, 0]), modulus);
    if lhs != rhs {
        return None;
    }
    Some(JacPoint {
        x,
        y,
        z: U256::one(),
    })
}

/// Verify one local EVM ECDSA signature over the transaction signing digest,
/// require the public key's derived address to match the expected signer role
/// address, and reject malformed or non-canonical signatures. Pure local
/// verification, zero network.
fn verify_ecdsa_signature(
    expected_public_key: &[u8; 64],
    expected_address: &EvmAddress,
    digest: &[u8; 32],
    signature: &[u8; 65],
) -> Result<(), EvmError> {
    let invalid = || EvmError::InvalidSignature;
    let (r_bytes, s_bytes, _) = parse_signature(signature)?;
    let p = field_p();
    let n = order_n();
    let pub_bytes = *expected_public_key;
    let hash = keccak256(&pub_bytes);
    let derived = EvmAddress::from_bytes(
        hash[12..32].try_into().map_err(|_| invalid())?,
    )
    .map_err(|_| invalid())?;
    if derived != *expected_address {
        return Err(invalid());
    }
    let gx = U256::from_be_bytes(pub_bytes[..32].try_into().map_err(|_| invalid())?);
    let gy = U256::from_be_bytes(pub_bytes[32..64].try_into().map_err(|_| invalid())?);
    let public = point_from_bytes(gx, gy, p).ok_or_else(invalid)?;
    let r = U256::from_be_bytes(&r_bytes);
    let s = U256::from_be_bytes(&s_bytes);
    if r.is_zero() || s.is_zero() || cmp_u256(r, n) != std::cmp::Ordering::Less {
        return Err(invalid());
    }
    if cmp_u256(s, n) != std::cmp::Ordering::Less {
        return Err(invalid());
    }
    let half_n = {
        let mut limbs = n.0;
        let mut carry = 0u64;
        for index in (0..4).rev() {
            let next = limbs[index] << 63;
            limbs[index] = (limbs[index] >> 1) | carry;
            carry = next;
        }
        U256(limbs)
    };
    if cmp_u256(s, half_n) == std::cmp::Ordering::Greater {
        return Err(invalid());
    }
    let z = U256::from_be_bytes(digest);
    let w = inv_mod(s, n).ok_or_else(invalid)?;
    let u1 = mul_mod(z, w, n);
    let u2 = mul_mod(r, w, n);
    let g = {
        let (gx, gy) = generator();
        JacPoint {
            x: gx,
            y: gy,
            z: U256::one(),
        }
    };
    let result = point_add(point_mul(u1, g, p), point_mul(u2, public, p), p);
    let Some((x, _y)) = to_affine(result, p) else {
        return Err(invalid());
    };
    let x_reduced = if cmp_u256(x, n) != std::cmp::Ordering::Less {
        sub_u256(x, n).0
    } else {
        x
    };
    if x_reduced != r {
        return Err(invalid());
    }
    Ok(())
}

/// Declared input for the VerifySignature operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifySignatureInput<'a> {
    pub expected_public_key: &'a [u8; 64],
    pub expected_address: &'a EvmAddress,
    pub digest: [u8; 32],
    pub signature: &'a [u8; 65],
}

/// VerifySignature answer: local signature and signer role verified or refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifySignatureOutcome {
    Verified,
    InvalidSignature,
}

impl VerifySignatureOutcome {
    pub fn terminal_state(&self) -> verify_signature_flow::State {
        match self {
            Self::Verified => verify_signature_flow::State::Verified,
            Self::InvalidSignature => verify_signature_flow::State::InvalidSignature,
        }
    }

    pub fn into_result(self) -> Result<(), EvmError> {
        match self {
            Self::Verified => Ok(()),
            Self::InvalidSignature => Err(EvmError::InvalidSignature),
        }
    }
}

machine! {
    /// VerifySignature operation: verify one local EVM ECDSA signature over
    /// the signing digest with the expected public key and signer role address.
    /// Every other cell is an explicit reject returning `None` with no
    /// self-loop.
    pub verify_signature_flow {
        initial: Requested;
        states { Requested, Verifying, Finalizing }
        terminal { Verified, InvalidSignature }
        events {
            Begin, SignatureValid, SignatureInvalid, ReachVerified,
            ReachInvalidSignature
        }
        open {}
        transitions {
            Requested { Begin => Verifying }
            Verifying {
                SignatureValid => Finalizing,
                SignatureInvalid => Finalizing,
            }
            Finalizing {
                ReachVerified => Verified,
                ReachInvalidSignature => InvalidSignature,
            }
        }
        reject {
            Requested {
                SignatureValid, SignatureInvalid, ReachVerified,
                ReachInvalidSignature
            }
            Verifying { Begin, ReachVerified, ReachInvalidSignature }
            Finalizing { Begin, SignatureValid, SignatureInvalid }
        }
    }
}

/// The single public VerifySignature operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct VerifySignatureTask;

impl VerifySignatureTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: VerifySignatureInput<'_>) -> VerifySignatureOutcome {
        let mut state = verify_signature_flow::State::Requested
            .step(verify_signature_flow::Event::Begin)
            .expect("verify_signature_flow accepts Begin from Requested");
        let (event, reach, outcome) = match verify_ecdsa_signature(
            input.expected_public_key,
            input.expected_address,
            &input.digest,
            input.signature,
        ) {
            Ok(()) => (
                verify_signature_flow::Event::SignatureValid,
                verify_signature_flow::Event::ReachVerified,
                VerifySignatureOutcome::Verified,
            ),
            Err(_) => (
                verify_signature_flow::Event::SignatureInvalid,
                verify_signature_flow::Event::ReachInvalidSignature,
                VerifySignatureOutcome::InvalidSignature,
            ),
        };
        state = state
            .step(event)
            .expect("verify_signature_flow declares verification event");
        let terminal = state
            .step(reach)
            .expect("verify_signature_flow reaches typed terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}

/// Declared input for the VerifyAndFreeze operation.
#[derive(Debug, Clone, Copy)]
pub struct VerifyAndFreezeInput<'a> {
    pub profile: &'static EvmProfile,
    pub bytes: &'a [u8],
}

/// One frozen (profile-chain and allowed-call verified) signed transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrozenEvmTransaction {
    transaction: EvmTransaction,
    signature: [u8; 65],
    bytes: Vec<u8>,
    transaction_hash: EvmTransactionHash,
}

impl FrozenEvmTransaction {
    pub fn transaction(&self) -> &EvmTransaction {
        &self.transaction
    }

    pub fn signature(&self) -> [u8; 65] {
        self.signature
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn transaction_hash(&self) -> EvmTransactionHash {
        self.transaction_hash.clone()
    }
}

/// VerifyAndFreeze answer: frozen signed transaction or a named refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyAndFreezeOutcome {
    Frozen(FrozenEvmTransaction),
    InvalidSignature,
    DecodeFailed,
    ProfileMismatch,
    UnsupportedCall,
    InvalidCalldata,
    WrongAsset,
    SpenderNotAllowed,
    InfiniteApprovalNotAllowed,
}

impl VerifyAndFreezeOutcome {
    pub fn terminal_state(&self) -> verify_and_freeze_flow::State {
        match self {
            Self::Frozen(_) => verify_and_freeze_flow::State::Frozen,
            Self::InvalidSignature => verify_and_freeze_flow::State::InvalidSignature,
            Self::DecodeFailed => verify_and_freeze_flow::State::DecodeFailed,
            Self::ProfileMismatch => verify_and_freeze_flow::State::ProfileMismatch,
            Self::UnsupportedCall => verify_and_freeze_flow::State::UnsupportedCall,
            Self::InvalidCalldata => verify_and_freeze_flow::State::InvalidCalldata,
            Self::WrongAsset => verify_and_freeze_flow::State::WrongAsset,
            Self::SpenderNotAllowed => verify_and_freeze_flow::State::SpenderNotAllowed,
            Self::InfiniteApprovalNotAllowed => {
                verify_and_freeze_flow::State::InfiniteApprovalNotAllowed
            }
        }
    }

    pub fn into_result(self) -> Result<FrozenEvmTransaction, EvmError> {
        match self {
            Self::Frozen(frozen) => Ok(frozen),
            Self::InvalidSignature => Err(EvmError::InvalidSignature),
            Self::DecodeFailed => Err(EvmError::DecodeFailed),
            Self::ProfileMismatch => Err(EvmError::ProfileMismatch),
            Self::UnsupportedCall => Err(EvmError::UnsupportedCall),
            Self::InvalidCalldata => Err(EvmError::InvalidCalldata),
            Self::WrongAsset => Err(EvmError::WrongAsset),
            Self::SpenderNotAllowed => Err(EvmError::SpenderNotAllowed),
            Self::InfiniteApprovalNotAllowed => Err(EvmError::InfiniteApprovalNotAllowed),
        }
    }
}

fn verify_and_freeze_transaction(
    profile: &EvmProfile,
    bytes: &[u8],
) -> Result<FrozenEvmTransaction, EvmError> {
    let (transaction, signature) = validate_signed_transaction_for_profile(profile, bytes)?;
    let transaction_hash = transaction_hash(bytes)?;
    Ok(FrozenEvmTransaction {
        transaction,
        signature,
        bytes: bytes.to_vec(),
        transaction_hash,
    })
}

machine! {
    /// VerifyAndFreeze operation: decode a signed transaction, require the
    /// exact profile chain and fixed allowed bridge call, and freeze its
    /// transaction hash. Every other cell is an explicit reject returning
    /// `None` with no self-loop.
    pub verify_and_freeze_flow {
        initial: Requested;
        states { Requested, Verifying, Finalizing }
        terminal {
            Frozen, InvalidSignature, DecodeFailed, ProfileMismatch,
            UnsupportedCall, InvalidCalldata, WrongAsset, SpenderNotAllowed,
            InfiniteApprovalNotAllowed
        }
        events {
            Begin, Verified, SignatureInvalid, DecodeFailed, ProfileInvalid,
            CallUnsupported, CallInvalid, WrongToken, SpenderRejected,
            InfiniteApproval, ReachFrozen, ReachInvalidSignature,
            ReachDecodeFailed, ReachProfileMismatch, ReachUnsupportedCall,
            ReachInvalidCalldata, ReachWrongAsset, ReachSpenderNotAllowed,
            ReachInfiniteApproval
        }
        open {}
        transitions {
            Requested { Begin => Verifying }
            Verifying {
                Verified => Finalizing,
                SignatureInvalid => Finalizing,
                DecodeFailed => Finalizing,
                ProfileInvalid => Finalizing,
                CallUnsupported => Finalizing,
                CallInvalid => Finalizing,
                WrongToken => Finalizing,
                SpenderRejected => Finalizing,
                InfiniteApproval => Finalizing,
            }
            Finalizing {
                ReachFrozen => Frozen,
                ReachInvalidSignature => InvalidSignature,
                ReachDecodeFailed => DecodeFailed,
                ReachProfileMismatch => ProfileMismatch,
                ReachUnsupportedCall => UnsupportedCall,
                ReachInvalidCalldata => InvalidCalldata,
                ReachWrongAsset => WrongAsset,
                ReachSpenderNotAllowed => SpenderNotAllowed,
                ReachInfiniteApproval => InfiniteApprovalNotAllowed,
            }
        }
        reject {
            Requested {
                Verified, SignatureInvalid, DecodeFailed, ProfileInvalid,
                CallUnsupported, CallInvalid, WrongToken, SpenderRejected,
                InfiniteApproval, ReachFrozen, ReachInvalidSignature,
                ReachDecodeFailed, ReachProfileMismatch, ReachUnsupportedCall,
                ReachInvalidCalldata, ReachWrongAsset, ReachSpenderNotAllowed,
                ReachInfiniteApproval
            }
            Verifying {
                Begin, ReachFrozen, ReachInvalidSignature, ReachDecodeFailed,
                ReachProfileMismatch, ReachUnsupportedCall, ReachInvalidCalldata,
                ReachWrongAsset, ReachSpenderNotAllowed, ReachInfiniteApproval
            }
            Finalizing {
                Begin, Verified, SignatureInvalid, DecodeFailed, ProfileInvalid,
                CallUnsupported, CallInvalid, WrongToken, SpenderRejected,
                InfiniteApproval
            }
        }
    }
}

/// The single public VerifyAndFreeze operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct VerifyAndFreezeTask;

impl VerifyAndFreezeTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: VerifyAndFreezeInput<'_>) -> VerifyAndFreezeOutcome {
        let mut state = verify_and_freeze_flow::State::Requested
            .step(verify_and_freeze_flow::Event::Begin)
            .expect("verify_and_freeze_flow accepts Begin from Requested");
        let (event, reach, outcome) = match verify_and_freeze_transaction(
            input.profile,
            input.bytes,
        ) {
            Ok(frozen) => (
                verify_and_freeze_flow::Event::Verified,
                verify_and_freeze_flow::Event::ReachFrozen,
                VerifyAndFreezeOutcome::Frozen(frozen),
            ),
            Err(EvmError::InvalidSignature) => (
                verify_and_freeze_flow::Event::SignatureInvalid,
                verify_and_freeze_flow::Event::ReachInvalidSignature,
                VerifyAndFreezeOutcome::InvalidSignature,
            ),
            Err(EvmError::DecodeFailed) => (
                verify_and_freeze_flow::Event::DecodeFailed,
                verify_and_freeze_flow::Event::ReachDecodeFailed,
                VerifyAndFreezeOutcome::DecodeFailed,
            ),
            Err(EvmError::ProfileMismatch) => (
                verify_and_freeze_flow::Event::ProfileInvalid,
                verify_and_freeze_flow::Event::ReachProfileMismatch,
                VerifyAndFreezeOutcome::ProfileMismatch,
            ),
            Err(EvmError::UnsupportedCall) => (
                verify_and_freeze_flow::Event::CallUnsupported,
                verify_and_freeze_flow::Event::ReachUnsupportedCall,
                VerifyAndFreezeOutcome::UnsupportedCall,
            ),
            Err(EvmError::InvalidCalldata) => (
                verify_and_freeze_flow::Event::CallInvalid,
                verify_and_freeze_flow::Event::ReachInvalidCalldata,
                VerifyAndFreezeOutcome::InvalidCalldata,
            ),
            Err(EvmError::WrongAsset) => (
                verify_and_freeze_flow::Event::WrongToken,
                verify_and_freeze_flow::Event::ReachWrongAsset,
                VerifyAndFreezeOutcome::WrongAsset,
            ),
            Err(EvmError::SpenderNotAllowed) => (
                verify_and_freeze_flow::Event::SpenderRejected,
                verify_and_freeze_flow::Event::ReachSpenderNotAllowed,
                VerifyAndFreezeOutcome::SpenderNotAllowed,
            ),
            Err(EvmError::InfiniteApprovalNotAllowed) => (
                verify_and_freeze_flow::Event::InfiniteApproval,
                verify_and_freeze_flow::Event::ReachInfiniteApproval,
                VerifyAndFreezeOutcome::InfiniteApprovalNotAllowed,
            ),
            Err(_) => (
                verify_and_freeze_flow::Event::CallInvalid,
                verify_and_freeze_flow::Event::ReachInvalidCalldata,
                VerifyAndFreezeOutcome::InvalidCalldata,
            ),
        };
        state = state
            .step(event)
            .expect("verify_and_freeze_flow declares verification event");
        let terminal = state
            .step(reach)
            .expect("verify_and_freeze_flow reaches typed terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}
