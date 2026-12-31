//! CCTP V2 receipt event extraction.
//!
//! Logs are matched only on the profile's exact TokenMessengerV2 or
//! MessageTransmitterV2 emitter and exact event topic. Extracted values are
//! validated against the profile (source/destination domain and native USDC)
//! so a receipt from the other EVM profile or an unrelated contract cannot be
//! substituted. No event is inferred from a reverted receipt or a removed log.

use uniclaviger_data::bridge::{
    BridgeChain, CCTP_DOMAIN_SOLANA, EvmAddress, MAX_BRIDGE_TRANSACTION_BYTES, UsdcAmount,
};
use uniclaviger_kernel::machine;

use crate::calldata::EvmU256;
use crate::encode::keccak256;
use crate::receipt::{EvmLog, EvmReceipt, ReceiptStatus};
use crate::{EvmError, EvmProfile};

/// Keccak-256 topic of `MessageSent(bytes)`.
pub const MESSAGE_SENT_TOPIC: [u8; 32] = [
    0x8c, 0x52, 0x61, 0x66, 0x86, 0x96, 0xce, 0x22, 0x75, 0x89, 0x10, 0xd0, 0x5b, 0xab, 0x8f, 0x18,
    0x6d, 0x6e, 0xb2, 0x47, 0xce, 0xac, 0x2a, 0xf2, 0xe8, 0x2c, 0x7d, 0xc1, 0x76, 0x69, 0xb0, 0x36,
];
/// Keccak-256 topic of
/// `DepositForBurn(address,uint256,address,bytes32,uint32,bytes32,bytes32,uint256,uint32)`.
pub const DEPOSIT_FOR_BURN_TOPIC: [u8; 32] = [
    0x8e, 0xa5, 0xfc, 0x60, 0x08, 0xcc, 0x4a, 0x01, 0x56, 0x33, 0xcf, 0x5e, 0xe1, 0x42, 0x97, 0xd2,
    0x35, 0x7f, 0x28, 0x9c, 0x77, 0xb5, 0x4e, 0x9b, 0x75, 0x5e, 0x86, 0x44, 0x0f, 0xde, 0x2f, 0x51,
];
/// Keccak-256 topic of
/// `MessageReceived(address,uint32,uint64,bytes32,uint32,bytes32,bytes)`.
pub const MESSAGE_RECEIVED_TOPIC: [u8; 32] = [
    0xa4, 0x47, 0x19, 0x55, 0x85, 0xec, 0x47, 0xfc, 0xb5, 0xf5, 0x8b, 0x15, 0x66, 0xa7, 0xd4, 0x94,
    0x89, 0x9e, 0x08, 0xd5, 0x99, 0xfd, 0x46, 0x2c, 0x64, 0x72, 0x9e, 0xb7, 0x16, 0x3e, 0x44, 0x2e,
];

const CCTP_HEADER_BYTES: usize = 148;
const CCTP_BURN_BODY_BYTES: usize = 228;
const CCTP_MESSAGE_BYTES: usize = CCTP_HEADER_BYTES + CCTP_BURN_BODY_BYTES;

/// Extracted TokenMessengerV2 `DepositForBurn` event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepositForBurnEvent {
    emitter: EvmAddress,
    log_index: u64,
    burn_token: EvmAddress,
    amount: EvmU256,
    depositor: EvmAddress,
    mint_recipient: [u8; 32],
    destination_domain: u32,
    destination_token_messenger: [u8; 32],
    destination_caller: [u8; 32],
    max_fee: EvmU256,
    min_finality_threshold: u32,
}

impl DepositForBurnEvent {
    pub fn emitter(&self) -> &EvmAddress {
        &self.emitter
    }

    pub fn log_index(&self) -> u64 {
        self.log_index
    }

    pub fn burn_token(&self) -> &EvmAddress {
        &self.burn_token
    }

    pub fn amount(&self) -> EvmU256 {
        self.amount
    }

    pub fn depositor(&self) -> &EvmAddress {
        &self.depositor
    }

    pub fn mint_recipient(&self) -> [u8; 32] {
        self.mint_recipient
    }

    pub fn destination_domain(&self) -> u32 {
        self.destination_domain
    }

    pub fn destination_token_messenger(&self) -> [u8; 32] {
        self.destination_token_messenger
    }

    pub fn destination_caller(&self) -> [u8; 32] {
        self.destination_caller
    }

    pub fn max_fee(&self) -> EvmU256 {
        self.max_fee
    }

    pub fn min_finality_threshold(&self) -> u32 {
        self.min_finality_threshold
    }
}

/// Extracted MessageTransmitterV2 `MessageSent` event carrying the CCTP V2
/// burn message bytes and the decoded header/body binding fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BurnMessageEvent {
    emitter: EvmAddress,
    log_index: u64,
    message: Vec<u8>,
    message_hash: [u8; 32],
    source_domain: u32,
    destination_domain: u32,
    nonce: [u8; 32],
    sender: [u8; 32],
    recipient: [u8; 32],
    destination_caller: [u8; 32],
    min_finality_threshold: u32,
    finality_threshold_executed: u32,
    burn_token: EvmAddress,
    mint_recipient: [u8; 32],
    amount: EvmU256,
    message_sender: [u8; 32],
    max_fee: EvmU256,
    fee_executed: EvmU256,
    expiration_block: EvmU256,
}

impl BurnMessageEvent {
    pub fn emitter(&self) -> &EvmAddress {
        &self.emitter
    }

    pub fn log_index(&self) -> u64 {
        self.log_index
    }

    pub fn message(&self) -> &[u8] {
        &self.message
    }

    pub fn message_hash(&self) -> [u8; 32] {
        self.message_hash
    }

    pub fn source_domain(&self) -> u32 {
        self.source_domain
    }

    pub fn destination_domain(&self) -> u32 {
        self.destination_domain
    }

    pub fn nonce(&self) -> [u8; 32] {
        self.nonce
    }

    pub fn sender(&self) -> [u8; 32] {
        self.sender
    }

    pub fn recipient(&self) -> [u8; 32] {
        self.recipient
    }

    pub fn destination_caller(&self) -> [u8; 32] {
        self.destination_caller
    }

    pub fn min_finality_threshold(&self) -> u32 {
        self.min_finality_threshold
    }

    pub fn finality_threshold_executed(&self) -> u32 {
        self.finality_threshold_executed
    }

    pub fn burn_token(&self) -> &EvmAddress {
        &self.burn_token
    }

    pub fn mint_recipient(&self) -> [u8; 32] {
        self.mint_recipient
    }

    pub fn amount(&self) -> EvmU256 {
        self.amount
    }

    pub fn message_sender(&self) -> [u8; 32] {
        self.message_sender
    }

    pub fn max_fee(&self) -> EvmU256 {
        self.max_fee
    }

    pub fn fee_executed(&self) -> EvmU256 {
        self.fee_executed
    }

    pub fn expiration_block(&self) -> EvmU256 {
        self.expiration_block
    }
}

/// Extracted MessageTransmitterV2 `MessageReceived` event on an EVM
/// destination receipt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageReceivedEvent {
    emitter: EvmAddress,
    log_index: u64,
    caller: EvmAddress,
    source_domain: u32,
    nonce: u64,
    sender: [u8; 32],
    destination_domain: u32,
    recipient: [u8; 32],
    message_body: Vec<u8>,
    message_body_hash: [u8; 32],
}

impl MessageReceivedEvent {
    pub fn emitter(&self) -> &EvmAddress {
        &self.emitter
    }

    pub fn log_index(&self) -> u64 {
        self.log_index
    }

    pub fn caller(&self) -> &EvmAddress {
        &self.caller
    }

    pub fn source_domain(&self) -> u32 {
        self.source_domain
    }

    pub fn nonce(&self) -> u64 {
        self.nonce
    }

    pub fn sender(&self) -> [u8; 32] {
        self.sender
    }

    pub fn destination_domain(&self) -> u32 {
        self.destination_domain
    }

    pub fn recipient(&self) -> [u8; 32] {
        self.recipient
    }

    pub fn message_body(&self) -> &[u8] {
        &self.message_body
    }

    pub fn message_body_hash(&self) -> [u8; 32] {
        self.message_body_hash
    }
}

fn word_u32(word: &[u8]) -> Result<u32, EvmError> {
    if word.len() != 32 || word[..28].iter().any(|byte| *byte != 0) {
        return Err(EvmError::EventMismatch);
    }
    let mut value = [0u8; 4];
    value.copy_from_slice(&word[28..32]);
    Ok(u32::from_be_bytes(value))
}

fn word_u64(word: &[u8]) -> Result<u64, EvmError> {
    if word.len() != 32 || word[..24].iter().any(|byte| *byte != 0) {
        return Err(EvmError::EventMismatch);
    }
    let mut value = [0u8; 8];
    value.copy_from_slice(&word[24..32]);
    Ok(u64::from_be_bytes(value))
}

fn word_u256(word: &[u8]) -> Result<EvmU256, EvmError> {
    let bytes: [u8; 32] = word.try_into().map_err(|_| EvmError::EventMismatch)?;
    Ok(EvmU256::from_be_bytes(bytes))
}

fn word_address(word: &[u8]) -> Result<EvmAddress, EvmError> {
    if word.len() != 32 || word[..12].iter().any(|byte| *byte != 0) {
        return Err(EvmError::EventMismatch);
    }
    let mut address = [0u8; 20];
    address.copy_from_slice(&word[12..32]);
    EvmAddress::from_bytes(address).map_err(|_| EvmError::EventMismatch)
}

fn word_bytes32(word: &[u8]) -> Result<[u8; 32], EvmError> {
    word.try_into().map_err(|_| EvmError::EventMismatch)
}

fn validate_receipt_for_events(receipt: &EvmReceipt) -> Result<(), EvmError> {
    if receipt.status() != ReceiptStatus::Success {
        return Err(EvmError::ReceiptReverted);
    }
    Ok(())
}

fn matching_log<'a>(
    receipt: &'a EvmReceipt,
    emitter: &EvmAddress,
    topic: &[u8; 32],
) -> Result<&'a EvmLog, EvmError> {
    let mut found = None;
    for log in receipt.logs() {
        if log.address() == emitter && log.topics().first().copied().as_ref() == Some(topic) {
            if log.removed() {
                return Err(EvmError::EventMismatch);
            }
            if found.is_some() {
                return Err(EvmError::MultipleEvents);
            }
            found = Some(log);
        }
    }
    found.ok_or(EvmError::EventNotFound)
}

/// Extract the single `DepositForBurn` event from the profile's TokenMessengerV2.
fn extract_deposit_for_burn(
    profile: &EvmProfile,
    receipt: &EvmReceipt,
) -> Result<DepositForBurnEvent, EvmError> {
    validate_receipt_for_events(receipt)?;
    let log = matching_log(
        receipt,
        &profile.token_messenger_v2(),
        &DEPOSIT_FOR_BURN_TOPIC,
    )?;
    if log.topics().len() != 3 || log.data().len() != 7 * 32 {
        return Err(EvmError::EventMismatch);
    }
    let burn_token = word_address(&log.topics()[1])?;
    let depositor = word_address(&log.topics()[2])?;
    profile
        .verify_native_usdc_address(&burn_token)
        .map_err(|_| EvmError::EventMismatch)?;
    let data = log.data();
    let amount = word_u256(&data[0..32])?;
    let mint_recipient = word_bytes32(&data[32..64])?;
    let destination_domain = word_u32(&data[64..96])?;
    if destination_domain != CCTP_DOMAIN_SOLANA {
        return Err(EvmError::EventMismatch);
    }
    let destination_token_messenger = word_bytes32(&data[96..128])?;
    let destination_caller = word_bytes32(&data[128..160])?;
    let max_fee = word_u256(&data[160..192])?;
    let min_finality_threshold = word_u32(&data[192..224])?;
    let units = amount.as_u64().ok_or(EvmError::EventMismatch)?;
    if units == 0 || units > uniclaviger_data::bridge::MAX_BRIDGE_USDC_BASE_UNITS {
        return Err(EvmError::EventMismatch);
    }
    Ok(DepositForBurnEvent {
        emitter: log.address().clone(),
        log_index: log.log_index(),
        burn_token,
        amount,
        depositor,
        mint_recipient,
        destination_domain,
        destination_token_messenger,
        destination_caller,
        max_fee,
        min_finality_threshold,
    })
}

fn decode_single_bytes(data: &[u8], max_bytes: usize) -> Result<Vec<u8>, EvmError> {
    if data.len() < 2 * 32 || data.len() % 32 != 0 {
        return Err(EvmError::EventMismatch);
    }
    let offset = word_u64(&data[0..32])?;
    if offset != 32 {
        return Err(EvmError::EventMismatch);
    }
    let length = word_u64(&data[32..64])?;
    let length = usize::try_from(length).map_err(|_| EvmError::EventMismatch)?;
    if length > max_bytes {
        return Err(EvmError::EventMismatch);
    }
    let padded = length
        .checked_add(31)
        .map(|value| (value / 32) * 32)
        .ok_or(EvmError::EventMismatch)?;
    let end = 64usize.checked_add(padded).ok_or(EvmError::EventMismatch)?;
    if end != data.len() {
        return Err(EvmError::EventMismatch);
    }
    if data[64 + length..end].iter().any(|byte| *byte != 0) {
        return Err(EvmError::EventMismatch);
    }
    Ok(data[64..64 + length].to_vec())
}

fn be_u32(bytes: &[u8]) -> u32 {
    let mut value = [0u8; 4];
    value.copy_from_slice(bytes);
    u32::from_be_bytes(value)
}

fn validate_burn_message(
    profile: &EvmProfile,
    message: &[u8],
) -> Result<BurnMessageEvent, EvmError> {
    if message.len() != CCTP_MESSAGE_BYTES {
        return Err(EvmError::EventMismatch);
    }
    if be_u32(&message[0..4]) != 1
        || be_u32(&message[CCTP_HEADER_BYTES..CCTP_HEADER_BYTES + 4]) != 1
    {
        return Err(EvmError::EventMismatch);
    }
    let source_domain = be_u32(&message[4..8]);
    let destination_domain = be_u32(&message[8..12]);
    if source_domain != profile.cctp_domain() || destination_domain != CCTP_DOMAIN_SOLANA {
        return Err(EvmError::EventMismatch);
    }
    let nonce = word_bytes32(&message[12..44])?;
    let sender = word_bytes32(&message[44..76])?;
    let recipient = word_bytes32(&message[76..108])?;
    let destination_caller = word_bytes32(&message[108..140])?;
    let min_finality_threshold = be_u32(&message[140..144]);
    let finality_threshold_executed = be_u32(&message[144..148]);
    let body = &message[CCTP_HEADER_BYTES..];
    let burn_token = word_address(&body[4..36])?;
    profile
        .verify_native_usdc_address(&burn_token)
        .map_err(|_| EvmError::EventMismatch)?;
    let mint_recipient = word_bytes32(&body[36..68])?;
    let amount = word_u256(&body[68..100])?;
    let message_sender = word_bytes32(&body[100..132])?;
    let max_fee = word_u256(&body[132..164])?;
    let fee_executed = word_u256(&body[164..196])?;
    let expiration_block = word_u256(&body[196..228])?;
    let units = amount.as_u64().ok_or(EvmError::EventMismatch)?;
    if units == 0 || units > uniclaviger_data::bridge::MAX_BRIDGE_USDC_BASE_UNITS {
        return Err(EvmError::EventMismatch);
    }
    Ok(BurnMessageEvent {
        emitter: EvmAddress::parse(profile.message_transmitter_v2().as_str())
            .map_err(|_| EvmError::EventMismatch)?,
        log_index: 0,
        message: message.to_vec(),
        message_hash: keccak256(message),
        source_domain,
        destination_domain,
        nonce,
        sender,
        recipient,
        destination_caller,
        min_finality_threshold,
        finality_threshold_executed,
        burn_token,
        mint_recipient,
        amount,
        message_sender,
        max_fee,
        fee_executed,
        expiration_block,
    })
}

/// Extract the single `MessageSent` burn message from the profile's
/// MessageTransmitterV2 and validate its CCTP V2 header/body fields.
fn extract_burn_message(
    profile: &EvmProfile,
    receipt: &EvmReceipt,
) -> Result<BurnMessageEvent, EvmError> {
    validate_receipt_for_events(receipt)?;
    let log = matching_log(
        receipt,
        &profile.message_transmitter_v2(),
        &MESSAGE_SENT_TOPIC,
    )?;
    let message = decode_single_bytes(log.data(), MAX_BRIDGE_TRANSACTION_BYTES)?;
    let mut event = validate_burn_message(profile, &message)?;
    event.emitter = log.address().clone();
    event.log_index = log.log_index();
    Ok(event)
}

/// Extract the single `MessageReceived` event from the profile's
/// MessageTransmitterV2, validating the destination domain matches the profile.
fn extract_receive_event(
    profile: &EvmProfile,
    receipt: &EvmReceipt,
) -> Result<MessageReceivedEvent, EvmError> {
    validate_receipt_for_events(receipt)?;
    let log = matching_log(
        receipt,
        &profile.message_transmitter_v2(),
        &MESSAGE_RECEIVED_TOPIC,
    )?;
    if log.topics().len() != 4 {
        return Err(EvmError::EventMismatch);
    }
    let caller = word_address(&log.topics()[1])?;
    let nonce = word_u64(&log.topics()[2])?;
    let destination_domain = word_u32(&log.topics()[3])?;
    if destination_domain != profile.cctp_domain() {
        return Err(EvmError::EventMismatch);
    }
    let data = log.data();
    if data.len() < 5 * 32 || data.len() % 32 != 0 {
        return Err(EvmError::EventMismatch);
    }
    let source_domain = word_u32(&data[0..32])?;
    let sender = word_bytes32(&data[32..64])?;
    let recipient = word_bytes32(&data[64..96])?;
    let offset = word_u64(&data[96..128])?;
    if offset != 128 {
        return Err(EvmError::EventMismatch);
    }
    let length = word_u64(&data[128..160])?;
    let length = usize::try_from(length).map_err(|_| EvmError::EventMismatch)?;
    if length == 0 || length > MAX_BRIDGE_TRANSACTION_BYTES {
        return Err(EvmError::EventMismatch);
    }
    let padded = length
        .checked_add(31)
        .map(|value| (value / 32) * 32)
        .ok_or(EvmError::EventMismatch)?;
    let end = 160usize
        .checked_add(padded)
        .ok_or(EvmError::EventMismatch)?;
    if end != data.len() {
        return Err(EvmError::EventMismatch);
    }
    if data[160 + length..end].iter().any(|byte| *byte != 0) {
        return Err(EvmError::EventMismatch);
    }
    let body = data[160..160 + length].to_vec();
    if !valid_source_domain_for_evm_destination(profile.chain(), source_domain) {
        return Err(EvmError::EventMismatch);
    }
    Ok(MessageReceivedEvent {
        emitter: log.address().clone(),
        log_index: log.log_index(),
        caller,
        source_domain,
        nonce,
        sender,
        destination_domain,
        recipient,
        message_body_hash: keccak256(&body),
        message_body: body,
    })
}

fn valid_source_domain_for_evm_destination(destination: BridgeChain, source_domain: u32) -> bool {
    match destination {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            source_domain == CCTP_DOMAIN_SOLANA
        }
        BridgeChain::SolanaMainnetBeta => false,
    }
}


machine! {
    /// DecodeAbiBytes operation: decode one ABI-encoded single dynamic
    /// `bytes` argument (offset 32, length, zero-padded body). Every other cell
    /// is an explicit reject returning `None` with no self-loop.
    pub decode_abi_bytes_flow {
        initial: Requested;
        states { Requested, Decoding, Finalizing }
        terminal { Decoded, Rejected }
        events { Begin, DecodeOk, DecodeFailed, ReachDecoded, ReachRejected }
        open {}
        transitions {
            Requested { Begin => Decoding }
            Decoding {
                DecodeOk => Finalizing,
                DecodeFailed => Finalizing,
            }
            Finalizing {
                ReachDecoded => Decoded,
                ReachRejected => Rejected,
            }
        }
        reject {
            Requested { DecodeOk, DecodeFailed, ReachDecoded, ReachRejected }
            Decoding { Begin, ReachDecoded, ReachRejected }
            Finalizing { Begin, DecodeOk, DecodeFailed }
        }
    }
}

/// DecodeAbiBytes answer: decoded dynamic bytes or Rejected for malformed ABI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeAbiBytesOutcome {
    Decoded { bytes: Vec<u8> },
    Rejected,
}

impl DecodeAbiBytesOutcome {
    pub fn terminal_state(&self) -> decode_abi_bytes_flow::State {
        match self {
            Self::Decoded { .. } => decode_abi_bytes_flow::State::Decoded,
            Self::Rejected => decode_abi_bytes_flow::State::Rejected,
        }
    }
}

fn decode_abi_bytes_payload(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 64 || data.len() % 32 != 0 {
        return None;
    }
    let offset = usize::try_from(u64::from_be_bytes(data[24..32].try_into().ok()?)).ok()?;
    if offset != 32 {
        return None;
    }
    let length = usize::try_from(u64::from_be_bytes(data.get(56..64)?.try_into().ok()?)).ok()?;
    if length > MAX_BRIDGE_TRANSACTION_BYTES {
        return None;
    }
    let padded = length.checked_add(31)? / 32 * 32;
    let end = 64usize.checked_add(padded)?;
    if end != data.len() || data[64 + length..end].iter().any(|byte| *byte != 0) {
        return None;
    }
    Some(data[64..64 + length].to_vec())
}

/// The single public DecodeAbiBytes operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DecodeAbiBytesTask;

impl DecodeAbiBytesTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, data: &[u8]) -> DecodeAbiBytesOutcome {
        let mut state = decode_abi_bytes_flow::State::Requested
            .step(decode_abi_bytes_flow::Event::Begin)
            .expect("decode_abi_bytes_flow accepts Begin from Requested");
        match decode_abi_bytes_payload(data) {
            Some(bytes) => {
                state = state
                    .step(decode_abi_bytes_flow::Event::DecodeOk)
                    .expect("decode_abi_bytes_flow declares decoded bytes");
                let terminal = state
                    .step(decode_abi_bytes_flow::Event::ReachDecoded)
                    .expect("decode_abi_bytes_flow reaches Decoded");
                debug_assert_eq!(terminal, decode_abi_bytes_flow::State::Decoded);
                DecodeAbiBytesOutcome::Decoded { bytes }
            }
            None => {
                state = state
                    .step(decode_abi_bytes_flow::Event::DecodeFailed)
                    .expect("decode_abi_bytes_flow declares malformed bytes");
                let terminal = state
                    .step(decode_abi_bytes_flow::Event::ReachRejected)
                    .expect("decode_abi_bytes_flow reaches Rejected");
                debug_assert_eq!(terminal, decode_abi_bytes_flow::State::Rejected);
                DecodeAbiBytesOutcome::Rejected
            }
        }
    }
}


machine! {
    /// ExtractDeposit operation: extract the single matching CCTP V2 event from one
    /// profile-bound receipt. Reverted receipts, missing/removed/mismatched
    /// events and multiple matches keep their original named classifications.
    /// Every other cell is an explicit reject returning `None` with no
    /// self-loop.
    pub extract_deposit_flow {
        initial: Requested;
        states { Requested, Inspecting, Finalizing }
        terminal { Extracted, ReceiptReverted, EventNotFound, EventMismatch, MultipleEvents }
        events { Begin, Found, Reverted, Missing, Mismatch, Multiple, ReachExtracted, ReachReceiptReverted, ReachEventNotFound, ReachEventMismatch, ReachMultipleEvents }
        open {}
        transitions {
            Requested { Begin => Inspecting }
            Inspecting {
                Found => Finalizing,
                Reverted => Finalizing,
                Missing => Finalizing,
                Mismatch => Finalizing,
                Multiple => Finalizing,
            }
            Finalizing {
                ReachExtracted => Extracted,
                ReachReceiptReverted => ReceiptReverted,
                ReachEventNotFound => EventNotFound,
                ReachEventMismatch => EventMismatch,
                ReachMultipleEvents => MultipleEvents,
            }
        }
        reject {
            Requested { Found, Reverted, Missing, Mismatch, Multiple, ReachExtracted, ReachReceiptReverted, ReachEventNotFound, ReachEventMismatch, ReachMultipleEvents }
            Inspecting { Begin, ReachExtracted, ReachReceiptReverted, ReachEventNotFound, ReachEventMismatch, ReachMultipleEvents }
            Finalizing { Begin, Found, Reverted, Missing, Mismatch, Multiple }
        }
    }
}

/// Declared input for the ExtractDeposit operation.
#[derive(Debug, Clone, Copy)]
pub struct ExtractDepositInput<'a> {
    pub profile: &'a EvmProfile,
    pub receipt: &'a EvmReceipt,
}

/// ExtractDeposit answer: the extracted event or the original named receipt/event
/// failure classification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractDepositOutcome {
    Event(DepositForBurnEvent),
    ReceiptReverted,
    EventNotFound,
    EventMismatch,
    MultipleEvents,
}

impl ExtractDepositOutcome {
    pub fn terminal_state(&self) -> extract_deposit_flow::State {
        match self {
            Self::Event(_) => extract_deposit_flow::State::Extracted,
            Self::ReceiptReverted => extract_deposit_flow::State::ReceiptReverted,
            Self::EventNotFound => extract_deposit_flow::State::EventNotFound,
            Self::EventMismatch => extract_deposit_flow::State::EventMismatch,
            Self::MultipleEvents => extract_deposit_flow::State::MultipleEvents,
        }
    }

    pub fn into_result(self) -> Result<DepositForBurnEvent, EvmError> {
        match self {
            Self::Event(event) => Ok(event),
            Self::ReceiptReverted => Err(EvmError::ReceiptReverted),
            Self::EventNotFound => Err(EvmError::EventNotFound),
            Self::EventMismatch => Err(EvmError::EventMismatch),
            Self::MultipleEvents => Err(EvmError::MultipleEvents),
        }
    }

    pub fn event(&self) -> Option<&DepositForBurnEvent> {
        match self {
            Self::Event(event) => Some(event),
            _ => None,
        }
    }
}

/// The single public ExtractDeposit operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ExtractDepositTask;

impl ExtractDepositTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ExtractDepositInput<'_>) -> ExtractDepositOutcome {
        let mut state = extract_deposit_flow::State::Requested
            .step(extract_deposit_flow::Event::Begin)
            .expect("extract_deposit_flow accepts Begin from Requested");
        match extract_deposit_for_burn(input.profile, input.receipt) {
            Ok(event) => {
                state = state
                    .step(extract_deposit_flow::Event::Found)
                    .expect("extract_deposit_flow declares extracted event");
                let terminal = state
                    .step(extract_deposit_flow::Event::ReachExtracted)
                    .expect("extract_deposit_flow reaches Extracted");
                debug_assert_eq!(terminal, extract_deposit_flow::State::Extracted);
                ExtractDepositOutcome::Event(event)
            }
            Err(EvmError::ReceiptReverted) => {
                state = state
                    .step(extract_deposit_flow::Event::Reverted)
                    .expect("extract_deposit_flow declares reverted receipt");
                let terminal = state
                    .step(extract_deposit_flow::Event::ReachReceiptReverted)
                    .expect("extract_deposit_flow reaches ReceiptReverted");
                debug_assert_eq!(terminal, extract_deposit_flow::State::ReceiptReverted);
                ExtractDepositOutcome::ReceiptReverted
            }
            Err(EvmError::EventNotFound) => {
                state = state
                    .step(extract_deposit_flow::Event::Missing)
                    .expect("extract_deposit_flow declares missing event");
                let terminal = state
                    .step(extract_deposit_flow::Event::ReachEventNotFound)
                    .expect("extract_deposit_flow reaches EventNotFound");
                debug_assert_eq!(terminal, extract_deposit_flow::State::EventNotFound);
                ExtractDepositOutcome::EventNotFound
            }
            Err(EvmError::MultipleEvents) => {
                state = state
                    .step(extract_deposit_flow::Event::Multiple)
                    .expect("extract_deposit_flow declares multiple events");
                let terminal = state
                    .step(extract_deposit_flow::Event::ReachMultipleEvents)
                    .expect("extract_deposit_flow reaches MultipleEvents");
                debug_assert_eq!(terminal, extract_deposit_flow::State::MultipleEvents);
                ExtractDepositOutcome::MultipleEvents
            }
            Err(_) => {
                state = state
                    .step(extract_deposit_flow::Event::Mismatch)
                    .expect("extract_deposit_flow declares event mismatch");
                let terminal = state
                    .step(extract_deposit_flow::Event::ReachEventMismatch)
                    .expect("extract_deposit_flow reaches EventMismatch");
                debug_assert_eq!(terminal, extract_deposit_flow::State::EventMismatch);
                ExtractDepositOutcome::EventMismatch
            }
        }
    }
}


machine! {
    /// ExtractBurn operation: extract the single matching CCTP V2 event from one
    /// profile-bound receipt. Reverted receipts, missing/removed/mismatched
    /// events and multiple matches keep their original named classifications.
    /// Every other cell is an explicit reject returning `None` with no
    /// self-loop.
    pub extract_burn_flow {
        initial: Requested;
        states { Requested, Inspecting, Finalizing }
        terminal { Extracted, ReceiptReverted, EventNotFound, EventMismatch, MultipleEvents }
        events { Begin, Found, Reverted, Missing, Mismatch, Multiple, ReachExtracted, ReachReceiptReverted, ReachEventNotFound, ReachEventMismatch, ReachMultipleEvents }
        open {}
        transitions {
            Requested { Begin => Inspecting }
            Inspecting {
                Found => Finalizing,
                Reverted => Finalizing,
                Missing => Finalizing,
                Mismatch => Finalizing,
                Multiple => Finalizing,
            }
            Finalizing {
                ReachExtracted => Extracted,
                ReachReceiptReverted => ReceiptReverted,
                ReachEventNotFound => EventNotFound,
                ReachEventMismatch => EventMismatch,
                ReachMultipleEvents => MultipleEvents,
            }
        }
        reject {
            Requested { Found, Reverted, Missing, Mismatch, Multiple, ReachExtracted, ReachReceiptReverted, ReachEventNotFound, ReachEventMismatch, ReachMultipleEvents }
            Inspecting { Begin, ReachExtracted, ReachReceiptReverted, ReachEventNotFound, ReachEventMismatch, ReachMultipleEvents }
            Finalizing { Begin, Found, Reverted, Missing, Mismatch, Multiple }
        }
    }
}

/// Declared input for the ExtractBurn operation.
#[derive(Debug, Clone, Copy)]
pub struct ExtractBurnInput<'a> {
    pub profile: &'a EvmProfile,
    pub receipt: &'a EvmReceipt,
}

/// ExtractBurn answer: the extracted event or the original named receipt/event
/// failure classification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractBurnOutcome {
    Event(BurnMessageEvent),
    ReceiptReverted,
    EventNotFound,
    EventMismatch,
    MultipleEvents,
}

impl ExtractBurnOutcome {
    pub fn terminal_state(&self) -> extract_burn_flow::State {
        match self {
            Self::Event(_) => extract_burn_flow::State::Extracted,
            Self::ReceiptReverted => extract_burn_flow::State::ReceiptReverted,
            Self::EventNotFound => extract_burn_flow::State::EventNotFound,
            Self::EventMismatch => extract_burn_flow::State::EventMismatch,
            Self::MultipleEvents => extract_burn_flow::State::MultipleEvents,
        }
    }

    pub fn into_result(self) -> Result<BurnMessageEvent, EvmError> {
        match self {
            Self::Event(event) => Ok(event),
            Self::ReceiptReverted => Err(EvmError::ReceiptReverted),
            Self::EventNotFound => Err(EvmError::EventNotFound),
            Self::EventMismatch => Err(EvmError::EventMismatch),
            Self::MultipleEvents => Err(EvmError::MultipleEvents),
        }
    }

    pub fn event(&self) -> Option<&BurnMessageEvent> {
        match self {
            Self::Event(event) => Some(event),
            _ => None,
        }
    }
}

/// The single public ExtractBurn operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ExtractBurnTask;

impl ExtractBurnTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ExtractBurnInput<'_>) -> ExtractBurnOutcome {
        let mut state = extract_burn_flow::State::Requested
            .step(extract_burn_flow::Event::Begin)
            .expect("extract_burn_flow accepts Begin from Requested");
        match extract_burn_message(input.profile, input.receipt) {
            Ok(event) => {
                state = state
                    .step(extract_burn_flow::Event::Found)
                    .expect("extract_burn_flow declares extracted event");
                let terminal = state
                    .step(extract_burn_flow::Event::ReachExtracted)
                    .expect("extract_burn_flow reaches Extracted");
                debug_assert_eq!(terminal, extract_burn_flow::State::Extracted);
                ExtractBurnOutcome::Event(event)
            }
            Err(EvmError::ReceiptReverted) => {
                state = state
                    .step(extract_burn_flow::Event::Reverted)
                    .expect("extract_burn_flow declares reverted receipt");
                let terminal = state
                    .step(extract_burn_flow::Event::ReachReceiptReverted)
                    .expect("extract_burn_flow reaches ReceiptReverted");
                debug_assert_eq!(terminal, extract_burn_flow::State::ReceiptReverted);
                ExtractBurnOutcome::ReceiptReverted
            }
            Err(EvmError::EventNotFound) => {
                state = state
                    .step(extract_burn_flow::Event::Missing)
                    .expect("extract_burn_flow declares missing event");
                let terminal = state
                    .step(extract_burn_flow::Event::ReachEventNotFound)
                    .expect("extract_burn_flow reaches EventNotFound");
                debug_assert_eq!(terminal, extract_burn_flow::State::EventNotFound);
                ExtractBurnOutcome::EventNotFound
            }
            Err(EvmError::MultipleEvents) => {
                state = state
                    .step(extract_burn_flow::Event::Multiple)
                    .expect("extract_burn_flow declares multiple events");
                let terminal = state
                    .step(extract_burn_flow::Event::ReachMultipleEvents)
                    .expect("extract_burn_flow reaches MultipleEvents");
                debug_assert_eq!(terminal, extract_burn_flow::State::MultipleEvents);
                ExtractBurnOutcome::MultipleEvents
            }
            Err(_) => {
                state = state
                    .step(extract_burn_flow::Event::Mismatch)
                    .expect("extract_burn_flow declares event mismatch");
                let terminal = state
                    .step(extract_burn_flow::Event::ReachEventMismatch)
                    .expect("extract_burn_flow reaches EventMismatch");
                debug_assert_eq!(terminal, extract_burn_flow::State::EventMismatch);
                ExtractBurnOutcome::EventMismatch
            }
        }
    }
}


machine! {
    /// ExtractReceive operation: extract the single matching CCTP V2 event from one
    /// profile-bound receipt. Reverted receipts, missing/removed/mismatched
    /// events and multiple matches keep their original named classifications.
    /// Every other cell is an explicit reject returning `None` with no
    /// self-loop.
    pub extract_receive_flow {
        initial: Requested;
        states { Requested, Inspecting, Finalizing }
        terminal { Extracted, ReceiptReverted, EventNotFound, EventMismatch, MultipleEvents }
        events { Begin, Found, Reverted, Missing, Mismatch, Multiple, ReachExtracted, ReachReceiptReverted, ReachEventNotFound, ReachEventMismatch, ReachMultipleEvents }
        open {}
        transitions {
            Requested { Begin => Inspecting }
            Inspecting {
                Found => Finalizing,
                Reverted => Finalizing,
                Missing => Finalizing,
                Mismatch => Finalizing,
                Multiple => Finalizing,
            }
            Finalizing {
                ReachExtracted => Extracted,
                ReachReceiptReverted => ReceiptReverted,
                ReachEventNotFound => EventNotFound,
                ReachEventMismatch => EventMismatch,
                ReachMultipleEvents => MultipleEvents,
            }
        }
        reject {
            Requested { Found, Reverted, Missing, Mismatch, Multiple, ReachExtracted, ReachReceiptReverted, ReachEventNotFound, ReachEventMismatch, ReachMultipleEvents }
            Inspecting { Begin, ReachExtracted, ReachReceiptReverted, ReachEventNotFound, ReachEventMismatch, ReachMultipleEvents }
            Finalizing { Begin, Found, Reverted, Missing, Mismatch, Multiple }
        }
    }
}

/// Declared input for the ExtractReceive operation.
#[derive(Debug, Clone, Copy)]
pub struct ExtractReceiveInput<'a> {
    pub profile: &'a EvmProfile,
    pub receipt: &'a EvmReceipt,
}

/// ExtractReceive answer: the extracted event or the original named receipt/event
/// failure classification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractReceiveOutcome {
    Event(MessageReceivedEvent),
    ReceiptReverted,
    EventNotFound,
    EventMismatch,
    MultipleEvents,
}

impl ExtractReceiveOutcome {
    pub fn terminal_state(&self) -> extract_receive_flow::State {
        match self {
            Self::Event(_) => extract_receive_flow::State::Extracted,
            Self::ReceiptReverted => extract_receive_flow::State::ReceiptReverted,
            Self::EventNotFound => extract_receive_flow::State::EventNotFound,
            Self::EventMismatch => extract_receive_flow::State::EventMismatch,
            Self::MultipleEvents => extract_receive_flow::State::MultipleEvents,
        }
    }

    pub fn into_result(self) -> Result<MessageReceivedEvent, EvmError> {
        match self {
            Self::Event(event) => Ok(event),
            Self::ReceiptReverted => Err(EvmError::ReceiptReverted),
            Self::EventNotFound => Err(EvmError::EventNotFound),
            Self::EventMismatch => Err(EvmError::EventMismatch),
            Self::MultipleEvents => Err(EvmError::MultipleEvents),
        }
    }

    pub fn event(&self) -> Option<&MessageReceivedEvent> {
        match self {
            Self::Event(event) => Some(event),
            _ => None,
        }
    }
}

/// The single public ExtractReceive operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ExtractReceiveTask;

impl ExtractReceiveTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ExtractReceiveInput<'_>) -> ExtractReceiveOutcome {
        let mut state = extract_receive_flow::State::Requested
            .step(extract_receive_flow::Event::Begin)
            .expect("extract_receive_flow accepts Begin from Requested");
        match extract_receive_event(input.profile, input.receipt) {
            Ok(event) => {
                state = state
                    .step(extract_receive_flow::Event::Found)
                    .expect("extract_receive_flow declares extracted event");
                let terminal = state
                    .step(extract_receive_flow::Event::ReachExtracted)
                    .expect("extract_receive_flow reaches Extracted");
                debug_assert_eq!(terminal, extract_receive_flow::State::Extracted);
                ExtractReceiveOutcome::Event(event)
            }
            Err(EvmError::ReceiptReverted) => {
                state = state
                    .step(extract_receive_flow::Event::Reverted)
                    .expect("extract_receive_flow declares reverted receipt");
                let terminal = state
                    .step(extract_receive_flow::Event::ReachReceiptReverted)
                    .expect("extract_receive_flow reaches ReceiptReverted");
                debug_assert_eq!(terminal, extract_receive_flow::State::ReceiptReverted);
                ExtractReceiveOutcome::ReceiptReverted
            }
            Err(EvmError::EventNotFound) => {
                state = state
                    .step(extract_receive_flow::Event::Missing)
                    .expect("extract_receive_flow declares missing event");
                let terminal = state
                    .step(extract_receive_flow::Event::ReachEventNotFound)
                    .expect("extract_receive_flow reaches EventNotFound");
                debug_assert_eq!(terminal, extract_receive_flow::State::EventNotFound);
                ExtractReceiveOutcome::EventNotFound
            }
            Err(EvmError::MultipleEvents) => {
                state = state
                    .step(extract_receive_flow::Event::Multiple)
                    .expect("extract_receive_flow declares multiple events");
                let terminal = state
                    .step(extract_receive_flow::Event::ReachMultipleEvents)
                    .expect("extract_receive_flow reaches MultipleEvents");
                debug_assert_eq!(terminal, extract_receive_flow::State::MultipleEvents);
                ExtractReceiveOutcome::MultipleEvents
            }
            Err(_) => {
                state = state
                    .step(extract_receive_flow::Event::Mismatch)
                    .expect("extract_receive_flow declares event mismatch");
                let terminal = state
                    .step(extract_receive_flow::Event::ReachEventMismatch)
                    .expect("extract_receive_flow reaches EventMismatch");
                debug_assert_eq!(terminal, extract_receive_flow::State::EventMismatch);
                ExtractReceiveOutcome::EventMismatch
            }
        }
    }
}


/// One decoded `MessageSent(bytes)` candidate log payload from a receipt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BurnMessageCandidate {
    message: Vec<u8>,
    message_hash: [u8; 32],
    log_index: u64,
}

impl BurnMessageCandidate {
    pub fn message(&self) -> &[u8] {
        &self.message
    }

    pub fn message_hash(&self) -> [u8; 32] {
        self.message_hash
    }

    pub fn log_index(&self) -> u64 {
        self.log_index
    }

    pub fn into_message(self) -> Vec<u8> {
        self.message
    }
}

machine! {
    /// ExtractBurnCandidates operation: scan one profile-bound receipt for all
    /// non-removed `MessageSent(bytes)` logs from the profile MessageTransmitterV2
    /// and return every decodable raw message candidate in log order, skipping
    /// foreign/malformed entries exactly as before. Every other cell is an
    /// explicit reject returning `None` with no self-loop.
    pub extract_burn_candidates_flow {
        initial: Requested;
        states { Requested, Scanning, Finalizing }
        terminal { Candidates }
        events { Begin, Scanned, ReachCandidates }
        open {}
        transitions {
            Requested { Begin => Scanning }
            Scanning { Scanned => Finalizing }
            Finalizing { ReachCandidates => Candidates }
        }
        reject {
            Requested { Scanned, ReachCandidates }
            Scanning { Begin, ReachCandidates }
            Finalizing { Begin, Scanned }
        }
    }
}

/// Declared input for the ExtractBurnCandidates operation.
#[derive(Debug, Clone, Copy)]
pub struct ExtractBurnCandidatesInput<'a> {
    pub profile: &'a EvmProfile,
    pub receipt: &'a EvmReceipt,
}

/// ExtractBurnCandidates answer carrying every decodable candidate in log order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractBurnCandidatesOutcome {
    Candidates(Vec<BurnMessageCandidate>),
}

impl ExtractBurnCandidatesOutcome {
    pub fn terminal_state(&self) -> extract_burn_candidates_flow::State {
        match self {
            Self::Candidates(_) => extract_burn_candidates_flow::State::Candidates,
        }
    }

    pub fn into_candidates(self) -> Vec<BurnMessageCandidate> {
        match self {
            Self::Candidates(candidates) => candidates,
        }
    }
}

/// The single public ExtractBurnCandidates operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ExtractBurnCandidatesTask;

impl ExtractBurnCandidatesTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ExtractBurnCandidatesInput<'_>) -> ExtractBurnCandidatesOutcome {
        let mut state = extract_burn_candidates_flow::State::Requested
            .step(extract_burn_candidates_flow::Event::Begin)
            .expect("extract_burn_candidates_flow accepts Begin from Requested");
        let emitter = input.profile.message_transmitter_v2();
        let mut candidates = Vec::new();
        for log in input.receipt.logs() {
            if log.removed() || log.address() != &emitter {
                continue;
            }
            if log.topics().first().copied() != Some(MESSAGE_SENT_TOPIC) {
                continue;
            }
            let Some(message) = decode_abi_bytes_payload(log.data()) else {
                continue;
            };
            let message_hash = keccak256(&message);
            candidates.push(BurnMessageCandidate {
                message,
                message_hash,
                log_index: log.log_index(),
            });
        }
        state = state
            .step(extract_burn_candidates_flow::Event::Scanned)
            .expect("extract_burn_candidates_flow declares scanned receipt");
        let terminal = state
            .step(extract_burn_candidates_flow::Event::ReachCandidates)
            .expect("extract_burn_candidates_flow reaches Candidates");
        debug_assert_eq!(terminal, extract_burn_candidates_flow::State::Candidates);
        ExtractBurnCandidatesOutcome::Candidates(candidates)
    }
}

/// Extracted native-USDC `Approval` event from an EVM receipt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvmApprovalEvent {
    token: EvmAddress,
    owner: EvmAddress,
    spender: EvmAddress,
    amount: UsdcAmount,
}

impl EvmApprovalEvent {
    pub fn token(&self) -> &EvmAddress {
        &self.token
    }

    pub fn owner(&self) -> &EvmAddress {
        &self.owner
    }

    pub fn spender(&self) -> &EvmAddress {
        &self.spender
    }

    pub fn amount(&self) -> UsdcAmount {
        self.amount
    }
}

machine! {
    /// ExtractApproval operation: find one non-removed native-USDC `Approval`
    /// log from one profile-bound receipt with the exact profile token,
    /// designated CCTP spender and bounded amount. Every other cell is an
    /// explicit reject returning `None` with no self-loop.
    pub extract_approval_flow {
        initial: Requested;
        states { Requested, Scanning, Finalizing }
        terminal { Approval, NotFound }
        events { Begin, Found, Missing, ReachApproval, ReachNotFound }
        open {}
        transitions {
            Requested { Begin => Scanning }
            Scanning {
                Found => Finalizing,
                Missing => Finalizing,
            }
            Finalizing {
                ReachApproval => Approval,
                ReachNotFound => NotFound,
            }
        }
        reject {
            Requested { Found, Missing, ReachApproval, ReachNotFound }
            Scanning { Begin, ReachApproval, ReachNotFound }
            Finalizing { Begin, Found, Missing }
        }
    }
}

/// Declared input for the ExtractApproval operation.
#[derive(Debug, Clone, Copy)]
pub struct ExtractApprovalInput<'a> {
    pub profile: &'a EvmProfile,
    pub receipt: &'a EvmReceipt,
}

/// ExtractApproval answer: one matching native-USDC approval or NotFound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtractApprovalOutcome {
    Approval(EvmApprovalEvent),
    NotFound,
}

impl ExtractApprovalOutcome {
    pub fn terminal_state(&self) -> extract_approval_flow::State {
        match self {
            Self::Approval(_) => extract_approval_flow::State::Approval,
            Self::NotFound => extract_approval_flow::State::NotFound,
        }
    }

    pub fn into_option(self) -> Option<EvmApprovalEvent> {
        match self {
            Self::Approval(event) => Some(event),
            Self::NotFound => None,
        }
    }
}

/// The single public ExtractApproval operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ExtractApprovalTask;

impl ExtractApprovalTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ExtractApprovalInput<'_>) -> ExtractApprovalOutcome {
        let mut state = extract_approval_flow::State::Requested
            .step(extract_approval_flow::Event::Begin)
            .expect("extract_approval_flow accepts Begin from Requested");
        let topic = keccak256(b"Approval(address,address,uint256)");
        let native = input.profile.native_usdc();
        let expected_spender = input.profile.token_messenger_v2();
        for log in input.receipt.logs() {
            if log.removed() || log.address() != &native {
                continue;
            }
            let topics = log.topics();
            if topics.len() != 3 || topics[0] != topic {
                continue;
            }
            let data = log.data();
            if data.len() != 32 || data[..24].iter().any(|byte| *byte != 0) {
                continue;
            }
            let Ok(value_bytes) = data[24..32].try_into() else {
                continue;
            };
            let value = u64::from_be_bytes(value_bytes);
            let Ok(amount) = UsdcAmount::new(value) else {
                continue;
            };
            let Ok(owner_bytes) = topics[1][12..32].try_into() else {
                continue;
            };
            let Ok(spender_bytes) = topics[2][12..32].try_into() else {
                continue;
            };
            let Ok(owner) = EvmAddress::from_bytes(owner_bytes) else {
                continue;
            };
            let Ok(spender) = EvmAddress::from_bytes(spender_bytes) else {
                continue;
            };
            if spender != expected_spender {
                continue;
            }
            state = state
                .step(extract_approval_flow::Event::Found)
                .expect("extract_approval_flow declares approval event");
            let terminal = state
                .step(extract_approval_flow::Event::ReachApproval)
                .expect("extract_approval_flow reaches Approval");
            debug_assert_eq!(terminal, extract_approval_flow::State::Approval);
            return ExtractApprovalOutcome::Approval(EvmApprovalEvent {
                token: native,
                owner,
                spender,
                amount,
            });
        }
        state = state
            .step(extract_approval_flow::Event::Missing)
            .expect("extract_approval_flow declares missing approval event");
        let terminal = state
            .step(extract_approval_flow::Event::ReachNotFound)
            .expect("extract_approval_flow reaches NotFound");
        debug_assert_eq!(terminal, extract_approval_flow::State::NotFound);
        ExtractApprovalOutcome::NotFound
    }
}
