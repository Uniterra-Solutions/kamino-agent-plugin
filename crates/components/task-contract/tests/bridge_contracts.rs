//! F03 contract tests for the abstract cross-chain bridge task declarations,
//! write authorities, namespaces and boundary-shape invariants.
//!
//! Counterexamples run before positive evidence: duplicate, missing or
//! misplaced host-exclusive writers are rejected first, then the combined
//! bridge and legacy declaration set is proven to keep every old authority
//! assignment unchanged while holding each bridge authority uniquely.

use std::fs;
use std::path::Path;

use uniclaviger_component_task_contract::contracts::*;
use uniclaviger_data::bridge::{
    BRIDGE_PREVIEW_NAMESPACE, BRIDGE_TRANSFER_NAMESPACE, BridgeMode, BridgePreviewRecord,
    BridgeQuote, BridgeRecipient, BridgeReport, BridgeRoute, BridgeTransactionIdentity,
    BridgeTransferId, BridgeTransferRecord, ChainAccountAddress, FrozenSignedBytes,
    IrisAttestation, UsdcAmount,
};
use uniclaviger_data::contracts::{ProcessResult, RenderedOutput};
use uniclaviger_data::position::{PositionReport, PreviewRecord};
use uniclaviger_data::shapes::{Revision, Timestamp};
use uniclaviger_data::signer::{
    SignMessageRequest, SignMessageRequestV2, SignedMessage, SignedMessageV2, SignerRequestV2,
    SignerResponseV2,
};
use uniclaviger_data::write::{
    ConfirmationDigest, SignatureBytes, SignedTransaction, UnsignedMessage,
};

fn legacy_tasks() -> Vec<TaskDescriptor> {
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

fn bridge_tasks() -> Vec<TaskDescriptor> {
    vec![
        BridgePrecheckQuoteTask::descriptor(),
        BridgeApproveTask::descriptor(),
        BridgeBurnTask::descriptor(),
        BridgeAttestStatusTask::descriptor(),
        BridgeResumeTask::descriptor(),
        BridgeReceiveTask::descriptor(),
        BridgeSignerCapabilityTask::descriptor(),
        BridgeEventAccountCapabilityTask::descriptor(),
        BridgeSubmitTask::descriptor(),
        BridgeRecordTask::descriptor(),
        BridgePreviewTask::descriptor(),
    ]
}

fn all_tasks() -> Vec<TaskDescriptor> {
    let mut tasks = legacy_tasks();
    tasks.extend(bridge_tasks());
    tasks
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

    // The four host-exclusive store authorities stay globally unique and each
    // belongs to its own task and namespace.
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
        "position preview exclusive write",
    )?;
    unique(
        WriteAuthority::HostExclusiveBridgeRecordWrite,
        TaskKind::BridgeRecord,
        "bridge record exclusive write",
    )?;
    unique(
        WriteAuthority::HostExclusiveBridgePreviewWrite,
        TaskKind::BridgePreview,
        "bridge preview exclusive write",
    )?;

    // Legacy v1 signing/broadcast and the bridge signer/submit declarations
    // use the abstract signing and broadcast authority classes; no other task
    // may claim them.
    let mut signer_kinds: Vec<TaskKind> = tasks
        .iter()
        .filter(|task| task.authority == WriteAuthority::SignExactDigest)
        .map(|task| task.kind)
        .collect();
    signer_kinds.sort_by_key(|kind| format!("{kind:?}"));
    let mut expected_signer = vec![
        TaskKind::BridgeSignerCapability,
        TaskKind::BridgeEventAccountCapability,
        TaskKind::SignMessage,
    ];
    expected_signer.sort_by_key(|kind| format!("{kind:?}"));
    if signer_kinds != expected_signer {
        return Err(format!(
            "exact digest signing must stay on legacy and bridge signer tasks, found {signer_kinds:?}"
        ));
    }

    let mut broadcast_kinds: Vec<TaskKind> = tasks
        .iter()
        .filter(|task| task.authority == WriteAuthority::ExternalTransactionBroadcast)
        .map(|task| task.kind)
        .collect();
    broadcast_kinds.sort_by_key(|kind| format!("{kind:?}"));
    let mut expected_broadcast = vec![TaskKind::BridgeSubmit, TaskKind::SubmitTransaction];
    expected_broadcast.sort_by_key(|kind| format!("{kind:?}"));
    if broadcast_kinds != expected_broadcast {
        return Err(format!(
            "frozen transaction broadcast must stay on legacy and bridge submit tasks, found {broadcast_kinds:?}"
        ));
    }

    for task in tasks {
        let is_authority_holder = matches!(
            task.kind,
            TaskKind::PreviewStore
                | TaskKind::BridgeRecord
                | TaskKind::BridgePreview
                | TaskKind::SignMessage
                | TaskKind::BridgeSignerCapability
                | TaskKind::BridgeEventAccountCapability
                | TaskKind::SubmitTransaction
                | TaskKind::BridgeSubmit
        );
        if !is_authority_holder && task.authority != WriteAuthority::ReadOnly {
            return Err(format!(
                "task {:?} must be read-only, found {:?}",
                task.kind, task.authority
            ));
        }
    }

    // No bridge task may borrow the legacy host-exclusive authorities.
    for task in tasks.iter().filter(|task| {
        matches!(
            task.kind,
            TaskKind::BridgePrecheckQuote
                | TaskKind::BridgeApprove
                | TaskKind::BridgeBurn
                | TaskKind::BridgeAttestStatus
                | TaskKind::BridgeResume
                | TaskKind::BridgeReceive
                | TaskKind::BridgeSignerCapability
                | TaskKind::BridgeEventAccountCapability
                | TaskKind::BridgeSubmit
                | TaskKind::BridgeRecord
                | TaskKind::BridgePreview
        )
    }) {
        if matches!(
            task.authority,
            WriteAuthority::HostExclusiveSharedWrite | WriteAuthority::HostExclusivePreviewWrite
        ) {
            return Err(format!(
                "bridge task {:?} must not claim a legacy host-exclusive authority",
                task.kind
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
fn negative_bridge_authority_matrix_rejects_duplicate_missing_and_misplaced_writers() {
    let baseline = all_tasks();
    assert!(validate_authority_matrix(&baseline).is_ok());
    assert!(validate_authority_matrix(&legacy_tasks()).is_err());
    assert!(validate_authority_matrix(&bridge_tasks()).is_err());

    let duplicate = |kind: TaskKind, authority: WriteAuthority| TaskDescriptor {
        kind,
        input_type: "NegativeSample",
        output_type: "NegativeSample",
        authority,
    };

    // Duplicating either bridge host-exclusive authority fails.
    for authority in [
        WriteAuthority::HostExclusiveBridgeRecordWrite,
        WriteAuthority::HostExclusiveBridgePreviewWrite,
    ] {
        let mut bad = baseline.clone();
        bad.push(duplicate(TaskKind::BridgePrecheckQuote, authority));
        assert!(
            validate_authority_matrix(&bad).is_err(),
            "duplicate {authority:?} must be rejected"
        );
    }

    // Removing either bridge store task fails.
    for kind in [TaskKind::BridgeRecord, TaskKind::BridgePreview] {
        let mut missing = baseline.clone();
        missing.retain(|task| task.kind != kind);
        assert!(
            validate_authority_matrix(&missing).is_err(),
            "missing {kind:?} must be rejected"
        );
    }

    // Swapping the two bridge authorities fails.
    let mut swapped = baseline.clone();
    for task in &mut swapped {
        if task.kind == TaskKind::BridgeRecord {
            task.authority = WriteAuthority::HostExclusiveBridgePreviewWrite;
        } else if task.kind == TaskKind::BridgePreview {
            task.authority = WriteAuthority::HostExclusiveBridgeRecordWrite;
        }
    }
    assert!(validate_authority_matrix(&swapped).is_err());

    // A bridge store task must not fall back to a legacy or read-only authority.
    for (kind, authority) in [
        (
            TaskKind::BridgeRecord,
            WriteAuthority::HostExclusiveSharedWrite,
        ),
        (
            TaskKind::BridgeRecord,
            WriteAuthority::HostExclusivePreviewWrite,
        ),
        (TaskKind::BridgeRecord, WriteAuthority::ReadOnly),
        (
            TaskKind::BridgePreview,
            WriteAuthority::HostExclusiveSharedWrite,
        ),
        (
            TaskKind::BridgePreview,
            WriteAuthority::HostExclusivePreviewWrite,
        ),
        (TaskKind::BridgePreview, WriteAuthority::ReadOnly),
    ] {
        let mut misplaced = baseline.clone();
        for task in &mut misplaced {
            if task.kind == kind {
                task.authority = authority;
            }
        }
        assert!(
            validate_authority_matrix(&misplaced).is_err(),
            "{kind:?} must not hold {authority:?}"
        );
    }

    // Legacy host-exclusive store tasks must not move onto bridge authorities,
    // and bridge-only tasks must not claim signing or broadcast authority.
    let mut legacy_swapped = baseline.clone();
    for task in &mut legacy_swapped {
        if task.kind == TaskKind::PreviewStore {
            task.authority = WriteAuthority::HostExclusiveBridgeRecordWrite;
        }
    }
    assert!(validate_authority_matrix(&legacy_swapped).is_err());

    let mut extra_signer = baseline.clone();
    for task in &mut extra_signer {
        if task.kind == TaskKind::BridgePrecheckQuote {
            task.authority = WriteAuthority::SignExactDigest;
        }
    }
    assert!(validate_authority_matrix(&extra_signer).is_err());

    let mut extra_broadcast = baseline;
    for task in &mut extra_broadcast {
        if task.kind == TaskKind::BridgeBurn {
            task.authority = WriteAuthority::ExternalTransactionBroadcast;
        }
    }
    assert!(validate_authority_matrix(&extra_broadcast).is_err());
}

#[test]
fn positive_bridge_authority_matrix_is_separate_from_every_legacy_writer() {
    let tasks = all_tasks();
    validate_authority_matrix(&tasks).expect("combined authority matrix must hold");

    // Existing authority declarations stay exactly on their legacy tasks and
    // the withdrawn binding store descriptor leaves shared write to store only.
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

    // The two bridge store tasks each own one independent authority.
    assert_eq!(
        BridgeRecordTask::AUTHORITY,
        WriteAuthority::HostExclusiveBridgeRecordWrite
    );
    assert_eq!(
        BridgePreviewTask::AUTHORITY,
        WriteAuthority::HostExclusiveBridgePreviewWrite
    );
    assert_ne!(BridgeRecordTask::AUTHORITY, BridgePreviewTask::AUTHORITY);
    for legacy in [
        WriteAuthority::HostExclusiveSharedWrite,
        PreviewStoreTask::AUTHORITY,
        SignMessageTask::AUTHORITY,
        SubmitTransactionTask::AUTHORITY,
    ] {
        assert_ne!(BridgeRecordTask::AUTHORITY, legacy);
        assert_ne!(BridgePreviewTask::AUTHORITY, legacy);
    }

    // The bridge store tasks and their namespaces are independent from the
    // binding, position preview, signing and broadcast tasks.
    assert_ne!(BridgeRecordTask::KIND, BridgePreviewTask::KIND);
    assert_ne!(BridgeRecordTask::KIND, TaskKind::StoreBinding);
    assert_ne!(BridgeRecordTask::KIND, PreviewStoreTask::KIND);
    assert_ne!(BridgePreviewTask::KIND, TaskKind::StoreBinding);
    assert_ne!(BridgePreviewTask::KIND, PreviewStoreTask::KIND);
    assert_ne!(BridgeSignerCapabilityTask::KIND, SignMessageTask::KIND);
    assert_ne!(BridgeSubmitTask::KIND, SubmitTransactionTask::KIND);

    let mut seen = Vec::new();
    for task in &tasks {
        assert!(
            !seen.contains(&task.kind),
            "duplicate task kind {:?}",
            task.kind
        );
        seen.push(task.kind);
    }
    assert_eq!(seen.len(), 46);

    // All read-only bridge operation tasks stay read-only.
    for task in [
        BridgePrecheckQuoteTask::descriptor(),
        BridgeApproveTask::descriptor(),
        BridgeBurnTask::descriptor(),
        BridgeAttestStatusTask::descriptor(),
        BridgeResumeTask::descriptor(),
        BridgeReceiveTask::descriptor(),
    ] {
        assert_eq!(task.authority, WriteAuthority::ReadOnly, "{:?}", task.kind);
    }

    assert_eq!(BRIDGE_TRANSFER_NAMESPACE, "bridge-transfers/v1");
    assert_eq!(BRIDGE_PREVIEW_NAMESPACE, "bridge-previews/v1");
    assert_ne!(BRIDGE_TRANSFER_NAMESPACE, BRIDGE_PREVIEW_NAMESPACE);
}

#[test]
fn positive_bridge_task_io_matches_frozen_data_and_capability_shapes() {
    // Compile-time proofs that every declaration only uses abstract data and
    // signer capability shapes from uniclaviger-data.
    assert_io::<
        BridgePrecheckQuoteTask,
        (
            BridgeRoute,
            UsdcAmount,
            BridgeMode,
            ChainAccountAddress,
            BridgeRecipient,
        ),
        ProcessResult<BridgeQuote>,
    >();
    assert_io::<BridgeApproveTask, BridgeTransferRecord, ProcessResult<BridgeReport>>();
    assert_io::<BridgeBurnTask, BridgeTransferRecord, ProcessResult<BridgeReport>>();
    assert_io::<BridgeAttestStatusTask, BridgeTransferId, ProcessResult<BridgeReport>>();
    assert_io::<BridgeResumeTask, BridgeTransferId, ProcessResult<BridgeReport>>();
    assert_io::<
        BridgeReceiveTask,
        (BridgeTransferRecord, IrisAttestation),
        ProcessResult<BridgeReport>,
    >();
    assert_io::<BridgeSignerCapabilityTask, SignMessageRequestV2, ProcessResult<SignedMessageV2>>();
    assert_io::<BridgeEventAccountCapabilityTask, SignerRequestV2, ProcessResult<SignerResponseV2>>(
    );
    assert_io::<BridgeSubmitTask, FrozenSignedBytes, ProcessResult<BridgeTransactionIdentity>>();
    assert_io::<
        BridgeRecordTask,
        (BridgeTransferRecord, Revision, Timestamp),
        ProcessResult<BridgeTransferRecord>,
    >();
    assert_io::<
        BridgePreviewTask,
        (BridgePreviewRecord, Revision, Timestamp),
        ProcessResult<BridgePreviewRecord>,
    >();

    let precheck = BridgePrecheckQuoteTask::descriptor();
    assert_eq!(precheck.kind, TaskKind::BridgePrecheckQuote);
    assert_eq!(precheck.authority, WriteAuthority::ReadOnly);
    assert!(precheck.input_type.contains("BridgeRoute"));
    assert!(precheck.input_type.contains("UsdcAmount"));
    assert!(precheck.input_type.contains("BridgeMode"));
    assert!(precheck.input_type.contains("ChainAccountAddress"));
    assert!(precheck.input_type.contains("BridgeRecipient"));
    assert!(precheck.output_type.contains("ProcessResult"));
    assert!(precheck.output_type.contains("BridgeQuote"));

    let approve = BridgeApproveTask::descriptor();
    assert_eq!(approve.kind, TaskKind::BridgeApprove);
    assert_eq!(approve.authority, WriteAuthority::ReadOnly);
    assert!(approve.input_type.contains("BridgeTransferRecord"));
    assert!(approve.output_type.contains("BridgeReport"));

    let burn = BridgeBurnTask::descriptor();
    assert_eq!(burn.kind, TaskKind::BridgeBurn);
    assert_eq!(burn.authority, WriteAuthority::ReadOnly);
    assert!(burn.input_type.contains("BridgeTransferRecord"));
    assert!(burn.output_type.contains("BridgeReport"));

    let attest = BridgeAttestStatusTask::descriptor();
    assert_eq!(attest.kind, TaskKind::BridgeAttestStatus);
    assert_eq!(attest.authority, WriteAuthority::ReadOnly);
    assert!(attest.input_type.contains("BridgeTransferId"));
    assert!(attest.output_type.contains("BridgeReport"));

    let resume = BridgeResumeTask::descriptor();
    assert_eq!(resume.kind, TaskKind::BridgeResume);
    assert_eq!(resume.authority, WriteAuthority::ReadOnly);
    assert!(resume.input_type.contains("BridgeTransferId"));
    assert!(resume.output_type.contains("BridgeReport"));

    let receive = BridgeReceiveTask::descriptor();
    assert_eq!(receive.kind, TaskKind::BridgeReceive);
    assert_eq!(receive.authority, WriteAuthority::ReadOnly);
    assert!(receive.input_type.contains("BridgeTransferRecord"));
    assert!(receive.input_type.contains("IrisAttestation"));
    assert!(receive.output_type.contains("BridgeReport"));

    let signer = BridgeSignerCapabilityTask::descriptor();
    assert_eq!(signer.kind, TaskKind::BridgeSignerCapability);
    assert_eq!(signer.authority, WriteAuthority::SignExactDigest);
    assert!(signer.input_type.contains("SignMessageRequestV2"));
    assert!(signer.output_type.contains("SignedMessageV2"));

    let event_capability = BridgeEventAccountCapabilityTask::descriptor();
    assert_eq!(
        event_capability.kind,
        TaskKind::BridgeEventAccountCapability
    );
    assert_eq!(event_capability.authority, WriteAuthority::SignExactDigest);
    assert!(event_capability.input_type.contains("SignerRequestV2"));
    assert!(event_capability.output_type.contains("SignerResponseV2"));

    let submit = BridgeSubmitTask::descriptor();
    assert_eq!(submit.kind, TaskKind::BridgeSubmit);
    assert_eq!(
        submit.authority,
        WriteAuthority::ExternalTransactionBroadcast
    );
    assert!(submit.input_type.contains("FrozenSignedBytes"));
    assert!(submit.output_type.contains("BridgeTransactionIdentity"));

    let record = BridgeRecordTask::descriptor();
    assert_eq!(record.kind, TaskKind::BridgeRecord);
    assert_eq!(
        record.authority,
        WriteAuthority::HostExclusiveBridgeRecordWrite
    );
    assert!(record.input_type.contains("BridgeTransferRecord"));
    assert!(record.input_type.contains("Revision"));
    assert!(record.input_type.contains("Timestamp"));
    assert!(record.output_type.contains("BridgeTransferRecord"));

    let preview = BridgePreviewTask::descriptor();
    assert_eq!(preview.kind, TaskKind::BridgePreview);
    assert_eq!(
        preview.authority,
        WriteAuthority::HostExclusiveBridgePreviewWrite
    );
    assert!(preview.input_type.contains("BridgePreviewRecord"));
    assert!(preview.input_type.contains("Revision"));
    assert!(preview.input_type.contains("Timestamp"));
    assert!(preview.output_type.contains("BridgePreviewRecord"));

    // Legacy signer and submit I/O stay untouched and distinct from bridge.
    assert_io::<SignMessageTask, SignMessageRequest, ProcessResult<SignedMessage>>();
    assert_io::<SubmitTransactionTask, SignedTransaction, ProcessResult<SignatureBytes>>();
    assert_io::<PreviewStoreTask, (PreviewRecord, Revision, Timestamp), ProcessResult<PreviewRecord>>(
    );
    assert_io::<ProjectPositionOutputTask, PositionReport, ProcessResult<RenderedOutput>>();
    let _: Option<ConfirmationDigest> = None;
    let _: Option<UnsignedMessage> = None;
}

#[test]
fn positive_task_and_authority_names_roundtrip_without_renaming_legacy_values() {
    for (kind, encoded) in [
        (TaskKind::BridgePrecheckQuote, "\"bridge_precheck_quote\""),
        (TaskKind::BridgeApprove, "\"bridge_approve\""),
        (TaskKind::BridgeBurn, "\"bridge_burn\""),
        (TaskKind::BridgeAttestStatus, "\"bridge_attest_status\""),
        (TaskKind::BridgeResume, "\"bridge_resume\""),
        (TaskKind::BridgeReceive, "\"bridge_receive\""),
        (
            TaskKind::BridgeSignerCapability,
            "\"bridge_signer_capability\"",
        ),
        (
            TaskKind::BridgeEventAccountCapability,
            "\"bridge_event_account_capability\"",
        ),
        (TaskKind::BridgeSubmit, "\"bridge_submit\""),
        (TaskKind::BridgeRecord, "\"bridge_record\""),
        (TaskKind::BridgePreview, "\"bridge_preview\""),
    ] {
        assert_eq!(serde_json::to_string(&kind).unwrap(), encoded);
        assert_eq!(serde_json::from_str::<TaskKind>(encoded).unwrap(), kind);
    }

    for (authority, encoded) in [
        (
            WriteAuthority::HostExclusiveBridgeRecordWrite,
            "\"host_exclusive_bridge_record_write\"",
        ),
        (
            WriteAuthority::HostExclusiveBridgePreviewWrite,
            "\"host_exclusive_bridge_preview_write\"",
        ),
    ] {
        assert_eq!(serde_json::to_string(&authority).unwrap(), encoded);
        assert_eq!(
            serde_json::from_str::<WriteAuthority>(encoded).unwrap(),
            authority
        );
    }

    // Existing kinds and authorities keep their serialized names.
    for (kind, encoded) in [
        (TaskKind::StoreBinding, "\"store_binding\""),
        (TaskKind::PreviewStore, "\"preview_store\""),
        (TaskKind::SignMessage, "\"sign_message\""),
        (TaskKind::SubmitTransaction, "\"submit_transaction\""),
        (
            TaskKind::ProjectPositionOutput,
            "\"project_position_output\"",
        ),
    ] {
        assert_eq!(serde_json::to_string(&kind).unwrap(), encoded);
        assert_eq!(serde_json::from_str::<TaskKind>(encoded).unwrap(), kind);
    }
    for (authority, encoded) in [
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
    ] {
        assert_eq!(serde_json::to_string(&authority).unwrap(), encoded);
    }
}

#[test]
fn bridge_declarations_remain_chain_and_plugin_neutral_and_branchless() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let contracts = fs::read_to_string(root.join("src/contracts.rs")).expect("read contracts.rs");
    let lower = contracts.to_ascii_lowercase();
    for forbidden in ["cctp", "evm", "solana", "ethereum", "arbitrum"] {
        assert!(
            !lower.contains(forbidden),
            "contracts.rs must not name chain or plugin token {forbidden:?}"
        );
    }

    // Bridge namespaces are documented on the two dedicated store tasks and
    // remain distinct from the binding and position preview namespaces.
    assert!(contracts.contains("bridge-transfers/v1"));
    assert!(contracts.contains("bridge-previews/v1"));
    assert!(!contracts.contains("position-previews/v2"));

    // Declarations carry no runtime judgement helpers or I/O; only the
    // existing trait descriptor and phantom constructor are inherent methods.
    for forbidden in [
        "std::fs",
        "std::net",
        "std::process",
        "std::time",
        "SystemTime",
        "Instant",
        "UnixStream",
        "TcpStream",
        "ureq",
        "reqwest",
        "openssl::",
        "machine!",
        "fn plan_bridge",
        "fn simulate_bridge",
        "fn validate_bridge",
        "fn compute_bridge_digest",
        "fn render_bridge",
    ] {
        assert!(
            !contracts.contains(forbidden),
            "contracts.rs must not contain implementation/I/O token {forbidden:?}"
        );
    }
    for line in contracts.lines().map(str::trim) {
        if line.contains("fn ") {
            assert!(
                line.starts_with("fn descriptor(")
                    || line.starts_with("fn default(")
                    || line.starts_with("pub const fn new("),
                "contracts.rs must not declare a judgement helper: {line:?}"
            );
        }
    }
}
