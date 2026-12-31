//! Solana CCTP V2 event account and event-CPI extraction.
//!
//! Solana CCTP V2 stores the source `MessageSent` event in a program-owned
//! account (Anchor account discriminator + `rent_payer` + `created_at` + Borsh
//! message bytes), and emits destination `MessageReceived` through an
//! event-CPI instruction. Both layouts are decoded strictly; no partial or
//! trailing data is accepted.

use uniclaviger_data::bridge::{BridgeError, BridgeErrorCode, BridgeStage, CctpDomain};
use uniclaviger_data::shapes::WalletAddress;
use uniclaviger_data::write::MAX_TRANSACTION_BYTES;

use crate::message::{self, ParsedMessage};
use crate::program::{self, bridge_error};

pub(crate) const MESSAGE_SENT_ACCOUNT_DISCRIMINATOR: [u8; 8] =
    [0x83, 0x64, 0x85, 0x38, 0xa6, 0xe1, 0x97, 0x3c];
pub(crate) const MESSAGE_RECEIVED_EVENT_DISCRIMINATOR: [u8; 8] =
    [0xe7, 0x44, 0x2f, 0x4d, 0xad, 0xf1, 0x9d, 0xa6];

pub(crate) const MESSAGE_SENT_FIXED_PREFIX_LEN: usize = 8 + 32 + 8 + 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MessageSentAccount {
    pub(crate) rent_payer: [u8; 32],
    pub(crate) created_at: i64,
    pub(crate) message: Vec<u8>,
    pub(crate) parsed: ParsedMessage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MessageReceivedEvent {
    pub(crate) caller: [u8; 32],
    pub(crate) source_domain: CctpDomain,
    pub(crate) nonce: [u8; 32],
    pub(crate) sender: [u8; 32],
    pub(crate) finality_threshold_executed: u32,
    pub(crate) message_body: Vec<u8>,
}

/// Exact Anchor account size created by MessageTransmitterV2 for one
/// `MessageSent` event account: 8-byte discriminator, rent payer, timestamp,
/// Borsh Vec prefix and the full message bytes.
pub(crate) fn message_sent_account_size(message_bytes: usize) -> usize {
    MESSAGE_SENT_FIXED_PREFIX_LEN + message_bytes
}

fn malformed() -> BridgeError {
    bridge_error(
        BridgeErrorCode::InvalidInput,
        BridgeStage::Precheck,
        false,
        "provide a canonical CCTP V2 event account or event-CPI payload",
    )
}

pub(crate) fn parse_message_sent_account(
    account_owner: &WalletAddress,
    data: &[u8],
) -> Result<MessageSentAccount, BridgeError> {
    if account_owner.as_str() != program::MESSAGE_TRANSMITTER_V2_PROGRAM {
        return Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "message sent event account must be owned by MessageTransmitterV2",
        ));
    }
    if data.len() < MESSAGE_SENT_FIXED_PREFIX_LEN
        || data.len() > MESSAGE_SENT_FIXED_PREFIX_LEN + MAX_TRANSACTION_BYTES
    {
        return Err(malformed());
    }
    if data[0..8] != MESSAGE_SENT_ACCOUNT_DISCRIMINATOR {
        return Err(malformed());
    }
    let mut rent_payer = [0u8; 32];
    rent_payer.copy_from_slice(&data[8..40]);
    if rent_payer.iter().all(|byte| *byte == 0) {
        return Err(malformed());
    }
    let created_at = {
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(&data[40..48]);
        i64::from_le_bytes(bytes)
    };
    if created_at <= 0 {
        return Err(malformed());
    }
    let message_len =
        u32::from_le_bytes(data[48..52].try_into().map_err(|_| malformed())?) as usize;
    if message_len == 0 || data.len() != MESSAGE_SENT_FIXED_PREFIX_LEN + message_len {
        return Err(malformed());
    }
    let message = data[MESSAGE_SENT_FIXED_PREFIX_LEN..].to_vec();
    let parsed = message::parse_message(&message)?;
    Ok(MessageSentAccount {
        rent_payer,
        created_at,
        message,
        parsed,
    })
}

pub(crate) fn parse_message_received_event(
    data: &[u8],
) -> Result<MessageReceivedEvent, BridgeError> {
    let fixed_end = 8 + 32 + 4 + 32 + 32 + 4 + 4;
    if data.len() < fixed_end || data.len() > fixed_end + MAX_TRANSACTION_BYTES {
        return Err(malformed());
    }
    if data[0..8] != MESSAGE_RECEIVED_EVENT_DISCRIMINATOR {
        return Err(malformed());
    }
    let mut caller = [0u8; 32];
    caller.copy_from_slice(&data[8..40]);
    let source_domain = CctpDomain::new(u32::from_le_bytes(
        data[40..44].try_into().map_err(|_| malformed())?,
    ))
    .map_err(|_| malformed())?;
    let mut nonce = [0u8; 32];
    nonce.copy_from_slice(&data[44..76]);
    let mut sender = [0u8; 32];
    sender.copy_from_slice(&data[76..108]);
    let finality_threshold_executed =
        u32::from_le_bytes(data[108..112].try_into().map_err(|_| malformed())?);
    let body_len = u32::from_le_bytes(data[112..116].try_into().map_err(|_| malformed())?) as usize;
    if body_len == 0 || data.len() != fixed_end + body_len {
        return Err(malformed());
    }
    let message_body = data[fixed_end..].to_vec();
    if message_body.len() < message::BURN_BODY_FIXED_LEN {
        return Err(malformed());
    }
    Ok(MessageReceivedEvent {
        caller,
        source_domain,
        nonce,
        sender,
        finality_threshold_executed,
        message_body,
    })
}

/// Compare a canonical Circle-attested CCTP message with a Solana
/// `MessageSent` event account template. The on-chain event account can carry
/// placeholder zero nonce and zero finalityThresholdExecuted bytes while the
/// attestation supplies the canonical values; every other byte must match
/// exactly and only those zero placeholder fields are relaxed.
pub(crate) fn message_matches_template(canonical: &[u8], event: &[u8]) -> bool {
    if canonical.len() != event.len() || canonical.len() < 148 {
        return false;
    }
    if canonical[..12] != event[..12] || canonical[44..144] != event[44..144] {
        return false;
    }
    let nonce_zero = event[12..44].iter().all(|byte| *byte == 0);
    if !nonce_zero && canonical[12..44] != event[12..44] {
        return false;
    }
    let finality_zero = event[144..148].iter().all(|byte| *byte == 0);
    if !finality_zero && canonical[144..148] != event[144..148] {
        return false;
    }
    canonical[148..] == event[148..]
}
