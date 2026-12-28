//! Circle CCTP V2 message and burn body parsing.
//!
//! Layouts follow the deployed MessageTransmitterV2 `Message` (148-byte
//! header) and TokenMessengerMinterV2 `BurnMessage` (228-byte fixed body plus
//! hook data). Only exact lengths and canonical 32-byte fields are accepted.

use uniclaviger_data::bridge::{BridgeError, BridgeErrorCode, BridgeStage, CctpDomain};
use uniclaviger_data::write::MAX_TRANSACTION_BYTES;

use crate::program::{self, bridge_error};

pub(crate) const MESSAGE_HEADER_LEN: usize = 148;
pub(crate) const BURN_BODY_FIXED_LEN: usize = 228;
const VERSION_OFFSET: usize = 0;
const SOURCE_DOMAIN_OFFSET: usize = 4;
const DESTINATION_DOMAIN_OFFSET: usize = 8;
const NONCE_OFFSET: usize = 12;
const SENDER_OFFSET: usize = 44;
const RECIPIENT_OFFSET: usize = 76;
const DESTINATION_CALLER_OFFSET: usize = 108;
const MIN_FINALITY_OFFSET: usize = 140;
const FINALITY_EXECUTED_OFFSET: usize = 144;
const BODY_OFFSET: usize = 148;

const BURN_VERSION_OFFSET: usize = 0;
const BURN_TOKEN_OFFSET: usize = 4;
const MINT_RECIPIENT_OFFSET: usize = 36;
const AMOUNT_OFFSET: usize = 68;
const MESSAGE_SENDER_OFFSET: usize = 100;
const MAX_FEE_OFFSET: usize = 132;
const FEE_EXECUTED_OFFSET: usize = 164;
const EXPIRATION_BLOCK_OFFSET: usize = 196;
const HOOK_DATA_OFFSET: usize = 228;
const UINT256_PREFIX_LEN: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedMessage {
    pub(crate) version: u32,
    pub(crate) source_domain: CctpDomain,
    pub(crate) destination_domain: CctpDomain,
    pub(crate) nonce: [u8; 32],
    pub(crate) sender: [u8; 32],
    pub(crate) recipient: [u8; 32],
    pub(crate) destination_caller: [u8; 32],
    pub(crate) min_finality_threshold: u32,
    pub(crate) finality_threshold_executed: u32,
    pub(crate) burn_message_version: u32,
    pub(crate) burn_token: [u8; 32],
    pub(crate) mint_recipient: [u8; 32],
    pub(crate) amount_base_units: u64,
    pub(crate) message_sender: [u8; 32],
    pub(crate) max_fee_base_units: u64,
    pub(crate) fee_executed_base_units: u64,
    pub(crate) expiration_block: u64,
    pub(crate) hook_data: Vec<u8>,
    pub(crate) raw: Vec<u8>,
}

fn malformed() -> BridgeError {
    bridge_error(
        BridgeErrorCode::InvalidInput,
        BridgeStage::Precheck,
        false,
        "provide a complete canonical CCTP V2 message",
    )
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, BridgeError> {
    let slice = bytes.get(offset..offset + 4).ok_or_else(malformed)?;
    Ok(u32::from_be_bytes(
        slice.try_into().map_err(|_| malformed())?,
    ))
}

fn read_array<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N], BridgeError> {
    let slice = bytes.get(offset..offset + N).ok_or_else(malformed)?;
    let mut out = [0u8; N];
    out.copy_from_slice(slice);
    Ok(out)
}

fn read_uint_with_prefix(bytes: &[u8], offset: usize) -> Result<u64, BridgeError> {
    let prefix = bytes
        .get(offset..offset + UINT256_PREFIX_LEN)
        .ok_or_else(malformed)?;
    if prefix.iter().any(|byte| *byte != 0) {
        return Err(malformed());
    }
    let slice = bytes
        .get(offset + UINT256_PREFIX_LEN..offset + UINT256_PREFIX_LEN + 8)
        .ok_or_else(malformed)?;
    Ok(u64::from_be_bytes(
        slice.try_into().map_err(|_| malformed())?,
    ))
}

/// Parse the exact outer CCTP V2 message and its native-USDC burn body.
pub(crate) fn parse_message(bytes: &[u8]) -> Result<ParsedMessage, BridgeError> {
    if bytes.len() < MESSAGE_HEADER_LEN + HOOK_DATA_OFFSET || bytes.len() > MAX_TRANSACTION_BYTES {
        return Err(malformed());
    }
    let version = read_u32(bytes, VERSION_OFFSET)?;
    if version != program::MESSAGE_VERSION {
        return Err(bridge_error(
            BridgeErrorCode::ProtocolVersionUnsupported,
            BridgeStage::Precheck,
            false,
            "only CCTP message version 1 is supported",
        ));
    }
    let source_domain =
        CctpDomain::new(read_u32(bytes, SOURCE_DOMAIN_OFFSET)?).map_err(|_| malformed())?;
    let destination_domain =
        CctpDomain::new(read_u32(bytes, DESTINATION_DOMAIN_OFFSET)?).map_err(|_| malformed())?;
    let nonce = read_array::<32>(bytes, NONCE_OFFSET)?;
    let sender = read_array::<32>(bytes, SENDER_OFFSET)?;
    let recipient = read_array::<32>(bytes, RECIPIENT_OFFSET)?;
    let destination_caller = read_array::<32>(bytes, DESTINATION_CALLER_OFFSET)?;
    let min_finality_threshold = read_u32(bytes, MIN_FINALITY_OFFSET)?;
    let finality_threshold_executed = read_u32(bytes, FINALITY_EXECUTED_OFFSET)?;

    let body = &bytes[BODY_OFFSET..];
    if body.len() < BURN_BODY_FIXED_LEN {
        return Err(malformed());
    }
    let burn_message_version = read_u32(body, BURN_VERSION_OFFSET)?;
    if burn_message_version != program::MESSAGE_BODY_VERSION {
        return Err(bridge_error(
            BridgeErrorCode::ProtocolVersionUnsupported,
            BridgeStage::Precheck,
            false,
            "only CCTP burn message body version 1 is supported",
        ));
    }
    let burn_token = read_array::<32>(body, BURN_TOKEN_OFFSET)?;
    let mint_recipient = read_array::<32>(body, MINT_RECIPIENT_OFFSET)?;
    let amount_base_units = read_uint_with_prefix(body, AMOUNT_OFFSET)?;
    let message_sender = read_array::<32>(body, MESSAGE_SENDER_OFFSET)?;
    let max_fee_base_units = read_uint_with_prefix(body, MAX_FEE_OFFSET)?;
    let fee_executed_base_units = read_uint_with_prefix(body, FEE_EXECUTED_OFFSET)?;
    let expiration_block = read_uint_with_prefix(body, EXPIRATION_BLOCK_OFFSET)?;
    let hook_data = body[HOOK_DATA_OFFSET..].to_vec();

    if amount_base_units == 0
        || fee_executed_base_units >= amount_base_units
        || fee_executed_base_units > max_fee_base_units
    {
        return Err(malformed());
    }

    Ok(ParsedMessage {
        version,
        source_domain,
        destination_domain,
        nonce,
        sender,
        recipient,
        destination_caller,
        min_finality_threshold,
        finality_threshold_executed,
        burn_message_version,
        burn_token,
        mint_recipient,
        amount_base_units,
        message_sender,
        max_fee_base_units,
        fee_executed_base_units,
        expiration_block,
        hook_data,
        raw: bytes.to_vec(),
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn format_message(
    version: u32,
    source_domain: u32,
    destination_domain: u32,
    nonce: [u8; 32],
    sender: [u8; 32],
    recipient: [u8; 32],
    destination_caller: [u8; 32],
    min_finality_threshold: u32,
    finality_threshold_executed: u32,
    burn_token: [u8; 32],
    mint_recipient: [u8; 32],
    amount: u64,
    message_sender: [u8; 32],
    max_fee: u64,
    fee_executed: u64,
    expiration_block: u64,
    hook_data: &[u8],
) -> Vec<u8> {
    let body_len = HOOK_DATA_OFFSET + hook_data.len();
    let mut out = vec![0u8; BODY_OFFSET + body_len];
    out[VERSION_OFFSET..SOURCE_DOMAIN_OFFSET].copy_from_slice(&version.to_be_bytes());
    out[SOURCE_DOMAIN_OFFSET..DESTINATION_DOMAIN_OFFSET]
        .copy_from_slice(&source_domain.to_be_bytes());
    out[DESTINATION_DOMAIN_OFFSET..NONCE_OFFSET].copy_from_slice(&destination_domain.to_be_bytes());
    out[NONCE_OFFSET..SENDER_OFFSET].copy_from_slice(&nonce);
    out[SENDER_OFFSET..RECIPIENT_OFFSET].copy_from_slice(&sender);
    out[RECIPIENT_OFFSET..DESTINATION_CALLER_OFFSET].copy_from_slice(&recipient);
    out[DESTINATION_CALLER_OFFSET..MIN_FINALITY_OFFSET].copy_from_slice(&destination_caller);
    out[MIN_FINALITY_OFFSET..FINALITY_EXECUTED_OFFSET]
        .copy_from_slice(&min_finality_threshold.to_be_bytes());
    out[FINALITY_EXECUTED_OFFSET..BODY_OFFSET]
        .copy_from_slice(&finality_threshold_executed.to_be_bytes());

    let body = &mut out[BODY_OFFSET..];
    body[BURN_VERSION_OFFSET..BURN_TOKEN_OFFSET].copy_from_slice(&1u32.to_be_bytes());
    body[BURN_TOKEN_OFFSET..MINT_RECIPIENT_OFFSET].copy_from_slice(&burn_token);
    body[MINT_RECIPIENT_OFFSET..AMOUNT_OFFSET].copy_from_slice(&mint_recipient);
    body[AMOUNT_OFFSET + UINT256_PREFIX_LEN..MESSAGE_SENDER_OFFSET]
        .copy_from_slice(&amount.to_be_bytes());
    body[MESSAGE_SENDER_OFFSET..MAX_FEE_OFFSET].copy_from_slice(&message_sender);
    body[MAX_FEE_OFFSET + UINT256_PREFIX_LEN..FEE_EXECUTED_OFFSET]
        .copy_from_slice(&max_fee.to_be_bytes());
    body[FEE_EXECUTED_OFFSET + UINT256_PREFIX_LEN..EXPIRATION_BLOCK_OFFSET]
        .copy_from_slice(&fee_executed.to_be_bytes());
    body[EXPIRATION_BLOCK_OFFSET + UINT256_PREFIX_LEN..HOOK_DATA_OFFSET]
        .copy_from_slice(&expiration_block.to_be_bytes());
    if !hook_data.is_empty() {
        body[HOOK_DATA_OFFSET..].copy_from_slice(hook_data);
    }
    out
}

pub(crate) fn burn_message_len(amount: u64, max_fee: u64) -> usize {
    format_message(
        1,
        5,
        0,
        [0u8; 32],
        [0u8; 32],
        [0u8; 32],
        [0u8; 32],
        2_000,
        2_000,
        [0u8; 32],
        [0u8; 32],
        amount,
        [0u8; 32],
        max_fee,
        0,
        0,
        &[],
    )
    .len()
}
