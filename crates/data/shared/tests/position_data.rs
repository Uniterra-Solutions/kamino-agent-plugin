//! Contract tests for the frozen v2 position-management data shapes: legal and
//! illegal domains, units, exact decimal boundaries, constructor-backed
//! deserialization and preserved v1 compatibility.

use uniclaviger_data::oracle::*;
use uniclaviger_data::position::*;
use uniclaviger_data::shapes::{
    AccountId, ExactDecimal, FormatVersion, MintId, Network, Revision, SafeError, Scope, Slot,
    Timestamp, WalletAddress,
};
use uniclaviger_data::write::*;
use uniclaviger_kernel::{BoundaryData, FieldVisibility, validate_data};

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
    assert_valid_shape::<ScanEvidence>();
    assert_valid_shape::<AccountDemand>();
    assert_valid_shape::<ObservedAccount>();
    assert_valid_shape::<ObservedAccountEntry>();
    assert_valid_shape::<ObservedBatch>();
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
    assert_valid_shape::<PositionFailure>();
    assert_valid_shape::<PositionTaskResult<u64>>();
    assert_valid_shape::<PositionFieldReason>();
    assert_valid_shape::<PositionExecution>();
    assert_valid_shape::<PositionStatus>();
    assert_valid_shape::<PositionReport>();
    assert_valid_shape::<PositionPlanUsage>();
    assert_valid_shape::<PositionReadInput>();
    assert_valid_shape::<PositionBatchInput>();
    assert_valid_shape::<PlannedPosition>();
    assert_valid_shape::<PositionPlanningInput>();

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
    const PREVIEW: uniclaviger_kernel::DataSpec = PreviewRecord::DATA_SPEC;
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
    assert!(matches!(simulate.mode(), PositionMode::Simulate));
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
    assert!(matches!(execute.mode(), PositionMode::Execute(digest) if digest == digest_lower));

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
    assert_eq!(
        serde_json::to_string(&PositionStage::Simulate).unwrap(),
        "\"simulate\""
    );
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
    assert_eq!(
        simulated.amount_opt().unwrap().unit(),
        PositionUnit::LiquidityBaseUnits
    );
    assert_eq!(simulated.amount_opt().unwrap().base_units(), Some(100));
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
        serde_json::to_string(&PositionCommand::DepositCollateral).unwrap(),
        "\"deposit-collateral\""
    );
    assert_eq!(
        serde_json::to_string(&PositionCommand::WithdrawCollateral).unwrap(),
        "\"withdraw-collateral\""
    );
    assert_eq!(
        serde_json::to_string(&PositionCommand::Repay).unwrap(),
        "\"repay\""
    );
    assert_eq!(
        serde_json::to_string(&PositionCommand::Borrow).unwrap(),
        "\"borrow\""
    );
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

const T21_SCAN_SLOT: u64 = 485_888_222;
const T21_FLOOR_SLOT: u64 = 485_888_225;
const T21_BATCH_SLOT: u64 = 485_888_230;

fn t21_account(address: AccountId, data: Vec<u8>) -> PositionAccountSnapshot {
    PositionAccountSnapshot::new(address, addr(1), 5_000, data).unwrap()
}

fn t21_chain(slot: Slot) -> PositionChainContext {
    PositionChainContext::new(
        Network::MainnetBeta,
        addr(8),
        slot,
        Some(100),
        Some(Timestamp::from_millis(1_700_000_000_000)),
        Timestamp::from_millis(1_700_000_000_100),
    )
    .unwrap()
}

#[test]
fn t21_scan_evidence_demand_and_batch_preserve_real_s_f_b_and_reject_incomplete_shapes() {
    assert_valid_shape::<ScanEvidence>();
    assert_valid_shape::<AccountDemand>();
    assert_valid_shape::<ObservedAccount>();
    assert_valid_shape::<ObservedAccountEntry>();
    assert_valid_shape::<ObservedBatch>();
    assert_valid_shape::<PositionFailure>();
    assert_valid_shape::<PositionTaskResult<u64>>();

    let s = Slot(T21_SCAN_SLOT);
    let f = Slot(T21_FLOOR_SLOT);
    let b = Slot(T21_BATCH_SLOT);

    // Incomplete scan evidence cannot be represented: zero slot, empty pages,
    // cross-page different slots, incomplete/inconsistent flags, duplicate
    // members and members proven absent are all rejected before success.
    assert!(
        ScanEvidence::new(addr(9), Slot(0), vec![Slot(1)], vec![], vec![], true, true).is_err()
    );
    assert!(ScanEvidence::new(addr(9), s, Vec::new(), vec![], vec![], true, true).is_err());
    assert!(
        ScanEvidence::new(
            addr(9),
            s,
            vec![s, Slot(T21_SCAN_SLOT + 1)],
            vec![],
            vec![],
            true,
            true,
        )
        .is_err()
    );
    assert!(ScanEvidence::new(addr(9), s, vec![s], vec![], vec![], false, true).is_err());
    assert!(ScanEvidence::new(addr(9), s, vec![s], vec![], vec![], true, false).is_err());
    assert!(
        ScanEvidence::new(
            addr(9),
            s,
            vec![s],
            vec![addr(2), addr(2)],
            vec![],
            true,
            true
        )
        .is_err()
    );
    assert!(
        ScanEvidence::new(
            addr(9),
            s,
            vec![s],
            vec![addr(2)],
            vec![addr(2)],
            true,
            true
        )
        .is_err()
    );
    assert!(
        ScanEvidence::new(
            AccountId::new("bad"),
            s,
            vec![s],
            vec![],
            vec![],
            true,
            true
        )
        .is_err()
    );

    let scan = ScanEvidence::new(
        addr(9),
        s,
        vec![s, s],
        vec![addr(2)],
        vec![addr(4)],
        true,
        true,
    )
    .unwrap();
    assert_eq!(scan.scan_slot(), s);
    assert_eq!(scan.scan_pages(), 2);
    assert_eq!(scan.page_slots(), &[s, s]);
    assert_eq!(scan.members(), &[addr(2)]);
    assert_eq!(scan.absent(), &[addr(4)]);
    assert!(!scan.zero_members_proven());
    let scan_json = serde_json::to_string(&scan).unwrap();
    assert_eq!(
        serde_json::from_str::<ScanEvidence>(&scan_json).unwrap(),
        scan
    );

    let mut tampered: serde_json::Value = serde_json::from_str(&scan_json).unwrap();
    tampered["scanPages"] = serde_json::json!(3);
    assert!(serde_json::from_value::<ScanEvidence>(tampered).is_err());
    let mut tampered: serde_json::Value = serde_json::from_str(&scan_json).unwrap();
    tampered["pageSlots"][1] = serde_json::json!(T21_SCAN_SLOT + 1);
    assert!(serde_json::from_value::<ScanEvidence>(tampered).is_err());
    let mut tampered: serde_json::Value = serde_json::from_str(&scan_json).unwrap();
    tampered["complete"] = serde_json::json!(false);
    assert!(serde_json::from_value::<ScanEvidence>(tampered).is_err());

    // A complete zero-member scan is explicit absence evidence; an unread scan
    // cannot be constructed because complete=false is rejected.
    let zero_scan =
        ScanEvidence::new(addr(9), s, vec![s], Vec::new(), Vec::new(), true, true).unwrap();
    assert!(zero_scan.zero_members_proven());
    assert_eq!(
        serde_json::from_str::<ScanEvidence>(&serde_json::to_string(&zero_scan).unwrap()).unwrap(),
        zero_scan
    );

    // Account demand rejects empty, duplicate, invalid and zero caller floor.
    assert!(AccountDemand::new(None, Vec::new()).is_err());
    assert!(AccountDemand::new(Some(Slot(0)), vec![addr(2)]).is_err());
    assert!(AccountDemand::new(None, vec![addr(2), addr(2)]).is_err());
    assert!(AccountDemand::new(None, vec![AccountId::new("bad")]).is_err());

    let demand = AccountDemand::new(Some(f), vec![addr(2), addr(3), addr(4)]).unwrap();
    assert_eq!(demand.caller_floor(), Some(f));
    assert_eq!(demand.addresses().len(), 3);
    assert_eq!(
        serde_json::from_str::<AccountDemand>(&serde_json::to_string(&demand).unwrap()).unwrap(),
        demand
    );

    // A present entry's account address must match the demanded address.
    assert!(
        ObservedAccountEntry::new(
            addr(2),
            ObservedAccount::Present(t21_account(addr(3), vec![1])),
        )
        .is_err()
    );
    let entry_obligation = ObservedAccountEntry::present(t21_account(addr(2), vec![1])).unwrap();
    let entry_reserve = ObservedAccountEntry::present(t21_account(addr(3), vec![2])).unwrap();
    let entry_absent = ObservedAccountEntry::absent(addr(4)).unwrap();
    assert!(!entry_obligation.is_absent());
    assert!(entry_obligation.account().is_some());
    assert!(entry_absent.is_absent());
    assert!(entry_absent.account().is_none());
    assert_eq!(
        serde_json::from_str::<ObservedAccountEntry>(
            &serde_json::to_string(&entry_absent).unwrap()
        )
        .unwrap(),
        entry_absent
    );

    let entries = vec![
        entry_obligation.clone(),
        entry_reserve.clone(),
        entry_absent.clone(),
    ];
    // F = max(callerFloor, S, explorationHighSlot).
    let batch = ObservedBatch::new(
        demand.clone(),
        s,
        Some(Slot(T21_SCAN_SLOT + 1)),
        b,
        f,
        entries.clone(),
    )
    .unwrap();
    assert_eq!(batch.scan_slot(), s);
    assert_eq!(batch.exploration_high_slot(), Some(Slot(T21_SCAN_SLOT + 1)));
    assert_eq!(batch.slot(), b);
    assert_eq!(batch.min_context_slot(), f);
    assert_eq!(batch.demand(), &demand);
    assert_eq!(batch.entry(&addr(4)).unwrap(), &entry_absent);
    assert_eq!(batch.absent_addresses(), vec![&addr(4)]);
    assert_eq!(
        serde_json::from_str::<ObservedBatch>(&serde_json::to_string(&batch).unwrap()).unwrap(),
        batch
    );

    // Incomplete batch shapes are rejected: missing entry, order mismatch,
    // slot below floor, wrong floor, zero slots, zero exploration slot.
    assert!(
        ObservedBatch::new(
            demand.clone(),
            s,
            Some(Slot(T21_SCAN_SLOT + 1)),
            b,
            f,
            entries[..2].to_vec(),
        )
        .is_err()
    );
    assert!(
        ObservedBatch::new(
            demand.clone(),
            s,
            Some(Slot(T21_SCAN_SLOT + 1)),
            b,
            f,
            vec![entries[1].clone(), entries[0].clone(), entries[2].clone()],
        )
        .is_err()
    );
    assert!(
        ObservedBatch::new(
            demand.clone(),
            s,
            Some(Slot(T21_SCAN_SLOT + 1)),
            Slot(T21_FLOOR_SLOT - 1),
            f,
            entries.clone(),
        )
        .is_err()
    );
    assert!(
        ObservedBatch::new(
            demand.clone(),
            s,
            Some(Slot(T21_SCAN_SLOT + 1)),
            b,
            Slot(T21_FLOOR_SLOT - 1),
            entries.clone(),
        )
        .is_err()
    );
    assert!(
        ObservedBatch::new(
            demand.clone(),
            s,
            Some(Slot(T21_SCAN_SLOT + 1)),
            Slot(0),
            f,
            entries.clone(),
        )
        .is_err()
    );
    assert!(
        ObservedBatch::new(
            demand.clone(),
            Slot(0),
            Some(Slot(T21_SCAN_SLOT + 1)),
            b,
            f,
            entries.clone(),
        )
        .is_err()
    );
    assert!(ObservedBatch::new(demand.clone(), s, Some(Slot(0)), b, f, entries.clone(),).is_err());

    // Exploration floor dominates when higher than S and caller floor.
    let scan_demand = AccountDemand::new(None, vec![addr(2)]).unwrap();
    let single_entry = vec![entry_obligation.clone()];
    let exploration_batch = ObservedBatch::new(
        scan_demand.clone(),
        s,
        Some(Slot(T21_FLOOR_SLOT)),
        b,
        f,
        single_entry.clone(),
    )
    .unwrap();
    assert_eq!(exploration_batch.min_context_slot(), Slot(T21_FLOOR_SLOT));
    assert!(
        ObservedBatch::new(
            scan_demand.clone(),
            s,
            Some(Slot(T21_FLOOR_SLOT)),
            b,
            Slot(T21_FLOOR_SLOT - 1),
            single_entry.clone(),
        )
        .is_err()
    );
    // Caller floor dominates.
    let caller_demand = AccountDemand::new(Some(b), vec![addr(2)]).unwrap();
    let caller_batch =
        ObservedBatch::new(caller_demand, s, None, b, b, single_entry.clone()).unwrap();
    assert_eq!(caller_batch.min_context_slot(), b);
    // Scan slot dominates when caller and exploration are absent.
    let scan_batch = ObservedBatch::new(scan_demand, s, None, s, s, single_entry).unwrap();
    assert_eq!(scan_batch.min_context_slot(), s);
    assert_eq!(scan_batch.slot(), s);
    assert_eq!(scan_batch.scan_slot(), s);

    // Tampered absence cannot become null/unread and batch cannot lose an entry.
    let mut tampered = serde_json::to_value(&batch).unwrap();
    tampered["slot"] = serde_json::json!(T21_FLOOR_SLOT - 1);
    assert!(serde_json::from_value::<ObservedBatch>(tampered).is_err());
    let mut tampered = serde_json::to_value(&batch).unwrap();
    tampered["minContextSlot"] = serde_json::json!(T21_FLOOR_SLOT - 1);
    assert!(serde_json::from_value::<ObservedBatch>(tampered).is_err());
    let mut tampered = serde_json::to_value(&batch).unwrap();
    tampered["entries"].as_array_mut().unwrap().pop();
    assert!(serde_json::from_value::<ObservedBatch>(tampered).is_err());
    let mut tampered = serde_json::to_value(&batch).unwrap();
    tampered["entries"][2]["observation"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<ObservedBatch>(tampered).is_err());
}

fn t21_full_snapshot() -> PositionSnapshot {
    let s = Slot(T21_SCAN_SLOT);
    let f = Slot(T21_FLOOR_SLOT);
    let b = Slot(T21_BATCH_SLOT);
    let scan =
        ScanEvidence::new(addr(9), s, vec![s], vec![addr(2)], Vec::new(), true, true).unwrap();
    let demand = AccountDemand::new(Some(f), vec![addr(1), addr(2), addr(3), addr(4)]).unwrap();
    let entries = vec![
        ObservedAccountEntry::present(t21_account(addr(1), vec![0])).unwrap(),
        ObservedAccountEntry::present(t21_account(addr(2), vec![1])).unwrap(),
        ObservedAccountEntry::present(t21_account(addr(3), vec![2])).unwrap(),
        ObservedAccountEntry::absent(addr(4)).unwrap(),
    ];
    let batch = ObservedBatch::new(demand, s, None, b, f, entries).unwrap();
    PositionSnapshot::with_observed(
        scope(),
        t21_chain(b),
        scan,
        batch,
        wallet(),
        addr(1),
        Some(addr(2)),
        addr(3),
    )
    .unwrap()
}

#[test]
fn t21_snapshot_keeps_chain_b_evidence_f_scan_s_and_rejects_incomplete_evidence() {
    let s = Slot(T21_SCAN_SLOT);
    let f = Slot(T21_FLOOR_SLOT);
    let b = Slot(T21_BATCH_SLOT);
    let snap = t21_full_snapshot();

    // S, F and B remain real distinct values: chain.slot=B,
    // evidence.min_context_slot=F, evidence.scan_slot=scan.scan_slot=S.
    assert_eq!(snap.chain().slot(), b);
    assert_eq!(snap.evidence().min_context_slot(), f);
    assert_eq!(snap.evidence().scan_slot(), s);
    assert_eq!(snap.scan().scan_slot(), s);
    assert_eq!(snap.batch().slot(), b);
    assert_eq!(snap.batch().min_context_slot(), f);
    assert_ne!(
        snap.evidence().min_context_slot(),
        snap.evidence().scan_slot()
    );
    assert_ne!(snap.chain().slot(), snap.evidence().min_context_slot());
    assert_eq!(snap.accounts().len(), 3);
    assert_eq!(snap.evidence().accounts_read(), 3);
    assert_eq!(snap.absent_accounts(), vec![&addr(4)]);
    assert!(snap.batch().entry(&addr(4)).unwrap().is_absent());
    assert!(
        !snap
            .accounts()
            .iter()
            .any(|account| account.address() == &addr(4))
    );

    let json = serde_json::to_string(&snap).unwrap();
    assert_eq!(
        serde_json::from_str::<PositionSnapshot>(&json).unwrap(),
        snap
    );
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["chain"]["slot"], serde_json::json!(T21_BATCH_SLOT));
    assert_eq!(
        value["evidence"]["minContextSlot"],
        serde_json::json!(T21_FLOOR_SLOT)
    );
    assert_eq!(
        value["evidence"]["scanSlot"],
        serde_json::json!(T21_SCAN_SLOT)
    );

    // Chain slot must equal B; obligation must be a scan member; target reserve
    // and obligation must be observed present in the batch.
    assert!(
        PositionSnapshot::with_observed(
            scope(),
            t21_chain(Slot(T21_BATCH_SLOT + 1)),
            snap.scan().clone(),
            snap.batch().clone(),
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
        )
        .is_err()
    );
    assert!(
        PositionChainContext::new(
            Network::MainnetBeta,
            addr(8),
            Slot(0),
            None,
            None,
            Timestamp::from_millis(0),
        )
        .is_err()
    );

    let no_member_scan =
        ScanEvidence::new(addr(9), s, vec![s], Vec::new(), Vec::new(), true, true).unwrap();
    assert!(
        PositionSnapshot::with_observed(
            scope(),
            t21_chain(b),
            no_member_scan,
            snap.batch().clone(),
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
        )
        .is_err()
    );

    let demand = AccountDemand::new(Some(f), vec![addr(1), addr(2), addr(3), addr(4)]).unwrap();
    let reserve_absent = ObservedBatch::new(
        demand.clone(),
        s,
        None,
        b,
        f,
        vec![
            ObservedAccountEntry::present(t21_account(addr(1), vec![0])).unwrap(),
            ObservedAccountEntry::present(t21_account(addr(2), vec![1])).unwrap(),
            ObservedAccountEntry::absent(addr(3)).unwrap(),
            ObservedAccountEntry::absent(addr(4)).unwrap(),
        ],
    )
    .unwrap();
    assert!(
        PositionSnapshot::with_observed(
            scope(),
            t21_chain(b),
            snap.scan().clone(),
            reserve_absent,
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
        )
        .is_err()
    );
    let obligation_absent = ObservedBatch::new(
        demand,
        s,
        None,
        b,
        f,
        vec![
            ObservedAccountEntry::present(t21_account(addr(1), vec![0])).unwrap(),
            ObservedAccountEntry::absent(addr(2)).unwrap(),
            ObservedAccountEntry::present(t21_account(addr(3), vec![2])).unwrap(),
            ObservedAccountEntry::absent(addr(4)).unwrap(),
        ],
    )
    .unwrap();
    assert!(
        PositionSnapshot::with_observed(
            scope(),
            t21_chain(b),
            snap.scan().clone(),
            obligation_absent,
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
        )
        .is_err()
    );
    // Batch scan slot must equal scan evidence slot.
    let other_scan_slot_batch = ObservedBatch::new(
        AccountDemand::new(Some(f), vec![addr(1), addr(2), addr(3)]).unwrap(),
        Slot(T21_SCAN_SLOT + 1),
        None,
        b,
        f,
        vec![
            ObservedAccountEntry::present(t21_account(addr(1), vec![0])).unwrap(),
            ObservedAccountEntry::present(t21_account(addr(2), vec![1])).unwrap(),
            ObservedAccountEntry::present(t21_account(addr(3), vec![2])).unwrap(),
        ],
    )
    .unwrap();
    assert!(
        PositionSnapshot::with_observed(
            scope(),
            t21_chain(b),
            snap.scan().clone(),
            other_scan_slot_batch,
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
        )
        .is_err()
    );

    // Tampered snapshot JSON cannot bypass reconstructed S/F/B, evidence,
    // accounts or batch entry checks.
    let mut tampered: serde_json::Value = serde_json::from_str(&json).unwrap();
    tampered["chain"]["slot"] = serde_json::json!(T21_BATCH_SLOT + 1);
    assert!(serde_json::from_value::<PositionSnapshot>(tampered).is_err());
    let mut tampered: serde_json::Value = serde_json::from_str(&json).unwrap();
    tampered["evidence"]["scanSlot"] = serde_json::json!(T21_SCAN_SLOT + 1);
    assert!(serde_json::from_value::<PositionSnapshot>(tampered).is_err());
    let mut tampered: serde_json::Value = serde_json::from_str(&json).unwrap();
    tampered["evidence"]["minContextSlot"] = serde_json::json!(T21_FLOOR_SLOT + 1);
    assert!(serde_json::from_value::<PositionSnapshot>(tampered).is_err());
    let mut tampered: serde_json::Value = serde_json::from_str(&json).unwrap();
    tampered["accounts"].as_array_mut().unwrap().pop();
    assert!(serde_json::from_value::<PositionSnapshot>(tampered).is_err());
    let mut tampered: serde_json::Value = serde_json::from_str(&json).unwrap();
    tampered["batch"]["entries"].as_array_mut().unwrap().pop();
    assert!(serde_json::from_value::<PositionSnapshot>(tampered).is_err());
    let mut tampered: serde_json::Value = serde_json::from_str(&json).unwrap();
    tampered["scan"]["pageSlots"][0] = serde_json::json!(T21_SCAN_SLOT + 1);
    assert!(serde_json::from_value::<PositionSnapshot>(tampered).is_err());
}

#[test]
fn t21_failure_and_task_result_carry_fixed_codes_and_roundtrip() {
    let errors = [
        PositionError::ExecutionDisabled,
        PositionError::InvalidRpcUrl,
        PositionError::SnapshotIncomplete,
        PositionError::UnsupportedConfiguration,
        PositionError::PriceInvalid,
        PositionError::NoDebt,
        PositionError::RepayExceedsDebt,
        PositionError::RepayCapExceeded,
        PositionError::BorrowTooSmall,
        PositionError::BorrowLimitExceeded,
        PositionError::BorrowDisabled,
        PositionError::FeeUnavailable,
        PositionError::FeeExceeded,
        PositionError::PreviewUnavailable,
        PositionError::PreviewConsumed,
        PositionError::InvalidSignature,
        PositionError::from_write(WriteErrorCode::SubmitUnknown),
        PositionError::from_write(WriteErrorCode::SimulationFailed),
    ];
    for error in errors {
        let failure = PositionFailure::new(error);
        assert_eq!(failure.code(), error.code());
        assert_eq!(failure.stage(), error.stage());
        assert_eq!(failure.retryable(), error.retryable());
        assert_eq!(failure.next_action(), error.next_action());
        let encoded = serde_json::to_string(&failure).unwrap();
        assert!(encoded.contains(&format!("\"error\":\"{}\"", error.code())));
        assert_eq!(
            serde_json::from_str::<PositionFailure>(&encoded).unwrap(),
            failure
        );

        let result: PositionTaskResult<u64> = PositionTaskResult::Failed(failure);
        assert!(!result.is_completed());
        assert_eq!(result.failure().unwrap().code(), error.code());
        let encoded = serde_json::to_string(&result).unwrap();
        assert_eq!(
            serde_json::from_str::<PositionTaskResult<u64>>(&encoded).unwrap(),
            result
        );
    }
    let completed: PositionTaskResult<u64> = PositionTaskResult::from_result(Ok(42));
    assert!(completed.is_completed());
    assert_eq!(completed.completed(), Some(42));
    let failed: PositionTaskResult<u64> =
        PositionTaskResult::from_result(Err(PositionError::BorrowLimitExceeded));
    assert_eq!(failed.failure().unwrap().code(), "BorrowLimitExceeded");

    let failure = PositionFailure::new(PositionError::SnapshotIncomplete);
    let mut value = serde_json::to_value(failure).unwrap();
    value["stage"] = serde_json::json!("submit");
    assert!(serde_json::from_value::<PositionFailure>(value).is_err());
    let mut value = serde_json::to_value(failure).unwrap();
    value["retryable"] = serde_json::json!(false);
    assert!(serde_json::from_value::<PositionFailure>(value).is_err());
    let mut value = serde_json::to_value(failure).unwrap();
    value["error"] = serde_json::json!("UnknownCode");
    assert!(serde_json::from_value::<PositionFailure>(value).is_err());
}

fn t21_early_refusal_report() -> PositionReport {
    let error = PositionError::SnapshotIncomplete;
    PositionReport::early_refusal(
        PolicyVersion(POSITION_POLICY_VERSION),
        PositionCommand::Repay,
        PositionMode::Simulate,
        None,
        None,
        Some(addr(1)),
        None,
        Some(PositionAction::repay(40).unwrap()),
        Some(addr(3)),
        None,
        vec!["EarlyRefusalBeforePlan".to_string()],
        error,
        Some(error.next_action().to_string()),
        vec![
            PositionFieldReason::new("wallet", "wallet was not resolved").unwrap(),
            PositionFieldReason::new("expectedSigner", "signer was not resolved").unwrap(),
            PositionFieldReason::new("obligation", "no obligation selected").unwrap(),
            PositionFieldReason::new("mint", "mint was not read").unwrap(),
            PositionFieldReason::new("accounts", "no plan accounts").unwrap(),
            PositionFieldReason::new("quote", "refused before planning").unwrap(),
            PositionFieldReason::new("fees", "refused before planning").unwrap(),
            PositionFieldReason::new("rent", "refused before planning").unwrap(),
            PositionFieldReason::new("risk", "refused before planning").unwrap(),
            PositionFieldReason::new("simulation", "refused before simulation").unwrap(),
            PositionFieldReason::new("signature", "refused before signing").unwrap(),
            PositionFieldReason::new("confirmationDigest", "refused before preview").unwrap(),
            PositionFieldReason::new("expiresAt", "refused before preview").unwrap(),
        ],
    )
    .unwrap()
}

fn t21_schema_type_matches(value: &serde_json::Value, expected: &str) -> bool {
    match expected {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        _ => false,
    }
}

fn t21_validate_schema(
    value: &serde_json::Value,
    schema: &serde_json::Value,
    root: &serde_json::Value,
) -> Result<(), String> {
    if let Some(reference) = schema.get("$ref").and_then(serde_json::Value::as_str) {
        let name = reference
            .strip_prefix("#/$defs/")
            .ok_or_else(|| format!("unsupported ref {reference}"))?;
        let target = root
            .get("$defs")
            .and_then(|defs| defs.get(name))
            .ok_or_else(|| format!("missing def {name}"))?;
        return t21_validate_schema(value, target, root);
    }
    if let Some(options) = schema.get("allOf").and_then(serde_json::Value::as_array) {
        for option in options {
            t21_validate_schema(value, option, root)?;
        }
    }
    if let Some(condition) = schema.get("if") {
        if t21_validate_schema(value, condition, root).is_ok() {
            if let Some(then_schema) = schema.get("then") {
                t21_validate_schema(value, then_schema, root)?;
            }
        } else if let Some(else_schema) = schema.get("else") {
            t21_validate_schema(value, else_schema, root)?;
        }
    }
    if let Some(options) = schema.get("oneOf").and_then(serde_json::Value::as_array) {
        let matches = options
            .iter()
            .filter(|option| t21_validate_schema(value, option, root).is_ok())
            .count();
        if matches != 1 {
            return Err(format!("oneOf matched {matches}"));
        }
    }
    if let Some(inner) = schema.get("not") {
        if t21_validate_schema(value, inner, root).is_ok() {
            return Err("not matched".to_string());
        }
    }
    if let Some(expected) = schema.get("const") {
        if value != expected {
            return Err(format!("const mismatch: {value} != {expected}"));
        }
    }
    if let Some(options) = schema.get("enum").and_then(serde_json::Value::as_array) {
        if !options.contains(value) {
            return Err(format!("enum mismatch: {value}"));
        }
    }
    if let Some(types) = schema.get("type") {
        let matched = match types {
            serde_json::Value::String(name) => t21_schema_type_matches(value, name),
            serde_json::Value::Array(names) => names
                .iter()
                .filter_map(serde_json::Value::as_str)
                .any(|name| t21_schema_type_matches(value, name)),
            _ => false,
        };
        if !matched {
            return Err(format!("type mismatch: expected {types}, got {value}"));
        }
    }
    if let Some(min) = schema.get("minimum").and_then(serde_json::Value::as_u64) {
        if value.as_u64().is_some_and(|actual| actual < min) {
            return Err("minimum".to_string());
        }
    }
    if let Some(min) = schema.get("minLength").and_then(serde_json::Value::as_u64) {
        if value.as_str().is_some_and(|text| (text.len() as u64) < min) {
            return Err("minLength".to_string());
        }
    }
    if let Some(required) = schema.get("required").and_then(serde_json::Value::as_array) {
        let object = value
            .as_object()
            .ok_or_else(|| "required on non-object".to_string())?;
        for key in required.iter().filter_map(serde_json::Value::as_str) {
            if !object.contains_key(key) {
                return Err(format!("missing required {key}"));
            }
        }
    }
    if let Some(properties) = schema
        .get("properties")
        .and_then(serde_json::Value::as_object)
    {
        if let Some(object) = value.as_object() {
            for (key, subschema) in properties {
                if let Some(inner) = object.get(key) {
                    t21_validate_schema(inner, subschema, root)
                        .map_err(|error| format!("{key}: {error}"))?;
                }
            }
            if schema.get("additionalProperties") == Some(&serde_json::Value::Bool(false)) {
                for key in object.keys() {
                    if !properties.contains_key(key) {
                        return Err(format!("unexpected property {key}"));
                    }
                }
            }
        }
    }
    if let Some(items) = schema.get("items") {
        if let Some(array) = value.as_array() {
            for (index, item) in array.iter().enumerate() {
                t21_validate_schema(item, items, root)
                    .map_err(|error| format!("[{index}]: {error}"))?;
            }
        }
    }
    if let Some(array) = value.as_array() {
        if let Some(min) = schema.get("minItems").and_then(serde_json::Value::as_u64) {
            if (array.len() as u64) < min {
                return Err("minItems".to_string());
            }
        }
        if let Some(max) = schema.get("maxItems").and_then(serde_json::Value::as_u64) {
            if (array.len() as u64) > max {
                return Err("maxItems".to_string());
            }
        }
        if let Some(contains) = schema.get("contains") {
            let min = schema
                .get("minContains")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(1);
            let matches = array
                .iter()
                .filter(|item| t21_validate_schema(item, contains, root).is_ok())
                .count() as u64;
            if matches < min {
                return Err(format!("contains matched {matches} < {min}"));
            }
        }
    }
    Ok(())
}

#[test]
fn t21_early_refusal_report_requires_reasons_and_success_cannot_drop_plan_fields() {
    let early = t21_early_refusal_report();
    assert_eq!(early.status(), PositionStatus::Refused);
    assert_eq!(early.submitted(), Some(false));
    assert!(early.wallet_opt().is_none());
    assert!(early.expected_signer_opt().is_none());
    assert!(early.mint_opt().is_none());
    assert!(early.obligation().is_none());
    assert_eq!(early.action_opt(), Some(PositionAction::repay(40).unwrap()));
    assert_eq!(early.market_opt(), Some(&addr(1)));
    assert_eq!(early.reserve_opt(), Some(&addr(3)));
    assert_eq!(
        early.amount_opt(),
        Some(PositionAmount::from_action(PositionAction::repay(40).unwrap()).unwrap())
    );
    assert_eq!(early.error(), Some(PositionError::SnapshotIncomplete));

    let json_value = serde_json::to_value(&early).unwrap();
    assert_eq!(json_value["wallet"], serde_json::Value::Null);
    assert_eq!(json_value["expectedSigner"], serde_json::Value::Null);
    assert_eq!(json_value["mint"], serde_json::Value::Null);
    assert_eq!(json_value["command"], "repay");
    assert_eq!(json_value["status"], "refused");
    assert_eq!(json_value["submitted"], false);
    assert_eq!(json_value["network"], "mainnet-beta");
    assert_eq!(
        serde_json::from_value::<PositionReport>(json_value.clone()).unwrap(),
        early
    );

    // Early refusal constructor rejects tampered reasons, identity or action,
    // and refuses to use the early variant when all plan identity is present.
    let reasons = || {
        vec![
            PositionFieldReason::new("wallet", "wallet was not resolved").unwrap(),
            PositionFieldReason::new("expectedSigner", "signer was not resolved").unwrap(),
            PositionFieldReason::new("obligation", "no obligation selected").unwrap(),
            PositionFieldReason::new("mint", "mint was not read").unwrap(),
            PositionFieldReason::new("accounts", "no plan accounts").unwrap(),
            PositionFieldReason::new("quote", "refused before planning").unwrap(),
            PositionFieldReason::new("fees", "refused before planning").unwrap(),
            PositionFieldReason::new("rent", "refused before planning").unwrap(),
            PositionFieldReason::new("risk", "refused before planning").unwrap(),
            PositionFieldReason::new("simulation", "refused before simulation").unwrap(),
            PositionFieldReason::new("signature", "refused before signing").unwrap(),
            PositionFieldReason::new("confirmationDigest", "refused before preview").unwrap(),
            PositionFieldReason::new("expiresAt", "refused before preview").unwrap(),
        ]
    };
    let error = PositionError::SnapshotIncomplete;
    assert!(
        PositionReport::early_refusal(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionCommand::Repay,
            PositionMode::Simulate,
            None,
            None,
            Some(addr(1)),
            None,
            Some(PositionAction::repay(40).unwrap()),
            Some(addr(3)),
            None,
            Vec::new(),
            error,
            Some(error.next_action().to_string()),
            reasons()[1..].to_vec(),
        )
        .is_err()
    );
    let mut extra_reason = reasons();
    extra_reason.push(PositionFieldReason::new("market", "extra").unwrap());
    assert!(
        PositionReport::early_refusal(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionCommand::Repay,
            PositionMode::Simulate,
            None,
            None,
            Some(addr(1)),
            None,
            Some(PositionAction::repay(40).unwrap()),
            Some(addr(3)),
            None,
            Vec::new(),
            error,
            Some(error.next_action().to_string()),
            extra_reason,
        )
        .is_err()
    );
    let mut duplicate_reason = reasons();
    duplicate_reason.push(PositionFieldReason::new("wallet", "duplicate").unwrap());
    assert!(
        PositionReport::early_refusal(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionCommand::Repay,
            PositionMode::Simulate,
            None,
            None,
            Some(addr(1)),
            None,
            Some(PositionAction::repay(40).unwrap()),
            Some(addr(3)),
            None,
            Vec::new(),
            error,
            Some(error.next_action().to_string()),
            duplicate_reason,
        )
        .is_err()
    );
    let mut unknown_reason = reasons();
    unknown_reason.push(PositionFieldReason::new("unknownField", "extra").unwrap());
    assert!(
        PositionReport::early_refusal(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionCommand::Repay,
            PositionMode::Simulate,
            None,
            None,
            Some(addr(1)),
            None,
            Some(PositionAction::repay(40).unwrap()),
            Some(addr(3)),
            None,
            Vec::new(),
            error,
            Some(error.next_action().to_string()),
            unknown_reason,
        )
        .is_err()
    );
    assert!(
        PositionReport::early_refusal(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionCommand::Repay,
            PositionMode::Simulate,
            Some(wallet()),
            Some(WalletAddress::from_bytes([2u8; 32])),
            Some(addr(1)),
            None,
            Some(PositionAction::repay(40).unwrap()),
            Some(addr(3)),
            None,
            Vec::new(),
            error,
            Some(error.next_action().to_string()),
            reasons(),
        )
        .is_err()
    );
    assert!(
        PositionReport::early_refusal(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionCommand::Borrow,
            PositionMode::Simulate,
            None,
            None,
            Some(addr(1)),
            None,
            Some(PositionAction::repay(40).unwrap()),
            Some(addr(3)),
            None,
            Vec::new(),
            error,
            Some(error.next_action().to_string()),
            reasons(),
        )
        .is_err()
    );
    assert!(
        PositionReport::early_refusal(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionCommand::Repay,
            PositionMode::Simulate,
            Some(wallet()),
            Some(wallet()),
            Some(addr(1)),
            None,
            Some(PositionAction::repay(40).unwrap()),
            Some(addr(3)),
            Some(mint()),
            Vec::new(),
            error,
            Some(error.next_action().to_string()),
            Vec::new(),
        )
        .is_err()
    );
    assert!(
        PositionReport::early_refusal(
            PolicyVersion(1),
            PositionCommand::Repay,
            PositionMode::Simulate,
            None,
            None,
            Some(addr(1)),
            None,
            Some(PositionAction::repay(40).unwrap()),
            Some(addr(3)),
            None,
            Vec::new(),
            error,
            Some(error.next_action().to_string()),
            reasons(),
        )
        .is_err()
    );
    assert!(
        PositionReport::early_refusal(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionCommand::Repay,
            PositionMode::Simulate,
            None,
            None,
            Some(AccountId::new("bad")),
            None,
            Some(PositionAction::repay(40).unwrap()),
            Some(addr(3)),
            None,
            Vec::new(),
            error,
            Some(error.next_action().to_string()),
            reasons(),
        )
        .is_err()
    );
    assert!(
        PositionReport::early_refusal(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionCommand::Repay,
            PositionMode::Simulate,
            None,
            None,
            Some(addr(1)),
            None,
            Some(PositionAction::repay(40).unwrap()),
            Some(addr(3)),
            None,
            Vec::new(),
            error,
            Some(String::new()),
            reasons(),
        )
        .is_err()
    );

    // Deserialization rejects mutating an early refusal into a success or
    // smuggling plan data; missing/extra reasons are rejected.
    let mut tampered = json_value.clone();
    tampered["status"] = serde_json::json!("simulated");
    assert!(serde_json::from_value::<PositionReport>(tampered).is_err());
    let mut tampered = json_value.clone();
    tampered["missingReasons"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["field"] != "wallet");
    assert!(serde_json::from_value::<PositionReport>(tampered).is_err());
    let mut tampered = json_value.clone();
    tampered["missingReasons"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"field":"market","reason":"extra"}));
    assert!(serde_json::from_value::<PositionReport>(tampered).is_err());
    let mut tampered = json_value.clone();
    tampered["quote"] = serde_json::json!({"kind":"repay"});
    assert!(serde_json::from_value::<PositionReport>(tampered).is_err());
    let mut tampered = json_value.clone();
    tampered["signature"] = serde_json::json!("00".repeat(64));
    assert!(serde_json::from_value::<PositionReport>(tampered).is_err());

    // Successful/planned reports cannot drop required plan fields.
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
    let mut simulated_without_wallet: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../fixtures/transactions/position-output.json"
    ))
    .unwrap();
    simulated_without_wallet["wallet"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<PositionReport>(simulated_without_wallet).is_err());

    // Schema positive/negative validation matches the Rust checks.
    let schema: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../contracts/position/tx-output-v2.schema.json"
    ))
    .unwrap();
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../fixtures/transactions/position-output.json"
    ))
    .unwrap();
    t21_validate_schema(&fixture, &schema, &schema).expect("fixture satisfies schema");
    t21_validate_schema(&json_value, &schema, &schema).expect("early refusal satisfies schema");

    let mut schema_missing_wallet_reason = json_value.clone();
    schema_missing_wallet_reason["missingReasons"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["field"] != "wallet");
    assert!(t21_validate_schema(&schema_missing_wallet_reason, &schema, &schema).is_err());

    let mut schema_null_wallet_planned = fixture.clone();
    schema_null_wallet_planned["wallet"] = serde_json::Value::Null;
    assert!(t21_validate_schema(&schema_null_wallet_planned, &schema, &schema).is_err());

    let mut schema_missing_required = fixture.clone();
    schema_missing_required
        .as_object_mut()
        .unwrap()
        .remove("error");
    assert!(t21_validate_schema(&schema_missing_required, &schema, &schema).is_err());

    let mut schema_bad_submitted = fixture.clone();
    schema_bad_submitted["submitted"] = serde_json::json!(true);
    assert!(t21_validate_schema(&schema_bad_submitted, &schema, &schema).is_err());

    let mut schema_missing_reason = fixture.clone();
    schema_missing_reason["missingReasons"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["field"] != "signature");
    assert!(t21_validate_schema(&schema_missing_reason, &schema, &schema).is_err());
}

// ---------------------------------------------------------------------------
// T30 Scope contract inputs, B/T evidence and plan usage ceiling
// ---------------------------------------------------------------------------

#[test]
fn t30_account_snapshot_retains_executable_flag_and_rejects_bad_identity() {
    assert_valid_shape::<PositionAccountSnapshot>();

    // Negative samples first: invalid identities and oversized bytes are
    // rejected through both constructors, and executable cannot be forged as
    // a non-boolean through JSON.
    assert!(
        PositionAccountSnapshot::with_executable(
            AccountId::new("bad"),
            addr(1),
            0,
            false,
            Vec::new(),
        )
        .is_err()
    );
    assert!(
        PositionAccountSnapshot::with_executable(
            addr(2),
            AccountId::new("bad"),
            0,
            false,
            Vec::new(),
        )
        .is_err()
    );
    assert!(
        PositionAccountSnapshot::with_executable(
            addr(2),
            addr(1),
            0,
            false,
            vec![0u8; MAX_ACCOUNT_DATA_BYTES + 1],
        )
        .is_err()
    );

    let legacy = PositionAccountSnapshot::new(addr(2), addr(1), 5, vec![1]).unwrap();
    assert!(!legacy.executable());
    let executable =
        PositionAccountSnapshot::with_executable(addr(2), addr(1), 5, true, vec![1]).unwrap();
    assert!(executable.executable());
    let json = serde_json::to_value(&executable).unwrap();
    assert_eq!(json["executable"], true);
    assert_eq!(
        serde_json::from_value::<PositionAccountSnapshot>(json.clone()).unwrap(),
        executable
    );
    let mut tampered = json;
    tampered["executable"] = serde_json::json!("true");
    assert!(serde_json::from_value::<PositionAccountSnapshot>(tampered).is_err());

    // Older snapshot JSON without the executable field remains readable with
    // the safe non-executable default.
    let mut legacy_json = serde_json::to_value(&legacy).unwrap();
    legacy_json.as_object_mut().unwrap().remove("executable");
    assert_eq!(
        serde_json::from_value::<PositionAccountSnapshot>(legacy_json).unwrap(),
        legacy
    );
}

#[test]
fn t30_read_and_batch_inputs_reject_bad_floor_duplicates_and_shape() {
    assert_valid_shape::<PositionReadInput>();
    assert_valid_shape::<PositionBatchInput>();

    let bound_request = request(
        PositionAction::deposit(100).unwrap(),
        PositionMode::Simulate,
    );

    // Negative samples: zero caller floor and JSON tampering must be refused.
    assert!(PositionReadInput::new(bound_request.clone(), Some(Slot(0))).is_err());
    let read_input = PositionReadInput::new(bound_request.clone(), Some(Slot(42))).unwrap();
    assert_eq!(read_input.request(), &bound_request);
    assert_eq!(read_input.caller_floor(), Some(Slot(42)));
    let read_json = serde_json::to_value(&read_input).unwrap();
    assert_eq!(
        serde_json::from_value::<PositionReadInput>(read_json.clone()).unwrap(),
        read_input
    );
    let mut tampered = read_json;
    tampered["callerFloor"] = serde_json::json!(0);
    assert!(serde_json::from_value::<PositionReadInput>(tampered).is_err());
    // Absent or null optional callerFloor both mean no caller floor.
    let mut missing = serde_json::to_value(&read_input).unwrap();
    missing.as_object_mut().unwrap().remove("callerFloor");
    assert_eq!(
        serde_json::from_value::<PositionReadInput>(missing)
            .unwrap()
            .caller_floor(),
        None
    );

    let s = Slot(T21_SCAN_SLOT);
    let scan =
        ScanEvidence::new(addr(9), s, vec![s, s], vec![addr(2)], vec![], true, true).unwrap();
    let caller_floor = Some(Slot(T21_FLOOR_SLOT));
    let demand = AccountDemand::new(caller_floor, vec![addr(2), addr(3), addr(4)]).unwrap();
    let exploration = Some(Slot(T21_SCAN_SLOT + 7));

    // Negative samples: duplicate/out-of-range demand is rejected by
    // AccountDemand; zero slots and demand/caller-floor mismatches by input.
    assert!(AccountDemand::new(caller_floor, vec![addr(2), addr(2)]).is_err());
    assert!(AccountDemand::new(caller_floor, vec![AccountId::new("bad")]).is_err());
    assert!(
        PositionBatchInput::new(scan.clone(), Some(Slot(0)), caller_floor, demand.clone()).is_err()
    );
    assert!(
        PositionBatchInput::new(scan.clone(), exploration, Some(Slot(0)), demand.clone()).is_err()
    );
    let mismatched_demand = AccountDemand::new(Some(Slot(42)), vec![addr(2)]).unwrap();
    assert!(
        PositionBatchInput::new(scan.clone(), exploration, caller_floor, mismatched_demand)
            .is_err()
    );
    assert!(PositionBatchInput::new(scan.clone(), exploration, None, demand.clone()).is_err());

    let batch_input =
        PositionBatchInput::new(scan.clone(), exploration, caller_floor, demand.clone()).unwrap();
    assert_eq!(batch_input.scan(), &scan);
    assert_eq!(batch_input.exploration_high_slot(), exploration);
    assert_eq!(batch_input.caller_floor(), caller_floor);
    assert_eq!(batch_input.demand(), &demand);
    assert_eq!(
        batch_input.min_context_slot(),
        Slot(T21_SCAN_SLOT + 7),
        "F = max(callerFloor, S, explorationHighSlot)"
    );
    let batch_json = serde_json::to_value(&batch_input).unwrap();
    assert_eq!(
        serde_json::from_value::<PositionBatchInput>(batch_json.clone()).unwrap(),
        batch_input
    );
    let mut tampered = batch_json.clone();
    tampered["callerFloor"] = serde_json::json!(42);
    assert!(serde_json::from_value::<PositionBatchInput>(tampered).is_err());
    let mut tampered = batch_json.clone();
    tampered["explorationHighSlot"] = serde_json::json!(0);
    assert!(serde_json::from_value::<PositionBatchInput>(tampered).is_err());
    let mut tampered = batch_json;
    tampered["demand"]["addresses"][1] = tampered["demand"]["addresses"][0].clone();
    assert!(serde_json::from_value::<PositionBatchInput>(tampered).is_err());

    // The matching observed batch accepts B == F and rejects a wrong B below F.
    let entries = vec![
        ObservedAccountEntry::present(t21_account(addr(2), vec![1])).unwrap(),
        ObservedAccountEntry::present(t21_account(addr(3), vec![2])).unwrap(),
        ObservedAccountEntry::present(t21_account(addr(4), vec![3])).unwrap(),
    ];
    let floor = batch_input.min_context_slot();
    assert!(
        ObservedBatch::new(
            demand.clone(),
            s,
            exploration,
            Slot(floor.get() - 1),
            floor,
            entries.clone(),
        )
        .is_err()
    );
    let observed = ObservedBatch::new(demand, s, exploration, floor, floor, entries).unwrap();
    assert_eq!(observed.slot(), floor);
    assert_eq!(observed.min_context_slot(), floor);
}

#[test]
fn t30_snapshot_retains_selection_review_t_and_rejects_before_batch() {
    let base = t21_full_snapshot();
    let b = base.batch().slot();
    assert_eq!(base.selection_review_slot(), None);

    let make = |review: Option<Slot>| {
        PositionSnapshot::with_observed_review(
            base.scope().clone(),
            base.chain().clone(),
            base.scan().clone(),
            base.batch().clone(),
            base.wallet().clone(),
            base.market().clone(),
            base.obligation().cloned(),
            base.target_reserve().clone(),
            review,
        )
    };

    // Negative samples: zero T and T before B are rejected.
    assert!(make(Some(Slot(0))).is_err());
    assert!(make(Some(Slot(b.get() - 1))).is_err());

    // Positive T evidence: T == B and T > B are retained as real values.
    for review in [Slot(b.get()), Slot(b.get() + 9)] {
        let snapshot = make(Some(review)).unwrap();
        assert_eq!(snapshot.selection_review_slot(), Some(review));
        assert_eq!(snapshot.batch().slot(), b);
        let json = serde_json::to_value(&snapshot).unwrap();
        assert_eq!(json["selectionReviewSlot"], serde_json::json!(review.get()));
        assert_eq!(
            serde_json::from_value::<PositionSnapshot>(json.clone()).unwrap(),
            snapshot
        );
        let mut tampered = json;
        tampered["selectionReviewSlot"] = serde_json::json!(b.get() - 1);
        assert!(serde_json::from_value::<PositionSnapshot>(tampered).is_err());
    }

    // Legacy snapshot JSON without the T field remains readable as absent T.
    let mut legacy = serde_json::to_value(&base).unwrap();
    legacy
        .as_object_mut()
        .unwrap()
        .remove("selectionReviewSlot");
    assert_eq!(
        serde_json::from_value::<PositionSnapshot>(legacy).unwrap(),
        base
    );
}

#[test]
fn t30_planning_input_and_planned_position_require_oracle_evidence_and_usage() {
    assert_valid_shape::<PlannedPosition>();
    assert_valid_shape::<PositionPlanningInput>();

    let bound_request = request(
        PositionAction::deposit(100).unwrap(),
        PositionMode::Simulate,
    );
    let snapshot = t21_full_snapshot();
    let b = snapshot.batch().slot();

    // Negative samples: request/snapshot identity mismatches are rejected.
    let wrong_wallet = PositionRequest::new(
        scope(),
        Some(WalletAddress::from_bytes([6u8; 32])),
        addr(1),
        Some(addr(2)),
        addr(3),
        PositionAction::deposit(100).unwrap(),
        PositionMode::Simulate,
    )
    .unwrap();
    assert!(
        PositionPlanningInput::new(
            wrong_wallet,
            snapshot.clone(),
            OraclePlanEvidence::NoExternalDecode,
        )
        .is_err()
    );
    let wrong_market = PositionRequest::new(
        scope(),
        Some(wallet()),
        addr(4),
        Some(addr(2)),
        addr(3),
        PositionAction::deposit(100).unwrap(),
        PositionMode::Simulate,
    )
    .unwrap();
    assert!(
        PositionPlanningInput::new(
            wrong_market,
            snapshot.clone(),
            OraclePlanEvidence::NoExternalDecode,
        )
        .is_err()
    );
    let wrong_reserve = PositionRequest::new(
        scope(),
        Some(wallet()),
        addr(1),
        Some(addr(2)),
        addr(4),
        PositionAction::deposit(100).unwrap(),
        PositionMode::Simulate,
    )
    .unwrap();
    assert!(
        PositionPlanningInput::new(
            wrong_reserve,
            snapshot.clone(),
            OraclePlanEvidence::NoExternalDecode,
        )
        .is_err()
    );
    let wrong_obligation = PositionRequest::new(
        scope(),
        Some(wallet()),
        addr(1),
        Some(addr(4)),
        addr(3),
        PositionAction::deposit(100).unwrap(),
        PositionMode::Simulate,
    )
    .unwrap();
    assert!(
        PositionPlanningInput::new(
            wrong_obligation,
            snapshot.clone(),
            OraclePlanEvidence::NoExternalDecode,
        )
        .is_err()
    );
    let wrong_scope = PositionRequest::new(
        Scope::new("other-config", Network::MainnetBeta),
        Some(wallet()),
        addr(1),
        Some(addr(2)),
        addr(3),
        PositionAction::deposit(100).unwrap(),
        PositionMode::Simulate,
    )
    .unwrap();
    assert!(
        PositionPlanningInput::new(
            wrong_scope,
            snapshot.clone(),
            OraclePlanEvidence::NoExternalDecode,
        )
        .is_err()
    );

    // Negative samples: decoded facts from the wrong batch, wrong usage and
    // forged JSON are rejected.
    let feed = AccountId::new("3t4JZcueEzTbVP6kLxXrL3VpWx45jDer4eqysweBchNH");
    let index = OraclePriceIndex::new(13).unwrap();
    let fact_for = |batch: Slot| {
        OraclePriceFact::new(
            feed.clone(),
            index,
            99_986_626_000_000_000,
            17,
            Slot(batch.get() - 1),
            1_798_233_372,
            batch,
            PositionPlanUsage::SimulationOnly,
        )
        .unwrap()
    };
    let wrong_batch_facts = OracleFacts::new(
        Network::MainnetBeta,
        Slot(b.get() + 1),
        vec![fact_for(Slot(b.get() + 1))],
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap();
    let wrong_batch_answer = OracleDecodeAnswer::Decoded(wrong_batch_facts);
    assert!(
        PositionPlanningInput::new(
            bound_request.clone(),
            snapshot.clone(),
            OraclePlanEvidence::DecodeScopePrices(wrong_batch_answer),
        )
        .is_err(),
        "facts from a different batch slot B must be rejected"
    );
    assert!(
        OracleFacts::new(
            Network::MainnetBeta,
            b,
            vec![fact_for(b)],
            PositionPlanUsage::ExecuteAllowed,
        )
        .is_err()
    );
    assert!(
        OraclePriceFact::new(
            feed.clone(),
            index,
            99_986_626_000_000_000,
            17,
            b,
            1_798_233_372,
            b,
            PositionPlanUsage::ExecuteAllowed,
        )
        .is_err()
    );

    // Legal answers: explicit NoExternalDecode, typed failure (mapped later by
    // K), and decoded facts from the same snapshot batch slot B.
    let facts = OracleFacts::new(
        Network::MainnetBeta,
        b,
        vec![fact_for(b)],
        PositionPlanUsage::SimulationOnly,
    )
    .unwrap();
    let decoded_answer = OracleDecodeAnswer::Decoded(facts);
    let failed_answer = OracleDecodeAnswer::Failed(
        OracleDecodeFailure::new(
            OracleDecodeFailureReason::MissingPrice,
            Some(feed),
            Some(index),
        )
        .unwrap(),
    );
    let no_external = PositionPlanningInput::new(
        bound_request.clone(),
        snapshot.clone(),
        OraclePlanEvidence::NoExternalDecode,
    )
    .unwrap();
    let decoded = PositionPlanningInput::new(
        bound_request.clone(),
        snapshot.clone(),
        OraclePlanEvidence::DecodeScopePrices(decoded_answer.clone()),
    )
    .unwrap();
    let failed = PositionPlanningInput::new(
        bound_request,
        snapshot,
        OraclePlanEvidence::DecodeScopePrices(failed_answer),
    )
    .unwrap();
    assert!(matches!(
        no_external.oracle(),
        OraclePlanEvidence::NoExternalDecode
    ));
    assert!(matches!(
        decoded.oracle(),
        OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Decoded(_))
    ));
    assert!(matches!(
        failed.oracle(),
        OraclePlanEvidence::DecodeScopePrices(OracleDecodeAnswer::Failed(_))
    ));
    assert_eq!(decoded.snapshot().batch().slot(), b);

    // In-process inputs and trusted answers cannot be forged via JSON, and an
    // absent oracle field is not silently interpreted as NoExternalDecode.
    for value in [
        serde_json::to_value(&no_external).unwrap(),
        serde_json::to_value(&decoded).unwrap(),
        serde_json::to_value(&failed).unwrap(),
        serde_json::to_value(&decoded_answer).unwrap(),
        serde_json::to_value(PriceDemand::NoExternalDecode).unwrap(),
    ] {
        let text = serde_json::to_string(&value).unwrap();
        assert!(serde_json::from_str::<PositionPlanningInput>(&text).is_err());
        assert!(serde_json::from_str::<OraclePlanEvidence>(&text).is_err());
        assert!(serde_json::from_str::<OracleDecodeAnswer>(&text).is_err());
        assert!(serde_json::from_str::<PriceDemand>(&text).is_err());
    }
    let mut missing_oracle = serde_json::to_value(&no_external).unwrap();
    missing_oracle.as_object_mut().unwrap().remove("oracle");
    assert!(serde_json::from_value::<PositionPlanningInput>(missing_oracle).is_err());

    // PlannedPosition requires an explicit usage ceiling and never turns a
    // bare plan into an authorized plan by deserialization.
    let plan = deposit_plan();
    let planned = PlannedPosition::new(plan.clone(), PositionPlanUsage::SimulationOnly);
    assert_eq!(planned.plan(), &plan);
    assert_eq!(planned.usage(), PositionPlanUsage::SimulationOnly);
    let planned_json = serde_json::to_value(&planned).unwrap();
    assert_eq!(planned_json["usage"], "simulation_only");
    assert!(serde_json::from_value::<PlannedPosition>(planned_json.clone()).is_err());
    let mut forged = planned_json;
    forged["usage"] = serde_json::json!("execute_allowed");
    assert!(serde_json::from_value::<PlannedPosition>(forged).is_err());
    let mut missing_usage = serde_json::to_value(&planned).unwrap();
    missing_usage.as_object_mut().unwrap().remove("usage");
    assert!(serde_json::from_value::<PlannedPosition>(missing_usage).is_err());

    // A bare plan still round-trips as a plan, but that plan carries no
    // authorization and cannot be promoted without an explicit usage ceiling.
    let bare: PositionPlan = serde_json::from_str(&serde_json::to_string(&plan).unwrap()).unwrap();
    assert_eq!(bare, plan);
}

#[test]
fn t30_schema_allows_simulated_without_digest_and_expiry_only_as_both_null() {
    let schema: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../contracts/position/tx-output-v2.schema.json"
    ))
    .unwrap();
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../fixtures/transactions/position-output.json"
    ))
    .unwrap();
    t21_validate_schema(&fixture, &schema, &schema).expect("fixture satisfies schema");

    // Negative samples first: one null while the other is present is rejected.
    let mut one_null = fixture.clone();
    one_null["confirmationDigest"] = serde_json::Value::Null;
    one_null["missingReasons"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "field": "confirmationDigest",
            "reason": "simulation has no confirmation digest"
        }));
    assert!(t21_validate_schema(&one_null, &schema, &schema).is_err());
    let mut other_null = fixture.clone();
    other_null["expiresAt"] = serde_json::Value::Null;
    other_null["missingReasons"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "field": "expiresAt",
            "reason": "simulation has no expiry"
        }));
    assert!(t21_validate_schema(&other_null, &schema, &schema).is_err());

    // Scope simulation-only success keeps status simulated with both fields
    // null and unique missingReasons entries.
    let mut both_null = fixture.clone();
    both_null["confirmationDigest"] = serde_json::Value::Null;
    both_null["expiresAt"] = serde_json::Value::Null;
    both_null["missingReasons"].as_array_mut().unwrap().extend([
        serde_json::json!({
            "field": "confirmationDigest",
            "reason": "simulation-only plans never issue a confirmation digest"
        }),
        serde_json::json!({
            "field": "expiresAt",
            "reason": "simulation-only plans never expire a preview"
        }),
    ]);
    t21_validate_schema(&both_null, &schema, &schema)
        .expect("simulated with both null must satisfy schema");
    let report = PositionReport::new(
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
        vec![
            PositionFieldReason::new(
                "confirmationDigest",
                "simulation-only plans never issue a confirmation digest",
            )
            .unwrap(),
            PositionFieldReason::new("expiresAt", "simulation-only plans never expire a preview")
                .unwrap(),
        ],
    )
    .unwrap();
    assert_eq!(report.status(), PositionStatus::Simulated);
    assert!(report.confirmation_digest().is_none());
    assert!(report.expires_at().is_none());
    assert_eq!(report.submitted(), Some(false));
}

#[test]
fn catalog_contracts_and_version_constants_are_frozen() {
    use uniclaviger_data::positions::*;

    assert_eq!(CONTRACT_VERSION, "wallet-positions/v1");
    assert_eq!(PAGE_VERSION, "portfolio-positions@2026-12-18.1");
    assert_eq!(CONFIG_VERSION, "binding-config/v1");
    assert_eq!(JSON_SCHEMA_VERSION, "cli-output/v1");
    assert_eq!(REFERENCE_DATE, "2026-12-18");
}

// ---------------------------------------------------------------------------
// Migrated task-contract (I32) position contract/data tests
// ---------------------------------------------------------------------------

#[test]
fn negative_boundary_shapes_are_rejected_before_they_can_cross_tasks() {
    // Preview records cannot be issued with a wrong TTL, bad nonce or
    // non-initial revision shape smuggled through deserialization.
    assert!(
        PreviewRecord::new(
            ConfirmationDigest::from_bytes([2u8; 32]),
            b"{}".to_vec(),
            "nonce",
            Timestamp::from_millis(1_000),
            Timestamp::from_millis(300_999),
            Revision::INITIAL,
            PreviewState::Available,
        )
        .is_err()
    );
    assert!(
        PreviewRecord::new(
            ConfirmationDigest::from_bytes([2u8; 32]),
            b"{}".to_vec(),
            "bad/nonce",
            Timestamp::from_millis(1_000),
            Timestamp::from_millis(301_000),
            Revision::INITIAL,
            PreviewState::Available,
        )
        .is_err()
    );
    assert!(
        PreviewRecord::new(
            ConfirmationDigest::from_bytes([2u8; 32]),
            Vec::new(),
            "nonce",
            Timestamp::from_millis(1_000),
            Timestamp::from_millis(301_000),
            Revision::INITIAL,
            PreviewState::Available,
        )
        .is_err()
    );

    // A snapshot cannot claim completeness with a mismatched account count or
    // duplicate account addresses.
    let chain = PositionChainContext::new(
        Network::MainnetBeta,
        addr(8),
        Slot(42),
        Some(100),
        Some(Timestamp::from_millis(1_700_000_000_000)),
        Timestamp::from_millis(1_700_000_000_000),
    )
    .unwrap();
    let evidence = PositionCompletenessEvidence::new(
        AccountId::new(KLEND_PROGRAM),
        Slot(40),
        1,
        2,
        true,
        true,
    )
    .unwrap();
    assert!(
        PositionSnapshot::new(
            scope(),
            chain.clone(),
            evidence.clone(),
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
            vec![PositionAccountSnapshot::new(addr(3), addr(1), 1, vec![1]).unwrap()],
        )
        .is_err()
    );
    assert!(
        PositionSnapshot::new(
            scope(),
            chain,
            evidence,
            wallet(),
            addr(1),
            Some(addr(2)),
            addr(3),
            vec![
                PositionAccountSnapshot::new(addr(3), addr(1), 1, vec![1]).unwrap(),
                PositionAccountSnapshot::new(addr(3), addr(1), 1, vec![2]).unwrap(),
            ],
        )
        .is_err()
    );

    // Simulation receipts reject duplicate account diffs.
    assert!(
        SimulationReceipt::new(
            UnsignedMessage::new(vec![0x80, 1, 2, 3, 4]).unwrap(),
            MessageDigest::from_bytes([1u8; 32]),
            Slot(42),
            SimulationOutcome::passed(None),
            vec![
                SimulatedAccountDiff::new(addr(3), addr(1), 1, 2, vec![1], vec![2]).unwrap(),
                SimulatedAccountDiff::new(addr(3), addr(1), 1, 2, vec![1], vec![2]).unwrap(),
            ],
        )
        .is_err()
    );

    // A signed execution handle cannot bind a signature to another digest.
    let message = UnsignedMessage::new(vec![0x80, 1, 2, 3, 4]).unwrap();
    let signed = SignedTransaction::new(
        vec![1, 2, 3, 4],
        SignatureBytes::from_bytes([1u8; 64]),
        MessageDigest::from_bytes([2u8; 32]),
    )
    .unwrap();
    assert!(
        PositionExecution::new(
            message.clone(),
            MessageDigest::from_bytes([1u8; 32]),
            Some(signed),
            Some(100),
        )
        .is_err()
    );
    assert!(
        PositionExecution::new(message, MessageDigest::from_bytes([1u8; 32]), None, None).is_ok()
    );

    // A fee split must equal its origination total.
    assert!(PositionFeeBreakdown::new(Some(5_000), 0, 3, 2, 2, 0).is_err());
    assert!(PositionFeeBreakdown::new(Some(5_000), 0, 3, 2, 1, 0).is_ok());

    // Policy bounds cannot exceed the frozen ceilings.
    assert!(
        PositionPolicy::new(FeeBound::new(5_001).unwrap(), RentBound::new(1).unwrap()).is_err()
    );
    assert!(
        PositionPolicy::new(
            FeeBound::new(1).unwrap(),
            RentBound::new(10_000_001).unwrap()
        )
        .is_err()
    );

    // Reports cannot pair simulated status with a signature or execute mode.
    assert!(
        PositionReport::new(
            PolicyVersion(POSITION_POLICY_VERSION),
            PositionMode::Simulate,
            PositionStatus::Simulated,
            Some(false),
            Some(SignatureBytes::from_bytes([1u8; 64])),
            wallet(),
            wallet(),
            addr(1),
            Some(addr(2)),
            PositionAction::deposit(100).unwrap(),
            addr(3),
            mint(),
            vec![meta(addr(7), true, true)],
            None,
            None,
            Vec::new(),
            Some(risk()),
            Some(receipt()),
            Vec::new(),
            Some(ConfirmationDigest::from_bytes([3u8; 32])),
            Some(Timestamp::from_millis(1_700_000_300_000)),
            None,
            None,
            Vec::new(),
        )
        .is_err()
    );

    // A plan with a mismatched quote variant is rejected.
    let wrong_quote = PositionQuote::Repay(
        PositionRepayQuote::new(
            40,
            ExactDecimal::parse("40").unwrap(),
            40,
            0,
            QuoteBounds::new(40, 40).unwrap(),
            target(1, "100", Some(1_000)),
            target(1, "60", Some(960)),
            PositionFeeBreakdown::new(Some(5_000), 0, 0, 0, 0, 0).unwrap(),
        )
        .unwrap(),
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
            uniclaviger_data::write::ObligationResolution::use_existing(addr(2)).unwrap(),
            vec![instruction(
                InstructionKind::DepositCollateralV2,
                KLEND_PROGRAM,
                vec![meta(addr(7), true, true)],
                vec![1, 2, 3],
            )],
            400_000,
            Vec::new(),
            false,
            wrong_quote,
            risk(),
            policy(),
        )
        .is_err()
    );
}

#[test]
fn positive_task_kind_names_and_roundtrip_are_stable() {
    // I32 withdrew the centralized TaskKind and WriteAuthority registration;
    // those names no longer exist (absence is verified by Host boundaries).
    // The remaining position data shapes keep their frozen serialization.

    // Positive shape samples used to build the descriptors remain constructible
    // with private construction and serializable across boundaries.
    let record = preview_record();
    assert_eq!(record.digest(), ConfirmationDigest::from_bytes([2u8; 32]));
    assert_eq!(record.revision(), Revision::INITIAL);
    assert!(matches!(record.state(), PreviewState::Available));

    let plan = deposit_plan();
    assert_eq!(plan.action(), PositionAction::deposit(100).unwrap());
    assert_eq!(plan.total_rent_lamports(), 2_000_000);
    let encoded = serde_json::to_string(&plan).unwrap();
    let decoded: PositionPlan = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, plan);

    let report = report_status_simulate();
    assert_eq!(report.status(), PositionStatus::Simulated);
    assert_eq!(report.submitted(), Some(false));
    assert!(report.signature().is_none());
    let encoded = serde_json::to_string(&report).unwrap();
    let decoded: PositionReport = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, report);

    // Negative guard: illegal JSON cannot bypass the constructors.
    let bad_report = encoded.replace("\"simulated\"", "\"confirmed\"");
    assert!(serde_json::from_str::<PositionReport>(&bad_report).is_err());

    // Legacy v1 types still coexist untouched with the v2 declarations.
    let _: Option<TransactionPlan> = None;
    let _: Option<WriteIntent> = None;
    let _: Option<WriteReport> = None;
    let _: Option<SignerPublicKey> = None;
    let _: Result<(), SafeError> = Ok(());
}

#[test]
fn t21_typed_task_result_and_failure_codes_roundtrip_without_text_parsing() {
    for error in [
        PositionError::ExecutionDisabled,
        PositionError::InvalidRpcUrl,
        PositionError::SnapshotIncomplete,
        PositionError::UnsupportedConfiguration,
        PositionError::PriceInvalid,
        PositionError::NoDebt,
        PositionError::RepayExceedsDebt,
        PositionError::RepayCapExceeded,
        PositionError::BorrowTooSmall,
        PositionError::BorrowLimitExceeded,
        PositionError::BorrowDisabled,
        PositionError::FeeUnavailable,
        PositionError::FeeExceeded,
        PositionError::PreviewUnavailable,
        PositionError::PreviewConsumed,
        PositionError::InvalidSignature,
        PositionError::from_write(WriteErrorCode::SubmitUnknown),
        PositionError::from_write(WriteErrorCode::SimulationFailed),
    ] {
        let failure = PositionFailure::new(error);
        assert_eq!(failure.error(), error);
        assert_eq!(failure.code(), error.code());
        assert_eq!(failure.stage(), error.stage());
        assert_eq!(failure.retryable(), error.retryable());
        assert_eq!(failure.next_action(), error.next_action());
        let json = serde_json::to_string(&failure).unwrap();
        assert!(json.contains(&format!("\"error\":\"{}\"", error.code())));
        let decoded: PositionFailure = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, failure);

        let result: PositionTaskResult<PositionPlan> = PositionTaskResult::Failed(failure);
        assert!(!result.is_completed());
        assert_eq!(result.failure().unwrap().code(), error.code());
        let result_json = serde_json::to_string(&result).unwrap();
        let decoded: PositionTaskResult<PositionPlan> = serde_json::from_str(&result_json).unwrap();
        assert_eq!(decoded, result);
    }

    let completed: PositionTaskResult<PositionPlan> = PositionTaskResult::Completed(deposit_plan());
    assert!(completed.is_completed());
    assert!(completed.failure().is_none());
    let decoded: PositionTaskResult<PositionPlan> =
        serde_json::from_str(&serde_json::to_string(&completed).unwrap()).unwrap();
    assert_eq!(decoded, completed);

    let from_ok: PositionTaskResult<u64> = PositionTaskResult::from_result(Ok(7));
    assert_eq!(from_ok.completed(), Some(7));
    let from_err: PositionTaskResult<u64> =
        PositionTaskResult::from_result(Err(PositionError::FeeExceeded));
    assert_eq!(from_err.failure().unwrap().code(), "FeeExceeded");
    assert_eq!(from_err.failure().unwrap().stage(), PositionStage::Simulate);

    // Stage/retry tampering and unknown codes are rejected.
    let failure = PositionFailure::new(PositionError::ExecutionDisabled);
    let mut value = serde_json::to_value(failure).unwrap();
    value["stage"] = serde_json::json!("submit");
    assert!(serde_json::from_value::<PositionFailure>(value).is_err());
    let mut value = serde_json::to_value(failure).unwrap();
    value["retryable"] = serde_json::json!(true);
    assert!(serde_json::from_value::<PositionFailure>(value).is_err());
    let mut value = serde_json::to_value(failure).unwrap();
    value["error"] = serde_json::json!("NotACode");
    assert!(serde_json::from_value::<PositionFailure>(value).is_err());
}

#[test]
fn t21_schema_allows_early_refusal_nulls_with_reasons_only_and_requires_planned_identity() {
    let schema: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../contracts/position/tx-output-v2.schema.json"
    ))
    .unwrap();
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../fixtures/transactions/position-output.json"
    ))
    .unwrap();
    t21_validate_schema(&fixture, &schema, &schema).expect("fixture must satisfy tx-output/v2");

    let required = schema["required"].as_array().unwrap();
    for field in [
        "schemaVersion",
        "policyVersion",
        "command",
        "mode",
        "status",
        "submitted",
        "signature",
        "network",
        "wallet",
        "expectedSigner",
        "market",
        "obligation",
        "action",
        "reserve",
        "mint",
        "amount",
        "accounts",
        "quote",
        "fees",
        "rent",
        "risk",
        "simulation",
        "warnings",
        "confirmationDigest",
        "expiresAt",
        "error",
        "nextAction",
        "missingReasons",
    ] {
        assert!(
            required.iter().any(|entry| entry == field),
            "schema must require {field}"
        );
    }
    for field in ["wallet", "expectedSigner", "market", "reserve", "mint"] {
        let types = schema["properties"][field]["type"].as_array().unwrap();
        assert!(
            types.iter().any(|entry| entry == "null"),
            "{field} nullable"
        );
        assert!(
            types.iter().any(|entry| entry == "string"),
            "{field} string"
        );
    }
    assert!(
        schema["properties"]["action"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .any(|branch| branch["type"] == "null")
    );
    assert!(
        schema["properties"]["amount"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .any(|branch| branch["type"] == "null")
    );
    let all_of = schema["allOf"].as_array().unwrap();
    assert!(
        all_of
            .iter()
            .any(|entry| entry["then"]["properties"]["wallet"]["type"] == "string")
    );
    assert!(
        all_of
            .iter()
            .any(|entry| entry["then"]["properties"]["mint"]["type"] == "string")
    );

    let early = t21_early_refusal_report();
    assert!(early.wallet_opt().is_none());
    assert!(early.mint_opt().is_none());
    assert_eq!(early.status(), PositionStatus::Refused);
    assert_eq!(early.submitted(), Some(false));
    let early_json = serde_json::to_value(&early).unwrap();
    assert_eq!(early_json["wallet"], serde_json::Value::Null);
    assert_eq!(early_json["mint"], serde_json::Value::Null);
    assert_eq!(early_json["command"], "repay");
    t21_validate_schema(&early_json, &schema, &schema).expect("early refusal must satisfy schema");
    assert_eq!(
        serde_json::from_value::<PositionReport>(early_json.clone()).unwrap(),
        early
    );

    // Positive schema negative: missing reason for a null field fails both schema and Rust.
    let missing_reason = {
        let mut value = early_json.clone();
        let reasons = value["missingReasons"].as_array_mut().unwrap();
        reasons.retain(|entry| entry["field"] != "wallet");
        value
    };
    assert!(t21_validate_schema(&missing_reason, &schema, &schema).is_err());
    assert!(serde_json::from_value::<PositionReport>(missing_reason).is_err());

    // A simulated report with null wallet is rejected by schema and Rust.
    let mut simulated_null_wallet = fixture.clone();
    simulated_null_wallet["wallet"] = serde_json::Value::Null;
    assert!(t21_validate_schema(&simulated_null_wallet, &schema, &schema).is_err());
    assert!(serde_json::from_value::<PositionReport>(simulated_null_wallet).is_err());

    // A simulated report with signature or wrong submission is rejected.
    let mut simulated_signature = fixture.clone();
    simulated_signature["signature"] = serde_json::json!("00".repeat(64));
    assert!(t21_validate_schema(&simulated_signature, &schema, &schema).is_err());
    let mut simulated_submitted = fixture.clone();
    simulated_submitted["submitted"] = serde_json::json!(true);
    assert!(t21_validate_schema(&simulated_submitted, &schema, &schema).is_err());

    // Missing required key and extra key are rejected by schema.
    let mut missing_error = fixture.clone();
    missing_error.as_object_mut().unwrap().remove("error");
    assert!(t21_validate_schema(&missing_error, &schema, &schema).is_err());
    let mut extra = fixture.clone();
    extra["unexpected"] = serde_json::json!(1);
    assert!(t21_validate_schema(&extra, &schema, &schema).is_err());
    let mut missing_reason_entry = fixture.clone();
    missing_reason_entry["missingReasons"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["field"] != "signature");
    assert!(t21_validate_schema(&missing_reason_entry, &schema, &schema).is_err());

    // Early refusal cannot smuggle plan fields through Rust deserialization.
    let mut with_plan = early_json.clone();
    with_plan["quote"] = fixture["quote"].clone();
    assert!(serde_json::from_value::<PositionReport>(with_plan).is_err());
    let mut with_success = early_json.clone();
    with_success["status"] = serde_json::json!("simulated");
    assert!(serde_json::from_value::<PositionReport>(with_success).is_err());
}
