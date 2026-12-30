//! T03 contract tests for the v2 position-management declarations, authority
//! boundaries and boundary-shape invariants.
//!
//! Counterexamples run before the positive evidence in each test: duplicate or
//! misplaced exclusive writers and illegal boundary shapes are rejected first,
//! then the frozen declaration set is proven to satisfy the same rules.

use uniclaviger_component_task_contract::contracts::*;
use uniclaviger_data::contracts::{ProcessResult, RenderedOutput};
use uniclaviger_data::oracle::*;
use uniclaviger_data::position::*;
use uniclaviger_data::shapes::{
    AccountId, ExactDecimal, MintId, Network, RequestId, Revision, SafeError, Scope, Slot,
    Timestamp, WalletAddress,
};
use uniclaviger_data::signer::{SignMessageRequest, SignedMessage};
use uniclaviger_data::write::{
    AccountMetaPlan, ConfirmationDigest, FeeBound, InstructionKind, InstructionPlan, MessageDigest,
    PolicyVersion, QuoteBounds, RentBound, RentEstimate, SignatureBytes, SignedTransaction,
    SignerPublicKey, SimulationOutcome, TransactionPlan, UnsignedMessage, WriteErrorCode,
    WriteIntent, WriteReport, WriteStatus,
};

const KLEND_PROGRAM: &str = "KLend2g3cP87fffoy8q1mQqGKjrxjC8boSyAYavgmjD";

fn wallet() -> WalletAddress {
    WalletAddress::from_bytes([7u8; 32])
}

fn mint() -> MintId {
    MintId(WalletAddress::from_bytes([9u8; 32]).to_string())
}

fn addr(byte: u8) -> AccountId {
    AccountId::new(WalletAddress::from_bytes([byte; 32]).to_string())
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

fn meta(address: AccountId, signer: bool, writable: bool) -> AccountMetaPlan {
    AccountMetaPlan::new(address, signer, writable).unwrap()
}

fn instruction(kind: InstructionKind) -> InstructionPlan {
    InstructionPlan::new(
        kind,
        AccountId::new(KLEND_PROGRAM),
        vec![meta(addr(7), true, true)],
        vec![1, 2, 3],
    )
    .unwrap()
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
        ExactDecimal::parse("0").unwrap(),
        ExactDecimal::parse("0").unwrap(),
        ExactDecimal::parse("150").unwrap(),
        ExactDecimal::parse("160").unwrap(),
        ExactDecimal::parse("150").unwrap(),
        Some(ExactDecimal::parse("0").unwrap()),
        None,
        Some(ExactDecimal::parse("0").unwrap()),
        Some(ExactDecimal::parse("0").unwrap()),
        None,
    )
    .unwrap()
}

fn risk() -> PositionRisk {
    PositionRisk::new(risk_values(), risk_values())
}

fn deposit_plan(rent: u64) -> PositionPlan {
    let quote = PositionQuote::Deposit(
        PositionDepositQuote::new(
            100,
            99,
            198,
            6,
            6,
            QuoteBounds::new(90, 100).unwrap(),
            target(0, "0", Some(1_000)),
            target(198, "0", Some(901)),
            PositionFeeBreakdown::new(Some(5_000), rent, 0, 0, 0, 0).unwrap(),
        )
        .unwrap(),
    );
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
        vec![instruction(InstructionKind::DepositCollateralV2)],
        400_000,
        vec![RentEstimate::new(rent, 3_344, Slot(42)).unwrap()],
        false,
        quote,
        risk(),
        policy(),
    )
    .unwrap()
}

fn receipt() -> SimulationReceipt {
    let message = UnsignedMessage::new(vec![0x80, 1, 2, 3, 4]).unwrap();
    SimulationReceipt::new(
        message,
        MessageDigest::from_bytes([1u8; 32]),
        Slot(42),
        SimulationOutcome::passed(Some(120_000)),
        vec![SimulatedAccountDiff::new(addr(3), addr(1), 7_000, 7_100, vec![1], vec![2]).unwrap()],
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

fn report() -> PositionReport {
    let quote = PositionQuote::Deposit(
        PositionDepositQuote::new(
            100,
            99,
            198,
            6,
            6,
            QuoteBounds::new(90, 100).unwrap(),
            target(0, "0", Some(1_000)),
            target(198, "0", Some(901)),
            PositionFeeBreakdown::new(Some(5_000), 2_000_000, 0, 0, 0, 0).unwrap(),
        )
        .unwrap(),
    );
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
        vec![meta(addr(7), true, true)],
        Some(quote),
        Some(PositionFeeBreakdown::new(Some(5_000), 2_000_000, 0, 0, 0, 0).unwrap()),
        vec![RentEstimate::new(2_000_000, 3_344, Slot(42)).unwrap()],
        Some(risk()),
        Some(receipt()),
        Vec::new(),
        Some(ConfirmationDigest::from_bytes([3u8; 32])),
        Some(Timestamp::from_millis(1_700_000_300_000)),
        None,
        Some("Confirm with the digest to execute.".to_string()),
        Vec::new(),
    )
    .unwrap()
}

fn all_tasks() -> Vec<TaskDescriptor> {
    vec![
        CreateQueryTargetTask::descriptor(),
        CollectPortfolioTask::descriptor(),
        CollectKlendTask::descriptor(),
        CollectMetricsTask::descriptor(),
        ReconcilePositionsTask::descriptor(),
        SealReportTask::descriptor(),
        ProjectOutputTask::descriptor(),
        ValidateWriteIntentTask::descriptor(),
        ConfirmWriteIntentTask::descriptor(),
        DiscoverKlendObligationsTask::descriptor(),
        ReadObligationTargetTask::descriptor(),
        PlanKlendObligationInitTask::descriptor(),
        PlanKlendDepositCollateralTask::descriptor(),
        PlanKlendWithdrawCollateralTask::descriptor(),
        CompileTransactionTask::descriptor(),
        SimulateTransactionTask::descriptor(),
        SignMessageTask::descriptor(),
        SubmitTransactionTask::descriptor(),
        CheckSignatureStatusTask::descriptor(),
        ProjectWriteOutputTask::descriptor(),
        ReadPositionSnapshotTask::descriptor(),
        ReadPositionBatchTask::descriptor(),
        DescribePositionOraclesTask::descriptor(),
        DecodeScopePricesTask::descriptor(),
        PositionPlannerTask::descriptor(),
        CompilePositionPlanTask::descriptor(),
        SimulatePositionTransactionTask::descriptor(),
        QuotePositionFeeTask::descriptor(),
        QuotePositionRentTask::descriptor(),
        ReadPositionBlockHeightTask::descriptor(),
        PreviewStoreTask::descriptor(),
        ConfirmPositionIntentTask::descriptor(),
        PrepareSignRequestTask::descriptor(),
        CheckPositionSignatureStatusTask::descriptor(),
        ProjectPositionOutputTask::descriptor(),
    ]
}

fn validate_authority_matrix(tasks: &[TaskDescriptor]) -> Result<(), String> {
    let unique =
        |authority: WriteAuthority, expected_kind: TaskKind, label: &str| -> Result<(), String> {
            let matching: Vec<&TaskDescriptor> = tasks
                .iter()
                .filter(|task| task.authority == authority)
                .collect();
            if matching.len() != 1 {
                return Err(format!(
                    "{label} must be held by exactly one task, found {}",
                    matching.len()
                ));
            }
            if matching[0].kind != expected_kind {
                return Err(format!(
                    "{label} is held by {:?} instead of {expected_kind:?}",
                    matching[0].kind
                ));
            }
            Ok(())
        };
    if tasks
        .iter()
        .any(|task| task.authority == WriteAuthority::HostExclusiveSharedWrite)
    {
        return Err(
            "binding shared write moved to the store CommitBinding task machine; no task-contract descriptor may hold it"
                .to_string(),
        );
    }
    unique(
        WriteAuthority::HostExclusivePreviewWrite,
        TaskKind::PreviewStore,
        "preview exclusive write",
    )?;
    unique(
        WriteAuthority::SignExactDigest,
        TaskKind::SignMessage,
        "exact digest signing",
    )?;
    unique(
        WriteAuthority::ExternalTransactionBroadcast,
        TaskKind::SubmitTransaction,
        "frozen transaction broadcast",
    )?;
    for task in tasks {
        if task.kind == TaskKind::PreviewStore
            && task.authority != WriteAuthority::HostExclusivePreviewWrite
        {
            return Err(
                "preview store task lost its exclusive preview write authority".to_string(),
            );
        }
        if task.kind != TaskKind::PreviewStore
            && task.kind != TaskKind::SignMessage
            && task.kind != TaskKind::SubmitTransaction
            && task.authority != WriteAuthority::ReadOnly
        {
            return Err(format!(
                "task {:?} must be read-only, found {:?}",
                task.kind, task.authority
            ));
        }
    }
    Ok(())
}

fn assert_io<T, I, O>()
where
    T: TaskContract<Input = I, Output = O>,
{
}

#[test]
fn negative_authority_matrix_rejects_duplicate_or_misplaced_writers_and_signers() {
    let baseline = all_tasks();
    assert!(validate_authority_matrix(&baseline).is_ok());

    let duplicate = |kind: TaskKind, authority: WriteAuthority| TaskDescriptor {
        kind,
        input_type: "NegativeSample",
        output_type: "NegativeSample",
        authority,
    };

    // A second shared writer, a binding payload smuggled into the preview
    // authority, a second signer or a second broadcaster must each fail.
    for authority in [
        WriteAuthority::HostExclusiveSharedWrite,
        WriteAuthority::HostExclusivePreviewWrite,
        WriteAuthority::SignExactDigest,
        WriteAuthority::ExternalTransactionBroadcast,
    ] {
        let mut bad = baseline.clone();
        bad.push(duplicate(TaskKind::ReadPositionSnapshot, authority));
        assert!(
            validate_authority_matrix(&bad).is_err(),
            "duplicate {authority:?} must be rejected"
        );
    }

    let mut missing_preview = baseline.clone();
    missing_preview.retain(|task| task.kind != TaskKind::PreviewStore);
    assert!(validate_authority_matrix(&missing_preview).is_err());

    let mut preview_as_shared = baseline.clone();
    for task in &mut preview_as_shared {
        if task.kind == TaskKind::PreviewStore {
            task.authority = WriteAuthority::HostExclusiveSharedWrite;
        }
    }
    assert!(validate_authority_matrix(&preview_as_shared).is_err());

    assert!(
        !baseline
            .iter()
            .any(|task| task.kind == TaskKind::StoreBinding)
    );
    let mut store_descriptor = baseline.clone();
    store_descriptor.push(TaskDescriptor {
        kind: TaskKind::StoreBinding,
        input_type: "NegativeSample",
        output_type: "NegativeSample",
        authority: WriteAuthority::HostExclusiveSharedWrite,
    });
    assert!(validate_authority_matrix(&store_descriptor).is_err());

    let mut new_task_as_write = baseline;
    for task in &mut new_task_as_write {
        if task.kind == TaskKind::CheckPositionSignatureStatus {
            task.authority = WriteAuthority::ExternalTransactionBroadcast;
        }
    }
    assert!(validate_authority_matrix(&new_task_as_write).is_err());
}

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
            vec![instruction(InstructionKind::DepositCollateralV2)],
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
fn positive_authority_matrix_has_single_exclusive_writers_and_designated_sign_submit() {
    let tasks = all_tasks();
    validate_authority_matrix(&tasks).expect("frozen authority matrix must hold");

    assert!(!tasks.iter().any(|task| task.kind == TaskKind::StoreBinding));
    assert!(
        !tasks
            .iter()
            .any(|task| task.authority == WriteAuthority::HostExclusiveSharedWrite)
    );
    assert_eq!(
        PreviewStoreTask::AUTHORITY,
        WriteAuthority::HostExclusivePreviewWrite
    );
    assert_eq!(SignMessageTask::AUTHORITY, WriteAuthority::SignExactDigest);
    assert_eq!(
        SubmitTransactionTask::AUTHORITY,
        WriteAuthority::ExternalTransactionBroadcast
    );

    // The preview store is not the withdrawn binding store descriptor and its
    // authority stays distinct from the store-owned shared write.
    assert_ne!(PreviewStoreTask::KIND, TaskKind::StoreBinding);
    assert_ne!(
        PreviewStoreTask::AUTHORITY,
        WriteAuthority::HostExclusiveSharedWrite
    );
    assert_ne!(
        WriteAuthority::HostExclusiveSharedWrite,
        WriteAuthority::HostExclusivePreviewWrite
    );

    // Existing negative samples still point at the old non-declaration paths.
    let mut seen = Vec::new();
    for task in &tasks {
        assert!(
            !seen.contains(&task.kind),
            "duplicate task kind {:?}",
            task.kind
        );
        seen.push(task.kind);
    }
    assert_eq!(seen.len(), 35);
    assert!(!seen.contains(&TaskKind::CallRpc));
    assert!(!seen.contains(&TaskKind::BindingTask));
    assert!(!seen.contains(&TaskKind::QueryTask));
}

#[test]
fn positive_position_task_io_matches_the_frozen_t02_shapes() {
    // Compile-time proofs for each declared I/O pair.
    assert_io::<ReadPositionSnapshotTask, PositionReadInput, PositionTaskResult<PositionSnapshot>>(
    );
    assert_io::<ReadPositionBatchTask, PositionBatchInput, PositionTaskResult<ObservedBatch>>();
    assert_io::<
        DescribePositionOraclesTask,
        (PositionRequest, PositionSnapshot),
        PositionTaskResult<OracleWork>,
    >();
    assert_io::<DecodeScopePricesTask, OracleDecodeInput, OracleDecodeAnswer>();
    assert_io::<PositionPlannerTask, PositionPlanningInput, PositionTaskResult<PlannedPosition>>();
    assert_io::<CompilePositionPlanTask, (PositionPlan, String), ProcessResult<PositionExecution>>(
    );
    assert_io::<
        SimulatePositionTransactionTask,
        (UnsignedMessage, Slot),
        PositionTaskResult<SimulationReceipt>,
    >();
    assert_io::<QuotePositionFeeTask, UnsignedMessage, ProcessResult<u64>>();
    assert_io::<QuotePositionRentTask, u64, ProcessResult<u64>>();
    assert_io::<ReadPositionBlockHeightTask, Scope, ProcessResult<u64>>();
    assert_io::<PreviewStoreTask, (PreviewRecord, Revision, Timestamp), ProcessResult<PreviewRecord>>(
    );
    assert_io::<ConfirmPositionIntentTask, PreviewRecord, ProcessResult<ConfirmationDigest>>();
    assert_io::<
        PrepareSignRequestTask,
        (UnsignedMessage, RequestId, String),
        ProcessResult<SignMessageRequest>,
    >();
    assert_io::<CheckPositionSignatureStatusTask, SignatureBytes, ProcessResult<PositionStatus>>();
    assert_io::<ProjectPositionOutputTask, PositionReport, ProcessResult<RenderedOutput>>();

    // Existing independent sign/submit I/O stays unchanged.
    assert_io::<SignMessageTask, SignMessageRequest, ProcessResult<SignedMessage>>();
    assert_io::<SubmitTransactionTask, SignedTransaction, ProcessResult<SignatureBytes>>();
    assert_io::<CheckSignatureStatusTask, SignatureBytes, ProcessResult<WriteStatus>>();

    let read = ReadPositionSnapshotTask::descriptor();
    assert_eq!(read.kind, TaskKind::ReadPositionSnapshot);
    assert_eq!(read.input_type, std::any::type_name::<PositionReadInput>());
    assert_eq!(
        read.output_type,
        std::any::type_name::<PositionTaskResult<PositionSnapshot>>()
    );
    assert_eq!(read.authority, WriteAuthority::ReadOnly);

    let batch = ReadPositionBatchTask::descriptor();
    assert_eq!(batch.kind, TaskKind::ReadPositionBatch);
    assert_eq!(
        batch.input_type,
        std::any::type_name::<PositionBatchInput>()
    );
    assert_eq!(
        batch.output_type,
        std::any::type_name::<PositionTaskResult<ObservedBatch>>()
    );
    assert_eq!(batch.authority, WriteAuthority::ReadOnly);

    let describe = DescribePositionOraclesTask::descriptor();
    assert_eq!(describe.kind, TaskKind::DescribePositionOracles);
    assert_eq!(
        describe.input_type,
        std::any::type_name::<(PositionRequest, PositionSnapshot)>()
    );
    assert_eq!(
        describe.output_type,
        std::any::type_name::<PositionTaskResult<OracleWork>>()
    );
    assert_eq!(describe.authority, WriteAuthority::ReadOnly);

    let decode = DecodeScopePricesTask::descriptor();
    assert_eq!(decode.kind, TaskKind::DecodeScopePrices);
    assert_eq!(
        decode.input_type,
        std::any::type_name::<OracleDecodeInput>()
    );
    assert_eq!(
        decode.output_type,
        std::any::type_name::<OracleDecodeAnswer>()
    );
    assert_eq!(decode.authority, WriteAuthority::ReadOnly);

    let planner = PositionPlannerTask::descriptor();
    assert_eq!(planner.kind, TaskKind::PlanPosition);
    assert_eq!(planner.authority, WriteAuthority::ReadOnly);
    assert_eq!(
        planner.input_type,
        std::any::type_name::<PositionPlanningInput>()
    );
    assert_eq!(
        planner.output_type,
        std::any::type_name::<PositionTaskResult<PlannedPosition>>()
    );

    let preview = PreviewStoreTask::descriptor();
    assert_eq!(preview.kind, TaskKind::PreviewStore);
    assert_eq!(preview.authority, WriteAuthority::HostExclusivePreviewWrite);
    assert!(preview.input_type.contains("PreviewRecord"));
    assert!(preview.input_type.contains("Revision"));
    assert!(preview.input_type.contains("Timestamp"));
    assert!(preview.output_type.contains("PreviewRecord"));

    let simulate = SimulatePositionTransactionTask::descriptor();
    assert_eq!(simulate.kind, TaskKind::SimulatePositionTransaction);
    assert_eq!(simulate.authority, WriteAuthority::ReadOnly);
    assert!(simulate.input_type.contains("UnsignedMessage"));
    assert!(simulate.input_type.contains("Slot"));
    assert!(simulate.output_type.contains("PositionTaskResult"));
    assert!(simulate.output_type.contains("SimulationReceipt"));

    let confirm = ConfirmPositionIntentTask::descriptor();
    assert_eq!(confirm.kind, TaskKind::ConfirmPositionIntent);
    assert!(confirm.input_type.contains("PreviewRecord"));
    assert!(confirm.output_type.contains("ConfirmationDigest"));

    let tracking = CheckPositionSignatureStatusTask::descriptor();
    assert_eq!(tracking.kind, TaskKind::CheckPositionSignatureStatus);
    assert!(tracking.output_type.contains("PositionStatus"));

    let projection = ProjectPositionOutputTask::descriptor();
    assert_eq!(projection.kind, TaskKind::ProjectPositionOutput);
    assert!(projection.input_type.contains("PositionReport"));
    assert!(projection.output_type.contains("RenderedOutput"));

    // All new non-write tasks remain read-only.
    for task in [
        ReadPositionSnapshotTask::descriptor(),
        ReadPositionBatchTask::descriptor(),
        DescribePositionOraclesTask::descriptor(),
        DecodeScopePricesTask::descriptor(),
        PositionPlannerTask::descriptor(),
        CompilePositionPlanTask::descriptor(),
        SimulatePositionTransactionTask::descriptor(),
        QuotePositionFeeTask::descriptor(),
        QuotePositionRentTask::descriptor(),
        ReadPositionBlockHeightTask::descriptor(),
        ConfirmPositionIntentTask::descriptor(),
        PrepareSignRequestTask::descriptor(),
        CheckPositionSignatureStatusTask::descriptor(),
        ProjectPositionOutputTask::descriptor(),
    ] {
        assert_eq!(task.authority, WriteAuthority::ReadOnly, "{:?}", task.kind);
    }
}

#[test]
fn positive_task_kind_names_and_roundtrip_are_stable() {
    let expected = [
        (TaskKind::ReadPositionSnapshot, "\"read_position_snapshot\""),
        (TaskKind::ReadPositionBatch, "\"read_position_batch\""),
        (
            TaskKind::DescribePositionOracles,
            "\"describe_position_oracles\"",
        ),
        (TaskKind::DecodeScopePrices, "\"decode_scope_prices\""),
        (TaskKind::PlanPosition, "\"plan_position\""),
        (TaskKind::CompilePositionPlan, "\"compile_position_plan\""),
        (
            TaskKind::SimulatePositionTransaction,
            "\"simulate_position_transaction\"",
        ),
        (TaskKind::QuotePositionFee, "\"quote_position_fee\""),
        (TaskKind::QuotePositionRent, "\"quote_position_rent\""),
        (
            TaskKind::ReadPositionBlockHeight,
            "\"read_position_block_height\"",
        ),
        (TaskKind::PreviewStore, "\"preview_store\""),
        (
            TaskKind::ConfirmPositionIntent,
            "\"confirm_position_intent\"",
        ),
        (TaskKind::PrepareSignRequest, "\"prepare_sign_request\""),
        (
            TaskKind::CheckPositionSignatureStatus,
            "\"check_position_signature_status\"",
        ),
        (
            TaskKind::ProjectPositionOutput,
            "\"project_position_output\"",
        ),
    ];
    for (kind, encoded) in expected {
        assert_eq!(serde_json::to_string(&kind).unwrap(), encoded);
        assert_eq!(serde_json::from_str::<TaskKind>(encoded).unwrap(), kind);
    }

    // Existing kinds and their serialized names are untouched.
    for (kind, encoded) in [
        (TaskKind::StoreBinding, "\"store_binding\""),
        (TaskKind::SignMessage, "\"sign_message\""),
        (TaskKind::SubmitTransaction, "\"submit_transaction\""),
        (TaskKind::ProjectWriteOutput, "\"project_write_output\""),
    ] {
        assert_eq!(serde_json::to_string(&kind).unwrap(), encoded);
    }

    let authority_names = [
        (
            WriteAuthority::HostExclusiveSharedWrite,
            "\"host_exclusive_shared_write\"",
        ),
        (
            WriteAuthority::HostExclusivePreviewWrite,
            "\"host_exclusive_preview_write\"",
        ),
        (WriteAuthority::SignExactDigest, "\"sign_exact_digest\""),
        (
            WriteAuthority::ExternalTransactionBroadcast,
            "\"external_transaction_broadcast\"",
        ),
    ];
    for (authority, encoded) in authority_names {
        assert_eq!(serde_json::to_string(&authority).unwrap(), encoded);
    }

    // Positive shape samples used to build the descriptors remain constructible
    // with private construction and serializable across boundaries.
    let record = preview_record();
    assert_eq!(record.digest(), ConfirmationDigest::from_bytes([2u8; 32]));
    assert_eq!(record.revision(), Revision::INITIAL);
    assert!(matches!(record.state(), PreviewState::Available));

    let plan = deposit_plan(2_000_000);
    assert_eq!(plan.action(), PositionAction::deposit(100).unwrap());
    assert_eq!(plan.total_rent_lamports(), 2_000_000);
    let encoded = serde_json::to_string(&plan).unwrap();
    let decoded: PositionPlan = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded, plan);

    let report = report();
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

fn early_refusal_report() -> PositionReport {
    let error = PositionError::UnsupportedConfiguration;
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

fn schema_value() -> serde_json::Value {
    serde_json::from_str(include_str!(
        "../../../../contracts/position/tx-output-v2.schema.json"
    ))
    .unwrap()
}

fn fixture_value() -> serde_json::Value {
    serde_json::from_str(include_str!(
        "../../../../fixtures/transactions/position-output.json"
    ))
    .unwrap()
}

fn schema_type_matches(value: &serde_json::Value, expected: &str) -> bool {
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

fn validate_schema(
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
        return validate_schema(value, target, root);
    }
    if let Some(options) = schema.get("allOf").and_then(serde_json::Value::as_array) {
        for option in options {
            validate_schema(value, option, root)?;
        }
    }
    if let Some(condition) = schema.get("if") {
        let matched = validate_schema(value, condition, root).is_ok();
        if matched {
            if let Some(then_schema) = schema.get("then") {
                validate_schema(value, then_schema, root)?;
            }
        } else if let Some(else_schema) = schema.get("else") {
            validate_schema(value, else_schema, root)?;
        }
    }
    if let Some(options) = schema.get("oneOf").and_then(serde_json::Value::as_array) {
        let matches = options
            .iter()
            .filter(|option| validate_schema(value, option, root).is_ok())
            .count();
        if matches != 1 {
            return Err(format!("oneOf matched {matches}"));
        }
    }
    if let Some(inner) = schema.get("not") {
        if validate_schema(value, inner, root).is_ok() {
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
            serde_json::Value::String(name) => schema_type_matches(value, name),
            serde_json::Value::Array(names) => names
                .iter()
                .filter_map(serde_json::Value::as_str)
                .any(|name| schema_type_matches(value, name)),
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
                    validate_schema(inner, subschema, root)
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
                validate_schema(item, items, root)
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
                .filter(|item| validate_schema(item, contains, root).is_ok())
                .count() as u64;
            if matches < min {
                return Err(format!("contains matched {matches} < {min}"));
            }
        }
    }
    Ok(())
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

    let completed: PositionTaskResult<PositionPlan> =
        PositionTaskResult::Completed(deposit_plan(2_000_000));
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
    let schema = schema_value();
    let fixture = fixture_value();
    validate_schema(&fixture, &schema, &schema).expect("fixture must satisfy tx-output/v2");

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

    let early = early_refusal_report();
    assert_eq!(early.variant(), PositionReportVariant::EarlyRefusal);
    assert!(!early.has_plan());
    assert!(early.wallet_opt().is_none());
    assert!(early.mint_opt().is_none());
    assert_eq!(early.status(), PositionStatus::Refused);
    assert_eq!(early.submitted(), Some(false));
    let early_json = serde_json::to_value(&early).unwrap();
    assert_eq!(early_json["wallet"], serde_json::Value::Null);
    assert_eq!(early_json["mint"], serde_json::Value::Null);
    assert_eq!(early_json["command"], "repay");
    validate_schema(&early_json, &schema, &schema).expect("early refusal must satisfy schema");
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
    assert!(validate_schema(&missing_reason, &schema, &schema).is_err());
    assert!(serde_json::from_value::<PositionReport>(missing_reason).is_err());

    // A simulated report with null wallet is rejected by schema and Rust.
    let mut simulated_null_wallet = fixture.clone();
    simulated_null_wallet["wallet"] = serde_json::Value::Null;
    assert!(validate_schema(&simulated_null_wallet, &schema, &schema).is_err());
    assert!(serde_json::from_value::<PositionReport>(simulated_null_wallet).is_err());

    // A simulated report with signature or wrong submission is rejected.
    let mut simulated_signature = fixture.clone();
    simulated_signature["signature"] = serde_json::json!("00".repeat(64));
    assert!(validate_schema(&simulated_signature, &schema, &schema).is_err());
    let mut simulated_submitted = fixture.clone();
    simulated_submitted["submitted"] = serde_json::json!(true);
    assert!(validate_schema(&simulated_submitted, &schema, &schema).is_err());

    // Missing required key and extra key are rejected by schema.
    let mut missing_error = fixture.clone();
    missing_error.as_object_mut().unwrap().remove("error");
    assert!(validate_schema(&missing_error, &schema, &schema).is_err());
    let mut extra = fixture.clone();
    extra["unexpected"] = serde_json::json!(1);
    assert!(validate_schema(&extra, &schema, &schema).is_err());
    let mut missing_reason_entry = fixture.clone();
    missing_reason_entry["missingReasons"]
        .as_array_mut()
        .unwrap()
        .retain(|entry| entry["field"] != "signature");
    assert!(validate_schema(&missing_reason_entry, &schema, &schema).is_err());

    // Early refusal cannot smuggle plan fields through Rust deserialization.
    let mut with_plan = early_json.clone();
    with_plan["quote"] = fixture["quote"].clone();
    assert!(serde_json::from_value::<PositionReport>(with_plan).is_err());
    let mut with_success = early_json.clone();
    with_success["status"] = serde_json::json!("simulated");
    assert!(serde_json::from_value::<PositionReport>(with_success).is_err());
}
