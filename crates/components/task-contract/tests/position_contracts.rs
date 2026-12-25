//! T03 contract tests for the v2 position-management declarations, authority
//! boundaries and boundary-shape invariants.
//!
//! Counterexamples run before the positive evidence in each test: duplicate or
//! misplaced exclusive writers and illegal boundary shapes are rejected first,
//! then the frozen declaration set is proven to satisfy the same rules.

use kamino_agent_component_task_contract::contracts::*;
use kamino_agent_data::contracts::{ProcessResult, RenderedOutput};
use kamino_agent_data::position::*;
use kamino_agent_data::shapes::{
    AccountId, ExactDecimal, MintId, Network, RequestId, Revision, SafeError, Scope, Slot,
    Timestamp, WalletAddress,
};
use kamino_agent_data::signer::{SignMessageRequest, SignedMessage};
use kamino_agent_data::write::{
    AccountMetaPlan, ConfirmationDigest, FeeBound, InstructionKind, InstructionPlan, MessageDigest,
    PolicyVersion, QuoteBounds, RentBound, RentEstimate, SignatureBytes, SignedTransaction,
    SignerPublicKey, SimulationOutcome, TransactionPlan, UnsignedMessage, WriteIntent, WriteReport,
    WriteStatus,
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
        kamino_agent_data::write::ObligationResolution::use_existing(addr(2)).unwrap(),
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
        ValidateAddressTask::descriptor(),
        ReadBindingTask::descriptor(),
        ConfirmRebindTask::descriptor(),
        StoreBindingTask::descriptor(),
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
    unique(
        WriteAuthority::HostExclusiveSharedWrite,
        TaskKind::StoreBinding,
        "binding shared write",
    )?;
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
        if task.kind == TaskKind::StoreBinding
            && task.authority != WriteAuthority::HostExclusiveSharedWrite
        {
            return Err("binding store task lost its shared write authority".to_string());
        }
        if task.kind == TaskKind::PreviewStore
            && task.authority != WriteAuthority::HostExclusivePreviewWrite
        {
            return Err(
                "preview store task lost its exclusive preview write authority".to_string(),
            );
        }
        if task.kind != TaskKind::StoreBinding
            && task.kind != TaskKind::PreviewStore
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

    let mut store_as_read_only = baseline.clone();
    for task in &mut store_as_read_only {
        if task.kind == TaskKind::StoreBinding {
            task.authority = WriteAuthority::ReadOnly;
        }
    }
    assert!(validate_authority_matrix(&store_as_read_only).is_err());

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
            kamino_agent_data::write::ObligationResolution::use_existing(addr(2)).unwrap(),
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

    assert_eq!(
        StoreBindingTask::AUTHORITY,
        WriteAuthority::HostExclusiveSharedWrite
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

    // The preview store is not the binding store and vice versa.
    assert_ne!(PreviewStoreTask::KIND, StoreBindingTask::KIND);
    assert_ne!(
        PreviewStoreTask::AUTHORITY,
        WriteAuthority::HostExclusiveSharedWrite
    );
    assert_ne!(
        StoreBindingTask::AUTHORITY,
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
    assert_eq!(seen.len(), 36);
    assert!(!seen.contains(&TaskKind::CallRpc));
    assert!(!seen.contains(&TaskKind::BindingTask));
    assert!(!seen.contains(&TaskKind::QueryTask));
}

#[test]
fn positive_position_task_io_matches_the_frozen_t02_shapes() {
    // Compile-time proofs for each declared I/O pair.
    assert_io::<ReadPositionSnapshotTask, PositionRequest, ProcessResult<PositionSnapshot>>();
    assert_io::<
        PositionPlannerTask,
        (PositionRequest, PositionSnapshot),
        ProcessResult<PositionPlan>,
    >();
    assert_io::<CompilePositionPlanTask, (PositionPlan, String), ProcessResult<PositionExecution>>(
    );
    assert_io::<SimulatePositionTransactionTask, UnsignedMessage, ProcessResult<SimulationReceipt>>(
    );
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

    let planner = PositionPlannerTask::descriptor();
    assert_eq!(planner.kind, TaskKind::PlanPosition);
    assert_eq!(planner.authority, WriteAuthority::ReadOnly);
    assert!(planner.input_type.contains("PositionRequest"));
    assert!(planner.input_type.contains("PositionSnapshot"));
    assert!(planner.output_type.contains("PositionPlan"));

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
