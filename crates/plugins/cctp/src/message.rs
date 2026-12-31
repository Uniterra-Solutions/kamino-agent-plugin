//! CCTP V2 burn message decoding, durable binding checks, message-id hashing
//! and proof/message binding. No network, clock, signing or transaction
//! building lives here.

use uniclaviger_data::bridge::{
    BridgeChain, BridgeRecipient, BridgeRecipientAddress, ChainAccountAddress, EvmAddress,
    MAX_BRIDGE_ATTESTATION_BYTES, MessageId, UsdcFee,
};
use uniclaviger_data::shapes::WalletAddress;

use crate::constants;
use crate::quote;
use crate::task::{BurnMessageExpectation, CctpErrorCode, DecodedBurnMessage, ProofOutcome};

/// Fixed-size CCTP V2 message header fields that are needed after decode.
struct ParsedHeader {
    source_domain: uniclaviger_data::bridge::CctpDomain,
    destination_domain: uniclaviger_data::bridge::CctpDomain,
    sender: [u8; 32],
    recipient: [u8; 32],
    min_finality_threshold: u32,
    finality_threshold_executed: u32,
}

/// Fixed-size BurnMessageV2 body fields.
struct ParsedBody {
    burn_token: [u8; 32],
    mint_recipient: [u8; 32],
    amount: [u8; 32],
    message_sender: [u8; 32],
    max_fee: [u8; 32],
    fee_executed: [u8; 32],
    expiration_block: [u8; 32],
}

/// Parsed raw CCTP V2 message before field binding.
struct ParsedMessage {
    header: ParsedHeader,
    body: ParsedBody,
    message_id: MessageId,
}

/// Minimal structural summary used by Iris response classification. It never
/// binds the decoded message to expected transfer facts by itself.
pub(crate) struct MessageSummary {
    pub(crate) message_id: MessageId,
    pub(crate) expiration_block: u64,
    pub(crate) requested_mode: uniclaviger_data::bridge::BridgeMode,
}

fn read_u32(raw: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([
        raw[offset],
        raw[offset + 1],
        raw[offset + 2],
        raw[offset + 3],
    ])
}

fn read_word(raw: &[u8], offset: usize) -> [u8; 32] {
    let mut word = [0u8; 32];
    word.copy_from_slice(&raw[offset..offset + 32]);
    word
}

fn word_to_u64(word: &[u8; 32]) -> Option<u64> {
    if word[..24].iter().any(|byte| *byte != 0) {
        return None;
    }
    let mut value = [0u8; 8];
    value.copy_from_slice(&word[24..32]);
    Some(u64::from_be_bytes(value))
}

fn evm_word_to_address(word: &[u8; 32]) -> Option<EvmAddress> {
    if word[..12].iter().any(|byte| *byte != 0) {
        return None;
    }
    let mut address = [0u8; 20];
    address.copy_from_slice(&word[12..32]);
    EvmAddress::from_bytes(address).ok()
}

fn recipient_word(
    recipient: &BridgeRecipient,
    destination: BridgeChain,
) -> Result<[u8; 32], CctpErrorCode> {
    if recipient.chain() != destination {
        return Err(CctpErrorCode::WrongRecipient);
    }
    match recipient.address() {
        BridgeRecipientAddress::Evm(address) => {
            if destination == BridgeChain::SolanaMainnetBeta {
                return Err(CctpErrorCode::WrongRecipient);
            }
            Ok(recipient_word_from_evm(address))
        }
        BridgeRecipientAddress::Solana(solana) => {
            if destination != BridgeChain::SolanaMainnetBeta {
                return Err(CctpErrorCode::WrongRecipient);
            }
            Ok(solana.ata().bytes())
        }
    }
}

fn recipient_word_from_evm(address: &EvmAddress) -> [u8; 32] {
    let mut word = constants::ZERO_WORD;
    word[12..].copy_from_slice(&address.bytes());
    word
}

fn parse_raw_common(raw: &[u8], observed_template: bool) -> Result<ParsedMessage, CctpErrorCode> {
    if raw.len() < constants::MIN_MESSAGE_LEN {
        return Err(CctpErrorCode::InvalidLength);
    }
    let version = read_u32(raw, 0);
    if version != constants::MESSAGE_VERSION {
        return Err(CctpErrorCode::UnsupportedMessageVersion);
    }
    let source_domain = uniclaviger_data::bridge::CctpDomain::new(read_u32(raw, 4))
        .map_err(|_| CctpErrorCode::WrongDomain)?;
    let destination_domain = uniclaviger_data::bridge::CctpDomain::new(read_u32(raw, 8))
        .map_err(|_| CctpErrorCode::WrongDomain)?;
    let body_version = read_u32(raw, constants::HEADER_LEN);
    if body_version != constants::BURN_MESSAGE_VERSION {
        return Err(CctpErrorCode::UnsupportedMessageVersion);
    }
    if !observed_template && raw.len() > constants::MIN_MESSAGE_LEN {
        return Err(CctpErrorCode::UnsupportedHookData);
    }
    let sender = read_word(raw, 44);
    let recipient = read_word(raw, 76);
    let min_finality_threshold = read_u32(raw, 140);
    let finality_threshold_executed = read_u32(raw, 144);
    if !observed_template
        && (constants::mode_for_threshold(min_finality_threshold).is_none()
            || constants::mode_for_threshold(finality_threshold_executed).is_none()
            || finality_threshold_executed < min_finality_threshold)
    {
        return Err(CctpErrorCode::InvalidInput);
    }
    let body = ParsedBody {
        burn_token: read_word(raw, 152),
        mint_recipient: read_word(raw, 184),
        amount: read_word(raw, 216),
        message_sender: read_word(raw, 248),
        max_fee: read_word(raw, 280),
        fee_executed: read_word(raw, 312),
        expiration_block: read_word(raw, 344),
    };
    let message_id =
        MessageId::from_bytes(keccak256(raw)).map_err(|_| CctpErrorCode::InvalidInput)?;
    Ok(ParsedMessage {
        header: ParsedHeader {
            source_domain,
            destination_domain,
            sender,
            recipient,
            min_finality_threshold,
            finality_threshold_executed,
        },
        body,
        message_id,
    })
}

fn parse_raw(raw: &[u8]) -> Result<ParsedMessage, CctpErrorCode> {
    parse_raw_common(raw, false)
}

/// Compare a canonical Circle-attested CCTP message with a source event
/// template. The source event account may carry placeholder zero nonce and
/// zero finalityThresholdExecuted bytes while the attestation supplies the
/// canonical values; every other byte must match exactly.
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

/// Decode one raw CCTP V2 message or source event template without binding it
/// to a product record. The observed path accepts the placeholder zero
/// finality threshold carried by a source event template and reports the
/// protocol message identity derived from the raw bytes.
pub(crate) fn decode_observed(raw: &[u8]) -> Result<ObservedParsed, CctpErrorCode> {
    let parsed = parse_raw_common(raw, true)?;
    let source_chain = parsed.header.source_domain.chain();
    let native_asset = constants::native_usdc(source_chain);
    let amount_units = word_to_u64(&parsed.body.amount).ok_or(CctpErrorCode::AmountMismatch)?;
    let max_fee_units = word_to_u64(&parsed.body.max_fee).ok_or(CctpErrorCode::InvalidFee)?;
    let fee_executed_units =
        word_to_u64(&parsed.body.fee_executed).ok_or(CctpErrorCode::InvalidFee)?;
    let amount = uniclaviger_data::bridge::UsdcAmount::new(amount_units)
        .map_err(|_| CctpErrorCode::AmountMismatch)?;
    let max_fee = UsdcFee::new(max_fee_units).map_err(|_| CctpErrorCode::InvalidFee)?;
    let fee_executed = UsdcFee::new(fee_executed_units).map_err(|_| CctpErrorCode::InvalidFee)?;
    if fee_executed_units > max_fee_units {
        return Err(CctpErrorCode::InvalidFee);
    }
    if amount_units <= fee_executed_units {
        return Err(CctpErrorCode::NetNotPositive);
    }
    if max_fee_units >= amount_units {
        return Err(CctpErrorCode::InvalidFee);
    }
    let expiration_block =
        word_to_u64(&parsed.body.expiration_block).ok_or(CctpErrorCode::InvalidInput)?;
    let payer = match source_chain {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            let address = evm_word_to_address(&parsed.body.message_sender)
                .ok_or(CctpErrorCode::UnexpectedSender)?;
            ChainAccountAddress::evm(source_chain, address)
                .map_err(|_| CctpErrorCode::UnexpectedSender)?
        }
        BridgeChain::SolanaMainnetBeta => {
            ChainAccountAddress::solana(WalletAddress::from_bytes(parsed.body.message_sender))
        }
    };
    let requested_mode = if parsed.header.min_finality_threshold == constants::FINALITY_FAST {
        uniclaviger_data::bridge::BridgeMode::Fast
    } else {
        uniclaviger_data::bridge::BridgeMode::Standard
    };
    Ok(ObservedParsed {
        message_id: parsed.message_id,
        source_domain: parsed.header.source_domain,
        destination_domain: parsed.header.destination_domain,
        asset: native_asset,
        amount,
        payer,
        mint_recipient: parsed.body.mint_recipient,
        max_fee,
        fee_executed,
        requested_mode,
        expiration_block,
    })
}

pub(crate) struct ObservedParsed {
    pub(crate) message_id: MessageId,
    pub(crate) source_domain: uniclaviger_data::bridge::CctpDomain,
    pub(crate) destination_domain: uniclaviger_data::bridge::CctpDomain,
    pub(crate) asset: uniclaviger_data::bridge::NativeUsdcAsset,
    pub(crate) amount: uniclaviger_data::bridge::UsdcAmount,
    pub(crate) payer: ChainAccountAddress,
    pub(crate) mint_recipient: [u8; 32],
    pub(crate) max_fee: UsdcFee,
    pub(crate) fee_executed: UsdcFee,
    pub(crate) requested_mode: uniclaviger_data::bridge::BridgeMode,
    pub(crate) expiration_block: u64,
}

/// Decode one raw CCTP V2 burn message and bind every field to the expected
/// route, native asset, amount, recipient, message id and optional payer.
pub(crate) fn decode_and_bind(
    raw: &[u8],
    expected: &BurnMessageExpectation,
) -> Result<DecodedBurnMessage, CctpErrorCode> {
    let parsed = parse_raw(raw)?;
    let source_chain = parsed.header.source_domain.chain();
    let destination_chain = parsed.header.destination_domain.chain();
    if parsed.header.source_domain != expected.route.source_domain()
        || parsed.header.destination_domain != expected.route.destination_domain()
    {
        return Err(CctpErrorCode::WrongDomain);
    }
    let route = expected.route;
    let native_asset = constants::native_usdc(source_chain);
    if expected.asset != native_asset || expected.asset.chain() != source_chain {
        return Err(CctpErrorCode::WrongAsset);
    }
    if parsed.body.burn_token != constants::native_usdc_word(source_chain) {
        return Err(CctpErrorCode::WrongAsset);
    }
    if parsed.header.sender != constants::token_messenger_word(source_chain) {
        return Err(CctpErrorCode::UnexpectedSender);
    }
    if parsed.header.recipient != constants::token_messenger_word(destination_chain) {
        return Err(CctpErrorCode::WrongRecipient);
    }
    let expected_recipient_word = recipient_word(&expected.recipient, destination_chain)?;
    if parsed.body.mint_recipient != expected_recipient_word {
        return Err(CctpErrorCode::WrongRecipient);
    }
    let amount_units = word_to_u64(&parsed.body.amount).ok_or(CctpErrorCode::AmountMismatch)?;
    let max_fee_units = word_to_u64(&parsed.body.max_fee).ok_or(CctpErrorCode::InvalidFee)?;
    let fee_executed_units =
        word_to_u64(&parsed.body.fee_executed).ok_or(CctpErrorCode::InvalidFee)?;
    let max_fee = UsdcFee::new(max_fee_units).map_err(|_| CctpErrorCode::InvalidFee)?;
    let fee_executed = UsdcFee::new(fee_executed_units).map_err(|_| CctpErrorCode::InvalidFee)?;
    if fee_executed_units > max_fee_units {
        return Err(CctpErrorCode::InvalidFee);
    }
    if amount_units <= fee_executed_units {
        return Err(CctpErrorCode::NetNotPositive);
    }
    if max_fee_units >= amount_units {
        return Err(CctpErrorCode::InvalidFee);
    }
    if amount_units != expected.amount.base_units() {
        return Err(CctpErrorCode::AmountMismatch);
    }
    let expiration_block =
        word_to_u64(&parsed.body.expiration_block).ok_or(CctpErrorCode::InvalidInput)?;
    // 0 means no expiration block is enforced (real CCTP V2 messages may carry
    // a zero expirationBlock, including Solana burn messages built by this
    // CLI); a non-zero value must not be in the past.
    let payer = match source_chain {
        BridgeChain::EthereumMainnet | BridgeChain::ArbitrumOne => {
            let address = evm_word_to_address(&parsed.body.message_sender)
                .ok_or(CctpErrorCode::UnexpectedSender)?;
            ChainAccountAddress::evm(source_chain, address)
                .map_err(|_| CctpErrorCode::UnexpectedSender)?
        }
        BridgeChain::SolanaMainnetBeta => {
            ChainAccountAddress::solana(WalletAddress::from_bytes(parsed.body.message_sender))
        }
    };
    if let Some(expected_payer) = &expected.expected_payer {
        if &payer != expected_payer {
            return Err(CctpErrorCode::UnexpectedSender);
        }
    }
    if let Some(expected_message_id) = expected.expected_message_id {
        if parsed.message_id != expected_message_id {
            return Err(CctpErrorCode::MessageMismatch);
        }
    }
    let requested_mode = constants::mode_for_threshold(parsed.header.min_finality_threshold)
        .ok_or(CctpErrorCode::InvalidInput)?;
    let actual_mode = constants::mode_for_threshold(parsed.header.finality_threshold_executed)
        .ok_or(CctpErrorCode::InvalidInput)?;
    let mode_result = quote::build_mode_result(
        requested_mode,
        parsed.header.min_finality_threshold,
        parsed.header.finality_threshold_executed,
        expected.amount,
        fee_executed,
        fee_executed,
    )?;
    Ok(DecodedBurnMessage {
        route,
        asset: native_asset,
        amount: expected.amount,
        recipient: expected.recipient.clone(),
        payer,
        mint_recipient: parsed.body.mint_recipient,
        message_id: parsed.message_id,
        expiration_block,
        max_fee,
        fee_executed,
        requested_mode,
        actual_mode,
        mode_result,
    })
}

/// Verify that a proof is bound to the exact claimed message bytes/message id.
/// Any message bytes that hash to a different id are rejected as a proof for a
/// different transfer; proof length must be a non-zero multiple of 65 bytes.
pub(crate) fn verify_proof(
    raw_message: &[u8],
    expected_message_id: MessageId,
    attestation: &[u8],
) -> ProofOutcome {
    match parse_raw(raw_message) {
        Ok(parsed) => {
            if parsed.message_id != expected_message_id {
                return ProofOutcome {
                    terminal: crate::task::verify_proof_flow::State::Rejected,
                    accepted: false,
                    message_id: expected_message_id,
                    proof: None,
                    error_code: Some(CctpErrorCode::ProofForDifferentTransfer),
                };
            }
        }
        Err(code) => {
            return ProofOutcome {
                terminal: crate::task::verify_proof_flow::State::Rejected,
                accepted: false,
                message_id: expected_message_id,
                proof: None,
                error_code: Some(code),
            };
        }
    }
    if attestation.is_empty()
        || attestation.len() > MAX_BRIDGE_ATTESTATION_BYTES
        || attestation.len() % 65 != 0
    {
        return ProofOutcome {
            terminal: crate::task::verify_proof_flow::State::Rejected,
            accepted: false,
            message_id: expected_message_id,
            proof: None,
            error_code: Some(CctpErrorCode::InvalidAttestationLength),
        };
    }
    ProofOutcome {
        terminal: crate::task::verify_proof_flow::State::Verified,
        accepted: true,
        message_id: expected_message_id,
        proof: Some(attestation.to_vec()),
        error_code: None,
    }
}

/// Parse a `0x`-prefixed even-length hex string into bytes.
pub(crate) fn parse_hex_message(input: &str) -> Result<Vec<u8>, CctpErrorCode> {
    let hex = input.strip_prefix("0x").ok_or(CctpErrorCode::InvalidHex)?;
    if hex.is_empty() || hex.len() % 2 != 0 {
        return Err(CctpErrorCode::InvalidHex);
    }
    let mut output = Vec::with_capacity(hex.len() / 2);
    let bytes = hex.as_bytes();
    for index in (0..bytes.len()).step_by(2) {
        let high = hex_nibble(bytes[index]).ok_or(CctpErrorCode::InvalidHex)?;
        let low = hex_nibble(bytes[index + 1]).ok_or(CctpErrorCode::InvalidHex)?;
        output.push((high << 4) | low);
    }
    Ok(output)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Structural summary of one message for Iris response classification.
pub(crate) fn summarize(raw: &[u8]) -> Result<MessageSummary, CctpErrorCode> {
    let parsed = parse_raw(raw)?;
    let expiration_block =
        word_to_u64(&parsed.body.expiration_block).ok_or(CctpErrorCode::InvalidInput)?;
    // Zero expiration means no expiration check, matching the destination
    // receive validation and real Circle attestation responses.
    let requested_mode = constants::mode_for_threshold(parsed.header.min_finality_threshold)
        .ok_or(CctpErrorCode::InvalidInput)?;
    Ok(MessageSummary {
        message_id: parsed.message_id,
        expiration_block,
        requested_mode,
    })
}

// ---- Keccak-256 (legacy 0x01 padding) used for the CCTP message id ----

const RC: [u64; 24] = [
    0x0000_0000_0000_0001,
    0x0000_0000_0000_8082,
    0x8000_0000_0000_808a,
    0x8000_0000_8000_8000,
    0x0000_0000_0000_808b,
    0x0000_0000_8000_0001,
    0x8000_0000_8000_8081,
    0x8000_0000_0000_8009,
    0x0000_0000_0000_008a,
    0x0000_0000_0000_0088,
    0x0000_0000_8000_8009,
    0x0000_0000_8000_000a,
    0x0000_0000_8000_808b,
    0x8000_0000_0000_008b,
    0x8000_0000_0000_8089,
    0x8000_0000_0000_8003,
    0x8000_0000_0000_8002,
    0x8000_0000_0000_0080,
    0x0000_0000_0000_800a,
    0x8000_0000_8000_000a,
    0x8000_0000_8000_8081,
    0x8000_0000_0000_8080,
    0x0000_0000_8000_0001,
    0x8000_0000_8000_8008,
];

const ROT: [[u32; 5]; 5] = [
    [0, 36, 3, 41, 18],
    [1, 44, 10, 45, 2],
    [62, 6, 43, 15, 61],
    [28, 55, 25, 21, 56],
    [27, 20, 39, 8, 14],
];

fn rol64(value: u64, shift: u32) -> u64 {
    value.rotate_left(shift)
}

fn keccak_f(state: &mut [u64; 25]) {
    for round_constant in RC {
        let mut c = [0u64; 5];
        for x in 0..5 {
            c[x] = state[x] ^ state[x + 5] ^ state[x + 10] ^ state[x + 15] ^ state[x + 20];
        }
        let mut d = [0u64; 5];
        for x in 0..5 {
            d[x] = c[(x + 4) % 5] ^ rol64(c[(x + 1) % 5], 1);
        }
        for x in 0..5 {
            for y in 0..5 {
                state[x + 5 * y] ^= d[x];
            }
        }
        let mut b = [0u64; 25];
        for x in 0..5 {
            for y in 0..5 {
                b[y + 5 * ((2 * x + 3 * y) % 5)] = rol64(state[x + 5 * y], ROT[x][y]);
            }
        }
        for x in 0..5 {
            for y in 0..5 {
                state[x + 5 * y] =
                    b[x + 5 * y] ^ ((!b[(x + 1) % 5 + 5 * y]) & b[(x + 2) % 5 + 5 * y]);
            }
        }
        state[0] ^= round_constant;
    }
}

fn keccak256(data: &[u8]) -> [u8; 32] {
    const RATE: usize = 136;
    let mut state = [0u64; 25];
    let mut padded = data.to_vec();
    padded.push(0x01);
    while padded.len() % RATE != 0 {
        padded.push(0);
    }
    if let Some(last) = padded.last_mut() {
        *last ^= 0x80;
    }
    for block in padded.chunks(RATE) {
        for lane in 0..RATE / 8 {
            let mut bytes = [0u8; 8];
            bytes.copy_from_slice(&block[lane * 8..lane * 8 + 8]);
            state[lane] ^= u64::from_le_bytes(bytes);
        }
        keccak_f(&mut state);
    }
    let mut output = [0u8; 32];
    for lane in 0..4 {
        output[lane * 8..lane * 8 + 8].copy_from_slice(&state[lane].to_le_bytes());
    }
    output
}
