//! Canonical Solana wire primitives: compact-u16 lengths, message headers,
//! compiled instructions and address-table lookups.
//!
//! The Solana packet limit (`1_232` bytes) is enforced by callers; this module
//! only performs exact bounded encoding and decoding and never allocates from
//! an unchecked length prefix.

use std::str::FromStr;

use kamino_agent_data::shapes::AccountId;
use kamino_agent_data::write::MAX_TRANSACTION_BYTES;
use solana_pubkey::Pubkey;

use crate::task::{MessageVersion, TransactionError};

/// Fixed P0 top-level instruction program allowlist.
pub(crate) const COMPUTE_BUDGET_PROGRAM: &str = "ComputeBudget111111111111111111111111111111";
pub(crate) const KLEND_PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
pub(crate) const ASSOCIATED_TOKEN_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";

/// True when the raw 32-byte program id is on the fixed P0 allowlist.
pub(crate) fn is_known_program_bytes(bytes: &[u8; 32]) -> bool {
    let text = account_id_from_bytes(*bytes);
    let text = text.as_str();
    text == COMPUTE_BUDGET_PROGRAM || text == KLEND_PROGRAM || text == ASSOCIATED_TOKEN_PROGRAM
}

/// Maximum value representable by Solana's compact-u16 encoding.
pub(crate) const MAX_SHORTVEC: usize = u16::MAX as usize;

pub(crate) use solana_message::MessageHeader as Header;

/// Encode the three-byte message header.
pub(crate) fn encode_header(header: Header, out: &mut Vec<u8>) {
    out.push(header.num_required_signatures);
    out.push(header.num_readonly_signed_accounts);
    out.push(header.num_readonly_unsigned_accounts);
}

/// Decode the three-byte message header.
pub(crate) fn decode_header(bytes: [u8; 3]) -> Header {
    Header {
        num_required_signatures: bytes[0],
        num_readonly_signed_accounts: bytes[1],
        num_readonly_unsigned_accounts: bytes[2],
    }
}

/// One compiled instruction referencing account indexes into the message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawInstruction {
    pub(crate) program_id_index: u8,
    pub(crate) accounts: Vec<u8>,
    pub(crate) data: Vec<u8>,
}

/// One v0 address-table lookup entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawLookup {
    pub(crate) account_key: [u8; 32],
    pub(crate) writable_indexes: Vec<u8>,
    pub(crate) readonly_indexes: Vec<u8>,
}

/// Decoded-but-undecompressed Solana message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawMessage {
    pub(crate) version: MessageVersion,
    pub(crate) header: Header,
    pub(crate) account_keys: Vec<[u8; 32]>,
    pub(crate) recent_blockhash: [u8; 32],
    pub(crate) instructions: Vec<RawInstruction>,
    pub(crate) lookups: Vec<RawLookup>,
}

/// Parse a canonical 32-byte Base58 public key from a boundary `AccountId`.
pub(crate) fn parse_account_id(address: &AccountId) -> Result<[u8; 32], TransactionError> {
    parse_base58_32(address.as_str()).ok_or(TransactionError::InvalidAccountAddress)
}

/// Parse a canonical 32-byte Base58 blockhash string.
pub(crate) fn parse_blockhash(text: &str) -> Result<[u8; 32], TransactionError> {
    parse_base58_32(text).ok_or(TransactionError::InvalidBlockhash)
}

fn parse_base58_32(text: &str) -> Option<[u8; 32]> {
    if text.is_empty() || text.len() > 44 || text.chars().any(char::is_whitespace) {
        return None;
    }
    let pubkey = Pubkey::from_str(text).ok()?;
    if pubkey.to_string() != text {
        return None;
    }
    Some(pubkey.to_bytes())
}

/// Render 32 raw bytes as canonical Base58.
pub(crate) fn account_id_from_bytes(bytes: [u8; 32]) -> AccountId {
    AccountId::new(Pubkey::new_from_array(bytes).to_string())
}

/// Encode a length prefix using Solana compact-u16.
pub(crate) fn encode_shortvec(value: usize) -> Result<Vec<u8>, TransactionError> {
    let mut remaining = u16::try_from(value).map_err(|_| TransactionError::TransactionTooLarge)?;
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

/// Serialize one message in canonical Solana wire format.
pub(crate) fn encode_message(message: &RawMessage) -> Result<Vec<u8>, TransactionError> {
    let mut out = Vec::new();
    if message.version == MessageVersion::V0 {
        out.push(0x80);
    }
    encode_header(message.header, &mut out);

    out.extend_from_slice(&encode_shortvec(message.account_keys.len())?);
    for key in &message.account_keys {
        out.extend_from_slice(key);
    }
    out.extend_from_slice(&message.recent_blockhash);

    out.extend_from_slice(&encode_shortvec(message.instructions.len())?);
    for instruction in &message.instructions {
        out.push(instruction.program_id_index);
        out.extend_from_slice(&encode_shortvec(instruction.accounts.len())?);
        out.extend_from_slice(&instruction.accounts);
        out.extend_from_slice(&encode_shortvec(instruction.data.len())?);
        out.extend_from_slice(&instruction.data);
    }

    if message.version == MessageVersion::V0 {
        out.extend_from_slice(&encode_shortvec(message.lookups.len())?);
        for lookup in &message.lookups {
            out.extend_from_slice(&lookup.account_key);
            out.extend_from_slice(&encode_shortvec(lookup.writable_indexes.len())?);
            out.extend_from_slice(&lookup.writable_indexes);
            out.extend_from_slice(&encode_shortvec(lookup.readonly_indexes.len())?);
            out.extend_from_slice(&lookup.readonly_indexes);
        }
    }
    Ok(out)
}

/// Serialized size of a signed transaction with `signatures` signatures.
pub(crate) fn signed_transaction_size(message_bytes: usize, signatures: usize) -> usize {
    // Compact-u16 of up to 256 is at most two bytes, plus 64 bytes per
    // signature. The caller caps signatures at 256.
    let prefix = if signatures < 128 { 1 } else { 2 };
    prefix + signatures.saturating_mul(64) + message_bytes
}

/// Bounded reader with byte bounds checks and fixed error mapping.
pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
    error: TransactionError,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8], error: TransactionError) -> Self {
        Self {
            bytes,
            offset: 0,
            error,
        }
    }

    pub(crate) fn offset(&self) -> usize {
        self.offset
    }

    pub(crate) fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.offset)
    }

    pub(crate) fn finish(self) -> Result<(), TransactionError> {
        if self.offset == self.bytes.len() {
            Ok(())
        } else {
            Err(self.error)
        }
    }

    pub(crate) fn read_u8(&mut self) -> Result<u8, TransactionError> {
        let value = *self.bytes.get(self.offset).ok_or(self.error)?;
        self.offset += 1;
        Ok(value)
    }

    pub(crate) fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], TransactionError> {
        if len > self.remaining() {
            return Err(self.error);
        }
        let start = self.offset;
        self.offset += len;
        Ok(&self.bytes[start..self.offset])
    }

    pub(crate) fn read_array<const N: usize>(&mut self) -> Result<[u8; N], TransactionError> {
        let slice = self.read_bytes(N)?;
        let mut out = [0u8; N];
        out.copy_from_slice(slice);
        Ok(out)
    }

    pub(crate) fn read_shortvec(&mut self) -> Result<usize, TransactionError> {
        let mut value: u32 = 0;
        for index in 0..3 {
            let byte = self.read_u8()?;
            value |= u32::from(byte & 0x7f) << (7 * index);
            if byte & 0x80 == 0 {
                if index > 0 && byte == 0 {
                    return Err(self.error);
                }
                if value as usize > MAX_SHORTVEC {
                    return Err(self.error);
                }
                return Ok(value as usize);
            }
        }
        Err(self.error)
    }
}

/// Decode one serialized message (legacy or v0). Unknown versions and
/// non-canonical encodings are rejected.
pub(crate) fn decode_raw_message(bytes: &[u8]) -> Result<RawMessage, TransactionError> {
    if bytes.is_empty() || bytes.len() > MAX_TRANSACTION_BYTES {
        return Err(if bytes.is_empty() {
            TransactionError::MalformedMessage
        } else {
            TransactionError::TransactionTooLarge
        });
    }
    let first = bytes[0];
    let (version, start) = if first & 0x80 != 0 {
        if first & 0x7f != 0 {
            return Err(TransactionError::UnsupportedMessageVersion);
        }
        (MessageVersion::V0, 1)
    } else {
        (MessageVersion::Legacy, 0)
    };
    let mut reader = Reader::new(&bytes[start..], TransactionError::MalformedMessage);
    let header_bytes = reader.read_array::<3>()?;
    let header = decode_header(header_bytes);

    let key_count = reader.read_shortvec()?;
    if key_count > 256 {
        return Err(TransactionError::TooManyAccounts);
    }
    if key_count.saturating_mul(32) > reader.remaining() {
        return Err(TransactionError::MalformedMessage);
    }
    let mut account_keys = Vec::with_capacity(key_count);
    for _ in 0..key_count {
        account_keys.push(reader.read_array::<32>()?);
    }
    let recent_blockhash = reader.read_array::<32>()?;

    let instruction_count = reader.read_shortvec()?;
    // Each instruction needs at least three bytes (program index + two empty
    // compact-u16 lengths).
    if instruction_count > reader.remaining() {
        return Err(TransactionError::MalformedMessage);
    }
    let mut instructions = Vec::with_capacity(instruction_count);
    for _ in 0..instruction_count {
        let program_id_index = reader.read_u8()?;
        let accounts_len = reader.read_shortvec()?;
        if accounts_len > reader.remaining() {
            return Err(TransactionError::MalformedMessage);
        }
        let accounts = reader.read_bytes(accounts_len)?.to_vec();
        let data_len = reader.read_shortvec()?;
        if data_len > reader.remaining() {
            return Err(TransactionError::MalformedMessage);
        }
        let data = reader.read_bytes(data_len)?.to_vec();
        instructions.push(RawInstruction {
            program_id_index,
            accounts,
            data,
        });
    }

    let mut lookups = Vec::new();
    if version == MessageVersion::V0 {
        let lookup_count = reader.read_shortvec()?;
        if lookup_count > reader.remaining() {
            return Err(TransactionError::MalformedMessage);
        }
        lookups.reserve(lookup_count);
        for _ in 0..lookup_count {
            let account_key = reader.read_array::<32>()?;
            let writable_len = reader.read_shortvec()?;
            if writable_len > reader.remaining() {
                return Err(TransactionError::MalformedMessage);
            }
            let writable_indexes = reader.read_bytes(writable_len)?.to_vec();
            let readonly_len = reader.read_shortvec()?;
            if readonly_len > reader.remaining() {
                return Err(TransactionError::MalformedMessage);
            }
            let readonly_indexes = reader.read_bytes(readonly_len)?.to_vec();
            lookups.push(RawLookup {
                account_key,
                writable_indexes,
                readonly_indexes,
            });
        }
    }
    reader.finish()?;

    let message = RawMessage {
        version,
        header,
        account_keys,
        recent_blockhash,
        instructions,
        lookups,
    };
    validate_raw_message(&message)?;
    Ok(message)
}

pub(crate) fn validate_raw_message(message: &RawMessage) -> Result<(), TransactionError> {
    let static_len = message.account_keys.len();
    if message.header.num_required_signatures == 0 {
        return Err(TransactionError::MissingSigner);
    }
    if static_len == 0 || static_len > 256 {
        return Err(if static_len > 256 {
            TransactionError::TooManyAccounts
        } else {
            TransactionError::MalformedMessage
        });
    }
    if message.header.num_readonly_signed_accounts >= message.header.num_required_signatures {
        return Err(TransactionError::MalformedMessage);
    }
    if usize::from(message.header.num_required_signatures)
        + usize::from(message.header.num_readonly_unsigned_accounts)
        > static_len
    {
        return Err(TransactionError::MalformedMessage);
    }

    let mut static_seen = std::collections::BTreeSet::new();
    for key in &message.account_keys {
        if !static_seen.insert(*key) {
            return Err(TransactionError::DuplicateAccountConflict);
        }
    }

    let mut dynamic_count = 0usize;
    for lookup in &message.lookups {
        let count = lookup
            .writable_indexes
            .len()
            .saturating_add(lookup.readonly_indexes.len());
        if count == 0 {
            return Err(TransactionError::MalformedMessage);
        }
        dynamic_count = dynamic_count.saturating_add(count);
    }
    let total_accounts = static_len.saturating_add(dynamic_count);
    if total_accounts > 256 {
        return Err(TransactionError::TooManyAccounts);
    }

    for instruction in &message.instructions {
        let program_index = usize::from(instruction.program_id_index);
        if program_index >= static_len {
            return Err(TransactionError::MalformedMessage);
        }
        if program_index == 0 {
            return Err(TransactionError::FeePayerIsProgram);
        }
        for account in &instruction.accounts {
            if usize::from(*account) >= total_accounts {
                return Err(TransactionError::MalformedMessage);
            }
        }
    }
    Ok(())
}

/// Decode a signed transaction: compact-u16 signature count, fixed 64-byte
/// signatures, then one message. Signatures are not verified here.
pub(crate) fn decode_raw_transaction(
    bytes: &[u8],
) -> Result<(Vec<[u8; 64]>, RawMessage), TransactionError> {
    if bytes.is_empty() {
        return Err(TransactionError::MalformedTransaction);
    }
    if bytes.len() > MAX_TRANSACTION_BYTES {
        return Err(TransactionError::TransactionTooLarge);
    }
    let mut reader = Reader::new(bytes, TransactionError::MalformedTransaction);
    let signature_count = reader.read_shortvec()?;
    if signature_count == 0 {
        return Err(TransactionError::MalformedTransaction);
    }
    if signature_count.saturating_mul(64) > reader.remaining() {
        return Err(TransactionError::MalformedTransaction);
    }
    let mut signatures = Vec::with_capacity(signature_count);
    for _ in 0..signature_count {
        signatures.push(reader.read_array::<64>()?);
    }
    let message_offset = reader.offset();
    let message_slice = &bytes[message_offset..];
    let message = decode_raw_message(message_slice)?;
    if signatures.len() != usize::from(message.header.num_required_signatures) {
        return Err(TransactionError::MalformedTransaction);
    }
    Ok((signatures, message))
}
