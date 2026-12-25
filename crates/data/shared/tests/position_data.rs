//! Contract tests for the frozen v2 position-management data shapes: legal and
//! illegal domains, units, exact decimal boundaries, constructor-backed
//! deserialization and preserved v1 compatibility.

use kamino_agent_data::position::*;
use kamino_agent_data::shapes::{
    AccountId, ExactDecimal, FormatVersion, MintId, Network, Revision, Scope, Slot, Timestamp,
    WalletAddress,
};
use kamino_agent_data::write::*;
use kamino_agent_kernel::{BoundaryData, FieldVisibility, validate_data};

const KLEND_PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";
const COMPUTE_BUDGET_PROGRAM: &str = "ComputeBudget111111111111111111111111111111";

fn addr(byte: u8) -> AccountId {
    AccountId::new(WalletAddress::from_bytes([byte; 32]).to_string())
}

fn wallet() -> WalletAddress {
    WalletAddress::from_bytes([7u8; 32])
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

fn fees_with_rent(rent: u64) -> PositionFeeBreakdown {
    PositionFeeBreakdown::new(Some(5_000), rent, 0, 0, 0, 0).unwrap()
}

fn borrow_fees(rent: u64, origination: u64, protocol: u64, referral: u64) -> PositionFeeBreakdown {
    PositionFeeBreakdown::new(Some(5_000), rent, origination, protocol, referral, 0).unwrap()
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

fn deposit_quote(rent: u64) -> PositionQuote {
    PositionQuote::Deposit(
        PositionDepositQuote::new(
            100,
            99,
            198,
            6,
            6,
            bounds(),
            target(0, "0", Some(1_000)),
            target(198, "0", Some(901)),
            fees_with_rent(rent),
        )
        .unwrap(),
    )
}

fn repay_quote(rent: u64) -> PositionQuote {
    PositionQuote::Repay(
        PositionRepayQuote::new(
            40,
            ExactDecimal::parse("40").unwrap(),
            40,
            0,
            QuoteBounds::new(40, 40).unwrap(),
            target(198, "100", Some(1_000)),
            target(198, "60", Some(960)),
            PositionFeeBreakdown::new(Some(5_000), rent, 0, 0, 0, 0).unwrap(),
        )
        .unwrap(),
    )
}

fn borrow_quote(rent: u64) -> PositionQuote {
    PositionQuote::Borrow(
        PositionBorrowQuote::new(
            100,
            103,
            QuoteBounds::new(100, 100).unwrap(),
            target(198, "0", Some(1_000)),
            target(198, "103", Some(1_100)),
            borrow_fees(rent, 3, 2, 1),
        )
        .unwrap(),
    )
}

fn withdraw_quote(rent: u64) -> PositionQuote {
    PositionQuote::Withdraw(
        PositionWithdrawQuote::new(
            WithdrawAmount::Collateral(CollateralN::new(50).unwrap()),
            50,
            90,
            6,
            6,
            QuoteBounds::new(80, 100).unwrap(),
            target(198, "0", Some(1_000)),
            target(148, "0", Some(1_090)),
            fees_with_rent(rent),
            false,
        )
        .unwrap(),
    )
}

fn deposit_plan() -> PositionPlan {
    let rent = vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()];
    PositionPlan::new(
        scope(),
        wallet(),
        wallet(),
        wallet(),
        addr(1),
        Some(addr(2)),
        addr(3),
        mint(),
        PositionAction::deposit(100).unwrap(),
        ObligationResolution::use_existing(addr(2)).unwrap(),
        vec![
            instruction(
                InstructionKind::ComputeBudget,
                COMPUTE_BUDGET_PROGRAM,
                Vec::new(),
                vec![2, 0, 0, 0],
            ),
            instruction(
                InstructionKind::DepositCollateralV2,
                KLEND_PROGRAM,
                vec![meta(wallet_to_account(), true, true)],
                vec![1, 2, 3],
            ),
        ],
        400_000,
        rent,
        false,
        deposit_quote(2_000_000),
        risk(),
        policy(),
    )
    .unwrap()
}

fn wallet_to_account() -> AccountId {
    AccountId::new(wallet().as_str())
}

fn repay_plan() -> PositionPlan {
    PositionPlan::new(
        scope(),
        wallet(),
        wallet(),
        wallet(),
        addr(1),
        Some(addr(2)),
        addr(3),
        mint(),
        PositionAction::repay(40).unwrap(),
        ObligationResolution::use_existing(addr(2)).unwrap(),
        vec![instruction(
            InstructionKind::RepayV2,
            KLEND_PROGRAM,
            vec![meta(wallet_to_account(), true, true)],
            vec![1, 2, 3],
        )],
        400_000,
        Vec::new(),
        false,
        repay_quote(0),
        risk(),
        policy(),
    )
    .unwrap()
}

fn borrow_plan() -> PositionPlan {
    PositionPlan::new(
        scope(),
        wallet(),
        wallet(),
        wallet(),
        addr(1),
        Some(addr(2)),
        addr(3),
        mint(),
        PositionAction::borrow(100).unwrap(),
        ObligationResolution::use_existing(addr(2)).unwrap(),
        vec![instruction(
            InstructionKind::BorrowV2,
            KLEND_PROGRAM,
            vec![meta(wallet_to_account(), true, true)],
            vec![1, 2, 3],
        )],
        400_000,
        Vec::new(),
        false,
        borrow_quote(0),
        risk(),
        policy(),
    )
    .unwrap()
}

fn withdraw_plan() -> PositionPlan {
    PositionPlan::new(
        scope(),
        wallet(),
        wallet(),
        wallet(),
        addr(1),
        Some(addr(2)),
        addr(3),
        mint(),
        PositionAction::withdraw_collateral(50).unwrap(),
        ObligationResolution::use_existing(addr(2)).unwrap(),
        vec![instruction(
            InstructionKind::WithdrawCollateralV2,
            KLEND_PROGRAM,
            vec![meta(wallet_to_account(), true, true)],
            vec![1, 2, 3],
        )],
        400_000,
        Vec::new(),
        false,
        withdraw_quote(0),
        risk(),
        policy(),
    )
    .unwrap()
}

fn request(action: PositionAction, mode: PositionMode) -> PositionRequest {
    PositionRequest::new(
        scope(),
        Some(wallet()),
        addr(1),
        Some(addr(2)),
        addr(3),
        action,
        mode,
    )
    .unwrap()
}

fn snapshot() -> PositionSnapshot {
    let evidence = PositionCompletenessEvidence::new(
        AccountId::new(KLEND_PROGRAM),
        Slot(40),
        1,
        2,
        true,
        true,
    )
    .unwrap();
    let chain = PositionChainContext::new(
        Network::MainnetBeta,
        addr(8),
        Slot(42),
        Some(100),
        Some(Timestamp::from_millis(1_700_000_000_000)),
        Timestamp::from_millis(1_700_000_000_100),
    )
    .unwrap();
    PositionSnapshot::new(
        scope(),
        chain,
        evidence,
        wallet(),
        addr(1),
        Some(addr(2)),
        addr(3),
        vec![
            PositionAccountSnapshot::new(addr(2), addr(1), 5_000, vec![1, 2, 3]).unwrap(),
            PositionAccountSnapshot::new(addr(3), addr(1), 7_000, vec![4, 5]).unwrap(),
        ],
    )
    .unwrap()
}

fn receipt() -> SimulationReceipt {
    let message = UnsignedMessage::new(vec![0x80, 1, 2, 3, 4]).unwrap();
    let digest = MessageDigest::from_bytes([1u8; 32]);
    let diff = SimulatedAccountDiff::new(addr(3), addr(1), 7_000, 7_100, vec![1], vec![2]).unwrap();
    SimulationReceipt::new(
        message,
        digest,
        Slot(42),
        SimulationOutcome::passed(Some(120_000)),
        vec![diff],
    )
    .unwrap()
}

fn preview_record() -> PreviewRecord {
    PreviewRecord::new(
        ConfirmationDigest::from_bytes([2u8; 32]),
        br#"{"schemaVersion":"position-plan/v2"}"#.to_vec(),
        "nonce_01-AbC",
        Timestamp::from_millis(1_000),
        Timestamp::from_millis(301_000),
        Revision::INITIAL,
        PreviewState::Available,
    )
    .unwrap()
}

fn report_status_simulate() -> PositionReport {
    let rent = vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()];
    PositionReport::new(
        PolicyVersion(POSITION_POLICY_VERSION),
        PositionMode::Simulate,
        PositionStatus::Simulated,
        Some(false),
        None,
        wallet(),
        wallet(),
        addr(1),
        Some(addr(2)),
        PositionAction::deposit(100).unwrap(),
        addr(3),
        mint(),
        vec![meta(wallet_to_account(), true, true)],
        Some(deposit_quote(2_000_000)),
        Some(fees_with_rent(2_000_000)),
        rent,
        Some(risk()),
        Some(receipt()),
        vec!["DepositRoundsDown".to_string()],
        Some(ConfirmationDigest::from_bytes([3u8; 32])),
        Some(Timestamp::from_millis(1_700_000_300_000)),
        None,
        Some("Confirm with the digest to execute.".to_string()),
        vec![PositionFieldReason::new("obligationAction", "existing").unwrap()],
    )
    .unwrap()
}

fn confirmed_report() -> PositionReport {
    let digest = ConfirmationDigest::from_bytes([4u8; 32]);
    PositionReport::new(
        PolicyVersion(POSITION_POLICY_VERSION),
        PositionMode::Execute(digest),
        PositionStatus::Confirmed,
        Some(true),
        Some(SignatureBytes::from_bytes([5u8; 64])),
        wallet(),
        wallet(),
        addr(1),
        Some(addr(2)),
        PositionAction::deposit(100).unwrap(),
        addr(3),
        mint(),
        vec![meta(wallet_to_account(), true, true)],
        Some(deposit_quote(2_000_000)),
        Some(fees_with_rent(2_000_000)),
        vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()],
        Some(risk()),
        Some(receipt()),
        Vec::new(),
        Some(digest),
        Some(Timestamp::from_millis(1_700_000_300_000)),
        None,
        Some("Record the confirmed result.".to_string()),
        Vec::new(),
    )
    .unwrap()
}

fn assert_valid_shape<T: BoundaryData>() {
    assert_eq!(validate_data(&T::DATA_SPEC), Ok(()));
}

#[test]
fn legacy_v1_vocabulary_and_new_instruction_kinds_are_preserved_and_synced() {
    assert_eq!(WRITE_OUTPUT_SCHEMA_VERSION, "tx-output/v1");
    assert_eq!(
        WriteOperation::ALL,
        &[
            WriteOperation::DepositCollateral,
            WriteOperation::WithdrawCollateral
        ]
    );
    assert_eq!(
        WriteOperation::DepositCollateral.as_str(),
        "deposit-collateral"
    );
    assert_eq!(
        WriteOperation::WithdrawCollateral.as_str(),
        "withdraw-collateral"
    );

    let kinds = [
        InstructionKind::ComputeBudget,
        InstructionKind::InitUserMetadata,
        InstructionKind::InitObligation,
        InstructionKind::CreateAssociatedTokenAccount,
        InstructionKind::RefreshReserve,
        InstructionKind::RefreshObligation,
        InstructionKind::DepositCollateralV2,
        InstructionKind::WithdrawCollateralV2,
        InstructionKind::RepayV2,
        InstructionKind::BorrowV2,
    ];
    let names: std::collections::BTreeSet<_> = kinds.iter().map(|kind| kind.as_str()).collect();
    assert_eq!(names.len(), kinds.len());
    assert_eq!(InstructionKind::RepayV2.as_str(), "RepayV2");
    assert_eq!(InstructionKind::BorrowV2.as_str(), "BorrowV2");
    for kind in kinds {
        let json = serde_json::to_string(&kind).unwrap();
        let decoded: InstructionKind = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, kind);
        assert_eq!(decoded.as_str(), kind.as_str());
    }
    assert_eq!(
        WriteErrorCode::from_code_str("SimulationFailed"),
        Some(WriteErrorCode::SimulationFailed)
    );
    assert_eq!(WriteErrorCode::from_code_str("NoSuchCode"), None);
}

#[test]
fn every_position_shape_is_declared_with_private_invariants() {
    assert_valid_shape::<LiquidityN>();
    assert_valid_shape::<CollateralN>();
    assert_valid_shape::<LiquidityCap>();
    assert_valid_shape::<NetLiquidityN>();
    assert_valid_shape::<WithdrawAmount>();
    assert_valid_shape::<PositionAction>();
    assert_valid_shape::<PositionMode>();
    assert_valid_shape::<PositionCommand>();
    assert_valid_shape::<PositionUnit>();
    assert_valid_shape::<PositionAmount>();
    assert_valid_shape::<PositionRequest>();
    assert_valid_shape::<PositionChainContext>();
    assert_valid_shape::<PositionCompletenessEvidence>();
    assert_valid_shape::<PositionAccountSnapshot>();
    assert_valid_shape::<PositionSnapshot>();
    assert_valid_shape::<RiskRatioReason>();
    assert_valid_shape::<PositionRiskValues>();
    assert_valid_shape::<PositionRisk>();
    assert_valid_shape::<PositionTargetView>();
    assert_valid_shape::<PositionFeeBreakdown>();
    assert_valid_shape::<PositionDepositQuote>();
    assert_valid_shape::<PositionWithdrawQuote>();
    assert_valid_shape::<PositionRepayQuote>();
    assert_valid_shape::<PositionBorrowQuote>();
    assert_valid_shape::<PositionQuote>();
    assert_valid_shape::<PositionPolicy>();
    assert_valid_shape::<PositionPlan>();
    assert_valid_shape::<SimulatedAccountDiff>();
    assert_valid_shape::<SimulationReceipt>();
    assert_valid_shape::<PreviewState>();
    assert_valid_shape::<PreviewRecord>();
    assert_valid_shape::<PositionStage>();
    assert_valid_shape::<PositionError>();
    assert_valid_shape::<PositionFieldReason>();
    assert_valid_shape::<PositionExecution>();
    assert_valid_shape::<PositionStatus>();
    assert_valid_shape::<PositionReport>();

    for shape in [
        PositionRequest::DATA_SPEC,
        PositionSnapshot::DATA_SPEC,
        PositionPlan::DATA_SPEC,
        PositionPreviewSpec::PREVIEW,
        PositionReport::DATA_SPEC,
        PositionAmount::DATA_SPEC,
        LiquidityN::DATA_SPEC,
    ] {
        assert!(
            shape
                .fields
                .iter()
                .all(|field| field.visibility == FieldVisibility::Private),
            "{} exposes a public field",
            shape.name
        );
    }
}

struct PositionPreviewSpec;
impl PositionPreviewSpec {
    const PREVIEW: kamino_agent_kernel::DataSpec = PreviewRecord::DATA_SPEC;
}

#[test]
fn amount_domains_exact_strings_units_and_max_are_enforced() {
    for value in [1, 9_007_199_254_740_993, MAX_POSITION_AMOUNT] {
        let liquidity = LiquidityN::new(value).unwrap();
        assert_eq!(liquidity.get(), value);
        assert_eq!(liquidity.to_string(), value.to_string());
        let json = serde_json::to_string(&liquidity).unwrap();
        assert_eq!(json, format!("\"{value}\""));
        assert_eq!(
            serde_json::from_str::<LiquidityN>(&json).unwrap(),
            liquidity
        );
        assert!(CollateralN::new(value).is_ok());
        assert!(LiquidityCap::new(value).is_ok());
        assert!(NetLiquidityN::new(value).is_ok());
    }
    for value in [0, u64::MAX] {
        assert!(LiquidityN::new(value).is_err());
        assert!(CollateralN::new(value).is_err());
        assert!(LiquidityCap::new(value).is_err());
        assert!(NetLiquidityN::new(value).is_err());
    }
    for bad in [
        "0",
        "-1",
        "+1",
        "1.0",
        "1e3",
        " 1",
        "1 ",
        "01",
        "18446744073709551615",
        "18446744073709551616",
        "",
        "abc",
    ] {
        assert!(LiquidityN::parse_decimal(bad).is_err(), "{bad}");
        let quoted = serde_json::to_string(bad).unwrap();
        assert!(
            serde_json::from_str::<LiquidityN>(&quoted).is_err(),
            "{bad}"
        );
    }
    assert!(serde_json::from_str::<LiquidityN>("1").is_err());

    assert!(PositionAction::deposit(0).is_err());
    assert!(PositionAction::deposit(u64::MAX).is_err());
    assert!(PositionAction::withdraw_collateral(0).is_err());
    assert!(PositionAction::withdraw_collateral(u64::MAX).is_err());
    assert!(PositionAction::repay(0).is_err());
    assert!(PositionAction::repay(u64::MAX).is_err());
    assert!(PositionAction::borrow(0).is_err());
    assert!(PositionAction::borrow(u64::MAX).is_err());
    assert_eq!(
        PositionAction::withdraw_all().command(),
        PositionCommand::WithdrawCollateral
    );
    assert_eq!(PositionAction::withdraw_all().is_withdraw_all(), true);
    assert_eq!(
        PositionAction::deposit(9_007_199_254_740_993)
            .unwrap()
            .to_amount_spec(),
        AmountSpec::LiquidityBaseUnits(9_007_199_254_740_993)
    );

    let action_json = serde_json::to_string(&PositionAction::deposit(100).unwrap()).unwrap();
    let action: PositionAction = serde_json::from_str(&action_json).unwrap();
    assert_eq!(action, PositionAction::deposit(100).unwrap());
    assert!(serde_json::from_str::<PositionAction>(r#"{"deposit":"0"}"#).is_err());
    assert!(
        serde_json::from_str::<PositionAction>(r#"{"deposit":"18446744073709551615"}"#).is_err()
    );
    assert!(serde_json::from_str::<PositionAction>(r#"{"deposit":100}"#).is_err());
    let all: PositionAction = serde_json::from_str(r#"{"withdraw":"all"}"#).unwrap();
    assert!(all.is_withdraw_all());
    let collateral: PositionAction =
        serde_json::from_str(r#"{"withdraw":{"collateral":"50"}}"#).unwrap();
    assert_eq!(collateral.collateral_base_units(), Some(50));

    for spec in [
        AmountSpec::LiquidityBaseUnits(9_007_199_254_740_993),
        AmountSpec::CollateralBaseUnits(1),
        AmountSpec::AllCollateral,
    ] {
        let amount = PositionAmount::from_spec(spec).unwrap();
        assert_eq!(amount.spec(), spec);
        let json = serde_json::to_string(&amount).unwrap();
        assert_eq!(
            serde_json::from_str::<PositionAmount>(&json).unwrap(),
            amount
        );
    }
    assert!(PositionAmount::from_spec(AmountSpec::LiquidityBaseUnits(0)).is_err());
    assert!(PositionAmount::from_spec(AmountSpec::LiquidityBaseUnits(u64::MAX)).is_err());
    assert_eq!(
        serde_json::to_value(
            PositionAmount::from_spec(AmountSpec::LiquidityBaseUnits(9_007_199_254_740_993))
                .unwrap()
        )
        .unwrap(),
        serde_json::json!({"unit":"liquidity-base-units","value":"9007199254740993"})
    );
    assert!(
        serde_json::from_str::<PositionAmount>(r#"{"unit":"liquidity-base-units","value":100}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<PositionAmount>(r#"{"unit":"liquidity-base-units","value":"0"}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<PositionAmount>(r#"{"unit":"all-collateral","value":"50"}"#)
            .is_err()
    );
    assert!(
        serde_json::from_str::<PositionAmount>(r#"{"unit":"collateral-base-units","value":null}"#)
            .is_err()
    );
}

#[test]
fn request_modes_versions_and_digest_case_are_frozen() {
    let digest_lower = ConfirmationDigest::parse_hex(&"ab".repeat(32)).unwrap();
    let digest_upper = ConfirmationDigest::parse_hex(&"AB".repeat(32)).unwrap();
    assert_eq!(digest_lower, digest_upper);
    assert_eq!(digest_lower.to_hex(), "ab".repeat(32));

    let simulate = request(
        PositionAction::deposit(100).unwrap(),
        PositionMode::Simulate,
    );
    assert_eq!(
        simulate.schema_version(),
        &FormatVersion::new(POSITION_REQUEST_VERSION)
    );
    assert_eq!(simulate.mode(), PositionMode::Simulate);
    assert!(!simulate.mode().is_execute());
    let json = serde_json::to_string(&simulate).unwrap();
    assert_eq!(
        serde_json::from_str::<PositionRequest>(&json).unwrap(),
        simulate
    );

    let execute = request(
        PositionAction::withdraw_collateral(50).unwrap(),
        PositionMode::Execute(digest_upper),
    );
    let execute_json = serde_json::to_string(&execute).unwrap();
    assert!(execute_json.contains("\"execute\""));
    assert_eq!(
        serde_json::from_str::<PositionRequest>(&execute_json).unwrap(),
        execute
    );
    assert_eq!(execute.mode().confirmation_digest(), Some(digest_lower));
    assert_eq!(execute.mode().as_str(), "execute");

    assert!(
        PositionRequest::new(
            Scope::new("cfg", Network::Devnet),
            Some(wallet()),
            addr(1),
            None,
            addr(3),
            PositionAction::deposit(1).unwrap(),
            PositionMode::Simulate,
        )
        .is_err()
    );
    assert!(
        PositionRequest::new(
            Scope::new("", Network::MainnetBeta),
            Some(wallet()),
            addr(1),
            None,
            addr(3),
            PositionAction::deposit(1).unwrap(),
            PositionMode::Simulate,
        )
        .is_err()
    );
    assert!(
        PositionRequest::new(
            scope(),
            Some(wallet()),
            AccountId::new("not-an-address"),
            None,
            addr(3),
            PositionAction::deposit(1).unwrap(),
            PositionMode::Simulate,
        )
        .is_err()
    );
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["schemaVersion"] = serde_json::json!("position-request/v1");
    assert!(serde_json::from_value::<PositionRequest>(value).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&execute_json).unwrap();
    value["mode"] = serde_json::json!({"execute":"not-hex"});
    assert!(serde_json::from_value::<PositionRequest>(value).is_err());

    let request_no_wallet = PositionRequest::new(
        scope(),
        None,
        addr(1),
        None,
        addr(3),
        PositionAction::repay(40).unwrap(),
        PositionMode::Simulate,
    )
    .unwrap();
    assert!(request_no_wallet.wallet().is_none());
    assert!(request_no_wallet.obligation().is_none());
}

#[test]
fn snapshot_requires_complete_consistent_evidence_and_rebuilds_on_deserialize() {
    let snap = snapshot();
    assert_eq!(
        snap.schema_version(),
        &FormatVersion::new(POSITION_SNAPSHOT_VERSION)
    );
    let json = serde_json::to_string(&snap).unwrap();
    assert!(json.contains("\"schemaVersion\":\"position-snapshot/v2\""));
    assert_eq!(
        serde_json::from_str::<PositionSnapshot>(&json).unwrap(),
        snap
    );

    assert!(PositionCompletenessEvidence::new(addr(1), Slot(1), 1, 2, false, true).is_err());
    assert!(PositionCompletenessEvidence::new(addr(1), Slot(1), 1, 2, true, false).is_err());
    assert!(PositionCompletenessEvidence::new(addr(1), Slot(1), 0, 2, true, true).is_err());
    assert!(PositionCompletenessEvidence::new(addr(1), Slot(1), 1, 0, true, true).is_err());
    assert!(
        PositionChainContext::new(
            Network::MainnetBeta,
            addr(8),
            Slot(1),
            None,
            None,
            Timestamp::from_millis(-1),
        )
        .is_err()
    );
    assert!(
        PositionChainContext::new(
            Network::Devnet,
            addr(8),
            Slot(1),
            None,
            None,
            Timestamp::from_millis(0),
        )
        .is_err()
    );
    assert!(PositionAccountSnapshot::new(AccountId::new("bad"), addr(1), 0, Vec::new()).is_err());
    assert!(
        PositionAccountSnapshot::new(addr(1), addr(1), 0, vec![0u8; MAX_ACCOUNT_DATA_BYTES + 1],)
            .is_err()
    );
    assert!(PositionAccountSnapshot::new(addr(1), addr(1), 0, Vec::new()).is_ok());

    let evidence = snap.evidence().clone();
    let chain = snap.chain().clone();
    let accounts = snap.accounts().to_vec();
    assert!(
        PositionSnapshot::new(
            scope(),
            chain.clone(),
            evidence.clone(),
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(99),
            accounts.clone(),
        )
        .is_err()
    );
    assert!(
        PositionSnapshot::new(
            scope(),
            chain.clone(),
            evidence.clone(),
            wallet(),
            addr(1),
            Some(addr(99)),
            addr(3),
            accounts.clone(),
        )
        .is_err()
    );
    assert!(
        PositionSnapshot::new(
            scope(),
            chain.clone(),
            evidence.clone(),
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
            vec![
                accounts[0].clone(),
                accounts[0].clone(),
                accounts[1].clone()
            ],
        )
        .is_err()
    );
    let low_chain = PositionChainContext::new(
        Network::MainnetBeta,
        addr(8),
        Slot(39),
        None,
        None,
        Timestamp::from_millis(0),
    )
    .unwrap();
    assert!(
        PositionSnapshot::new(
            scope(),
            low_chain,
            evidence.clone(),
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
            accounts.clone(),
        )
        .is_err()
    );

    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["evidence"]["scanComplete"] = serde_json::json!(false);
    assert!(serde_json::from_value::<PositionSnapshot>(value).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["schemaVersion"] = serde_json::json!("position-snapshot/v1");
    assert!(serde_json::from_value::<PositionSnapshot>(value).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["accounts"][0]["address"] = serde_json::json!("bad");
    assert!(serde_json::from_value::<PositionSnapshot>(value).is_err());
}

#[test]
fn quotes_enforce_units_bounds_and_fee_splits_and_rebuild_on_deserialize() {
    for quote in [
        deposit_quote(0),
        withdraw_quote(0),
        repay_quote(0),
        borrow_quote(0),
    ] {
        let json = serde_json::to_string(&quote).unwrap();
        assert_eq!(serde_json::from_str::<PositionQuote>(&json).unwrap(), quote);
    }
    assert!(deposit_quote(0).matches_action(PositionAction::deposit(100).unwrap()));
    assert!(!deposit_quote(0).matches_action(PositionAction::repay(40).unwrap()));
    assert_eq!(repay_quote(0).fees().repayment_penalty_liquidity(), 0);

    assert!(PositionFeeBreakdown::new(Some(5_000), 0, 3, 2, 0, 0).is_err());
    assert!(PositionFeeBreakdown::new(Some(5_000), 0, u64::MAX, u64::MAX, 1, 0).is_err());
    assert!(PositionFeeBreakdown::new(Some(5_000), 0, 3, 2, 1, 0).is_ok());

    assert!(
        PositionDepositQuote::new(
            100,
            101,
            198,
            6,
            6,
            bounds(),
            target(0, "0", None),
            target(198, "0", None),
            fees_with_rent(0),
        )
        .is_err()
    );
    assert!(
        PositionDepositQuote::new(
            100,
            0,
            198,
            6,
            6,
            bounds(),
            target(0, "0", None),
            target(198, "0", None),
            fees_with_rent(0),
        )
        .is_err()
    );
    assert!(
        PositionDepositQuote::new(
            100,
            100,
            0,
            6,
            6,
            bounds(),
            target(0, "0", None),
            target(198, "0", None),
            fees_with_rent(0),
        )
        .is_err()
    );
    assert!(
        PositionDepositQuote::new(
            100,
            100,
            198,
            6,
            6,
            bounds(),
            target(0, "0", None),
            target(198, "0", None),
            PositionFeeBreakdown::new(Some(5_000), 0, 1, 1, 0, 0).unwrap(),
        )
        .is_err()
    );
    assert!(
        PositionWithdrawQuote::new(
            WithdrawAmount::Collateral(CollateralN::new(50).unwrap()),
            49,
            90,
            6,
            6,
            bounds(),
            target(198, "0", None),
            target(148, "0", None),
            fees_with_rent(0),
            false,
        )
        .is_err()
    );
    assert!(
        PositionWithdrawQuote::new(
            WithdrawAmount::All,
            50,
            0,
            6,
            6,
            bounds(),
            target(198, "0", None),
            target(148, "0", None),
            fees_with_rent(0),
            true,
        )
        .is_err()
    );
    assert!(
        PositionRepayQuote::new(
            40,
            ExactDecimal::parse("40").unwrap(),
            41,
            0,
            QuoteBounds::new(40, 40).unwrap(),
            target(198, "100", None),
            target(198, "60", None),
            fees_with_rent(0),
        )
        .is_err()
    );
    assert!(
        PositionRepayQuote::new(
            40,
            ExactDecimal::parse("40").unwrap(),
            40,
            1,
            QuoteBounds::new(40, 40).unwrap(),
            target(198, "100", None),
            target(198, "60", None),
            PositionFeeBreakdown::new(Some(5_000), 0, 0, 0, 0, 0).unwrap(),
        )
        .is_err()
    );
    assert!(
        PositionRepayQuote::new(
            40,
            ExactDecimal::parse("-1").unwrap(),
            40,
            0,
            QuoteBounds::new(40, 40).unwrap(),
            target(198, "100", None),
            target(198, "60", None),
            fees_with_rent(0),
        )
        .is_err()
    );
    assert!(
        PositionBorrowQuote::new(
            100,
            104,
            QuoteBounds::new(100, 100).unwrap(),
            target(198, "0", None),
            target(198, "103", None),
            borrow_fees(0, 3, 2, 1),
        )
        .is_err()
    );
    assert!(
        PositionBorrowQuote::new(
            MAX_POSITION_AMOUNT,
            MAX_POSITION_AMOUNT,
            QuoteBounds::new(1, 1).unwrap(),
            target(198, "0", None),
            target(198, "1", None),
            borrow_fees(0, 1, 1, 0),
        )
        .is_err()
    );
    assert!(
        PositionBorrowQuote::new(
            100,
            104,
            QuoteBounds::new(100, 100).unwrap(),
            target(198, "0", None),
            target(198, "103", None),
            PositionFeeBreakdown::new(Some(5_000), 0, 3, 2, 1, 1).unwrap(),
        )
        .is_err()
    );

    let mut value: serde_json::Value =
        serde_json::from_str(&serde_json::to_string(&deposit_quote(0)).unwrap()).unwrap();
    value["Deposit"]["requestedLiquidity"] = serde_json::json!(0);
    assert!(serde_json::from_value::<PositionQuote>(value).is_err());
    let mut value: serde_json::Value =
        serde_json::from_str(&serde_json::to_string(&deposit_quote(0)).unwrap()).unwrap();
    value["Deposit"]["bounds"]["minLiquidity"] = serde_json::json!(101);
    assert!(serde_json::from_value::<PositionQuote>(value).is_err());
    let mut value: serde_json::Value =
        serde_json::from_str(&serde_json::to_string(&borrow_quote(0)).unwrap()).unwrap();
    value["Borrow"]["grossLiquidity"] = serde_json::json!(104);
    assert!(serde_json::from_value::<PositionQuote>(value).is_err());
}

#[test]
fn risk_requires_non_negative_exact_values_and_reason_consistency() {
    let values = risk_values();
    let json = serde_json::to_string(&values).unwrap();
    assert_eq!(
        serde_json::from_str::<PositionRiskValues>(&json).unwrap(),
        values
    );
    let risk = risk();
    let risk_json = serde_json::to_string(&risk).unwrap();
    assert_eq!(
        serde_json::from_str::<PositionRisk>(&risk_json).unwrap(),
        risk
    );

    let no_debt = PositionRiskValues::new(
        ExactDecimal::parse("0").unwrap(),
        ExactDecimal::parse("0").unwrap(),
        ExactDecimal::parse("0").unwrap(),
        ExactDecimal::parse("0").unwrap(),
        ExactDecimal::parse("0").unwrap(),
        ExactDecimal::parse("0").unwrap(),
        None,
        Some(RiskRatioReason::EmptyCollateral),
        None,
        None,
        Some(RiskRatioReason::NoDebt),
    )
    .unwrap();
    assert_eq!(no_debt.ltv(), None);
    assert_eq!(no_debt.raw_ltv(), None);
    assert_eq!(no_debt.health(), None);

    let base = |ltv, ltv_reason, raw, health, health_reason| {
        PositionRiskValues::new(
            ExactDecimal::parse("200").unwrap(),
            ExactDecimal::parse("50").unwrap(),
            ExactDecimal::parse("50").unwrap(),
            ExactDecimal::parse("150").unwrap(),
            ExactDecimal::parse("160").unwrap(),
            ExactDecimal::parse("100").unwrap(),
            ltv,
            ltv_reason,
            raw,
            health,
            health_reason,
        )
    };
    let some = ExactDecimal::parse("0.25").unwrap();
    assert!(
        base(
            Some(some.clone()),
            None,
            None,
            None,
            Some(RiskRatioReason::NoDebt)
        )
        .is_err()
    );
    assert!(
        base(
            Some(some.clone()),
            Some(RiskRatioReason::NoDebt),
            Some(some.clone()),
            None,
            Some(RiskRatioReason::NoDebt)
        )
        .is_err()
    );
    assert!(base(None, None, None, None, Some(RiskRatioReason::NoDebt)).is_err());
    assert!(
        base(
            Some(some.clone()),
            None,
            Some(some.clone()),
            Some(some.clone()),
            Some(RiskRatioReason::NoDebt)
        )
        .is_err()
    );
    assert!(
        base(
            None,
            Some(RiskRatioReason::NoDebt),
            None,
            Some(some.clone()),
            None
        )
        .is_ok()
    );
    assert!(
        base(
            Some(ExactDecimal::parse("-0.1").unwrap()),
            None,
            Some(some.clone()),
            Some(some.clone()),
            None,
        )
        .is_err()
    );
    assert!(
        base(
            Some(some.clone()),
            None,
            Some(some.clone()),
            Some(some),
            None,
        )
        .is_ok()
    );

    let mut negative: serde_json::Value = serde_json::from_str(&json).unwrap();
    negative["totalDepositValue"] = serde_json::json!("-1");
    assert!(serde_json::from_value::<PositionRiskValues>(negative).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["ltvReason"] = serde_json::json!("no_debt");
    assert!(serde_json::from_value::<PositionRiskValues>(value).is_err());
}

#[test]
fn plan_freezes_action_signer_instructions_rent_and_policy() {
    for plan in [deposit_plan(), withdraw_plan(), repay_plan(), borrow_plan()] {
        assert_eq!(
            plan.schema_version(),
            &FormatVersion::new(POSITION_PLAN_VERSION)
        );
        let json = serde_json::to_string(&plan).unwrap();
        assert_eq!(serde_json::from_str::<PositionPlan>(&json).unwrap(), plan);
    }
    let plan = deposit_plan();
    assert_eq!(plan.payer(), plan.wallet());
    assert_eq!(plan.signer(), plan.wallet());
    assert_eq!(plan.total_rent_lamports(), 2_000_000);
    assert_eq!(
        plan.policy().policy_version(),
        PolicyVersion(POSITION_POLICY_VERSION)
    );
    assert_eq!(plan.policy().preview_ttl_millis(), 300_000);
    assert_eq!(plan.policy().max_transaction_bytes(), 1_232);

    let rent = vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()];
    let instructions = plan.instructions().to_vec();
    assert!(
        PositionPlan::new(
            scope(),
            wallet(),
            WalletAddress::from_bytes([8u8; 32]),
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
            mint(),
            PositionAction::deposit(100).unwrap(),
            ObligationResolution::use_existing(addr(2)).unwrap(),
            instructions.clone(),
            400_000,
            rent.clone(),
            false,
            deposit_quote(2_000_000),
            risk(),
            policy(),
        )
        .is_err()
    );
    assert!(
        PositionPlan::new(
            scope(),
            wallet(),
            wallet(),
            WalletAddress::from_bytes([9u8; 32]),
            addr(1),
            Some(addr(2)),
            addr(3),
            mint(),
            PositionAction::deposit(100).unwrap(),
            ObligationResolution::use_existing(addr(2)).unwrap(),
            instructions.clone(),
            400_000,
            rent.clone(),
            false,
            deposit_quote(2_000_000),
            risk(),
            policy(),
        )
        .is_err()
    );
    assert!(
        PositionPlan::new(
            scope(),
            wallet(),
            wallet(),
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
            mint(),
            PositionAction::withdraw_collateral(50).unwrap(),
            ObligationResolution::use_existing(addr(2)).unwrap(),
            vec![instruction(
                InstructionKind::WithdrawCollateralV2,
                KLEND_PROGRAM,
                vec![meta(wallet_to_account(), true, true)],
                vec![1],
            )],
            400_000,
            Vec::new(),
            false,
            PositionQuote::Deposit(
                PositionDepositQuote::new(
                    50,
                    50,
                    50,
                    6,
                    6,
                    bounds(),
                    target(0, "0", None),
                    target(50, "0", None),
                    fees_with_rent(0),
                )
                .unwrap()
            ),
            risk(),
            policy(),
        )
        .is_err()
    );
    // CreateNew is only for deposit and requires matching init instructions.
    let new_resolution = ObligationResolution::create_new(addr(2), 0, 0, false).unwrap();
    let init_obligation = instruction(
        InstructionKind::InitObligation,
        KLEND_PROGRAM,
        vec![meta(wallet_to_account(), true, true)],
        vec![1],
    );
    assert!(
        PositionPlan::new(
            scope(),
            wallet(),
            wallet(),
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
            mint(),
            PositionAction::deposit(100).unwrap(),
            new_resolution.clone(),
            vec![instructions[1].clone()],
            400_000,
            rent.clone(),
            false,
            deposit_quote(2_000_000),
            risk(),
            policy(),
        )
        .is_err()
    );
    assert!(
        PositionPlan::new(
            scope(),
            wallet(),
            wallet(),
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
            mint(),
            PositionAction::deposit(100).unwrap(),
            new_resolution,
            vec![init_obligation.clone(), instructions[1].clone()],
            400_000,
            rent.clone(),
            false,
            deposit_quote(2_000_000),
            risk(),
            policy(),
        )
        .is_ok()
    );
    assert!(
        PositionPlan::new(
            scope(),
            wallet(),
            wallet(),
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
            mint(),
            PositionAction::withdraw_collateral(50).unwrap(),
            ObligationResolution::create_new(addr(2), 0, 0, false).unwrap(),
            vec![instruction(
                InstructionKind::WithdrawCollateralV2,
                KLEND_PROGRAM,
                vec![meta(wallet_to_account(), true, true)],
                vec![1],
            )],
            400_000,
            Vec::new(),
            false,
            withdraw_quote(0),
            risk(),
            policy(),
        )
        .is_err()
    );
    assert!(
        PositionPlan::new(
            scope(),
            wallet(),
            wallet(),
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
            mint(),
            PositionAction::deposit(100).unwrap(),
            ObligationResolution::use_existing(addr(2)).unwrap(),
            vec![instructions[0].clone()],
            400_000,
            rent.clone(),
            false,
            deposit_quote(2_000_000),
            risk(),
            policy(),
        )
        .is_err()
    );
    assert!(
        PositionPlan::new(
            scope(),
            wallet(),
            wallet(),
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
            mint(),
            PositionAction::deposit(100).unwrap(),
            ObligationResolution::use_existing(addr(2)).unwrap(),
            vec![init_obligation.clone(), instructions[1].clone()],
            400_000,
            rent.clone(),
            false,
            deposit_quote(2_000_000),
            risk(),
            policy(),
        )
        .is_err()
    );
    assert!(
        PositionPlan::new(
            scope(),
            wallet(),
            wallet(),
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
            mint(),
            PositionAction::deposit(100).unwrap(),
            ObligationResolution::use_existing(addr(2)).unwrap(),
            instructions.clone(),
            400_000,
            rent.clone(),
            false,
            repay_quote(2_000_000),
            risk(),
            policy(),
        )
        .is_err()
    );
    assert!(
        PositionPlan::new(
            scope(),
            wallet(),
            wallet(),
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
            mint(),
            PositionAction::deposit(100).unwrap(),
            ObligationResolution::use_existing(addr(2)).unwrap(),
            instructions.clone(),
            400_000,
            rent.clone(),
            false,
            deposit_quote(0),
            risk(),
            policy(),
        )
        .is_err()
    );
    assert!(
        PositionPlan::new(
            scope(),
            wallet(),
            wallet(),
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
            mint(),
            PositionAction::deposit(100).unwrap(),
            ObligationResolution::use_existing(addr(2)).unwrap(),
            instructions.clone(),
            400_000,
            vec![RentEstimate::new(10_000_001, 1, Slot(1)).unwrap()],
            false,
            deposit_quote(10_000_001),
            risk(),
            policy(),
        )
        .is_err()
    );
    let high_rent = PositionPolicy::new(
        FeeBound::new(5_000).unwrap(),
        RentBound::new(10_000_001).unwrap(),
    );
    assert!(high_rent.is_err());
    let high_fee = PositionPolicy::new(
        FeeBound::new(5_001).unwrap(),
        RentBound::new(10_000_000).unwrap(),
    );
    assert!(high_fee.is_err());
    assert!(FeeBound::new(0).is_err());
    assert!(RentBound::new(0).is_err());
    let policy_json: serde_json::Value =
        serde_json::from_str(&serde_json::to_string(&policy()).unwrap()).unwrap();
    assert_eq!(policy_json["policyVersion"], POSITION_POLICY_VERSION);
    let mut tampered = policy_json.clone();
    tampered["policyVersion"] = serde_json::json!(1);
    assert!(serde_json::from_value::<PositionPolicy>(tampered).is_err());
    let mut tampered = policy_json;
    tampered["previewTtlMillis"] = serde_json::json!(299_999);
    assert!(serde_json::from_value::<PositionPolicy>(tampered).is_err());

    let plan_json = serde_json::to_string(&plan).unwrap();
    let mut value: serde_json::Value = serde_json::from_str(&plan_json).unwrap();
    value["totalRentLamports"] = serde_json::json!(1);
    assert!(serde_json::from_value::<PositionPlan>(value).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&plan_json).unwrap();
    value["schemaVersion"] = serde_json::json!("position-plan/v1");
    assert!(serde_json::from_value::<PositionPlan>(value).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&plan_json).unwrap();
    value["instructions"] = serde_json::json!([]);
    assert!(serde_json::from_value::<PositionPlan>(value).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&plan_json).unwrap();
    value["signer"] = serde_json::json!(WalletAddress::from_bytes([1u8; 32]).to_string());
    assert!(serde_json::from_value::<PositionPlan>(value).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&plan_json).unwrap();
    value["instructions"][0]["program_id"] = serde_json::json!("bad");
    assert!(serde_json::from_value::<PositionPlan>(value).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&plan_json).unwrap();
    value["requiresAtaCreation"] = serde_json::json!(true);
    assert!(serde_json::from_value::<PositionPlan>(value).is_err());
}

#[test]
fn receipt_preview_record_and_execution_rebuild_checked_values() {
    let receipt = receipt();
    let json = serde_json::to_string(&receipt).unwrap();
    assert_eq!(
        serde_json::from_str::<SimulationReceipt>(&json).unwrap(),
        receipt
    );
    assert!(
        SimulationReceipt::new(
            receipt.message().clone(),
            receipt.message_digest(),
            receipt.slot(),
            receipt.outcome().clone(),
            vec![
                receipt.account_diffs()[0].clone(),
                receipt.account_diffs()[0].clone()
            ],
        )
        .is_err()
    );
    assert!(
        SimulatedAccountDiff::new(AccountId::new("bad"), addr(1), 0, 0, Vec::new(), Vec::new(),)
            .is_err()
    );
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["messageDigest"] = serde_json::json!("not-hex");
    assert!(serde_json::from_value::<SimulationReceipt>(value).is_err());

    let record = preview_record();
    assert_eq!(
        record.schema_version(),
        &FormatVersion::new(POSITION_PREVIEW_SCHEMA_VERSION)
    );
    let json = serde_json::to_string(&record).unwrap();
    assert_eq!(
        serde_json::from_str::<PreviewRecord>(&json).unwrap(),
        record
    );
    assert!(
        PreviewRecord::new(
            record.digest(),
            record.canonical_payload().to_vec(),
            record.nonce().to_string(),
            Timestamp::from_millis(1_000),
            Timestamp::from_millis(300_999),
            Revision::INITIAL,
            PreviewState::Available,
        )
        .is_err()
    );
    assert!(
        PreviewRecord::new(
            record.digest(),
            record.canonical_payload().to_vec(),
            record.nonce().to_string(),
            Timestamp::from_millis(1_000),
            Timestamp::from_millis(301_001),
            Revision::INITIAL,
            PreviewState::Available,
        )
        .is_err()
    );
    assert!(
        PreviewRecord::new(
            record.digest(),
            Vec::new(),
            record.nonce().to_string(),
            Timestamp::from_millis(1_000),
            Timestamp::from_millis(301_000),
            Revision::INITIAL,
            PreviewState::Available,
        )
        .is_err()
    );
    assert!(
        PreviewRecord::new(
            record.digest(),
            vec![0u8; MAX_PREVIEW_PAYLOAD_BYTES + 1],
            record.nonce().to_string(),
            Timestamp::from_millis(1_000),
            Timestamp::from_millis(301_000),
            Revision::INITIAL,
            PreviewState::Available,
        )
        .is_err()
    );
    assert!(
        PreviewRecord::new(
            record.digest(),
            record.canonical_payload().to_vec(),
            "bad nonce",
            Timestamp::from_millis(1_000),
            Timestamp::from_millis(301_000),
            Revision::INITIAL,
            PreviewState::Available,
        )
        .is_err()
    );
    assert!(
        PreviewRecord::new(
            record.digest(),
            record.canonical_payload().to_vec(),
            "nonce",
            Timestamp::from_millis(-1),
            Timestamp::from_millis(299_999),
            Revision::INITIAL,
            PreviewState::Available,
        )
        .is_err()
    );
    assert!(
        PreviewRecord::new(
            record.digest(),
            record.canonical_payload().to_vec(),
            "nonce",
            Timestamp::from_millis(i64::MAX - 10),
            Timestamp::from_millis(i64::MAX),
            Revision::INITIAL,
            PreviewState::Available,
        )
        .is_err()
    );
    for state in [
        PreviewState::Available,
        PreviewState::Claimed {
            claimed_at: Timestamp::from_millis(1_000),
        },
        PreviewState::SignedVerified {
            signature: SignatureBytes::from_bytes([3u8; 64]),
            signed_at: Timestamp::from_millis(1_001),
        },
        PreviewState::Frozen {
            signature: SignatureBytes::from_bytes([3u8; 64]),
            frozen_at: Timestamp::from_millis(1_002),
        },
        PreviewState::Submitted {
            signature: SignatureBytes::from_bytes([3u8; 64]),
            submitted_at: Timestamp::from_millis(1_003),
        },
        PreviewState::Confirmed {
            signature: SignatureBytes::from_bytes([3u8; 64]),
            slot: Slot(43),
            confirmed_at: Timestamp::from_millis(1_004),
        },
        PreviewState::Failed {
            signature: None,
            failed_at: Timestamp::from_millis(1_005),
        },
        PreviewState::Unknown {
            signature: Some(SignatureBytes::from_bytes([3u8; 64])),
            observed_at: Timestamp::from_millis(1_006),
        },
    ] {
        let state_json = serde_json::to_string(&state).unwrap();
        assert_eq!(
            serde_json::from_str::<PreviewState>(&state_json).unwrap(),
            state
        );
    }
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["expiresAt"] = serde_json::json!(301_001);
    assert!(serde_json::from_value::<PreviewRecord>(value).is_err());
    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value["schemaVersion"] = serde_json::json!("position-preview/v1");
    assert!(serde_json::from_value::<PreviewRecord>(value).is_err());

    let message = UnsignedMessage::new(vec![1, 2, 3]).unwrap();
    let digest = MessageDigest::from_bytes([6u8; 32]);
    let execution = PositionExecution::new(message.clone(), digest, None, Some(100)).unwrap();
    let execution_json = serde_json::to_string(&execution).unwrap();
    assert_eq!(
        serde_json::from_str::<PositionExecution>(&execution_json).unwrap(),
        execution
    );
    let signed =
        SignedTransaction::new(vec![1u8; 64], SignatureBytes::from_bytes([7u8; 64]), digest)
            .unwrap();
    let signed_execution =
        PositionExecution::new(message.clone(), digest, Some(signed), Some(100)).unwrap();
    assert!(signed_execution.signed_transaction().is_some());
    let wrong_digest = MessageDigest::from_bytes([9u8; 32]);
    let wrong_signed = SignedTransaction::new(
        vec![1u8; 64],
        SignatureBytes::from_bytes([7u8; 64]),
        wrong_digest,
    )
    .unwrap();
    assert!(
        PositionExecution::new(message, wrong_digest, Some(wrong_signed.clone()), None).is_ok()
    );
    assert!(
        PositionExecution::new(
            UnsignedMessage::new(vec![1, 2, 3]).unwrap(),
            digest,
            Some(
                SignedTransaction::new(
                    vec![1u8; 64],
                    SignatureBytes::from_bytes([7u8; 64]),
                    wrong_digest,
                )
                .unwrap()
            ),
            None,
        )
        .is_err()
    );
}

#[test]
fn errors_have_fixed_code_stage_retry_and_roundtrip() {
    let legacy = PositionError::from_write(WriteErrorCode::SimulationFailed);
    assert_eq!(legacy.code(), "SimulationFailed");
    assert_eq!(legacy.stage(), PositionStage::Simulate);
    assert!(legacy.retryable());
    assert_eq!(
        serde_json::to_string(&legacy).unwrap(),
        "\"SimulationFailed\""
    );
    assert_eq!(
        serde_json::from_str::<PositionError>("\"SimulationFailed\"").unwrap(),
        legacy
    );
    assert_eq!(legacy.to_string(), "SimulationFailed");

    let new_codes = [
        (
            PositionError::ExecutionDisabled,
            "ExecutionDisabled",
            PositionStage::Execute,
        ),
        (
            PositionError::InvalidRpcUrl,
            "InvalidRpcUrl",
            PositionStage::Read,
        ),
        (
            PositionError::SnapshotIncomplete,
            "SnapshotIncomplete",
            PositionStage::Read,
        ),
        (
            PositionError::UnsupportedConfiguration,
            "UnsupportedConfiguration",
            PositionStage::Read,
        ),
        (
            PositionError::PriceInvalid,
            "PriceInvalid",
            PositionStage::Read,
        ),
        (PositionError::NoDebt, "NoDebt", PositionStage::Plan),
        (
            PositionError::RepayExceedsDebt,
            "RepayExceedsDebt",
            PositionStage::Plan,
        ),
        (
            PositionError::RepayCapExceeded,
            "RepayCapExceeded",
            PositionStage::Plan,
        ),
        (
            PositionError::BorrowTooSmall,
            "BorrowTooSmall",
            PositionStage::Plan,
        ),
        (
            PositionError::BorrowLimitExceeded,
            "BorrowLimitExceeded",
            PositionStage::Plan,
        ),
        (
            PositionError::BorrowDisabled,
            "BorrowDisabled",
            PositionStage::Plan,
        ),
        (
            PositionError::FeeUnavailable,
            "FeeUnavailable",
            PositionStage::Simulate,
        ),
        (
            PositionError::FeeExceeded,
            "FeeExceeded",
            PositionStage::Simulate,
        ),
        (
            PositionError::PreviewUnavailable,
            "PreviewUnavailable",
            PositionStage::Preview,
        ),
        (
            PositionError::PreviewConsumed,
            "PreviewConsumed",
            PositionStage::Preview,
        ),
        (
            PositionError::InvalidSignature,
            "InvalidSignature",
            PositionStage::Sign,
        ),
    ];
    for (error, code, stage) in new_codes {
        assert_eq!(error.code(), code);
        assert_eq!(error.stage(), stage);
        assert!(!error.next_action().is_empty());
        let json = serde_json::to_string(&error).unwrap();
        assert_eq!(json, format!("\"{code}\""));
        assert_eq!(serde_json::from_str::<PositionError>(&json).unwrap(), error);
    }
    assert!(PositionError::SnapshotIncomplete.retryable());
    assert!(PositionError::PreviewUnavailable.retryable());
    assert!(!PositionError::ExecutionDisabled.retryable());
    assert!(serde_json::from_str::<PositionError>("\"ExecutionDisabled\"").is_ok());
    assert!(serde_json::from_str::<PositionError>("\"UnknownCode\"").is_err());
    assert_eq!(PositionStage::as_str(PositionStage::Simulate), "simulate");
}

#[test]
fn report_freezes_status_submission_units_versions_and_json_shape() {
    let simulated = report_status_simulate();
    assert_eq!(
        simulated.schema_version(),
        &FormatVersion::new(POSITION_OUTPUT_SCHEMA_VERSION)
    );
    assert_eq!(simulated.command(), PositionCommand::DepositCollateral);
    assert_eq!(simulated.network(), Network::MainnetBeta);
    assert_eq!(simulated.amount().unit(), PositionUnit::LiquidityBaseUnits);
    assert_eq!(simulated.amount().base_units(), Some(100));
    let json = serde_json::to_string(&simulated).unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["schemaVersion"], "tx-output/v2");
    assert_eq!(value["command"], "deposit-collateral");
    assert_eq!(value["mode"], "simulate");
    assert_eq!(value["status"], "simulated");
    assert_eq!(value["submitted"], false);
    assert_eq!(value["signature"], serde_json::Value::Null);
    assert_eq!(
        value["amount"],
        serde_json::json!({"unit":"liquidity-base-units","value":"100"})
    );
    assert_eq!(
        serde_json::from_str::<PositionReport>(&json).unwrap(),
        simulated
    );

    let confirmed = confirmed_report();
    let confirmed_json = serde_json::to_string(&confirmed).unwrap();
    assert_eq!(
        serde_json::from_str::<PositionReport>(&confirmed_json).unwrap(),
        confirmed
    );
    assert_eq!(confirmed.status(), PositionStatus::Confirmed);
    assert_eq!(confirmed.submitted(), Some(true));

    let unknown = PositionReport::new(
        PolicyVersion(POSITION_POLICY_VERSION),
        PositionMode::Execute(ConfirmationDigest::from_bytes([8u8; 32])),
        PositionStatus::Unknown,
        None,
        Some(SignatureBytes::from_bytes([5u8; 64])),
        wallet(),
        wallet(),
        addr(1),
        Some(addr(2)),
        PositionAction::repay(40).unwrap(),
        addr(3),
        mint(),
        vec![meta(wallet_to_account(), true, true)],
        Some(repay_quote(0)),
        Some(fees_with_rent(0)),
        Vec::new(),
        Some(risk()),
        Some(receipt()),
        vec!["CheckSignatureStatus".to_string()],
        Some(ConfirmationDigest::from_bytes([8u8; 32])),
        Some(Timestamp::from_millis(1_700_000_300_000)),
        Some(PositionError::from_write(WriteErrorCode::SubmitUnknown)),
        Some("Check the stored signature before deciding.".to_string()),
        vec![PositionFieldReason::new("obligationAction", "existing").unwrap()],
    )
    .unwrap();
    assert_eq!(
        serde_json::from_str::<PositionReport>(&serde_json::to_string(&unknown).unwrap()).unwrap(),
        unknown
    );

    let refused = PositionReport::new(
        PolicyVersion(POSITION_POLICY_VERSION),
        PositionMode::Execute(ConfirmationDigest::from_bytes([8u8; 32])),
        PositionStatus::Refused,
        Some(false),
        None,
        wallet(),
        wallet(),
        addr(1),
        None,
        PositionAction::deposit(100).unwrap(),
        addr(3),
        mint(),
        Vec::new(),
        None,
        None,
        Vec::new(),
        None,
        None,
        Vec::new(),
        None,
        None,
        Some(PositionError::ExecutionDisabled),
        Some("Execution is disabled.".to_string()),
        vec![
            PositionFieldReason::new("obligation", "no obligation selected").unwrap(),
            PositionFieldReason::new("quote", "refused before planning").unwrap(),
        ],
    )
    .unwrap();
    assert_eq!(
        serde_json::from_str::<PositionReport>(&serde_json::to_string(&refused).unwrap()).unwrap(),
        refused
    );

    let base = || {
        PositionReport::new(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionMode::Simulate,
            PositionStatus::Simulated,
            Some(false),
            None,
            wallet(),
            wallet(),
            addr(1),
            Some(addr(2)),
            PositionAction::deposit(100).unwrap(),
            addr(3),
            mint(),
            vec![meta(wallet_to_account(), true, true)],
            Some(deposit_quote(2_000_000)),
            Some(fees_with_rent(2_000_000)),
            vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()],
            Some(risk()),
            Some(receipt()),
            Vec::new(),
            None,
            None,
            None,
            None,
            Vec::new(),
        )
    };
    // Simulated without digest/expiry is allowed when preview was unavailable.
    assert!(base().is_ok());
    // Simulated requires submission=false, no error and a receipt.
    assert!(
        PositionReport::new(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionMode::Simulate,
            PositionStatus::Simulated,
            Some(false),
            None,
            wallet(),
            wallet(),
            addr(1),
            Some(addr(2)),
            PositionAction::deposit(100).unwrap(),
            addr(3),
            mint(),
            Vec::new(),
            Some(deposit_quote(2_000_000)),
            Some(fees_with_rent(2_000_000)),
            vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()],
            Some(risk()),
            None,
            Vec::new(),
            None,
            None,
            None,
            None,
            Vec::new(),
        )
        .is_err()
    );
    assert!(
        PositionReport::new(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionMode::Execute(ConfirmationDigest::from_bytes([1u8; 32])),
            PositionStatus::Simulated,
            Some(false),
            None,
            wallet(),
            wallet(),
            addr(1),
            Some(addr(2)),
            PositionAction::deposit(100).unwrap(),
            addr(3),
            mint(),
            vec![meta(wallet_to_account(), true, true)],
            Some(deposit_quote(2_000_000)),
            Some(fees_with_rent(2_000_000)),
            vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()],
            Some(risk()),
            Some(receipt()),
            Vec::new(),
            Some(ConfirmationDigest::from_bytes([1u8; 32])),
            Some(Timestamp::from_millis(0)),
            None,
            None,
            Vec::new(),
        )
        .is_err()
    );
    // Mismatched expected signer, network/policy and duplicate accounts reject.
    assert!(
        PositionReport::new(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionMode::Simulate,
            PositionStatus::Simulated,
            Some(false),
            None,
            wallet(),
            WalletAddress::from_bytes([2u8; 32]),
            addr(1),
            Some(addr(2)),
            PositionAction::deposit(100).unwrap(),
            addr(3),
            mint(),
            vec![meta(wallet_to_account(), true, true)],
            Some(deposit_quote(2_000_000)),
            Some(fees_with_rent(2_000_000)),
            vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()],
            Some(risk()),
            Some(receipt()),
            Vec::new(),
            None,
            None,
            None,
            None,
            Vec::new(),
        )
        .is_err()
    );
    assert!(
        PositionReport::new(
            PolicyVersion(1),
            PositionMode::Simulate,
            PositionStatus::Simulated,
            Some(false),
            None,
            wallet(),
            wallet(),
            addr(1),
            Some(addr(2)),
            PositionAction::deposit(100).unwrap(),
            addr(3),
            mint(),
            vec![meta(wallet_to_account(), true, true)],
            Some(deposit_quote(2_000_000)),
            Some(fees_with_rent(2_000_000)),
            vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()],
            Some(risk()),
            Some(receipt()),
            Vec::new(),
            None,
            None,
            None,
            None,
            Vec::new(),
        )
        .is_err()
    );
    assert!(
        PositionReport::new(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionMode::Simulate,
            PositionStatus::Simulated,
            Some(false),
            None,
            wallet(),
            wallet(),
            addr(1),
            Some(addr(2)),
            PositionAction::deposit(100).unwrap(),
            addr(3),
            mint(),
            vec![
                meta(wallet_to_account(), true, true),
                meta(wallet_to_account(), true, true),
            ],
            Some(deposit_quote(2_000_000)),
            Some(fees_with_rent(2_000_000)),
            vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()],
            Some(risk()),
            Some(receipt()),
            Vec::new(),
            None,
            None,
            None,
            None,
            Vec::new(),
        )
        .is_err()
    );
    // Quote and rent mismatch reject.
    assert!(
        PositionReport::new(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionMode::Simulate,
            PositionStatus::Simulated,
            Some(false),
            None,
            wallet(),
            wallet(),
            addr(1),
            Some(addr(2)),
            PositionAction::deposit(100).unwrap(),
            addr(3),
            mint(),
            vec![meta(wallet_to_account(), true, true)],
            Some(deposit_quote(100)),
            Some(fees_with_rent(2_000_000)),
            vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()],
            Some(risk()),
            Some(receipt()),
            Vec::new(),
            None,
            None,
            None,
            None,
            Vec::new(),
        )
        .is_err()
    );
    // Duplicate missing field reasons reject.
    assert!(
        PositionReport::new(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionMode::Execute(ConfirmationDigest::from_bytes([1u8; 32])),
            PositionStatus::Refused,
            Some(false),
            None,
            wallet(),
            wallet(),
            addr(1),
            None,
            PositionAction::deposit(100).unwrap(),
            addr(3),
            mint(),
            Vec::new(),
            None,
            None,
            Vec::new(),
            None,
            None,
            Vec::new(),
            None,
            None,
            Some(PositionError::ExecutionDisabled),
            None,
            vec![
                PositionFieldReason::new("quote", "a").unwrap(),
                PositionFieldReason::new("quote", "b").unwrap(),
            ],
        )
        .is_err()
    );

    let report_json = serde_json::to_string(&report_status_simulate()).unwrap();
    let mut tampered: serde_json::Value = serde_json::from_str(&report_json).unwrap();
    tampered["schemaVersion"] = serde_json::json!("tx-output/v1");
    assert!(serde_json::from_value::<PositionReport>(tampered).is_err());
    let mut tampered: serde_json::Value = serde_json::from_str(&report_json).unwrap();
    tampered["network"] = serde_json::json!("devnet");
    assert!(serde_json::from_value::<PositionReport>(tampered).is_err());
    let mut tampered: serde_json::Value = serde_json::from_str(&report_json).unwrap();
    tampered["amount"]["value"] = serde_json::json!("18446744073709551615");
    assert!(serde_json::from_value::<PositionReport>(tampered).is_err());
    let mut tampered: serde_json::Value = serde_json::from_str(&report_json).unwrap();
    tampered["command"] = serde_json::json!("repay");
    assert!(serde_json::from_value::<PositionReport>(tampered).is_err());
    let mut tampered: serde_json::Value = serde_json::from_str(&report_json).unwrap();
    tampered["action"] = serde_json::json!({"deposit":"101"});
    assert!(serde_json::from_value::<PositionReport>(tampered).is_err());
    let mut tampered: serde_json::Value = serde_json::from_str(&report_json).unwrap();
    tampered["status"] = serde_json::json!("confirmed");
    assert!(serde_json::from_value::<PositionReport>(tampered).is_err());
    let mut tampered: serde_json::Value = serde_json::from_str(&report_json).unwrap();
    tampered["submitted"] = serde_json::json!(true);
    assert!(serde_json::from_value::<PositionReport>(tampered).is_err());
    let mut tampered: serde_json::Value = serde_json::from_str(&report_json).unwrap();
    tampered["totalRentLamports"] = serde_json::json!(1);
    assert!(serde_json::from_value::<PositionReport>(tampered).is_err());
    let mut tampered: serde_json::Value = serde_json::from_str(&report_json).unwrap();
    tampered["confirmationDigest"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<PositionReport>(tampered).is_err());
}

#[test]
fn command_and_unit_strings_are_stable_for_report_projection() {
    assert_eq!(
        PositionCommand::DepositCollateral.as_str(),
        "deposit-collateral"
    );
    assert_eq!(
        PositionCommand::WithdrawCollateral.as_str(),
        "withdraw-collateral"
    );
    assert_eq!(PositionCommand::Repay.as_str(), "repay");
    assert_eq!(PositionCommand::Borrow.as_str(), "borrow");
    assert_eq!(
        PositionCommand::for_action(PositionAction::borrow(1).unwrap()),
        PositionCommand::Borrow
    );
    assert_eq!(
        serde_json::to_string(&PositionCommand::DepositCollateral).unwrap(),
        "\"deposit-collateral\""
    );
    assert_eq!(
        serde_json::to_string(&PositionUnit::LiquidityBaseUnits).unwrap(),
        "\"liquidity-base-units\""
    );
    assert_eq!(
        serde_json::to_string(&PositionUnit::CollateralBaseUnits).unwrap(),
        "\"collateral-base-units\""
    );
    assert_eq!(
        serde_json::to_string(&PositionUnit::AllCollateral).unwrap(),
        "\"all-collateral\""
    );
}
