//! v2 position-plan v0 compile, decode identity, size boundary and local
//! Ed25519 signature verification. Negative cases are declared first.

use std::fs::File;
use std::io::Read;
use std::str::FromStr;

use base64::Engine as _;
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};
use solana_pubkey::Pubkey;
use uniclaviger_data::position::*;
use uniclaviger_data::shapes::{AccountId, ExactDecimal, MintId, Network, Scope, WalletAddress};
use uniclaviger_data::write::*;
use uniclaviger_solana_tx::*;

const KLEND_PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const COMPUTE_BUDGET_PROGRAM: &str = "ComputeBudget111111111111111111111111111111";
const ATA_PROGRAM: &str = "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL";
const FIXED_BLOCKHASH: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";
const ZERO_BLOCKHASH: &str = "11111111111111111111111111111111";

fn addr(byte: u8) -> AccountId {
    AccountId::new(WalletAddress::from_bytes([byte; 32]).to_string())
}

fn mint() -> MintId {
    MintId(WalletAddress::from_bytes([9u8; 32]).to_string())
}

fn scope() -> Scope {
    Scope::new("config-main", Network::MainnetBeta)
}

fn policy() -> PositionPolicy {
    PositionPolicy::new(
        FeeBound::new(MAX_NETWORK_FEE_LAMPORTS).unwrap(),
        RentBound::new(MAX_RENT_LAMPORTS).unwrap(),
    )
    .unwrap()
}

fn bounds() -> QuoteBounds {
    QuoteBounds::new(90, 100).unwrap()
}

fn fees() -> PositionFeeBreakdown {
    PositionFeeBreakdown::new(Some(5_000), 0, 0, 0, 0, 0).unwrap()
}

fn target(collateral: u64, debt: &str, wallet_liquidity: Option<u64>) -> PositionTargetView {
    PositionTargetView::new(
        collateral,
        ExactDecimal::parse(debt).unwrap(),
        wallet_liquidity,
    )
    .unwrap()
}

fn risk_values() -> PositionRiskValues {
    PositionRiskValues::new(
        ExactDecimal::parse("200").unwrap(),
        ExactDecimal::parse("50").unwrap(),
        ExactDecimal::parse("50").unwrap(),
        ExactDecimal::parse("150").unwrap(),
        ExactDecimal::parse("160").unwrap(),
        ExactDecimal::parse("100").unwrap(),
        Some(ExactDecimal::parse("0.25").unwrap()),
        None,
        Some(ExactDecimal::parse("0.25").unwrap()),
        Some(ExactDecimal::parse("3.2").unwrap()),
        None,
    )
    .unwrap()
}

fn risk() -> PositionRisk {
    PositionRisk::new(risk_values(), risk_values())
}

fn meta(address: AccountId, signer: bool, writable: bool) -> AccountMetaPlan {
    AccountMetaPlan::new(address, signer, writable).unwrap()
}

fn instruction(
    kind: InstructionKind,
    program: &str,
    accounts: Vec<AccountMetaPlan>,
    data: Vec<u8>,
) -> InstructionPlan {
    InstructionPlan::new(kind, AccountId::new(program), accounts, data).unwrap()
}

fn quote_for(action: PositionAction) -> PositionQuote {
    match action {
        PositionAction::Deposit(_) => PositionQuote::Deposit(
            PositionDepositQuote::new(
                100,
                99,
                198,
                6,
                6,
                bounds(),
                target(0, "0", Some(1_000)),
                target(198, "0", Some(901)),
                fees(),
            )
            .unwrap(),
        ),
        PositionAction::Withdraw(_) => PositionQuote::Withdraw(
            PositionWithdrawQuote::new(
                WithdrawAmount::Collateral(CollateralN::new(50).unwrap()),
                50,
                90,
                6,
                6,
                QuoteBounds::new(80, 100).unwrap(),
                target(198, "0", Some(1_000)),
                target(148, "0", Some(1_090)),
                fees(),
                false,
            )
            .unwrap(),
        ),
        PositionAction::Repay(_) => PositionQuote::Repay(
            PositionRepayQuote::new(
                40,
                ExactDecimal::parse("40").unwrap(),
                40,
                0,
                QuoteBounds::new(40, 40).unwrap(),
                target(198, "100", Some(1_000)),
                target(198, "60", Some(960)),
                fees(),
            )
            .unwrap(),
        ),
        PositionAction::Borrow(_) => PositionQuote::Borrow(
            PositionBorrowQuote::new(
                100,
                103,
                QuoteBounds::new(100, 100).unwrap(),
                target(198, "0", Some(1_000)),
                target(198, "103", Some(1_100)),
                PositionFeeBreakdown::new(Some(5_000), 0, 3, 2, 1, 0).unwrap(),
            )
            .unwrap(),
        ),
    }
}

fn build_plan(
    wallet: WalletAddress,
    action: PositionAction,
    instructions: Vec<InstructionPlan>,
) -> PositionPlan {
    let obligation = addr(2);
    PositionPlan::new(
        scope(),
        wallet.clone(),
        wallet.clone(),
        wallet,
        addr(1),
        Some(obligation.clone()),
        addr(3),
        mint(),
        action,
        ObligationResolution::use_existing(obligation).unwrap(),
        instructions,
        400_000,
        Vec::new(),
        false,
        quote_for(action),
        risk(),
        policy(),
    )
    .unwrap()
}

fn wallet_address(signing_key: &SigningKey) -> WalletAddress {
    WalletAddress::from_bytes(signing_key.verifying_key().to_bytes())
}

fn wallet_id(wallet: &WalletAddress) -> AccountId {
    AccountId::new(wallet.as_str())
}

fn plan_for_action(action: PositionAction) -> PositionPlan {
    let wallet = WalletAddress::from_bytes([7u8; 32]);
    let wallet_account = wallet_id(&wallet);
    let reserve = addr(3);
    let main_kind = match action.command() {
        PositionCommand::DepositCollateral => InstructionKind::DepositCollateralV2,
        PositionCommand::WithdrawCollateral => InstructionKind::WithdrawCollateralV2,
        PositionCommand::Repay => InstructionKind::RepayV2,
        PositionCommand::Borrow => InstructionKind::BorrowV2,
    };
    let instructions = vec![
        instruction(
            InstructionKind::ComputeBudget,
            COMPUTE_BUDGET_PROGRAM,
            Vec::new(),
            vec![2, 0, 0, 0],
        ),
        instruction(
            InstructionKind::RefreshReserve,
            KLEND_PROGRAM,
            vec![meta(reserve.clone(), false, true)],
            vec![0; 8],
        ),
        instruction(
            main_kind,
            KLEND_PROGRAM,
            vec![meta(wallet_account, true, true), meta(reserve, false, true)],
            vec![1, 2, 3, 4],
        ),
    ];
    build_plan(wallet, action, instructions)
}

fn ephemeral_signing_key() -> SigningKey {
    let mut seed = [0u8; 32];
    File::open("/dev/urandom")
        .expect("open runtime entropy source")
        .read_exact(&mut seed)
        .expect("read runtime entropy");
    SigningKey::from_bytes(&seed)
}

fn shortvec(value: usize) -> Vec<u8> {
    let mut remaining = value as u32;
    let mut out = Vec::new();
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
    out
}

fn pubkey_bytes(text: &str) -> [u8; 32] {
    Pubkey::from_str(text).unwrap().to_bytes()
}

fn manual_v0_single_signer_message(
    payer: [u8; 32],
    program: [u8; 32],
    blockhash: [u8; 32],
    data_len: usize,
) -> Vec<u8> {
    let mut out = vec![0x80];
    out.extend_from_slice(&[1, 0, 1]);
    out.extend_from_slice(&shortvec(2));
    out.extend_from_slice(&payer);
    out.extend_from_slice(&program);
    out.extend_from_slice(&blockhash);
    out.extend_from_slice(&shortvec(1));
    out.push(1); // program id index
    out.extend_from_slice(&shortvec(1));
    out.push(0); // payer account index
    out.extend_from_slice(&shortvec(data_len));
    out.extend(std::iter::repeat_n(0u8, data_len));
    out.extend_from_slice(&shortvec(0));
    out
}

fn manual_v0_multi_signer_message(payer: [u8; 32], other: [u8; 32]) -> Vec<u8> {
    let program = pubkey_bytes(KLEND_PROGRAM);
    let mut out = vec![0x80];
    out.extend_from_slice(&[2, 0, 1]);
    out.extend_from_slice(&shortvec(3));
    out.extend_from_slice(&payer);
    out.extend_from_slice(&other);
    out.extend_from_slice(&program);
    out.extend_from_slice(&[0u8; 32]);
    out.extend_from_slice(&shortvec(1));
    out.push(2); // program id index
    out.extend_from_slice(&shortvec(1));
    out.push(0);
    out.extend_from_slice(&shortvec(1));
    out.push(0);
    out.extend_from_slice(&shortvec(0));
    out
}

fn manual_legacy_single_signer_message(payer: [u8; 32]) -> Vec<u8> {
    let program = pubkey_bytes(KLEND_PROGRAM);
    let mut out = vec![1, 0, 1];
    out.extend_from_slice(&shortvec(2));
    out.extend_from_slice(&payer);
    out.extend_from_slice(&program);
    out.extend_from_slice(&[0u8; 32]);
    out.extend_from_slice(&shortvec(1));
    out.push(1);
    out.extend_from_slice(&shortvec(1));
    out.push(0);
    out.extend_from_slice(&shortvec(1));
    out.push(0);
    out
}

#[test]
fn rejects_wrong_or_unknown_program_and_kind_program_mismatch() {
    let wallet = WalletAddress::from_bytes([7u8; 32]);
    let wallet_account = wallet_id(&wallet);
    let action = PositionAction::repay(40).unwrap();

    let unknown_program = addr(99);
    let plan = build_plan(
        wallet.clone(),
        action,
        vec![instruction(
            InstructionKind::RepayV2,
            unknown_program.as_str(),
            vec![meta(wallet_account.clone(), true, true)],
            vec![1],
        )],
    );
    let outcome = CompilePositionTask::new().compile(&CompilePositionInput::Position(
        plan.clone(),
        FIXED_BLOCKHASH.to_string(),
    ));
    assert_eq!(outcome.result_class, CompileResultClass::Rejected);
    assert_eq!(outcome.error, Some(TransactionError::UnknownProgram));
    assert!(outcome.execution.is_none());

    // Bridge programs never enter the KLend-only compile allowlist.
    for bridge_program in [
        "CCTPV2vPZJS2u2BBsUoscuikbYjnpFmbFsvVuJdgUMQe",
        "CCTPV2Sm4AdWt5296sk4P66VBZ7bEhcARwFaaS9YPbeC",
    ] {
        let plan = build_plan(
            wallet.clone(),
            action,
            vec![instruction(
                InstructionKind::RepayV2,
                bridge_program,
                vec![meta(wallet_account.clone(), true, true)],
                vec![1],
            )],
        );
        let outcome = CompilePositionTask::new().compile(&CompilePositionInput::Position(
            plan,
            FIXED_BLOCKHASH.to_string(),
        ));
        assert_eq!(outcome.result_class, CompileResultClass::Rejected);
        assert_eq!(outcome.error, Some(TransactionError::UnknownProgram));
    }

    let plan = build_plan(
        wallet.clone(),
        action,
        vec![instruction(
            InstructionKind::RepayV2,
            COMPUTE_BUDGET_PROGRAM,
            vec![meta(wallet_account.clone(), true, true)],
            vec![1],
        )],
    );
    let outcome = CompilePositionTask::new().compile(&CompilePositionInput::Position(
        plan.clone(),
        FIXED_BLOCKHASH.to_string(),
    ));
    assert_eq!(outcome.error, Some(TransactionError::ProgramIdMismatch));

    // Helper kinds are also bound to their fixed program.
    let plan = build_plan(
        wallet,
        action,
        vec![
            instruction(
                InstructionKind::RefreshReserve,
                ATA_PROGRAM,
                vec![],
                vec![1],
            ),
            instruction(
                InstructionKind::RepayV2,
                KLEND_PROGRAM,
                vec![meta(wallet_account, true, true)],
                vec![1],
            ),
        ],
    );
    let outcome = CompilePositionTask::new().compile(&CompilePositionInput::Position(
        plan.clone(),
        FIXED_BLOCKHASH.to_string(),
    ));
    assert_eq!(outcome.error, Some(TransactionError::ProgramIdMismatch));
}

#[test]
fn rejects_extra_missing_readonly_or_program_payer_signers() {
    let wallet = WalletAddress::from_bytes([7u8; 32]);
    let wallet_account = wallet_id(&wallet);
    let other = addr(55);
    let action = PositionAction::borrow(100).unwrap();

    // An extra instruction signer would need a second signature.
    let plan = build_plan(
        wallet.clone(),
        action,
        vec![instruction(
            InstructionKind::BorrowV2,
            KLEND_PROGRAM,
            vec![
                meta(wallet_account.clone(), true, true),
                meta(other.clone(), true, false),
            ],
            vec![1],
        )],
    );
    let outcome = CompilePositionTask::new().compile(&CompilePositionInput::Position(
        plan.clone(),
        FIXED_BLOCKHASH.to_string(),
    ));
    assert_eq!(outcome.result_class, CompileResultClass::Rejected);
    assert_eq!(
        outcome.error,
        Some(TransactionError::UnsupportedMultiSigner)
    );
    assert!(outcome.execution.is_none());

    // No instruction may omit the payer signer.
    let plan = build_plan(
        wallet.clone(),
        action,
        vec![instruction(
            InstructionKind::BorrowV2,
            KLEND_PROGRAM,
            vec![meta(other.clone(), false, true)],
            vec![1],
        )],
    );
    assert_eq!(
        CompilePositionTask::new()
            .compile(&CompilePositionInput::Position(
                plan.clone(),
                FIXED_BLOCKHASH.to_string()
            ))
            .error,
        Some(TransactionError::MissingSigner)
    );

    // Payer declared readonly is not a valid fee payer signer.
    let plan = build_plan(
        wallet.clone(),
        action,
        vec![instruction(
            InstructionKind::BorrowV2,
            KLEND_PROGRAM,
            vec![meta(wallet_account.clone(), false, true)],
            vec![1],
        )],
    );
    assert_eq!(
        CompilePositionTask::new()
            .compile(&CompilePositionInput::Position(
                plan.clone(),
                FIXED_BLOCKHASH.to_string()
            ))
            .error,
        Some(TransactionError::FeePayerNotSigner)
    );

    // Conflicting signer declarations for one account are refused.
    let plan = build_plan(
        wallet.clone(),
        action,
        vec![
            instruction(
                InstructionKind::RefreshReserve,
                KLEND_PROGRAM,
                vec![meta(wallet_account.clone(), true, false)],
                vec![1],
            ),
            instruction(
                InstructionKind::BorrowV2,
                KLEND_PROGRAM,
                vec![meta(wallet_account.clone(), false, true)],
                vec![1],
            ),
        ],
    );
    assert_eq!(
        CompilePositionTask::new()
            .compile(&CompilePositionInput::Position(
                plan.clone(),
                FIXED_BLOCKHASH.to_string()
            ))
            .error,
        Some(TransactionError::DuplicateAccountConflict)
    );

    // An invoked program cannot also be a signer/writable account.
    let plan = build_plan(
        wallet.clone(),
        action,
        vec![instruction(
            InstructionKind::BorrowV2,
            KLEND_PROGRAM,
            vec![
                meta(wallet_account, true, true),
                meta(AccountId::new(KLEND_PROGRAM), true, false),
            ],
            vec![1],
        )],
    );
    assert_eq!(
        CompilePositionTask::new()
            .compile(&CompilePositionInput::Position(
                plan.clone(),
                FIXED_BLOCKHASH.to_string()
            ))
            .error,
        Some(TransactionError::DuplicateAccountConflict)
    );

    // The wallet itself cannot be a program id.
    let program_wallet = WalletAddress::from_bytes(pubkey_bytes(KLEND_PROGRAM));
    let program_account = wallet_id(&program_wallet);
    let plan = build_plan(
        program_wallet,
        action,
        vec![instruction(
            InstructionKind::BorrowV2,
            KLEND_PROGRAM,
            vec![meta(program_account, true, true)],
            vec![1],
        )],
    );
    assert_eq!(
        CompilePositionTask::new()
            .compile(&CompilePositionInput::Position(
                plan.clone(),
                FIXED_BLOCKHASH.to_string()
            ))
            .error,
        Some(TransactionError::FeePayerIsProgram)
    );
}

#[test]
fn rejects_invalid_blockhash_and_malformed_encodings() {
    let plan = plan_for_action(PositionAction::repay(40).unwrap());
    let outcome = CompilePositionTask::new().compile(&CompilePositionInput::Position(
        plan.clone(),
        "not-a-blockhash".to_string(),
    ));
    assert_eq!(outcome.result_class, CompileResultClass::Rejected);
    assert_eq!(outcome.error, Some(TransactionError::InvalidBlockhash));

    let outcome = CompilePositionTask::new().compile(&CompilePositionInput::Position(
        plan.clone(),
        " EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v".to_string(),
    ));
    assert_eq!(outcome.error, Some(TransactionError::InvalidBlockhash));

    let task = CompilePositionTask::new();
    assert!(compile_position_flow::SPEC.open.is_empty());
    assert_eq!(
        compile_position_flow::State::Accepted.step(compile_position_flow::Event::Reject),
        None
    );

    let execution = task
        .compile(&CompilePositionInput::Position(
            plan.clone(),
            FIXED_BLOCKHASH.to_string(),
        ))
        .into_position_result()
        .expect("compiled position execution");
    assert!(execution.message().bytes().starts_with(&[0x80]));
    assert_eq!(execution.signed_transaction(), None);
    assert_eq!(execution.last_valid_block_height(), None);
    let failed = task
        .compile(&CompilePositionInput::Position(
            plan,
            "bad-blockhash".to_string(),
        ))
        .into_position_result();
    assert!(failed.is_err());
}

#[test]
fn compile_accepts_exactly_1232_bytes_and_rejects_1233_bytes() {
    let wallet = WalletAddress::from_bytes([7u8; 32]);
    let wallet_account = wallet_id(&wallet);
    let make_plan = |data_len: usize| {
        build_plan(
            wallet.clone(),
            PositionAction::deposit(100).unwrap(),
            vec![instruction(
                InstructionKind::DepositCollateralV2,
                KLEND_PROGRAM,
                vec![meta(wallet_account.clone(), true, true)],
                vec![0u8; data_len],
            )],
        )
    };

    let exact_plan = make_plan(1059);
    let exact = CompilePositionTask::new().compile(&CompilePositionInput::Position(
        exact_plan.clone(),
        ZERO_BLOCKHASH.to_string(),
    ));
    assert_eq!(
        exact.result_class,
        CompileResultClass::Compiled,
        "{:?}",
        exact.error
    );
    let execution = exact.into_position_result().unwrap();
    let message = execution.message();
    assert_eq!(message.len(), 1167);
    assert_eq!(1 + 64 + message.bytes().len(), 1232);
    assert_eq!(
        message.bytes(),
        manual_v0_single_signer_message(
            wallet.bytes(),
            pubkey_bytes(KLEND_PROGRAM),
            [0u8; 32],
            1059
        )
        .as_slice()
    );

    let too_large = CompilePositionTask::new().compile(&CompilePositionInput::Position(
        make_plan(1060),
        ZERO_BLOCKHASH.to_string(),
    ));
    assert_eq!(too_large.result_class, CompileResultClass::TooLarge);
    assert_eq!(too_large.error, Some(TransactionError::TransactionTooLarge));
    assert!(too_large.execution.is_none());

    // The decoder rejects a 1233-byte signed envelope through the same limit.
    let mut oversized_signed = vec![1u8];
    oversized_signed.extend_from_slice(&[0u8; 64]);
    oversized_signed.extend_from_slice(&manual_v0_single_signer_message(
        wallet.bytes(),
        pubkey_bytes(KLEND_PROGRAM),
        [0u8; 32],
        1060,
    ));
    assert_eq!(oversized_signed.len(), 1233);
    let decoded = DecodeTransactionTask::new().decode_transaction(&DecodeTransactionInput::Bytes(
        DecodeRequest {
            bytes: oversized_signed,
            lookup_tables: Vec::new(),
        },
    ));
    assert_eq!(decoded.result_class, DecodeTransactionResultClass::TooLarge);
    assert_eq!(decoded.error, Some(TransactionError::TransactionTooLarge));
}

#[test]
fn rejects_wrong_signature_wrong_key_wrong_bytes_and_malformed_messages() {
    let signing_key = ephemeral_signing_key();
    let wallet = wallet_address(&signing_key);
    let wallet_account = wallet_id(&wallet);
    let plan = build_plan(
        wallet.clone(),
        PositionAction::deposit(100).unwrap(),
        vec![instruction(
            InstructionKind::DepositCollateralV2,
            KLEND_PROGRAM,
            vec![meta(wallet_account, true, true)],
            vec![1, 2, 3],
        )],
    );
    let execution = CompilePositionTask::new()
        .compile(&CompilePositionInput::Position(
            plan.clone(),
            FIXED_BLOCKHASH.to_string(),
        ))
        .into_position_result()
        .unwrap();
    let message = execution.message().clone();
    let signature = signing_key.sign(message.bytes());
    let signature_bytes = SignatureBytes::from_bytes(signature.to_bytes());
    let verifier = VerifyFrozenTask::new();

    let mut bad_signature = signature.to_bytes();
    bad_signature[0] ^= 0x01;
    let bad = verifier.verify(&VerifyFrozenInput::Position(
        message.clone(),
        SignatureBytes::from_bytes(bad_signature),
    ));
    assert_eq!(bad.result_class, VerifyFrozenResultClass::Rejected);
    assert_eq!(bad.error, Some(TransactionError::SignatureInvalid));
    assert!(bad.signed_transaction.is_none());

    // A signature by another key is not accepted for the message's payer.
    let other_key = ephemeral_signing_key();
    let wrong_key_signature = other_key.sign(message.bytes());
    let wrong_key = verifier.verify(&VerifyFrozenInput::Position(
        message.clone(),
        SignatureBytes::from_bytes(wrong_key_signature.to_bytes()),
    ));
    assert_eq!(wrong_key.error, Some(TransactionError::SignatureInvalid));
    assert!(wrong_key.signed_transaction.is_none());

    // The same signature over changed valid bytes is rejected.
    let other_message = CompilePositionTask::new()
        .compile(&CompilePositionInput::Position(
            plan.clone(),
            ZERO_BLOCKHASH.to_string(),
        ))
        .into_position_result()
        .unwrap()
        .message()
        .clone();
    assert_ne!(other_message.bytes(), message.bytes());
    let wrong_bytes = verifier.verify(&VerifyFrozenInput::Position(
        other_message.clone(),
        signature_bytes,
    ));
    assert_eq!(wrong_bytes.error, Some(TransactionError::SignatureInvalid));
    assert!(wrong_bytes.signed_transaction.is_none());

    // A message whose fee payer key differs from the signer key is rejected.
    let mut foreign_payer_message =
        manual_v0_single_signer_message(wallet.bytes(), pubkey_bytes(KLEND_PROGRAM), [0u8; 32], 1);
    foreign_payer_message[5] ^= 0x01; // alter payer key byte inside static keys
    let foreign_payer_message = UnsignedMessage::new(foreign_payer_message).unwrap();
    let foreign_signature = signing_key.sign(foreign_payer_message.bytes());
    let foreign = verifier.verify(&VerifyFrozenInput::Position(
        foreign_payer_message.clone(),
        SignatureBytes::from_bytes(foreign_signature.to_bytes()),
    ));
    assert!(foreign.signed_transaction.is_none());
    assert!(foreign.error.is_some());

    // Trailing bytes and truncated messages never produce a signed bundle.
    let mut trailing = message.bytes().to_vec();
    trailing.push(0);
    let trailing = UnsignedMessage::new(trailing).unwrap();
    let trailing_outcome = verifier.verify(&VerifyFrozenInput::Position(
        trailing.clone(),
        signature_bytes,
    ));
    assert_eq!(
        trailing_outcome.error,
        Some(TransactionError::MalformedMessage)
    );
    assert!(trailing_outcome.signed_transaction.is_none());

    let truncated = UnsignedMessage::new(message.bytes()[..message.len() - 1].to_vec()).unwrap();
    let truncated_outcome = verifier.verify(&VerifyFrozenInput::Position(
        truncated.clone(),
        signature_bytes,
    ));
    assert!(truncated_outcome.signed_transaction.is_none());
    assert!(truncated_outcome.error.is_some());
}

#[test]
fn assemble_rejects_extra_signer_and_legacy_messages() {
    let signing_key = ephemeral_signing_key();
    let payer = signing_key.verifying_key().to_bytes();
    let other = ephemeral_signing_key().verifying_key().to_bytes();
    let verifier = VerifyFrozenTask::new();

    let multi_message = UnsignedMessage::new(manual_v0_multi_signer_message(payer, other)).unwrap();
    let multi_signature = signing_key.sign(multi_message.bytes());
    let multi = verifier.verify(&VerifyFrozenInput::Position(
        multi_message.clone(),
        SignatureBytes::from_bytes(multi_signature.to_bytes()),
    ));
    assert_eq!(multi.result_class, VerifyFrozenResultClass::Rejected);
    assert_eq!(multi.error, Some(TransactionError::UnsupportedMultiSigner));
    assert!(multi.signed_transaction.is_none());

    let legacy_message = UnsignedMessage::new(manual_legacy_single_signer_message(payer)).unwrap();
    let legacy_signature = signing_key.sign(legacy_message.bytes());
    let legacy = verifier.verify(&VerifyFrozenInput::Position(
        legacy_message.clone(),
        SignatureBytes::from_bytes(legacy_signature.to_bytes()),
    ));
    assert_eq!(
        legacy.error,
        Some(TransactionError::UnsupportedMessageVersion)
    );
    assert!(legacy.signed_transaction.is_none());
}

#[test]
fn compiles_all_four_actions_to_v0_and_decode_matches_plan() {
    let cases = [
        PositionAction::deposit(100).unwrap(),
        PositionAction::withdraw_collateral(50).unwrap(),
        PositionAction::repay(40).unwrap(),
        PositionAction::borrow(100).unwrap(),
    ];
    let message_decoder = DecodeMessageTask::new();
    for action in cases {
        let plan = plan_for_action(action);
        let outcome = CompilePositionTask::new().compile(&CompilePositionInput::Position(
            plan.clone(),
            FIXED_BLOCKHASH.to_string(),
        ));
        assert_eq!(
            outcome.terminal,
            compile_position_flow::State::Compiled,
            "{:?}",
            outcome.error
        );
        assert_eq!(outcome.result_class, CompileResultClass::Compiled);
        let execution = outcome.into_position_result().unwrap();
        let message = execution.message();
        let digest = execution.message_digest();
        assert_eq!(message.bytes()[0], 0x80);
        assert_eq!(digest.bytes(), Sha256::digest(message.bytes()).as_slice());
        assert_eq!(
            digest.to_hex(),
            MessageDigest::from_bytes({
                let hash = Sha256::digest(message.bytes());
                let mut bytes = [0u8; 32];
                bytes.copy_from_slice(&hash);
                bytes
            })
            .to_hex()
        );
        assert_eq!(execution.signed_transaction(), None);
        assert_eq!(execution.last_valid_block_height(), None);

        let decoded = message_decoder
            .decode_message(&DecodeRequest {
                bytes: message.bytes().to_vec(),
                lookup_tables: Vec::new(),
            })
            .into_result()
            .unwrap();
        assert_eq!(decoded.version, MessageVersion::V0);
        assert_eq!(decoded.fee_payer, wallet_id(plan.wallet()));
        assert_eq!(decoded.num_required_signatures, 1);
        assert_eq!(decoded.num_readonly_signed_accounts, 0);
        assert_eq!(decoded.required_signers, vec![wallet_id(plan.signer())]);
        assert!(decoded.lookup_tables.is_empty());
        assert!(decoded.loaded_writable.is_empty());
        assert!(decoded.loaded_readonly.is_empty());
        assert_eq!(decoded.recent_blockhash, FIXED_BLOCKHASH);
        assert_eq!(decoded.message_digest, digest);
        assert_eq!(decoded.instructions.len(), plan.instructions().len());
        for (decoded_instruction, planned) in decoded.instructions.iter().zip(plan.instructions()) {
            assert_eq!(decoded_instruction.program_id, *planned.program_id());
            assert_eq!(decoded_instruction.data, planned.data());
            assert_eq!(
                decoded_instruction.accounts,
                planned
                    .accounts()
                    .iter()
                    .map(|account| account.address().clone())
                    .collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn assemble_position_verifies_and_freezes_exact_v0_message() {
    let signing_key = ephemeral_signing_key();
    let wallet = wallet_address(&signing_key);
    let wallet_account = wallet_id(&wallet);
    let reserve = addr(3);
    let plan = build_plan(
        wallet.clone(),
        PositionAction::withdraw_collateral(50).unwrap(),
        vec![
            instruction(
                InstructionKind::ComputeBudget,
                COMPUTE_BUDGET_PROGRAM,
                Vec::new(),
                vec![2, 0, 0, 0],
            ),
            instruction(
                InstructionKind::WithdrawCollateralV2,
                KLEND_PROGRAM,
                vec![
                    meta(wallet_account.clone(), true, true),
                    meta(reserve.clone(), false, true),
                ],
                vec![4, 5, 6],
            ),
        ],
    );
    let execution = CompilePositionTask::new()
        .compile(&CompilePositionInput::Position(
            plan.clone(),
            FIXED_BLOCKHASH.to_string(),
        ))
        .into_position_result()
        .unwrap();
    let message = execution.message().clone();
    let digest = execution.message_digest();
    let signature = signing_key.sign(message.bytes());
    let signature_bytes = SignatureBytes::from_bytes(signature.to_bytes());

    let outcome = VerifyFrozenTask::new().verify(&VerifyFrozenInput::Position(
        message.clone(),
        signature_bytes,
    ));
    assert_eq!(outcome.terminal, verify_frozen_flow::State::Frozen);
    assert_eq!(outcome.result_class, VerifyFrozenResultClass::Frozen);
    let signed = outcome.into_result().unwrap();
    assert_eq!(signed.signature(), signature_bytes);
    assert_eq!(signed.message_digest(), digest);
    assert_eq!(signed.bytes().len(), 1 + 64 + message.len());
    assert_eq!(signed.bytes()[0], 1);
    assert_eq!(&signed.bytes()[1..65], &signature_bytes.bytes());
    assert_eq!(&signed.bytes()[65..], message.bytes());
    assert!(signed.bytes().len() <= MAX_TRANSACTION_BYTES);

    let decoded = DecodeTransactionTask::new()
        .decode_transaction(&DecodeTransactionInput::Bytes(DecodeRequest {
            bytes: signed.bytes().to_vec(),
            lookup_tables: Vec::new(),
        }))
        .into_result()
        .unwrap();
    assert_eq!(decoded.signatures, vec![signature_bytes]);
    assert_eq!(decoded.message.version, MessageVersion::V0);
    assert_eq!(decoded.message.fee_payer, wallet_account);
    assert_eq!(
        decoded.message.required_signers,
        vec![wallet_id(plan.wallet())]
    );
    assert_eq!(decoded.message.message_digest, digest);
    assert_eq!(decoded.message.recent_blockhash, FIXED_BLOCKHASH);
    assert_eq!(decoded.message.instructions.len(), 2);
    assert_eq!(decoded.message.instructions[1].data, vec![4, 5, 6]);

    let base64 = base64::engine::general_purpose::STANDARD.encode(signed.bytes());
    let decoded_base64 = DecodeTransactionTask::new()
        .decode_transaction(&DecodeTransactionInput::Encoded {
            encoded: base64.clone(),
            lookup_tables: Vec::new(),
        })
        .into_result()
        .unwrap();
    assert_eq!(decoded_base64, decoded);
}

#[test]
fn assemble_position_accepts_1232_bytes_and_rejects_1233_bytes() {
    let signing_key = ephemeral_signing_key();
    let wallet = wallet_address(&signing_key);
    let wallet_account = wallet_id(&wallet);
    let plan = build_plan(
        wallet.clone(),
        PositionAction::deposit(100).unwrap(),
        vec![instruction(
            InstructionKind::DepositCollateralV2,
            KLEND_PROGRAM,
            vec![meta(wallet_account, true, true)],
            vec![0u8; 1059],
        )],
    );
    let execution = CompilePositionTask::new()
        .compile(&CompilePositionInput::Position(
            plan.clone(),
            ZERO_BLOCKHASH.to_string(),
        ))
        .into_position_result()
        .unwrap();
    let message = execution.message().clone();
    assert_eq!(message.len(), 1167);
    let signature = signing_key.sign(message.bytes());
    let signature_bytes = SignatureBytes::from_bytes(signature.to_bytes());
    let verifier = VerifyFrozenTask::new();
    let signed = verifier
        .verify(&VerifyFrozenInput::Position(
            message.clone(),
            signature_bytes,
        ))
        .into_result()
        .unwrap();
    assert_eq!(signed.bytes().len(), 1232);

    let oversized_message = UnsignedMessage::new(manual_v0_single_signer_message(
        wallet.bytes(),
        pubkey_bytes(KLEND_PROGRAM),
        [0u8; 32],
        1060,
    ))
    .unwrap();
    assert_eq!(oversized_message.len(), 1168);
    let oversized_signature = signing_key.sign(oversized_message.bytes());
    let oversized = verifier.verify(&VerifyFrozenInput::Position(
        oversized_message.clone(),
        SignatureBytes::from_bytes(oversized_signature.to_bytes()),
    ));
    assert_eq!(oversized.result_class, VerifyFrozenResultClass::TooLarge);
    assert_eq!(oversized.error, Some(TransactionError::TransactionTooLarge));
    assert!(oversized.signed_transaction.is_none());
}

#[test]
fn t36_scope_refresh_six_metas_roundtrip_with_readonly_feed() {
    let wallet = WalletAddress::from_bytes([7u8; 32]);
    let wallet_account = wallet_id(&wallet);
    let reserve = addr(3);
    let market = addr(11);
    let feed = AccountId::new("3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH");
    let metas = vec![
        meta(reserve.clone(), false, true),
        meta(market, false, false),
        meta(AccountId::new(KLEND_PROGRAM), false, false),
        meta(AccountId::new(KLEND_PROGRAM), false, false),
        meta(AccountId::new(KLEND_PROGRAM), false, false),
        meta(feed.clone(), false, false),
    ];
    let plan = build_plan(
        wallet.clone(),
        PositionAction::repay(40).unwrap(),
        vec![
            instruction(
                InstructionKind::ComputeBudget,
                COMPUTE_BUDGET_PROGRAM,
                Vec::new(),
                vec![2, 0, 0, 0],
            ),
            instruction(
                InstructionKind::RefreshReserve,
                KLEND_PROGRAM,
                metas.clone(),
                vec![2, 218, 138, 235, 79, 201, 25, 102],
            ),
            instruction(
                InstructionKind::RepayV2,
                KLEND_PROGRAM,
                vec![
                    meta(wallet_account, true, true),
                    meta(reserve.clone(), false, true),
                ],
                vec![1],
            ),
        ],
    );
    let outcome = CompilePositionTask::new().compile(&CompilePositionInput::Position(
        plan.clone(),
        FIXED_BLOCKHASH.to_string(),
    ));
    let execution = outcome.into_position_result().unwrap();
    let message = execution.message();
    let decoded = DecodeMessageTask::new()
        .decode_message(&DecodeRequest {
            bytes: message.bytes().to_vec(),
            lookup_tables: Vec::new(),
        })
        .into_result()
        .unwrap();
    assert_eq!(decoded.instructions.len(), 3);
    let refresh = &decoded.instructions[1];
    assert_eq!(refresh.program_id.as_str(), KLEND_PROGRAM);
    assert_eq!(
        refresh.accounts,
        metas
            .iter()
            .map(|meta| meta.address().clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(refresh.accounts[0], reserve);
    assert_eq!(refresh.accounts[5], feed);
    assert!(decoded.loaded_readonly.is_empty());
    // Recompile through the checked plan identity: same instructions and
    // message digest on a second compile (deterministic frozen message).
    let again = CompilePositionTask::new()
        .compile(&CompilePositionInput::Position(
            plan.clone(),
            FIXED_BLOCKHASH.to_string(),
        ))
        .into_position_result()
        .unwrap();
    assert_eq!(again.message_digest(), execution.message_digest());
    assert_eq!(again.message().bytes(), message.bytes());
}

const FARMS_PROGRAM_FOR_T44: &str = "FarmsPZpWu9i7Kky8tPN37rs2TpmMrAZrC7S7vJa91Hr";

fn t44_farm_plan(action: PositionAction, configured: bool) -> PositionPlan {
    let wallet = WalletAddress::from_bytes([7u8; 32]);
    let wallet_account = wallet_id(&wallet);
    let obligation = addr(2);
    let market = addr(11);
    let reserve = addr(3);
    let deposit_a = addr(21);
    let deposit_b = addr(22);
    let farm_user = addr(40);
    let farm_state = addr(41);
    let farms_program = AccountId::new(FARMS_PROGRAM_FOR_T44);
    let (main_kind, mut accounts) = match action {
        PositionAction::Deposit(_) => {
            let mut metas = vec![
                meta(wallet_account.clone(), true, true),
                meta(obligation.clone(), false, true),
                meta(market.clone(), false, false),
                meta(addr(12), false, false),
                meta(reserve.clone(), false, true),
                meta(addr(13), false, false),
                meta(addr(14), false, true),
                meta(addr(15), false, true),
                meta(addr(16), false, true),
                meta(addr(17), false, true),
                meta(AccountId::new(KLEND_PROGRAM), false, false),
                meta(addr(18), false, false),
                meta(addr(19), false, false),
                meta(
                    AccountId::new("Sysvar1nstructions1111111111111111111111111"),
                    false,
                    false,
                ),
            ];
            metas.push(if configured {
                meta(farm_user.clone(), false, true)
            } else {
                meta(AccountId::new(KLEND_PROGRAM), false, false)
            });
            metas.push(if configured {
                meta(farm_state.clone(), false, true)
            } else {
                meta(AccountId::new(KLEND_PROGRAM), false, false)
            });
            metas.push(meta(farms_program.clone(), false, false));
            (InstructionKind::DepositCollateralV2, metas)
        }
        PositionAction::Withdraw(_) => {
            let mut metas = vec![
                meta(wallet_account.clone(), true, true),
                meta(obligation.clone(), false, true),
                meta(market.clone(), false, false),
                meta(addr(12), false, false),
                meta(reserve.clone(), false, true),
                meta(addr(13), false, false),
                meta(addr(14), false, true),
                meta(addr(15), false, true),
                meta(addr(16), false, true),
                meta(addr(17), false, true),
                meta(AccountId::new(KLEND_PROGRAM), false, false),
                meta(addr(18), false, false),
                meta(addr(19), false, false),
                meta(
                    AccountId::new("Sysvar1nstructions1111111111111111111111111"),
                    false,
                    false,
                ),
            ];
            metas.push(if configured {
                meta(farm_user.clone(), false, true)
            } else {
                meta(AccountId::new(KLEND_PROGRAM), false, false)
            });
            metas.push(if configured {
                meta(farm_state.clone(), false, true)
            } else {
                meta(AccountId::new(KLEND_PROGRAM), false, false)
            });
            metas.push(meta(farms_program.clone(), false, false));
            (InstructionKind::WithdrawCollateralV2, metas)
        }
        PositionAction::Repay(_) => {
            let mut metas = vec![
                meta(wallet_account.clone(), true, false),
                meta(obligation.clone(), false, true),
                meta(market.clone(), false, false),
                meta(reserve.clone(), false, true),
                meta(addr(13), false, false),
                meta(addr(14), false, true),
                meta(addr(17), false, true),
                meta(addr(18), false, false),
                meta(
                    AccountId::new("Sysvar1nstructions1111111111111111111111111"),
                    false,
                    false,
                ),
                meta(AccountId::new(KLEND_PROGRAM), false, false),
                meta(AccountId::new(KLEND_PROGRAM), false, false),
                meta(addr(12), false, false),
                meta(farms_program.clone(), false, false),
            ];
            metas.push(meta(deposit_a.clone(), false, true));
            metas.push(meta(deposit_b.clone(), false, true));
            (InstructionKind::RepayV2, metas)
        }
        PositionAction::Borrow(_) => {
            let mut metas = vec![
                meta(wallet_account.clone(), true, false),
                meta(obligation.clone(), false, true),
                meta(market.clone(), false, false),
                meta(addr(12), false, false),
                meta(reserve.clone(), false, true),
                meta(addr(13), false, false),
                meta(addr(14), false, true),
                meta(addr(15), false, true),
                meta(addr(17), false, true),
                meta(AccountId::new(KLEND_PROGRAM), false, false),
                meta(addr(18), false, false),
                meta(
                    AccountId::new("Sysvar1nstructions1111111111111111111111111"),
                    false,
                    false,
                ),
                meta(AccountId::new(KLEND_PROGRAM), false, false),
                meta(AccountId::new(KLEND_PROGRAM), false, false),
                meta(farms_program.clone(), false, false),
            ];
            metas.push(meta(deposit_a.clone(), false, true));
            metas.push(meta(deposit_b.clone(), false, true));
            (InstructionKind::BorrowV2, metas)
        }
    };
    let main_data = vec![1, 2, 3, 4, 5, 6, 7, 8];
    let _ = &mut accounts;
    let instructions = vec![
        instruction(
            InstructionKind::ComputeBudget,
            COMPUTE_BUDGET_PROGRAM,
            Vec::new(),
            vec![2, 0, 0, 0],
        ),
        instruction(
            InstructionKind::RefreshReserve,
            KLEND_PROGRAM,
            vec![
                meta(reserve.clone(), false, true),
                meta(market, false, false),
                meta(AccountId::new(KLEND_PROGRAM), false, false),
                meta(AccountId::new(KLEND_PROGRAM), false, false),
                meta(AccountId::new(KLEND_PROGRAM), false, false),
                meta(addr(20), false, false),
            ],
            vec![2, 218, 138, 235, 79, 201, 25, 102],
        ),
        instruction(main_kind, KLEND_PROGRAM, accounts, main_data),
    ];
    build_plan(wallet, action, instructions)
}

fn t44_static_flags(decoded: &DecodedMessage) -> Vec<(AccountId, bool, bool)> {
    let required = usize::from(decoded.num_required_signatures);
    let readonly_signed = usize::from(decoded.num_readonly_signed_accounts);
    let readonly_unsigned = usize::from(decoded.num_readonly_unsigned_accounts);
    let total = decoded.account_keys.len();
    decoded
        .account_keys
        .iter()
        .enumerate()
        .map(|(index, key)| {
            let signer = index < required;
            let writable = if signer {
                index < required - readonly_signed
            } else {
                index < total - readonly_unsigned
            };
            (key.clone(), writable, signer)
        })
        .collect()
}

#[test]
fn t44_v2_farm_slots_roundtrip_through_v0_codec() {
    let message_decoder = DecodeMessageTask::new();
    let transaction_decoder = DecodeTransactionTask::new();
    let compiler = CompilePositionTask::new();
    for action in [
        PositionAction::deposit(100).unwrap(),
        PositionAction::withdraw_collateral(50).unwrap(),
        PositionAction::repay(40).unwrap(),
        PositionAction::borrow(100).unwrap(),
    ] {
        let configured = matches!(
            action,
            PositionAction::Deposit(_) | PositionAction::Withdraw(_)
        );
        for farm_configured in if configured {
            vec![false, true]
        } else {
            vec![false]
        } {
            let plan = t44_farm_plan(action, farm_configured);
            let outcome = compiler.compile(&CompilePositionInput::Position(
                plan.clone(),
                FIXED_BLOCKHASH.to_string(),
            ));
            assert_eq!(outcome.result_class, CompileResultClass::Compiled);
            let execution = outcome.into_position_result().unwrap();
            let decoded = message_decoder
                .decode_message(&DecodeRequest {
                    bytes: execution.message().bytes().to_vec(),
                    lookup_tables: Vec::new(),
                })
                .into_result()
                .unwrap();
            assert_eq!(decoded.version, MessageVersion::V0);
            assert_eq!(decoded.num_required_signatures, 1);
            assert_eq!(decoded.required_signers, vec![wallet_id(plan.wallet())]);
            assert_eq!(decoded.instructions.len(), plan.instructions().len());
            let flags = t44_static_flags(&decoded);
            let mut signer_set = std::collections::BTreeSet::new();
            for (key, _, signer) in &flags {
                if *signer {
                    signer_set.insert(key.clone());
                }
            }
            assert_eq!(signer_set.len(), 1);
            assert!(signer_set.contains(&wallet_id(plan.wallet())));
            for (decoded_instruction, planned) in
                decoded.instructions.iter().zip(plan.instructions())
            {
                assert_eq!(decoded_instruction.program_id, *planned.program_id());
                assert_eq!(decoded_instruction.data, planned.data());
                assert_eq!(
                    decoded_instruction.accounts,
                    planned
                        .accounts()
                        .iter()
                        .map(|account| account.address().clone())
                        .collect::<Vec<_>>()
                );
                for planned_meta in planned.accounts() {
                    let (_, writable, signer) = flags
                        .iter()
                        .find(|(key, _, _)| key == planned_meta.address())
                        .expect("planned account in static keys");
                    let expected_writable = planned_meta.is_writable()
                        || planned_meta.address() == &wallet_id(plan.wallet());
                    assert_eq!(*writable, expected_writable);
                    assert_eq!(*signer, planned_meta.is_signer());
                }
            }
            let main = decoded.instructions.last().unwrap();
            let main_planned = plan.instructions().last().unwrap();
            assert_eq!(main.data, main_planned.data());
            match action {
                PositionAction::Deposit(_) | PositionAction::Withdraw(_) => {
                    assert_eq!(main.accounts.len(), 17);
                    let user = &main.accounts[14];
                    let farm = &main.accounts[15];
                    let farms_program = &main.accounts[16];
                    let (_, user_w, user_s) = flags.iter().find(|(k, _, _)| k == user).unwrap();
                    let (_, farm_w, farm_s) = flags.iter().find(|(k, _, _)| k == farm).unwrap();
                    let (_, prog_w, prog_s) =
                        flags.iter().find(|(k, _, _)| k == farms_program).unwrap();
                    assert_eq!(farms_program.as_str(), FARMS_PROGRAM_FOR_T44);
                    assert!(!*prog_w && !*prog_s);
                    if farm_configured {
                        assert_eq!(user, &addr(40));
                        assert_eq!(farm, &addr(41));
                        assert!(*user_w && !*user_s);
                        assert!(*farm_w && !*farm_s);
                    } else {
                        assert_eq!(user.as_str(), KLEND_PROGRAM);
                        assert_eq!(farm.as_str(), KLEND_PROGRAM);
                        assert!(!*user_w && !*user_s);
                        assert!(!*farm_w && !*farm_s);
                    }
                }
                PositionAction::Repay(_) => {
                    assert_eq!(main.accounts.len(), 15);
                    for index in [9, 10] {
                        assert_eq!(main.accounts[index].as_str(), KLEND_PROGRAM);
                    }
                    assert_eq!(main.accounts[12].as_str(), FARMS_PROGRAM_FOR_T44);
                    for index in [9, 10, 11, 12] {
                        let (_, writable, signer) = flags
                            .iter()
                            .find(|(k, _, _)| k == &main.accounts[index])
                            .unwrap();
                        assert!(!*writable && !*signer);
                    }
                    assert_eq!(main.accounts[13], addr(21));
                    assert_eq!(main.accounts[14], addr(22));
                }
                PositionAction::Borrow(_) => {
                    assert_eq!(main.accounts.len(), 17);
                    assert_eq!(main.accounts[14].as_str(), FARMS_PROGRAM_FOR_T44);
                    for index in [12, 13] {
                        assert_eq!(main.accounts[index].as_str(), KLEND_PROGRAM);
                        let (_, writable, signer) = flags
                            .iter()
                            .find(|(k, _, _)| k == &main.accounts[index])
                            .unwrap();
                        assert!(!*writable && !*signer);
                    }
                    assert_eq!(main.accounts[15], addr(21));
                    assert_eq!(main.accounts[16], addr(22));
                }
            }
        }
    }

    // Exact 1232-byte accepted / 1233-byte rejected boundary with configured
    // farm accounts present in the real V2 instruction shape.
    let wallet = WalletAddress::from_bytes([7u8; 32]);
    let wallet_account = wallet_id(&wallet);
    let base_instruction_metas = t44_farm_plan(PositionAction::deposit(100).unwrap(), true)
        .instructions()
        .last()
        .unwrap()
        .accounts()
        .to_vec();
    let make_plan = |data_len: usize| {
        build_plan(
            wallet.clone(),
            PositionAction::deposit(100).unwrap(),
            vec![instruction(
                InstructionKind::DepositCollateralV2,
                KLEND_PROGRAM,
                base_instruction_metas.clone(),
                vec![0u8; data_len],
            )],
        )
    };
    let mut exact_len = None;
    for data_len in 0..800usize {
        let outcome = compiler.compile(&CompilePositionInput::Position(
            make_plan(data_len),
            ZERO_BLOCKHASH.to_string(),
        ));
        if outcome.result_class == CompileResultClass::Compiled {
            let execution = outcome.into_position_result().unwrap();
            if 1 + 64 + execution.message().bytes().len() == 1232 {
                exact_len = Some(data_len);
                break;
            }
        }
    }
    let exact_len = exact_len.expect("exact 1232-byte farm plan boundary");
    let exact = compiler.compile(&CompilePositionInput::Position(
        make_plan(exact_len),
        ZERO_BLOCKHASH.to_string(),
    ));
    assert_eq!(exact.result_class, CompileResultClass::Compiled);
    let exact_execution = exact.into_position_result().unwrap();
    let exact_message = exact_execution.message();
    assert_eq!(1 + 64 + exact_message.bytes().len(), 1232);
    let too_large = compiler.compile(&CompilePositionInput::Position(
        make_plan(exact_len + 1),
        ZERO_BLOCKHASH.to_string(),
    ));
    assert_eq!(too_large.result_class, CompileResultClass::TooLarge);
    assert_eq!(too_large.error, Some(TransactionError::TransactionTooLarge));
    let mut envelope = vec![1u8];
    envelope.extend_from_slice(&[0u8; 64]);
    envelope.extend_from_slice(exact_message.bytes());
    assert_eq!(envelope.len(), 1232);
    let mut oversized = envelope.clone();
    oversized.push(0);
    assert_eq!(oversized.len(), 1233);
    let too_large_decode =
        transaction_decoder.decode_transaction(&DecodeTransactionInput::Bytes(DecodeRequest {
            bytes: oversized,
            lookup_tables: Vec::new(),
        }));
    assert_eq!(
        too_large_decode.result_class,
        DecodeTransactionResultClass::TooLarge
    );
    assert_eq!(
        too_large_decode.error,
        Some(TransactionError::TransactionTooLarge)
    );
    assert_eq!(wallet_account, wallet_id(&wallet));
}
