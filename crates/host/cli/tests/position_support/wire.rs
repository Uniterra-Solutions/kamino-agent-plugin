//! Independent Solana v0 wire inspector for the offline position harness.
//!
//! This module deliberately does not call the production `solana-tx` decoder.
//! It parses compact-u16 lengths, the signed-transaction envelope, the v0
//! message prefix, headers, static keys, instruction keys/indices/data, address
//! lookup tables and the end-of-buffer condition from scratch, then verifies
//! Ed25519 signatures locally with the runtime test key.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use ed25519_dalek::Signer as _;
use ed25519_dalek::{Signature, SigningKey, VerifyingKey};

/// Solana packet limit in bytes, including signatures.
pub const MAX_TRANSACTION_BYTES: usize = 1_232;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireError {
    Empty,
    TooLarge(usize),
    MissingSignature,
    UnsupportedSignatureCount(usize),
    ShortvecNonCanonical,
    ShortvecOverflow,
    Truncated,
    UnsupportedVersion(u8),
    MissingSigner,
    InvalidHeader(&'static str),
    TooManyAccounts(usize),
    DuplicateAccount,
    DuplicateLookupTable,
    ProgramIndexOutOfRange,
    ProgramIsFeePayer,
    AccountIndexOutOfRange,
    LookupTableMissing,
    LookupTableInvalid,
    LookupIndexOutOfRange,
    LookupEntryEmpty,
    TrailingBytes(usize),
    WrongSigner,
    InvalidSignerKey,
    InvalidSignature,
    InstructionCountMismatch { expected: usize, actual: usize },
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "wire bytes are empty"),
            Self::TooLarge(len) => write!(f, "wire bytes exceed {MAX_TRANSACTION_BYTES}: {len}"),
            Self::MissingSignature => write!(f, "missing signature envelope (bare message)"),
            Self::UnsupportedSignatureCount(count) => {
                write!(f, "expected exactly one signature, got {count}")
            }
            Self::ShortvecNonCanonical => write!(f, "non-canonical compact-u16 length"),
            Self::ShortvecOverflow => write!(f, "compact-u16 length overflow"),
            Self::Truncated => write!(f, "wire bytes ended before the declared length"),
            Self::UnsupportedVersion(byte) => {
                write!(f, "unsupported message version prefix {byte:#x}")
            }
            Self::MissingSigner => write!(f, "message requires no signer"),
            Self::InvalidHeader(reason) => write!(f, "invalid message header: {reason}"),
            Self::TooManyAccounts(count) => write!(f, "too many accounts: {count}"),
            Self::DuplicateAccount => write!(f, "duplicate account key in message"),
            Self::DuplicateLookupTable => write!(f, "duplicate lookup table supplied"),
            Self::ProgramIndexOutOfRange => write!(f, "instruction program index is out of range"),
            Self::ProgramIsFeePayer => write!(f, "fee payer account cannot be a program"),
            Self::AccountIndexOutOfRange => write!(f, "instruction account index is out of range"),
            Self::LookupTableMissing => write!(f, "lookup table for message entry is missing"),
            Self::LookupTableInvalid => write!(f, "lookup table is invalid"),
            Self::LookupIndexOutOfRange => write!(f, "lookup table index is out of range"),
            Self::LookupEntryEmpty => write!(f, "lookup table entry loads no accounts"),
            Self::TrailingBytes(count) => write!(f, "{count} trailing byte(s) after the message"),
            Self::WrongSigner => write!(f, "signature public key does not match expected signer"),
            Self::InvalidSignerKey => write!(f, "expected signer is not a valid Ed25519 key"),
            Self::InvalidSignature => write!(f, "Ed25519 signature verification failed"),
            Self::InstructionCountMismatch { expected, actual } => {
                write!(
                    f,
                    "instruction count mismatch: expected {expected}, got {actual}"
                )
            }
        }
    }
}

impl std::error::Error for WireError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireVersion {
    Legacy,
    V0,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireHeader {
    pub num_required_signatures: u8,
    pub num_readonly_signed_accounts: u8,
    pub num_readonly_unsigned_accounts: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireInstruction {
    pub program_id_index: u8,
    pub accounts: Vec<u8>,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireLookup {
    pub account_key: [u8; 32],
    pub writable_indexes: Vec<u8>,
    pub readonly_indexes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireLookupTable {
    pub key: [u8; 32],
    pub addresses: Vec<[u8; 32]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireMessage {
    pub version: WireVersion,
    pub header: WireHeader,
    pub account_keys: Vec<[u8; 32]>,
    pub recent_blockhash: [u8; 32],
    pub instructions: Vec<WireInstruction>,
    pub lookups: Vec<WireLookup>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectedMessage {
    pub message: WireMessage,
    pub message_bytes: Vec<u8>,
    pub loaded_writable: Vec<[u8; 32]>,
    pub loaded_readonly: Vec<[u8; 32]>,
    pub all_accounts: Vec<[u8; 32]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InspectedTransaction {
    pub signatures: Vec<[u8; 64]>,
    pub message: WireMessage,
    pub message_bytes: Vec<u8>,
    pub loaded_writable: Vec<[u8; 32]>,
    pub loaded_readonly: Vec<[u8; 32]>,
    pub all_accounts: Vec<[u8; 32]>,
}

impl InspectedTransaction {
    /// Verify that this transaction carries exactly one signature by the
    /// expected signer over the exact message bytes.
    pub fn verify_signature(&self, expected_signer: &[u8; 32]) -> Result<(), WireError> {
        if self.signatures.len() != 1 {
            return Err(WireError::UnsupportedSignatureCount(self.signatures.len()));
        }
        let fee_payer = *self
            .message
            .account_keys
            .first()
            .ok_or(WireError::MissingSignature)?;
        if fee_payer != *expected_signer {
            return Err(WireError::WrongSigner);
        }
        let verifying_key =
            VerifyingKey::from_bytes(expected_signer).map_err(|_| WireError::InvalidSignerKey)?;
        let signature = Signature::from_bytes(&self.signatures[0]);
        verifying_key
            .verify_strict(&self.message_bytes, &signature)
            .map_err(|_| WireError::InvalidSignature)
    }

    pub fn assert_instruction_count(&self, expected: usize) -> Result<(), WireError> {
        let actual = self.message.instructions.len();
        if actual != expected {
            return Err(WireError::InstructionCountMismatch { expected, actual });
        }
        Ok(())
    }

    pub fn program_id_at(&self, index: u8) -> Result<&[u8; 32], WireError> {
        self.message
            .account_keys
            .get(usize::from(index))
            .ok_or(WireError::ProgramIndexOutOfRange)
    }

    pub fn account_at(&self, index: u8) -> Result<&[u8; 32], WireError> {
        self.all_accounts
            .get(usize::from(index))
            .ok_or(WireError::AccountIndexOutOfRange)
    }

    pub fn recent_blockhash_base58(&self) -> String {
        pubkey_base58(&self.message.recent_blockhash)
    }
}

impl WireMessage {
    /// Encode this message in canonical Solana wire format.
    pub fn encode(&self) -> Result<Vec<u8>, WireError> {
        let mut out = Vec::new();
        if self.version == WireVersion::V0 {
            out.push(0x80);
        }
        out.push(self.header.num_required_signatures);
        out.push(self.header.num_readonly_signed_accounts);
        out.push(self.header.num_readonly_unsigned_accounts);
        out.extend_from_slice(&encode_shortvec(self.account_keys.len())?);
        for key in &self.account_keys {
            out.extend_from_slice(key);
        }
        out.extend_from_slice(&self.recent_blockhash);
        out.extend_from_slice(&encode_shortvec(self.instructions.len())?);
        for instruction in &self.instructions {
            out.push(instruction.program_id_index);
            out.extend_from_slice(&encode_shortvec(instruction.accounts.len())?);
            out.extend_from_slice(&instruction.accounts);
            out.extend_from_slice(&encode_shortvec(instruction.data.len())?);
            out.extend_from_slice(&instruction.data);
        }
        if self.version == WireVersion::V0 {
            out.extend_from_slice(&encode_shortvec(self.lookups.len())?);
            for lookup in &self.lookups {
                out.extend_from_slice(&lookup.account_key);
                out.extend_from_slice(&encode_shortvec(lookup.writable_indexes.len())?);
                out.extend_from_slice(&lookup.writable_indexes);
                out.extend_from_slice(&encode_shortvec(lookup.readonly_indexes.len())?);
                out.extend_from_slice(&lookup.readonly_indexes);
            }
        } else if !self.lookups.is_empty() {
            return Err(WireError::LookupTableInvalid);
        }
        Ok(out)
    }
}

/// Encode one canonical compact-u16 length.
pub fn encode_shortvec(value: usize) -> Result<Vec<u8>, WireError> {
    let mut remaining = u16::try_from(value).map_err(|_| WireError::ShortvecOverflow)?;
    let mut out = Vec::with_capacity(3);
    loop {
        let mut byte = (remaining & 0x7f) as u8;
        remaining >>= 7;
        if remaining != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if remaining == 0 {
            break;
        }
    }
    Ok(out)
}

/// Encode a signed-transaction envelope: compact-u16 signature count,
/// fixed 64-byte signatures, then the exact message bytes.
pub fn encode_signed_transaction(
    message_bytes: &[u8],
    signatures: &[[u8; 64]],
) -> Result<Vec<u8>, WireError> {
    if message_bytes.is_empty() {
        return Err(WireError::Empty);
    }
    let mut out = encode_shortvec(signatures.len())?;
    for signature in signatures {
        out.extend_from_slice(signature);
    }
    out.extend_from_slice(message_bytes);
    if out.len() > MAX_TRANSACTION_BYTES {
        return Err(WireError::TooLarge(out.len()));
    }
    Ok(out)
}

/// Sign exact message bytes with an ephemeral runtime key and build the
/// canonical single-signature transaction envelope.
pub fn sign_message_bytes(
    message_bytes: &[u8],
    signing_key: &SigningKey,
) -> Result<(Vec<u8>, [u8; 64]), WireError> {
    let signature = signing_key.sign(message_bytes).to_bytes();
    let signed = encode_signed_transaction(message_bytes, &[signature])?;
    Ok((signed, signature))
}

/// Parse and validate an unsigned message alone (legacy or v0), resolving any
/// v0 lookup tables and rejecting all trailing bytes.
pub fn inspect_message(
    message_bytes: &[u8],
    lookup_tables: &[WireLookupTable],
) -> Result<InspectedMessage, WireError> {
    if message_bytes.is_empty() {
        return Err(WireError::Empty);
    }
    if message_bytes.len() > MAX_TRANSACTION_BYTES {
        return Err(WireError::TooLarge(message_bytes.len()));
    }
    let message = parse_message_bytes(message_bytes)?;
    let (loaded_writable, loaded_readonly, all_accounts) =
        resolve_and_validate(message_bytes, &message, lookup_tables)?;
    Ok(InspectedMessage {
        message,
        message_bytes: message_bytes.to_vec(),
        loaded_writable,
        loaded_readonly,
        all_accounts,
    })
}

/// Parse a signed transaction, validate the one-signature envelope, the v0
/// message, account keys/indices, lookup tables and trailing bytes.
pub fn inspect_transaction(
    transaction_bytes: &[u8],
    lookup_tables: &[WireLookupTable],
) -> Result<InspectedTransaction, WireError> {
    if transaction_bytes.is_empty() {
        return Err(WireError::Empty);
    }
    if transaction_bytes.len() > MAX_TRANSACTION_BYTES {
        return Err(WireError::TooLarge(transaction_bytes.len()));
    }
    // A bare v0 message starts with the 0x80 version prefix; in a signed
    // transaction that byte position must hold the compact-u16 signature count.
    if transaction_bytes[0] == 0x80 {
        return Err(WireError::MissingSignature);
    }
    let mut reader = Reader::new(transaction_bytes);
    let signature_count = reader.read_shortvec()?;
    if signature_count == 0 {
        return Err(WireError::MissingSignature);
    }
    if signature_count != 1 {
        return Err(WireError::UnsupportedSignatureCount(signature_count));
    }
    let mut signatures = Vec::with_capacity(signature_count);
    for _ in 0..signature_count {
        signatures.push(reader.read_array::<64>()?);
    }
    let message_offset = reader.offset();
    let message_bytes = &transaction_bytes[message_offset..];
    let message = parse_message_bytes(message_bytes)?;
    if usize::from(message.header.num_required_signatures) != signatures.len() {
        return Err(WireError::UnsupportedSignatureCount(signatures.len()));
    }
    let (loaded_writable, loaded_readonly, all_accounts) =
        resolve_and_validate(message_bytes, &message, lookup_tables)?;
    Ok(InspectedTransaction {
        signatures,
        message,
        message_bytes: message_bytes.to_vec(),
        loaded_writable,
        loaded_readonly,
        all_accounts,
    })
}

fn parse_message_bytes(bytes: &[u8]) -> Result<WireMessage, WireError> {
    let mut reader = Reader::new(bytes);
    let first = reader.peek()?;
    let version = if first & 0x80 != 0 {
        if first & 0x7f != 0 {
            return Err(WireError::UnsupportedVersion(first));
        }
        reader.read_u8()?;
        WireVersion::V0
    } else {
        WireVersion::Legacy
    };

    let header = WireHeader {
        num_required_signatures: reader.read_u8()?,
        num_readonly_signed_accounts: reader.read_u8()?,
        num_readonly_unsigned_accounts: reader.read_u8()?,
    };
    if header.num_required_signatures == 0 {
        return Err(WireError::MissingSigner);
    }
    if header.num_readonly_signed_accounts >= header.num_required_signatures {
        return Err(WireError::InvalidHeader(
            "readonly signed accounts must be fewer than required signatures",
        ));
    }

    let key_count = reader.read_shortvec()?;
    if key_count > 256 {
        return Err(WireError::TooManyAccounts(key_count));
    }
    if key_count == 0 {
        return Err(WireError::InvalidHeader("no static account keys"));
    }
    if key_count
        .checked_mul(32)
        .is_none_or(|n| n > reader.remaining())
    {
        return Err(WireError::Truncated);
    }
    let mut account_keys = Vec::with_capacity(key_count);
    let mut static_seen = BTreeSet::new();
    for _ in 0..key_count {
        let key = reader.read_array::<32>()?;
        if !static_seen.insert(key) {
            return Err(WireError::DuplicateAccount);
        }
        account_keys.push(key);
    }
    if usize::from(header.num_required_signatures)
        + usize::from(header.num_readonly_unsigned_accounts)
        > account_keys.len()
    {
        return Err(WireError::InvalidHeader(
            "signature and readonly counts exceed static keys",
        ));
    }
    let recent_blockhash = reader.read_array::<32>()?;

    let instruction_count = reader.read_shortvec()?;
    if instruction_count > reader.remaining() {
        return Err(WireError::Truncated);
    }
    let mut instructions = Vec::with_capacity(instruction_count);
    for _ in 0..instruction_count {
        let program_id_index = reader.read_u8()?;
        let accounts_len = reader.read_shortvec()?;
        let accounts = reader.read_bytes(accounts_len)?.to_vec();
        let data_len = reader.read_shortvec()?;
        let data = reader.read_bytes(data_len)?.to_vec();
        instructions.push(WireInstruction {
            program_id_index,
            accounts,
            data,
        });
    }

    let mut lookups = Vec::new();
    if version == WireVersion::V0 {
        let lookup_count = reader.read_shortvec()?;
        if lookup_count > reader.remaining() {
            return Err(WireError::Truncated);
        }
        for _ in 0..lookup_count {
            let account_key = reader.read_array::<32>()?;
            let writable_len = reader.read_shortvec()?;
            let writable_indexes = reader.read_bytes(writable_len)?.to_vec();
            let readonly_len = reader.read_shortvec()?;
            let readonly_indexes = reader.read_bytes(readonly_len)?.to_vec();
            if writable_indexes.is_empty() && readonly_indexes.is_empty() {
                return Err(WireError::LookupEntryEmpty);
            }
            lookups.push(WireLookup {
                account_key,
                writable_indexes,
                readonly_indexes,
            });
        }
    }

    let remaining = reader.remaining();
    if remaining != 0 {
        return Err(WireError::TrailingBytes(remaining));
    }

    Ok(WireMessage {
        version,
        header,
        account_keys,
        recent_blockhash,
        instructions,
        lookups,
    })
}

fn resolve_and_validate(
    message_bytes: &[u8],
    message: &WireMessage,
    lookup_tables: &[WireLookupTable],
) -> Result<(Vec<[u8; 32]>, Vec<[u8; 32]>, Vec<[u8; 32]>), WireError> {
    let _ = message_bytes;
    let mut table_map: BTreeMap<[u8; 32], Vec<[u8; 32]>> = BTreeMap::new();
    for table in lookup_tables {
        if table_map
            .insert(table.key, table.addresses.clone())
            .is_some()
        {
            return Err(WireError::DuplicateLookupTable);
        }
    }

    let mut loaded_writable = Vec::new();
    let mut loaded_readonly = Vec::new();
    if !message.lookups.is_empty() && lookup_tables.is_empty() {
        return Err(WireError::LookupTableMissing);
    }
    let mut seen: BTreeSet<[u8; 32]> = message.account_keys.iter().copied().collect();
    for lookup in &message.lookups {
        let addresses = table_map
            .get(&lookup.account_key)
            .ok_or(WireError::LookupTableMissing)?;
        if addresses.len() > 256 {
            return Err(WireError::LookupTableInvalid);
        }
        for index in &lookup.writable_indexes {
            let key = *addresses
                .get(usize::from(*index))
                .ok_or(WireError::LookupIndexOutOfRange)?;
            if !seen.insert(key) {
                return Err(WireError::DuplicateAccount);
            }
            loaded_writable.push(key);
        }
        for index in &lookup.readonly_indexes {
            let key = *addresses
                .get(usize::from(*index))
                .ok_or(WireError::LookupIndexOutOfRange)?;
            if !seen.insert(key) {
                return Err(WireError::DuplicateAccount);
            }
            loaded_readonly.push(key);
        }
    }

    let mut all_accounts = message.account_keys.clone();
    all_accounts.extend_from_slice(&loaded_writable);
    all_accounts.extend_from_slice(&loaded_readonly);
    if all_accounts.len() > 256 {
        return Err(WireError::TooManyAccounts(all_accounts.len()));
    }

    let static_len = message.account_keys.len();
    for instruction in &message.instructions {
        let program_index = usize::from(instruction.program_id_index);
        if program_index >= static_len {
            return Err(WireError::ProgramIndexOutOfRange);
        }
        if program_index == 0 {
            return Err(WireError::ProgramIsFeePayer);
        }
        for account in &instruction.accounts {
            if usize::from(*account) >= all_accounts.len() {
                return Err(WireError::AccountIndexOutOfRange);
            }
        }
    }
    if message.version == WireVersion::Legacy && !message.lookups.is_empty() {
        return Err(WireError::LookupTableInvalid);
    }
    Ok((loaded_writable, loaded_readonly, all_accounts))
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn offset(&self) -> usize {
        self.offset
    }

    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.offset)
    }

    fn peek(&self) -> Result<u8, WireError> {
        self.bytes
            .get(self.offset)
            .copied()
            .ok_or(WireError::Truncated)
    }

    fn read_u8(&mut self) -> Result<u8, WireError> {
        let value = self.peek()?;
        self.offset += 1;
        Ok(value)
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], WireError> {
        if len > self.remaining() {
            return Err(WireError::Truncated);
        }
        let start = self.offset;
        self.offset += len;
        Ok(&self.bytes[start..self.offset])
    }

    fn read_array<const N: usize>(&mut self) -> Result<[u8; N], WireError> {
        let slice = self.read_bytes(N)?;
        let mut out = [0u8; N];
        out.copy_from_slice(slice);
        Ok(out)
    }

    fn read_shortvec(&mut self) -> Result<usize, WireError> {
        let mut value: usize = 0;
        for index in 0..3 {
            let byte = self.read_u8()?;
            if index > 0 && byte == 0 {
                return Err(WireError::ShortvecNonCanonical);
            }
            value |= usize::from(byte & 0x7f) << (7 * index);
            if byte & 0x80 == 0 {
                if value > usize::from(u16::MAX) {
                    return Err(WireError::ShortvecOverflow);
                }
                return Ok(value);
            }
        }
        Err(WireError::ShortvecOverflow)
    }
}

/// Parse a canonical 32-byte Base58 public key.
pub fn pubkey_bytes(text: &str) -> Result<[u8; 32], WireError> {
    if text.is_empty() || text.len() > 44 || text.chars().any(char::is_whitespace) {
        return Err(WireError::InvalidSignerKey);
    }
    let decoded = bs58::decode(text)
        .into_vec()
        .map_err(|_| WireError::InvalidSignerKey)?;
    decoded.try_into().map_err(|_| WireError::InvalidSignerKey)
}

/// Render 32 raw bytes as canonical Base58.
pub fn pubkey_base58(bytes: &[u8; 32]) -> String {
    bs58::encode(bytes).into_string()
}

/// Hex-encode bytes for fixture comparisons.
pub fn hex(bytes: &[u8]) -> String {
    const TABLE: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(TABLE[usize::from(byte >> 4)] as char);
        out.push(TABLE[usize::from(byte & 0x0f)] as char);
    }
    out
}

/// Decode fixture hex strings.
pub fn from_hex(text: &str) -> Result<Vec<u8>, WireError> {
    if !text.len().is_multiple_of(2) {
        return Err(WireError::Truncated);
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    let bytes = text.as_bytes();
    for pair in bytes.chunks_exact(2) {
        let hi = (pair[0] as char)
            .to_digit(16)
            .ok_or(WireError::InvalidSignature)?;
        let lo = (pair[1] as char)
            .to_digit(16)
            .ok_or(WireError::InvalidSignature)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Ok(out)
}
