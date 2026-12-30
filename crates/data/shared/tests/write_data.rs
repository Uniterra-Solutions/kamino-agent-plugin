//! Data-layer contract tests for write intent, plan, report and signer
//! protocol shapes: named constructors, redacted rejections, serde roundtrip
//! and absence of secret fields.

use uniclaviger_data::shapes::{
    AccountId, ExactDecimal, FormatVersion, MintId, Network, SafeErrorCode, Slot, Timestamp,
    WalletAddress,
};
use uniclaviger_data::signer::{
    SIGNER_PROTOCOL_VERSION, SignMessageRequest, SignatureScheme, SignedMessage, SignerIdentity,
    SignerProvider, SignerRequest, SignerResponse, SignerState,
};
use uniclaviger_data::write::*;

const WALLET: &str = "Cv4Yf4u7ZnrRRYhCWmKSrVypvnGA3XkF5qdpKg19zo9r";
const MARKET: &str = "7u3HeHxYDLhnCoErrtycNokbQYbWGzLs6JSDqGAv5PfF";
const OBLIGATION: &str = "FWNcAvZnAqR8LAjv7YSjKtRq9MYieuNvxXMseLZRqFNh";
const RESERVE: &str = "D6q6wuQSrifKr7Gtpidn136xtGXcq2schZx0wuxJp7pw";
const LIQUIDITY_MINT: &str = "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v";

fn wallet() -> WalletAddress {
    WalletAddress::parse(WALLET).unwrap()
}

fn intent() -> WriteIntent {
    WriteIntent::new(
        WriteOperation::DepositCollateral,
        Network::MainnetBeta,
        wallet(),
        AccountId::new(MARKET),
        AccountId::new(OBLIGATION),
        ObligationResolution::UseExisting {
            address: AccountId::new(OBLIGATION),
        },
        AccountId::new(RESERVE),
        MintId(LIQUIDITY_MINT.to_string()),
        AmountSpec::LiquidityBaseUnits(100),
        FeeBound::new(5_000).unwrap(),
        RentBound::new(10_000_000).unwrap(),
        QuoteBounds::new(900, 1_000).unwrap(),
        PolicyVersion(1),
        "nonce".to_string(),
    )
    .unwrap()
}

#[test]
fn write_enums_and_amount_constructors_reject_invalid_input_safely() {
    assert_eq!(WriteOperation::ALL.len(), 2);
    assert_eq!(
        WriteOperation::DepositCollateral.as_str(),
        "deposit-collateral"
    );
    assert_eq!(
        WriteOperation::WithdrawCollateral.as_str(),
        "withdraw-collateral"
    );
    assert_eq!(
        WriteCommand::for_operation(WriteOperation::WithdrawCollateral).as_str(),
        "withdraw-collateral"
    );

    let zero = AmountSpec::liquidity_base_units(0).unwrap_err();
    assert_eq!(zero.code, SafeErrorCode::InvalidInput);
    assert!(!zero.message.contains('0'));
    assert!(AmountSpec::collateral_base_units(0).is_err());
    assert_eq!(AmountSpec::all_collateral(), AmountSpec::AllCollateral);
    assert_eq!(AmountSpec::LiquidityBaseUnits(7).base_units(), Some(7));
    assert_eq!(AmountSpec::AllCollateral.base_units(), None);

    let pda = "PDA-should-not-echo";
    let bad = ObligationResolution::create_new(AccountId::new(pda), 1, 0, false).unwrap_err();
    assert!(!bad.message.contains(pda));
    assert!(ObligationResolution::create_new(AccountId::new(pda), 0, 1, false).is_err());
    let created = ObligationResolution::create_new_vanilla(AccountId::new("pda"), true).unwrap();
    assert!(matches!(
        created,
        ObligationResolution::CreateNew {
            tag: 0,
            id: 0,
            create_user_metadata: true,
            ..
        }
    ));

    let target =
        WriteTarget::klend_obligation(AccountId::new(MARKET), AccountId::new(OBLIGATION)).unwrap();
    let json = serde_json::to_string(&target).unwrap();
    let decoded: WriteTarget = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, target);

    let reserve_target =
        WriteTarget::klend_reserve(AccountId::new(RESERVE), MintId(LIQUIDITY_MINT.to_string()))
            .unwrap();
    assert!(matches!(reserve_target, WriteTarget::KlendReserve { .. }));
    assert!(WriteTarget::klend_obligation(AccountId::new(""), AccountId::new("x")).is_err());
}

#[test]
fn validated_public_keys_digests_and_signatures_roundtrip() {
    let signer = SignerPublicKey::from_bytes([4u8; 32]);
    let parsed = SignerPublicKey::parse(signer.as_str()).unwrap();
    assert_eq!(parsed, signer);
    assert_eq!(parsed.bytes(), [4u8; 32]);
    let secret_like = "[1,2,3,4,5]";
    let error = SignerPublicKey::parse(secret_like).unwrap_err();
    assert_eq!(error.code, SafeErrorCode::InvalidInput);
    assert!(!error.message.contains(secret_like));

    let socket = SignerSocketPath::parse("/tmp/private/signer.sock").unwrap();
    assert_eq!(socket.as_str(), "/tmp/private/signer.sock");
    let relative = SignerSocketPath::parse("relative.sock").unwrap_err();
    assert!(!relative.message.contains("relative.sock"));

    let digest = MessageDigest::parse_hex(&"ab".repeat(32)).unwrap();
    assert_eq!(digest.to_hex(), "ab".repeat(32));
    assert_eq!(
        MessageDigest::parse_hex("not-hex").unwrap_err().code,
        SafeErrorCode::InvalidInput
    );
    let confirmation = ConfirmationDigest::from_bytes([9u8; 32]);
    let json = serde_json::to_string(&confirmation).unwrap();
    let roundtrip: ConfirmationDigest = serde_json::from_str(&json).unwrap();
    assert_eq!(roundtrip, confirmation);

    let signature = SignatureBytes::from_bytes([7u8; 64]);
    let parsed_signature = SignatureBytes::parse_base58(&signature.to_base58()).unwrap();
    assert_eq!(parsed_signature, signature);
    assert_eq!(
        SignatureBytes::parse_hex(&signature.to_hex()).unwrap(),
        signature
    );
    assert!(SignatureBytes::parse_hex("bad").is_err());

    let message = UnsignedMessage::new(vec![1, 2, 3]).unwrap();
    assert_eq!(message.len(), 3);
    assert!(!message.is_empty());
    assert!(UnsignedMessage::new(Vec::new()).is_err());
    assert!(UnsignedMessage::new(vec![0u8; MAX_UNSIGNED_MESSAGE_BYTES + 1]).is_err());

    let signed = SignedTransaction::new(vec![1; 32], signature, digest).unwrap();
    assert_eq!(signed.signature(), signature);
    assert_eq!(signed.message_digest(), digest);
    assert!(SignedTransaction::new(vec![0; MAX_TRANSACTION_BYTES + 1], signature, digest).is_err());
}

#[test]
fn snapshots_quotes_plans_and_report_construct_and_roundtrip() {
    let deposit_snapshot = ObligationDepositSnapshot::new(AccountId::new(RESERVE), 55);
    let borrow_snapshot = ObligationBorrowSnapshot::new(AccountId::new("borrow-reserve"), 10);
    let obligation = ObligationSnapshot::new(
        AccountId::new(OBLIGATION),
        AccountId::new(MARKET),
        wallet(),
        Slot(42),
        vec![deposit_snapshot],
        vec![borrow_snapshot],
        None,
        false,
    );
    assert_eq!(obligation.slot(), Slot(42));
    assert_eq!(obligation.deposits().len(), 1);
    assert!(!obligation.farm_stake_active());

    let reserve = ReserveSnapshot::new(
        AccountId::new(RESERVE),
        AccountId::new(MARKET),
        MintId(LIQUIDITY_MINT.to_string()),
        MintId("collateral-mint".to_string()),
        6,
        6,
        10_000,
        10_000,
        9_500,
        100,
        Some(1_000_000),
        None,
        1,
        false,
        false,
        false,
        Slot(42),
    );
    assert_eq!(reserve.freely_available_liquidity(), 9_500);
    assert_eq!(reserve.deposit_limit(), Some(1_000_000));
    let reserve_json = serde_json::to_string(&reserve).unwrap();
    assert_eq!(
        serde_json::from_str::<ReserveSnapshot>(&reserve_json).unwrap(),
        reserve
    );

    let quote = CollateralQuote::deposit(100, 99, 198, 6, 6, 900, 1_000).unwrap();
    assert!(CollateralQuote::deposit(100, 101, 198, 6, 6, 900, 1_000).is_err());
    assert!(CollateralQuote::deposit(0, 0, 1, 6, 6, 0, 1).is_err());
    let withdraw_quote = CollateralQuote::withdraw(
        50,
        90,
        6,
        6,
        80,
        100,
        Some(ExactDecimal::parse("0.25").unwrap()),
        None,
        true,
    )
    .unwrap();
    assert!(matches!(
        withdraw_quote,
        CollateralQuote::Withdraw {
            closes_obligation: true,
            ..
        }
    ));
    assert!(QuoteBounds::new(10, 5).is_err());
    assert!(RentEstimate::new(1, 0, Slot(1)).is_err());
    assert!(FeeBound::new(0).is_err());
    assert!(RentBound::new(0).is_err());

    let meta = AccountMetaPlan::new(AccountId::new(OBLIGATION), true, true).unwrap();
    assert!(meta.is_signer());
    let instruction = InstructionPlan::new(
        InstructionKind::DepositCollateralV2,
        AccountId::new("KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD"),
        vec![meta],
        vec![0u8; 8],
    )
    .unwrap();
    assert_eq!(instruction.kind().as_str(), "DepositCollateralV2");
    let plan = TransactionPlan::new(
        vec![instruction],
        1_000_000,
        Vec::new(),
        quote.clone(),
        ObligationResolution::UseExisting {
            address: AccountId::new(OBLIGATION),
        },
        FeeBound::new(5_000).unwrap(),
        vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()],
        false,
    )
    .unwrap();
    let plan_json = serde_json::to_string(&plan).unwrap();
    assert_eq!(
        serde_json::from_str::<TransactionPlan>(&plan_json).unwrap(),
        plan
    );
    assert!(
        TransactionPlan::new(
            Vec::new(),
            0,
            Vec::new(),
            quote.clone(),
            ObligationResolution::UseExisting {
                address: AccountId::new(OBLIGATION),
            },
            FeeBound::new(5_000).unwrap(),
            Vec::new(),
            false,
        )
        .is_err()
    );

    let digest = ConfirmationDigest::from_bytes([1u8; 32]);
    let signer = SignerPublicKey::from_bytes([2u8; 32]);
    let preview = Preview::new(
        intent(),
        quote.clone(),
        vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()],
        Some(10_000_000),
        vec![InstructionKind::ComputeBudget],
        vec!["IrreversibleTransaction".to_string()],
        digest,
        signer.clone(),
        Some(Slot(42)),
    )
    .unwrap();
    assert_eq!(preview.total_rent_lamports(), 2_000_000);
    assert_eq!(preview.confirmation_digest(), &digest);

    let report = WriteReport::new(
        WriteCommand::DepositCollateral,
        WriteOperation::DepositCollateral,
        Network::MainnetBeta,
        wallet(),
        Some(signer),
        AccountId::new(MARKET),
        Some(AccountId::new(OBLIGATION)),
        AccountId::new(RESERVE),
        MintId(LIQUIDITY_MINT.to_string()),
        6,
        6,
        AmountSpec::LiquidityBaseUnits(100),
        Some(quote),
        WriteObligationAction::created(AccountId::new("new-pda"), 0, 0, true, 3_000_000).unwrap(),
        Some(AccountId::new("new-pda")),
        true,
        vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()],
        3_000_000,
        Some(5_000),
        Some(digest),
        1,
        WriteStatus::Confirmed,
        Some(SignatureBytes::from_bytes([3u8; 64])),
        Some(Slot(43)),
        Some(Timestamp::from_millis(1_700_000_000_000)),
        None,
        vec!["ObligationWillBeCreated".to_string()],
        vec![WriteIssue::new(
            WriteErrorCode::ObligationClosed,
            "obligation closed",
            "refresh preview",
        )],
        Some("none".to_string()),
        None,
    );
    assert_eq!(
        report.schema_version(),
        &FormatVersion::new(WRITE_OUTPUT_SCHEMA_VERSION)
    );
    assert_eq!(
        report.obligation_action().clone(),
        WriteObligationAction::created(AccountId::new("new-pda"), 0, 0, true, 3_000_000,).unwrap()
    );
    assert_eq!(
        report.created_obligation(),
        Some(&AccountId::new("new-pda"))
    );
    assert!(report.created_user_metadata());
    assert_eq!(report.total_rent_lamports(), 3_000_000);
    let report_json = serde_json::to_string(&report).unwrap();
    let report_value: serde_json::Value = serde_json::from_str(&report_json).unwrap();
    assert_eq!(report_value["schema_version"], WRITE_OUTPUT_SCHEMA_VERSION);
    assert_eq!(report_value["status"], "confirmed");
    assert_eq!(
        serde_json::from_str::<WriteReport>(&report_json).unwrap(),
        report
    );
    assert!(WriteObligationAction::created(AccountId::new("pda"), 1, 0, false, 0).is_err());
    assert!(
        WriteIssue::new(WriteErrorCode::SimulationFailed, "failed", "retry").code()
            == WriteErrorCode::SimulationFailed
    );
    assert_eq!(
        WriteErrorCode::SignerProviderUnsupported.as_str(),
        "SignerProviderUnsupported"
    );
    assert_eq!(
        WriteErrorCode::HardwareSignerUnavailable.as_str(),
        "HardwareSignerUnavailable"
    );
    assert!(
        SimulationOutcome::passed(None)
            != SimulationOutcome::failed(WriteErrorCode::SimulationFailed, Some(1))
    );
}

#[test]
fn signer_protocol_identity_and_requests_roundtrip_without_secrets() {
    let signer = SignerPublicKey::from_bytes([5u8; 32]);
    let identity = SignerIdentity::new(
        SIGNER_PROTOCOL_VERSION,
        SignatureScheme::Ed25519,
        signer.clone(),
        vec![Network::MainnetBeta],
        SignerProvider::OpenSsl,
        SignerState::Locked,
    )
    .unwrap();
    assert_eq!(identity.provider().as_str(), "openssl");
    let json = serde_json::to_string(&identity).unwrap();
    assert!(json.contains("\"openssl\""));
    assert_eq!(
        serde_json::from_str::<SignerIdentity>(&json).unwrap(),
        identity
    );

    let hardware = SignerIdentity::new(
        SIGNER_PROTOCOL_VERSION,
        SignatureScheme::Ed25519,
        signer.clone(),
        vec![Network::MainnetBeta],
        SignerProvider::Hardware,
        SignerState::Locked,
    )
    .unwrap();
    let json = serde_json::to_string(&hardware).unwrap();
    assert!(json.contains("\"hardware\""));
    assert_eq!(hardware.provider().as_str(), "hardware");
    assert!(
        SignerIdentity::new(
            0,
            SignatureScheme::Ed25519,
            signer.clone(),
            vec![Network::MainnetBeta],
            SignerProvider::OpenSsl,
            SignerState::Locked,
        )
        .is_err()
    );

    let message = vec![1u8, 2, 3, 4];
    let digest = MessageDigest::from_bytes([8u8; 32]);
    let request = SignMessageRequest::new(
        uniclaviger_data::shapes::RequestId("req-1".to_string()),
        message.clone(),
        digest,
        Network::MainnetBeta,
        "deposit-collateral",
    )
    .unwrap();
    assert_eq!(request.message_bytes(), message.as_slice());
    assert_eq!(request.message_digest(), digest);
    let json = serde_json::to_string(&request).unwrap();
    assert!(!json.to_ascii_lowercase().contains("passphrase"));
    assert!(!json.to_ascii_lowercase().contains("private"));
    assert_eq!(
        serde_json::from_str::<SignMessageRequest>(&json).unwrap(),
        request
    );
    assert!(
        SignMessageRequest::new(
            uniclaviger_data::shapes::RequestId("req-1".to_string()),
            Vec::new(),
            digest,
            Network::MainnetBeta,
            "x",
        )
        .is_err()
    );
    assert!(
        SignMessageRequest::new(
            uniclaviger_data::shapes::RequestId("req-1".to_string()),
            message.clone(),
            digest,
            Network::Devnet,
            "x",
        )
        .is_err()
    );

    let signature = SignatureBytes::from_bytes([6u8; 64]);
    let signed = SignedMessage::new(
        uniclaviger_data::shapes::RequestId("req-1".to_string()),
        signature,
        signer.clone(),
    )
    .unwrap();
    assert_eq!(signed.signer_public_key(), &signer);
    let request_enum = SignerRequest::SignMessage(request);
    let response_enum = SignerResponse::Signed(signed);
    assert!(matches!(request_enum, SignerRequest::SignMessage(_)));
    assert!(matches!(response_enum, SignerResponse::Signed(_)));
    assert!(matches!(
        SignerRequest::GetIdentity,
        SignerRequest::GetIdentity
    ));
    assert!(
        SignerResponse::Error(WriteErrorCode::SignerLocked)
            == SignerResponse::Error(WriteErrorCode::SignerLocked)
    );
    let config = uniclaviger_data::signer::SignerConnectionConfig::new(
        SignerSocketPath::parse("/tmp/signer.sock").unwrap(),
        MAX_SIGNER_FRAME_BYTES as u32,
    )
    .unwrap();
    assert_eq!(config.max_frame_bytes(), MAX_SIGNER_FRAME_BYTES as u32);
    assert!(
        uniclaviger_data::signer::SignerConnectionConfig::new(
            SignerSocketPath::parse("/tmp/signer.sock").unwrap(),
            0,
        )
        .is_err()
    );
}

#[test]
fn checked_write_shapes_reject_forged_deserialization() {
    let mut value = serde_json::to_value(AmountSpec::liquidity_base_units(1).unwrap()).unwrap();
    value["liquidity_base_units"] = serde_json::json!(0);
    assert!(serde_json::from_value::<AmountSpec>(value).is_err());
    assert_eq!(
        serde_json::from_str::<AmountSpec>("\"all_collateral\"").unwrap(),
        AmountSpec::AllCollateral
    );

    let target =
        WriteTarget::klend_obligation(AccountId::new(MARKET), AccountId::new(OBLIGATION)).unwrap();
    let mut value = serde_json::to_value(&target).unwrap();
    value["klend_obligation"]["market"] = serde_json::json!("");
    assert!(serde_json::from_value::<WriteTarget>(value).is_err());

    let resolution = ObligationResolution::use_existing(AccountId::new(OBLIGATION)).unwrap();
    let mut value = serde_json::to_value(&resolution).unwrap();
    value["use_existing"]["address"] = serde_json::json!("");
    assert!(serde_json::from_value::<ObligationResolution>(value).is_err());
    let created = ObligationResolution::create_new_vanilla(AccountId::new("pda"), true).unwrap();
    let mut value = serde_json::to_value(&created).unwrap();
    value["create_new"]["tag"] = serde_json::json!(1);
    assert!(serde_json::from_value::<ObligationResolution>(value).is_err());

    let bounds = QuoteBounds::new(900, 1_000).unwrap();
    let mut value = serde_json::to_value(&bounds).unwrap();
    value["min_liquidity"] = serde_json::json!(1_001);
    assert!(serde_json::from_value::<QuoteBounds>(value).is_err());

    let quote = CollateralQuote::deposit(100, 99, 198, 6, 6, 900, 1_000).unwrap();
    let mut value = serde_json::to_value(&quote).unwrap();
    value["deposit"]["requested_liquidity"] = serde_json::json!(0);
    assert!(serde_json::from_value::<CollateralQuote>(value).is_err());
    let withdraw_quote =
        CollateralQuote::withdraw(50, 90, 6, 6, 80, 100, None, None, true).unwrap();
    let mut value = serde_json::to_value(&withdraw_quote).unwrap();
    value["withdraw"]["collateral"] = serde_json::json!(0);
    assert!(serde_json::from_value::<CollateralQuote>(value).is_err());

    let rent = RentEstimate::new(2_000, 3_344, Slot(42)).unwrap();
    let mut value = serde_json::to_value(&rent).unwrap();
    value["bytes"] = serde_json::json!(0);
    assert!(serde_json::from_value::<RentEstimate>(value).is_err());

    let mut value = serde_json::to_value(FeeBound::new(5_000).unwrap()).unwrap();
    value["max_lamports"] = serde_json::json!(0);
    assert!(serde_json::from_value::<FeeBound>(value).is_err());
    let mut value = serde_json::to_value(RentBound::new(10_000_000).unwrap()).unwrap();
    value["max_lamports"] = serde_json::json!(0);
    assert!(serde_json::from_value::<RentBound>(value).is_err());

    let mut value = serde_json::to_value(intent()).unwrap();
    value["network"] = serde_json::json!("devnet");
    assert!(serde_json::from_value::<WriteIntent>(value).is_err());
    let mut value = serde_json::to_value(intent()).unwrap();
    value["confirmation_nonce"] = serde_json::json!("");
    assert!(serde_json::from_value::<WriteIntent>(value).is_err());
    let mut value = serde_json::to_value(intent()).unwrap();
    value["market"] = serde_json::json!("");
    assert!(serde_json::from_value::<WriteIntent>(value).is_err());

    let message = UnsignedMessage::new(vec![1, 2, 3]).unwrap();
    let mut value = serde_json::to_value(&message).unwrap();
    value["bytes"] = serde_json::json!([]);
    assert!(serde_json::from_value::<UnsignedMessage>(value).is_err());
    let mut value = serde_json::to_value(&message).unwrap();
    value["bytes"] = serde_json::json!(vec![0u8; MAX_UNSIGNED_MESSAGE_BYTES + 1]);
    assert!(serde_json::from_value::<UnsignedMessage>(value).is_err());

    let digest = MessageDigest::from_bytes([8u8; 32]);
    let signature = SignatureBytes::from_bytes([7u8; 64]);
    let signed = SignedTransaction::new(vec![1u8; 32], signature, digest).unwrap();
    let mut value = serde_json::to_value(&signed).unwrap();
    value["bytes"] = serde_json::json!([]);
    assert!(serde_json::from_value::<SignedTransaction>(value).is_err());

    let meta = AccountMetaPlan::new(AccountId::new(OBLIGATION), true, true).unwrap();
    let mut value = serde_json::to_value(&meta).unwrap();
    value["address"] = serde_json::json!("");
    assert!(serde_json::from_value::<AccountMetaPlan>(value).is_err());
    let instruction = InstructionPlan::new(
        InstructionKind::ComputeBudget,
        AccountId::new(MARKET),
        vec![meta],
        vec![0u8; 8],
    )
    .unwrap();
    let mut value = serde_json::to_value(&instruction).unwrap();
    value["program_id"] = serde_json::json!("");
    assert!(serde_json::from_value::<InstructionPlan>(value).is_err());

    let plan = TransactionPlan::new(
        vec![instruction],
        1_000_000,
        Vec::new(),
        quote,
        resolution,
        FeeBound::new(5_000).unwrap(),
        vec![rent],
        false,
    )
    .unwrap();
    let mut value = serde_json::to_value(&plan).unwrap();
    value["instructions"] = serde_json::json!([]);
    assert!(serde_json::from_value::<TransactionPlan>(value).is_err());
    let mut value = serde_json::to_value(&plan).unwrap();
    value["compute_unit_limit"] = serde_json::json!(0);
    assert!(serde_json::from_value::<TransactionPlan>(value).is_err());

    let action =
        WriteObligationAction::created(AccountId::new("new-pda"), 0, 0, true, 3_000_000).unwrap();
    let mut value = serde_json::to_value(&action).unwrap();
    value["created"]["tag"] = serde_json::json!(1);
    assert!(serde_json::from_value::<WriteObligationAction>(value).is_err());

    let report = WriteReport::new(
        WriteCommand::DepositCollateral,
        WriteOperation::DepositCollateral,
        Network::MainnetBeta,
        wallet(),
        None,
        AccountId::new(MARKET),
        Some(AccountId::new(OBLIGATION)),
        AccountId::new(RESERVE),
        MintId(LIQUIDITY_MINT.to_string()),
        6,
        6,
        AmountSpec::LiquidityBaseUnits(100),
        None,
        WriteObligationAction::existing(AccountId::new(OBLIGATION)).unwrap(),
        None,
        false,
        Vec::new(),
        0,
        None,
        None,
        0,
        WriteStatus::Preview,
        None,
        None,
        None,
        None,
        Vec::new(),
        Vec::new(),
        None,
        None,
    );
    let mut value = serde_json::to_value(&report).unwrap();
    value["schema_version"] = serde_json::json!("tx-output/v2");
    assert!(serde_json::from_value::<WriteReport>(value).is_err());

    let quote = CollateralQuote::deposit(100, 99, 198, 6, 6, 900, 1_000).unwrap();
    let preview = Preview::new(
        intent(),
        quote,
        vec![RentEstimate::new(2_000, 3_344, Slot(42)).unwrap()],
        Some(10_000_000),
        vec![InstructionKind::ComputeBudget],
        vec!["IrreversibleTransaction".to_string()],
        ConfirmationDigest::from_bytes([1u8; 32]),
        SignerPublicKey::from_bytes([2u8; 32]),
        Some(Slot(42)),
    )
    .unwrap();
    let mut value = serde_json::to_value(&preview).unwrap();
    value["total_rent_lamports"] = serde_json::json!(2_000_001);
    assert!(serde_json::from_value::<Preview>(value).is_err());
    let mut value = serde_json::to_value(&preview).unwrap();
    value["obligation_resolution"] =
        serde_json::to_value(ObligationResolution::use_existing(AccountId::new(MARKET)).unwrap())
            .unwrap();
    assert!(serde_json::from_value::<Preview>(value).is_err());
}
