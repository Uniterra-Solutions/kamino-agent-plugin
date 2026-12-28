//! Fixed CCTP V2 and native USDC ABI calldata builders and validators.
//!
//! Only four fixed calls exist: USDC `allowance`, USDC `approve` for the
//! profile's designated CCTP spender with exactly the requested amount,
//! TokenMessengerV2 `depositForBurn` for the approved EVM-to-Solana route and
//! MessageTransmitterV2 `receiveMessage`. No generic contract-call constructor
//! is exposed, and every decoded transaction is checked against these exact
//! targets, selectors and field constraints.

use uniclaviger_data::bridge::{
    BridgeChain, BridgeMode, BridgeRecipient, BridgeRecipientAddress, BridgeRoute,
    CCTP_DOMAIN_SOLANA, EvmAddress, MAX_BRIDGE_ATTESTATION_BYTES, MAX_BRIDGE_TRANSACTION_BYTES,
    MAX_BRIDGE_USDC_BASE_UNITS, UsdcAmount, UsdcFee,
};

use crate::{EvmError, EvmProfile};

/// Fixed 4-byte selector for `approve(address,uint256)`.
pub const SELECTOR_APPROVE: [u8; 4] = [0x09, 0x5e, 0xa7, 0xb3];
/// Fixed 4-byte selector for `allowance(address,address)`.
pub const SELECTOR_ALLOWANCE: [u8; 4] = [0xdd, 0x62, 0xed, 0x3e];
/// Fixed 4-byte selector for
/// `depositForBurn(uint256,uint32,bytes32,address,bytes32,uint256,uint32)`.
pub const SELECTOR_DEPOSIT_FOR_BURN: [u8; 4] = [0x8e, 0x02, 0x50, 0xee];
/// Fixed 4-byte selector for `receiveMessage(bytes,bytes)`.
pub const SELECTOR_RECEIVE_MESSAGE: [u8; 4] = [0x57, 0xec, 0xfd, 0x28];

const WORD_BYTES: usize = 32;
const MAX_CALLDATA_BYTES: usize = 4 * 1024 * 1024;

/// Unsigned 256-bit big-endian EVM word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EvmU256([u8; 32]);

impl EvmU256 {
    pub const ZERO: Self = Self([0u8; 32]);

    pub fn from_u64(value: u64) -> Self {
        let mut bytes = [0u8; 32];
        bytes[24..32].copy_from_slice(&value.to_be_bytes());
        Self(bytes)
    }

    pub fn from_u128(value: u128) -> Self {
        let mut bytes = [0u8; 32];
        bytes[16..32].copy_from_slice(&value.to_be_bytes());
        Self(bytes)
    }

    pub fn from_be_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn to_be_bytes(self) -> [u8; 32] {
        self.0
    }

    pub fn is_zero(self) -> bool {
        self.0.iter().all(|byte| *byte == 0)
    }

    pub fn as_u64(self) -> Option<u64> {
        if self.0[..24].iter().any(|byte| *byte != 0) {
            return None;
        }
        let mut lower = [0u8; 8];
        lower.copy_from_slice(&self.0[24..32]);
        Some(u64::from_be_bytes(lower))
    }

    pub fn as_u128(self) -> Option<u128> {
        if self.0[..16].iter().any(|byte| *byte != 0) {
            return None;
        }
        let mut lower = [0u8; 16];
        lower.copy_from_slice(&self.0[16..32]);
        Some(u128::from_be_bytes(lower))
    }

    /// Exact base-10 representation, using `0` only for the zero word.
    pub fn to_decimal_string(self) -> String {
        if self.is_zero() {
            return "0".to_string();
        }
        let mut value = self.0;
        let mut digits = Vec::new();
        while value.iter().any(|byte| *byte != 0) {
            let mut remainder: u16 = 0;
            for byte in value.iter_mut() {
                let current = (remainder << 8) | u16::from(*byte);
                *byte = (current / 10) as u8;
                remainder = current % 10;
            }
            digits.push(b'0' + remainder as u8);
        }
        digits.reverse();
        String::from_utf8(digits).expect("decimal digits are valid UTF-8")
    }
}

/// One validated EVM call to a fixed bridge contract. It can only be created by
/// the four fixed builders in this module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvmCall {
    to: EvmAddress,
    data: Vec<u8>,
    value: u128,
}

impl EvmCall {
    pub fn to(&self) -> &EvmAddress {
        &self.to
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn value(&self) -> u128 {
        self.value
    }

    fn fixed(to: EvmAddress, data: Vec<u8>) -> Self {
        Self { to, data, value: 0 }
    }
}

fn address_word(address: &EvmAddress) -> [u8; 32] {
    let mut word = [0u8; 32];
    word[12..32].copy_from_slice(&address.bytes());
    word
}

fn uint_word(value: EvmU256) -> [u8; 32] {
    value.to_be_bytes()
}

fn u32_word(value: u32) -> [u8; 32] {
    let mut word = [0u8; 32];
    word[28..32].copy_from_slice(&value.to_be_bytes());
    word
}

fn word_from_address(word: &[u8]) -> Result<EvmAddress, EvmError> {
    if word.len() != WORD_BYTES || word[..12].iter().any(|byte| *byte != 0) {
        return Err(EvmError::InvalidCalldata);
    }
    let mut address = [0u8; 20];
    address.copy_from_slice(&word[12..32]);
    EvmAddress::from_bytes(address).map_err(|_| EvmError::InvalidCalldata)
}

fn word_from_u32(word: &[u8]) -> Result<u32, EvmError> {
    if word.len() != WORD_BYTES || word[..28].iter().any(|byte| *byte != 0) {
        return Err(EvmError::InvalidCalldata);
    }
    let mut value = [0u8; 4];
    value.copy_from_slice(&word[28..32]);
    Ok(u32::from_be_bytes(value))
}

fn push_word(out: &mut Vec<u8>, word: [u8; 32]) {
    out.extend_from_slice(&word);
}

fn padded_len(length: usize) -> Result<usize, EvmError> {
    length
        .checked_add(31)
        .map(|value| (value / 32) * 32)
        .ok_or(EvmError::InvalidCalldata)
}

/// Build the `allowance(owner,spender)` read call against profile native USDC.
/// The spender must be the profile's designated CCTP spender.
pub fn build_allowance_call(
    profile: &EvmProfile,
    owner: &EvmAddress,
    spender: &EvmAddress,
) -> Result<EvmCall, EvmError> {
    profile.verify_spender(spender)?;
    let mut data = Vec::with_capacity(4 + 2 * WORD_BYTES);
    data.extend_from_slice(&SELECTOR_ALLOWANCE);
    push_word(&mut data, address_word(owner));
    push_word(&mut data, address_word(spender));
    Ok(EvmCall::fixed(profile.native_usdc(), data))
}

/// Build the `approve(spender,amount)` call against profile native USDC. The
/// amount is the checked base-unit amount required for this single step, so an
/// infinite or larger-than-required approval cannot be expressed.
pub fn build_approve_call(
    profile: &EvmProfile,
    spender: &EvmAddress,
    amount: UsdcAmount,
) -> Result<EvmCall, EvmError> {
    profile.verify_spender(spender)?;
    if amount.base_units() == 0 || amount.base_units() > MAX_BRIDGE_USDC_BASE_UNITS {
        return Err(EvmError::InfiniteApprovalNotAllowed);
    }
    let mut data = Vec::with_capacity(4 + 2 * WORD_BYTES);
    data.extend_from_slice(&SELECTOR_APPROVE);
    push_word(&mut data, address_word(spender));
    push_word(&mut data, uint_word(EvmU256::from_u64(amount.base_units())));
    Ok(EvmCall::fixed(profile.native_usdc(), data))
}

/// Build the TokenMessengerV2 `depositForBurn` call for one approved
/// EVM-to-Solana native USDC route. The destination recipient must be the
/// verified Solana USDC token account (ATA); the burn token is always taken
/// from the profile, never from caller input.
pub fn build_deposit_for_burn_call(
    profile: &EvmProfile,
    amount: UsdcAmount,
    recipient: &BridgeRecipient,
    max_fee: UsdcFee,
    mode: BridgeMode,
) -> Result<EvmCall, EvmError> {
    if recipient.chain() != BridgeChain::SolanaMainnetBeta {
        return Err(EvmError::UnsupportedNetwork);
    }
    let route = BridgeRoute::new(profile.chain(), recipient.chain())
        .map_err(|_| EvmError::UnsupportedNetwork)?;
    if max_fee.base_units() >= amount.base_units() {
        return Err(EvmError::InvalidRequest);
    }
    let mint_recipient = match recipient.address() {
        BridgeRecipientAddress::Solana(solana) => solana.ata().bytes(),
        BridgeRecipientAddress::Evm(_) => return Err(EvmError::UnsupportedNetwork),
    };
    let destination_domain = route.destination_domain().get();
    profile.verify_cctp_domain(route.source_domain().get())?;

    let mut data = Vec::with_capacity(4 + 7 * WORD_BYTES);
    data.extend_from_slice(&SELECTOR_DEPOSIT_FOR_BURN);
    push_word(&mut data, uint_word(EvmU256::from_u64(amount.base_units())));
    push_word(&mut data, u32_word(destination_domain));
    push_word(&mut data, mint_recipient);
    push_word(&mut data, address_word(&profile.native_usdc()));
    push_word(&mut data, [0u8; 32]);
    push_word(
        &mut data,
        uint_word(EvmU256::from_u64(max_fee.base_units())),
    );
    push_word(&mut data, u32_word(profile.min_finality_threshold(mode)));
    Ok(EvmCall::fixed(profile.token_messenger_v2(), data))
}

/// Build the MessageTransmitterV2 `receiveMessage(message,attestation)` call
/// for one verified message and non-empty attestation.
pub fn build_receive_message_call(
    profile: &EvmProfile,
    message: &[u8],
    attestation: &[u8],
) -> Result<EvmCall, EvmError> {
    if message.is_empty()
        || message.len() > MAX_BRIDGE_TRANSACTION_BYTES
        || attestation.is_empty()
        || attestation.len() > MAX_BRIDGE_ATTESTATION_BYTES
    {
        return Err(EvmError::InvalidCalldata);
    }
    let message_padded = padded_len(message.len())?;
    let attestation_padded = padded_len(attestation.len())?;
    let first_offset = 2 * WORD_BYTES;
    let second_offset = first_offset
        .checked_add(WORD_BYTES)
        .and_then(|value| value.checked_add(message_padded))
        .ok_or(EvmError::InvalidCalldata)?;
    let mut data = Vec::with_capacity(
        4 + first_offset + WORD_BYTES + message_padded + WORD_BYTES + attestation_padded,
    );
    data.extend_from_slice(&SELECTOR_RECEIVE_MESSAGE);
    push_word(&mut data, uint_word(EvmU256::from_u64(first_offset as u64)));
    push_word(
        &mut data,
        uint_word(EvmU256::from_u64(second_offset as u64)),
    );
    push_word(
        &mut data,
        uint_word(EvmU256::from_u64(message.len() as u64)),
    );
    data.extend_from_slice(message);
    data.resize(data.len() + (message_padded - message.len()), 0);
    push_word(
        &mut data,
        uint_word(EvmU256::from_u64(attestation.len() as u64)),
    );
    data.extend_from_slice(attestation);
    data.resize(data.len() + (attestation_padded - attestation.len()), 0);
    Ok(EvmCall::fixed(profile.message_transmitter_v2(), data))
}

/// Validate one built call against the profile's exact allowlist.
pub fn validate_call_for_profile(profile: &EvmProfile, call: &EvmCall) -> Result<(), EvmError> {
    validate_call_parts(profile, call.to(), call.data(), call.value())
}

pub(crate) fn validate_call_parts(
    profile: &EvmProfile,
    to: &EvmAddress,
    data: &[u8],
    value: u128,
) -> Result<(), EvmError> {
    if value != 0 || data.len() < 4 || data.len() > MAX_CALLDATA_BYTES {
        return Err(EvmError::UnsupportedCall);
    }
    if *to == profile.native_usdc() {
        return validate_usdc_call(profile, data);
    }
    if *to == profile.token_messenger_v2() {
        return validate_deposit_for_burn(profile, data);
    }
    if *to == profile.message_transmitter_v2() {
        return validate_receive_message(data);
    }
    Err(EvmError::UnsupportedCall)
}

fn validate_usdc_call(profile: &EvmProfile, data: &[u8]) -> Result<(), EvmError> {
    if data.len() != 4 + 2 * WORD_BYTES {
        return Err(EvmError::InvalidCalldata);
    }
    let selector = &data[..4];
    if selector == SELECTOR_ALLOWANCE {
        let _owner = word_from_address(&data[4..36])?;
        let spender = word_from_address(&data[36..68])?;
        profile.verify_spender(&spender)?;
        Ok(())
    } else if selector == SELECTOR_APPROVE {
        let spender = word_from_address(&data[4..36])?;
        profile.verify_spender(&spender)?;
        let amount = EvmU256::from_be_bytes(
            data[36..68]
                .try_into()
                .map_err(|_| EvmError::InvalidCalldata)?,
        );
        if amount.to_be_bytes().iter().all(|byte| *byte == 0xff) {
            return Err(EvmError::InfiniteApprovalNotAllowed);
        }
        let Some(units) = amount.as_u64() else {
            return Err(EvmError::InfiniteApprovalNotAllowed);
        };
        if units == 0 || units > MAX_BRIDGE_USDC_BASE_UNITS {
            return Err(EvmError::InvalidCalldata);
        }
        Ok(())
    } else {
        Err(EvmError::UnsupportedCall)
    }
}

fn validate_deposit_for_burn(profile: &EvmProfile, data: &[u8]) -> Result<(), EvmError> {
    if data.len() != 4 + 7 * WORD_BYTES || data[..4] != SELECTOR_DEPOSIT_FOR_BURN {
        return Err(EvmError::UnsupportedCall);
    }
    let amount = EvmU256::from_be_bytes(
        data[4..36]
            .try_into()
            .map_err(|_| EvmError::InvalidCalldata)?,
    );
    let Some(amount_units) = amount.as_u64() else {
        return Err(EvmError::InvalidCalldata);
    };
    if amount_units == 0 || amount_units > MAX_BRIDGE_USDC_BASE_UNITS {
        return Err(EvmError::InvalidCalldata);
    }
    let destination_domain = word_from_u32(&data[36..68])?;
    if destination_domain != CCTP_DOMAIN_SOLANA {
        return Err(EvmError::InvalidCalldata);
    }
    if data[68..100].iter().all(|byte| *byte == 0) {
        return Err(EvmError::InvalidCalldata);
    }
    let burn_token = word_from_address(&data[100..132])?;
    profile.verify_native_usdc_address(&burn_token)?;
    if data[132..164].iter().any(|byte| *byte != 0) {
        return Err(EvmError::InvalidCalldata);
    }
    let max_fee = EvmU256::from_be_bytes(
        data[164..196]
            .try_into()
            .map_err(|_| EvmError::InvalidCalldata)?,
    );
    let Some(max_fee_units) = max_fee.as_u64() else {
        return Err(EvmError::InvalidCalldata);
    };
    if max_fee_units >= amount_units {
        return Err(EvmError::InvalidCalldata);
    }
    let threshold = word_from_u32(&data[196..228])?;
    if threshold != profile.min_finality_threshold(BridgeMode::Standard)
        && threshold != profile.min_finality_threshold(BridgeMode::Fast)
    {
        return Err(EvmError::InvalidCalldata);
    }
    Ok(())
}

fn validate_receive_message(data: &[u8]) -> Result<(), EvmError> {
    if data.len() < 4 + 4 * WORD_BYTES || data[..4] != SELECTOR_RECEIVE_MESSAGE {
        return Err(EvmError::UnsupportedCall);
    }
    let (message, attestation) = decode_two_dynamic_bytes(&data[4..])?;
    if message.is_empty()
        || message.len() > MAX_BRIDGE_TRANSACTION_BYTES
        || attestation.is_empty()
        || attestation.len() > MAX_BRIDGE_ATTESTATION_BYTES
    {
        return Err(EvmError::InvalidCalldata);
    }
    Ok(())
}

fn decode_two_dynamic_bytes(args: &[u8]) -> Result<(&[u8], &[u8]), EvmError> {
    if args.len() < 2 * WORD_BYTES || args.len() % WORD_BYTES != 0 {
        return Err(EvmError::InvalidCalldata);
    }
    let first_offset = read_offset(&args[0..32])?;
    let second_offset = read_offset(&args[32..64])?;
    if first_offset != 2 * WORD_BYTES
        || second_offset < first_offset + WORD_BYTES
        || second_offset % WORD_BYTES != 0
    {
        return Err(EvmError::InvalidCalldata);
    }
    let first_len = read_offset(
        args.get(first_offset..first_offset + WORD_BYTES)
            .ok_or(EvmError::InvalidCalldata)?,
    )?;
    let first_padded = first_len
        .checked_add(31)
        .map(|value| (value / 32) * 32)
        .ok_or(EvmError::InvalidCalldata)?;
    if second_offset != first_offset + WORD_BYTES + first_padded {
        return Err(EvmError::InvalidCalldata);
    }
    let second_len = read_offset(
        args.get(second_offset..second_offset + WORD_BYTES)
            .ok_or(EvmError::InvalidCalldata)?,
    )?;
    let second_padded = second_len
        .checked_add(31)
        .map(|value| (value / 32) * 32)
        .ok_or(EvmError::InvalidCalldata)?;
    let second_end = second_offset
        .checked_add(WORD_BYTES)
        .and_then(|value| value.checked_add(second_padded))
        .ok_or(EvmError::InvalidCalldata)?;
    if second_end != args.len() {
        return Err(EvmError::InvalidCalldata);
    }
    let first_start = first_offset + WORD_BYTES;
    let first_end = first_start
        .checked_add(first_len)
        .ok_or(EvmError::InvalidCalldata)?;
    let second_start = second_offset + WORD_BYTES;
    let second_end_data = second_start
        .checked_add(second_len)
        .ok_or(EvmError::InvalidCalldata)?;
    Ok((
        args.get(first_start..first_end)
            .ok_or(EvmError::InvalidCalldata)?,
        args.get(second_start..second_end_data)
            .ok_or(EvmError::InvalidCalldata)?,
    ))
}

fn read_offset(word: &[u8]) -> Result<usize, EvmError> {
    if word.len() != WORD_BYTES {
        return Err(EvmError::InvalidCalldata);
    }
    let value = EvmU256::from_be_bytes(word.try_into().map_err(|_| EvmError::InvalidCalldata)?);
    let value = value.as_u64().ok_or(EvmError::InvalidCalldata)?;
    usize::try_from(value).map_err(|_| EvmError::InvalidCalldata)
}
