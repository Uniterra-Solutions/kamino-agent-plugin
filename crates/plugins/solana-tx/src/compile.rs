//! Canonical transaction-plan validation and message compilation.
//!
//! Every instruction from the shared canonical `TransactionPlan` is checked
//! against the fixed P0 KLend/ComputeBudget/ATA program allowlist (bridge CCTP
//! programs are never allowed), duplicate account declarations with
//! conflicting signer roles are rejected, fee payer/signer ordering follows the
//! Solana canonical layout and address lookup tables come only from the plan's
//! bound lookup-table addresses.

use std::collections::{BTreeMap, BTreeSet};

use uniclaviger_data::position::PositionPlan;
use uniclaviger_data::shapes::AccountId;
use uniclaviger_data::write::{InstructionKind, InstructionPlan, MAX_TRANSACTION_BYTES};

use crate::codec::{
    ASSOCIATED_TOKEN_PROGRAM, COMPUTE_BUDGET_PROGRAM, Header, KLEND_PROGRAM, RawInstruction,
    RawLookup, RawMessage, parse_account_id, parse_blockhash, signed_transaction_size,
};
use crate::task::{CompileRequest, LookupTable, MessageVersion, TransactionError};

fn expected_program(kind: InstructionKind) -> &'static str {
    match kind {
        InstructionKind::ComputeBudget => COMPUTE_BUDGET_PROGRAM,
        InstructionKind::CreateAssociatedTokenAccount => ASSOCIATED_TOKEN_PROGRAM,
        InstructionKind::InitUserMetadata
        | InstructionKind::InitObligation
        | InstructionKind::RefreshReserve
        | InstructionKind::RefreshObligation
        | InstructionKind::DepositCollateralV2
        | InstructionKind::WithdrawCollateralV2
        | InstructionKind::RepayV2
        | InstructionKind::BorrowV2 => KLEND_PROGRAM,
    }
}

fn is_known_program(program: &str) -> bool {
    program == COMPUTE_BUDGET_PROGRAM
        || program == KLEND_PROGRAM
        || program == ASSOCIATED_TOKEN_PROGRAM
}

#[derive(Debug, Clone, Copy, Default)]
struct KeyMeta {
    is_signer: bool,
    is_writable: bool,
    is_invoked: bool,
    declared_signer: Option<bool>,
}

#[derive(Debug, Clone)]
pub(crate) struct ValidatedInstruction {
    program: [u8; 32],
    accounts: Vec<([u8; 32], bool, bool)>,
    data: Vec<u8>,
}

#[derive(Debug, Clone)]
pub(crate) struct Prepared {
    fee_payer: [u8; 32],
    recent_blockhash: [u8; 32],
    instructions: Vec<ValidatedInstruction>,
    lookup_tables: Vec<([u8; 32], Vec<[u8; 32]>)>,
    plan_lookup_order: Vec<[u8; 32]>,
    key_meta: BTreeMap<[u8; 32], KeyMeta>,
    num_signers: usize,
}

impl Prepared {
    pub(crate) fn num_signers(&self) -> usize {
        self.num_signers
    }
}

fn parse_lookup_table(table: &LookupTable) -> Result<([u8; 32], Vec<[u8; 32]>), TransactionError> {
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
    Ok((key, addresses))
}

/// Crate-private shared compile input projected from either the legacy v1
/// `TransactionPlan` or the v2 `PositionPlan`.
pub(crate) struct CompileInput<'a> {
    fee_payer: AccountId,
    recent_blockhash: String,
    compute_unit_limit: u32,
    instructions: &'a [InstructionPlan],
    lookup_table_addresses: &'a [AccountId],
    lookup_tables: &'a [LookupTable],
}

impl<'a> CompileInput<'a> {
    pub(crate) fn from_request(request: &'a CompileRequest) -> Self {
        Self {
            fee_payer: request.fee_payer.clone(),
            recent_blockhash: request.recent_blockhash.clone(),
            compute_unit_limit: request.plan.compute_unit_limit(),
            instructions: request.plan.instructions(),
            lookup_table_addresses: request.plan.lookup_table_addresses(),
            lookup_tables: &request.lookup_tables,
        }
    }

    #[allow(dead_code)]
    pub(crate) fn from_position_plan(plan: &'a PositionPlan, recent_blockhash: &str) -> Self {
        Self {
            fee_payer: AccountId::new(plan.payer().as_str()),
            recent_blockhash: recent_blockhash.to_string(),
            compute_unit_limit: plan.compute_unit_limit(),
            instructions: plan.instructions(),
            lookup_table_addresses: &[],
            lookup_tables: &[],
        }
    }
}

/// Validate a shared compile input and collect canonical key metadata.
pub(crate) fn validate_input(input: &CompileInput) -> Result<Prepared, TransactionError> {
    let instructions = input.instructions;
    if instructions.is_empty() || input.compute_unit_limit == 0 {
        return Err(TransactionError::MalformedMessage);
    }

    let fee_payer = parse_account_id(&input.fee_payer)?;
    let recent_blockhash = parse_blockhash(&input.recent_blockhash)?;

    let mut plan_lookup_order = Vec::new();
    let mut plan_lookup_set = BTreeSet::new();
    for address in input.lookup_table_addresses {
        let bytes = parse_account_id(address)?;
        if !plan_lookup_set.insert(bytes) {
            return Err(TransactionError::LookupTableInvalid);
        }
        plan_lookup_order.push(bytes);
    }

    let mut lookup_tables = Vec::with_capacity(input.lookup_tables.len());
    let mut provided_keys = BTreeSet::new();
    for table in input.lookup_tables {
        let parsed = parse_lookup_table(table)?;
        if !provided_keys.insert(parsed.0) {
            return Err(TransactionError::LookupTableInvalid);
        }
        if !plan_lookup_set.contains(&parsed.0) {
            return Err(TransactionError::LookupTableNotInPlan);
        }
        lookup_tables.push(parsed);
    }
    if !provided_keys.is_superset(&plan_lookup_set) || provided_keys.len() != plan_lookup_set.len()
    {
        if plan_lookup_set
            .iter()
            .any(|key| !provided_keys.contains(key))
        {
            return Err(TransactionError::LookupTableMissing);
        }
        return Err(TransactionError::LookupTableNotInPlan);
    }

    let mut key_meta: BTreeMap<[u8; 32], KeyMeta> = BTreeMap::new();
    let mut validated_instructions = Vec::with_capacity(instructions.len());

    for instruction in instructions {
        let program_text = instruction.program_id().as_str();
        let program = parse_account_id(instruction.program_id())?;
        if !is_known_program(program_text) {
            return Err(TransactionError::UnknownProgram);
        }
        if program_text != expected_program(instruction.kind()) {
            return Err(TransactionError::ProgramIdMismatch);
        }
        if program == fee_payer {
            return Err(TransactionError::FeePayerIsProgram);
        }
        if instruction.data().len() > MAX_TRANSACTION_BYTES {
            return Err(TransactionError::InstructionDataTooLarge);
        }

        let program_meta = key_meta.entry(program).or_default();
        if program_meta.declared_signer == Some(true) || program_meta.is_writable {
            return Err(TransactionError::DuplicateAccountConflict);
        }
        program_meta.is_invoked = true;

        let mut accounts = Vec::with_capacity(instruction.accounts().len());
        for account in instruction.accounts() {
            let address = parse_account_id(account.address())?;
            let meta = key_meta.entry(address).or_default();
            if meta.is_invoked && (account.is_signer() || account.is_writable()) {
                return Err(TransactionError::DuplicateAccountConflict);
            }
            match meta.declared_signer {
                Some(declared) if declared != account.is_signer() => {
                    return Err(TransactionError::DuplicateAccountConflict);
                }
                _ => meta.declared_signer = Some(account.is_signer()),
            }
            meta.is_signer |= account.is_signer();
            meta.is_writable |= account.is_writable();
            accounts.push((address, account.is_signer(), account.is_writable()));
        }
        validated_instructions.push(ValidatedInstruction {
            program,
            accounts,
            data: instruction.data().to_vec(),
        });
    }

    let payer_meta = key_meta.get(&fee_payer).copied().unwrap_or_default();
    if payer_meta.is_invoked {
        return Err(TransactionError::FeePayerIsProgram);
    }
    if payer_meta.declared_signer != Some(true) {
        if payer_meta.declared_signer == Some(false) {
            return Err(TransactionError::FeePayerNotSigner);
        }
        return Err(TransactionError::MissingSigner);
    }
    let payer_entry = key_meta.entry(fee_payer).or_default();
    payer_entry.is_signer = true;
    payer_entry.is_writable = true;

    let num_signers = key_meta.values().filter(|meta| meta.is_signer).count();
    if num_signers == 0 {
        return Err(TransactionError::MissingSigner);
    }
    if num_signers > 255 {
        return Err(TransactionError::TooManyAccounts);
    }
    if key_meta.len() > 256 {
        return Err(TransactionError::TooManyAccounts);
    }
    // A program id may also be passed as a readonly non-signer account (e.g.
    // optional placeholders), but never as a signer/writable account.
    for (address, meta) in &key_meta {
        if meta.is_invoked && (meta.is_signer || meta.is_writable) {
            if *address == fee_payer {
                return Err(TransactionError::FeePayerIsProgram);
            }
            return Err(TransactionError::DuplicateAccountConflict);
        }
    }

    Ok(Prepared {
        fee_payer,
        recent_blockhash,
        instructions: validated_instructions,
        lookup_tables,
        plan_lookup_order,
        key_meta,
        num_signers,
    })
}

/// Validate the legacy v1 compile request through the shared core.
pub(crate) fn validate_request(request: &CompileRequest) -> Result<Prepared, TransactionError> {
    validate_input(&CompileInput::from_request(request))
}

/// Validate a v2 position plan through the same private compile core. V2
/// position plans never carry address lookup tables.
#[allow(dead_code)]
pub(crate) fn validate_position_plan(
    plan: &PositionPlan,
    recent_blockhash: &str,
) -> Result<Prepared, TransactionError> {
    validate_input(&CompileInput::from_position_plan(plan, recent_blockhash))
}

/// Compile a validated request into a canonical message.
pub(crate) fn compile_prepared(prepared: &Prepared) -> Result<RawMessage, TransactionError> {
    let mut key_meta = prepared.key_meta.clone();
    key_meta.remove(&prepared.fee_payer);

    let table_map: BTreeMap<[u8; 32], Vec<[u8; 32]>> =
        prepared.lookup_tables.iter().cloned().collect();

    let mut lookups = Vec::new();
    let mut loaded_writable: Vec<[u8; 32]> = Vec::new();
    let mut loaded_readonly: Vec<[u8; 32]> = Vec::new();

    if !prepared.plan_lookup_order.is_empty() {
        for table_key in &prepared.plan_lookup_order {
            let addresses = table_map
                .get(table_key)
                .ok_or(TransactionError::LookupTableMissing)?;
            let (writable_indexes, writable_keys) =
                drain_lookup_keys(&mut key_meta, addresses, |meta| {
                    !meta.is_signer && !meta.is_invoked && meta.is_writable
                })?;
            let (readonly_indexes, readonly_keys) =
                drain_lookup_keys(&mut key_meta, addresses, |meta| {
                    !meta.is_signer && !meta.is_invoked && !meta.is_writable
                })?;
            if !writable_indexes.is_empty() || !readonly_indexes.is_empty() {
                lookups.push(RawLookup {
                    account_key: *table_key,
                    writable_indexes,
                    readonly_indexes,
                });
                loaded_writable.extend(writable_keys);
                loaded_readonly.extend(readonly_keys);
            }
        }
    }

    let mut writable_signers = Vec::new();
    let mut readonly_signers = Vec::new();
    let mut writable_non_signers = Vec::new();
    let mut readonly_non_signers = Vec::new();
    for (key, meta) in &key_meta {
        match (meta.is_signer, meta.is_writable) {
            (true, true) => writable_signers.push(*key),
            (true, false) => readonly_signers.push(*key),
            (false, true) => writable_non_signers.push(*key),
            (false, false) => readonly_non_signers.push(*key),
        }
    }

    let num_readonly_signed = readonly_signers.len();
    let num_readonly_unsigned = readonly_non_signers.len();
    let mut static_keys = Vec::with_capacity(key_meta.len() + 1);
    static_keys.push(prepared.fee_payer);
    static_keys.extend(writable_signers);
    static_keys.extend(readonly_signers);
    static_keys.extend(writable_non_signers);
    static_keys.extend(readonly_non_signers);

    let total_accounts = static_keys.len() + loaded_writable.len() + loaded_readonly.len();
    if static_keys.len() > 256 || total_accounts > 256 {
        return Err(TransactionError::TooManyAccounts);
    }

    let mut static_index = BTreeMap::new();
    let mut all_index = BTreeMap::new();
    for (index, key) in static_keys.iter().enumerate() {
        let index = u8::try_from(index).map_err(|_| TransactionError::TooManyAccounts)?;
        static_index.insert(*key, index);
        all_index.insert(*key, index);
    }
    for (offset, key) in loaded_writable
        .iter()
        .chain(loaded_readonly.iter())
        .enumerate()
    {
        let index = static_keys
            .len()
            .checked_add(offset)
            .and_then(|value| u8::try_from(value).ok())
            .ok_or(TransactionError::TooManyAccounts)?;
        all_index.insert(*key, index);
    }

    let mut instructions = Vec::with_capacity(prepared.instructions.len());
    for instruction in &prepared.instructions {
        let program_id_index = *static_index
            .get(&instruction.program)
            .ok_or(TransactionError::UnknownProgram)?;
        if program_id_index == 0 {
            return Err(TransactionError::FeePayerIsProgram);
        }
        let mut accounts = Vec::with_capacity(instruction.accounts.len());
        for (address, _, _) in &instruction.accounts {
            let index = *all_index
                .get(address)
                .ok_or(TransactionError::MalformedMessage)?;
            accounts.push(index);
        }
        instructions.push(RawInstruction {
            program_id_index,
            accounts,
            data: instruction.data.clone(),
        });
    }

    let header = Header {
        num_required_signatures: u8::try_from(prepared.num_signers)
            .map_err(|_| TransactionError::TooManyAccounts)?,
        num_readonly_signed_accounts: u8::try_from(num_readonly_signed)
            .map_err(|_| TransactionError::TooManyAccounts)?,
        num_readonly_unsigned_accounts: u8::try_from(num_readonly_unsigned)
            .map_err(|_| TransactionError::TooManyAccounts)?,
    };

    let version = if prepared.plan_lookup_order.is_empty() {
        MessageVersion::Legacy
    } else {
        MessageVersion::V0
    };

    Ok(RawMessage {
        version,
        header,
        account_keys: static_keys,
        recent_blockhash: prepared.recent_blockhash,
        instructions,
        lookups,
    })
}

fn drain_lookup_keys(
    key_meta: &mut BTreeMap<[u8; 32], KeyMeta>,
    table_addresses: &[[u8; 32]],
    include: impl Fn(&KeyMeta) -> bool,
) -> Result<(Vec<u8>, Vec<[u8; 32]>), TransactionError> {
    let mut drained = Vec::new();
    let mut indexes = Vec::new();
    for (key, meta) in key_meta.iter() {
        if !include(meta) {
            continue;
        }
        if let Some(position) = table_addresses.iter().position(|address| address == key) {
            let index = u8::try_from(position).map_err(|_| TransactionError::LookupTableInvalid)?;
            indexes.push(index);
            drained.push(*key);
        }
    }
    for key in &drained {
        key_meta.remove(key);
    }
    Ok((indexes, drained))
}

/// Check the final message size against the Solana 1,232-byte signed
/// transaction packet limit.
pub(crate) fn check_signed_size(
    message_len: usize,
    signers: usize,
) -> Result<(), TransactionError> {
    if signed_transaction_size(message_len, signers) > MAX_TRANSACTION_BYTES {
        return Err(TransactionError::TransactionTooLarge);
    }
    Ok(())
}

#[cfg(test)]
mod position_compile_tests {
    use super::*;
    use uniclaviger_data::write::AccountMetaPlan;

    const PAYER: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
    const BLOCKHASH: &str = "11111111111111111111111111111111";

    fn input<'a>(
        instruction: &'a InstructionPlan,
        lookups: &'a [AccountId],
        tables: &'a [LookupTable],
    ) -> CompileInput<'a> {
        CompileInput {
            fee_payer: AccountId::new(PAYER),
            recent_blockhash: BLOCKHASH.to_string(),
            compute_unit_limit: 200_000,
            instructions: std::slice::from_ref(instruction),
            lookup_table_addresses: lookups,
            lookup_tables: tables,
        }
    }

    fn main_instruction(kind: InstructionKind, program: &str) -> InstructionPlan {
        let meta = AccountMetaPlan::new(AccountId::new(PAYER), true, true).unwrap();
        InstructionPlan::new(kind, AccountId::new(program), vec![meta], vec![1, 2, 3, 4]).unwrap()
    }

    #[test]
    fn repay_and_borrow_kinds_require_the_fixed_klend_program() {
        for kind in [
            InstructionKind::InitUserMetadata,
            InstructionKind::InitObligation,
            InstructionKind::RefreshReserve,
            InstructionKind::RefreshObligation,
            InstructionKind::DepositCollateralV2,
            InstructionKind::WithdrawCollateralV2,
            InstructionKind::RepayV2,
            InstructionKind::BorrowV2,
        ] {
            assert_eq!(expected_program(kind), KLEND_PROGRAM);
            let instruction = main_instruction(kind, KLEND_PROGRAM);
            let tables = [];
            let lookups = [];
            assert!(validate_input(&input(&instruction, &lookups, &tables)).is_ok());
        }
        assert_eq!(
            expected_program(InstructionKind::ComputeBudget),
            COMPUTE_BUDGET_PROGRAM
        );
        assert_eq!(
            expected_program(InstructionKind::CreateAssociatedTokenAccount),
            ASSOCIATED_TOKEN_PROGRAM
        );
    }

    #[test]
    fn position_plan_compile_rejects_other_or_substituted_programs() {
        let tables = [];
        let lookups = [];
        for kind in [InstructionKind::RepayV2, InstructionKind::BorrowV2] {
            let wrong_klend = main_instruction(kind, "4vJM1pRTVmvyFSTNeJ7YXHnxYzPEajgaYJ8XaETUC2a");
            assert_eq!(
                validate_input(&input(&wrong_klend, &lookups, &tables)).err(),
                Some(TransactionError::UnknownProgram)
            );
            let other_known = main_instruction(kind, COMPUTE_BUDGET_PROGRAM);
            assert_eq!(
                validate_input(&input(&other_known, &lookups, &tables)).err(),
                Some(TransactionError::ProgramIdMismatch)
            );
            let unknown = main_instruction(kind, "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
            assert_eq!(
                validate_input(&input(&unknown, &lookups, &tables)).err(),
                Some(TransactionError::ProgramIdMismatch)
            );
        }
    }
}
