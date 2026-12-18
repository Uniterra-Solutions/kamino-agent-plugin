//! Solana message and signed-transaction decoding with address-table
//! decompression and canonical validation.

use std::collections::{BTreeMap, BTreeSet};

use kamino_agent_data::write::{MessageDigest, SignatureBytes};
use sha2::{Digest, Sha256};

use crate::codec::{
    RawMessage, account_id_from_bytes, decode_raw_message, decode_raw_transaction,
    is_known_program_bytes, parse_account_id,
};
use crate::task::{
    DecodedInstruction, DecodedLookupTable, DecodedMessage, DecodedTransaction, LookupTable,
    MessageVersion, TransactionError,
};

fn prepare_lookup_tables(
    tables: &[LookupTable],
) -> Result<BTreeMap<[u8; 32], Vec<[u8; 32]>>, TransactionError> {
    let mut resolved = BTreeMap::new();
    for table in tables {
        let key = parse_account_id(&table.key)?;
        if table.addresses.len() > 256 {
            return Err(TransactionError::LookupTableInvalid);
        }
        let mut addresses = Vec::with_capacity(table.addresses.len());
        let mut seen = BTreeSet::new();
        for address in &table.addresses {
            let bytes = parse_account_id(address)?;
            if !seen.insert(bytes) {
                return Err(TransactionError::LookupTableInvalid);
            }
            addresses.push(bytes);
        }
        if resolved.insert(key, addresses).is_some() {
            return Err(TransactionError::LookupTableInvalid);
        }
    }
    Ok(resolved)
}

fn digest(bytes: &[u8]) -> MessageDigest {
    let hash = Sha256::digest(bytes);
    let mut array = [0u8; 32];
    array.copy_from_slice(&hash);
    MessageDigest::from_bytes(array)
}

fn decompress(
    message_bytes: &[u8],
    raw: &RawMessage,
    tables: &[LookupTable],
) -> Result<DecodedMessage, TransactionError> {
    let table_map = prepare_lookup_tables(tables)?;

    let mut loaded_writable = Vec::new();
    let mut loaded_readonly = Vec::new();
    let mut decoded_lookups = Vec::with_capacity(raw.lookups.len());

    for lookup in &raw.lookups {
        let addresses = table_map
            .get(&lookup.account_key)
            .ok_or(TransactionError::LookupTableMissing)?;
        let resolve = |index: u8| -> Result<[u8; 32], TransactionError> {
            addresses
                .get(usize::from(index))
                .copied()
                .ok_or(TransactionError::MalformedMessage)
        };
        for index in &lookup.writable_indexes {
            loaded_writable.push(resolve(*index)?);
        }
        for index in &lookup.readonly_indexes {
            loaded_readonly.push(resolve(*index)?);
        }
        decoded_lookups.push(DecodedLookupTable {
            table: account_id_from_bytes(lookup.account_key),
            writable_indexes: lookup.writable_indexes.clone(),
            readonly_indexes: lookup.readonly_indexes.clone(),
        });
    }

    let mut seen: BTreeSet<[u8; 32]> = BTreeSet::new();
    for key in raw
        .account_keys
        .iter()
        .chain(loaded_writable.iter())
        .chain(loaded_readonly.iter())
    {
        if !seen.insert(*key) {
            return Err(TransactionError::DuplicateAccountConflict);
        }
    }

    let mut all_keys =
        Vec::with_capacity(raw.account_keys.len() + loaded_writable.len() + loaded_readonly.len());
    all_keys.extend_from_slice(&raw.account_keys);
    all_keys.extend_from_slice(&loaded_writable);
    all_keys.extend_from_slice(&loaded_readonly);
    if all_keys.len() > 256 {
        return Err(TransactionError::TooManyAccounts);
    }

    let mut instructions = Vec::with_capacity(raw.instructions.len());
    for instruction in &raw.instructions {
        let program_key = raw
            .account_keys
            .get(usize::from(instruction.program_id_index))
            .copied()
            .ok_or(TransactionError::MalformedMessage)?;
        if usize::from(instruction.program_id_index) == 0 {
            return Err(TransactionError::FeePayerIsProgram);
        }
        if !is_known_program_bytes(&program_key) {
            return Err(TransactionError::UnknownProgram);
        }
        let mut accounts = Vec::with_capacity(instruction.accounts.len());
        for index in &instruction.accounts {
            let key = all_keys
                .get(usize::from(*index))
                .copied()
                .ok_or(TransactionError::MalformedMessage)?;
            accounts.push(account_id_from_bytes(key));
        }
        instructions.push(DecodedInstruction {
            program_id: account_id_from_bytes(program_key),
            accounts,
            data: instruction.data.clone(),
        });
    }

    let account_keys = raw
        .account_keys
        .iter()
        .map(|key| account_id_from_bytes(*key))
        .collect();
    let required_signers = raw.account_keys[..usize::from(raw.header.num_required_signatures)]
        .iter()
        .map(|key| account_id_from_bytes(*key))
        .collect();

    Ok(DecodedMessage {
        version: raw.version,
        num_required_signatures: raw.header.num_required_signatures,
        num_readonly_signed_accounts: raw.header.num_readonly_signed_accounts,
        num_readonly_unsigned_accounts: raw.header.num_readonly_unsigned_accounts,
        fee_payer: account_id_from_bytes(raw.account_keys[0]),
        account_keys,
        loaded_writable: loaded_writable
            .iter()
            .map(|key| account_id_from_bytes(*key))
            .collect(),
        loaded_readonly: loaded_readonly
            .iter()
            .map(|key| account_id_from_bytes(*key))
            .collect(),
        required_signers,
        recent_blockhash: account_id_from_bytes(raw.recent_blockhash)
            .as_str()
            .to_string(),
        instructions,
        lookup_tables: decoded_lookups,
        message_digest: digest(message_bytes),
    })
}

pub(crate) fn decode_message_bytes(
    message_bytes: &[u8],
    lookup_tables: &[LookupTable],
) -> Result<DecodedMessage, TransactionError> {
    let raw = decode_raw_message(message_bytes)?;
    if raw.version == MessageVersion::Legacy && !raw.lookups.is_empty() {
        return Err(TransactionError::MalformedMessage);
    }
    decompress(message_bytes, &raw, lookup_tables)
}

pub(crate) fn decode_transaction_bytes(
    transaction_bytes: &[u8],
    lookup_tables: &[LookupTable],
) -> Result<DecodedTransaction, TransactionError> {
    let (signatures, raw) = decode_raw_transaction(transaction_bytes)?;
    let signature_prefix_len = {
        let mut reader =
            crate::codec::Reader::new(transaction_bytes, TransactionError::MalformedTransaction);
        let count = reader.read_shortvec()?;
        let _ = count;
        for _ in 0..count {
            reader.read_bytes(64)?;
        }
        reader.offset()
    };
    let message_bytes = &transaction_bytes[signature_prefix_len..];
    let message = decompress(message_bytes, &raw, lookup_tables)?;
    let signatures = signatures
        .iter()
        .map(|signature| SignatureBytes::from_bytes(*signature))
        .collect();
    Ok(DecodedTransaction {
        signatures,
        message,
    })
}

/// Parse raw message header/static key information for signature verification
/// without resolving lookup tables.
pub(crate) fn decode_message_for_verification(
    message_bytes: &[u8],
) -> Result<(u8, [u8; 32]), TransactionError> {
    let raw = decode_raw_message(message_bytes)?;
    let fee_payer = *raw
        .account_keys
        .first()
        .ok_or(TransactionError::MalformedMessage)?;
    Ok((raw.header.num_required_signatures, fee_payer))
}
