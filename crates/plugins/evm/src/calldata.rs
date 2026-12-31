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

use uniclaviger_kernel::machine;

use crate::{EvmError, EvmProfile};

/// Fixed 4-byte selector for `approve(address,uint256)`.
const SELECTOR_APPROVE: [u8; 4] = [0x09, 0x5e, 0xa7, 0xb3];
/// Fixed 4-byte selector for `allowance(address,address)`.
const SELECTOR_ALLOWANCE: [u8; 4] = [0xdd, 0x62, 0xed, 0x3e];
/// Fixed 4-byte selector for
/// `depositForBurn(uint256,uint32,bytes32,address,bytes32,uint256,uint32)`.
const SELECTOR_DEPOSIT_FOR_BURN: [u8; 4] = [0x8e, 0x02, 0x50, 0xee];
/// Fixed 4-byte selector for `receiveMessage(bytes,bytes)`.
const SELECTOR_RECEIVE_MESSAGE: [u8; 4] = [0x57, 0xec, 0xfd, 0x28];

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
pub(crate) fn build_allowance_call(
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
pub(crate) fn build_approve_call(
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
fn build_deposit_for_burn_call(
    profile: &EvmProfile,
    amount: UsdcAmount,
    recipient: &BridgeRecipient,
    max_fee: UsdcFee,
    mode: BridgeMode,
) -> Result<EvmCall, EvmError> {
    if recipient.chain() != BridgeChain::SolanaMainnetBeta {
        return Err(EvmError::UnsupportedNetwork);
    }
    let route = BridgeRoute::new(profile.chain(), recipient.chain());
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
fn build_receive_message_call(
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


machine! {
    /// ValidateSpender operation: a spender is accepted only when it is one of
    /// the profile's designated CCTP spenders. Every other cell is an explicit
    /// reject returning `None` with no self-loop.
    pub validate_spender_flow {
        initial: Requested;
        states { Requested, Checking, Finalizing }
        terminal { Valid, SpenderNotAllowed }
        events { Begin, SpenderAccepted, SpenderRejected, ReachValid, ReachSpenderNotAllowed }
        open {}
        transitions {
            Requested { Begin => Checking }
            Checking {
                SpenderAccepted => Finalizing,
                SpenderRejected => Finalizing,
            }
            Finalizing {
                ReachValid => Valid,
                ReachSpenderNotAllowed => SpenderNotAllowed,
            }
        }
        reject {
            Requested {
                SpenderAccepted, SpenderRejected, ReachValid, ReachSpenderNotAllowed
            }
            Checking { Begin, ReachValid, ReachSpenderNotAllowed }
            Finalizing { Begin, SpenderAccepted, SpenderRejected }
        }
    }
}

/// Declared input for the ValidateSpender operation.
#[derive(Debug, Clone)]
pub struct ValidateSpenderInput {
    pub profile: &'static EvmProfile,
    pub spender: EvmAddress,
}

/// ValidateSpender answer: Valid or named SpenderNotAllowed refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidateSpenderOutcome {
    Valid,
    SpenderNotAllowed,
}

impl ValidateSpenderOutcome {
    pub fn terminal_state(&self) -> validate_spender_flow::State {
        match self {
            Self::Valid => validate_spender_flow::State::Valid,
            Self::SpenderNotAllowed => validate_spender_flow::State::SpenderNotAllowed,
        }
    }

    pub fn into_result(self) -> Result<(), EvmError> {
        match self {
            Self::Valid => Ok(()),
            Self::SpenderNotAllowed => Err(EvmError::SpenderNotAllowed),
        }
    }
}

/// The single public ValidateSpender operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ValidateSpenderTask;

impl ValidateSpenderTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ValidateSpenderInput) -> ValidateSpenderOutcome {
        let mut state = validate_spender_flow::State::Requested
            .step(validate_spender_flow::Event::Begin)
            .expect("validate_spender_flow accepts Begin from Requested");
        if input.profile.verify_spender(&input.spender).is_ok() {
            state = state
                .step(validate_spender_flow::Event::SpenderAccepted)
                .expect("validate_spender_flow declares accepted spender");
            let terminal = state
                .step(validate_spender_flow::Event::ReachValid)
                .expect("validate_spender_flow reaches Valid");
            debug_assert_eq!(terminal, validate_spender_flow::State::Valid);
            ValidateSpenderOutcome::Valid
        } else {
            state = state
                .step(validate_spender_flow::Event::SpenderRejected)
                .expect("validate_spender_flow declares rejected spender");
            let terminal = state
                .step(validate_spender_flow::Event::ReachSpenderNotAllowed)
                .expect("validate_spender_flow reaches SpenderNotAllowed");
            debug_assert_eq!(
                terminal,
                validate_spender_flow::State::SpenderNotAllowed
            );
            ValidateSpenderOutcome::SpenderNotAllowed
        }
    }
}

machine! {
    /// BuildApproval operation: build the exact-amount native USDC `approve`
    /// call for the profile's designated CCTP spender. Every other cell is an
    /// explicit reject returning `None` with no self-loop.
    pub build_approval_flow {
        initial: Requested;
        states { Requested, Building, Finalizing }
        terminal { Call, SpenderNotAllowed, InfiniteApprovalNotAllowed }
        events {
            Begin, Built, SpenderRejected, AmountRejected,
            ReachCall, ReachSpenderNotAllowed, ReachInfiniteApproval
        }
        open {}
        transitions {
            Requested { Begin => Building }
            Building {
                Built => Finalizing,
                SpenderRejected => Finalizing,
                AmountRejected => Finalizing,
            }
            Finalizing {
                ReachCall => Call,
                ReachSpenderNotAllowed => SpenderNotAllowed,
                ReachInfiniteApproval => InfiniteApprovalNotAllowed,
            }
        }
        reject {
            Requested {
                Built, SpenderRejected, AmountRejected, ReachCall,
                ReachSpenderNotAllowed, ReachInfiniteApproval
            }
            Building {
                Begin, ReachCall, ReachSpenderNotAllowed, ReachInfiniteApproval
            }
            Finalizing { Begin, Built, SpenderRejected, AmountRejected }
        }
    }
}

/// Declared input for the BuildApproval operation.
#[derive(Debug, Clone)]
pub struct BuildApprovalInput {
    pub profile: &'static EvmProfile,
    pub spender: EvmAddress,
    pub amount: UsdcAmount,
}

/// BuildApproval answer: one exact approval call or a named refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildApprovalOutcome {
    Call { call: EvmCall },
    SpenderNotAllowed,
    InfiniteApprovalNotAllowed,
}

impl BuildApprovalOutcome {
    pub fn terminal_state(&self) -> build_approval_flow::State {
        match self {
            Self::Call { .. } => build_approval_flow::State::Call,
            Self::SpenderNotAllowed => build_approval_flow::State::SpenderNotAllowed,
            Self::InfiniteApprovalNotAllowed => {
                build_approval_flow::State::InfiniteApprovalNotAllowed
            }
        }
    }

    pub fn call(&self) -> Option<&EvmCall> {
        match self {
            Self::Call { call } => Some(call),
            Self::SpenderNotAllowed | Self::InfiniteApprovalNotAllowed => None,
        }
    }

    pub fn into_result(self) -> Result<EvmCall, EvmError> {
        match self {
            Self::Call { call } => Ok(call),
            Self::SpenderNotAllowed => Err(EvmError::SpenderNotAllowed),
            Self::InfiniteApprovalNotAllowed => Err(EvmError::InfiniteApprovalNotAllowed),
        }
    }
}

/// The single public BuildApproval operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BuildApprovalTask;

impl BuildApprovalTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: BuildApprovalInput) -> BuildApprovalOutcome {
        let mut state = build_approval_flow::State::Requested
            .step(build_approval_flow::Event::Begin)
            .expect("build_approval_flow accepts Begin from Requested");
        match build_approve_call(input.profile, &input.spender, input.amount) {
            Ok(call) => {
                state = state
                    .step(build_approval_flow::Event::Built)
                    .expect("build_approval_flow declares built call");
                let terminal = state
                    .step(build_approval_flow::Event::ReachCall)
                    .expect("build_approval_flow reaches Call");
                debug_assert_eq!(terminal, build_approval_flow::State::Call);
                BuildApprovalOutcome::Call { call }
            }
            Err(EvmError::SpenderNotAllowed) => {
                state = state
                    .step(build_approval_flow::Event::SpenderRejected)
                    .expect("build_approval_flow declares wrong spender");
                let terminal = state
                    .step(build_approval_flow::Event::ReachSpenderNotAllowed)
                    .expect("build_approval_flow reaches SpenderNotAllowed");
                debug_assert_eq!(terminal, build_approval_flow::State::SpenderNotAllowed);
                BuildApprovalOutcome::SpenderNotAllowed
            }
            Err(_) => {
                state = state
                    .step(build_approval_flow::Event::AmountRejected)
                    .expect("build_approval_flow declares invalid amount");
                let terminal = state
                    .step(build_approval_flow::Event::ReachInfiniteApproval)
                    .expect("build_approval_flow reaches InfiniteApprovalNotAllowed");
                debug_assert_eq!(
                    terminal,
                    build_approval_flow::State::InfiniteApprovalNotAllowed
                );
                BuildApprovalOutcome::InfiniteApprovalNotAllowed
            }
        }
    }
}

machine! {
    /// BuildBurn operation: build the fixed TokenMessengerV2 `depositForBurn`
    /// call for one approved EVM-to-Solana native USDC route. Every other cell
    /// is an explicit reject returning `None` with no self-loop.
    pub build_burn_flow {
        initial: Requested;
        states { Requested, Building, Finalizing }
        terminal { Call, UnsupportedNetwork, InvalidRequest, ProfileMismatch }
        events {
            Begin, Built, Unsupported, InvalidInput, ProfileInvalid,
            ReachCall, ReachUnsupportedNetwork, ReachInvalidRequest, ReachProfileMismatch
        }
        open {}
        transitions {
            Requested { Begin => Building }
            Building {
                Built => Finalizing,
                Unsupported => Finalizing,
                InvalidInput => Finalizing,
                ProfileInvalid => Finalizing,
            }
            Finalizing {
                ReachCall => Call,
                ReachUnsupportedNetwork => UnsupportedNetwork,
                ReachInvalidRequest => InvalidRequest,
                ReachProfileMismatch => ProfileMismatch,
            }
        }
        reject {
            Requested {
                Built, Unsupported, InvalidInput, ProfileInvalid, ReachCall,
                ReachUnsupportedNetwork, ReachInvalidRequest, ReachProfileMismatch
            }
            Building {
                Begin, ReachCall, ReachUnsupportedNetwork, ReachInvalidRequest,
                ReachProfileMismatch
            }
            Finalizing { Begin, Built, Unsupported, InvalidInput, ProfileInvalid }
        }
    }
}

/// Declared input for the BuildBurn operation.
#[derive(Debug, Clone)]
pub struct BuildBurnInput {
    pub profile: &'static EvmProfile,
    pub amount: UsdcAmount,
    pub recipient: BridgeRecipient,
    pub max_fee: UsdcFee,
    pub mode: BridgeMode,
}

/// BuildBurn answer: one fixed burn call or a named refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildBurnOutcome {
    Call { call: EvmCall },
    UnsupportedNetwork,
    InvalidRequest,
    ProfileMismatch,
}

impl BuildBurnOutcome {
    pub fn terminal_state(&self) -> build_burn_flow::State {
        match self {
            Self::Call { .. } => build_burn_flow::State::Call,
            Self::UnsupportedNetwork => build_burn_flow::State::UnsupportedNetwork,
            Self::InvalidRequest => build_burn_flow::State::InvalidRequest,
            Self::ProfileMismatch => build_burn_flow::State::ProfileMismatch,
        }
    }

    pub fn call(&self) -> Option<&EvmCall> {
        match self {
            Self::Call { call } => Some(call),
            Self::UnsupportedNetwork | Self::InvalidRequest | Self::ProfileMismatch => None,
        }
    }

    pub fn into_result(self) -> Result<EvmCall, EvmError> {
        match self {
            Self::Call { call } => Ok(call),
            Self::UnsupportedNetwork => Err(EvmError::UnsupportedNetwork),
            Self::InvalidRequest => Err(EvmError::InvalidRequest),
            Self::ProfileMismatch => Err(EvmError::ProfileMismatch),
        }
    }
}

/// The single public BuildBurn operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BuildBurnTask;

impl BuildBurnTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: BuildBurnInput) -> BuildBurnOutcome {
        let mut state = build_burn_flow::State::Requested
            .step(build_burn_flow::Event::Begin)
            .expect("build_burn_flow accepts Begin from Requested");
        match build_deposit_for_burn_call(
            input.profile,
            input.amount,
            &input.recipient,
            input.max_fee,
            input.mode,
        ) {
            Ok(call) => {
                state = state
                    .step(build_burn_flow::Event::Built)
                    .expect("build_burn_flow declares built call");
                let terminal = state
                    .step(build_burn_flow::Event::ReachCall)
                    .expect("build_burn_flow reaches Call");
                debug_assert_eq!(terminal, build_burn_flow::State::Call);
                BuildBurnOutcome::Call { call }
            }
            Err(EvmError::UnsupportedNetwork) => {
                state = state
                    .step(build_burn_flow::Event::Unsupported)
                    .expect("build_burn_flow declares unsupported recipient");
                let terminal = state
                    .step(build_burn_flow::Event::ReachUnsupportedNetwork)
                    .expect("build_burn_flow reaches UnsupportedNetwork");
                debug_assert_eq!(terminal, build_burn_flow::State::UnsupportedNetwork);
                BuildBurnOutcome::UnsupportedNetwork
            }
            Err(EvmError::InvalidRequest) => {
                state = state
                    .step(build_burn_flow::Event::InvalidInput)
                    .expect("build_burn_flow declares invalid input");
                let terminal = state
                    .step(build_burn_flow::Event::ReachInvalidRequest)
                    .expect("build_burn_flow reaches InvalidRequest");
                debug_assert_eq!(terminal, build_burn_flow::State::InvalidRequest);
                BuildBurnOutcome::InvalidRequest
            }
            Err(_) => {
                state = state
                    .step(build_burn_flow::Event::ProfileInvalid)
                    .expect("build_burn_flow declares profile mismatch");
                let terminal = state
                    .step(build_burn_flow::Event::ReachProfileMismatch)
                    .expect("build_burn_flow reaches ProfileMismatch");
                debug_assert_eq!(terminal, build_burn_flow::State::ProfileMismatch);
                BuildBurnOutcome::ProfileMismatch
            }
        }
    }
}

machine! {
    /// BuildReceive operation: build the fixed MessageTransmitterV2
    /// `receiveMessage` call for one verified message and attestation. Every
    /// other cell is an explicit reject returning `None` with no self-loop.
    pub build_receive_flow {
        initial: Requested;
        states { Requested, Building, Finalizing }
        terminal { Call, InvalidCalldata }
        events { Begin, Built, InvalidInput, ReachCall, ReachInvalidCalldata }
        open {}
        transitions {
            Requested { Begin => Building }
            Building {
                Built => Finalizing,
                InvalidInput => Finalizing,
            }
            Finalizing {
                ReachCall => Call,
                ReachInvalidCalldata => InvalidCalldata,
            }
        }
        reject {
            Requested { Built, InvalidInput, ReachCall, ReachInvalidCalldata }
            Building { Begin, ReachCall, ReachInvalidCalldata }
            Finalizing { Begin, Built, InvalidInput }
        }
    }
}

/// Declared input for the BuildReceive operation.
#[derive(Debug, Clone, Copy)]
pub struct BuildReceiveInput<'a> {
    pub profile: &'static EvmProfile,
    pub message: &'a [u8],
    pub attestation: &'a [u8],
}

/// BuildReceive answer: one fixed receive call or InvalidCalldata refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildReceiveOutcome {
    Call { call: EvmCall },
    InvalidCalldata,
}

impl BuildReceiveOutcome {
    pub fn terminal_state(&self) -> build_receive_flow::State {
        match self {
            Self::Call { .. } => build_receive_flow::State::Call,
            Self::InvalidCalldata => build_receive_flow::State::InvalidCalldata,
        }
    }

    pub fn call(&self) -> Option<&EvmCall> {
        match self {
            Self::Call { call } => Some(call),
            Self::InvalidCalldata => None,
        }
    }

    pub fn into_result(self) -> Result<EvmCall, EvmError> {
        match self {
            Self::Call { call } => Ok(call),
            Self::InvalidCalldata => Err(EvmError::InvalidCalldata),
        }
    }
}

/// The single public BuildReceive operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct BuildReceiveTask;

impl BuildReceiveTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: BuildReceiveInput<'_>) -> BuildReceiveOutcome {
        let mut state = build_receive_flow::State::Requested
            .step(build_receive_flow::Event::Begin)
            .expect("build_receive_flow accepts Begin from Requested");
        match build_receive_message_call(input.profile, input.message, input.attestation) {
            Ok(call) => {
                state = state
                    .step(build_receive_flow::Event::Built)
                    .expect("build_receive_flow declares built call");
                let terminal = state
                    .step(build_receive_flow::Event::ReachCall)
                    .expect("build_receive_flow reaches Call");
                debug_assert_eq!(terminal, build_receive_flow::State::Call);
                BuildReceiveOutcome::Call { call }
            }
            Err(_) => {
                state = state
                    .step(build_receive_flow::Event::InvalidInput)
                    .expect("build_receive_flow declares invalid calldata");
                let terminal = state
                    .step(build_receive_flow::Event::ReachInvalidCalldata)
                    .expect("build_receive_flow reaches InvalidCalldata");
                debug_assert_eq!(terminal, build_receive_flow::State::InvalidCalldata);
                BuildReceiveOutcome::InvalidCalldata
            }
        }
    }
}

machine! {
    /// ValidateCall operation: validate one built call against the profile's
    /// exact allowlist, rejecting wrong tokens, forbidden calls and wrong
    /// spenders. Every other cell is an explicit reject returning `None` with
    /// no self-loop.
    pub validate_call_flow {
        initial: Requested;
        states { Requested, Checking, Finalizing }
        terminal {
            Valid, UnsupportedCall, InvalidCalldata, WrongAsset,
            SpenderNotAllowed, InfiniteApprovalNotAllowed
        }
        events {
            Begin, Valid, Unsupported, InvalidInput, WrongToken, SpenderRejected,
            InfiniteApproval, ReachValid, ReachUnsupportedCall,
            ReachInvalidCalldata, ReachWrongAsset, ReachSpenderNotAllowed,
            ReachInfiniteApproval
        }
        open {}
        transitions {
            Requested { Begin => Checking }
            Checking {
                Valid => Finalizing,
                Unsupported => Finalizing,
                InvalidInput => Finalizing,
                WrongToken => Finalizing,
                SpenderRejected => Finalizing,
                InfiniteApproval => Finalizing,
            }
            Finalizing {
                ReachValid => Valid,
                ReachUnsupportedCall => UnsupportedCall,
                ReachInvalidCalldata => InvalidCalldata,
                ReachWrongAsset => WrongAsset,
                ReachSpenderNotAllowed => SpenderNotAllowed,
                ReachInfiniteApproval => InfiniteApprovalNotAllowed,
            }
        }
        reject {
            Requested {
                Valid, Unsupported, InvalidInput, WrongToken, SpenderRejected,
                InfiniteApproval, ReachValid, ReachUnsupportedCall,
                ReachInvalidCalldata, ReachWrongAsset, ReachSpenderNotAllowed,
                ReachInfiniteApproval
            }
            Checking {
                Begin, ReachValid, ReachUnsupportedCall, ReachInvalidCalldata,
                ReachWrongAsset, ReachSpenderNotAllowed, ReachInfiniteApproval
            }
            Finalizing {
                Begin, Valid, Unsupported, InvalidInput, WrongToken,
                SpenderRejected, InfiniteApproval
            }
        }
    }
}

/// Declared input for the ValidateCall operation.
#[derive(Debug, Clone, Copy)]
pub struct ValidateCallInput<'a> {
    pub profile: &'static EvmProfile,
    pub call: &'a EvmCall,
}

/// ValidateCall answer: Valid or a named forbidden-call/token/spender refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValidateCallOutcome {
    Valid,
    UnsupportedCall,
    InvalidCalldata,
    WrongAsset,
    SpenderNotAllowed,
    InfiniteApprovalNotAllowed,
}

impl ValidateCallOutcome {
    pub fn terminal_state(&self) -> validate_call_flow::State {
        match self {
            Self::Valid => validate_call_flow::State::Valid,
            Self::UnsupportedCall => validate_call_flow::State::UnsupportedCall,
            Self::InvalidCalldata => validate_call_flow::State::InvalidCalldata,
            Self::WrongAsset => validate_call_flow::State::WrongAsset,
            Self::SpenderNotAllowed => validate_call_flow::State::SpenderNotAllowed,
            Self::InfiniteApprovalNotAllowed => {
                validate_call_flow::State::InfiniteApprovalNotAllowed
            }
        }
    }

    pub fn into_result(self) -> Result<(), EvmError> {
        match self {
            Self::Valid => Ok(()),
            Self::UnsupportedCall => Err(EvmError::UnsupportedCall),
            Self::InvalidCalldata => Err(EvmError::InvalidCalldata),
            Self::WrongAsset => Err(EvmError::WrongAsset),
            Self::SpenderNotAllowed => Err(EvmError::SpenderNotAllowed),
            Self::InfiniteApprovalNotAllowed => Err(EvmError::InfiniteApprovalNotAllowed),
        }
    }
}

/// The single public ValidateCall operation handle.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ValidateCallTask;

impl ValidateCallTask {
    pub fn new() -> Self {
        Self
    }

    pub fn run(&self, input: ValidateCallInput<'_>) -> ValidateCallOutcome {
        let mut state = validate_call_flow::State::Requested
            .step(validate_call_flow::Event::Begin)
            .expect("validate_call_flow accepts Begin from Requested");
        let (event, terminal_event, outcome) = match validate_call_parts(
            input.profile,
            input.call.to(),
            input.call.data(),
            input.call.value(),
        ) {
            Ok(()) => (
                validate_call_flow::Event::Valid,
                validate_call_flow::Event::ReachValid,
                ValidateCallOutcome::Valid,
            ),
            Err(EvmError::UnsupportedCall) => (
                validate_call_flow::Event::Unsupported,
                validate_call_flow::Event::ReachUnsupportedCall,
                ValidateCallOutcome::UnsupportedCall,
            ),
            Err(EvmError::WrongAsset) => (
                validate_call_flow::Event::WrongToken,
                validate_call_flow::Event::ReachWrongAsset,
                ValidateCallOutcome::WrongAsset,
            ),
            Err(EvmError::SpenderNotAllowed) => (
                validate_call_flow::Event::SpenderRejected,
                validate_call_flow::Event::ReachSpenderNotAllowed,
                ValidateCallOutcome::SpenderNotAllowed,
            ),
            Err(EvmError::InfiniteApprovalNotAllowed) => (
                validate_call_flow::Event::InfiniteApproval,
                validate_call_flow::Event::ReachInfiniteApproval,
                ValidateCallOutcome::InfiniteApprovalNotAllowed,
            ),
            Err(_) => (
                validate_call_flow::Event::InvalidInput,
                validate_call_flow::Event::ReachInvalidCalldata,
                ValidateCallOutcome::InvalidCalldata,
            ),
        };
        state = state
            .step(event)
            .expect("validate_call_flow declares the validation event");
        let terminal = state
            .step(terminal_event)
            .expect("validate_call_flow reaches its typed terminal");
        debug_assert_eq!(terminal, outcome.terminal_state());
        outcome
    }
}
