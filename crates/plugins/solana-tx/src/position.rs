//! Crate-private v2 position compile checks on top of the shared T02 compile
//! core, plus decode-identity verification against the source `PositionPlan`.
//!
//! The shared core performs program/kind allowlisting, account key
//! canonicalization, ordering and size-independent validation. This module adds
//! the v2-only contract: one v0 message without lookup tables, exactly one
//! required signer matching the plan payer/signer, exactly one action main
//! instruction, the 1,232-byte signed transaction bound and a full round trip
//! through the local decoder back to the original plan instructions.

use std::collections::BTreeMap;

use kamino_agent_data::position::{PositionAction, PositionPlan};
use kamino_agent_data::shapes::AccountId;
use kamino_agent_data::write::{InstructionKind, MessageDigest, UnsignedMessage};
use sha2::{Digest, Sha256};

use crate::codec::{encode_message, parse_account_id};
use crate::compile::{check_signed_size, compile_prepared, validate_position_plan};
use crate::decode::decode_message_bytes;
use crate::task::{MessageVersion, TransactionError};

fn is_main_kind(kind: InstructionKind) -> bool {
    matches!(
        kind,
        InstructionKind::DepositCollateralV2
            | InstructionKind::WithdrawCollateralV2
            | InstructionKind::RepayV2
            | InstructionKind::BorrowV2
    )
}

fn main_kind_matches_action(kind: InstructionKind, action: PositionAction) -> bool {
    matches!(
        (action, kind),
        (
            PositionAction::Deposit(_),
            InstructionKind::DepositCollateralV2
        ) | (
            PositionAction::Withdraw(_),
            InstructionKind::WithdrawCollateralV2
        ) | (PositionAction::Repay(_), InstructionKind::RepayV2)
            | (PositionAction::Borrow(_), InstructionKind::BorrowV2)
    )
}

fn validate_position_rules(plan: &PositionPlan) -> Result<(), TransactionError> {
    let wallet = plan.wallet().as_str();
    let payer = plan.payer().as_str();
    let signer = plan.signer().as_str();
    if payer != wallet {
        return Err(TransactionError::FeePayerMismatch);
    }
    if signer != wallet {
        return Err(TransactionError::SignerMismatch);
    }
    if plan.instructions().is_empty() || plan.compute_unit_limit() == 0 {
        return Err(TransactionError::MalformedMessage);
    }
    let mut main_count = 0usize;
    let mut compute_budget_count = 0usize;
    for instruction in plan.instructions() {
        match instruction.kind() {
            InstructionKind::ComputeBudget => compute_budget_count += 1,
            kind if is_main_kind(kind) => {
                if !main_kind_matches_action(kind, plan.action()) {
                    return Err(TransactionError::MalformedMessage);
                }
                main_count += 1;
            }
            _ => {}
        }
    }
    if main_count != 1 || compute_budget_count > 1 {
        return Err(TransactionError::MalformedMessage);
    }
    Ok(())
}

fn expected_key_meta(
    plan: &PositionPlan,
) -> Result<BTreeMap<[u8; 32], (bool, bool)>, TransactionError> {
    let mut meta: BTreeMap<[u8; 32], (bool, bool)> = BTreeMap::new();
    let payer = parse_account_id(&AccountId::new(plan.payer().as_str()))?;
    meta.insert(payer, (true, true));
    for instruction in plan.instructions() {
        let program = parse_account_id(instruction.program_id())?;
        let program_meta = meta.entry(program).or_insert((false, false));
        if *program_meta != (false, false) {
            return Err(TransactionError::DuplicateAccountConflict);
        }
        for account in instruction.accounts() {
            let address = parse_account_id(account.address())?;
            let entry = meta.entry(address).or_insert((false, false));
            entry.0 |= account.is_signer();
            entry.1 |= account.is_writable();
        }
    }
    Ok(meta)
}

fn decoded_key_meta(
    decoded: &crate::task::DecodedMessage,
) -> Result<BTreeMap<[u8; 32], (bool, bool)>, TransactionError> {
    if !decoded.loaded_writable.is_empty() || !decoded.loaded_readonly.is_empty() {
        return Err(TransactionError::MalformedMessage);
    }
    let key_count = decoded.account_keys.len();
    let required = usize::from(decoded.num_required_signatures);
    let readonly_signed = usize::from(decoded.num_readonly_signed_accounts);
    let readonly_unsigned = usize::from(decoded.num_readonly_unsigned_accounts);
    if required > key_count
        || readonly_signed >= required
        || readonly_unsigned > key_count - required
    {
        return Err(TransactionError::MalformedMessage);
    }
    let writable_signed = required - readonly_signed;
    let writable_unsigned = key_count - required - readonly_unsigned;
    let mut meta = BTreeMap::new();
    for (index, key) in decoded.account_keys.iter().enumerate() {
        let bytes = parse_account_id(key)?;
        let is_signer = index < required;
        let is_writable = if is_signer {
            index < writable_signed
        } else {
            index - required < writable_unsigned
        };
        if meta.insert(bytes, (is_signer, is_writable)).is_some() {
            return Err(TransactionError::DuplicateAccountConflict);
        }
    }
    Ok(meta)
}

fn message_digest(bytes: &[u8]) -> MessageDigest {
    let hash = Sha256::digest(bytes);
    let mut array = [0u8; 32];
    array.copy_from_slice(&hash);
    MessageDigest::from_bytes(array)
}

/// Validate and compile a v2 position plan into one canonical v0 message and
/// its SHA-256 digest, proving the decode round trip matches the plan.
pub(crate) fn compile_position_plan(
    plan: &PositionPlan,
    recent_blockhash: &str,
) -> Result<(UnsignedMessage, MessageDigest), TransactionError> {
    validate_position_rules(plan)?;

    // Shared T02 compile core: program/kind allowlist, canonical keys,
    // signer/writable aggregation and fee-payer checks.
    let prepared = validate_position_plan(plan, recent_blockhash)?;
    if prepared.num_signers() != 1 {
        return Err(TransactionError::UnsupportedMultiSigner);
    }

    let mut raw = compile_prepared(&prepared)?;
    // V2 position plans never carry address lookup tables and always compile
    // to the versioned v0 message format (0x80 prefix, zero lookups).
    raw.version = MessageVersion::V0;
    let bytes = encode_message(&raw)?;
    check_signed_size(bytes.len(), 1)?;

    let digest = message_digest(&bytes);
    let decoded = decode_message_bytes(&bytes, &[])?;
    if decoded.version != MessageVersion::V0
        || !decoded.lookup_tables.is_empty()
        || !decoded.loaded_writable.is_empty()
        || !decoded.loaded_readonly.is_empty()
    {
        return Err(TransactionError::MalformedMessage);
    }
    if decoded.num_required_signatures == 0 {
        return Err(TransactionError::MissingSigner);
    }
    if decoded.num_required_signatures != 1 || decoded.required_signers.len() != 1 {
        return Err(TransactionError::UnsupportedMultiSigner);
    }
    if decoded.num_readonly_signed_accounts != 0 {
        return Err(TransactionError::MalformedMessage);
    }
    let payer = AccountId::new(plan.payer().as_str());
    let signer = AccountId::new(plan.signer().as_str());
    if decoded.fee_payer != payer {
        return Err(TransactionError::FeePayerMismatch);
    }
    if decoded.required_signers.first() != Some(&signer) || signer != payer {
        return Err(TransactionError::SignerMismatch);
    }
    if decoded.recent_blockhash != recent_blockhash {
        return Err(TransactionError::InvalidBlockhash);
    }
    if decoded.message_digest != digest {
        return Err(TransactionError::MessageDigestMismatch);
    }

    if decoded.instructions.len() != plan.instructions().len() {
        return Err(TransactionError::MalformedMessage);
    }
    for (decoded_instruction, planned) in decoded.instructions.iter().zip(plan.instructions()) {
        if decoded_instruction.program_id != *planned.program_id() {
            return Err(TransactionError::ProgramIdMismatch);
        }
        if decoded_instruction.data != planned.data() {
            return Err(TransactionError::MalformedMessage);
        }
        if decoded_instruction.accounts.len() != planned.accounts().len() {
            return Err(TransactionError::MalformedMessage);
        }
        for (decoded_account, planned_account) in
            decoded_instruction.accounts.iter().zip(planned.accounts())
        {
            if decoded_account != planned_account.address() {
                return Err(TransactionError::MalformedMessage);
            }
        }
    }

    if expected_key_meta(plan)? != decoded_key_meta(&decoded)? {
        return Err(TransactionError::MalformedMessage);
    }

    let message = UnsignedMessage::new(bytes).map_err(|_| TransactionError::TransactionTooLarge)?;
    Ok((message, digest))
}
