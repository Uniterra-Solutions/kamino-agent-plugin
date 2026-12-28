//! Solana CCTP V2 instruction builders, canonical legacy message encoding and
//! frozen signed transaction wire encoding.
//!
//! Only the two frozen CCTP V2 programs can appear in any planned instruction.
//! The legacy message uses the same canonical account ordering as the Solana
//! runtime (fee payer first, then writable signers, read-only signers,
//! writable non-signers and read-only non-signers, each sorted by public key).

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use solana_pubkey::Pubkey;
use uniclaviger_data::bridge::{BridgeError, BridgeErrorCode, BridgeStage};
use uniclaviger_data::write::{MAX_TRANSACTION_BYTES, MAX_UNSIGNED_MESSAGE_BYTES};

use crate::ata;
use crate::message::ParsedMessage;
use crate::program::{self, bridge_error};

pub(crate) const DEPOSIT_FOR_BURN_DISCRIMINATOR: [u8; 8] =
    [0xd7, 0x3c, 0x3d, 0x2e, 0x72, 0x37, 0x80, 0xb0];
pub(crate) const RECEIVE_MESSAGE_DISCRIMINATOR: [u8; 8] =
    [0x26, 0x90, 0x7f, 0xe1, 0x1f, 0xe1, 0xee, 0x19];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AccountMetaData {
    pub(crate) pubkey: Pubkey,
    pub(crate) is_signer: bool,
    pub(crate) is_writable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstructionData {
    pub(crate) program_id: Pubkey,
    pub(crate) accounts: Vec<AccountMetaData>,
    pub(crate) data: Vec<u8>,
}

fn meta(pubkey: Pubkey, is_signer: bool, is_writable: bool) -> AccountMetaData {
    AccountMetaData {
        pubkey,
        is_signer,
        is_writable,
    }
}

fn invalid_input(next_action: &'static str) -> BridgeError {
    bridge_error(
        BridgeErrorCode::InvalidInput,
        BridgeStage::Precheck,
        false,
        next_action,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DepositForBurnPlan {
    pub(crate) owner: Pubkey,
    pub(crate) burn_token_account: Pubkey,
    pub(crate) event_account: Pubkey,
    pub(crate) destination_domain: u32,
    pub(crate) mint_recipient: [u8; 32],
    pub(crate) destination_caller: [u8; 32],
    pub(crate) amount: u64,
    pub(crate) max_fee: u64,
    pub(crate) min_finality_threshold: u32,
}

pub(crate) fn build_deposit_for_burn_instruction(plan: &DepositForBurnPlan) -> InstructionData {
    let usdc_mint = program::native_usdc_mint();
    let tm = program::token_messenger_minter_v2_program();
    let mt = program::message_transmitter_v2_program();
    let domain = uniclaviger_data::bridge::CctpDomain::new(plan.destination_domain)
        .expect("task validates destination domain");
    let accounts = vec![
        meta(plan.owner, true, false),
        meta(plan.owner, true, true),
        meta(program::sender_authority_pda(), false, false),
        meta(plan.burn_token_account, false, true),
        meta(program::denylist_account_pda(&plan.owner), false, false),
        meta(program::message_transmitter_pda(), false, true),
        meta(program::token_messenger_pda(), false, false),
        meta(program::remote_token_messenger_pda(domain), false, false),
        meta(program::token_minter_pda(), false, false),
        meta(program::local_token_pda(&usdc_mint), false, true),
        meta(usdc_mint, false, true),
        meta(plan.event_account, true, true),
        meta(mt, false, false),
        meta(tm, false, false),
        meta(program::spl_token_program(), false, false),
        meta(program::system_program(), false, false),
        meta(program::event_authority_pda(&tm), false, false),
        meta(tm, false, false),
    ];
    let mut data = Vec::with_capacity(8 + 8 + 4 + 32 + 32 + 8 + 4);
    data.extend_from_slice(&DEPOSIT_FOR_BURN_DISCRIMINATOR);
    data.extend_from_slice(&plan.amount.to_le_bytes());
    data.extend_from_slice(&plan.destination_domain.to_le_bytes());
    data.extend_from_slice(&plan.mint_recipient);
    data.extend_from_slice(&plan.destination_caller);
    data.extend_from_slice(&plan.max_fee.to_le_bytes());
    data.extend_from_slice(&plan.min_finality_threshold.to_le_bytes());
    InstructionData {
        program_id: tm,
        accounts,
        data,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReceiveMessagePlan {
    pub(crate) payer: Pubkey,
    pub(crate) message: ParsedMessage,
    pub(crate) attestation: Vec<u8>,
    pub(crate) recipient_token_account: Pubkey,
    pub(crate) fee_recipient: Pubkey,
}

pub(crate) fn build_receive_message_instruction(plan: &ReceiveMessagePlan) -> InstructionData {
    let usdc_mint = program::native_usdc_mint();
    let tm = program::token_messenger_minter_v2_program();
    let mt = program::message_transmitter_v2_program();
    let fee_recipient_wallet = program::pubkey_to_wallet(plan.fee_recipient);
    let usdc_wallet = program::pubkey_to_wallet(usdc_mint);
    let fee_recipient_ata =
        ata::derive_associated_token_address(&fee_recipient_wallet, &usdc_wallet);

    let mut accounts = vec![
        meta(plan.payer, true, true),
        meta(plan.payer, true, false),
        meta(
            program::message_transmitter_authority_pda(&tm),
            false,
            false,
        ),
        meta(program::message_transmitter_pda(), false, false),
        meta(program::used_nonce_pda(&plan.message.nonce), false, true),
        meta(tm, false, false),
        meta(program::system_program(), false, false),
        meta(program::event_authority_pda(&mt), false, false),
        meta(mt, false, false),
        // Remaining accounts forwarded by receive_message to the receiver.
        meta(program::token_messenger_pda(), false, false),
        meta(
            program::remote_token_messenger_pda(plan.message.source_domain),
            false,
            false,
        ),
        meta(program::token_minter_pda(), false, false),
        meta(program::local_token_pda(&usdc_mint), false, true),
        meta(
            program::token_pair_pda(plan.message.source_domain, &plan.message.burn_token),
            false,
            false,
        ),
        meta(fee_recipient_ata, false, true),
        meta(plan.recipient_token_account, false, true),
        meta(program::custody_token_account_pda(&usdc_mint), false, true),
        meta(program::spl_token_program(), false, false),
        meta(program::event_authority_pda(&tm), false, false),
        meta(tm, false, false),
    ];
    accounts.shrink_to_fit();

    let mut data = Vec::with_capacity(8 + 4 + plan.message.raw.len() + 4 + plan.attestation.len());
    data.extend_from_slice(&RECEIVE_MESSAGE_DISCRIMINATOR);
    data.extend_from_slice(&(plan.message.raw.len() as u32).to_le_bytes());
    data.extend_from_slice(&plan.message.raw);
    data.extend_from_slice(&(plan.attestation.len() as u32).to_le_bytes());
    data.extend_from_slice(&plan.attestation);
    InstructionData {
        program_id: mt,
        accounts,
        data,
    }
}

pub(crate) fn parse_blockhash(text: &str) -> Result<[u8; 32], BridgeError> {
    if text.is_empty() || text.len() > 44 || text.chars().any(char::is_whitespace) {
        return Err(invalid_input("provide a canonical Solana blockhash"));
    }
    let pubkey = Pubkey::from_str(text)
        .map_err(|_| invalid_input("provide a canonical Solana blockhash"))?;
    if pubkey.to_string() != text {
        return Err(invalid_input("provide a canonical Solana blockhash"));
    }
    Ok(pubkey.to_bytes())
}

fn encode_shortvec(value: usize) -> Result<Vec<u8>, BridgeError> {
    let mut remaining = u16::try_from(value).map_err(|_| {
        bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Precheck,
            false,
            "Solana message has too many entries",
        )
    })?;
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

#[derive(Debug, Clone, Copy, Default)]
struct KeyMeta {
    is_signer: bool,
    is_writable: bool,
    is_invoked: bool,
}

/// Compile one canonical legacy Solana message. Only the fixed CCTP V2
/// programs are accepted as instruction program IDs.
pub(crate) fn compile_legacy_message(
    fee_payer: &Pubkey,
    recent_blockhash: [u8; 32],
    instructions: &[InstructionData],
) -> Result<Vec<u8>, BridgeError> {
    if instructions.is_empty() {
        return Err(invalid_input("plan must contain one CCTP instruction"));
    }
    let mut metas: BTreeMap<[u8; 32], KeyMeta> = BTreeMap::new();
    for instruction in instructions {
        if !program::is_bridge_program(&instruction.program_id) {
            return Err(bridge_error(
                BridgeErrorCode::InvalidInput,
                BridgeStage::Precheck,
                false,
                "only CCTP V2 programs are allowed",
            ));
        }
        if instruction.program_id == *fee_payer {
            return Err(invalid_input("fee payer cannot be a program"));
        }
        let program_meta = metas.entry(instruction.program_id.to_bytes()).or_default();
        if program_meta.is_signer || program_meta.is_writable {
            return Err(invalid_input("program id has conflicting account flags"));
        }
        program_meta.is_invoked = true;
        for account in &instruction.accounts {
            let entry = metas.entry(account.pubkey.to_bytes()).or_default();
            if entry.is_invoked && (account.is_signer || account.is_writable) {
                return Err(invalid_input("program id cannot be writable or a signer"));
            }
            entry.is_signer |= account.is_signer;
            entry.is_writable |= account.is_writable;
        }
    }

    let payer_bytes = fee_payer.to_bytes();
    let payer_entry = metas.entry(payer_bytes).or_default();
    if payer_entry.is_invoked {
        return Err(invalid_input("fee payer cannot be a program"));
    }
    payer_entry.is_signer = true;
    payer_entry.is_writable = true;

    if metas.len() > 256 {
        return Err(invalid_input("Solana message has too many account keys"));
    }
    let mut writable_signers: Vec<[u8; 32]> = Vec::new();
    let mut readonly_signers: Vec<[u8; 32]> = Vec::new();
    let mut writable_non_signers: Vec<[u8; 32]> = Vec::new();
    let mut readonly_non_signers: Vec<[u8; 32]> = Vec::new();
    for (key, meta) in &metas {
        if *key == payer_bytes {
            continue;
        }
        match (meta.is_signer, meta.is_writable) {
            (true, true) => writable_signers.push(*key),
            (true, false) => readonly_signers.push(*key),
            (false, true) => writable_non_signers.push(*key),
            (false, false) => readonly_non_signers.push(*key),
        }
    }
    let mut account_keys = Vec::with_capacity(metas.len());
    account_keys.push(payer_bytes);
    account_keys.extend(writable_signers.iter().copied());
    account_keys.extend(readonly_signers.iter().copied());
    account_keys.extend(writable_non_signers.iter().copied());
    account_keys.extend(readonly_non_signers.iter().copied());

    let num_required_signatures = 1 + writable_signers.len() + readonly_signers.len();
    if num_required_signatures > 255 {
        return Err(invalid_input("too many required Solana signers"));
    }
    let mut index_map: BTreeMap<[u8; 32], u8> = BTreeMap::new();
    for (index, key) in account_keys.iter().enumerate() {
        index_map.insert(*key, index as u8);
    }

    let mut out = Vec::new();
    out.push(num_required_signatures as u8);
    out.push(readonly_signers.len() as u8);
    out.push(readonly_non_signers.len() as u8);
    out.extend_from_slice(&encode_shortvec(account_keys.len())?);
    for key in &account_keys {
        out.extend_from_slice(key);
    }
    out.extend_from_slice(&recent_blockhash);
    out.extend_from_slice(&encode_shortvec(instructions.len())?);
    for instruction in instructions {
        let program_index = *index_map
            .get(&instruction.program_id.to_bytes())
            .ok_or_else(|| invalid_input("program id missing from account keys"))?;
        out.push(program_index);
        out.extend_from_slice(&encode_shortvec(instruction.accounts.len())?);
        for account in &instruction.accounts {
            let index = *index_map
                .get(&account.pubkey.to_bytes())
                .ok_or_else(|| invalid_input("account missing from account keys"))?;
            out.push(index);
        }
        out.extend_from_slice(&encode_shortvec(instruction.data.len())?);
        out.extend_from_slice(&instruction.data);
    }
    if out.len() > MAX_UNSIGNED_MESSAGE_BYTES {
        return Err(invalid_input(
            "Solana transaction exceeds the 1,232-byte limit",
        ));
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedInstruction {
    pub(crate) program_index: u8,
    pub(crate) account_indices: Vec<u8>,
    pub(crate) data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ParsedLegacyMessage {
    pub(crate) num_required_signatures: u8,
    pub(crate) num_readonly_signed_accounts: u8,
    pub(crate) num_readonly_unsigned_accounts: u8,
    pub(crate) account_keys: Vec<[u8; 32]>,
    pub(crate) recent_blockhash: [u8; 32],
    pub(crate) instruction_count: usize,
    pub(crate) instructions: Vec<ParsedInstruction>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.offset)
    }

    fn read_u8(&mut self) -> Result<u8, BridgeError> {
        let byte = *self
            .bytes
            .get(self.offset)
            .ok_or_else(|| invalid_input("truncated Solana message"))?;
        self.offset += 1;
        Ok(byte)
    }

    fn read_bytes(&mut self, len: usize) -> Result<&'a [u8], BridgeError> {
        if len > self.remaining() {
            return Err(invalid_input("truncated Solana message"));
        }
        let start = self.offset;
        self.offset += len;
        Ok(&self.bytes[start..self.offset])
    }

    fn read_array<const N: usize>(&mut self) -> Result<[u8; N], BridgeError> {
        let slice = self.read_bytes(N)?;
        let mut out = [0u8; N];
        out.copy_from_slice(slice);
        Ok(out)
    }

    fn read_shortvec(&mut self) -> Result<usize, BridgeError> {
        let mut value: u32 = 0;
        for index in 0..3 {
            let byte = self.read_u8()?;
            value |= u32::from(byte & 0x7f) << (7 * index);
            if byte & 0x80 == 0 {
                if index > 0 && byte == 0 {
                    return Err(invalid_input("non-canonical shortvec"));
                }
                if value > u32::from(u16::MAX) {
                    return Err(invalid_input("shortvec value out of range"));
                }
                return Ok(value as usize);
            }
        }
        Err(invalid_input("invalid shortvec"))
    }

    fn finish(self) -> Result<(), BridgeError> {
        if self.offset == self.bytes.len() {
            Ok(())
        } else {
            Err(invalid_input("trailing bytes in Solana message"))
        }
    }
}

pub(crate) fn parse_legacy_message(bytes: &[u8]) -> Result<ParsedLegacyMessage, BridgeError> {
    if bytes.is_empty() || bytes.len() > MAX_UNSIGNED_MESSAGE_BYTES {
        return Err(invalid_input("invalid Solana message length"));
    }
    if bytes[0] & 0x80 != 0 {
        return Err(bridge_error(
            BridgeErrorCode::ProtocolVersionUnsupported,
            BridgeStage::Sign,
            false,
            "only legacy Solana messages are supported",
        ));
    }
    let mut reader = Reader::new(bytes);
    let num_required_signatures = reader.read_u8()?;
    let num_readonly_signed_accounts = reader.read_u8()?;
    let num_readonly_unsigned_accounts = reader.read_u8()?;
    if num_required_signatures == 0 {
        return Err(invalid_input("Solana message requires at least one signer"));
    }
    let key_count = reader.read_shortvec()?;
    if key_count == 0 || key_count > 256 {
        return Err(invalid_input("Solana message account key count is invalid"));
    }
    if usize::from(num_required_signatures) > key_count {
        return Err(invalid_input("Solana signer count exceeds account keys"));
    }
    if usize::from(num_readonly_signed_accounts) > usize::from(num_required_signatures) {
        return Err(invalid_input("Solana read-only signer count is invalid"));
    }
    if usize::from(num_readonly_unsigned_accounts)
        > key_count - usize::from(num_required_signatures)
    {
        return Err(invalid_input("Solana read-only account count is invalid"));
    }
    let mut seen = BTreeSet::new();
    let mut account_keys = Vec::with_capacity(key_count);
    for _ in 0..key_count {
        let key = reader.read_array::<32>()?;
        if !seen.insert(key) {
            return Err(invalid_input("duplicate Solana account key"));
        }
        account_keys.push(key);
    }
    let recent_blockhash = reader.read_array::<32>()?;
    let instruction_count = reader.read_shortvec()?;
    if instruction_count == 0 || instruction_count > 256 {
        return Err(invalid_input("Solana instruction count is invalid"));
    }
    let mut instructions = Vec::with_capacity(instruction_count);
    for _ in 0..instruction_count {
        let program_index = reader.read_u8()?;
        let program_index_usize = usize::from(program_index);
        if program_index_usize >= key_count
            || program_index_usize < usize::from(num_required_signatures)
        {
            return Err(invalid_input("invalid program index"));
        }
        let accounts_len = reader.read_shortvec()?;
        if accounts_len > 256 {
            return Err(invalid_input("too many instruction accounts"));
        }
        let mut account_indices = Vec::with_capacity(accounts_len);
        for _ in 0..accounts_len {
            let index = reader.read_u8()?;
            if usize::from(index) >= key_count {
                return Err(invalid_input("invalid instruction account index"));
            }
            account_indices.push(index);
        }
        let data_len = reader.read_shortvec()?;
        let data = reader.read_bytes(data_len)?.to_vec();
        instructions.push(ParsedInstruction {
            program_index,
            account_indices,
            data,
        });
    }
    reader.finish()?;
    Ok(ParsedLegacyMessage {
        num_required_signatures,
        num_readonly_signed_accounts,
        num_readonly_unsigned_accounts,
        account_keys,
        recent_blockhash,
        instruction_count,
        instructions,
    })
}

pub(crate) fn validate_burn_message_layout(
    parsed: &ParsedLegacyMessage,
    owner: &Pubkey,
    event_account: &Pubkey,
    message_account: &Pubkey,
) -> Result<(), BridgeError> {
    if usize::from(parsed.num_required_signatures) != 2
        || parsed.instructions.len() != 1
        || parsed.instruction_count != 1
    {
        return Err(bridge_error(
            BridgeErrorCode::SignerIdentityMismatch,
            BridgeStage::Sign,
            false,
            "burn transaction must contain exactly two signers and one CCTP instruction",
        ));
    }
    let instruction = &parsed.instructions[0];
    let key_of = |index: u8| -> Result<[u8; 32], BridgeError> {
        parsed
            .account_keys
            .get(usize::from(index))
            .copied()
            .ok_or_else(|| {
                bridge_error(
                    BridgeErrorCode::InvalidInput,
                    BridgeStage::Sign,
                    false,
                    "burn instruction account index is out of range",
                )
            })
    };
    let program_key = parsed
        .account_keys
        .get(usize::from(instruction.program_index))
        .copied()
        .ok_or_else(|| {
            bridge_error(
                BridgeErrorCode::InvalidInput,
                BridgeStage::Sign,
                false,
                "burn instruction program index is out of range",
            )
        })?;
    if program_key != program::token_messenger_minter_v2_program().to_bytes() {
        return Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Sign,
            false,
            "burn transaction instruction is not TokenMessengerMinterV2",
        ));
    }
    if instruction.account_indices.len() != 18
        || instruction.data.len() < 8
        || instruction.data[..8] != DEPOSIT_FOR_BURN_DISCRIMINATOR
    {
        return Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Sign,
            false,
            "burn transaction instruction is not deposit_for_burn",
        ));
    }
    let owner_bytes = owner.to_bytes();
    let event_bytes = event_account.to_bytes();
    let message_bytes = message_account.to_bytes();
    if key_of(instruction.account_indices[0])? != owner_bytes
        || key_of(instruction.account_indices[1])? != owner_bytes
        || key_of(instruction.account_indices[11])? != event_bytes
        || key_of(instruction.account_indices[12])? != message_bytes
    {
        return Err(bridge_error(
            BridgeErrorCode::SignerIdentityMismatch,
            BridgeStage::Sign,
            false,
            "burn transaction owner, event account or message account does not match",
        ));
    }
    let event_index = instruction.account_indices[11];
    let readonly_signed_start =
        parsed.num_required_signatures - parsed.num_readonly_signed_accounts;
    if event_index == 0 || event_index >= readonly_signed_start || event_index < 1 {
        return Err(bridge_error(
            BridgeErrorCode::SignerIdentityMismatch,
            BridgeStage::Sign,
            false,
            "burn event account must be a writable signer",
        ));
    }
    if key_of(instruction.account_indices[13])?
        != program::token_messenger_minter_v2_program().to_bytes()
    {
        return Err(bridge_error(
            BridgeErrorCode::InvalidInput,
            BridgeStage::Sign,
            false,
            "burn transaction token messenger account does not match",
        ));
    }
    Ok(())
}

pub(crate) fn signed_transaction_size(message_bytes: usize, signatures: usize) -> usize {
    let prefix = if signatures < 128 {
        1
    } else if signatures < 16_384 {
        2
    } else {
        3
    };
    prefix + signatures.saturating_mul(64) + message_bytes
}

pub(crate) fn encode_signed_transaction(
    message_bytes: &[u8],
    signatures: &[[u8; 64]],
) -> Result<Vec<u8>, BridgeError> {
    if signatures.is_empty() {
        return Err(invalid_input("signed transaction requires signatures"));
    }
    if signed_transaction_size(message_bytes.len(), signatures.len()) > MAX_TRANSACTION_BYTES {
        return Err(invalid_input(
            "signed Solana transaction exceeds the 1,232-byte limit",
        ));
    }
    let mut out = Vec::with_capacity(signed_transaction_size(
        message_bytes.len(),
        signatures.len(),
    ));
    out.extend_from_slice(&encode_shortvec(signatures.len())?);
    for signature in signatures {
        out.extend_from_slice(signature);
    }
    out.extend_from_slice(message_bytes);
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DecodedSignedTransaction {
    pub(crate) message_bytes: Vec<u8>,
    pub(crate) message: ParsedLegacyMessage,
    pub(crate) signatures: Vec<[u8; 64]>,
}

pub(crate) fn decode_signed_transaction(
    bytes: &[u8],
) -> Result<DecodedSignedTransaction, BridgeError> {
    if bytes.len() <= 64 || bytes.len() > MAX_TRANSACTION_BYTES {
        return Err(invalid_input(
            "frozen Solana transaction size is out of range",
        ));
    }
    let mut reader = Reader::new(bytes);
    let signature_count = reader.read_shortvec()?;
    if signature_count == 0 || signature_count > 256 {
        return Err(invalid_input("frozen Solana signature count is invalid"));
    }
    let mut signatures = Vec::with_capacity(signature_count);
    for _ in 0..signature_count {
        signatures.push(reader.read_array::<64>()?);
    }
    let message_offset = reader.offset;
    let message_bytes = bytes[message_offset..].to_vec();
    let message = parse_legacy_message(&message_bytes)?;
    if usize::from(message.num_required_signatures) != signature_count {
        return Err(invalid_input(
            "frozen Solana signature count does not match the message header",
        ));
    }
    Ok(DecodedSignedTransaction {
        message_bytes,
        message,
        signatures,
    })
}
