use std::fs::File;
use std::io::Read;
use std::str::FromStr;

use base64::Engine as _;
use ed25519_dalek::{Signer, SigningKey};
use solana_pubkey::Pubkey;
use uniclaviger_data::shapes::AccountId;
use uniclaviger_data::write::*;
use uniclaviger_kernel::validate_machine;

use crate::task::*;

const WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const BLOCKHASH: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const COMPUTE_BUDGET_PROGRAM: &str = "ComputeBudget111111111111111111111111111111";
const KLEND_PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";

fn account(bytes: [u8; 32]) -> AccountId {
    AccountId::new(Pubkey::new_from_array(bytes).to_string())
}

fn generated_account(seed: u32) -> AccountId {
    let mut bytes = [0u8; 32];
    bytes[..4].copy_from_slice(&seed.to_le_bytes());
    bytes[31] = 0x7f;
    account(bytes)
}

fn wallet() -> AccountId {
    AccountId::new(WALLET)
}

fn blockhash() -> String {
    BLOCKHASH.to_string()
}

fn meta(address: &AccountId, signer: bool, writable: bool) -> AccountMetaPlan {
    AccountMetaPlan::new(address.clone(), signer, writable).unwrap()
}

fn instruction(
    kind: InstructionKind,
    program: &str,
    accounts: Vec<AccountMetaPlan>,
    data: Vec<u8>,
) -> InstructionPlan {
    InstructionPlan::new(kind, AccountId::new(program), accounts, data).unwrap()
}

fn plan(instructions: Vec<InstructionPlan>, lookup_tables: Vec<AccountId>) -> TransactionPlan {
    let quote = CollateralQuote::deposit(100, 100, 100, 6, 6, 100, 100).unwrap();
    TransactionPlan::new(
        instructions,
        1_000_000,
        lookup_tables,
        quote,
        ObligationResolution::use_existing(wallet()).unwrap(),
        FeeBound::new(5_000).unwrap(),
        Vec::new(),
        false,
    )
    .unwrap()
}

fn simple_plan() -> TransactionPlan {
    let payer = wallet();
    let reserve = generated_account(1);
    plan(
        vec![
            instruction(
                InstructionKind::ComputeBudget,
                COMPUTE_BUDGET_PROGRAM,
                vec![],
                vec![2, 0x00, 0x00, 0x00],
            ),
            instruction(
                InstructionKind::DepositCollateralV2,
                KLEND_PROGRAM,
                vec![meta(&payer, true, true), meta(&reserve, false, true)],
                vec![1, 2, 3],
            ),
        ],
        Vec::new(),
    )
}

fn compile(request: &CompileRequest) -> CompilePositionOutcome {
    CompilePositionTask::new().compile(&CompilePositionInput::Transaction(request.clone()))
}

fn compile_ok(
    plan: TransactionPlan,
    fee_payer: AccountId,
    lookup_tables: Vec<LookupTable>,
) -> (UnsignedMessage, MessageDigest, DecodedMessage) {
    let outcome = compile(&CompileRequest {
        plan,
        fee_payer,
        recent_blockhash: blockhash(),
        lookup_tables: lookup_tables.clone(),
    });
    assert_eq!(
        outcome.result_class,
        CompileResultClass::Compiled,
        "{:?}",
        outcome.error
    );
    let message = outcome.message.clone().unwrap();
    let digest = outcome.message_digest.unwrap();
    let decoded = DecodeMessageTask::new()
        .decode_message(&DecodeRequest {
            bytes: message.bytes().to_vec(),
            lookup_tables,
        })
        .into_result()
        .unwrap();
    (message, digest, decoded)
}

#[test]
fn canonical_legacy_message_ordering_and_digest() {
    let payer = wallet();
    let reserve = generated_account(11);
    let writable_account = generated_account(12);
    let readonly_account = generated_account(13);
    let second_signer = generated_account(14);
    let readonly_signer = generated_account(15);

    let tx_plan = plan(
        vec![
            instruction(
                InstructionKind::ComputeBudget,
                COMPUTE_BUDGET_PROGRAM,
                vec![],
                vec![2, 0x40, 0x42, 0x0f, 0x00],
            ),
            instruction(
                InstructionKind::DepositCollateralV2,
                KLEND_PROGRAM,
                vec![
                    meta(&payer, true, true),
                    meta(&payer, true, false), // duplicate same signer, weaker writable
                    meta(&second_signer, true, true),
                    meta(&readonly_signer, true, false),
                    meta(&reserve, false, true),
                    meta(&writable_account, false, true),
                    meta(&readonly_account, false, false),
                    meta(&AccountId::new(KLEND_PROGRAM), false, false),
                ],
                vec![0xaa, 0xbb, 0xcc],
            ),
            instruction(
                InstructionKind::CreateAssociatedTokenAccount,
                ATA_PROGRAM,
                vec![meta(&payer, true, true)],
                vec![7, 8],
            ),
        ],
        Vec::new(),
    );

    let request = CompileRequest {
        plan: tx_plan,
        fee_payer: payer.clone(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    };
    let outcome = compile(&request);
    assert_eq!(outcome.terminal, compile_position_flow::State::Compiled);
    assert_eq!(outcome.result_class, CompileResultClass::Compiled);
    assert!(outcome.error.is_none());
    let message = outcome.message.unwrap();
    let digest = outcome.message_digest.unwrap();
    assert_eq!(digest.bytes(), {
        use sha2::{Digest, Sha256};
        let hash = Sha256::digest(message.bytes());
        let mut bytes = [0u8; 32];
        bytes.copy_from_slice(&hash);
        bytes
    });

    let decoded = DecodeMessageTask::new()
        .decode_message(&DecodeRequest {
            bytes: message.bytes().to_vec(),
            lookup_tables: Vec::new(),
        })
        .into_result()
        .unwrap();
    assert_eq!(decoded.version, MessageVersion::Legacy);
    assert_eq!(decoded.fee_payer, payer);
    assert_eq!(decoded.num_required_signatures, 3);
    // second_signer and payer are writable signers; readonly_signer is readonly signer.
    assert_eq!(decoded.num_readonly_signed_accounts, 1);
    // three program ids + readonly account are readonly unsigned.
    assert_eq!(decoded.num_readonly_unsigned_accounts, 4);
    assert_eq!(decoded.required_signers.len(), 3);
    assert_eq!(decoded.account_keys[0], payer);
    // Fee payer is always index 0; the remaining writable signers are sorted.
    assert_eq!(
        &decoded.account_keys[..2],
        &[payer.clone(), second_signer.clone()]
    );
    assert_eq!(decoded.account_keys[2], readonly_signer);
    assert_eq!(decoded.account_keys.len(), 9);
    for program in [COMPUTE_BUDGET_PROGRAM, KLEND_PROGRAM, ATA_PROGRAM] {
        assert!(decoded.account_keys.contains(&AccountId::new(program)));
    }

    assert_eq!(decoded.instructions.len(), 3);
    assert_eq!(
        decoded.instructions[0].program_id,
        AccountId::new(COMPUTE_BUDGET_PROGRAM)
    );
    assert_eq!(
        decoded.instructions[0].data,
        vec![2, 0x40, 0x42, 0x0f, 0x00]
    );
    assert_eq!(
        decoded.instructions[1].program_id,
        AccountId::new(KLEND_PROGRAM)
    );
    assert_eq!(
        decoded.instructions[1].accounts,
        vec![
            payer.clone(),
            payer.clone(),
            second_signer,
            readonly_signer,
            reserve,
            writable_account,
            readonly_account,
            AccountId::new(KLEND_PROGRAM),
        ]
    );
    assert_eq!(
        decoded.instructions[2].program_id,
        AccountId::new(ATA_PROGRAM)
    );
    assert_eq!(decoded.recent_blockhash, blockhash());
    assert_eq!(decoded.message_digest, digest);
}

#[test]
fn duplicate_account_with_consistent_signer_and_different_writable_is_merged() {
    let payer = wallet();
    let tx_plan = plan(
        vec![instruction(
            InstructionKind::RefreshReserve,
            KLEND_PROGRAM,
            vec![meta(&payer, true, false), meta(&payer, true, true)],
            vec![1],
        )],
        Vec::new(),
    );
    let outcome = compile(&CompileRequest {
        plan: tx_plan,
        fee_payer: payer,
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    assert!(outcome.error.is_none());
    let decoded = DecodeMessageTask::new()
        .decode_message(&DecodeRequest {
            bytes: outcome.message.unwrap().bytes().to_vec(),
            lookup_tables: Vec::new(),
        })
        .into_result()
        .unwrap();
    // Fee payer is writable signer (header counts: 1 required, 0 readonly signed).
    assert_eq!(decoded.num_required_signatures, 1);
    assert_eq!(decoded.num_readonly_signed_accounts, 0);
}

#[test]
fn v0_message_with_address_lookup_tables_roundtrips_and_decompresses() {
    let payer = wallet();
    let reserve = generated_account(21);
    let writable_loaded = generated_account(22);
    let readonly_loaded = generated_account(23);
    let table_one = generated_account(31);
    let table_two = generated_account(32);

    let tx_plan = plan(
        vec![instruction(
            InstructionKind::RefreshObligation,
            KLEND_PROGRAM,
            vec![
                meta(&payer, true, true),
                meta(&reserve, false, true),
                meta(&writable_loaded, false, true),
                meta(&readonly_loaded, false, false),
            ],
            vec![9, 9, 9],
        )],
        vec![table_one.clone(), table_two.clone()],
    );
    let lookup_tables = vec![
        LookupTable {
            key: table_one.clone(),
            addresses: vec![readonly_loaded.clone()],
        },
        LookupTable {
            key: table_two.clone(),
            addresses: vec![generated_account(40), writable_loaded.clone()],
        },
    ];
    let outcome = compile(&CompileRequest {
        plan: tx_plan,
        fee_payer: payer.clone(),
        recent_blockhash: blockhash(),
        lookup_tables: lookup_tables.clone(),
    });
    assert_eq!(
        outcome.result_class,
        CompileResultClass::Compiled,
        "{:?}",
        outcome.error
    );
    let message = outcome.message.unwrap();
    assert_eq!(message.bytes()[0], 0x80);
    let decoded = DecodeMessageTask::new()
        .decode_message(&DecodeRequest {
            bytes: message.bytes().to_vec(),
            lookup_tables: lookup_tables.clone(),
        })
        .into_result()
        .unwrap();
    assert_eq!(decoded.version, MessageVersion::V0);
    assert_eq!(decoded.loaded_writable, vec![writable_loaded.clone()]);
    assert_eq!(decoded.loaded_readonly, vec![readonly_loaded.clone()]);
    assert_eq!(decoded.lookup_tables.len(), 2);
    assert_eq!(decoded.lookup_tables[0].table, table_one);
    assert!(decoded.lookup_tables[0].writable_indexes.is_empty());
    assert_eq!(decoded.lookup_tables[0].readonly_indexes, vec![0]);
    assert_eq!(decoded.lookup_tables[1].table, table_two);
    assert_eq!(decoded.lookup_tables[1].writable_indexes, vec![1]);
    assert!(decoded.lookup_tables[1].readonly_indexes.is_empty());
    assert!(!decoded.account_keys.contains(&writable_loaded));
    assert!(!decoded.account_keys.contains(&readonly_loaded));
    assert!(decoded.account_keys.contains(&reserve));
    assert_eq!(
        decoded.instructions[0].accounts,
        vec![payer, reserve, writable_loaded, readonly_loaded,]
    );
    // Missing table resolution rejects the same message.
    let missing = DecodeMessageTask::new().decode_message(&DecodeRequest {
        bytes: message.bytes().to_vec(),
        lookup_tables: vec![lookup_tables[0].clone()],
    });
    assert_eq!(missing.error, Some(TransactionError::LookupTableMissing));
}

#[test]
fn v0_messages_with_unused_lookup_tables_omit_empty_entries() {
    let payer = wallet();
    let table = generated_account(51);
    let tx_plan = plan(
        vec![instruction(
            InstructionKind::RefreshReserve,
            KLEND_PROGRAM,
            vec![meta(&payer, true, true)],
            vec![1],
        )],
        vec![table.clone()],
    );
    let outcome = compile(&CompileRequest {
        plan: tx_plan,
        fee_payer: payer,
        recent_blockhash: blockhash(),
        lookup_tables: vec![LookupTable {
            key: table,
            addresses: vec![generated_account(52)],
        }],
    });
    assert!(outcome.error.is_none());
    let message = outcome.message.unwrap();
    assert_eq!(message.bytes()[0], 0x80);
    let decoded = DecodeMessageTask::new()
        .decode_message(&DecodeRequest {
            bytes: message.bytes().to_vec(),
            lookup_tables: Vec::new(),
        })
        .into_result()
        .unwrap();
    assert_eq!(decoded.version, MessageVersion::V0);
    assert!(decoded.lookup_tables.is_empty());
}

#[test]
fn transaction_size_boundary_is_1232_bytes_including_signature() {
    let payer = wallet();
    // Base message length with zero data: 3 header + 1 key count + 64 keys +
    // 32 blockhash + 1 instruction count + 1 program index + 1 account count +
    // 1 account index + 1 zero data length = 105 bytes. With 1061 bytes of data
    // the compact-u16 data length takes 2 bytes: 105 - 1 + 2 + 1061 = 1167
    // unsigned bytes; adding a 1-byte signature count and 64-byte signature
    // yields exactly 1232 bytes.
    let make = |data_len: usize| {
        plan(
            vec![instruction(
                InstructionKind::RefreshReserve,
                KLEND_PROGRAM,
                vec![meta(&payer, true, true)],
                vec![0u8; data_len],
            )],
            Vec::new(),
        )
    };
    let exact = compile(&CompileRequest {
        plan: make(1061),
        fee_payer: payer.clone(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    assert_eq!(
        exact.result_class,
        CompileResultClass::Compiled,
        "{:?}",
        exact.error
    );
    let message = exact.message.unwrap();
    assert_eq!(message.len(), 1167);
    assert_eq!(
        crate::codec::signed_transaction_size(message.len(), 1),
        1232
    );

    let too_large = compile(&CompileRequest {
        plan: make(1062),
        fee_payer: payer.clone(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    assert_eq!(too_large.result_class, CompileResultClass::TooLarge);
    assert_eq!(too_large.error, Some(TransactionError::TransactionTooLarge));
    assert!(too_large.message.is_none());

    // Decoding a signed transaction at exactly 1232 bytes succeeds; one extra
    // byte is rejected.
    let mut signed = vec![1u8];
    signed.extend_from_slice(&[0u8; 64]);
    signed.extend_from_slice(message.bytes());
    assert_eq!(signed.len(), 1232);
    let decoded = DecodeTransactionTask::new()
        .decode_transaction(&DecodeTransactionInput::Bytes(DecodeRequest {
            bytes: signed.clone(),
            lookup_tables: Vec::new(),
        }))
        .into_result()
        .unwrap();
    assert_eq!(decoded.signatures.len(), 1);
    assert_eq!(
        decoded.message.message_digest,
        exact.message_digest.unwrap()
    );
    signed.push(0);
    let rejected = DecodeTransactionTask::new().decode_transaction(&DecodeTransactionInput::Bytes(
        DecodeRequest {
            bytes: signed,
            lookup_tables: Vec::new(),
        },
    ));
    assert_eq!(
        rejected.result_class,
        DecodeTransactionResultClass::TooLarge
    );
    assert_eq!(rejected.error, Some(TransactionError::TransactionTooLarge));
}

#[test]
fn invalid_plans_are_rejected_with_fixed_errors() {
    let payer = wallet();
    let other = generated_account(61);
    let table = generated_account(62);

    let unknown_program = AccountId::new(Pubkey::new_from_array([9u8; 32]).to_string());
    let outcome = compile(&CompileRequest {
        plan: plan(
            vec![instruction(
                InstructionKind::RefreshReserve,
                unknown_program.as_str(),
                vec![meta(&payer, true, true)],
                vec![],
            )],
            Vec::new(),
        ),
        fee_payer: payer.clone(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    assert_eq!(outcome.error, Some(TransactionError::UnknownProgram));

    let outcome = compile(&CompileRequest {
        plan: plan(
            vec![instruction(
                InstructionKind::RefreshReserve,
                COMPUTE_BUDGET_PROGRAM,
                vec![meta(&payer, true, true)],
                vec![],
            )],
            Vec::new(),
        ),
        fee_payer: payer.clone(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    assert_eq!(outcome.error, Some(TransactionError::ProgramIdMismatch));

    let outcome = compile(&CompileRequest {
        plan: plan(
            vec![instruction(
                InstructionKind::RefreshReserve,
                KLEND_PROGRAM,
                vec![meta(&other, false, true)],
                vec![],
            )],
            Vec::new(),
        ),
        fee_payer: payer.clone(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    assert_eq!(outcome.error, Some(TransactionError::MissingSigner));

    let outcome = compile(&CompileRequest {
        plan: plan(
            vec![instruction(
                InstructionKind::RefreshReserve,
                KLEND_PROGRAM,
                vec![meta(&payer, false, true)],
                vec![],
            )],
            Vec::new(),
        ),
        fee_payer: payer.clone(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    assert_eq!(outcome.error, Some(TransactionError::FeePayerNotSigner));

    let outcome = compile(&CompileRequest {
        plan: plan(
            vec![instruction(
                InstructionKind::RefreshReserve,
                KLEND_PROGRAM,
                vec![meta(&payer, true, true)],
                vec![],
            )],
            Vec::new(),
        ),
        fee_payer: AccountId::new(KLEND_PROGRAM),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    assert_eq!(outcome.error, Some(TransactionError::FeePayerIsProgram));

    let outcome = compile(&CompileRequest {
        plan: plan(
            vec![
                instruction(
                    InstructionKind::RefreshReserve,
                    KLEND_PROGRAM,
                    vec![meta(&payer, true, true), meta(&other, true, true)],
                    vec![],
                ),
                instruction(
                    InstructionKind::RefreshReserve,
                    KLEND_PROGRAM,
                    vec![meta(&other, false, true)],
                    vec![],
                ),
            ],
            Vec::new(),
        ),
        fee_payer: payer.clone(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    assert_eq!(
        outcome.error,
        Some(TransactionError::DuplicateAccountConflict)
    );

    let outcome = compile(&CompileRequest {
        plan: plan(
            vec![instruction(
                InstructionKind::RefreshReserve,
                KLEND_PROGRAM,
                vec![
                    meta(&payer, true, true),
                    meta(&AccountId::new(KLEND_PROGRAM), true, false),
                ],
                vec![],
            )],
            Vec::new(),
        ),
        fee_payer: payer.clone(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    assert_eq!(
        outcome.error,
        Some(TransactionError::DuplicateAccountConflict)
    );

    let outcome = compile(&CompileRequest {
        plan: plan(
            vec![instruction(
                InstructionKind::RefreshReserve,
                KLEND_PROGRAM,
                vec![meta(&payer, true, true)],
                vec![0u8; 1233],
            )],
            Vec::new(),
        ),
        fee_payer: payer.clone(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    assert_eq!(outcome.result_class, CompileResultClass::TooLarge);
    assert_eq!(
        outcome.error,
        Some(TransactionError::InstructionDataTooLarge)
    );

    let mut accounts = vec![meta(&payer, true, true)];
    for seed in 100..356u32 {
        accounts.push(meta(&generated_account(seed), false, false));
    }
    let outcome = compile(&CompileRequest {
        plan: plan(
            vec![instruction(
                InstructionKind::RefreshReserve,
                KLEND_PROGRAM,
                accounts,
                vec![],
            )],
            Vec::new(),
        ),
        fee_payer: payer.clone(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    assert_eq!(outcome.error, Some(TransactionError::TooManyAccounts));

    let outcome = compile(&CompileRequest {
        plan: plan(
            vec![instruction(
                InstructionKind::RefreshReserve,
                KLEND_PROGRAM,
                vec![
                    meta(&AccountId::new("not-base58"), false, false),
                    meta(&payer, true, true),
                ],
                vec![],
            )],
            Vec::new(),
        ),
        fee_payer: payer.clone(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    assert_eq!(outcome.error, Some(TransactionError::InvalidAccountAddress));

    let outcome = compile(&CompileRequest {
        plan: simple_plan(),
        fee_payer: payer.clone(),
        recent_blockhash: "not-a-blockhash".to_string(),
        lookup_tables: Vec::new(),
    });
    assert_eq!(outcome.error, Some(TransactionError::InvalidBlockhash));

    let outcome = compile(&CompileRequest {
        plan: plan(
            vec![instruction(
                InstructionKind::RefreshReserve,
                KLEND_PROGRAM,
                vec![meta(&payer, true, true)],
                vec![],
            )],
            vec![table.clone()],
        ),
        fee_payer: payer.clone(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    assert_eq!(outcome.error, Some(TransactionError::LookupTableMissing));

    let outcome = compile(&CompileRequest {
        plan: plan(
            vec![instruction(
                InstructionKind::RefreshReserve,
                KLEND_PROGRAM,
                vec![meta(&payer, true, true)],
                vec![],
            )],
            vec![table.clone()],
        ),
        fee_payer: payer,
        recent_blockhash: blockhash(),
        lookup_tables: vec![
            LookupTable {
                key: table,
                addresses: vec![],
            },
            LookupTable {
                key: generated_account(63),
                addresses: vec![],
            },
        ],
    });
    assert_eq!(outcome.error, Some(TransactionError::LookupTableNotInPlan));
}

#[test]
fn decode_rejects_unknown_versions_malformed_and_conflicting_messages() {
    let message_decoder = DecodeMessageTask::new();
    let transaction_decoder = DecodeTransactionTask::new();
    let unknown = message_decoder.decode_message(&DecodeRequest {
        bytes: vec![0x81, 0, 0, 0],
        lookup_tables: Vec::new(),
    });
    assert_eq!(
        unknown.error,
        Some(TransactionError::UnsupportedMessageVersion)
    );
    assert_eq!(unknown.result_class, DecodeMessageResultClass::Rejected);
    let unknown_127 = message_decoder.decode_message(&DecodeRequest {
        bytes: vec![0xff, 0, 0, 0],
        lookup_tables: Vec::new(),
    });
    assert_eq!(
        unknown_127.error,
        Some(TransactionError::UnsupportedMessageVersion)
    );

    let empty = message_decoder.decode_message(&DecodeRequest {
        bytes: Vec::new(),
        lookup_tables: Vec::new(),
    });
    assert_eq!(empty.error, Some(TransactionError::MalformedMessage));

    let truncated = message_decoder.decode_message(&DecodeRequest {
        bytes: vec![1, 0, 0],
        lookup_tables: Vec::new(),
    });
    assert_eq!(truncated.error, Some(TransactionError::MalformedMessage));

    let (message, _, _) = compile_ok(simple_plan(), wallet(), Vec::new());
    let mut trailing = message.bytes().to_vec();
    trailing.push(0);
    let outcome = message_decoder.decode_message(&DecodeRequest {
        bytes: trailing,
        lookup_tables: Vec::new(),
    });
    assert_eq!(outcome.error, Some(TransactionError::MalformedMessage));

    // Non-canonical shortvec: header + overlong zero key count.
    let outcome = message_decoder.decode_message(&DecodeRequest {
        bytes: vec![1, 0, 0, 0x80, 0x00],
        lookup_tables: Vec::new(),
    });
    assert_eq!(outcome.error, Some(TransactionError::MalformedMessage));

    // Duplicate static account keys.
    let key = [7u8; 32];
    let mut duplicate = vec![1u8, 0, 0, 2];
    duplicate.extend_from_slice(&key);
    duplicate.extend_from_slice(&key);
    duplicate.extend_from_slice(&[0u8; 32]);
    duplicate.push(0); // no instructions
    let outcome = message_decoder.decode_message(&DecodeRequest {
        bytes: duplicate,
        lookup_tables: Vec::new(),
    });
    assert_eq!(
        outcome.error,
        Some(TransactionError::DuplicateAccountConflict)
    );

    // Program index 0 (fee payer used as program) is rejected.
    let mut fee_payer_as_program = vec![1u8, 0, 0, 1];
    fee_payer_as_program.extend_from_slice(&key);
    fee_payer_as_program.extend_from_slice(&[0u8; 32]);
    fee_payer_as_program.push(1); // one instruction
    fee_payer_as_program.extend_from_slice(&[0, 0, 0]); // program index 0, no accounts/data
    let outcome = message_decoder.decode_message(&DecodeRequest {
        bytes: fee_payer_as_program,
        lookup_tables: Vec::new(),
    });
    assert_eq!(outcome.error, Some(TransactionError::FeePayerIsProgram));

    // v0 lookup entries with no indexes are malformed.
    let mut empty_lookup = vec![0x80u8, 1, 0, 0, 1];
    empty_lookup.extend_from_slice(&key);
    empty_lookup.extend_from_slice(&[0u8; 32]);
    empty_lookup.push(0); // no instructions
    empty_lookup.push(1); // one lookup
    empty_lookup.extend_from_slice(&[3u8; 32]);
    empty_lookup.extend_from_slice(&[0, 0]); // empty writable and readonly
    let outcome = message_decoder.decode_message(&DecodeRequest {
        bytes: empty_lookup,
        lookup_tables: Vec::new(),
    });
    assert_eq!(outcome.error, Some(TransactionError::MalformedMessage));

    let outcome =
        transaction_decoder.decode_transaction(&DecodeTransactionInput::Bytes(DecodeRequest {
            bytes: vec![0],
            lookup_tables: Vec::new(),
        }));
    assert_eq!(outcome.error, Some(TransactionError::MalformedTransaction));
}

fn ephemeral_signing_key() -> SigningKey {
    let mut seed = [0u8; 32];
    File::open("/dev/urandom")
        .expect("open runtime entropy source")
        .read_exact(&mut seed)
        .expect("read runtime entropy");
    SigningKey::from_bytes(&seed)
}

#[test]
fn signature_assembly_verifies_ed25519_against_confirmed_fee_payer() {
    let signing_key = ephemeral_signing_key();
    let public_bytes = signing_key.verifying_key().to_bytes();
    let fee_payer = account(public_bytes);
    let reserve = generated_account(71);
    let tx_plan = plan(
        vec![instruction(
            InstructionKind::WithdrawCollateralV2,
            KLEND_PROGRAM,
            vec![meta(&fee_payer, true, true), meta(&reserve, false, true)],
            vec![4, 5, 6],
        )],
        Vec::new(),
    );
    let outcome = compile(&CompileRequest {
        plan: tx_plan,
        fee_payer: fee_payer.clone(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    let message = outcome.message.unwrap();
    let digest = outcome.message_digest.unwrap();
    let ed_signature = signing_key.sign(message.bytes());
    let signature = SignatureBytes::from_bytes(ed_signature.to_bytes());
    let signer_public_key = SignerPublicKey::from_bytes(public_bytes);

    let verifier = VerifyFrozenTask::new();
    let request = AssembleRequest {
        unsigned_message: message.clone(),
        signature,
        signer_public_key,
        expected_fee_payer: fee_payer.clone(),
    };
    let assembled = verifier.verify(&VerifyFrozenInput::Assemble(request.clone()));
    assert_eq!(assembled.terminal, verify_frozen_flow::State::Frozen);
    assert_eq!(assembled.result_class, VerifyFrozenResultClass::Frozen);
    let signed = assembled.signed_transaction.unwrap();
    assert_eq!(signed.signature(), signature);
    assert_eq!(signed.message_digest(), digest);
    assert!(signed.bytes().len() <= MAX_TRANSACTION_BYTES);
    let decoded = DecodeTransactionTask::new()
        .decode_transaction(&DecodeTransactionInput::Bytes(DecodeRequest {
            bytes: signed.bytes().to_vec(),
            lookup_tables: Vec::new(),
        }))
        .into_result()
        .unwrap();
    assert_eq!(decoded.signatures, vec![signature]);
    assert_eq!(decoded.message.fee_payer, fee_payer);
    assert_eq!(decoded.message.message_digest, digest);
    let encoded = base64::engine::general_purpose::STANDARD.encode(signed.bytes());
    let decoded_b64 = DecodeTransactionTask::new()
        .decode_transaction(&DecodeTransactionInput::Encoded {
            encoded: encoded.clone(),
            lookup_tables: Vec::new(),
        })
        .into_result()
        .unwrap();
    assert_eq!(decoded_b64, decoded);
    assert_eq!(
        DecodeTransactionTask::new()
            .decode_transaction(&DecodeTransactionInput::Encoded {
                encoded: "!!!not-base64!!!".to_string(),
                lookup_tables: Vec::new()
            })
            .error,
        Some(TransactionError::MalformedTransaction)
    );

    let mut bad_signature = signature.bytes();
    bad_signature[0] ^= 0x01;
    let bad = verifier.verify(&VerifyFrozenInput::Assemble(AssembleRequest {
        signature: SignatureBytes::from_bytes(bad_signature),
        ..request.clone()
    }));
    assert_eq!(bad.error, Some(TransactionError::SignatureInvalid));
    assert!(bad.signed_transaction.is_none());

    let other_key = ephemeral_signing_key();
    let other_public = other_key.verifying_key().to_bytes();
    let wrong_signer = verifier.verify(&VerifyFrozenInput::Assemble(AssembleRequest {
        signer_public_key: SignerPublicKey::from_bytes(other_public),
        ..request.clone()
    }));
    assert_eq!(wrong_signer.error, Some(TransactionError::SignerMismatch));

    let wrong_payer = verifier.verify(&VerifyFrozenInput::Assemble(AssembleRequest {
        expected_fee_payer: account(other_public),
        ..request.clone()
    }));
    assert_eq!(wrong_payer.error, Some(TransactionError::FeePayerMismatch));

    // Two required signers cannot be assembled from one signature.
    let second_signer = generated_account(72);
    let multi_plan = plan(
        vec![instruction(
            InstructionKind::RefreshObligation,
            KLEND_PROGRAM,
            vec![
                meta(&fee_payer, true, true),
                meta(&second_signer, true, false),
            ],
            vec![1],
        )],
        Vec::new(),
    );
    let multi_message = compile(&CompileRequest {
        plan: multi_plan,
        fee_payer: fee_payer.clone(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    })
    .message
    .unwrap();
    let multi = verifier.verify(&VerifyFrozenInput::Assemble(AssembleRequest {
        unsigned_message: multi_message,
        signature,
        signer_public_key: SignerPublicKey::from_bytes(public_bytes),
        expected_fee_payer: fee_payer,
    }));
    assert_eq!(multi.error, Some(TransactionError::UnsupportedMultiSigner));

    let malformed = verifier.verify(&VerifyFrozenInput::Assemble(AssembleRequest {
        unsigned_message: UnsignedMessage::new(vec![1, 2, 3]).unwrap(),
        signature,
        signer_public_key: SignerPublicKey::from_bytes(public_bytes),
        expected_fee_payer: account(public_bytes),
    }));
    assert_eq!(malformed.error, Some(TransactionError::MalformedMessage));
}

#[test]
fn task_machines_are_valid_and_result_classes_roundtrip() {
    validate_machine(&compile_position_flow::SPEC).unwrap();
    validate_machine(&verify_frozen_flow::SPEC).unwrap();
    validate_machine(&decode_message_flow::SPEC).unwrap();
    validate_machine(&decode_transaction_flow::SPEC).unwrap();

    assert_eq!(
        compile_position_flow::State::Accepted.step(compile_position_flow::Event::Accept),
        Some(compile_position_flow::State::Validating)
    );
    assert_eq!(
        compile_position_flow::State::Validating.step(compile_position_flow::Event::ValidateOk),
        Some(compile_position_flow::State::Compiling)
    );
    assert_eq!(
        compile_position_flow::State::Compiling.step(compile_position_flow::Event::CompileOk),
        Some(compile_position_flow::State::Encoding)
    );
    assert_eq!(
        compile_position_flow::State::Encoding.step(compile_position_flow::Event::EncodeOk),
        Some(compile_position_flow::State::Finalizing)
    );
    assert_eq!(
        compile_position_flow::State::Finalizing.step(compile_position_flow::Event::ReachCompiled),
        Some(compile_position_flow::State::Compiled)
    );

    for state in compile_position_flow::State::ALL {
        if let Some(class) = CompileResultClass::from_terminal(*state) {
            assert_eq!(class.terminal_state(), *state);
        }
    }
    for state in verify_frozen_flow::State::ALL {
        if let Some(class) = VerifyFrozenResultClass::from_terminal(*state) {
            assert_eq!(class.terminal_state(), *state);
        }
    }
    for state in decode_message_flow::State::ALL {
        if let Some(class) = DecodeMessageResultClass::from_terminal(*state) {
            assert_eq!(class.terminal_state(), *state);
        }
    }
    for state in decode_transaction_flow::State::ALL {
        if let Some(class) = DecodeTransactionResultClass::from_terminal(*state) {
            assert_eq!(class.terminal_state(), *state);
        }
    }
    assert!(compile_position_flow::SPEC.open.is_empty());
    assert!(verify_frozen_flow::SPEC.open.is_empty());
    assert!(decode_message_flow::SPEC.open.is_empty());
    assert!(decode_transaction_flow::SPEC.open.is_empty());
    assert_eq!(
        verify_frozen_flow::State::Accepted.step(verify_frozen_flow::Event::Assembled),
        None
    );
    assert_eq!(
        decode_message_flow::State::Accepted.step(decode_message_flow::Event::DecodeOk),
        None
    );
    assert_eq!(
        decode_transaction_flow::State::Accepted.step(decode_transaction_flow::Event::DecodeOk),
        None
    );
    assert_eq!(
        compile_position_flow::State::Accepted.step(compile_position_flow::Event::Reject),
        None
    );

    let compiled = compile(&CompileRequest {
        plan: simple_plan(),
        fee_payer: wallet(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    let process = compiled.into_message_process_result();
    assert!(matches!(
        process,
        uniclaviger_data::contracts::ProcessResult::Completed(_)
    ));
    let quote = CollateralQuote::deposit(1, 1, 1, 6, 6, 1, 1).unwrap();
    let plan = TransactionPlan::new(
        vec![instruction(
            InstructionKind::RefreshReserve,
            KLEND_PROGRAM,
            vec![meta(&wallet(), false, true)],
            vec![],
        )],
        1_000_000,
        Vec::new(),
        quote,
        ObligationResolution::use_existing(wallet()).unwrap(),
        FeeBound::new(1).unwrap(),
        Vec::new(),
        false,
    )
    .unwrap();
    let failed = compile(&CompileRequest {
        plan,
        fee_payer: wallet(),
        recent_blockhash: blockhash(),
        lookup_tables: Vec::new(),
    });
    assert!(matches!(
        failed.into_message_process_result(),
        uniclaviger_data::contracts::ProcessResult::Failed(_)
    ));
}

#[test]
fn all_instruction_kinds_carry_program_mapping_and_exact_data() {
    let payer = wallet();
    let entries = [
        (
            InstructionKind::ComputeBudget,
            COMPUTE_BUDGET_PROGRAM,
            vec![1u8],
        ),
        (InstructionKind::InitUserMetadata, KLEND_PROGRAM, vec![2, 2]),
        (
            InstructionKind::InitObligation,
            KLEND_PROGRAM,
            vec![3, 3, 3],
        ),
        (
            InstructionKind::CreateAssociatedTokenAccount,
            ATA_PROGRAM,
            vec![4, 4, 4, 4],
        ),
        (InstructionKind::RefreshReserve, KLEND_PROGRAM, vec![5]),
        (
            InstructionKind::RefreshObligation,
            KLEND_PROGRAM,
            vec![6, 6],
        ),
        (
            InstructionKind::DepositCollateralV2,
            KLEND_PROGRAM,
            vec![7, 7, 7],
        ),
        (
            InstructionKind::WithdrawCollateralV2,
            KLEND_PROGRAM,
            vec![8, 8, 8, 8],
        ),
    ];
    let instructions = entries
        .iter()
        .map(|(kind, program, data)| {
            let accounts = if *kind == InstructionKind::ComputeBudget {
                vec![]
            } else {
                vec![meta(&payer, true, true)]
            };
            instruction(*kind, program, accounts, data.clone())
        })
        .collect();
    let (message, _, decoded) =
        compile_ok(plan(instructions, Vec::new()), payer.clone(), Vec::new());
    assert_eq!(message.bytes()[0], 1);
    assert_eq!(decoded.instructions.len(), entries.len());
    for (decoded_instruction, (_, program, data)) in decoded.instructions.iter().zip(entries.iter())
    {
        assert_eq!(decoded_instruction.program_id, AccountId::new(*program));
        assert_eq!(&decoded_instruction.data, data);
    }
}

#[test]
fn decode_rejects_unknown_program_ids() {
    use crate::codec::{Header, RawInstruction, RawMessage, encode_message};

    let fee_payer = Pubkey::from_str(WALLET).unwrap().to_bytes();
    let unknown = Pubkey::from_str(generated_account(81).as_str())
        .unwrap()
        .to_bytes();
    let raw = RawMessage {
        version: MessageVersion::Legacy,
        header: Header {
            num_required_signatures: 1,
            num_readonly_signed_accounts: 0,
            num_readonly_unsigned_accounts: 1,
        },
        account_keys: vec![fee_payer, unknown],
        recent_blockhash: [0u8; 32],
        instructions: vec![RawInstruction {
            program_id_index: 1,
            accounts: vec![0],
            data: vec![],
        }],
        lookups: vec![],
    };
    let bytes = encode_message(&raw).unwrap();
    let outcome = DecodeMessageTask::new().decode_message(&DecodeRequest {
        bytes,
        lookup_tables: Vec::new(),
    });
    assert_eq!(outcome.error, Some(TransactionError::UnknownProgram));
    assert_eq!(outcome.result_class, DecodeMessageResultClass::Rejected);
}
